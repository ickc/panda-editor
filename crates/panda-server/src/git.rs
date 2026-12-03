//! Git in Panda (DESIGN, "Git in Panda", "Reading a repository"): the
//! repository around the library seen, on a thread of its own, never the
//! one that answers a key. `panda_core::git` reads it; this tells the
//! pages (`git` events) whenever what they show changes, and answers the
//! pages' git requests (`git-base`, `git-log`, `git-show`).
//!
//! - **One thread a library touches git** (named `git`): the readings of
//!   the status and every request, one at a time. A connection hands it a
//!   request and goes on (a save, a listing, every other answer never
//!   waits on git); at most [`JOBS_MAX`] wait, past that a request is
//!   refused at once.
//! - **When it is read**: at the start; whenever the watcher reports a
//!   change in the library (a save included) or in `.git` (a commit, a
//!   checkout, a rebase made in a terminal), `.git` being watched on its
//!   own when it is not in the library (a repository whose root is above
//!   it, a worktree); when the library is trusted or restricted. Changes
//!   are gathered for [`GATHER`], and two readings are at least [`GAP`]
//!   apart (or twice the last one's time, if longer).
//! - **Not read at all in a restricted library** (as VS Code's git, which
//!   is off in its Restricted Mode): only whether there is a `.git`, by its
//!   name, to say so. Nor in a folder iOS's Files coordinates (iCloud
//!   Drive), nor for a file opened alone.
//! - **Work that does not come back** (DESIGN, "What a hostile repository
//!   can do": a named pipe where libgit2 opens a file, a `.gitignore` that
//!   makes libgit2 loop): a reading or a request still going after its
//!   budget ([`READ_BUDGET`], [`REQUEST_BUDGET`]) makes the library's git
//!   **not answering for the rest of this process's life**, by the
//!   library's folder: the pages are told, every request waiting or to
//!   come is refused at once, nothing of git is started again for that
//!   folder (a library closed and opened again, a reconnection), and
//!   everything else works as in a library in no repository. The thread
//!   stays stuck or spinning until Panda is quit (it cannot be stopped
//!   from outside); it holds nothing of the library's state while it
//!   works, only its folder's name, so a library stopped is let go.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use notify::Watcher as _;
use panda_core::git::{self, Found, State, View};
use panda_core::protocol::{Answer, ErrorCode, Message};

use crate::docs::{Refusal, Shared};

/// How long changes are gathered before git is read again.
pub const GATHER: Duration = Duration::from_millis(100);

/// The least time between two readings (DESIGN: what changed in 20,000
/// notes takes 17 to 28 ms, so at most a fifth of a core while
/// a note is saved at every pause in typing).
pub const GAP: Duration = Duration::from_millis(200);

/// The longest a reading of the status may take before the library's git
/// is not answering (DESIGN, "What a hostile repository can do",
/// measured: 36 ms at most in 20,000 notes, 10 ms in git's own
/// repository, opened afresh; the rest is room for a cold disk and far
/// larger repositories, as latching an honest one lasts until Panda is
/// quit).
pub const READ_BUDGET: Duration = Duration::from_secs(10);

/// The longest a request may take (measured: a commit's changes 1 ms at
/// most in git's own repository; a page of commits ends on its own at
/// [`PAGE_TIME`]; a note's text is at most 16 MB).
pub const REQUEST_BUDGET: Duration = Duration::from_secs(10);

/// A page of commits walks for at most this long, then ends with a cursor
/// (a hostile case: a history whose every commit is
/// costly). Measured: git's own repository, 83,000 commits, is walked
/// whole in 4.4 s, so in three pages.
pub const PAGE_TIME: Duration = Duration::from_secs(2);

/// The most requests waiting for a library's git thread.
pub const JOBS_MAX: usize = 64;

/// The budgets, in milliseconds, for the tests (`set_budget`, or
/// `PANDA_GIT_BUDGET_MS` for a server started as a program): 0, the
/// constants above. (Only ever shorter in use: a test makes a loop happen
/// and wants it latched in a second, not ten.)
static BUDGET_MS: AtomicU64 = AtomicU64::new(0);

/// Sets both budgets, for the tests.
pub fn set_budget(d: Duration) {
    BUDGET_MS.store(d.as_millis().max(1) as u64, Ordering::Relaxed);
}

fn budget(normal: Duration) -> Duration {
    static FROM_ENV: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    let env = *FROM_ENV.get_or_init(|| {
        std::env::var("PANDA_GIT_BUDGET_MS")
            .ok()
            .and_then(|v| v.parse().ok())
    });
    match (BUDGET_MS.load(Ordering::Relaxed), env) {
        (0, None) => normal,
        (0, Some(ms)) | (ms, _) => Duration::from_millis(ms).min(normal),
    }
}

/// The folders of libraries whose git stopped answering in this process
/// (kept for its life: a stuck thread cannot be stopped, so no second is
/// started for the same folder).
static NOT_ANSWERING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn latched(root: &Path) -> bool {
    lock(&NOT_ANSWERING).iter().any(|r| r == root)
}

/// The words for a library iOS's Files coordinates.
pub const COORDINATED: &str = "This library is in a folder the system keeps in sync (iCloud Drive \
     or another provider): Panda leaves its git alone here, as two programs moving .git at once is \
     how repositories break.";

/// The words for git that stopped answering.
pub const STUCK: &str = "Git is not answering for this library: reading its repository did not \
     end (a file it names may be a named pipe, or one libgit2 cannot read to its end). Panda goes \
     on without git here; quit Panda and open it again to try again.";

/// The words for a request refused because too many wait.
pub const BUSY: &str = "Git is busy with this library's other requests: try again.";

/// What a request is answered with.
type Reply = tokio::sync::oneshot::Sender<Result<Answer, Refusal>>;

/// A request's work, on the git thread: what it is given of the library.
pub type Work = Box<dyn FnOnce(&mut Reader, &Snapshot) -> Result<Answer, Refusal> + Send>;

#[derive(Default)]
struct Asked {
    /// Something changed since the last reading, and since when.
    again: Option<Instant>,
    /// The requests waiting.
    jobs: VecDeque<(Work, Reply)>,
    /// The work under way: its number (`works`'), its budget, and the
    /// request's reply (`None`: a reading).
    busy: Option<(u64, Duration, Option<Reply>)>,
    /// The pieces of work started (each its number, for the clock).
    works: u64,
    /// Not answering (latched): nothing more is started.
    stuck: bool,
}

/// The library's git, read on its thread.
pub struct Git {
    /// The library's folder (the latch's key).
    root: PathBuf,
    asked: Mutex<Asked>,
    wake: Condvar,
    /// What the pages were last told (`None`: nothing read yet).
    view: Mutex<Option<View>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the git thread is given of the library for one piece of work
/// (taken from the library's state, which is then let go: a thread stuck
/// in libgit2 keeps none of it).
pub struct Snapshot {
    pub root: PathBuf,
    pub lone: bool,
    pub coordinated: bool,
    pub trusted: bool,
}

impl Snapshot {
    fn of(shared: &Shared) -> Snapshot {
        let library = &shared.library;
        Snapshot {
            root: library.root().to_path_buf(),
            lone: library.lone().is_some(),
            coordinated: library.coordinated().is_some(),
            trusted: shared.trust_now().0.trusted,
        }
    }
}

fn not_answering() -> View {
    View {
        state: State::Slow,
        message: Some(STUCK.to_string()),
        ..View::default()
    }
}

impl Git {
    /// Starts reading the library of `shared` (on its thread, named `git`,
    /// and a second that only watches the time each piece of work takes).
    /// The threads end when `shared` is gone (but one stuck in libgit2).
    /// A library whose folder's git stopped answering earlier in this
    /// process starts neither: it is not answering.
    pub fn start(shared: &Arc<Shared>) -> Arc<Git> {
        let root = shared.library.root().to_path_buf();
        let stuck = latched(&root);
        let git = Arc::new(Git {
            asked: Mutex::new(Asked {
                again: Some(Instant::now()),
                stuck,
                ..Asked::default()
            }),
            wake: Condvar::new(),
            view: Mutex::new(stuck.then(not_answering)),
            root,
        });
        if stuck {
            return git;
        }
        let (g, s) = (git.clone(), Arc::downgrade(shared));
        let started = std::thread::Builder::new()
            .name("git".into())
            .spawn(move || run(&g, &s));
        if let Err(e) = started {
            eprintln!("panda: git is not read (no thread: {e})");
        }
        let (g, s) = (Arc::downgrade(&git), Arc::downgrade(shared));
        let _ = std::thread::Builder::new()
            .name("git-clock".into())
            .spawn(move || clock(&g, &s));
        git
    }

    /// Something changed that git may see differently: read it again soon.
    pub fn poke(&self) {
        let mut a = lock(&self.asked);
        if a.again.is_none() {
            a.again = Some(Instant::now());
        }
        drop(a);
        self.wake.notify_all();
    }

    /// What the pages were last told; `None` before the first reading.
    pub fn view(&self) -> Option<View> {
        lock(&self.view).clone()
    }

    /// Hands a request to the git thread; its answer comes on the
    /// returned channel (refused at once when git is not answering or too
    /// many wait).
    pub fn ask(&self, work: Work) -> tokio::sync::oneshot::Receiver<Result<Answer, Refusal>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut a = lock(&self.asked);
        if a.stuck {
            let _ = tx.send(Err((ErrorCode::Git, STUCK.to_string())));
        } else if a.jobs.len() >= JOBS_MAX {
            let _ = tx.send(Err((ErrorCode::Git, BUSY.to_string())));
        } else {
            a.jobs.push_back((work, tx));
            drop(a);
            self.wake.notify_all();
        }
        rx
    }

    /// Tells every page `view` if it is not what they were told last.
    fn tell(&self, shared: &Shared, view: View) {
        let mut last = lock(&self.view);
        if last.as_ref() == Some(&view) {
            return;
        }
        // (the first reading of a library in no repository says nothing:
        // a page shows nothing of git until told otherwise, and a page
        // forgets what it was told at each `hello`)
        let silent = last.is_none() && view.state == State::None;
        *last = Some(view.clone());
        drop(last);
        if !silent {
            shared.tell_all(&Message::Git { view });
        }
    }

    /// Not answering from now on: latched for the folder, every request
    /// waiting (and the one under way) refused.
    fn latch(&self, shared: Option<&Shared>) {
        let mut a = lock(&self.asked);
        if a.stuck {
            return;
        }
        a.stuck = true;
        let mut replies: Vec<Reply> = a.jobs.drain(..).map(|(_, r)| r).collect();
        if let Some((_, _, reply)) = a.busy.as_mut()
            && let Some(r) = reply.take()
        {
            replies.push(r);
        }
        drop(a);
        lock(&NOT_ANSWERING).push(self.root.clone());
        for r in replies {
            let _ = r.send(Err((ErrorCode::Git, STUCK.to_string())));
        }
        eprintln!("panda: {} {STUCK}", self.root.display());
        match shared {
            Some(s) => self.tell(s, not_answering()),
            None => *lock(&self.view) = Some(not_answering()),
        }
    }
}

/// What the `git` thread keeps between pieces of work.
#[derive(Default)]
pub struct Reader {
    repo: Option<git::Repo>,
    /// Watches `.git` when it is not in the library (its root above, a
    /// worktree's), for as long as the repository is read.
    watcher: Option<notify::RecommendedWatcher>,
}

/// What the thread does next.
enum Next {
    Job(Work, Reply),
    Read,
    Wait(Duration),
}

fn run(git: &Arc<Git>, shared: &Weak<Shared>) {
    let mut reader = Reader::default();
    let mut last: Option<(Instant, Duration)> = None;
    loop {
        let next = {
            let a = lock(&git.asked);
            if a.stuck {
                return;
            }
            let mut a = a;
            if let Some((work, reply)) = a.jobs.pop_front() {
                Next::Job(work, reply)
            } else if let Some(since) = a.again {
                // gathered, and the gap kept
                let mut ready = since + GATHER;
                if let Some((at, took)) = last {
                    ready = ready.max(at + GAP.max(took * 2));
                }
                let now = Instant::now();
                if ready <= now {
                    Next::Read
                } else {
                    Next::Wait(ready - now)
                }
            } else {
                Next::Wait(Duration::from_secs(30))
            }
        };
        // (the library's state taken for this piece of work, then let go)
        let snapshot = match &next {
            Next::Wait(_) => None,
            _ => match shared.upgrade() {
                Some(s) => Some(Snapshot::of(&s)),
                None => return,
            },
        };
        match next {
            Next::Wait(d) => {
                let a = lock(&git.asked);
                if a.jobs.is_empty() && !a.stuck {
                    drop(
                        git.wake
                            .wait_timeout(a, d)
                            .unwrap_or_else(|e| e.into_inner()),
                    );
                }
                if shared.strong_count() == 0 {
                    return;
                }
            }
            Next::Job(work, reply) => {
                let snapshot = snapshot.unwrap_or_else(|| unreachable!());
                lock(&git.asked).begin(budget(REQUEST_BUDGET), Some(reply));
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    work(&mut reader, &snapshot)
                }))
                .unwrap_or_else(|_| Err((ErrorCode::Git, "The request stopped.".to_string())));
                let reply = lock(&git.asked).busy.take().and_then(|b| b.2);
                if let Some(r) = reply {
                    let _ = r.send(result);
                }
            }
            Next::Read => {
                let snapshot = snapshot.unwrap_or_else(|| unreachable!());
                let started = Instant::now();
                {
                    let mut a = lock(&git.asked);
                    a.again = None;
                    a.begin(budget(READ_BUDGET), None);
                }
                let view = reader.read(&snapshot, git);
                let took = started.elapsed();
                let stuck = {
                    let mut a = lock(&git.asked);
                    a.busy = None;
                    a.stuck
                };
                last = Some((started, took));
                if stuck {
                    return;
                }
                let Some(shared) = shared.upgrade() else {
                    return;
                };
                git.tell(&shared, view);
            }
        }
    }
}

impl Asked {
    /// A piece of work started: its number, its budget, its reply.
    fn begin(&mut self, budget: Duration, reply: Option<Reply>) {
        self.works += 1;
        self.busy = Some((self.works, budget, reply));
    }
}

/// The clock's tick.
const TICK: Duration = Duration::from_millis(250);

/// The clock's count: the ticks it has seen while the same piece of work
/// is under way. Ticks, not the time since the work started: the time goes
/// on while the process is suspended (iOS in the background, a debugger,
/// SIGSTOP, a paused machine), and the clock's sleep is one tick however
/// long that lasts, so a suspension costs one tick, not the budget.
#[derive(Default)]
struct Watch {
    /// The work counted (its number; 0: none).
    work: u64,
    ticks: u32,
}

impl Watch {
    /// One tick, `busy` the work under way (its number and budget):
    /// whether it has gone past its budget.
    fn tick(&mut self, busy: Option<(u64, Duration)>) -> bool {
        let Some((work, budget)) = busy else {
            *self = Watch::default();
            return false;
        };
        if work != self.work {
            *self = Watch { work, ticks: 0 };
        }
        self.ticks += 1;
        TICK * self.ticks >= budget
    }
}

/// Four times a second, whether the work under way has gone past its
/// budget (`Watch`): then the library's git is not answering
/// (`Git::latch`).
fn clock(git: &Weak<Git>, shared: &Weak<Shared>) {
    let mut watch = Watch::default();
    loop {
        std::thread::sleep(TICK);
        let Some(git) = git.upgrade() else {
            return;
        };
        let over = {
            let a = lock(&git.asked);
            if a.stuck {
                return;
            }
            watch.tick(a.busy.as_ref().map(|(n, b, _)| (*n, *b)))
        };
        if over {
            let shared = shared.upgrade();
            git.latch(shared.as_deref());
            return;
        }
        if shared.strong_count() == 0 && lock(&git.asked).busy.is_none() {
            return;
        }
    }
}

impl Reader {
    fn read(&mut self, snapshot: &Snapshot, git: &Arc<Git>) -> View {
        let root = snapshot.root.clone();
        // a file opened alone: nothing of its folder is read
        if snapshot.lone {
            return View::default();
        }
        if snapshot.coordinated {
            // (iOS: the folder's own `.git` only, by its name)
            return match std::fs::symlink_metadata(root.join(".git")) {
                Ok(_) => View {
                    state: State::Off,
                    message: Some(COORDINATED.to_string()),
                    ..View::default()
                },
                Err(_) => View::default(),
            };
        }
        if !snapshot.trusted {
            self.forget();
            return match git::sign_of(&root) {
                Some(_) => View {
                    state: State::Restricted,
                    ..View::default()
                },
                None => View::default(),
            };
        }
        let mut why = None;
        for _ in 0..2 {
            if self.repo.is_none() {
                match git::find(&root) {
                    Found::None => return View::default(),
                    Found::Refused(why) => {
                        return View {
                            state: State::Refused,
                            message: Some(why),
                            ..View::default()
                        };
                    }
                    Found::Repository(r) => {
                        self.watch(&r, &root, git);
                        self.repo = Some(r);
                    }
                }
            }
            let Some(repo) = &self.repo else { continue };
            match repo.head().and_then(|h| repo.marks().map(|m| (h, m))) {
                Ok((head, marks)) => {
                    return View {
                        state: State::Repository,
                        message: None,
                        head: Some(head),
                        marks: Some(marks),
                        above: repo.above(),
                    };
                }
                // (removed, or changed under it: opened again, once)
                Err(e) => {
                    why = Some(e);
                    self.forget();
                }
            }
        }
        match git::find(&root) {
            Found::None => View::default(),
            _ => View {
                state: State::Refused,
                message: Some(match why {
                    Some(w) if w == git::NOT_FILES || w == git::TOO_LARGE => w,
                    _ => "This repository cannot be read now.".to_string(),
                }),
                ..View::default()
            },
        }
    }

    fn forget(&mut self) {
        self.repo = None;
        self.watcher = None;
    }

    /// `.git` watched on its own when the library's watcher does not see
    /// it (outside the library's folder).
    fn watch(&mut self, repo: &git::Repo, root: &Path, git: &Arc<Git>) {
        let outside: Vec<PathBuf> = repo
            .git_folders()
            .into_iter()
            .filter(|d| !d.starts_with(root))
            .collect();
        if outside.is_empty() {
            return;
        }
        let g = Arc::downgrade(git);
        let handler = move |event: notify::Result<notify::Event>| {
            if let Ok(e) = &event
                && matches!(e.kind, notify::EventKind::Access(_))
            {
                return;
            }
            if let Some(g) = g.upgrade() {
                g.poke();
            }
        };
        let config = notify::Config::default().with_follow_symlinks(false);
        match notify::RecommendedWatcher::new(handler, config) {
            Ok(mut w) => {
                for d in &outside {
                    if let Err(e) = w.watch(d, notify::RecursiveMode::Recursive) {
                        eprintln!("panda: {} is not watched ({e})", d.display());
                    }
                }
                self.watcher = Some(w);
            }
            Err(e) => eprintln!("panda: the repository's folder is not watched ({e})"),
        }
    }
}

/// A page of a note's commits (DESIGN, "Git in Panda": the first page
/// is what the History shows before "More").
pub const PAGE: usize = 50;

/// Whether a note's commits follow it through a rename (`git log
/// --follow`; DESIGN, measured).
pub const FOLLOW: bool = true;

/// The repository, for one page's request (on the git thread), where
/// the pages are shown git: a trusted library in a repository, not in a
/// coordinated folder, not a file opened alone. The request's path is
/// checked to be a plain one.
fn for_request(snapshot: &Snapshot, path: &str) -> Result<git::Repo, Refusal> {
    let not = |m: &str| (ErrorCode::Git, m.to_string());
    if !git::plain_path(path) {
        return Err((ErrorCode::OutsideLibrary, "Not a note's name.".to_string()));
    }
    if snapshot.lone {
        return Err(not("A file opened alone is not read in git."));
    }
    if snapshot.coordinated {
        return Err(not(COORDINATED));
    }
    if !snapshot.trusted {
        return Err((
            ErrorCode::Restricted,
            "This library is restricted on this device: Panda does not read its git. Trust it to \
             see its commits."
                .to_string(),
        ));
    }
    match git::find(&snapshot.root) {
        Found::Repository(r) => Ok(r),
        Found::None => Err(not("This library is not in a git repository.")),
        Found::Refused(why) => Err(not(&why)),
    }
}

fn text(bytes: Vec<u8>, what: &str) -> Result<String, Refusal> {
    String::from_utf8(bytes).map_err(|_| (ErrorCode::NotUtf8, format!("{what} is not UTF-8.")))
}

/// `git-base`: the last commit, and the note's text in it.
pub fn base(path: String) -> Work {
    Box::new(move |_, snapshot| {
        let repo = for_request(snapshot, &path)?;
        let head = repo.head().map_err(|e| (ErrorCode::Git, e))?;
        let committed = repo.committed(&path).map_err(|e| (ErrorCode::Git, e))?;
        let text = committed
            .map(|b| text(b, "The note's text in the last commit"))
            .transpose()?;
        Ok(Answer::GitBase {
            commit: head.commit.unwrap_or_default(),
            text,
        })
    })
}

/// `git-log`: a page of a note's commits.
pub fn log(path: String, from: Option<git::Cursor>) -> Work {
    Box::new(move |_, snapshot| {
        if let Some(c) = &from
            && !git::plain_path(&c.path)
        {
            return Err((ErrorCode::OutsideLibrary, "Not a note's name.".to_string()));
        }
        let repo = for_request(snapshot, &path)?;
        let l = repo
            .log(&path, from.as_ref(), PAGE, FOLLOW, PAGE_TIME)
            .map_err(|e| (ErrorCode::Git, e))?;
        Ok(Answer::GitLog {
            commits: l.commits,
            next: l.next,
        })
    })
}

/// `git-show`: the note's text in a commit and in its parent.
pub fn show(path: String, commit: String) -> Work {
    Box::new(move |_, snapshot| {
        let repo = for_request(snapshot, &path)?;
        let (after, before) = repo.show(&commit, &path).map_err(|e| (ErrorCode::Git, e))?;
        Ok(Answer::GitShow {
            shown: true,
            text: after
                .map(|b| text(b, "The note's text in that commit"))
                .transpose()?,
            before: before
                .map(|b| text(b, "The note's text before that commit"))
                .transpose()?,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: Duration = Duration::from_secs(1);

    /// The budget in ticks of the same work: 4 for a second.
    #[test]
    fn the_clock_counts_ticks_of_the_same_work() {
        let mut w = Watch::default();
        assert_eq!(
            (0..4)
                .map(|_| w.tick(Some((1, SECOND))))
                .collect::<Vec<_>>(),
            [false, false, false, true]
        );
    }

    /// A long gap between two ticks (the process suspended: an hour by the
    /// wall's clock) counts once: the tick after it is the next tick.
    #[test]
    fn a_long_gap_between_two_ticks_counts_once() {
        let mut w = Watch::default();
        assert!(!w.tick(Some((1, SECOND))));
        // (suspended here: nothing is counted while the clock sleeps)
        assert!(!w.tick(Some((1, SECOND))));
        assert!(!w.tick(Some((1, SECOND))));
        assert!(w.tick(Some((1, SECOND))));
    }

    /// Another piece of work, or none, starts the count again.
    #[test]
    fn other_work_starts_the_count_again() {
        let mut w = Watch::default();
        for _ in 0..3 {
            assert!(!w.tick(Some((1, SECOND))));
        }
        assert!(!w.tick(Some((2, SECOND))));
        assert!(!w.tick(None));
        for _ in 0..3 {
            assert!(!w.tick(Some((2, SECOND))));
        }
        assert!(w.tick(Some((2, SECOND))));
    }
}

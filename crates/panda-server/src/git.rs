//! Git in Panda (DESIGN, "Git in Panda", "Reading a repository"): the
//! repository around the library seen, on a thread of its own, never the
//! one that answers a key. `panda_core::git` reads it; this tells the
//! pages (`git` events) whenever what they show changes.
//!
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
//! - **A reading that does not end** (a `.gitignore` that is a link to a
//!   named pipe stops libgit2 for good): after [`SLOW`] the pages are told
//!   in words; the thread is not replaced, so at most one is ever stuck.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

use notify::Watcher as _;
use panda_core::git::{self, Found, State, View};
use panda_core::protocol::Message;

use crate::docs::{Refusal, Shared};
use panda_core::protocol::ErrorCode;

/// How long changes are gathered before git is read again.
pub const GATHER: Duration = Duration::from_millis(100);

/// The least time between two readings (DESIGN: what changed in 20,000
/// notes takes 17 to 28 ms, so at most a fifth of a core while
/// a note is saved at every pause in typing).
pub const GAP: Duration = Duration::from_millis(200);

/// After this long, a reading that has not ended is said to the pages.
pub const SLOW: Duration = Duration::from_secs(5);

/// The words for a library iOS's Files coordinates.
pub const COORDINATED: &str = "This library is in a folder the system keeps in sync (iCloud Drive \
     or another provider): Panda leaves its git alone here, as two programs moving .git at once is \
     how repositories break.";

/// The words for a reading that has not ended.
pub const STUCK: &str = "Reading this repository has not ended (a .gitignore or a file its \
     configuration names may be a link to something that never ends, such as a named pipe): git \
     is not shown until Panda is started again.";

#[derive(Default)]
struct Asked {
    /// Something changed since the last reading.
    again: bool,
    /// When the reading under way started.
    busy: Option<Instant>,
    /// The pages were told the reading is slow.
    told_slow: bool,
}

/// The library's git, read on its thread.
pub struct Git {
    asked: Mutex<Asked>,
    wake: Condvar,
    /// What the pages were last told (`None`: nothing read yet).
    view: Mutex<Option<View>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Git {
    /// Starts reading the library of `shared` (on its thread, named `git`,
    /// and a second that only watches the time a reading takes). The
    /// threads end when `shared` is gone.
    pub fn start(shared: &Arc<Shared>) -> Arc<Git> {
        let git = Arc::new(Git {
            asked: Mutex::new(Asked {
                again: true,
                ..Asked::default()
            }),
            wake: Condvar::new(),
            view: Mutex::new(None),
        });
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
        lock(&self.asked).again = true;
        self.wake.notify_all();
    }

    /// What the pages were last told; `None` before the first reading.
    pub fn view(&self) -> Option<View> {
        lock(&self.view).clone()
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
}

/// What the `git` thread keeps between readings.
#[derive(Default)]
struct Reader {
    repo: Option<git::Repo>,
    /// Watches `.git` when it is not in the library (its root above, a
    /// worktree's), for as long as the repository is read.
    watcher: Option<notify::RecommendedWatcher>,
}

fn run(git: &Arc<Git>, shared: &Weak<Shared>) {
    let mut reader = Reader::default();
    let mut last: Option<(Instant, Duration)> = None;
    loop {
        // wait for a change, gather the others, keep the gap
        {
            let mut a = lock(&git.asked);
            while !a.again {
                if shared.strong_count() == 0 {
                    return;
                }
                a = git
                    .wake
                    .wait_timeout(a, Duration::from_secs(30))
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        }
        std::thread::sleep(GATHER);
        if let Some((at, took)) = last {
            let ready = at + GAP.max(took * 2);
            let now = Instant::now();
            if ready > now {
                std::thread::sleep(ready - now);
            }
        }
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let started = Instant::now();
        {
            let mut a = lock(&git.asked);
            a.again = false;
            a.busy = Some(started);
        }
        let view = reader.read(&shared, git);
        let took = started.elapsed();
        {
            let mut a = lock(&git.asked);
            a.busy = None;
            a.told_slow = false;
        }
        last = Some((started, took));
        git.tell(&shared, view);
    }
}

/// Every second, whether a reading has gone on past [`SLOW`]: the pages
/// are told, once.
fn clock(git: &Weak<Git>, shared: &Weak<Shared>) {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let (Some(git), Some(shared)) = (git.upgrade(), shared.upgrade()) else {
            return;
        };
        let slow = {
            let mut a = lock(&git.asked);
            match a.busy {
                Some(t) if t.elapsed() >= SLOW && !a.told_slow => {
                    a.told_slow = true;
                    true
                }
                _ => false,
            }
        };
        if slow {
            eprintln!("panda: {STUCK}");
            git.tell(
                &shared,
                View {
                    state: State::Slow,
                    message: Some(STUCK.to_string()),
                    ..View::default()
                },
            );
        }
    }
}

impl Reader {
    fn read(&mut self, shared: &Shared, git: &Arc<Git>) -> View {
        let library = &shared.library;
        let root = library.root().to_path_buf();
        // a file opened alone: nothing of its folder is read
        if library.lone().is_some() {
            return View::default();
        }
        if library.coordinated().is_some() {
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
        let (trust, _) = shared.trust_now();
        if !trust.trusted {
            self.forget();
            return match git::sign_of(&root) {
                Some(_) => View {
                    state: State::Restricted,
                    ..View::default()
                },
                None => View::default(),
            };
        }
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
                Err(_) => self.forget(),
            }
        }
        match git::find(&root) {
            Found::None => View::default(),
            _ => View {
                state: State::Refused,
                message: Some("This repository cannot be read now.".to_string()),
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

/// The repository, opened for one page's request (on a blocking thread),
/// where the pages are shown git: a trusted library in a repository, not
/// in a coordinated folder, not a file opened alone. The request's path
/// is checked to be a plain one.
pub fn for_request(shared: &Shared, path: &str) -> Result<git::Repo, Refusal> {
    let not = |m: &str| (ErrorCode::Git, m.to_string());
    if !git::plain_path(path) {
        return Err((ErrorCode::OutsideLibrary, "Not a note's name.".to_string()));
    }
    let library = &shared.library;
    if library.lone().is_some() {
        return Err(not("A file opened alone is not read in git."));
    }
    if library.coordinated().is_some() {
        return Err(not(COORDINATED));
    }
    if !shared.trust_now().0.trusted {
        return Err((
            ErrorCode::Restricted,
            "This library is restricted on this device: Panda does not read its git. Trust it to \
             see its commits."
                .to_string(),
        ));
    }
    match git::find(library.root()) {
        Found::Repository(r) => Ok(r),
        Found::None => Err(not("This library is not in a git repository.")),
        Found::Refused(why) => Err(not(&why)),
    }
}

fn text(bytes: Vec<u8>, what: &str) -> Result<String, Refusal> {
    String::from_utf8(bytes).map_err(|_| (ErrorCode::NotUtf8, format!("{what} is not UTF-8.")))
}

/// `git-base`: the last commit, and the note's text in it.
pub fn base(shared: &Shared, path: &str) -> Result<(String, Option<String>), Refusal> {
    let repo = for_request(shared, path)?;
    let head = repo.head().map_err(|e| (ErrorCode::Git, e))?;
    let committed = repo.committed(path).map_err(|e| (ErrorCode::Git, e))?;
    let text = committed
        .map(|b| text(b, "The note's text in the last commit"))
        .transpose()?;
    Ok((head.commit.unwrap_or_default(), text))
}

/// `git-log`: a page of a note's commits.
pub fn log(shared: &Shared, path: &str, from: Option<&git::Cursor>) -> Result<git::Log, Refusal> {
    if let Some(c) = from
        && !git::plain_path(&c.path)
    {
        return Err((ErrorCode::OutsideLibrary, "Not a note's name.".to_string()));
    }
    let repo = for_request(shared, path)?;
    repo.log(path, from, PAGE, FOLLOW)
        .map_err(|e| (ErrorCode::Git, e))
}

/// `git-show`: the note's text in a commit and in its parent.
pub fn show(
    shared: &Shared,
    path: &str,
    commit: &str,
) -> Result<(Option<String>, Option<String>), Refusal> {
    let repo = for_request(shared, path)?;
    let (after, before) = repo.show(commit, path).map_err(|e| (ErrorCode::Git, e))?;
    Ok((
        after
            .map(|b| text(b, "The note's text in that commit"))
            .transpose()?,
        before
            .map(|b| text(b, "The note's text before that commit"))
            .transpose()?,
    ))
}

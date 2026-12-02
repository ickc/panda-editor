//! The bench's two probes of a first opening (`--features bench`, iOS only; never in
//! the shipped build). DESIGN, "The first opening of a
//! library, shown as it happens".
//!
//! **`PANDA_FIRST=MODE`**: the next folder the person picks is not opened
//! as a library; this probe reads it instead, as the first and only reader
//! of it (nothing written in it, no `.panda`, not kept in the recent
//! list), for up to ten minutes, and says folder by folder what each
//! reading gave. The modes, each a way of bringing the folder tree:
//!
//! - `serial`: as Panda does today: one whole walk at the pick, again when
//!   the presenter says the folder itself changed, and again on a return to
//!   the screen.
//! - `again`: the same walk, on one thread, again every second (the
//!   control of the `ask-` modes: they are it, and iOS asked besides).
//! - `threads`: every second a walk whose folders are read by
//!   `PANDA_FIRST_THREADS` threads at once ([`THREADS`] by default).
//! - `ask-download`: `again`, and each folder, as it is first found, given
//!   to `startDownloadingUbiquitousItemAtURL:` (Apple: "If a cloud-based
//!   file or directory has not been downloaded yet, calling this method
//!   starts the download process").
//! - `ask-coordinate`: `again`, and each folder, as it is first found, read
//!   inside a coordinated read of it (no option: Apple's read "blocks
//!   (potentially for a long time) while the file is downloaded"; for a
//!   folder it says nothing), by `PANDA_FIRST_THREADS` threads.
//! - `ask-enumerate`: `again`, and every second Apple's own way of
//!   reading a picked folder (*Providing access to directories*): one
//!   coordinated read of it, and inside it `NSFileManager`'s deep
//!   enumeration with the keys prefetched.
//! - `materialize`: `again`, its thread's policy for dataless files set to
//!   materialize them (`setiopolicy_np`,
//!   `IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES`, `…_ON`; the system's
//!   default is off), so that a reading of a folder iOS has not got may
//!   wait for it.
//!
//! Lines begin with `first-probe:`; folders are named by a number (`F12`:
//! the order they were found in, `F0` the folder picked), never by name.
//!
//! **`PANDA_LIST_SCALE`** (`1`, or the counts separated by commas): in the
//! container's `tmp` (Panda's own disk, no iCloud, in no library), made-up
//! libraries of 2,000, 20,000 and 100,000 small notes in folders of 20,
//! three levels deep, each made, listed three times by `Library::list`
//! (timed, the process's memory before and after), and removed. Lines
//! begin with `list-scale:`.

#![allow(unsafe_code)]

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::os::ios::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_foundation::{
    NSArray, NSDirectoryEnumerationOptions, NSError, NSFileCoordinator,
    NSFileCoordinatorReadingOptions, NSFileManager, NSNumber, NSString, NSURL, NSURLIsDirectoryKey,
    NSURLUbiquitousItemDownloadingStatusCurrent, NSURLUbiquitousItemDownloadingStatusKey,
    NSURLUbiquitousItemIsDownloadingKey,
};
use tauri::{AppHandle, Manager};

use crate::{Log, Shell, ios, lock};

/// `SF_DATALESS` of `<sys/stat.h>`: the item's content (a folder's: its
/// list) is not on the device.
const DATALESS: u32 = 0x4000_0000;
/// The tree is whole when the counts have not moved for this long (the
/// brief's definition).
const STILL: Duration = Duration::from_secs(30);
/// The longest a probe runs.
const LONGEST: Duration = Duration::from_secs(600);
/// A walk at most this often (`again` and the modes built on it).
const EVERY: Duration = Duration::from_secs(1);
/// The threads of `threads` and `ask-coordinate`, unless
/// `PANDA_FIRST_THREADS` says otherwise: past 8 a walk of 20,000 notes in
/// 1,000 folders stops getting faster in the simulator (DESIGN's table).
pub const THREADS: usize = 8;

/// `<sys/resource.h>`'s (public, documented in `setiopolicy_np(3)`)
const IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES: i32 = 3;
const IOPOL_SCOPE_PROCESS: i32 = 0;
const IOPOL_SCOPE_THREAD: i32 = 1;
const IOPOL_MATERIALIZE_DATALESS_FILES_ON: i32 = 2;

unsafe extern "C" {
    fn getiopolicy_np(iotype: i32, scope: i32) -> i32;
    fn setiopolicy_np(iotype: i32, scope: i32, policy: i32) -> i32;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Serial,
    Again,
    Threads,
    Download,
    Coordinate,
    Enumerate,
    Materialize,
}

impl Mode {
    fn of(s: &str) -> Option<Mode> {
        Some(match s {
            "serial" => Mode::Serial,
            "again" => Mode::Again,
            "threads" => Mode::Threads,
            "ask-download" => Mode::Download,
            "ask-coordinate" => Mode::Coordinate,
            "ask-enumerate" => Mode::Enumerate,
            "materialize" => Mode::Materialize,
            _ => return None,
        })
    }
}

/// One reading of a folder (`read_dir`, and each file's `lstat`).
#[derive(Clone, Default, PartialEq, Eq)]
struct Reading {
    /// Folders and files in it whose names do not begin with `.`.
    dirs: usize,
    files: usize,
    /// Files whose content is on the device (no `SF_DATALESS`).
    here: usize,
    /// Names that begin with `.`, and of them the `.icloud` placeholders
    /// of older systems.
    hidden: usize,
    placeholders: usize,
    error: Option<String>,
    /// The folder's own flags (`st_flags`), just before the reading.
    flags: u32,
}

impl Reading {
    fn names(&self) -> usize {
        self.dirs + self.files
    }
}

struct Folder {
    depth: usize,
    parent: usize,
    path: PathBuf,
    last: Option<Reading>,
    /// Seconds since the pick: found; first read with a name in it.
    seen: f64,
    content: Option<f64>,
    /// What it said of itself the first time it was read empty, before any
    /// name came: dataless, and its status.
    empty: Option<(bool, String)>,
}

#[derive(Default)]
struct Tree {
    folders: Vec<Folder>,
    ids: HashMap<PathBuf, usize>,
}

#[derive(Default)]
struct Signal {
    /// A walk is asked for (`serial`: the folder changed, or back on the
    /// screen).
    told: Option<&'static str>,
    ended: bool,
}

#[derive(Default)]
struct Asked {
    count: usize,
    refused: usize,
    ms: f64,
    slowest: f64,
}

struct Probe {
    mode: Mode,
    threads: usize,
    root: PathBuf,
    began: Instant,
    log: Log,
    tree: Mutex<Tree>,
    signal: Mutex<Signal>,
    wake: Condvar,
    passes: AtomicUsize,
    notices: AtomicUsize,
    asked: Mutex<Asked>,
    /// (`ask-coordinate`) folders to ask about, and its threads' wake
    asks: Mutex<VecDeque<usize>>,
    ask_wake: Condvar,
}

/// The probe's presenter on the folder, while it runs: taken away when
/// Panda leaves the screen and registered again when it is back, as the
/// libraries' are ([`screen`]).
static WATCHING: Mutex<Option<(Arc<ios::Watching>, Arc<Probe>)>> = Mutex::new(None);
/// The next pick is the probe's: once a launch.
static TAKEN: AtomicBool = AtomicBool::new(false);

/// What a pick gives, before Panda opens it: with `PANDA_FIRST` set, the
/// first folder picked since the launch goes to the probe (on a thread of
/// its own, its access held until the probe ends) and `None` comes back:
/// it is not opened. Otherwise the grant, untouched.
pub fn take(app: &AppHandle, granted: ios::Granted) -> Option<ios::Granted> {
    let Some(mode) = std::env::var("PANDA_FIRST").ok() else {
        return Some(granted);
    };
    if TAKEN.swap(true, Ordering::SeqCst) {
        return Some(granted);
    }
    begin(app, &mode, granted);
    None
}

/// In the simulator (no picker to tap): `PANDA_FIRST_AT=FOLDER` at launch
/// takes that folder as picked (made with `PANDA_FIRST_NOTES` made-up
/// notes, 900 by default, when it is not there).
pub fn at_launch(app: &AppHandle) {
    let (Ok(mode), Some(at)) = (
        std::env::var("PANDA_FIRST"),
        std::env::var_os("PANDA_FIRST_AT"),
    ) else {
        return;
    };
    let at = PathBuf::from(at);
    let log = app.state::<Shell>().log.clone();
    if !at.exists() {
        let n = std::env::var("PANDA_FIRST_NOTES")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(900);
        let t = Instant::now();
        let made = made_up(&at, n);
        log.say(&format!(
            "first-probe: the folder made: {made} folders, {n} notes, in {:.1} s",
            t.elapsed().as_secs_f64()
        ));
    }
    match ios::granted_path(&at) {
        Ok(g) => {
            TAKEN.store(true, Ordering::SeqCst);
            begin(app, &mode, g);
        }
        Err(e) => log.say(&format!("first-probe: PANDA_FIRST_AT not granted: {e}")),
    }
}

/// Panda leaves the screen (`on` false) or is back: the probe's presenter
/// taken away or registered again (iOS may end an application that is
/// suspended with one), and `serial` walks again on a return, as Panda
/// does.
pub fn screen(on: bool) {
    let held = lock(&WATCHING).clone();
    if let Some((watching, probe)) = held {
        watching.set(on);
        probe.say(&format!(
            "first-probe: {} at {:.1} s",
            if on {
                "back on the screen"
            } else {
                "off the screen"
            },
            probe.at()
        ));
        if on {
            probe.tell("back");
        }
    }
}

fn begin(app: &AppHandle, mode: &str, granted: ios::Granted) {
    let log = app.state::<Shell>().log.clone();
    let Some(m) = Mode::of(mode) else {
        log.say(&format!(
            "first-probe: no mode {mode:?} (serial, again, threads, ask-download, ask-coordinate, ask-enumerate, materialize): nothing done"
        ));
        return;
    };
    let threads = std::env::var("PANDA_FIRST_THREADS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(THREADS);
    let root = granted
        .path
        .canonicalize()
        .unwrap_or_else(|_| granted.path.clone());
    let probe = Arc::new(Probe {
        mode: m,
        threads,
        root,
        began: Instant::now(),
        log,
        tree: Mutex::new(Tree::default()),
        signal: Mutex::new(Signal::default()),
        wake: Condvar::new(),
        passes: AtomicUsize::new(0),
        notices: AtomicUsize::new(0),
        asked: Mutex::new(Asked::default()),
        asks: Mutex::new(VecDeque::new()),
        ask_wake: Condvar::new(),
    });
    let mode = mode.to_string();
    std::thread::spawn(move || {
        probe.run(&mode);
        // (the folder's access let go only now)
        drop(granted);
    });
}

impl Probe {
    fn at(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    fn say(&self, line: &str) {
        self.log.say(line);
    }

    fn tell(&self, why: &'static str) {
        let mut s = lock(&self.signal);
        if s.told.is_none() {
            s.told = Some(why);
        }
        self.wake.notify_all();
    }

    fn ended(&self) -> bool {
        lock(&self.signal).ended
    }

    fn end(&self) {
        lock(&self.signal).ended = true;
        self.wake.notify_all();
        self.ask_wake.notify_all();
    }

    fn run(self: &Arc<Self>, mode: &str) {
        // SAFETY: two calls of libSystem's, which take and give integers
        let (process, thread) = unsafe {
            (
                getiopolicy_np(
                    IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES,
                    IOPOL_SCOPE_PROCESS,
                ),
                getiopolicy_np(
                    IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES,
                    IOPOL_SCOPE_THREAD,
                ),
            )
        };
        self.say(&format!(
            "first-probe: began, mode {mode}, {} threads; in iCloud Drive: {}; the folder's status: {}; dataless policy: process {process}, thread {thread} (0 default, 1 off, 2 on)",
            if matches!(self.mode, Mode::Threads | Mode::Coordinate) {
                self.threads
            } else {
                1
            },
            NSFileManager::defaultManager().isUbiquitousItemAtURL(&url(&self.root)),
            status(&self.root)
        ));
        if self.mode == Mode::Materialize {
            // SAFETY: as above
            let r = unsafe {
                setiopolicy_np(
                    IOPOL_TYPE_VFS_MATERIALIZE_DATALESS_FILES,
                    IOPOL_SCOPE_THREAD,
                    IOPOL_MATERIALIZE_DATALESS_FILES_ON,
                )
            };
            self.say(&format!(
                "first-probe: the walk's thread set to materialize dataless files: {}",
                if r == 0 {
                    "done".to_string()
                } else {
                    format!("refused ({})", std::io::Error::last_os_error())
                }
            ));
        }
        // the folder itself, found at the pick
        {
            let mut t = lock(&self.tree);
            t.ids.insert(self.root.clone(), 0);
            t.folders.push(Folder {
                depth: 0,
                parent: 0,
                path: self.root.clone(),
                last: None,
                seen: 0.0,
                content: None,
                empty: None,
            });
        }
        // a presenter on it, as Panda's opening registers one
        let heard = {
            let probe = Arc::downgrade(self);
            Box::new(move |what: &'static str, _: Vec<PathBuf>| {
                if let Some(p) = probe.upgrade() {
                    p.notices.fetch_add(1, Ordering::Relaxed);
                    if what == "folder" {
                        p.tell("the folder changed");
                    }
                }
            })
        };
        let watching = Arc::new(ios::present(&self.root, heard));
        *lock(&WATCHING) = Some((watching.clone(), self.clone()));
        let mut helpers = Vec::new();
        {
            let p = self.clone();
            helpers.push(std::thread::spawn(move || p.sample()));
        }
        match self.mode {
            Mode::Coordinate => {
                for _ in 0..self.threads {
                    let p = self.clone();
                    helpers.push(std::thread::spawn(move || p.coordinating()));
                }
            }
            Mode::Enumerate => {
                let p = self.clone();
                helpers.push(std::thread::spawn(move || p.enumerating()));
            }
            _ => {}
        }
        self.found(&[0]);
        let mut why = "the pick";
        while !self.ended() {
            let t = Instant::now();
            let pass = self.passes.fetch_add(1, Ordering::SeqCst) + 1;
            let read = if self.mode == Mode::Threads {
                self.walk_threads(pass)
            } else {
                self.walk(pass)
            };
            self.say(&format!(
                "first-probe: walk {pass} ({why}) at {:.1} s: {read} folders read in {:.1} ms",
                self.at() - t.elapsed().as_secs_f64(),
                t.elapsed().as_secs_f64() * 1000.0,
            ));
            let mut s = lock(&self.signal);
            if self.mode == Mode::Serial {
                // until the folder changes, Panda comes back, or the end
                while s.told.is_none() && !s.ended {
                    s = self.wake.wait(s).unwrap_or_else(|e| e.into_inner());
                }
                why = s.told.take().unwrap_or("the end");
            } else {
                while !s.ended {
                    let Some(left) = EVERY.checked_sub(t.elapsed()) else {
                        break;
                    };
                    s = self
                        .wake
                        .wait_timeout(s, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
                s.told = None;
                why = "a second on";
            }
        }
        watching.set(false);
        *lock(&WATCHING) = None;
        for h in helpers {
            let _ = h.join();
        }
        self.summary();
        self.say("first-probe: done");
    }

    /// One walk of the tree from the folder picked, on this thread: each
    /// folder read, the folders in it read after it. How many were read.
    fn walk(&self, pass: usize) -> usize {
        let mut queue = VecDeque::from([0]);
        let mut read = 0;
        while let Some(id) = queue.pop_front() {
            if self.ended() {
                break;
            }
            queue.extend(self.read(id, pass));
            read += 1;
        }
        read
    }

    /// [`Probe::walk`] with its folders read by `threads` threads at once.
    fn walk_threads(&self, pass: usize) -> usize {
        // the folders waiting, and how many are being read
        let work = Mutex::new((VecDeque::from([0]), 0usize, 0usize));
        let more = Condvar::new();
        std::thread::scope(|s| {
            for _ in 0..self.threads {
                s.spawn(|| {
                    loop {
                        let id = {
                            let mut w = lock(&work);
                            loop {
                                if self.ended() {
                                    w.0.clear();
                                }
                                if let Some(id) = w.0.pop_front() {
                                    w.1 += 1;
                                    break Some(id);
                                }
                                if w.1 == 0 {
                                    break None;
                                }
                                w = more.wait(w).unwrap_or_else(|e| e.into_inner());
                            }
                        };
                        let Some(id) = id else {
                            more.notify_all();
                            return;
                        };
                        let subs = self.read(id, pass);
                        let mut w = lock(&work);
                        w.0.extend(subs);
                        w.1 -= 1;
                        w.2 += 1;
                        more.notify_all();
                    }
                });
            }
        });
        work.into_inner().unwrap_or_else(|e| e.into_inner()).2
    }

    /// The folder `id` read, what it gave kept (and said when it differs
    /// from its last reading), the folders new in it found
    /// ([`Probe::found`]); the folders in it.
    fn read(&self, id: usize, pass: usize) -> Vec<usize> {
        let (path, before) = {
            let t = lock(&self.tree);
            let f = &t.folders[id];
            (f.path.clone(), f.last.clone())
        };
        let (r, subs, ms) = read_folder(&path);
        let changed = before.as_ref() != Some(&r);
        // (asked of iOS only when it is said: 2 to 3 ms an item)
        let status = changed.then(|| status(&path));
        let at = self.at();
        let mut new = Vec::new();
        let mut inside = Vec::new();
        let mut t = lock(&self.tree);
        let depth = t.folders[id].depth;
        for s in subs {
            let sid = match t.ids.get(&s) {
                Some(sid) => *sid,
                None => {
                    let sid = t.folders.len();
                    t.ids.insert(s.clone(), sid);
                    t.folders.push(Folder {
                        depth: depth + 1,
                        parent: id,
                        path: s,
                        last: None,
                        seen: at,
                        content: None,
                        empty: None,
                    });
                    new.push(sid);
                    sid
                }
            };
            inside.push(sid);
        }
        let f = &mut t.folders[id];
        if r.names() > 0 && f.content.is_none() {
            f.content = Some(at);
        }
        if r.names() == 0 && r.error.is_none() && f.content.is_none() && f.empty.is_none() {
            f.empty = Some((r.flags & DATALESS != 0, status.clone().unwrap_or_default()));
        }
        let parent = f.parent;
        f.last = Some(r.clone());
        drop(t);
        if changed {
            self.say(&format!(
                "first-probe: F{id} (depth {depth}, in F{parent}) walk {pass} at {at:.1} s: read in {ms:.1} ms: {} names ({} folders, {} files, {} here; {} hidden, {} .icloud); flags {:#x}{}; {}{}",
                r.names(),
                r.dirs,
                r.files,
                r.here,
                r.hidden,
                r.placeholders,
                r.flags,
                if r.flags & DATALESS != 0 {
                    " (dataless)"
                } else {
                    ""
                },
                status.unwrap_or_default(),
                r.error.map(|e| format!("; error: {e}")).unwrap_or_default()
            ));
        }
        self.found(&new);
        inside
    }

    /// Folders found for the first time: asked of iOS, in the `ask-` modes
    /// that ask folder by folder.
    fn found(&self, ids: &[usize]) {
        match self.mode {
            Mode::Download => {
                let fm = NSFileManager::defaultManager();
                for id in ids {
                    let path = lock(&self.tree).folders[*id].path.clone();
                    let t = Instant::now();
                    let r = fm.startDownloadingUbiquitousItemAtURL_error(&url(&path));
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    self.count(ms, r.is_err());
                    self.say(&format!(
                        "first-probe: F{id} asked to download at {:.1} s, in {ms:.1} ms: {}",
                        self.at(),
                        r.map_or_else(|e| refused(&e), |()| "taken".into())
                    ));
                }
            }
            Mode::Coordinate => {
                lock(&self.asks).extend(ids);
                self.ask_wake.notify_all();
            }
            _ => {}
        }
    }

    fn count(&self, ms: f64, refused: bool) {
        let mut a = lock(&self.asked);
        a.count += 1;
        a.refused += usize::from(refused);
        a.ms += ms;
        a.slowest = a.slowest.max(ms);
    }

    /// (`ask-coordinate`, on each of its threads) each folder found read
    /// inside a coordinated read of it.
    fn coordinating(&self) {
        loop {
            let id = {
                let mut q = lock(&self.asks);
                loop {
                    if self.ended() {
                        return;
                    }
                    if let Some(id) = q.pop_front() {
                        break id;
                    }
                    q = self
                        .ask_wake
                        .wait_timeout(q, EVERY)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
            };
            let path = lock(&self.tree).folders[id].path.clone();
            let t = Instant::now();
            let mut granted_ms = None;
            let mut names = None;
            let r = coordinated_read(&path, &mut |at| {
                granted_ms = Some(t.elapsed().as_secs_f64() * 1000.0);
                names = Some(std::fs::read_dir(at).map(|r| r.count()));
            });
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            self.count(ms, r.is_err());
            self.say(&format!(
                "first-probe: F{id} asked by a coordinated read at {:.1} s: {}",
                self.at(),
                match (r, granted_ms, names) {
                    (Err(e), _, _) => format!("refused after {ms:.1} ms: {e}"),
                    (Ok(()), Some(g), Some(Ok(n))) =>
                        format!("granted after {g:.1} ms, {n} names inside, {ms:.1} ms in all"),
                    (Ok(()), Some(g), Some(Err(e))) =>
                        format!("granted after {g:.1} ms, not read inside: {e}"),
                    _ => format!("its block not run, {ms:.1} ms"),
                }
            ));
        }
    }

    /// (`ask-enumerate`) every second, Apple's way of reading a picked
    /// folder: a coordinated read of it, and inside it the deep
    /// enumeration with the keys prefetched; its counts said.
    fn enumerating(&self) {
        let mut k = 0;
        while !self.ended() {
            k += 1;
            let t = Instant::now();
            let mut counts = None;
            let r = coordinated_read(&self.root, &mut |at| counts = Some(enumerate(at)));
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            self.count(ms, r.is_err());
            self.say(&format!(
                "first-probe: enumeration {k} at {:.1} s, {ms:.1} ms: {}",
                self.at() - ms / 1000.0,
                match (r, counts) {
                    (Err(e), _) => format!("refused: {e}"),
                    (Ok(()), Some(Some((dirs, files, current)))) =>
                        format!("{dirs} folders, {files} files ({current} current)"),
                    (Ok(()), Some(None)) => "no enumerator".into(),
                    (Ok(()), None) => "its block not run".into(),
                }
            ));
            let mut s = lock(&self.signal);
            while !s.ended {
                let Some(left) = EVERY.checked_sub(t.elapsed()) else {
                    break;
                };
                s = self
                    .wake
                    .wait_timeout(s, left)
                    .unwrap_or_else(|e| e.into_inner())
                    .0;
            }
        }
    }

    /// The counts now: folders known, read with a name in them; files
    /// known, here.
    fn counts(&self) -> (usize, usize, usize, usize) {
        let t = lock(&self.tree);
        let mut c = (t.folders.len(), 0, 0, 0);
        for r in t.folders.iter().filter_map(|f| f.last.as_ref()) {
            c.1 += usize::from(r.names() > 0);
            c.2 += r.files;
            c.3 += r.here;
        }
        c
    }

    /// A line every second; the end when the counts have not moved for
    /// [`STILL`] (with a file known: an empty listing at first is iOS not
    /// having it yet), or after [`LONGEST`].
    fn sample(&self) {
        let mut last = self.counts();
        let mut moved = 0.0;
        let mut tick = 0u64;
        loop {
            tick += 1;
            let next = Duration::from_secs(tick);
            {
                let mut s = lock(&self.signal);
                while !s.ended {
                    let Some(left) = next.checked_sub(self.began.elapsed()) else {
                        break;
                    };
                    s = self
                        .wake
                        .wait_timeout(s, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
                if s.ended {
                    return;
                }
            }
            let at = self.at();
            let c = self.counts();
            if c != last {
                last = c;
                moved = at;
            }
            self.say(&format!(
                "first-probe: at {at:.0} s: folders {} known, {} with content; files {} known, {} here; walks {}, notices {}",
                c.0,
                c.1,
                c.2,
                c.3,
                self.passes.load(Ordering::Relaxed),
                self.notices.load(Ordering::Relaxed)
            ));
            if c.2 > 0 && at - moved >= STILL.as_secs_f64() {
                self.say(&format!(
                    "first-probe: whole at {moved:.1} s (nothing moved for {} s): folders {}, files {}, {} here",
                    STILL.as_secs(),
                    c.0,
                    c.2,
                    c.3
                ));
                self.end();
                return;
            }
            if self.began.elapsed() >= LONGEST {
                self.say(&format!(
                    "first-probe: not whole after {} s (last moved at {moved:.1} s)",
                    LONGEST.as_secs()
                ));
                self.end();
                return;
            }
        }
    }

    fn summary(&self) {
        let (folders, with, files, here) = self.counts();
        let t = lock(&self.tree);
        let mut waits: Vec<f64> = t
            .folders
            .iter()
            .filter_map(|f| f.content.map(|c| c - f.seen))
            .collect();
        waits.sort_by(f64::total_cmp);
        let mut arrived: Vec<f64> = t.folders.iter().filter_map(|f| f.content).collect();
        arrived.sort_by(f64::total_cmp);
        let q = |v: &[f64], f: f64| {
            v.get(((v.len() as f64 - 1.0) * f) as usize)
                .copied()
                .unwrap_or(0.0)
        };
        let mut empty_then: BTreeMap<String, usize> = BTreeMap::new();
        let mut still_empty: BTreeMap<String, usize> = BTreeMap::new();
        for f in &t.folders {
            let Some((dataless, status)) = &f.empty else {
                continue;
            };
            let key = format!("dataless {dataless}, {status}");
            if f.content.is_some() {
                *empty_then.entry(key).or_default() += 1;
            } else {
                *still_empty.entry(key).or_default() += 1;
            }
        }
        let deepest = t.folders.iter().map(|f| f.depth).max().unwrap_or(0);
        drop(t);
        self.say(&format!(
            "first-probe: summary: walks {}, notices {}; folders {folders} (deepest {deepest}), {with} with content; files {files}, {here} here",
            self.passes.load(Ordering::Relaxed),
            self.notices.load(Ordering::Relaxed)
        ));
        self.say(&format!(
            "first-probe: a folder's first name came at: first {:.1} s, median {:.1} s, 90% {:.1} s, last {:.1} s; after it was found: median {:.1} s, slowest {:.1} s",
            q(&arrived, 0.0),
            q(&arrived, 0.5),
            q(&arrived, 0.9),
            q(&arrived, 1.0),
            q(&waits, 0.5),
            q(&waits, 1.0)
        ));
        self.say(&format!(
            "first-probe: read empty, then names came: {empty_then:?}; read empty to the end: {still_empty:?}"
        ));
        let a = lock(&self.asked);
        if a.count > 0 {
            self.say(&format!(
                "first-probe: asked {} times, {} refused, {:.0} ms in all, slowest {:.1} ms",
                a.count, a.refused, a.ms, a.slowest
            ));
        }
    }
}

/// The folder `dir` read (`read_dir`, and `lstat` of each file for its
/// flags), its own flags read just before; what it gave, the folders in
/// it, and the milliseconds it took.
fn read_folder(dir: &Path) -> (Reading, Vec<PathBuf>, f64) {
    let t = Instant::now();
    let mut r = Reading {
        flags: std::fs::symlink_metadata(dir).map_or(0, |m| m.st_flags()),
        ..Reading::default()
    };
    let mut subs = Vec::new();
    match std::fs::read_dir(dir) {
        Err(e) => r.error = Some(e.to_string()),
        Ok(entries) => {
            for e in entries {
                let Ok(e) = e else {
                    r.error = Some("an entry could not be read".into());
                    continue;
                };
                let name = e.file_name();
                let name = name.to_string_lossy();
                if name.starts_with('.') {
                    r.hidden += 1;
                    r.placeholders += usize::from(name.ends_with(".icloud"));
                    continue;
                }
                if e.file_type().is_ok_and(|t| t.is_dir()) {
                    r.dirs += 1;
                    subs.push(e.path());
                } else {
                    r.files += 1;
                    if e.metadata().is_ok_and(|m| m.st_flags() & DATALESS == 0) {
                        r.here += 1;
                    }
                }
            }
        }
    }
    (r, subs, t.elapsed().as_secs_f64() * 1000.0)
}

fn url(p: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()))
}

fn refused(e: &NSError) -> String {
    format!(
        "refused ({} {}: {})",
        e.domain(),
        e.code(),
        e.localizedDescription()
    )
}

/// What iOS says of the item at `p`: its download status
/// (`NSURLUbiquitousItemDownloadingStatusKey`: `NotDownloaded`,
/// `Downloaded`, `Current`, or none: not an item of iCloud's) and whether
/// it is downloading (`NSURLUbiquitousItemIsDownloadingKey`).
fn status(p: &Path) -> String {
    // SAFETY: Foundation's constants, read only
    let (key, downloading) = unsafe {
        (
            NSURLUbiquitousItemDownloadingStatusKey,
            NSURLUbiquitousItemIsDownloadingKey,
        )
    };
    let keys = NSArray::from_slice(&[key, downloading]);
    match url(p).resourceValuesForKeys_error(&keys) {
        Err(e) => format!("status: {}", refused(&e)),
        Ok(v) => {
            let s = v
                .objectForKey(key)
                .and_then(|v| v.downcast_ref::<NSString>().map(|s| s.to_string()))
                .map_or_else(
                    || "none".to_string(),
                    |s| s.replace("NSURLUbiquitousItemDownloadingStatus", ""),
                );
            let d = v
                .objectForKey(downloading)
                .and_then(|v| v.downcast_ref::<NSNumber>().map(|n| n.boolValue()))
                .map_or("none", |b| if b { "yes" } else { "no" });
            format!("status {s}, downloading {d}")
        }
    }
}

/// A coordinated read of `item` (no option, no presenter: the probe's own
/// presenter takes no message that waits), `read` run inside it with the
/// path to use.
fn coordinated_read(item: &Path, read: &mut dyn FnMut(&Path)) -> Result<(), String> {
    let read = std::cell::RefCell::new(read);
    let block = RcBlock::new(|u: NonNull<NSURL>| {
        // SAFETY: the coordinator hands a valid URL for the block's time
        let at = unsafe { u.as_ref() }
            .path()
            .map(|s| PathBuf::from(s.to_string()))
            .unwrap_or_default();
        (read.borrow_mut())(&at);
    });
    let mut e: Option<Retained<NSError>> = None;
    NSFileCoordinator::initWithFilePresenter(NSFileCoordinator::alloc(), None)
        .coordinateReadingItemAtURL_options_error_byAccessor(
            &url(item),
            NSFileCoordinatorReadingOptions::empty(),
            Some(&mut e),
            &block,
        );
    drop(block);
    e.map_or(Ok(()), |e| Err(refused(&e)))
}

/// `NSFileManager`'s deep enumeration of `dir`, hidden names skipped, with
/// whether each is a folder and its download status prefetched: folders,
/// files, files current. `None`: no enumerator.
fn enumerate(dir: &Path) -> Option<(usize, usize, usize)> {
    // SAFETY: Foundation's constants, read only
    let (is_dir, key, current) = unsafe {
        (
            NSURLIsDirectoryKey,
            NSURLUbiquitousItemDownloadingStatusKey,
            NSURLUbiquitousItemDownloadingStatusCurrent,
        )
    };
    let keys = NSArray::from_slice(&[is_dir, key]);
    let e = NSFileManager::defaultManager()
        .enumeratorAtURL_includingPropertiesForKeys_options_errorHandler(
            &url(dir),
            Some(&keys),
            NSDirectoryEnumerationOptions::SkipsHiddenFiles,
            None,
        )?;
    let (mut dirs, mut files, mut here) = (0, 0, 0);
    while let Some(u) = e.nextObject() {
        let Ok(v) = u.resourceValuesForKeys_error(&keys) else {
            files += 1;
            continue;
        };
        let folder = v
            .objectForKey(is_dir)
            .and_then(|v| v.downcast_ref::<NSNumber>().map(|n| n.boolValue()))
            .unwrap_or(false);
        if folder {
            dirs += 1;
        } else {
            files += 1;
            let is_current = v
                .objectForKey(key)
                .and_then(|v| {
                    v.downcast_ref::<NSString>()
                        .map(|s| s.isEqualToString(current))
                })
                // (no status: not an item of iCloud's, so on the device)
                .unwrap_or(true);
            here += usize::from(is_current);
        }
    }
    Some((dirs, files, here))
}

// ---- where a plain listing stops being quick (question 3)

/// Made-up notes, `n` of them, 20 a folder in a tree three levels deep
/// under `dir` (each folder holding as many folders as the count needs:
/// `b + b² + b³` folders at least `n / 20`), each note about 200 bytes.
/// How many folders.
fn made_up(dir: &Path, n: usize) -> usize {
    let need = n.div_ceil(20).max(1);
    let mut b = 1;
    while b + b * b + b * b * b < need {
        b += 1;
    }
    let mut folders = Vec::new();
    for i in 0..b {
        let one = dir.join(format!("Folder {i}"));
        folders.push(one.clone());
        for j in 0..b {
            let two = one.join(format!("Folder {i}.{j}"));
            folders.push(two.clone());
            for k in 0..b {
                folders.push(two.join(format!("Folder {i}.{j}.{k}")));
            }
        }
    }
    // (breadth first: the notes fill the upper levels first)
    folders.sort_by_key(|p| p.components().count());
    folders.truncate(need);
    let _ = std::fs::create_dir_all(dir);
    for (i, f) in folders.iter().enumerate() {
        let _ = std::fs::create_dir_all(f);
        for j in 0..20 {
            let k = i * 20 + j;
            if k >= n {
                break;
            }
            let _ = std::fs::write(
                f.join(format!("note {k}.md")),
                format!(
                    "# Note {k}\n\nMade up by the bench, a note of about two hundred bytes, \
                     with a [link](note {}.md) and a few words more to fill it.\n",
                    (k + 1) % n
                ),
            );
        }
    }
    folders.len()
}

/// `PANDA_LIST_SCALE` at launch: each count's library made in the
/// container's `tmp/panda-list-scale` (Panda's own disk, in no library:
/// the libraries that run do not list it), listed three times, removed.
pub fn scale(app: &AppHandle) {
    let Ok(asked) = std::env::var("PANDA_LIST_SCALE") else {
        return;
    };
    let counts: Vec<usize> = if asked == "1" {
        vec![2_000, 20_000, 100_000]
    } else {
        asked
            .split(',')
            .filter_map(|s| s.trim().parse().ok())
            .collect()
    };
    let log = app.state::<Shell>().log.clone();
    let dir =
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("tmp/panda-list-scale");
    std::thread::spawn(move || {
        // (after the launch's own listing)
        std::thread::sleep(Duration::from_secs(5));
        for n in counts {
            let _ = std::fs::remove_dir_all(&dir);
            let t = Instant::now();
            let folders = made_up(&dir, n);
            log.say(&format!(
                "list-scale: {n} notes in {folders} folders made in {:.1} s; memory {}",
                t.elapsed().as_secs_f64(),
                ios::memory()
            ));
            match panda_core::library::Library::open(&dir) {
                Err(e) => log.say(&format!("list-scale: {n}: not opened: {e}")),
                Ok(library) => {
                    for k in 1..=3 {
                        let before = ios::memory();
                        let t = Instant::now();
                        let listed = library.list();
                        let ms = t.elapsed().as_secs_f64() * 1000.0;
                        let after = ios::memory();
                        log.say(&format!(
                            "list-scale: {n}: listing {k} in {ms:.0} ms: {}; memory before: {before}; after (the listing held): {after}",
                            match &listed {
                                Ok(l) => format!("{} files, {} folders", l.files.len(), l.folders.len()),
                                Err(e) => format!("failed: {e}"),
                            }
                        ));
                        drop(listed);
                    }
                }
            }
            let t = Instant::now();
            let gone = std::fs::remove_dir_all(&dir);
            log.say(&format!(
                "list-scale: {n}: removed in {:.1} s{}; memory {}",
                t.elapsed().as_secs_f64(),
                gone.err()
                    .map(|e| format!(" (not all: {e})"))
                    .unwrap_or_default(),
                ios::memory()
            ));
        }
        log.say("list-scale: done");
    });
}

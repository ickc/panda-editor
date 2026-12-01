//! The system's file coordination for a folder the person picked (DESIGN,
//! "Coordinated reads and saves"): `panda_core::coordinated::Coordinator`
//! filled with Foundation's `NSFileCoordinator`, through Apple's own calls
//! (objc2's bindings). Only for picked folders: Panda's own folder in its
//! container is never coordinated (nothing else writes there but the Files
//! app, and the core's plain way is tested there).
//!
//! - **One coordinator a call**, made on the calling thread (a blocking
//!   thread of the server's, never the main thread) and dropped after it:
//!   Apple, "Instances of NSFileCoordinator are meant to be used on a
//!   per-file-operation basis", and "each file coordinator object you
//!   create should be used on a single thread only".
//! - **Made with the library's file presenter** (`initWithFilePresenter:`):
//!   Apple, that presenter "does not receive notifications about those
//!   operations". So Panda's own saves are not heard back as changes from
//!   outside, and the coordinator never waits on Panda's presenter: no
//!   deadlock with it, whatever its queue is doing. (The presenter takes no
//!   message with a completion handler either: `ios.rs`.)
//! - **Never nested**: the core never calls the coordinator inside an
//!   accessor (`panda_core::coordinated`; Apple: "do not nest calls to file
//!   coordinator methods inside the block").
//! - **The options**: a read with none (it waits while iCloud downloads the
//!   file: Apple, "this method blocks (potentially for a long time) while
//!   the file is downloaded"); a write "for replacing" (Apple: "Use this
//!   method when the moving or creating an item should replace any item
//!   currently stored at that location. To avoid a race condition, use it
//!   regardless of whether an item is actually in the way"); a move "for
//!   moving" the item and "for replacing" where it goes, the presenters
//!   told with `itemAtURL:willMoveToURL:` and `itemAtURL:didMoveToURL:`.
//! - **Not downloaded** (`remote`): `NSURLUbiquitousItemDownloadingStatusKey`
//!   not `…Current`, asked only in a folder of iCloud Drive
//!   (`isUbiquitousItemAtURL:` of the library, once); elsewhere no file is
//!   remote and nothing is asked. `fetch`: `startDownloadingUbiquitousItemAtURL:`.
//!
//! Public API only.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::Mutex;
use std::time::Instant;

use block2::RcBlock;
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::{
    NSArray, NSError, NSFileCoordinator, NSFileCoordinatorReadingOptions,
    NSFileCoordinatorWritingOptions, NSFileManager, NSString, NSURL,
    NSURLUbiquitousItemDownloadingStatusCurrent, NSURLUbiquitousItemDownloadingStatusKey,
};

use crate::ios::{Presenter, Watching};

/// What the coordinator says of its calls (the bench's build: the kind and
/// the time, never a name).
pub type Say = Box<dyn Fn(String) + Send + Sync>;

/// A picked folder's file coordination.
pub struct FileCoordination {
    /// The library's file presenter, once it is made ([`FileCoordination::present_as`]).
    presenter: Mutex<Option<Retained<Presenter>>>,
    /// The library is in iCloud Drive: files may be not downloaded.
    ubiquitous: bool,
    say: Option<Say>,
}

// SAFETY: the presenter is only handed to `-[NSFileCoordinator
// initWithFilePresenter:]`, from any thread (Foundation's class is made to
// be used from any thread, one instance a thread); its own ivars never
// change after it is made (`ios.rs`). The rest is Send + Sync.
unsafe impl Send for FileCoordination {}
// SAFETY: as above
unsafe impl Sync for FileCoordination {}

fn url(p: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&p.to_string_lossy()))
}

fn path_of(u: &NSURL) -> PathBuf {
    u.path()
        .map(|s| PathBuf::from(s.to_string()))
        .unwrap_or_default()
}

/// The system's refusal, in words.
fn refused(e: &NSError) -> io::Error {
    io::Error::other(format!(
        "the system's file coordination refused ({} {}: {})",
        e.domain(),
        e.code(),
        e.localizedDescription()
    ))
}

impl FileCoordination {
    /// The coordination of the library `root` (canonical); `say`, the
    /// bench's log.
    pub fn new(root: &Path, say: Option<Say>) -> FileCoordination {
        FileCoordination {
            presenter: Mutex::new(None),
            ubiquitous: NSFileManager::defaultManager().isUbiquitousItemAtURL(&url(root)),
            say,
        }
    }

    /// From now on the coordinators are made with the library's file
    /// presenter, which then hears nothing of Panda's own operations.
    pub fn present_as(&self, watching: &Watching) {
        *self.presenter.lock().unwrap_or_else(|e| e.into_inner()) = Some(watching.presenter());
    }

    fn coordinator(&self) -> Retained<NSFileCoordinator> {
        let presenter = self
            .presenter
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        NSFileCoordinator::initWithFilePresenter(
            NSFileCoordinator::alloc(),
            presenter.as_deref().map(ProtocolObject::from_ref),
        )
    }

    fn timed(&self, what: &str, began: Instant) {
        if let Some(say) = &self.say {
            say(format!(
                "coordinated {what}: {:.1} ms",
                began.elapsed().as_secs_f64() * 1000.0
            ));
        }
    }
}

impl panda_core::coordinated::Coordinator for FileCoordination {
    fn read(&self, file: &Path, read: &mut dyn FnMut(&Path)) -> io::Result<()> {
        let began = Instant::now();
        let read = RefCell::new(read);
        let block = RcBlock::new(|u: NonNull<NSURL>| {
            // SAFETY: the coordinator hands a valid URL for the block's time
            let at = path_of(unsafe { u.as_ref() });
            (read.borrow_mut())(&at);
        });
        let mut e: Option<Retained<NSError>> = None;
        self.coordinator()
            .coordinateReadingItemAtURL_options_error_byAccessor(
                &url(file),
                NSFileCoordinatorReadingOptions::empty(),
                Some(&mut e),
                &block,
            );
        drop(block);
        self.timed("read", began);
        e.map_or(Ok(()), |e| Err(refused(&e)))
    }

    fn write(&self, item: &Path, write: &mut dyn FnMut(&Path)) -> io::Result<()> {
        let began = Instant::now();
        let write = RefCell::new(write);
        let block = RcBlock::new(|u: NonNull<NSURL>| {
            // SAFETY: as in `read`
            let at = path_of(unsafe { u.as_ref() });
            (write.borrow_mut())(&at);
        });
        let mut e: Option<Retained<NSError>> = None;
        self.coordinator()
            .coordinateWritingItemAtURL_options_error_byAccessor(
                &url(item),
                NSFileCoordinatorWritingOptions::ForReplacing,
                Some(&mut e),
                &block,
            );
        drop(block);
        self.timed("write", began);
        e.map_or(Ok(()), |e| Err(refused(&e)))
    }

    fn moving(
        &self,
        from: &Path,
        to: &Path,
        f: &mut dyn FnMut(&Path, &Path) -> bool,
    ) -> io::Result<()> {
        let began = Instant::now();
        let c = self.coordinator();
        let f = RefCell::new(f);
        let block = RcBlock::new(|a: NonNull<NSURL>, b: NonNull<NSURL>| {
            // SAFETY: as in `read`
            let (a, b) = unsafe { (a.as_ref(), b.as_ref()) };
            c.itemAtURL_willMoveToURL(a, b);
            if (f.borrow_mut())(&path_of(a), &path_of(b)) {
                c.itemAtURL_didMoveToURL(a, b);
            }
        });
        let mut e: Option<Retained<NSError>> = None;
        c.coordinateWritingItemAtURL_options_writingItemAtURL_options_error_byAccessor(
            &url(from),
            NSFileCoordinatorWritingOptions::ForMoving,
            &url(to),
            NSFileCoordinatorWritingOptions::ForReplacing,
            Some(&mut e),
            &block,
        );
        drop(block);
        self.timed("move", began);
        e.map_or(Ok(()), |e| Err(refused(&e)))
    }

    fn remote(&self, file: &Path) -> bool {
        if !self.ubiquitous {
            return false;
        }
        // SAFETY: Foundation's constants, read only
        let (key, current) = unsafe {
            (
                NSURLUbiquitousItemDownloadingStatusKey,
                NSURLUbiquitousItemDownloadingStatusCurrent,
            )
        };
        let keys = NSArray::from_slice(&[key]);
        let Ok(values) = url(file).resourceValuesForKeys_error(&keys) else {
            return false;
        };
        // (no status: not an item of iCloud's, on the device)
        values
            .objectForKey(key)
            .and_then(|v| {
                v.downcast_ref::<NSString>()
                    .map(|s| !s.isEqualToString(current))
            })
            .unwrap_or(false)
    }

    fn fetch(&self, files: &[PathBuf]) {
        if !self.ubiquitous {
            return;
        }
        let fm = NSFileManager::defaultManager();
        for f in files {
            let _ = fm.startDownloadingUbiquitousItemAtURL_error(&url(f));
        }
    }
}

/// The bench's probe of coordination in `folder` (a picked folder, or in
/// the simulator Panda's own, coordinated for the check): in a folder of
/// made-up notes of its own, `Panda S4 probe`, made afresh, it makes,
/// lists, reads, saves over, moves and (in iCloud Drive) evicts and reads
/// again its notes through `coordination`, as the server does, and says
/// each step's time and whether anything was left in the folder. Lines
/// begin with `s4-probe:`. Nothing of the person's is read or named.
#[cfg(feature = "bench")]
pub fn probe(
    folder: &Path,
    coordination: std::sync::Arc<FileCoordination>,
    temporary: PathBuf,
    say: &dyn Fn(String),
) {
    use panda_core::coordinated::{Coordinated, Coordinator};
    const NOTES: usize = 200;
    let dir = folder.join("Panda S4 probe");
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let summary = |mut d: Vec<f64>| {
        d.sort_by(f64::total_cmp);
        let total: f64 = d.iter().sum();
        format!(
            "{} in {total:.0} ms, median {:.2} ms, slowest {:.1} ms",
            d.len(),
            d.get(d.len() / 2).copied().unwrap_or(0.0),
            d.last().copied().unwrap_or(0.0)
        )
    };
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(e) = std::fs::create_dir_all(&dir) {
        say(format!("s4-probe: the probe's folder not made: {e}"));
        return;
    }
    say(format!(
        "s4-probe: began; iCloud Drive: {}",
        coordination.ubiquitous
    ));
    let c = Coordinated::new(coordination.clone(), temporary.clone());
    let paths: Vec<PathBuf> = (0..NOTES)
        .map(|i| dir.join(format!("n{i:03}.md")))
        .collect();
    let body = |i: usize, v: &str| format!("# Note {i}\n\nMade up by the probe, {v}.\n");
    // made: coordinated writes, the temporary in Panda's own folder
    let mut d = Vec::new();
    let mut failed = 0;
    for (i, p) in paths.iter().enumerate() {
        let t = Instant::now();
        if c.write(p, |at| c.put(at, body(i, "first").as_bytes(), true))
            .is_err()
        {
            failed += 1;
        }
        d.push(ms(t));
    }
    say(format!("s4-probe: made {}; {failed} failed", summary(d)));
    // listed: the walk, and the question of each file's download
    let t = Instant::now();
    let listed: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    let walk = ms(t);
    let t = Instant::now();
    let remote = listed.iter().filter(|p| coordination.remote(p)).count();
    say(format!(
        "s4-probe: listed {} in {walk:.1} ms; asked whether each is downloaded in {:.1} ms ({remote} not)",
        listed.len(),
        ms(t)
    ));
    // 2,000 made-up notes, when the folder has them
    // (`notes/`): the question of each one's download, as a list asks it
    let trial = folder.join("notes");
    if trial.is_dir() {
        let t = Instant::now();
        let listed: Vec<PathBuf> = std::fs::read_dir(&trial)
            .map(|r| r.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        let walk = ms(t);
        let t = Instant::now();
        let remote = listed.iter().filter(|p| coordination.remote(p)).count();
        say(format!(
            "s4-probe: notes/: listed {} in {walk:.1} ms; asked whether each is downloaded in {:.1} ms ({remote} not)",
            listed.len(),
            ms(t)
        ));
    }
    // read: coordinated
    let mut d = Vec::new();
    let mut wrong = 0;
    for (i, p) in paths.iter().enumerate() {
        let t = Instant::now();
        let r = c.read(p, |at| std::fs::read_to_string(at));
        d.push(ms(t));
        if r.ok().as_deref() != Some(body(i, "first").as_str()) {
            wrong += 1;
        }
    }
    say(format!(
        "s4-probe: read coordinated {}; {wrong} wrong",
        summary(d)
    ));
    // saved over: coordinated, as a save
    let mut d = Vec::new();
    let mut failed = 0;
    for (i, p) in paths.iter().enumerate() {
        let t = Instant::now();
        if c.write(p, |at| c.put(at, body(i, "saved").as_bytes(), false))
            .is_err()
        {
            failed += 1;
        }
        d.push(ms(t));
    }
    let back = paths
        .iter()
        .enumerate()
        .filter(|(i, p)| std::fs::read_to_string(p).ok() == Some(body(*i, "saved")))
        .count();
    say(format!(
        "s4-probe: saved {}; {failed} failed; {back} hold the new text",
        summary(d)
    ));
    let hidden: Vec<String> = std::fs::read_dir(&dir)
        .map(|r| {
            r.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with('.'))
                .collect()
        })
        .unwrap_or_default();
    say(format!(
        "s4-probe: hidden files left in the folder: {}",
        hidden.len()
    ));
    let left = std::fs::read_dir(&temporary)
        .map(|r| r.count())
        .unwrap_or(0);
    say(format!(
        "s4-probe: files left in Panda's own folder for saving: {left}"
    ));
    // moved and back
    let (a, b) = (&paths[0], dir.join("moved.md"));
    let t = Instant::now();
    let there = c.moving(a, &b, |x, y| std::fs::rename(x, y)).is_ok() && b.is_file();
    let back = c.moving(&b, a, |x, y| std::fs::rename(x, y)).is_ok() && a.is_file();
    say(format!(
        "s4-probe: moved and back: {there} {back} in {:.1} ms",
        ms(t)
    ));
    // not downloaded: evicted, then opened (a coordinated read fetches it)
    if coordination.ubiquitous {
        let fm = NSFileManager::defaultManager();
        let evicted: Vec<&PathBuf> = paths[1..4].iter().collect();
        for p in &evicted {
            let _ = fm.evictUbiquitousItemAtURL_error(&url(p));
        }
        let t = Instant::now();
        while !evicted.iter().all(|p| coordination.remote(p)) && t.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let marked = evicted.iter().filter(|p| coordination.remote(p)).count();
        say(format!(
            "s4-probe: evicted 3; marked not downloaded: {marked} after {:.0} ms",
            ms(t)
        ));
        let t = Instant::now();
        let r = c.read(evicted[0], |at| std::fs::read_to_string(at));
        say(format!(
            "s4-probe: an evicted note opened (coordinated) in {:.0} ms: {}; marked after: {}",
            ms(t),
            if r.ok().as_deref() == Some(body(1, "saved").as_str()) {
                "its text"
            } else {
                "WRONG"
            },
            coordination.remote(evicted[0])
        ));
        let t = Instant::now();
        coordination.fetch(&[evicted[1].clone(), evicted[2].clone()]);
        let fine = evicted[1..]
            .iter()
            .enumerate()
            .filter(|(i, p)| std::fs::read_to_string(p).ok() == Some(body(i + 2, "saved")))
            .count();
        say(format!(
            "s4-probe: two fetched together, then read plainly: {fine} of 2 in {:.0} ms",
            ms(t)
        ));
    }
    let _ = std::fs::remove_dir_all(&dir);
    say("s4-probe: done".into());
}

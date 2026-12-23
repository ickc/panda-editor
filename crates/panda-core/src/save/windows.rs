//! A save on Windows (DESIGN, "Windows"): the same temporary and the same
//! one rename, with what a rename there would lose carried over (the access
//! list, the attributes, the named streams, the time the file was made), and
//! patience with a program that holds the file open for a moment.
//!
//! Not `ReplaceFileW`, which carries them too: it is two renames, and its
//! documentation names the failures after which the file has no name.

use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::{FileTimesExt, MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;
/// (a file mapped into a program's memory)
const ERROR_USER_MAPPED_FILE: i32 = 1224;

const GENERIC_WRITE: u32 = 0x4000_0000;
const READ_CONTROL: u32 = 0x2_0000;
const WRITE_DAC: u32 = 0x4_0000;
const DELETE: u32 = 0x1_0000;
/// Others may read the file and rename it, not write it.
const SHARE_READ_DELETE: u32 = 1 | 4;

const HIDDEN: u32 = 0x2;
const SYSTEM: u32 = 0x4;
const ARCHIVE: u32 = 0x20;
const NOT_INDEXED: u32 = 0x2000;
const ENCRYPTED: u32 = 0x4000;

/// Does `act`, again for about a second while another program has the file
/// in its hands: a virus scanner, a search index and a synchronizing
/// program each open a file just written, for a moment.
pub fn patiently<T>(mut act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut wait = 5;
    loop {
        match act() {
            Err(e) if wait <= 320 && in_use(&e) => {
                sleep(Duration::from_millis(wait));
                wait *= 2;
            }
            done => return done,
        }
    }
}

/// (A file held open answers "access denied" as often as "sharing
/// violation": which one depends on the call.)
fn in_use(e: &io::Error) -> bool {
    matches!(
        e.raw_os_error(),
        Some(
            ERROR_ACCESS_DENIED
                | ERROR_SHARING_VIOLATION
                | ERROR_LOCK_VIOLATION
                | ERROR_USER_MAPPED_FILE
        )
    )
}

/// Writes `bytes` at `tmp` and renames it to `path`: over what is there, or
/// (`new`) only where nothing is. On the disk when it returns, the rename
/// too.
pub fn put(path: &Path, bytes: &[u8], tmp: &Path, new: bool) -> io::Result<()> {
    let old = fs::metadata(path).ok();
    if old.as_ref().is_some_and(|m| m.permissions().readonly()) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the file is read-only (Properties, in its menu in Explorer)",
        ));
    }
    let mut f = temporary(path, old.as_ref(), tmp)?;
    f.write_all(bytes)?;
    if let Some(old) = &old {
        panda_windows::keep_access(path, &f)?;
        if let Ok(made) = old.created() {
            // (not worth refusing a save: some servers keep no such time)
            let _ = f.set_times(FileTimes::new().set_created(made));
        }
    }
    f.sync_all()?;
    patiently(|| match new {
        true => panda_windows::move_new(tmp, path),
        false => fs::rename(tmp, path),
    })
    .map_err(|e| why(path, e))?;
    // The file is open through the rename, so that this flushes its new
    // name too: a folder cannot be flushed here.
    f.sync_all()
}

/// The temporary, empty: a copy of the file when it carries what only a copy
/// keeps (named streams, its encryption), else a new file with its
/// attributes.
fn temporary(path: &Path, old: Option<&fs::Metadata>, tmp: &Path) -> io::Result<File> {
    let mut open = OpenOptions::new();
    open.write(true)
        .access_mode(GENERIC_WRITE | READ_CONTROL | WRITE_DAC)
        .share_mode(SHARE_READ_DELETE);
    let Some(old) = old else {
        return open.create_new(true).open(tmp);
    };
    let attributes = old.file_attributes();
    let copied = attributes & ENCRYPTED != 0
        || patiently(|| File::open(path))
            .map(|f| panda_windows::has_streams(&f))
            .map_err(|e| why(path, e))?;
    if copied {
        fs::copy(path, tmp)?;
        let f = open.open(tmp)?;
        // (the content alone: the streams stay)
        f.set_len(0)?;
        return Ok(f);
    }
    open.attributes(attributes & (HIDDEN | SYSTEM | ARCHIVE | NOT_INDEXED))
        .create_new(true)
        .open(tmp)
}

/// `e` of a file that could not be replaced, in words when it is that
/// another program holds it.
fn why(path: &Path, e: io::Error) -> io::Error {
    if !in_use(&e) {
        return e;
    }
    // "Access denied" says two things; asking for the file alone tells them
    // apart.
    let asked = OpenOptions::new().access_mode(DELETE).open(path);
    let held = match asked {
        Err(a) => a.raw_os_error() != Some(ERROR_ACCESS_DENIED) && in_use(&a),
        Ok(_) => true,
    };
    match held {
        true => io::Error::new(
            io::ErrorKind::ResourceBusy,
            "another program has the file open and does not let it be replaced: close it there",
        ),
        false => e,
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use std::process::Command;

    fn alone_in(d: &Path) -> bool {
        fs::read_dir(d).unwrap().count() == 1
    }

    #[test]
    fn what_a_file_carries_stays() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.md");
        fs::write(&p, "old, and longer than the new text").unwrap();
        fs::write(d.path().join("a.md:Zone.Identifier"), "[ZoneTransfer]").unwrap();
        let hidden = Command::new("attrib").arg("+h").arg(&p).status().unwrap();
        assert!(hidden.success());
        let made = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        File::options()
            .write(true)
            .open(&p)
            .unwrap()
            .set_times(FileTimes::new().set_created(made))
            .unwrap();
        let stays = |p: &Path| {
            let m = fs::metadata(p).unwrap();
            assert_eq!(m.created().unwrap(), made);
            assert!(m.file_attributes() & HIDDEN != 0);
        };
        write_atomic(&p, b"new").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"new");
        assert_eq!(
            fs::read(d.path().join("a.md:Zone.Identifier")).unwrap(),
            b"[ZoneTransfer]"
        );
        stays(&p);
        assert!(alone_in(d.path()));
        // and without a stream
        fs::remove_file(d.path().join("a.md:Zone.Identifier")).unwrap();
        write_atomic(&p, b"newer").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"newer");
        stays(&p);
    }

    #[test]
    fn a_private_file_stays_private() {
        let d = tempfile::tempdir().unwrap();
        let shared = d.path().join("shared");
        fs::create_dir(&shared).unwrap();
        let done = Command::new("icacls")
            .arg(&shared)
            .args(["/grant", "*S-1-1-0:(OI)(CI)(M)"])
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
        let p = shared.join("a.md");
        write_atomic(&p, b"one").unwrap();
        assert!(panda_windows::others(&p).unwrap().any());
        panda_windows::only_mine(&p).unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        assert!(!panda_windows::others(&p).unwrap().any());
    }

    #[test]
    fn a_read_only_file_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.md");
        fs::write(&p, "old").unwrap();
        let set = |on: bool| {
            let mut m = fs::metadata(&p).unwrap().permissions();
            m.set_readonly(on);
            fs::set_permissions(&p, m).unwrap();
        };
        set(true);
        let e = write_atomic(&p, b"new").unwrap_err();
        assert!(e.to_string().contains("read-only"), "{e}");
        assert_eq!(fs::read(&p).unwrap(), b"old");
        assert!(alone_in(d.path()));
        set(false);
        write_atomic(&p, b"new").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"new");
    }

    #[test]
    fn a_file_another_program_holds() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.md");
        fs::write(&p, "old").unwrap();
        // a word processor: others may read, no more
        let hold = |share| {
            OpenOptions::new()
                .read(true)
                .share_mode(share)
                .open(&p)
                .unwrap()
        };
        for share in [1, 0] {
            let held = hold(share);
            let e = write_atomic(&p, b"new").unwrap_err();
            assert!(e.to_string().contains("another program"), "{share}: {e}");
            drop(held);
            assert_eq!(fs::read(&p).unwrap(), b"old");
            assert!(alone_in(d.path()));
        }
        // a scanner, for a moment
        let held = hold(1);
        let let_go = std::thread::spawn(move || {
            sleep(Duration::from_millis(100));
            drop(held);
        });
        write_atomic(&p, b"new").unwrap();
        let_go.join().unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"new");
        // one that lets it be replaced reads on what it had
        let mut held = hold(7);
        write_atomic(&p, b"newer").unwrap();
        let mut had = String::new();
        io::Read::read_to_string(&mut held, &mut had).unwrap();
        assert_eq!(had, "new");
        assert_eq!(fs::read(&p).unwrap(), b"newer");
    }
}

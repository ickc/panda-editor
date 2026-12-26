//! Atomic saving (integrity rule 2): a temporary file in the same folder,
//! flushed to disk, renamed over the target, the folder flushed. A reader,
//! or the disk after a crash, sees the old content or the new, never a mix
//! or an empty file.
//!
//! A file opened alone (no folder around it: `Library::open_lone`) cannot
//! have a temporary beside it, nor its folder flushed, in macOS's sandbox:
//! its temporary is made in a folder of the application's own on the same
//! disk ([`write_atomic_via`]), and the file itself is flushed instead. So
//! it is on Windows too, where no folder can be flushed (`save/windows.rs`).

use std::fs::{self, File};
#[cfg(not(windows))]
use std::io::Write;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::patiently;
#[cfg(windows)]
use windows::put;

/// Does `act` (on Windows, again while another program holds the file for
/// a moment).
#[cfg(not(windows))]
pub(crate) fn patiently<T>(mut act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    act()
}

/// [`fs::rename`], [`patiently`].
pub(crate) fn rename(from: &Path, to: &Path) -> io::Result<()> {
    patiently(|| fs::rename(from, to))
}

/// Writes `bytes` at `tmp`, with the permissions of the file at `path` if
/// there is one, flushed, and renames it to `path` (`new`: only where
/// nothing is).
#[cfg(not(windows))]
fn put(path: &Path, bytes: &[u8], tmp: &Path, new: bool) -> io::Result<()> {
    let mut f = File::options().write(true).create_new(true).open(tmp)?;
    f.write_all(bytes)?;
    if let Ok(meta) = fs::metadata(path) {
        f.set_permissions(meta.permissions())?;
    }
    f.sync_all()?;
    drop(f);
    match new {
        true => rename_new(tmp, path),
        false => fs::rename(tmp, path),
    }
}

/// The temporary file of a save of `name` by process `pid`: never longer
/// than `name` once that is longer than [`TEMPORARY_SHORT`] bytes (the
/// name cut by whole characters), so that a name the system takes has a
/// temporary it takes too (a save's temporary is removed by its pattern,
/// [`temporary_owner`], and needs no whole name).
fn temporary_name(name: &str, pid: u32, n: u64) -> String {
    let tail = format!(".panda-{pid}-{n}.tmp");
    let room = name
        .len()
        .max(TEMPORARY_SHORT)
        .saturating_sub(1 + tail.len());
    let mut cut = name.len().min(room);
    while !name.is_char_boundary(cut) {
        cut -= 1;
    }
    format!(".{}{tail}", &name[..cut])
}

/// Below this many bytes a temporary keeps its whole name: every system
/// Panda runs on takes a name of 255 bytes, and no file system in use
/// takes fewer than this.
const TEMPORARY_SHORT: usize = 64;

/// The temporary name of a file or folder on its way to `name` (a rename
/// that changes only the case of a name: [`rename_via_temporary`]).
fn renaming_name(name: &str, pid: u32, n: u64) -> String {
    format!(".{name}.panda-{pid}-{n}.renaming")
}

/// Which of our temporary names `name` is: the process that made it, the
/// name it belongs to, and whether it is a rename's (else a save's).
fn temporary_owner(name: &str) -> Option<(u32, &str, bool)> {
    let rest = name.strip_prefix('.')?;
    let (rest, renaming) = match rest.strip_suffix(".tmp") {
        Some(r) => (r, false),
        None => (rest.strip_suffix(".renaming")?, true),
    };
    let (target, tail) = rest.rsplit_once(".panda-")?;
    let (pid, n) = tail.split_once('-')?;
    n.parse::<u64>().ok()?;
    Some((pid.parse().ok()?, target, renaming))
}

/// A number for each temporary name this process makes.
fn next() -> u64 {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    COUNT.fetch_add(1, Ordering::Relaxed)
}

/// Writes `bytes` to `path` atomically. The file keeps its permissions (on
/// Windows its access list, its attributes and its named streams). A
/// symbolic link is not replaced: give the canonical path (as
/// [`crate::Library::resolve`] does).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no folder"))?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    // Hidden (a library's list skips names that begin with `.`) and unique
    // within this process; `create_new` refuses to reuse a name left by a
    // crash.
    let tmp = dir.join(temporary_name(
        &name.to_string_lossy(),
        std::process::id(),
        next(),
    ));
    let result = put(path, bytes, &tmp, false);
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    sync_dir(dir)
}

/// Writes a new file at `path`, as [`write_atomic`] writes, refused
/// (`AlreadyExists`) when anything is there. The check is made just before
/// the write: a file another program makes in that instant is replaced,
/// since no rename that every system offers refuses an existing target.
pub fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if fs::symlink_metadata(path).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "already there",
        ));
    }
    write_atomic(path, bytes)
}

/// Copies the file `from` to `to`, where nothing is (`AlreadyExists`
/// otherwise, by [`rename_new`]): through a hidden temporary beside `to`, so
/// that no half of a copy is ever under its name, in pieces, whatever its
/// size. The copy has the file's bytes as they were counted when it was
/// opened (a file that changes size meanwhile is not copied) and its
/// permissions; a symbolic link at `from` is not followed.
pub fn copy_new(from: &Path, to: &Path) -> io::Result<()> {
    let dir = to
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no folder"))?;
    let name = to
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let mut read = File::options();
    read.read(true);
    #[cfg(unix)]
    {
        use rustix::fs::OFlags;
        use std::os::unix::fs::OpenOptionsExt;
        // (nor waited for: a pipe put in its place would be, for ever)
        read.custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32);
    }
    let source = patiently(|| read.open(from))?;
    let meta = source.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
    }
    let tmp = dir.join(temporary_name(
        &name.to_string_lossy(),
        std::process::id(),
        next(),
    ));
    let mut write = File::options();
    write.write(true).create_new(true);
    #[cfg(unix)]
    {
        // (nobody else's until it has the file's own permissions)
        use std::os::unix::fs::OpenOptionsExt;
        write.mode(0o600);
    }
    let mut copy = write.open(&tmp)?;
    let done = (|| {
        let copied = io::copy(&mut source.take(meta.len() + 1), &mut copy)?;
        if copied != meta.len() {
            return Err(io::Error::other("it changed while it was being copied"));
        }
        copy.set_permissions(meta.permissions())?;
        copy.sync_all()?;
        rename_new(&tmp, to)
    })();
    if done.is_err() {
        drop(copy);
        let _ = fs::remove_file(&tmp);
        return done;
    }
    // (on Windows, where no folder is flushed: the file, under its new name)
    if cfg!(windows) {
        copy.sync_all()?;
    }
    sync_dir(dir)
}

/// As [`write_atomic`], for a file whose folder Panda may not write in (a
/// file opened alone): the temporary is made in `temporary`, a folder of
/// Panda's own that must be on the same disk, then renamed over `path`;
/// the file is then flushed, since its folder cannot be opened (on macOS
/// with `F_FULLFSYNC`, which flushes the disk's cache, the rename with it).
/// On another disk the rename is refused by the system, and so is the save
/// (`CrossesDevices`, a sentence for the person): never written in place,
/// which a crash could leave half done.
pub fn write_atomic_via(path: &Path, bytes: &[u8], temporary: &Path) -> io::Result<()> {
    replace_via(path, bytes, temporary, false)
}

/// As [`write_new`], through `temporary` as [`write_atomic_via`]: the file
/// made again where nothing is, never over something (on Linux the
/// system's no-replace rename; elsewhere checked just before).
pub fn write_new_via(path: &Path, bytes: &[u8], temporary: &Path) -> io::Result<()> {
    replace_via(path, bytes, temporary, true)
}

fn replace_via(path: &Path, bytes: &[u8], temporary: &Path, new: bool) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    if new && fs::symlink_metadata(path).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "already there",
        ));
    }
    let tmp = temporary.join(temporary_name(
        &name.to_string_lossy(),
        std::process::id(),
        next(),
    ));
    let result = put(path, bytes, &tmp, new);
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map_err(|e| {
        if e.kind() == io::ErrorKind::CrossesDevices {
            io::Error::new(
                e.kind(),
                format!(
                    "{} is on another disk than Panda’s own folder for saving, so it cannot be \
                     replaced whole, and it is not written in place: open its folder (File > Open \
                     Folder…) to edit it",
                    name.to_string_lossy()
                ),
            )
        } else {
            e
        }
    })?;
    // (on Windows `put` has flushed it, under its new name)
    if cfg!(not(windows)) {
        File::open(path)?.sync_all()?;
    }
    Ok(())
}

/// Renames `from` to `to`, in the same folder, through a hidden temporary
/// name: for a new name that differs only by case or Unicode
/// normalization, which a file system that ignores them (macOS's and
/// Windows' by default) takes for the same name, so that a direct rename
/// may change nothing. A crash between the two steps leaves the temporary
/// name, which [`remove_stale_temporaries`] gives its new name at the next
/// start.
pub fn rename_via_temporary(from: &Path, to: &Path) -> io::Result<()> {
    let dir = to
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no folder"))?;
    let name = to
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    let tmp = dir.join(renaming_name(
        &name.to_string_lossy(),
        std::process::id(),
        next(),
    ));
    rename(from, &tmp)?;
    if let Err(e) = rename(&tmp, to) {
        // back where it was
        let _ = rename(&tmp, from);
        return Err(e);
    }
    sync_dir(dir)
}

/// Renames `from` to `to` only where nothing is. On Linux and on Windows it
/// is the system's own no-replace rename (`renameat2`, `MoveFileExW`), so
/// that a file another program makes at `to` at that very moment is never
/// replaced: the rename fails with `AlreadyExists` instead. Where the system
/// or the file system has none (other systems for now; some network file
/// systems), the target is checked and then renamed over, which leaves that
/// moment open.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        use rustix::io::Errno;
        match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
            Ok(()) => return Ok(()),
            // this kernel or this file system has no such rename: below
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {}
            Err(e) => return Err(e.into()),
        }
    }
    #[cfg(windows)]
    return patiently(|| panda_windows::move_new(from, to));
    #[cfg(not(windows))]
    {
        if fs::symlink_metadata(to).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "the target is already there",
            ));
        }
        fs::rename(from, to)
    }
}

/// Flushes the file `path`, written by something else and closed.
/// (Windows flushes only a file open to be written.)
pub(crate) fn sync_file(path: &Path) -> io::Result<()> {
    fs::OpenOptions::new().write(true).open(path)?.sync_all()
}

/// Flushes a folder, so that a rename in it survives a crash. (Unix only:
/// Windows flushes no folder. A save there flushes the file under its new
/// name; a file or folder moved and then a power cut may be where it was:
/// DESIGN, "Windows".)
pub(crate) fn sync_dir(dir: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

/// Whether process `pid` still runs. When it cannot be known, yes: a
/// temporary file is removed only when its process is surely gone.
fn process_alive(pid: u32) -> bool {
    pid == std::process::id() || other_process_alive(pid)
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn other_process_alive(pid: u32) -> bool {
    Path::new("/proc").join(pid.to_string()).exists()
}

/// Signal 0 tests without sending. Gone only on "no such process": a
/// refusal (another user's process; or whatever macOS's sandbox answers,
/// which will not run the setuid `ps` used before) means alive, or not
/// known, so the file is kept.
#[cfg(all(unix, not(any(target_os = "linux", target_os = "android"))))]
fn other_process_alive(pid: u32) -> bool {
    let Some(pid) = i32::try_from(pid)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    else {
        return true;
    };
    !matches!(
        rustix::process::test_kill_process(pid),
        Err(rustix::io::Errno::SRCH)
    )
}

#[cfg(windows)]
fn other_process_alive(pid: u32) -> bool {
    !panda_windows::has_ended(pid)
}

/// What processes now gone left behind, anywhere under `root` (symbolic
/// links not followed): a save's temporary file (killed between writing
/// and renaming) is removed; a rename's temporary name
/// ([`rename_via_temporary`], killed between its two steps) is given the
/// name it was going to, when that is free. Only names as this module
/// makes them. Returns each temporary name, and where it went (`None`:
/// removed).
pub fn remove_stale_temporaries(root: &Path) -> Vec<(PathBuf, Option<PathBuf>)> {
    let mut done = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(dir) = folders.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            let ours = name
                .to_str()
                .and_then(temporary_owner)
                .filter(|(pid, _, _)| !process_alive(*pid));
            match ours {
                Some((_, target, true)) => {
                    let to = dir.join(target);
                    if fs::symlink_metadata(&to).is_err() && fs::rename(entry.path(), &to).is_ok() {
                        done.push((entry.path(), Some(to)));
                    }
                }
                Some((_, _, false)) if kind.is_file() => {
                    if fs::remove_file(entry.path()).is_ok() {
                        done.push((entry.path(), None));
                    }
                }
                _ if kind.is_dir() => folders.push(entry.path()),
                _ => {}
            }
        }
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_names() {
        let n = temporary_name("a b.md", 42, 7);
        assert_eq!(n, ".a b.md.panda-42-7.tmp");
        assert_eq!(temporary_owner(&n), Some((42, "a b.md", false)));
        let r = renaming_name("A.md", 42, 8);
        assert_eq!(r, ".A.md.panda-42-8.renaming");
        assert_eq!(temporary_owner(&r), Some((42, "A.md", true)));
        assert_eq!(temporary_owner(".x.panda-1-2.tmp.md"), None);
        assert_eq!(temporary_owner("x.panda-1-2.tmp"), None);
        assert_eq!(temporary_owner(".x.panda-a-2.tmp"), None);
        assert_eq!(temporary_owner(".x.panda-1.tmp"), None);
        assert_eq!(temporary_owner(".x.panda-1-2.renamed"), None);
    }

    /// A name near the system's longest (255 bytes on the usual file
    /// systems) is saved: its temporary is never longer than it.
    #[test]
    fn a_long_name_is_saved_through_a_temporary_no_longer_than_it() {
        let d = tempfile::tempdir().unwrap();
        for len in [200, 240, 255] {
            let name = format!(
                "{}.md",
                "é".repeat((len - 3) / 2) + &"x".repeat((len - 3) % 2)
            );
            assert_eq!(name.len(), len);
            let t = temporary_name(&name, u32::MAX, u64::MAX);
            assert!(t.len() <= name.len(), "{len}: {}", t.len());
            assert_eq!(
                temporary_owner(&t).map(|(p, _, r)| (p, r)),
                Some((u32::MAX, false))
            );
            let p = d.path().join(&name);
            write_atomic(&p, b"text").unwrap();
            assert_eq!(fs::read(&p).unwrap(), b"text");
        }
        // (a short name keeps its whole name in its temporary)
        assert_eq!(temporary_name("a.md", 1, 2), ".a.md.panda-1-2.tmp");
    }

    /// The process id of a process that has ended.
    fn gone_pid() -> u32 {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let gone = child.id();
        child.wait().unwrap();
        gone
    }

    #[test]
    fn stale_temporaries_go_live_ones_stay() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("sub")).unwrap();
        let gone = gone_pid();
        let stale = d.path().join("sub").join(temporary_name("a.md", gone, 0));
        let live = d.path().join(temporary_name("a.md", std::process::id(), 0));
        let other = d.path().join(".a.md.swp");
        for f in [&stale, &live, &other] {
            fs::write(f, "x").unwrap();
        }
        assert_eq!(
            remove_stale_temporaries(d.path()),
            vec![(stale.clone(), None)]
        );
        assert!(!stale.exists() && live.exists() && other.exists());
    }

    #[test]
    fn a_rename_stopped_half_way_is_finished_at_the_next_start() {
        let d = tempfile::tempdir().unwrap();
        let gone = gone_pid();
        // a note and a folder, each left under its temporary name
        let note = d.path().join(renaming_name("Note.md", gone, 0));
        fs::write(&note, "kept\n").unwrap();
        let folder = d.path().join(renaming_name("Folder", gone, 1));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("in.md"), "in\n").unwrap();
        // one whose name was taken meanwhile stays as it is
        let taken = d.path().join(renaming_name("taken.md", gone, 2));
        fs::write(&taken, "mine\n").unwrap();
        fs::write(d.path().join("taken.md"), "another\n").unwrap();
        let mut done = remove_stale_temporaries(d.path());
        done.sort();
        assert_eq!(done.len(), 2, "{done:?}");
        assert_eq!(fs::read(d.path().join("Note.md")).unwrap(), b"kept\n");
        assert_eq!(fs::read(d.path().join("Folder/in.md")).unwrap(), b"in\n");
        assert_eq!(fs::read(&taken).unwrap(), b"mine\n");
    }

    #[test]
    fn a_rename_through_a_temporary_name() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("note.md"), "x").unwrap();
        rename_via_temporary(&d.path().join("note.md"), &d.path().join("NOTE.md")).unwrap();
        let names: Vec<_> = fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, ["NOTE.md"]);
        assert!(write_new(&d.path().join("NOTE.md"), b"y").is_err());
        write_new(&d.path().join("new.md"), b"y").unwrap();
        assert_eq!(fs::read(d.path().join("NOTE.md")).unwrap(), b"x");
    }

    #[test]
    fn a_save_through_another_folder() {
        let d = tempfile::tempdir().unwrap();
        let (dir, tmp) = (d.path().join("dir"), d.path().join("tmp"));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&tmp).unwrap();
        let file = dir.join("a.md");
        fs::write(&file, "old").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        }
        write_atomic_via(&file, b"new", &tmp).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o640);
        }
        // nothing left in either folder
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(fs::read_dir(&tmp).unwrap().count(), 0);
        // made again only where nothing is
        let e = write_new_via(&file, b"x", &tmp).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&file).unwrap(), b"new");
        fs::remove_file(&file).unwrap();
        write_new_via(&file, b"again", &tmp).unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"again");
        assert_eq!(fs::read_dir(&tmp).unwrap().count(), 0);
    }

    /// A temporary folder on another disk: the save is refused with a
    /// sentence, the file untouched. (Tested where two such folders are
    /// found: the temporary folder and `/dev/shm` on another file system;
    /// Windows has no second disk that a test can count on.)
    #[cfg(unix)]
    #[test]
    fn a_save_across_disks_is_refused() {
        use std::os::unix::fs::MetadataExt;
        let d = tempfile::tempdir().unwrap();
        let Ok(other) = tempfile::tempdir_in("/dev/shm") else {
            eprintln!("no /dev/shm: not tested");
            return;
        };
        let dev = |p: &Path| fs::metadata(p).unwrap().dev();
        if dev(d.path()) == dev(other.path()) {
            eprintln!("one disk: not tested");
            return;
        }
        let file = d.path().join("a.md");
        fs::write(&file, "old").unwrap();
        let e = write_atomic_via(&file, b"new", other.path()).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::CrossesDevices);
        assert!(e.to_string().contains("another disk"), "{e}");
        assert_eq!(fs::read(&file).unwrap(), b"old");
        assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
    }

    #[test]
    fn rename_new_never_replaces() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (
            d.path().join("a.md"),
            d.path().join("b.md"),
            d.path().join("c.md"),
        );
        fs::write(&a, b"from").unwrap();
        fs::write(&b, b"already here").unwrap();
        let e = rename_new(&a, &b).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&a).unwrap(), b"from");
        assert_eq!(fs::read(&b).unwrap(), b"already here");
        rename_new(&a, &c).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(&c).unwrap(), b"from");
        // a folder too, and not onto an existing one
        let (f, g) = (d.path().join("f"), d.path().join("g"));
        fs::create_dir(&f).unwrap();
        fs::create_dir(&g).unwrap();
        assert_eq!(
            rename_new(&f, &g).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert!(f.is_dir() && g.is_dir());
    }
}

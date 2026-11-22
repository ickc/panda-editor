//! Atomic saving (integrity rule 2): a temporary file in the same folder,
//! flushed to disk, renamed over the target, the folder flushed. A reader,
//! or the disk after a crash, sees the old content or the new, never a mix
//! or an empty file.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// The temporary file of a save of `name` by process `pid`.
fn temporary_name(name: &str, pid: u32, n: u64) -> String {
    format!(".{name}.panda-{pid}-{n}.tmp")
}

/// The process that wrote a temporary file of ours, from its name; `None`
/// for any other name.
fn temporary_owner(name: &str) -> Option<u32> {
    let rest = name.strip_prefix('.')?.strip_suffix(".tmp")?;
    let (_, tail) = rest.rsplit_once(".panda-")?;
    let (pid, n) = tail.split_once('-')?;
    n.parse::<u64>().ok()?;
    pid.parse().ok()
}

/// Writes `bytes` to `path` atomically. The file keeps its permissions. A
/// symbolic link is not replaced: give the canonical path (as
/// [`crate::Vault::resolve`] does).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let dir = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no folder"))?;
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "no file name"))?;
    // Hidden (a vault's list skips names that begin with `.`) and unique
    // within this process; `create_new` refuses to reuse a name left by a
    // crash.
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let tmp = dir.join(temporary_name(
        &name.to_string_lossy(),
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed),
    ));
    let result = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(bytes)?;
        if let Ok(meta) = fs::metadata(path) {
            f.set_permissions(meta.permissions())?;
        }
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    sync_dir(dir)
}

/// Flushes a folder, so that a rename in it survives a crash. (Unix only:
/// Windows cannot open a folder as a file, and its rename is flushed with
/// the file system's journal.)
fn sync_dir(dir: &Path) -> io::Result<()> {
    if cfg!(unix) {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}

/// Whether process `pid` still runs. When it cannot be known, yes: a
/// temporary file is removed only when its process is surely gone.
fn process_alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    if cfg!(target_os = "linux") {
        return Path::new("/proc").join(pid.to_string()).exists();
    }
    if cfg!(unix) {
        // (`ps -p` answers for another user's process too, unlike `kill -0`)
        return std::process::Command::new("ps")
            .args(["-p", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_or(true, |s| s.success());
    }
    // Windows: no portable way without code of our own that is unsafe
    true
}

/// Removes the temporary files that saves of processes now gone left
/// behind (killed between writing and renaming), anywhere under `root`
/// (symbolic links not followed). Only files named as [`write_atomic`]
/// names them. Returns what it removed.
pub fn remove_stale_temporaries(root: &Path) -> Vec<PathBuf> {
    let mut removed = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(dir) = folders.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file()
                && let Some(pid) = entry.file_name().to_str().and_then(temporary_owner)
                && !process_alive(pid)
                && fs::remove_file(entry.path()).is_ok()
            {
                removed.push(entry.path());
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_names() {
        let n = temporary_name("a b.md", 42, 7);
        assert_eq!(n, ".a b.md.panda-42-7.tmp");
        assert_eq!(temporary_owner(&n), Some(42));
        assert_eq!(temporary_owner(".x.panda-1-2.tmp.md"), None);
        assert_eq!(temporary_owner("x.panda-1-2.tmp"), None);
        assert_eq!(temporary_owner(".x.panda-a-2.tmp"), None);
        assert_eq!(temporary_owner(".x.panda-1.tmp"), None);
    }

    #[test]
    fn stale_temporaries_go_live_ones_stay() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("sub")).unwrap();
        // a process that has ended, for its process id
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let gone = child.id();
        child.wait().unwrap();
        let stale = d.path().join("sub").join(temporary_name("a.md", gone, 0));
        let live = d.path().join(temporary_name("a.md", std::process::id(), 0));
        let other = d.path().join(".a.md.swp");
        for f in [&stale, &live, &other] {
            fs::write(f, "x").unwrap();
        }
        assert_eq!(remove_stale_temporaries(d.path()), vec![stale.clone()]);
        assert!(!stale.exists() && live.exists() && other.exists());
    }
}

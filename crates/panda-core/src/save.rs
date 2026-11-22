//! Atomic saving (integrity rule 2): a temporary file in the same folder,
//! flushed to disk, renamed over the target, the folder flushed. A reader,
//! or the disk after a crash, sees the old content or the new, never a mix
//! or an empty file.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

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
    let tmp = dir.join(format!(
        ".{}.panda-{}-{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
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

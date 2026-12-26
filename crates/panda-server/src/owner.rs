//! Who has a library's data folder, where a lock may not say so: a home
//! folder on a network, which a cluster's computers share (DESIGN, "A data
//! folder on a network"). Some are mounted with locks that reach no other
//! computer, or with none, and nothing tells which; two servers would then
//! write one journal. So the server that has the folder writes a file there
//! every [`EVERY`], and one that finds it written within [`FRESH`] is
//! refused, as by the lock.
//!
//! The times are the file server's own, of the files themselves: the
//! computers' clocks need not agree. On a disk of the computer's own the
//! lock is enough, and no file is written.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

const FILE: &str = "in-use";
const EVERY: Duration = Duration::from_secs(5);
/// (Longer than a file server is usually slow to answer; within what the far
/// end of a library over SSH waits: `remote::HELD`.)
const FRESH: Duration = Duration::from_secs(25);

/// The folder is this server's until it is dropped.
pub struct Owner {
    file: PathBuf,
    /// What this server writes in it.
    me: String,
    /// Dropped, it ends the thread that writes.
    stop: Option<Sender<()>>,
    writes: Option<std::thread::JoinHandle<()>>,
}

impl Owner {
    /// Takes `dir`; `None` while another has it.
    pub fn take(dir: &Path) -> io::Result<Option<Owner>> {
        Owner::take_with(dir, EVERY, FRESH)
    }

    fn take_with(dir: &Path, every: Duration, fresh: Duration) -> io::Result<Option<Owner>> {
        let me = panda_core::settings::random_id()?;
        let file = dir.join(FILE);
        // (a file of this server's own, for the time by the file server)
        let mine = dir.join(format!("{FILE}-{me}"));
        std::fs::write(&mine, &me)?;
        // (opened, not only looked at: a network's file system may answer
        // from what it remembers until a file is opened)
        let written = |p: &Path| File::open(p)?.metadata()?.modified();
        let now = written(&mine);
        let theirs = match written(&file) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            other => Some(other),
        };
        let free = match (now, theirs) {
            (_, None) => Ok(true),
            (Ok(now), Some(Ok(theirs))) => {
                Ok(now.duration_since(theirs).is_ok_and(|age| age >= fresh))
            }
            (Err(e), _) | (_, Some(Err(e))) => Err(e),
        };
        if !matches!(free, Ok(true)) {
            let _ = std::fs::remove_file(&mine);
            return free.map(|_| None);
        }
        std::fs::rename(&mine, &file)?;
        let (stop, stopped) = channel::<()>();
        let (path, text) = (file.clone(), me.clone());
        let writes = std::thread::Builder::new()
            .name("in-use".into())
            .spawn(move || {
                use std::sync::mpsc::RecvTimeoutError::Timeout;
                while stopped.recv_timeout(every) == Err(Timeout) {
                    // (a computer that stood still for longer than `FRESH`
                    // has lost the folder to another: its file is left. A
                    // file server that does not answer is asked again)
                    match std::fs::read_to_string(&path) {
                        Ok(t) if t != text => break,
                        _ => drop(std::fs::write(&path, &text)),
                    }
                }
            })?;
        Ok(Some(Owner {
            file,
            me,
            stop: Some(stop),
            writes: Some(writes),
        }))
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(w) = self.writes.take() {
            let _ = w.join();
        }
        if std::fs::read_to_string(&self.file).is_ok_and(|t| t == self.me) {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (No margin of time in it: a busy machine stops a thread for seconds.
    /// The file is made old by its own time.)
    #[test]
    fn a_folder_is_one_servers_until_it_ends_or_is_silent() {
        let dir = tempfile::tempdir().unwrap();
        let (every, fresh) = (Duration::from_millis(20), Duration::from_secs(3600));
        let file = dir.path().join(FILE);
        let take_with = |every| Owner::take_with(dir.path(), every, fresh).unwrap();
        let take = || take_with(every);
        let time = || std::fs::metadata(&file).unwrap().modified().unwrap();
        let make_old = || {
            let old = time() - fresh * 2;
            let file = File::options().write(true).open(&file).unwrap();
            file.set_modified(old).unwrap();
            old
        };
        let files = || std::fs::read_dir(dir.path()).unwrap().count();
        let first = take().unwrap();
        // held for as long as it is written, not from its first time only
        let old = make_old();
        while time() == old {
            std::thread::sleep(every);
        }
        assert!(take().is_none());
        assert_eq!(files(), 1);
        drop(first);
        assert_eq!(files(), 0);
        // one that ended without a word: its file is left, until it is old
        std::fs::write(&file, "gone").unwrap();
        assert!(take().is_none());
        make_old();
        let second = take_with(fresh).unwrap();
        // lost to another while it stood still: the other's file is left
        let other = dir.path().join("other");
        std::fs::write(&other, "another").unwrap();
        std::fs::rename(&other, &file).unwrap();
        drop(second);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "another");
    }
}

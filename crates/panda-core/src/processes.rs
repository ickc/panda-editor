//! A program that Panda starts and ends with everything it started: a
//! process group on Unix, a job on Windows (DESIGN, "Windows"), where no
//! console window is shown for it either.

use std::io;
use std::process::{Child, Command};

/// A program started by [`start`].
#[derive(Debug)]
pub struct Started {
    pub child: Child,
    #[cfg(windows)]
    job: panda_windows::Job,
}

/// Starts `cmd`, apart from the terminal's Ctrl-C. (On Windows it is ended
/// with what it started when this is dropped, and when Panda ends, however
/// it ends.)
pub fn start(cmd: &mut Command) -> io::Result<Started> {
    #[cfg(unix)]
    {
        std::os::unix::process::CommandExt::process_group(cmd, 0);
        Ok(Started {
            child: cmd.spawn()?,
        })
    }
    #[cfg(windows)]
    {
        let (child, job) = panda_windows::spawn(cmd)?;
        Ok(Started { child, job })
    }
}

impl Started {
    /// Ends it at once, and everything it started. It is still to be
    /// waited for.
    pub fn kill(&mut self) {
        #[cfg(unix)]
        kill_group(self.child.id());
        #[cfg(windows)]
        self.job.end();
        let _ = self.child.kill();
    }
}

/// Ends the process group `id`, that of a program [`start`]ed.
#[cfg(unix)]
pub fn kill_group(id: u32) {
    if let Some(pid) = i32::try_from(id)
        .ok()
        .and_then(rustix::process::Pid::from_raw)
    {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
}

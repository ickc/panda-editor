//! What the tests ask of the system, the same on every one (compiled into
//! each test that needs it, by `#[path]`): links, and programs written in
//! bash, which on Windows is Git's.
//!
//! On Windows a symbolic link needs a privilege (an administrator's, or the
//! developer mode's), which GitHub's machines have: a test there that cannot
//! make one fails, and says why. A junction, which anybody can make, stands
//! beside it.
#![allow(dead_code)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A symbolic link at `at` to `to` (to a folder when `to` is one now).
#[track_caller]
pub fn symlink(to: impl AsRef<Path>, at: impl AsRef<Path>) {
    let (to, at) = (to.as_ref(), at.as_ref());
    #[cfg(unix)]
    let made = std::os::unix::fs::symlink(to, at);
    #[cfg(windows)]
    let made = {
        // (Windows takes a link's own `/` for a letter of a name)
        let to = PathBuf::from(to.as_os_str().to_string_lossy().replace('/', "\\"));
        let from = at.parent().unwrap_or(Path::new("")).join(&to);
        match from.is_dir() {
            true => std::os::windows::fs::symlink_dir(&to, at),
            false => std::os::windows::fs::symlink_file(&to, at),
        }
    };
    if let Err(e) = made {
        panic!("no symbolic link at {} ({e})", at.display());
    }
}

/// On Windows a junction at `at` to the folder `to`; a symbolic link
/// elsewhere.
#[track_caller]
pub fn junction(to: &Path, at: &Path) {
    #[cfg(not(windows))]
    symlink(to, at);
    #[cfg(windows)]
    {
        let done = Command::new("cmd")
            .args(["/d", "/c", "mklink", "/j"])
            .arg(at.as_os_str().to_string_lossy().replace('/', "\\"))
            .arg(to.as_os_str().to_string_lossy().replace('/', "\\"))
            .output()
            .unwrap();
        assert!(done.status.success(), "no junction: {done:?}");
    }
}

/// Removes the link `at` (Windows removes one to a folder as a folder).
#[track_caller]
pub fn unlink(at: &Path) {
    #[cfg(windows)]
    if std::fs::remove_dir(at).is_ok() {
        return;
    }
    std::fs::remove_file(at).unwrap();
}

/// Who may do what with a file or folder ([`access`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// The person alone.
    Mine,
    /// Others may read it too.
    OthersRead,
    /// Others may write it too.
    OthersWrite,
    /// Nobody may write it.
    ReadOnly,
    /// Nobody may list the folder; who knows a name in it may use it.
    Unlisted,
    /// Nobody may do anything with it.
    Closed,
}

/// Gives `path` that access: a mode, or on Windows an access list, by
/// `icacls` (`Mine` is there also what its folder gives, when that is the
/// person's alone, as a temporary folder's is). Root, on Unix, may do
/// everything all the same: a test asks first whether it was stopped.
#[track_caller]
pub fn access(path: &Path, a: Access) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let folder = std::fs::metadata(path).unwrap().is_dir();
        let mode = match a {
            Access::Mine => 0o600,
            Access::OthersRead => 0o644,
            Access::OthersWrite => 0o666,
            Access::ReadOnly => 0o444,
            Access::Unlisted => 0o200,
            Access::Closed => 0,
        };
        // (a folder's `x` with its owner's `w`, or its readers')
        let x = match a {
            Access::Unlisted => 0o100,
            _ if folder => (mode & 0o444) >> 2,
            _ => 0,
        };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode | x)).unwrap();
    }
    #[cfg(windows)]
    {
        let run = |args: &[&str]| {
            let done = Command::new("icacls")
                .arg(path)
                .args(args)
                .output()
                .unwrap();
            assert!(done.status.success(), "{args:?}: {done:?}");
        };
        // (S-1-1-0: Everyone)
        let inherit = if path.is_dir() { "(OI)(CI)" } else { "" };
        run(&["/reset"]);
        let (how, what) = match a {
            Access::Mine => return,
            Access::OthersRead => ("/grant", format!("{inherit}(RX)")),
            Access::OthersWrite => ("/grant", format!("{inherit}(M)")),
            Access::ReadOnly => ("/deny", "(WD,AD,DC)".to_string()),
            Access::Unlisted => ("/deny", "(RD)".to_string()),
            Access::Closed => ("/deny", "(RD,WD,AD,DC,X)".to_string()),
        };
        run(&[how, &format!("*S-1-1-0:{what}")]);
        // (a rename in its folder asks only the file)
        if a == Access::ReadOnly && path.is_dir() {
            run(&["/deny", "*S-1-1-0:(OI)(CI)(IO)(DE)"]);
        }
    }
}

/// `path` as bash and an address of ssh's take it: `/c/x/y` for `C:\x\y`.
pub fn posix(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(not(windows)) {
        return text;
    }
    let text = text.replace('\\', "/");
    match text.split_once(":/") {
        Some((drive, rest)) => format!("/{}/{rest}", drive.to_lowercase()),
        None => text,
    }
}

/// bash: the one on `PATH`; on Windows Git's, beside its `git.exe` (`PATH`
/// may first have a `bash.exe` of Windows' own, which starts a Linux).
pub fn bash() -> PathBuf {
    if cfg!(not(windows)) {
        return "bash".into();
    }
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|d| d.join("git.exe").is_file())
        .filter_map(|d| Some(d.parent()?.join("bin").join("bash.exe")))
        .chain([PathBuf::from(r"C:\Program Files\Git\bin\bash.exe")])
        .find(|b| b.is_file())
        .expect("Git for Windows, whose bash the tests' programs are written for")
}

/// The environment of a test's program that is given its own: `PATH`, and
/// on Windows what no program there runs without.
pub fn environment() -> Vec<(OsString, OsString)> {
    [
        "PATH",
        "SystemRoot",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "PATHEXT",
    ]
    .into_iter()
    .filter(|k| *k == "PATH" || cfg!(windows))
    .filter_map(|k| Some((k.into(), std::env::var_os(k)?)))
    .collect()
}

/// A program at `at` that is the bash script `text`, and what to start for
/// it: itself, or on Windows a `.cmd` beside it.
///
/// Written once (unchanged, it is not written again), then run once until
/// the system runs it: another test's thread that forks while this one
/// writes holds the file open for writing until its child runs its own
/// program ("Text file busy").
pub fn script(at: &Path, text: &str) -> PathBuf {
    let text = format!(
        "#!/bin/bash\n[ -n \"$PANDA_STAND_IN_PROBE\" ] && exit 0\n{}",
        text.trim_start_matches("#!/bin/bash\n")
            .trim_start_matches("#!/bin/sh\n")
    );
    if std::fs::read_to_string(at).ok().as_deref() != Some(text.as_str()) {
        let tmp = at.with_extension("tmp");
        std::fs::write(&tmp, &text).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::rename(&tmp, at).unwrap();
    }
    if cfg!(windows) {
        let cmd = at.with_extension("cmd");
        let line = format!("@\"{}\" \"%~dpn0\" %*\r\n", bash().display());
        std::fs::write(&cmd, line).unwrap();
        return cmd;
    }
    for _ in 0..200 {
        match Command::new(at).env("PANDA_STAND_IN_PROBE", "1").status() {
            Err(e) if e.raw_os_error() == Some(26) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            _ => break,
        }
    }
    at.to_path_buf()
}

/// Kills this process at once, with nothing run on the way out: SIGKILL,
/// or on Windows `TerminateProcess` (status 1).
pub fn killed_here() -> ! {
    let me = std::process::id().to_string();
    let _ = match cfg!(windows) {
        true => Command::new("taskkill").args(["/f", "/pid", &me]).output(),
        false => Command::new("kill").args(["-KILL", &me]).output(),
    };
    // (a Mac may let this thread run on for a moment: nothing more is to
    // be done)
    loop {
        std::thread::park();
    }
}

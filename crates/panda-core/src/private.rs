//! Files and folders of the person's alone: a mode on Unix, an access list
//! on Windows (DESIGN, "Windows"), where the machine's administrators and
//! the system itself are nobody's "others", as root is not on Unix.

use std::fs;
use std::io;
use std::path::Path;

/// What others than the person may do with a file or folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Others {
    pub read: bool,
    pub write: bool,
}

/// What others may do with the file or folder `path` itself (of a link, not
/// with what it leads to).
pub fn others(path: &Path) -> io::Result<Others> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let mode = fs::symlink_metadata(path)?.mode();
        Ok(Others {
            read: mode & 0o044 != 0,
            write: mode & 0o022 != 0,
        })
    }
    #[cfg(windows)]
    {
        let o = panda_windows::others(path)?;
        Ok(Others {
            read: o.read,
            write: o.write,
        })
    }
}

/// Makes the file or folder `path` the person's alone.
pub fn only_mine(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let folder = fs::metadata(path)?.is_dir();
        let mode = if folder { 0o700 } else { 0o600 };
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
    }
    #[cfg(windows)]
    panda_windows::only_mine(path)
}

/// Makes the folder `dir` of the data folder (and those above it) if it is
/// missing. One made where others may read or write (Unix's usual mode; on
/// Windows another drive's folders, which give every account of the machine
/// both, unless they say otherwise) is made the person's alone; where the
/// disk keeps no such thing, it is made all the same, and what is returned
/// says so. One that is there is the person's to share.
pub fn make_folder(dir: &Path) -> io::Result<Option<String>> {
    let there = dir.is_dir();
    made(dir, !there)
}

/// The same for a library's own folder in the data folder, which holds its
/// notes' text and is nobody's to share: made the person's alone on Unix
/// where it is there already too.
pub fn make_library_folder(dir: &Path) -> io::Result<Option<String>> {
    let there = dir.is_dir();
    made(dir, cfg!(unix) || !there)
}

fn made(dir: &Path, mine: bool) -> io::Result<Option<String>> {
    fs::create_dir_all(dir)?;
    if mine && others(dir)? != Others::default() {
        return Ok(only_mine(dir).err().map(|e| {
            format!(
                "others who use this computer may read and change Panda’s data in {} ({e})",
                dir.display()
            )
        }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_system::{Access, access};

    #[test]
    fn what_others_may_do() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        fs::write(&f, "x").unwrap();
        let may = |read, write| Others { read, write };
        for (a, o) in [
            (Access::OthersRead, may(true, false)),
            (Access::OthersWrite, may(true, true)),
            (Access::Mine, may(false, false)),
        ] {
            access(&f, a);
            assert_eq!(others(&f).unwrap(), o, "{a:?}");
        }
        access(&f, Access::OthersWrite);
        only_mine(&f).unwrap();
        assert_eq!(others(&f).unwrap(), may(false, false));
        assert_eq!(fs::read(&f).unwrap(), b"x");
    }

    #[cfg(unix)]
    #[test]
    fn a_librarys_folder_is_the_persons_alone() {
        let d = tempfile::tempdir().unwrap();
        access(d.path(), Access::OthersRead);
        let data = d.path().join("data");
        assert_eq!(make_folder(&data).unwrap(), None);
        assert_eq!(others(&data).unwrap(), Others::default());
        // one that is there is the person's to share, but not a library's
        access(&data, Access::OthersRead);
        assert_eq!(make_folder(&data).unwrap(), None);
        assert!(others(&data).unwrap().read);
        assert_eq!(make_library_folder(&data).unwrap(), None);
        assert_eq!(others(&data).unwrap(), Others::default());
    }

    /// A data folder where others may write (`--data D:\\panda`).
    #[cfg(windows)]
    #[test]
    fn a_data_folder_in_a_shared_place_is_the_persons() {
        let d = tempfile::tempdir().unwrap();
        access(d.path(), Access::OthersWrite);
        let data = d.path().join("data");
        assert_eq!(make_folder(&data).unwrap(), None);
        assert_eq!(others(&data).unwrap(), Others::default());
        fs::write(data.join("new"), "x").unwrap();
        assert_eq!(others(&data.join("new")).unwrap(), Others::default());
        // one that is there is the person's to share
        access(&data, Access::OthersRead);
        assert_eq!(make_folder(&data).unwrap(), None);
        assert!(others(&data).unwrap().read);
    }
}

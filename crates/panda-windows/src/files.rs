//! Files: a rename that never replaces, what a file is, what it carries.

use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, Prefix};

use windows_sys::Win32::Foundation::ERROR_MORE_DATA;
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, FILE_ADD_FILE, FILE_ADD_SUBDIRECTORY, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_READ_ATTRIBUTES, FileIdInfo, FileStreamInfo,
    GetDiskFreeSpaceExW, GetFileInformationByHandle, GetFileInformationByHandleEx,
    MOVEFILE_WRITE_THROUGH, MoveFileExW,
};

use crate::done;

/// `path` as the calls take it: absolute, ended by a zero, and with the
/// `\\?\` of a long path (which std adds by itself, and these calls ask
/// of their caller).
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let path = std::path::absolute(path)?;
    let mut w: Vec<u16> = path.as_os_str().encode_wide().collect();
    if w.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a path with a zero in it",
        ));
    }
    if w.len() >= 240
        && let Some(Component::Prefix(p)) = path.components().next()
    {
        let (head, from) = match p.kind() {
            Prefix::Disk(_) => (r"\\?\", 0),
            // (`\\server\share` is `\\?\UNC\server\share`)
            Prefix::UNC(..) => (r"\\?\UNC\", 2),
            _ => ("", 0),
        };
        w = head
            .encode_utf16()
            .chain(w[from..].iter().copied())
            .collect();
    }
    w.push(0);
    Ok(w)
}

/// Renames `from` (a file or a folder) to `to`, on one disk, only where
/// nothing is: `AlreadyExists` otherwise, decided by the file system in the
/// rename itself. (std's rename always replaces.)
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (wide(from)?, wide(to)?);
    // (neither MOVEFILE_REPLACE_EXISTING nor MOVEFILE_COPY_ALLOWED: another
    // disk is an error, never a copy)
    // SAFETY: both are zero-ended and outlive the call.
    #[allow(unsafe_code)]
    done(unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) })
}

/// What tells a file or a folder from every other: its disk's number and its
/// own there, which a file made again at the same path does not get (NTFS
/// counts the uses of a number in it). `links`: how many names it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub disk: u64,
    pub file: u128,
    pub links: u32,
}

/// The [`Identity`] of what `file` has open.
pub fn identity(file: &File) -> io::Result<Identity> {
    let h = file.as_raw_handle();
    let mut old = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open for the call; `old` is the structure asked for.
    #[allow(unsafe_code)]
    done(unsafe { GetFileInformationByHandle(h, &mut old) })?;
    let mut id = FILE_ID_INFO::default();
    let size = size_of::<FILE_ID_INFO>() as u32;
    // SAFETY: as above, `size` its size.
    #[allow(unsafe_code)]
    let new =
        done(unsafe { GetFileInformationByHandleEx(h, FileIdInfo, (&raw mut id).cast(), size) });
    Ok(match new {
        Ok(()) => Identity {
            disk: id.VolumeSerialNumber,
            file: u128::from_le_bytes(id.FileId.Identifier),
            links: old.nNumberOfLinks,
        },
        // (a file system without the longer numbers: FAT's, some servers')
        Err(_) => Identity {
            disk: old.dwVolumeSerialNumber.into(),
            file: u128::from(old.nFileIndexHigh) << 32 | u128::from(old.nFileIndexLow),
            links: old.nNumberOfLinks,
        },
    })
}

/// The [`Identity`] of the file or folder `path` itself (of a link, not of
/// what it leads to).
pub fn identity_at(path: &Path) -> io::Result<Identity> {
    let file = std::fs::OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    identity(&file)
}

/// Whether this person may make files and folders in the folder `path`.
pub fn may_write_in(path: &Path) -> bool {
    std::fs::OpenOptions::new()
        .access_mode(FILE_ADD_FILE | FILE_ADD_SUBDIRECTORY)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .is_ok()
}

/// Whether `file` carries named streams besides its content (NTFS's
/// `name:stream`: where a download came from, what a synchronizing program
/// notes). None on a file system that has no streams.
pub fn has_streams(file: &File) -> bool {
    // (a FILE_STREAM_INFO begins with the offset of the next one, 0 in the
    // last; the first is the content's own. Aligned as the call asks.)
    let mut buffer = [0u64; 512];
    let size = size_of_val(&buffer) as u32;
    // SAFETY: the handle is open for the call; the buffer is `size` bytes.
    #[allow(unsafe_code)]
    let got = done(unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileStreamInfo,
            buffer.as_mut_ptr().cast(),
            size,
        )
    });
    match got {
        Ok(()) => buffer[0] as u32 != 0,
        Err(e) => e.raw_os_error() == Some(ERROR_MORE_DATA as i32),
    }
}

/// The bytes free for this person on the disk of the folder `folder`.
pub fn free_space(folder: &Path) -> io::Result<u64> {
    let mut folder = wide(folder)?;
    // (a server's share is asked for with its last `\`)
    if folder[folder.len() - 2] != u16::from(b'\\') {
        folder.insert(folder.len() - 1, u16::from(b'\\'));
    }
    let mut free = 0;
    // SAFETY: zero-ended; `free` outlives the call; the others are not asked.
    #[allow(unsafe_code)]
    done(unsafe {
        GetDiskFreeSpaceExW(
            folder.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    })?;
    Ok(free)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_rename_never_replaces() {
        let d = tempfile::tempdir().unwrap();
        // (a path longer than Windows' old limit)
        let deep = d.path().join("x".repeat(120)).join("y".repeat(120));
        fs::create_dir_all(&deep).unwrap();
        for dir in [d.path(), &deep] {
            let at = |n: &str| dir.join(n);
            fs::write(at("a"), "a").unwrap();
            fs::write(at("b"), "b").unwrap();
            let e = move_new(&at("a"), &at("b")).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(fs::read(at("b")).unwrap(), b"b");
            move_new(&at("a"), &at("c")).unwrap();
            assert_eq!(fs::read(at("c")).unwrap(), b"a");
            assert!(!at("a").exists());
            // a folder, and not over one, an empty one either
            fs::create_dir(at("f")).unwrap();
            fs::create_dir(at("g")).unwrap();
            assert!(move_new(&at("f"), &at("g")).is_err());
            move_new(&at("f"), &at("h")).unwrap();
            assert!(at("h").is_dir());
        }
    }

    #[test]
    fn a_file_made_again_is_another() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a");
        fs::write(&p, "1").unwrap();
        let of = |p: &Path| identity(&File::open(p).unwrap()).unwrap();
        let first = of(&p);
        assert_eq!(of(&p), first);
        assert_eq!(first.links, 1);
        fs::hard_link(&p, d.path().join("b")).unwrap();
        assert_eq!(of(&d.path().join("b")).file, first.file);
        assert_eq!(of(&p).links, 2);
        fs::remove_file(d.path().join("b")).unwrap();
        fs::remove_file(&p).unwrap();
        fs::write(&p, "1").unwrap();
        assert_ne!(of(&p), first);
        assert_eq!(identity_at(&p).unwrap(), of(&p));
        assert!(may_write_in(d.path()));
    }

    #[test]
    fn streams_are_seen() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.md");
        fs::write(&p, "text").unwrap();
        assert!(!has_streams(&File::open(&p).unwrap()));
        fs::write(d.path().join("a.md:Zone.Identifier"), "[ZoneTransfer]").unwrap();
        assert!(has_streams(&File::open(&p).unwrap()));
        assert!(free_space(d.path()).unwrap() > 0);
    }
}

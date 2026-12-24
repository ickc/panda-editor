//! Who may read or write a file or a folder: Windows' access lists, where
//! Unix has a mode. "Others" is anybody but the person who runs Panda, the
//! system itself and the machine's administrators (who may take any file,
//! as root may).

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{GENERIC_ALL, GENERIC_READ, GENERIC_WRITE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo, SDDL_REVISION_1,
    SE_FILE_OBJECT, SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce, GetLengthSid, GetSecurityDescriptorControl,
    GetSecurityDescriptorDacl, GetTokenInformation, INHERIT_ONLY_ACE, INHERITED_ACE,
    OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    SE_DACL_PROTECTED, TOKEN_QUERY, TOKEN_USER, TokenUser, UNPROTECTED_DACL_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_APPEND_DATA, FILE_DELETE_CHILD, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_DATA, FILE_WRITE_DATA, READ_CONTROL, WRITE_DAC,
    WRITE_OWNER,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::{Handle, done};

/// What others may do with a file or a folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Others {
    pub read: bool,
    pub write: bool,
}

impl Others {
    const ALL: Others = Others {
        read: true,
        write: true,
    };

    pub fn any(self) -> bool {
        self.read || self.write
    }
}

/// `S-1-5-18`, the system.
const SYSTEM: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
/// `S-1-5-32-544`, the administrators.
const ADMINISTRATORS: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x20, 2, 0, 0];
/// `S-1-3-4`, whoever owns the file (its owner is looked at by itself).
const OWNER_RIGHTS: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 3, 4, 0, 0, 0];

/// One entry of an access list.
struct Entry {
    /// It grants (an entry of a kind not known here counts as one); else it
    /// refuses.
    grants: bool,
    flags: u32,
    mask: u32,
    sid: Vec<u8>,
}

/// A file's owner and access list, read.
struct Descriptor {
    owner: Vec<u8>,
    /// `None`: no list, which lets everybody do everything.
    list: Option<Vec<Entry>>,
    /// Nothing is inherited from the folder.
    protected: bool,
    raw: Local,
    dacl: *mut ACL,
}

/// Memory the system gave, freed when dropped.
struct Local(*mut core::ffi::c_void);

impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: given by the system to be freed so, once.
        #[allow(unsafe_code)]
        unsafe {
            LocalFree(self.0);
        }
    }
}

/// The bytes of an identifier.
fn bytes_of(sid: PSID) -> Vec<u8> {
    if sid.is_null() {
        return Vec::new();
    }
    // SAFETY: `sid` is a valid identifier inside a structure the caller holds;
    // its length is the system's word.
    #[allow(unsafe_code)]
    unsafe {
        std::slice::from_raw_parts(sid.cast::<u8>(), GetLengthSid(sid) as usize).to_vec()
    }
}

fn said(code: u32) -> io::Result<()> {
    match code {
        0 => Ok(()),
        e => Err(io::Error::from_raw_os_error(e as i32)),
    }
}

/// Opens a file or a folder itself (never what a link leads to) for its
/// access list.
fn open(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
}

fn descriptor(file: &File) -> io::Result<Descriptor> {
    let (mut owner, mut dacl, mut raw) = (null_mut(), null_mut(), null_mut());
    // SAFETY: the handle is open for the call; the three are written by it,
    // `owner` and `dacl` pointing into `raw`, which `Local` frees.
    #[allow(unsafe_code)]
    said(unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut raw,
        )
    })?;
    let raw = Local(raw);
    let (mut control, mut revision) = (0, 0);
    // SAFETY: `raw` is the descriptor just given.
    #[allow(unsafe_code)]
    done(unsafe { GetSecurityDescriptorControl(raw.0, &mut control, &mut revision) })?;
    Ok(Descriptor {
        owner: bytes_of(owner),
        list: (!dacl.is_null()).then(|| entries(dacl)).transpose()?,
        protected: control & SE_DACL_PROTECTED != 0,
        raw,
        dacl,
    })
}

fn entries(dacl: *const ACL) -> io::Result<Vec<Entry>> {
    // SAFETY: a list the system gave, not null.
    #[allow(unsafe_code)]
    let n = unsafe { (*dacl).AceCount };
    (0..u32::from(n))
        .map(|i| {
            let mut ace = null_mut();
            // SAFETY: `i` is one of the list's.
            #[allow(unsafe_code)]
            done(unsafe { GetAce(dacl, i, &mut ace) })?;
            // SAFETY: every entry begins with this header, and the entries of
            // these kinds go on with a mask and an identifier.
            #[allow(unsafe_code)]
            unsafe {
                let header = ace.cast::<ACE_HEADER>().read_unaligned();
                let mask = ace.cast::<u32>().add(1).read_unaligned();
                let flags = header.AceFlags.into();
                Ok(match header.AceType {
                    // ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE
                    t @ (0 | 1) => Entry {
                        grants: t == 0,
                        flags,
                        mask,
                        sid: bytes_of(ace.cast::<u32>().add(2).cast()),
                    },
                    _ => Entry {
                        grants: true,
                        flags,
                        mask,
                        sid: Vec::new(),
                    },
                })
            }
        })
        .collect()
}

/// The identifier of the person who runs this process.
fn me() -> io::Result<Vec<u8>> {
    let mut token = null_mut();
    // SAFETY: the process's own handle; `token` is written by the call and
    // closed by `Handle`.
    #[allow(unsafe_code)]
    done(unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) })?;
    let token = Handle(token);
    // (a TOKEN_USER and its identifier, 68 bytes at the most: aligned)
    let mut buffer = [0u64; 32];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: the buffer is `size` bytes, and holds a TOKEN_USER once the call
    // has succeeded, its identifier inside it.
    #[allow(unsafe_code)]
    unsafe {
        done(GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            size,
            &mut size,
        ))?;
        Ok(bytes_of((*buffer.as_ptr().cast::<TOKEN_USER>()).User.Sid))
    }
}

fn others_of(d: &Descriptor, me: &[u8]) -> Others {
    let mine = |sid: &[u8]| sid == me || sid == SYSTEM || sid == ADMINISTRATORS;
    let Some(list) = d.list.as_ref().filter(|_| mine(&d.owner)) else {
        // (no list at all; or another's file, whose owner may change its list)
        return Others::ALL;
    };
    let mut o = Others::default();
    for e in list {
        if !e.grants || e.flags & INHERIT_ONLY_ACE != 0 || mine(&e.sid) || e.sid == OWNER_RIGHTS {
            continue;
        }
        o.read |= e.mask & (FILE_READ_DATA | GENERIC_READ | GENERIC_ALL) != 0;
        o.write |= e.mask
            & (FILE_WRITE_DATA
                | FILE_APPEND_DATA
                | FILE_DELETE_CHILD
                | DELETE
                | WRITE_DAC
                | WRITE_OWNER
                | GENERIC_WRITE
                | GENERIC_ALL)
            != 0;
    }
    o
}

/// What others may do with the file or the folder `path` itself (not with
/// what a link leads to). Entries that refuse are not counted for anything,
/// so the answer may say more than others really may, never less.
pub fn others(path: &Path) -> io::Result<Others> {
    Ok(others_of(&descriptor(&open(path, READ_CONTROL)?)?, &me()?))
}

/// [`others`], of what `file` has open (for reading at least).
pub fn others_of_open(file: &File) -> io::Result<Others> {
    Ok(others_of(&descriptor(file)?, &me()?))
}

/// The identifier `sid` as text, `S-1-…`.
fn text(sid: &[u8]) -> String {
    let mut s = format!(
        "S-{}-{}",
        sid[0],
        sid[2..8].iter().fold(0u64, |n, b| n << 8 | u64::from(*b))
    );
    for part in sid[8..].as_chunks::<4>().0 {
        s += &format!("-{}", u32::from_le_bytes(*part));
    }
    s
}

/// Makes the file or the folder `path` the person's alone (and the
/// system's, and the administrators'): nothing is inherited from the folder
/// around it, and what is made in a folder later is as private. An error
/// where the file system keeps no access lists.
pub fn only_mine(path: &Path) -> io::Result<()> {
    let file = open(path, READ_CONTROL | WRITE_DAC)?;
    let inherit = if file.metadata()?.is_dir() {
        "OICI"
    } else {
        ""
    };
    let me = me()?;
    let all = |who: &str| format!("(A;{inherit};FA;;;{who})");
    let sddl = format!("D:P{}{}{}", all("SY"), all("BA"), all(&text(&me)));
    let wide: Vec<u16> = sddl.encode_utf16().chain([0]).collect();
    let mut raw: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: zero-ended text; `raw` is written by the call, `Local` frees it.
    #[allow(unsafe_code)]
    done(unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide.as_ptr(),
            SDDL_REVISION_1,
            &mut raw,
            null_mut(),
        )
    })?;
    let raw = Local(raw);
    let (mut present, mut defaulted, mut dacl) = (0, 0, null_mut());
    // SAFETY: `raw` is a whole descriptor; `dacl` points into it.
    #[allow(unsafe_code)]
    done(unsafe { GetSecurityDescriptorDacl(raw.0, &mut present, &mut dacl, &mut defaulted) })?;
    set(&file, dacl, true)?;
    if others_of(&descriptor(&file)?, &me).any() {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this disk does not keep a file to one person",
        ));
    }
    Ok(())
}

fn set(file: &File, dacl: *const ACL, protected: bool) -> io::Result<()> {
    let how = match protected {
        true => PROTECTED_DACL_SECURITY_INFORMATION,
        false => UNPROTECTED_DACL_SECURITY_INFORMATION,
    };
    // SAFETY: the handle is open with WRITE_DAC; `dacl` is a whole list its
    // caller holds.
    #[allow(unsafe_code)]
    said(unsafe {
        SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | how,
            null_mut(),
            null_mut(),
            dacl,
            null(),
        )
    })
}

/// Gives `new`, a file just made to take the place of the file `old` (in
/// any folder), the access list the person or a program gave `old`, when it
/// is more than what its folder gives; `new` is open with `READ_CONTROL`
/// and `WRITE_DAC`. Where the list cannot be given, an error only if others
/// could then do more with the new file than with the old.
pub fn keep_access(old: &Path, new: &File) -> io::Result<()> {
    // (not to be read: a file system without lists)
    let Ok(was) = open(old, READ_CONTROL).and_then(|f| descriptor(&f)) else {
        return Ok(());
    };
    let Some(list) = &was.list else {
        return Ok(());
    };
    // (what was inherited is inherited again: the whole list is given, and
    // the system replaces its inherited entries by the folder's)
    if !was.protected && list.iter().all(|e| e.flags & INHERITED_ACE != 0) {
        return Ok(());
    }
    let given = set(new, was.dacl, was.protected);
    let _ = &was.raw;
    given.or_else(|e| {
        let me = me()?;
        let (before, now) = (others_of(&was, &me), others_of(&descriptor(new)?, &me));
        if now.read && !before.read || now.write && !before.write {
            return Err(e);
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::process::Command;

    /// Lets everybody of the machine read `path` (`icacls`, Windows' own).
    fn grant(path: &Path, what: &str) {
        let done = Command::new("icacls")
            .arg(path)
            .args(["/grant", &format!("*S-1-1-0:{what}")])
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    }

    #[test]
    fn identifiers_as_text() {
        assert_eq!(text(SYSTEM), "S-1-5-18");
        assert_eq!(text(ADMINISTRATORS), "S-1-5-32-544");
        assert!(text(&me().unwrap()).starts_with("S-1-5-"));
    }

    #[test]
    fn a_folder_made_private_and_what_is_made_in_it() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("data");
        fs::create_dir(&folder).unwrap();
        grant(&folder, "(OI)(CI)(M)");
        assert_eq!(others(&folder).unwrap(), Others::ALL);
        fs::write(folder.join("before"), "x").unwrap();
        assert!(others(&folder.join("before")).unwrap().any());
        only_mine(&folder).unwrap();
        assert!(!others(&folder).unwrap().any());
        fs::write(folder.join("after"), "x").unwrap();
        for f in ["before", "after"] {
            assert!(!others(&folder.join(f)).unwrap().any(), "{f}");
        }
        assert_eq!(fs::read(folder.join("before")).unwrap(), b"x");
    }

    #[test]
    fn a_file_put_in_anothers_place_is_as_private() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("shared");
        fs::create_dir(&folder).unwrap();
        grant(&folder, "(OI)(CI)(R)");
        let old = folder.join("old");
        fs::write(&old, "x").unwrap();
        let new = |name: &str| {
            OpenOptions::new()
                .access_mode(GENERIC_WRITE | READ_CONTROL | WRITE_DAC)
                .create_new(true)
                .write(true)
                .open(folder.join(name))
                .unwrap()
        };
        let read = |name: &str| others(&folder.join(name)).unwrap();
        // as its folder gives: nothing to keep
        keep_access(&old, &new("a")).unwrap();
        assert_eq!(read("a"), read("old"));
        assert!(read("a").read && !read("a").write);
        // the person's alone
        only_mine(&old).unwrap();
        keep_access(&old, &new("b")).unwrap();
        assert!(!read("b").any());
        // more than its folder gives
        let wide = folder.join("wide");
        fs::write(&wide, "x").unwrap();
        grant(&wide, "(M)");
        keep_access(&wide, &new("c")).unwrap();
        assert_eq!(read("c"), Others::ALL);
    }
}

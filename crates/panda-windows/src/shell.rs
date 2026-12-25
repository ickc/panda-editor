//! What the person's own programs open, show and paste.

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use windows_sys::Win32::Foundation::GlobalFree;
use windows_sys::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
use windows_sys::Win32::UI::Shell::{
    ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems, ShellExecuteW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

use crate::done;

/// `s` as Windows takes a text: UTF-16 with a zero at its end.
fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

/// Opens `what`, an address (`https:`, `mailto:`) in the program the person
/// has for such, or a folder in File Explorer. Never with a file: that
/// could run it.
pub fn open(what: &str) -> io::Result<()> {
    let address = ["https://", "http://", "mailto:"]
        .iter()
        .any(|s| what.starts_with(s));
    if !address && !std::path::Path::new(what).is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "neither an address nor a folder",
        ));
    }
    if what.contains('\0') {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let (verb, what) = (wide(OsStr::new("open")), wide(OsStr::new(what)));
    // SAFETY: two texts that end with a zero and live through the call; the
    // other pointers may be null.
    #[allow(unsafe_code)]
    let answer = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            what.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    // (its documentation: a number over 32 is success)
    if answer as usize > 32 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Shows `path`, a file or a folder that is there, selected in its folder in
/// File Explorer. It is named to Windows as an item, never in a command
/// line, and nothing is opened or run but that folder.
pub fn reveal(path: &Path) -> io::Result<()> {
    if !path.is_absolute() || path.as_os_str().encode_wide().any(|c| c == 0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let path = wide(path.as_os_str());
    // (the call is COM's, which is started for a thread: one of its own, so
    // that nothing is assumed of the caller's)
    std::thread::spawn(move || {
        // SAFETY: COM started and ended on this thread, the end only where
        // the start succeeded; the path ends with a zero and lives through
        // the call; the item made of it is this function's own, freed once.
        // (With no item in the list, the first argument names the one to
        // select in its folder: the call's documentation.)
        #[allow(unsafe_code)]
        unsafe {
            let com = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let item = ILCreateFromPathW(path.as_ptr());
            let shown = if item.is_null() {
                Err(io::ErrorKind::NotFound.into())
            } else {
                let answer = SHOpenFolderAndSelectItems(item, 0, std::ptr::null(), 0);
                ILFree(item);
                match answer {
                    0.. => Ok(()),
                    code => Err(io::Error::from_raw_os_error(code)),
                }
            };
            if com >= 0 {
                CoUninitialize();
            }
            shown
        }
    })
    .join()
    .unwrap_or_else(|_| Err(io::Error::other("File Explorer could not be asked")))
}

/// Puts `text` on the clipboard, in place of what is there.
pub fn copy(text: &str) -> io::Result<()> {
    if text.contains('\0') {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let text = wide(OsStr::new(text));
    // (another program may have the clipboard open for a moment)
    let mut tries = 0;
    // SAFETY: no window, no pointer.
    #[allow(unsafe_code)]
    while let Err(e) = done(unsafe { OpenClipboard(std::ptr::null_mut()) }) {
        tries += 1;
        if tries == 20 {
            return Err(e);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let copied = put(&text);
    // SAFETY: opened above, closed once.
    #[allow(unsafe_code)]
    unsafe {
        CloseClipboard();
    }
    copied
}

/// `text` (with its zero) given to the clipboard, which is open.
fn put(text: &[u16]) -> io::Result<()> {
    // SAFETY: the memory is as long as the text copied into it while it is
    // locked; it is the clipboard's once that has taken it, and freed here
    // only where it has not.
    #[allow(unsafe_code)]
    unsafe {
        done(EmptyClipboard())?;
        let memory = GlobalAlloc(GMEM_MOVEABLE, size_of_val(text));
        if memory.is_null() {
            return Err(io::Error::last_os_error());
        }
        let at = GlobalLock(memory).cast::<u16>();
        if at.is_null() {
            let e = io::Error::last_os_error();
            GlobalFree(memory);
            return Err(e);
        }
        std::ptr::copy_nonoverlapping(text.as_ptr(), at, text.len());
        GlobalUnlock(memory);
        if SetClipboardData(u32::from(CF_UNICODETEXT), memory).is_null() {
            let e = io::Error::last_os_error();
            GlobalFree(memory);
            return Err(e);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// The clipboard's text, as PowerShell reads it.
    fn clipboard() -> String {
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command"])
            .arg("[Console]::OutputEncoding = [Text.Encoding]::UTF8; Get-Clipboard -Raw")
            .output()
            .unwrap();
        String::from_utf8(out.stdout)
            .unwrap()
            .trim_end()
            .to_string()
    }

    #[test]
    fn a_text_is_copied_whole() {
        for text in [r"C:\two words, #1\日 é.md", "short"] {
            super::copy(text).unwrap();
            assert_eq!(clipboard(), text);
        }
        assert!(super::copy("a\0b").is_err());
    }

    #[test]
    fn what_is_not_there_is_not_shown() {
        for what in [r"C:\nowhere\at all, #1.md", "relative.md", "a\0b"] {
            assert!(super::reveal(Path::new(what)).is_err(), "{what:?}");
        }
    }

    #[test]
    fn a_program_is_never_run() {
        let root = std::env::var("SYSTEMROOT").unwrap();
        for what in [
            format!(r"{root}\System32\cmd.exe"),
            "cmd.exe".to_string(),
            "file:///C:/Windows/System32/cmd.exe".to_string(),
            "ms-settings:".to_string(),
            r"C:\nowhere\at\all".to_string(),
        ] {
            assert!(super::open(&what).is_err(), "{what}");
        }
    }
}

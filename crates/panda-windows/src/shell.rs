//! What the person's own programs open.

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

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
    let wide = |s: &str| -> Vec<u16> { OsStr::new(s).encode_wide().chain([0]).collect() };
    let (verb, what) = (wide("open"), wide(what));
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

#[cfg(test)]
mod tests {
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

//! Standard streams: a program's own moved away from what it calls and
//! starts, and whether a pipe has something to read.

use std::fs::File;
use std::io;
use std::os::windows::io::{AsHandle, AsRawHandle, IntoRawHandle};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::ERROR_BROKEN_PIPE;
use windows_sys::Win32::System::Console::{STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetStdHandle};
use windows_sys::Win32::System::Pipes::PeekNamedPipe;

use crate::done;

/// Whether reading `pipe` answers at once: bytes are there, or its other
/// end is closed.
pub fn readable(pipe: &impl AsRawHandle) -> io::Result<bool> {
    let mut there = 0;
    // SAFETY: the handle is open for the call; only the count is asked for.
    #[allow(unsafe_code)]
    let looked = done(unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            &mut there,
            null_mut(),
        )
    });
    match looked {
        Ok(()) => Ok(there > 0),
        Err(e) if e.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) => Ok(true),
        Err(e) => Err(e),
    }
}

/// This process's standard output and input as files of its own, which no
/// program it starts inherits; then standard output is standard error, and
/// standard input is `NUL`, for Rust, for the C libraries in this process
/// and for the programs it starts.
pub fn apart() -> io::Result<(File, File)> {
    let own = |h: std::os::windows::io::BorrowedHandle| h.try_clone_to_owned().map(File::from);
    let out = own(io::stdout().as_handle())?;
    let input = own(io::stdin().as_handle())?;
    let to_err = own(io::stderr().as_handle())?;
    let nul = File::open("NUL")?;
    // The C runtime keeps numbers of its own for the streams, set when the
    // process began: 1 made 2's, 0 made NUL's.
    // SAFETY: C's own descriptors; `for_c` is given to it, and it closes it.
    #[allow(unsafe_code)]
    unsafe {
        libc::dup2(2, 1);
        let for_c = libc::open_osfhandle(nul.try_clone()?.into_raw_handle() as _, 0);
        if for_c >= 0 {
            libc::dup2(for_c, 0);
            libc::close(for_c);
        }
    }
    // (and Windows' own, which Rust and the programs started read; the two
    // files are the process's until it ends)
    // SAFETY: open handles, never closed again.
    #[allow(unsafe_code)]
    unsafe {
        done(SetStdHandle(STD_OUTPUT_HANDLE, to_err.into_raw_handle()))?;
        done(SetStdHandle(STD_INPUT_HANDLE, nul.into_raw_handle()))?;
    }
    Ok((out, input))
}

//! The few calls of Windows' that Rust's std does not give (DESIGN,
//! "Windows"), each wrapped so that what is around it is safe Rust: a
//! rename that never replaces, who may read or write a file, what tells one
//! file from another, whether a process has ended, a program ended with
//! what it started, the Site view worker's standard streams, an address
//! opened in the person's browser, a file shown in File Explorer, a text put
//! on the clipboard.
//!
//! The crate's `unsafe` is these calls. Nothing of it is compiled on
//! another system.
#![cfg(windows)]

mod access;
mod files;
mod processes;
mod shell;
mod streams;

pub use access::{Others, keep_access, only_mine, others, others_of_open};
pub use files::{Identity, free_space, has_streams, identity, identity_at, may_write_in, move_new};
pub use processes::{Job, has_ended, interrupt, own_console, spawn};
pub use shell::{copy, open, reveal};
pub use streams::{apart, readable};

use std::io;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};

/// A call's answer: zero is a failure, `GetLastError` says which.
fn done(ok: windows_sys::core::BOOL) -> io::Result<()> {
    match ok {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// A handle of this crate's, closed when dropped.
struct Handle(HANDLE);

// SAFETY: a kernel handle is a number any thread of the process may use.
#[allow(unsafe_code)]
unsafe impl Send for Handle {}
// SAFETY: as above; the calls made with it are the kernel's, which orders them.
#[allow(unsafe_code)]
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is this value's own, closed once.
        #[allow(unsafe_code)]
        unsafe {
            CloseHandle(self.0);
        }
    }
}

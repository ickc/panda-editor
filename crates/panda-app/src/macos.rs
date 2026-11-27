//! What the App Sandbox asks of the application, through Apple's own
//! calls (objc2's bindings): a folder the person chose is the
//! application's for this run only, and a security-scoped bookmark is what
//! opens it again at a later launch; a web address goes to the default
//! browser; a folder is shown in the Finder; a window is put in another's
//! tabs. The only `unsafe` of the application is here: the methods that
//! objc2 leaves `unsafe` (a pointer argument; a balance of start and stop
//! calls, which `HELD` keeps) and a window's pointer given by Tauri.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_app_kit::{NSWindow, NSWindowOrderingMode, NSWorkspace};
use objc2_foundation::{
    NSData, NSString, NSURL, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions,
};

thread_local! {
    /// What is being accessed through a bookmark, by its path: held while
    /// its server runs, let go when it stops. (The main thread's: every
    /// opening and stopping is done there.)
    static HELD: RefCell<HashMap<PathBuf, Retained<NSURL>>> = RefCell::new(HashMap::new());
}

/// A bookmark of `path` (a folder or a file), which the process may use
/// now (chosen in a dialog, dropped on the Dock's icon, or resolved from a
/// bookmark), that opens it again at a later launch.
pub fn bookmark(path: &Path) -> Result<Vec<u8>, String> {
    let url = if path.is_dir() {
        NSURL::from_directory_path(path)
    } else {
        NSURL::from_file_path(path)
    }
    .ok_or("not a path the system can name")?;
    url.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
        NSURLBookmarkCreationOptions::WithSecurityScope,
        None,
        None,
    )
    .map(|data| data.to_vec())
    .map_err(|e| e.localizedDescription().to_string())
}

/// What a bookmark gives back.
pub struct Resolved {
    pub path: PathBuf,
    /// A new bookmark, when the system says the old one is stale (moved,
    /// renamed, or replaced by a save): kept in its place.
    pub renewed: Option<Vec<u8>>,
}

/// Resolves `bookmark` and starts accessing what it names, until
/// [`let_go`] of its path (once: a second opening of a path already held
/// is let go at once, so that starts and stops stay balanced).
pub fn open_bookmark(bookmark: &[u8]) -> Result<Resolved, String> {
    let data = NSData::with_bytes(bookmark);
    let mut stale = Bool::NO;
    // SAFETY: `stale` is a valid pointer for the call's length.
    let url = unsafe {
        NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
            &data,
            NSURLBookmarkResolutionOptions::WithSecurityScope
                | NSURLBookmarkResolutionOptions::WithoutUI,
            None,
            &mut stale,
        )
    }
    .map_err(|e| e.localizedDescription().to_string())?;
    let path = url.to_file_path().ok_or("the bookmark names no file")?;
    // SAFETY: balanced by the stop below or in `let_go`, which `HELD`
    // makes sure of.
    if !unsafe { url.startAccessingSecurityScopedResource() } {
        return Err("the system refused access to it".into());
    }
    let renewed = if stale.as_bool() {
        url.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::WithSecurityScope,
            None,
            None,
        )
        .ok()
        .map(|d| d.to_vec())
    } else {
        None
    };
    HELD.with(|h| {
        let mut held = h.borrow_mut();
        if held.contains_key(&path) {
            // SAFETY: started just above, once.
            unsafe { url.stopAccessingSecurityScopedResource() };
        } else {
            held.insert(path.clone(), url);
        }
    });
    Ok(Resolved { path, renewed })
}

/// Stops accessing `path`, if it was opened through a bookmark.
pub fn let_go(path: &Path) {
    if let Some(url) = HELD.with(|h| h.borrow_mut().remove(path)) {
        // SAFETY: it was started in `open_bookmark`, once.
        unsafe { url.stopAccessingSecurityScopedResource() };
    }
}

/// Stops accessing everything opened through a bookmark.
pub fn let_go_all() {
    let all: Vec<Retained<NSURL>> = HELD.with(|h| h.borrow_mut().drain().map(|(_, u)| u).collect());
    for url in all {
        // SAFETY: each was started in `open_bookmark`, once.
        unsafe { url.stopAccessingSecurityScopedResource() };
    }
}

/// Opens `address` (`http`, `https` or `mailto`: `panda_server::shell`
/// decided) in the person's default browser or mail program.
pub fn open_in_browser(address: &str) -> bool {
    let Some(url) = NSURL::URLWithString(&NSString::from_str(address)) else {
        return false;
    };
    NSWorkspace::sharedWorkspace().openURL(&url)
}

/// Shows `path` selected in a Finder window (tried in the sandbox on a
/// folder of the application's container).
pub fn reveal(path: &Path) -> bool {
    NSWorkspace::sharedWorkspace().selectFile_inFileViewerRootedAtPath(
        Some(&NSString::from_str(&path.to_string_lossy())),
        &NSString::from_str(""),
    )
}

/// Puts the window `child` among `parent`'s tabs, after it (both
/// `NSWindow` pointers that Tauri gives, `ns_window`). On the main thread.
pub fn add_tab(parent: *mut std::ffi::c_void, child: *mut std::ffi::c_void) {
    if parent.is_null() || child.is_null() {
        return;
    }
    // SAFETY: Tauri's `ns_window` gives each window's own `NSWindow`,
    // alive while its window is (both are, on this thread, for the call).
    let (parent, child) = unsafe { (&*parent.cast::<NSWindow>(), &*child.cast::<NSWindow>()) };
    parent.addTabbedWindow_ordered(child, NSWindowOrderingMode::Above);
}

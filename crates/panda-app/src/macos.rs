//! What the App Sandbox asks of the application, through Apple's own
//! calls (objc2's bindings): a folder the person chose is the
//! application's for this run only, and a security-scoped bookmark is what
//! opens it again at a later launch; and a web address goes to the default
//! browser. The only `unsafe` of the application is here: three methods
//! that objc2 leaves `unsafe` (a pointer argument; a balance of start and
//! stop calls, which `HELD` keeps).

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{
    NSData, NSString, NSURL, NSURLBookmarkCreationOptions, NSURLBookmarkResolutionOptions,
};

thread_local! {
    /// The folder being accessed through its bookmark: one at a time,
    /// let go when another is opened. (The main thread's: every opening
    /// is done there.)
    static HELD: RefCell<Option<Retained<NSURL>>> = const { RefCell::new(None) };
}

/// A bookmark of `folder`, which the process may use now (chosen in the
/// dialog, dropped on the Dock's icon, or resolved from a bookmark), that
/// opens it again at a later launch.
pub fn bookmark(folder: &Path) -> Result<Vec<u8>, String> {
    let url = NSURL::from_directory_path(folder).ok_or("not a path the system can name")?;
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
    /// A new bookmark, when the system says the old one is stale (the
    /// folder moved or renamed): kept in its place.
    pub renewed: Option<Vec<u8>>,
}

/// Resolves `bookmark` and starts accessing its folder (the one accessed
/// before is let go): the process may use it until another is opened.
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
    // SAFETY: balanced by the stop in `let_go`, which `HELD` makes sure of.
    if !unsafe { url.startAccessingSecurityScopedResource() } {
        return Err("the system refused access to it".into());
    }
    let_go();
    HELD.with(|h| *h.borrow_mut() = Some(url));
    let renewed = if stale.as_bool() {
        bookmark_of_held()
    } else {
        None
    };
    Ok(Resolved { path, renewed })
}

fn bookmark_of_held() -> Option<Vec<u8>> {
    HELD.with(|h| {
        let held = h.borrow();
        let url = held.as_ref()?;
        url.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            NSURLBookmarkCreationOptions::WithSecurityScope,
            None,
            None,
        )
        .ok()
        .map(|d| d.to_vec())
    })
}

/// Stops accessing the folder opened through a bookmark, if any.
pub fn let_go() {
    if let Some(url) = HELD.with(|h| h.borrow_mut().take()) {
        // SAFETY: it was started in `open_bookmark`, once.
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

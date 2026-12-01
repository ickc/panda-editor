//! What the App Sandbox asks of the application, through Apple's own
//! calls (objc2's bindings): a folder the person chose is the
//! application's for this run only, and a security-scoped bookmark is what
//! opens it again at a later launch; a web address goes to the default
//! browser; a folder is shown in the Finder; a library's window made one
//! of macOS's own tabs, labelled by the library. The only `unsafe` of the
//! application is here: the methods that objc2 leaves `unsafe` (a pointer
//! argument; a balance of start and stop calls, which `HELD` keeps) and a
//! window's pointer given by Tauri.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use objc2::rc::Retained;
use objc2::runtime::Bool;
use objc2_app_kit::{NSWindow, NSWindowTabbingMode, NSWorkspace};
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

/// The `NSWindow` of Tauri's `ns_window` pointer, if any.
fn window<'a>(window: *mut std::ffi::c_void) -> Option<&'a NSWindow> {
    // SAFETY: Tauri's `ns_window` gives the window's own `NSWindow`, alive
    // while its window is; every caller holds the window and is on the main
    // thread for the call, and keeps no reference after it.
    (!window.is_null()).then(|| unsafe { &*window.cast::<NSWindow>() })
}

/// Makes the window (Tauri's `ns_window`) one of macOS's own tabs among
/// the application's other windows (they share a tabbing identifier),
/// whatever the person's "Prefer tabs" setting: its tabbing mode
/// "preferred" (tried: merged under each
/// of the setting's values; "automatic" merged only under Always). Its
/// tab is labelled `name` (the library's), apart from the window's title,
/// which stays the note's (`NSWindowTab`'s own title). On the main thread,
/// before the window is shown.
pub fn library_tab(ns_window: *mut std::ffi::c_void, name: &str) {
    let Some(w) = window(ns_window) else {
        return;
    };
    w.setTabbingMode(NSWindowTabbingMode::Preferred);
    w.tab().setTitle(Some(&NSString::from_str(name)));
}

/// The bench build's look at the windows and its synthesized keys and menu
/// choices (the launch check's). Never in the shipped bundle.
#[cfg(feature = "bench")]
pub mod bench {
    use super::*;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::NSPoint;

    /// What AppKit says of the window: its number, whether it is the key
    /// window, its tab group (the windows' numbers in order), the selected
    /// tab's number, whether the tab bar shows, its tab's label and its
    /// title.
    pub struct Seen {
        pub number: isize,
        pub key: bool,
        pub group: Vec<isize>,
        pub selected: isize,
        pub bar: bool,
        pub tab: String,
        pub title: String,
    }

    pub fn seen(ns_window: *mut std::ffi::c_void) -> Option<Seen> {
        let w = window(ns_window)?;
        let group = w.tabGroup();
        Some(Seen {
            number: w.windowNumber(),
            key: w.isKeyWindow(),
            group: group
                .as_ref()
                .map(|g| g.windows().iter().map(|x| x.windowNumber()).collect())
                .unwrap_or_default(),
            selected: group
                .as_ref()
                .and_then(|g| g.selectedWindow())
                .map_or(-1, |x| x.windowNumber()),
            bar: group.as_ref().is_some_and(|g| g.isTabBarVisible()),
            tab: w.tab().title().to_string(),
            title: w.title().to_string(),
        })
    }

    /// Makes the window the key window and brings it to the front.
    pub fn make_key(ns_window: *mut std::ffi::c_void) {
        if let Some(w) = window(ns_window) {
            w.makeKeyAndOrderFront(None);
        }
    }

    /// Chooses the item `title` of the main menu's menu `menu`, as a click
    /// does (`performActionForItemAtIndex:`). Whether there was one.
    pub fn choose(menu: &str, title: &str) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let Some(main) = NSApplication::sharedApplication(mtm).mainMenu() else {
            return false;
        };
        let Some(sub) = main
            .itemArray()
            .iter()
            .filter_map(|i| i.submenu())
            .find(|s| s.title().to_string() == menu)
        else {
            return false;
        };
        let i = sub.indexOfItemWithTitle(&NSString::from_str(title));
        if i < 0 {
            return false;
        }
        sub.performActionForItemAtIndex(i);
        true
    }

    /// A key pressed (down, then up), synthesized and given to `NSApp`'s
    /// `sendEvent:`, the ordinary path of a key: the key window's views
    /// (the web view, the page), then the menus. `spec`: `cmd+w`,
    /// `ctrl+shift+tab`, `cmd+shift+]`, ….
    pub fn key(ns_window: *mut std::ffi::c_void, spec: &str) -> Result<(), String> {
        let mtm = MainThreadMarker::new().ok_or("not the main thread")?;
        let w = window(ns_window).ok_or("no window")?;
        let mut flags = NSEventModifierFlags::empty();
        let mut shift = false;
        let mut base = "";
        for part in spec.split('+') {
            match part {
                "cmd" => flags |= NSEventModifierFlags::Command,
                "ctrl" => flags |= NSEventModifierFlags::Control,
                "alt" => flags |= NSEventModifierFlags::Option,
                "shift" => {
                    flags |= NSEventModifierFlags::Shift;
                    shift = true;
                }
                k => base = k,
            }
        }
        let (code, plain, shifted): (u16, &str, &str) = match base {
            "w" => (13, "w", "W"),
            "t" => (17, "t", "T"),
            "n" => (45, "n", "N"),
            "tab" => (48, "\t", "\u{19}"),
            "]" => (30, "]", "}"),
            "[" => (33, "[", "{"),
            // (the tab of a number: Ctrl-1 and Ctrl-2)
            "1" => (18, "1", "!"),
            "2" => (19, "2", "@"),
            _ => return Err(format!("unknown key {base}")),
        };
        let chars = NSString::from_str(if shift { shifted } else { plain });
        let app = NSApplication::sharedApplication(mtm);
        for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                NSPoint::new(0.0, 0.0),
                flags,
                0.0,
                w.windowNumber(),
                None,
                &chars,
                &chars,
                false,
                code,
            )
            .ok_or("no event made")?;
            app.sendEvent(&event);
        }
        Ok(())
    }
}

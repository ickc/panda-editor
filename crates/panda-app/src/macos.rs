//! What the App Sandbox asks of the application, through Apple's own
//! calls (objc2's bindings): a folder the person chose is the
//! application's for this run only, and a security-scoped bookmark is what
//! opens it again at a later launch; a web address goes to the default
//! browser; a folder is shown in the Finder; a library's window made one
//! of macOS's own tabs, labelled by the library; the menus' keys, hidden
//! items and the Window menu's tab items, and what their items say now
//! (greyed, ticked, their words). The only `unsafe` of the
//! application is here: the methods that objc2 leaves `unsafe` (a pointer
//! argument; a balance of start and stop calls, which `HELD` keeps) and a
//! window's pointer given by Tauri.

#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::runtime::Bool;
use objc2::{MainThreadMarker, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSApplication, NSEvent, NSEventMask,
    NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem, NSModalResponse, NSPasteboard,
    NSPasteboardTypeString, NSWindow, NSWindowTabbingMode, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSData, NSDictionary, NSNumber, NSString, NSURL, NSURLBookmarkCreationOptions,
    NSURLBookmarkResolutionOptions, NSUserDefaults,
};

thread_local! {
    /// What is being accessed through a bookmark, by its path: held while
    /// its server runs, let go when it stops. (The main thread's: every
    /// opening and stopping is done there.)
    static HELD: RefCell<HashMap<PathBuf, Retained<NSURL>>> = RefCell::new(HashMap::new());
    /// The alerts shown (`alert`), for Esc and Cmd-. (`watch_alert_keys`):
    /// weak, so that an alert answered goes as AppKit lets it go.
    static ALERTS: RefCell<Vec<Weak<NSAlert>>> = const { RefCell::new(Vec::new()) };
    /// Whether the monitor of Esc and Cmd-. is there (made at the first
    /// alert, for the process's life).
    static ALERT_KEYS: Cell<bool> = const { Cell::new(false) };
    /// The menu bar's items that say their state (`set_menu_items`), by
    /// their key (`menubar::ItemNow::key`), with their two words (a
    /// switch's `on` words beside its title).
    static STATEFUL: RefCell<HashMap<String, Stateful>> = RefCell::new(HashMap::new());
}

/// An item of the menu bar that says its state, and its words (read by
/// the bench, which finds a switch by either).
#[cfg_attr(not(feature = "bench"), allow(dead_code))]
struct Stateful {
    item: Retained<NSMenuItem>,
    title: &'static str,
    on: Option<&'static str>,
}

/// The bookmarks' kind: security-scoped in the App Sandbox (what opens a
/// folder again there); plain in the GitHub build, which needs no grant (a
/// bookmark still follows a folder moved or renamed).
#[cfg(not(feature = "github"))]
const CREATE: NSURLBookmarkCreationOptions = NSURLBookmarkCreationOptions::WithSecurityScope;
#[cfg(feature = "github")]
const CREATE: NSURLBookmarkCreationOptions = NSURLBookmarkCreationOptions(0);
#[cfg(not(feature = "github"))]
const RESOLVE: NSURLBookmarkResolutionOptions = NSURLBookmarkResolutionOptions(
    NSURLBookmarkResolutionOptions::WithSecurityScope.0
        | NSURLBookmarkResolutionOptions::WithoutUI.0,
);
#[cfg(feature = "github")]
const RESOLVE: NSURLBookmarkResolutionOptions = NSURLBookmarkResolutionOptions::WithoutUI;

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
        CREATE,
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
            RESOLVE,
            None,
            &mut stale,
        )
    }
    .map_err(|e| e.localizedDescription().to_string())?;
    let path = url.to_file_path().ok_or("the bookmark names no file")?;
    let renewed = if stale.as_bool() || !crate::SANDBOXED {
        // (the GitHub build: made again each time, plain, so that one of
        // the sandboxed build's, carried over, becomes plain)
        url.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
            CREATE,
            None,
            None,
        )
        .ok()
        .map(|d| d.to_vec())
    } else {
        None
    };
    if !crate::SANDBOXED {
        // (nothing to hold outside the sandbox)
        return Ok(Resolved { path, renewed });
    }
    // SAFETY: balanced by the stop below or in `let_go`, which `HELD`
    // makes sure of.
    if !unsafe { url.startAccessingSecurityScopedResource() } {
        return Err("the system refused access to it".into());
    }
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

/// Shows `path`, which is there, selected in its folder in a Finder window
/// (DESIGN, "A file's place on the computer"): macOS's own call for that,
/// which never opens the file. The Finder says nothing of how it went. False: `path` is not text, which a Mac's always is.
pub fn reveal(path: &Path) -> bool {
    let Some(path) = path.to_str() else {
        return false;
    };
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    NSWorkspace::sharedWorkspace().activateFileViewerSelectingURLs(&NSArray::from_slice(&[&*url]));
    true
}

/// Puts `text` on the clipboard, in place of what is there.
pub fn copy(text: &str) -> bool {
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    // SAFETY: AppKit's constant, a static it defines for the process's life.
    let kind = unsafe { NSPasteboardTypeString };
    board.setString_forType(&NSString::from_str(text), kind)
}

/// How [`alert`] showed its message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    /// As a sheet on one of Panda's windows.
    Sheet,
    /// As the application's own alert: no window to put it on.
    Alone,
}

/// Shows `text` as an alert of Panda's own (DESIGN, "Alerts on the Mac"):
/// a sheet on the window in front when Panda has
/// one on the screen, the application's own alert when it has none. Either
/// way it belongs to Panda: it takes Return and Esc, it comes with Panda
/// at Cmd-Tab, it floats over no other application, and it is gone when
/// Panda quits. (Never through `CFUserNotificationDisplayAlert`, where the
/// dialog plug-in sends a message that has no parent window: that alert is
/// macOS's, over everything, and outlives Panda.) On the main thread; the
/// sheet returns at once, the application's own alert when it is dismissed.
/// Its one button, OK, takes Return; Esc and Cmd-. end it as OK does
/// (`watch_alert_keys`: macOS gives them only to a button titled Cancel).
pub fn alert(text: &str) -> Option<Shown> {
    let mtm = MainThreadMarker::new()?;
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&NSString::from_str("Panda"));
    alert.setInformativeText(&NSString::from_str(text));
    Some(show_alert(mtm, &alert, |_| {}))
}

/// Panda > Install Command Line Tool…'s sheet (DESIGN, "The panda
/// command"): `text` around the line, and two buttons, Copy (the default:
/// Return), which puts `line` on the pasteboard, and Done (Esc and Cmd-.,
/// as [`alert`]'s OK). Either ends it, as every alert's button does. Shown
/// as [`alert`]'s are, on the main thread.
pub fn install_sheet(text: &str, line: &str) -> Option<Shown> {
    let mtm = MainThreadMarker::new()?;
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str("The panda command"));
    alert.setInformativeText(&NSString::from_str(text));
    alert.addButtonWithTitle(&NSString::from_str("Copy"));
    alert.addButtonWithTitle(&NSString::from_str("Done"));
    let line = line.to_owned();
    Some(show_alert(mtm, &alert, move |answer| {
        if answer == NSAlertFirstButtonReturn {
            let copied = copy(&line);
            if cfg!(feature = "bench") {
                eprintln!("bench: install copied {copied}");
            }
        }
    }))
}

/// Shows `alert` (made by [`alert`] or [`install_sheet`]) and calls
/// `answered` with the button that ended it: a sheet on the window in
/// front when Panda has one on the screen, the application's own alert
/// when it has none. Its last button takes Esc and Cmd-.
/// (`watch_alert_keys`).
fn show_alert(
    mtm: MainThreadMarker,
    alert: &Retained<NSAlert>,
    answered: impl Fn(NSModalResponse) + 'static,
) -> Shown {
    let app = NSApplication::sharedApplication(mtm);
    watch_alert_keys();
    ALERTS.with(|a| {
        let mut a = a.borrow_mut();
        a.retain(|w| w.load().is_some());
        a.push(Weak::from_retained(alert));
    });
    let usable = |w: &NSWindow| w.isVisible() && !w.isMiniaturized() && w.canBecomeMainWindow();
    let front = [app.keyWindow(), app.mainWindow()]
        .into_iter()
        .flatten()
        // (a sheet's parent, not the sheet: a second message waits its turn
        // on the same window)
        .map(|w| w.sheetParent().unwrap_or(w))
        .find(|w| usable(w))
        .or_else(|| app.windows().iter().find(|w| usable(w)));
    let shown = match front {
        Some(_) => Shown::Sheet,
        None => Shown::Alone,
    };
    // (said before it is shown: the application's own alert returns only
    // when it is answered)
    if cfg!(feature = "bench") {
        eprintln!("bench: alert {shown:?}");
    }
    match front {
        Some(window) => {
            let block = RcBlock::new(answered);
            alert.beginSheetModalForWindow_completionHandler(&window, Some(&block));
        }
        None => {
            // (in front, so that Return reaches it; `activate` is macOS
            // 14's, Panda runs on 13)
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
            answered(alert.runModal());
        }
    }
    shown
}

/// Esc and Cmd-. on an alert of [`alert`]'s, a sheet or alone: its OK
/// clicked, as Return does; on one with more
/// buttons ([`install_sheet`]), its last, the one that does nothing. An alert with one
/// button takes neither key (AppKit gives Esc only to a button titled
/// Cancel, and a button holds one key: Return is OK's), so a local monitor
/// of AppKit's key events, made once, sees them first: a key of an alert's
/// own window (the key window while it is up) is taken there; any other
/// goes on.
fn watch_alert_keys() {
    if ALERT_KEYS.with(|w| w.replace(true)) {
        return;
    }
    let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit gives the monitor a live event for the call.
        let e = unsafe { event.as_ref() };
        if e.r#type() != NSEventType::KeyDown {
            return event.as_ptr();
        }
        let flags = e.modifierFlags() & NSEventModifierFlags::DeviceIndependentFlagsMask;
        let held = NSEventModifierFlags::Command
            | NSEventModifierFlags::Control
            | NSEventModifierFlags::Option
            | NSEventModifierFlags::Shift;
        // Esc alone (its key code: the same on every layout), or Cmd-. (by
        // the character: where the layout has it)
        let cancel = (e.keyCode() == 53 && !flags.intersects(held))
            || ((flags & held) == NSEventModifierFlags::Command
                && e.charactersIgnoringModifiers()
                    .is_some_and(|c| c.to_string() == "."));
        if !cancel {
            return event.as_ptr();
        }
        // (AppKit calls the monitor on the main thread)
        let Some(window) = MainThreadMarker::new().and_then(|mtm| e.window(mtm)) else {
            return event.as_ptr();
        };
        // (the borrow ends before the click, which may show the next alert)
        let ok = ALERTS.with(|a| {
            a.borrow()
                .iter()
                .filter_map(Weak::load)
                .find(|al| Retained::as_ptr(&al.window()) == Retained::as_ptr(&window))
                .and_then(|al| al.buttons().lastObject())
        });
        match ok {
            Some(ok) => {
                // SAFETY: no sender (the argument objc2 cannot check), on
                // the main thread, the button alive (held here).
                unsafe { ok.performClick(None) };
                std::ptr::null_mut()
            }
            None => event.as_ptr(),
        }
    });
    // SAFETY: the block returns the event it was given, or null (dropped),
    // as the method asks.
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
    };
    // (kept for the process's life: never removed)
    std::mem::forget(monitor);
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

/// The menu `path` names (its titles, from the menu bar down).
fn menu_at(path: &[&str]) -> Option<Retained<NSMenu>> {
    let mtm = MainThreadMarker::new()?;
    let mut menu = NSApplication::sharedApplication(mtm).mainMenu()?;
    for title in path {
        menu = menu
            .itemArray()
            .iter()
            .filter_map(|i| i.submenu())
            .find(|s| s.title().to_string() == *title)?;
    }
    Some(menu)
}

/// The `nth` item titled `title` of `menu`.
fn item_of(menu: &NSMenu, title: &str, nth: usize) -> Option<Retained<NSMenuItem>> {
    menu.itemArray()
        .iter()
        .filter(|i| i.title().to_string() == title)
        .nth(nth)
}

/// What Tauri's menus cannot give, given to the items once the menu bar is
/// set (DESIGN, "The menu bar"): each key (AppKit's key equivalent and its
/// modifiers: `+`, Shift-Tab and the rest alike), a hidden item (Zoom In's
/// second key, Cmd-=), the Window menu's tab items their action,
/// AppKit's own of the key window (`selectNextTab:` and the others), and
/// Edit's Paste and Match Style the web view's `pasteAsPlainText:`, each
/// found through the responder chain (no target). On the main thread.
pub fn finish_menus(items: &[super::Finish]) {
    for f in items {
        let Some(item) = menu_at(&f.path).and_then(|m| item_of(&m, f.title, f.nth)) else {
            eprintln!("panda: no menu item {}/{}", f.path.join("/"), f.title);
            continue;
        };
        if let Some(k) = &f.key {
            let mut mask = NSEventModifierFlags::empty();
            for (on, flag) in [
                (k.cmd, NSEventModifierFlags::Command),
                (k.ctrl, NSEventModifierFlags::Control),
                (k.alt, NSEventModifierFlags::Option),
                (k.shift, NSEventModifierFlags::Shift),
            ] {
                if on {
                    mask |= flag;
                }
            }
            item.setKeyEquivalent(&NSString::from_str(&k.equivalent));
            item.setKeyEquivalentModifierMask(mask);
        }
        if f.hidden {
            item.setHidden(true);
        }
        if let Some((key, on)) = &f.state {
            STATEFUL.with_borrow_mut(|s| {
                s.insert(
                    key.clone(),
                    Stateful {
                        item: item.clone(),
                        title: f.title,
                        on: *on,
                    },
                )
            });
        }
        let action = match f.action {
            Some("next_tab") => Some(sel!(selectNextTab:)),
            Some("previous_tab") => Some(sel!(selectPreviousTab:)),
            Some("move_tab") => Some(sel!(moveTabToNewWindow:)),
            Some("merge_windows") => Some(sel!(mergeAllWindows:)),
            // the web view's own Paste and Match Style (WebKit's: a paste
            // event with the plain text only)
            Some("paste_plain") => Some(sel!(pasteAsPlainText:)),
            _ => None,
        };
        if let Some(action) = action {
            // SAFETY: no target (the responder chain: the key window, which
            // has these actions, or its web view, which has
            // `pasteAsPlainText:`) and a selector AppKit's windows or
            // WebKit's web views answer.
            unsafe {
                item.setTarget(None);
                item.setAction(Some(action));
            }
        }
    }
}

/// Edit > Undo (or Redo, `redo`) given to the key window as macOS's own
/// items give theirs: `undo:` (`redo:`) through its responder chain, with
/// no target. A web view takes it to its own list (what was typed in a
/// field), a panel to its field. Whether one took it. On the main thread.
pub fn undo_or_redo(redo: bool) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let action = if redo { sel!(redo:) } else { sel!(undo:) };
    // SAFETY: no target, no sender: as macOS's own Undo and Redo items
    // send theirs; a selector every responder may answer or pass on.
    unsafe { NSApplication::sharedApplication(mtm).sendAction_to_from(action, None, None) }
}

/// Each item of the menu bar that says its state, as it is to be now
/// (DESIGN, "Menus that say their state"; `menubar::items_now`): enabled
/// or greyed, ticked or not (AppKit's `NSControlStateValueOn`, 1), its
/// words. Tauri's menus leave AppKit's own enabling off
/// (`autoenablesItems` false), so what is set here holds. On the main
/// thread.
pub fn set_menu_items(items: &[panda_server::menubar::ItemNow]) {
    STATEFUL.with_borrow(|s| {
        for now in items {
            let Some(it) = s.get(&now.key) else {
                continue;
            };
            if it.item.isEnabled() != now.enabled {
                it.item.setEnabled(now.enabled);
            }
            let state = isize::from(now.ticked);
            if it.item.state() != state {
                it.item.setState(state);
            }
            if it.item.title().to_string() != now.title {
                it.item.setTitle(&NSString::from_str(&now.title));
            }
        }
    });
}

/// What WebKit's text checker does in the application's web views, said
/// before any web view is made (WebKit reads these once, when its text
/// checker starts):
///
/// - macOS's substitutions off (the system's Keyboard settings: smart
///   quotes and dashes, text replacement, spelling corrected): Markdown's
///   own marks (`"`, `'`, `--`, `...`) stay as typed (DESIGN, "Spelling":
///   nothing rewrites what is typed).
/// - Spelling checked while typing on. In an application's web view it is
///   off unless the application's defaults say otherwise (Safari says so
///   for itself), so the page's `spellcheck` attribute alone drew no
///   underline under a word that is wrong. Where it is
///   checked stays the page's to say (its attribute, and "Check Spelling
///   While Typing", which turns the attribute off).
///
/// Registered as the application's defaults: nothing is written to the
/// person's preferences, and a value set there would still win (Panda has
/// no Edit > Substitutions or Spelling and Grammar submenu to set one).
pub fn text_checking(spelling: bool) {
    let all = [
        ("WebAutomaticQuoteSubstitutionEnabled", false),
        ("WebAutomaticDashSubstitutionEnabled", false),
        ("WebAutomaticTextReplacementEnabled", false),
        ("WebAutomaticSpellingCorrectionEnabled", false),
        ("WebContinuousSpellCheckingEnabled", true),
    ];
    let settings: Vec<(&str, bool)> = all
        .into_iter()
        .filter(|(k, _)| spelling || *k != "WebContinuousSpellCheckingEnabled")
        .collect();
    let names: Vec<Retained<NSString>> = settings
        .iter()
        .map(|(k, _)| NSString::from_str(k))
        .collect();
    let (no, yes) = (NSNumber::new_bool(false), NSNumber::new_bool(true));
    let keys: Vec<&NSString> = names.iter().map(|k| &**k).collect();
    let values: Vec<&AnyObject> = settings
        .iter()
        .map(|(_, on)| -> &AnyObject {
            if *on { &yes } else { &no }
        })
        .collect();
    let defaults = NSDictionary::<NSString, AnyObject>::from_slices(&keys, &values);
    // SAFETY: a dictionary of strings to numbers, as the method takes.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
}

/// The window's number (AppKit's: what a key's event names), if any.
pub fn window_number(ns_window: *mut std::ffi::c_void) -> Option<isize> {
    window(ns_window).map(|w| w.windowNumber())
}

/// The next of macOS's own tabs (`forward`), or the one before, of the
/// window's tab group selected: Window > Show Next Tab's and Show Previous
/// Tab's action. On the main thread.
pub fn select_tab(ns_window: *mut std::ffi::c_void, forward: bool) {
    if let Some(w) = window(ns_window) {
        if forward {
            w.selectNextTab(None);
        } else {
            w.selectPreviousTab(None);
        }
    }
}

/// Ctrl-Tab and Ctrl-Shift-Tab, seen before any window has them (a local
/// monitor of AppKit's events, for the process's life): `take(WINDOW,
/// FORWARD)` says whether the application takes the key (the event is then
/// dropped). Without it the web view would take Ctrl-Tab for its own move
/// of the focus through the page's controls when the page leaves it, and
/// the menu would never have it. On the
/// main thread.
pub fn watch_tab_keys(take: impl Fn(isize, bool) -> bool + 'static) {
    let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        // SAFETY: AppKit gives the monitor a live event for the call.
        let e = unsafe { event.as_ref() };
        let flags = e.modifierFlags() & NSEventModifierFlags::DeviceIndependentFlagsMask;
        let ctrl_tab = e.r#type() == NSEventType::KeyDown
            && e.keyCode() == 48
            && flags.contains(NSEventModifierFlags::Control)
            && !flags.intersects(NSEventModifierFlags::Command | NSEventModifierFlags::Option);
        if ctrl_tab
            && take(
                e.windowNumber(),
                !flags.contains(NSEventModifierFlags::Shift),
            )
        {
            return std::ptr::null_mut();
        }
        event.as_ptr()
    });
    // SAFETY: the block returns the event it was given, or null (dropped),
    // as the method asks.
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
    };
    // (kept for the process's life: never removed)
    std::mem::forget(monitor);
}

/// The bench build's look at the windows and its synthesized keys and menu
/// choices (the launch check's). Never in the shipped bundle.
#[cfg(feature = "bench")]
pub mod bench {
    use super::*;
    use objc2::msg_send;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
    use objc2_foundation::{NSError, NSPoint};

    /// A picture of the web view `webview` (Tauri's `inner()`: its
    /// `WKWebView`), as WebKit draws it (`takeSnapshotWithConfiguration:
    /// completionHandler:`, public), written as a PNG at `path` (in the
    /// container); said on standard error when written. The bench's eyes:
    /// its account cannot take a picture of the screen.
    pub fn snapshot(webview: *mut std::ffi::c_void, path: PathBuf) {
        if webview.is_null() {
            return;
        }
        let block = RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
            // SAFETY: WebKit gives the handler an image or null.
            let Some(image) = (unsafe { image.as_ref() }) else {
                eprintln!("bench: snapshot failed");
                return;
            };
            let png = image
                .TIFFRepresentation()
                .and_then(|tiff| NSBitmapImageRep::imageRepWithData(&tiff))
                .and_then(|rep| {
                    // SAFETY: an empty dictionary of properties.
                    unsafe {
                        rep.representationUsingType_properties(
                            NSBitmapImageFileType::PNG,
                            &NSDictionary::new(),
                        )
                    }
                });
            match png.map(|d| std::fs::write(&path, d.to_vec())) {
                Some(Ok(())) => eprintln!("bench: snapshot {}", path.display()),
                other => eprintln!("bench: snapshot failed: {other:?}"),
            }
        });
        // SAFETY: Tauri's pointer is the window's live WKWebView; no
        // configuration (null: the whole view); the handler as WebKit
        // declares it.
        unsafe {
            let view = &*webview.cast::<AnyObject>();
            let _: () = msg_send![view, takeSnapshotWithConfiguration: std::ptr::null::<AnyObject>(), completionHandler: &*block];
        }
    }

    /// A picture of the window (Tauri's `ns_window`) as AppKit draws its
    /// content view into a bitmap (`cacheDisplayInRect:toBitmapImageRep:`),
    /// and one as the window server has it (`CGWindowListCreateImage` of
    /// its own window), each written as a PNG beside `path` (`-view`,
    /// `-server`): other eyes than WebKit's own snapshot.
    pub fn window_pictures(ns_window: *mut std::ffi::c_void, path: &Path) {
        let Some(w) = window(ns_window) else {
            return;
        };
        let png = |rep: &NSBitmapImageRep| {
            // SAFETY: an empty dictionary of properties.
            unsafe {
                rep.representationUsingType_properties(
                    NSBitmapImageFileType::PNG,
                    &NSDictionary::new(),
                )
            }
        };
        if let Some(view) = w.contentView() {
            let bounds = view.bounds();
            if let Some(rep) = view.bitmapImageRepForCachingDisplayInRect(bounds) {
                view.cacheDisplayInRect_toBitmapImageRep(bounds, &rep);
                if let Some(d) = png(&rep) {
                    let to = path.with_extension("view.png");
                    let _ = std::fs::write(&to, d.to_vec());
                    eprintln!("bench: picture {}", to.display());
                }
            }
        }
        #[repr(C)]
        struct Rect {
            x: f64,
            y: f64,
            w: f64,
            h: f64,
        }
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGWindowListCreateImage(
                rect: Rect,
                option: u32,
                window: u32,
                image: u32,
            ) -> *mut std::ffi::c_void;
            fn CFRelease(cf: *mut std::ffi::c_void);
        }
        // CGRectNull, the window alone (kCGWindowListOptionIncludingWindow
        // = 8), its bounds ignoring framing (1)
        // SAFETY: a C call of CoreGraphics with plain values; the image is
        // released below.
        let image = unsafe {
            CGWindowListCreateImage(
                Rect {
                    x: f64::INFINITY,
                    y: f64::INFINITY,
                    w: 0.0,
                    h: 0.0,
                },
                8,
                w.windowNumber() as u32,
                1,
            )
        };
        if image.is_null() {
            eprintln!("bench: picture server none");
            return;
        }
        // SAFETY: a CGImage just made; NSBitmapImageRep takes it.
        unsafe {
            let rep: Option<Retained<NSBitmapImageRep>> =
                msg_send![<NSBitmapImageRep as objc2::AnyThread>::alloc(), initWithCGImage: image];
            if let Some(rep) = rep
                && let Some(d) = png(&rep)
            {
                let to = path.with_extension("server.png");
                let _ = std::fs::write(&to, d.to_vec());
                eprintln!("bench: picture {}", to.display());
            }
            CFRelease(image);
        }
    }

    /// Whether the web view answers the selector `name`.
    pub fn responds(webview: *mut std::ffi::c_void, name: &str) -> bool {
        let Ok(name) = std::ffi::CString::new(name) else {
            return false;
        };
        let sel = objc2::runtime::Sel::register(&name);
        // SAFETY: the window's live WKWebView.
        unsafe {
            let view = &*webview.cast::<AnyObject>();
            msg_send![view, respondsToSelector: sel]
        }
    }

    /// What the web view says of a menu item whose action is `name`
    /// (`validateUserInterfaceItem:`, as AppKit asks before it shows a
    /// menu): whether it is enabled, and its state (1: ticked).
    pub fn item_state(webview: *mut std::ffi::c_void, name: &str) -> (bool, String) {
        let (Some(mtm), Ok(cname)) = (MainThreadMarker::new(), std::ffi::CString::new(name)) else {
            return (false, String::new());
        };
        let sel = objc2::runtime::Sel::register(&cname);
        // SAFETY: a new menu item with a selector; the window's live
        // WKWebView, asked as AppKit asks.
        unsafe {
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                mtm.alloc(),
                &NSString::from_str(name),
                Some(sel),
                &NSString::from_str(""),
            );
            let view = &*webview.cast::<AnyObject>();
            let enabled: bool = msg_send![view, validateUserInterfaceItem: &*item];
            (enabled, format!("{:?}", item.state()))
        }
    }

    /// The action `name` sent as a menu item with no target sends it:
    /// through the key window's responder chain. Whether one took it.
    pub fn action(name: &str) -> bool {
        let (Some(mtm), Ok(name)) = (MainThreadMarker::new(), std::ffi::CString::new(name)) else {
            return false;
        };
        let sel = objc2::runtime::Sel::register(&name);
        // SAFETY: no target, no sender: as a menu item without one.
        unsafe { NSApplication::sharedApplication(mtm).sendAction_to_from(sel, None, None) }
    }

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
        /// Whether a sheet is on it (an alert of Panda's).
        pub sheet: bool,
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
            sheet: w.attachedSheet().is_some(),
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

    /// Chooses the item `title` of the menu `path` (its titles from the
    /// menu bar down: `Edit/Find`), as a click does
    /// (`performActionForItemAtIndex:`). Whether there was one.
    /// The item chosen as a click chooses it: `Err` says why nothing was
    /// done (no such item, or greyed: a click on a greyed item does
    /// nothing).
    pub fn choose(path: &[&str], title: &str) -> Result<(), &'static str> {
        let Some(sub) = menu_at(path) else {
            return Err("no menu item");
        };
        let mut i = sub.indexOfItemWithTitle(&NSString::from_str(title));
        if i < 0 {
            // (a switch's words now its others: `Show Sidebar` is `Hide
            // Sidebar` while the sidebar shows)
            i = STATEFUL.with_borrow(|s| {
                s.values()
                    .find(|it| {
                        (it.title == title || it.on == Some(title))
                            && sub.indexOfItem(&it.item) >= 0
                    })
                    .map_or(-1, |it| sub.indexOfItem(&it.item))
            });
        }
        if i < 0 {
            return Err("no menu item");
        }
        if sub.itemAtIndex(i).is_some_and(|it| !it.isEnabled()) {
            return Err("greyed menu item");
        }
        sub.performActionForItemAtIndex(i);
        Ok(())
    }

    /// Every item of the menu bar, a line each: its menu's path, its
    /// title, its key equivalent (its characters' code points) and
    /// modifiers, whether it is hidden or enabled, its tick (`state=on`),
    /// its action; then which
    /// menus AppKit holds as the Window and the Help menu.
    pub fn menus() -> Vec<String> {
        fn walk(menu: &NSMenu, path: &str, out: &mut Vec<String>) {
            for item in menu.itemArray().iter() {
                if item.isSeparatorItem() {
                    continue;
                }
                let key: Vec<String> = item
                    .keyEquivalent()
                    .to_string()
                    .chars()
                    .map(|c| format!("{:x}", c as u32))
                    .collect();
                let m = item.keyEquivalentModifierMask();
                let mods: String = [
                    (NSEventModifierFlags::Control, 'c'),
                    (NSEventModifierFlags::Option, 'a'),
                    (NSEventModifierFlags::Shift, 's'),
                    (NSEventModifierFlags::Command, 'm'),
                ]
                .iter()
                .filter(|(f, _)| !key.is_empty() && m.contains(*f))
                .map(|(_, c)| *c)
                .collect();
                let action = item
                    .action()
                    .map(|s| s.name().to_string_lossy().into_owned())
                    .unwrap_or_default();
                out.push(format!(
                    "{path}|{}|{}|{mods}|hidden={}|enabled={}|state={}|{action}",
                    item.title(),
                    key.join(","),
                    item.isHidden(),
                    item.isEnabled(),
                    if item.state() == 1 { "on" } else { "off" }
                ));
                if let Some(sub) = item.submenu() {
                    walk(&sub, &format!("{path}/{}", sub.title()), out);
                }
            }
        }
        let mut out = Vec::new();
        let Some(mtm) = MainThreadMarker::new() else {
            return out;
        };
        let app = NSApplication::sharedApplication(mtm);
        if let Some(main) = app.mainMenu() {
            for item in main.itemArray().iter() {
                if let Some(sub) = item.submenu() {
                    walk(&sub, &sub.title().to_string(), &mut out);
                }
            }
        }
        out.push(format!(
            "windows-menu={} help-menu={}",
            app.windowsMenu()
                .map(|m| m.title().to_string())
                .unwrap_or_default(),
            app.helpMenu()
                .map(|m| m.title().to_string())
                .unwrap_or_default()
        ));
        out
    }

    /// A key pressed (down, then up), synthesized and given to `NSApp`'s
    /// `sendEvent:`, the ordinary path of a key: the key window's views
    /// (the web view, the page), then the menus; with a sheet on the
    /// window, the sheet's (the key window then, as a keyboard's key
    /// finds). `spec`: `cmd+w`, `ctrl+shift+tab`, `cmd+shift+]`, `escape`,
    /// `cmd+.`, ….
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
        // (a US keyboard's keys: the tab keys, the tab of a number, the
        // menus' keys, and letters typed to see what the system's text
        // services do with them)
        let (code, plain, shifted): (u16, String, String) = match base {
            "tab" => (48, "\t".into(), "\u{19}".into()),
            "space" => (49, " ".into(), " ".into()),
            "backspace" => (51, "\u{7f}".into(), "\u{7f}".into()),
            "`" => (50, "`".into(), "~".into()),
            "left" => (123, "\u{f702}".into(), "\u{f702}".into()),
            "right" => (124, "\u{f703}".into(), "\u{f703}".into()),
            // (the arrows across: the spelling's check moves through a note)
            // (a menu's keys: the library switcher's list by the keyboard)
            "return" => (36, "\r".into(), "\r".into()),
            "escape" => (53, "\u{1b}".into(), "\u{1b}".into()),
            "up" => (126, "\u{f700}".into(), "\u{f700}".into()),
            "down" => (125, "\u{f701}".into(), "\u{f701}".into()),
            k => {
                const KEYS: &str = "asdfhgzxcv\0bqweryt123465=97-80]ou[ip\0lj'k;\\,/nm.";
                const SHIFTED: &str = "ASDFHGZXCV\0BQWERYT!@#$^%+(&_*)}OU{IP\0LJ\"K:|<?NM>";
                let mut chars = k.chars();
                let (Some(c), None) = (chars.next(), chars.next()) else {
                    return Err(format!("unknown key {base}"));
                };
                let code = KEYS
                    .chars()
                    .position(|x| x == c && x != '\0')
                    .ok_or_else(|| format!("unknown key {base}"))?;
                let up = SHIFTED.chars().nth(code).unwrap_or(c);
                (code as u16, c.to_string(), up.to_string())
            }
        };
        // (an arrow is a function key of the numeric pad, as a keyboard
        // says it)
        if matches!(base, "up" | "down") {
            flags |= NSEventModifierFlags::Function | NSEventModifierFlags::NumericPad;
        }
        let chars = NSString::from_str(if shift { &shifted } else { &plain });
        let app = NSApplication::sharedApplication(mtm);
        let number = w
            .attachedSheet()
            .map_or(w.windowNumber(), |s| s.windowNumber());
        for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                NSPoint::new(0.0, 0.0),
                flags,
                0.0,
                number,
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

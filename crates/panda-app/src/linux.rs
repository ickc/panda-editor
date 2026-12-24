//! Linux's part of `elsewhere.rs`: GTK 3 and WebKitGTK, through their safe
//! bindings.

use std::path::{Path, PathBuf};

use gtk::prelude::*;
use panda_core::keymap::KeyBlock;
use panda_server::menubar::{self, Item, Key};
use tauri::menu::{MenuItem, Submenu};
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, WebviewWindow, Wry};
use webkit2gtk::{SettingsExt, WebContextExt, WebViewExt};

use crate::Action;

pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// The XDG convention's data folder: `$XDG_DATA_HOME`, else
/// `~/.local/share`.
pub fn own_folders(home: &Path) -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.is_absolute().then(|| home.join(".local/share")))
}

/// One Panda a person: a second start gives its arguments to the first over
/// the session's D-Bus and ends (without a session bus, it starts too).
pub fn single() -> TauriPlugin<Wry> {
    tauri_plugin_single_instance::init(super::started_again)
}

/// Opens an address in the person's browser, or a folder in their file
/// manager, by the desktop's own choice.
pub fn open(what: &str) -> bool {
    let uri = if what.starts_with('/') {
        gtk::gio::File::for_path(what).uri().to_string()
    } else {
        what.to_string()
    };
    match gtk::gio::AppInfo::launch_default_for_uri(&uri, None::<&gtk::gio::AppLaunchContext>) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("panda: {e}");
            false
        }
    }
}

/// Edit's items that are the system's: WebKit's editing commands, given to
/// the page in front.
pub fn system_item(
    app: &AppHandle,
    menu: &Submenu<Wry>,
    name: &str,
    id: &str,
) -> tauri::Result<Option<Action>> {
    let (title, command) = match name {
        "cut" => ("Cut", "Cut"),
        "copy" => ("Copy", "Copy"),
        "paste" => ("Paste", "Paste"),
        "paste_plain" => ("Paste and Match Style", "PasteAsPlainText"),
        "select_all" => ("Select All", "SelectAll"),
        _ => return Ok(None),
    };
    menu.append(&MenuItem::with_id(app, id, title, true, None::<&str>)?)?;
    Ok(Some(Action::Edit(command)))
}

/// The key beside an item of the system's.
fn system_key(name: &str) -> Option<&'static str> {
    match name {
        "cut" => Some("ctrl-x"),
        "copy" => Some("ctrl-c"),
        "paste" => Some("ctrl-v"),
        "select_all" => Some("ctrl-a"),
        _ => None,
    }
}

/// WebKit's editing command `command` in the window the person is in (Undo
/// and Redo: the web view's own list, in a field of the page).
pub fn edit(app: &AppHandle, command: &'static str) {
    if let Some(w) = super::current(app) {
        let _ = w.with_webview(move |v| v.inner().execute_editing_command(command));
    }
}

/// The page had the key first: its keymap says nothing here.
pub fn keymap(_: &AppHandle) -> Vec<KeyBlock> {
    Vec::new()
}

/// Paste and Match Style, by its key in the menus' table: WebKit's own
/// paste, before the page, which WebKitGTK gives no way to read the
/// clipboard. (A key the person's keymap has is the page's.)
fn paste_plain(app: &AppHandle, pressed: &Key) -> bool {
    let is_it = menubar::menus()
        .iter()
        .flat_map(|m| &m.items)
        .any(|i| matches!(i, Item::System { name, key: Some(k), .. } if name == "paste_plain" && k.same_elsewhere(pressed)));
    if !is_it || menubar::gives(&super::person_keymap(app), pressed) {
        return false;
    }
    edit(app, "PasteAsPlainText");
    true
}

/// The keys shown in the window's menus, and those the page left (WebKitGTK
/// gives such a key back to the window) taken for the application's own.
pub fn dress(window: &WebviewWindow) {
    let Ok(gtk_window) = window.gtk_window() else {
        return;
    };
    let bar = window.default_vbox().ok().and_then(|b| {
        b.children()
            .into_iter()
            .find_map(|c| c.downcast::<gtk::MenuBar>().ok())
    });
    if let Some(bar) = bar {
        for (menu, top) in menubar::menus().iter().zip(bar.children()) {
            show_keys(&menu.items, &top);
        }
    }
    let _ = window.with_webview(|v| {
        // a link of the preview is opened by the page, told of the click by
        // the preview's frame: no click of the page's own, without which
        // WebKitGTK (unlike the Mac's) opens nothing. Where it goes is
        // `route`'s to say either way
        if let Some(settings) = WebViewExt::settings(&v.inner()) {
            settings.set_javascript_can_open_windows_automatically(true);
        }
        // Edit > Check Spelling While Typing: the page says where, WebKitGTK
        // checks only when told to and in which languages (the session's; one
        // with no dictionary installed checks nothing)
        if let Some(context) = v.inner().context() {
            let languages = gtk::glib::language_names();
            let languages: Vec<&str> = languages
                .iter()
                .map(|l| l.as_str())
                .filter(|l| !l.contains('.') && *l != "C" && *l != "POSIX")
                .collect();
            context.set_spell_checking_languages(&languages);
            context.set_spell_checking_enabled(true);
        }
    });
    let app = window.app_handle().clone();
    let before = app.clone();
    gtk_window.connect_key_press_event(move |_, e| {
        let taken = key_of(e).is_some_and(|k| paste_plain(&before, &k));
        if taken {
            gtk::glib::Propagation::Stop
        } else {
            gtk::glib::Propagation::Proceed
        }
    });
    // (after every other handler, so only for a key nobody took)
    gtk_window.connect_local("key-press-event", true, move |values| {
        let taken = values
            .get(1)
            .and_then(|v| v.get::<gtk::gdk::Event>().ok())
            .and_then(|e| e.downcast::<gtk::gdk::EventKey>().ok())
            .and_then(|e| key_of(&e))
            .is_some_and(|k| super::pressed(&app, &k, false));
        Some(taken.to_value())
    });
}

/// The keys of `items` given to the labels of the menu under `top`.
fn show_keys(items: &[Item], top: &gtk::Widget) {
    let Some(menu) = top
        .downcast_ref::<gtk::MenuItem>()
        .and_then(|i| i.submenu())
        .and_then(|m| m.downcast::<gtk::Menu>().ok())
    else {
        return;
    };
    let shown = items
        .iter()
        .filter(|i| !matches!(i, Item::App { hidden: true, .. }));
    for (item, widget) in shown.zip(menu.children()) {
        let key = match item {
            Item::Submenu { items, .. } => {
                show_keys(items, &widget);
                None
            }
            Item::App { key, .. } | Item::Command { key, .. } => key.clone(),
            Item::System { name, key, .. } => {
                key.clone().or_else(|| menubar::key(system_key(name)?))
            }
            Item::Separator => None,
        };
        let label = widget
            .downcast_ref::<gtk::Bin>()
            .and_then(|b| b.child())
            .and_then(|c| c.downcast::<gtk::AccelLabel>().ok());
        if let (Some(key), Some(label)) = (key, label)
            && let Some((value, held)) = accel(&key)
        {
            label.set_accel(value, held);
        }
    }
}

/// A key as GTK shows it.
fn accel(key: &Key) -> Option<(u32, gtk::gdk::ModifierType)> {
    use gtk::gdk::{ModifierType, keys::constants as k};
    let c = key.equivalent.chars().next()?;
    let value: u32 = match c {
        '\r' => *k::Return,
        '\t' => *k::Tab,
        '\u{1b}' => *k::Escape,
        '\u{f700}' => *k::Up,
        '\u{f701}' => *k::Down,
        '\u{f702}' => *k::Left,
        '\u{f703}' => *k::Right,
        '\u{f704}'..='\u{f70f}' => *k::F1 + (u32::from(c) - 0xf704),
        // (GDK numbers these keys as Unicode does)
        ' '..='~' => u32::from(c),
        _ => return None,
    };
    let mut held = ModifierType::empty();
    held.set(ModifierType::CONTROL_MASK, key.cmd || key.ctrl);
    held.set(ModifierType::SHIFT_MASK, key.shift);
    held.set(ModifierType::MOD1_MASK, key.alt);
    Some((value, held))
}

/// A key pressed, as the menus' table has them.
fn key_of(event: &gtk::gdk::EventKey) -> Option<Key> {
    use gtk::gdk::{ModifierType, keys::constants as k};
    let value = *event.keyval();
    let equivalent = if (*k::F1..=*k::F12).contains(&value) {
        char::from_u32(0xf704 + (value - *k::F1))?
    } else {
        event
            .keyval()
            .to_unicode()?
            .to_lowercase()
            .next()
            .filter(|c| !c.is_control())?
    };
    let held = event.state();
    Some(Key {
        text: String::new(),
        equivalent: equivalent.to_string(),
        cmd: false,
        ctrl: held.contains(ModifierType::CONTROL_MASK),
        alt: held.intersects(ModifierType::MOD1_MASK | ModifierType::SUPER_MASK),
        shift: held.contains(ModifierType::SHIFT_MASK),
    })
}

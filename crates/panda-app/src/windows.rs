//! Windows' part of `elsewhere.rs`: WebView2's calls (COM, `unsafe` by
//! its nature) and the menu bar's keys.
#![allow(unsafe_code)]

use std::cell::Cell;
use std::path::{Path, PathBuf};

use panda_core::keymap::KeyBlock;
use panda_server::menubar::Key;
use tauri::menu::{PredefinedMenuItem, Submenu};
use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, WebviewWindow, Wry};
use webview2_com::AcceleratorKeyPressedEventHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
    COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN, COREWEBVIEW2_PHYSICAL_KEY_STATUS,
    ICoreWebView2AcceleratorKeyPressedEventArgs, ICoreWebView2Controller, ICoreWebView2Settings3,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MAPVK_VK_TO_CHAR, MapVirtualKeyW, VIRTUAL_KEY, VK_CONTROL, VK_F1, VK_F10, VK_F12,
    VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, SC_KEYMENU, WM_SYSCOMMAND};
use windows::core::Interface;

use crate::Action;

pub fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(PathBuf::from)
}

/// `%LOCALAPPDATA%`: this machine's, never a roaming profile's (the history
/// is a database of this machine).
pub fn own_folders(home: &Path) -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| home.is_absolute().then(|| home.join("AppData/Local")))
}

/// One Panda a person: a second start gives its arguments to the first and
/// ends.
pub fn single() -> TauriPlugin<Wry> {
    tauri_plugin_single_instance::init(super::started_again)
}

/// Opens an address in the person's browser, or a folder in File Explorer.
pub fn open(what: &str) -> bool {
    match panda_windows::open(what) {
        Ok(()) => true,
        Err(e) => {
            eprintln!("panda: {e}");
            false
        }
    }
}

/// Shows `path` selected in its folder in File Explorer (DESIGN, "A file's
/// place on the computer").
pub fn reveal(_: &AppHandle, path: &Path) -> Result<(), String> {
    panda_windows::reveal(path).map_err(|e| format!("File Explorer could not show it: {e}"))
}

/// Puts `text` on the clipboard, in place of what is there.
pub fn copy(_: &AppHandle, text: &str) -> Result<(), String> {
    panda_windows::copy(text).map_err(|e| format!("The clipboard did not take it: {e}"))
}

/// Edit's items that are the system's (they type their key into the window
/// with the focus).
pub fn system_item(
    app: &AppHandle,
    menu: &Submenu<Wry>,
    name: &str,
    _: &str,
) -> tauri::Result<Option<Action>> {
    let item = match name {
        "cut" => PredefinedMenuItem::cut(app, Some("Cut"))?,
        "copy" => PredefinedMenuItem::copy(app, Some("Copy"))?,
        "paste" => PredefinedMenuItem::paste(app, Some("Paste"))?,
        "select_all" => PredefinedMenuItem::select_all(app, Some("Select All"))?,
        _ => return Ok(None),
    };
    menu.append(&item)?;
    Ok(None)
}

/// Undo and Redo of the web view's own list, in a field of the page.
pub fn edit(app: &AppHandle, command: &'static str) {
    if let Some(w) = super::current(app) {
        let _ = w.eval(format!("document.execCommand({command:?})"));
    }
}

/// The person's keymap: WebView2 asks the application before the page, so a
/// key the person gave a command is left to the page here.
pub fn keymap(app: &AppHandle) -> Vec<KeyBlock> {
    super::person_keymap(app)
}

/// The browser's own keys off (Ctrl-F, Ctrl-P, F5: the page has them), and
/// the application's and the menu bar's taken: WebView2's window has the
/// focus, so Windows gives them to no menu itself.
pub fn dress(window: &WebviewWindow) {
    let app = window.app_handle().clone();
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let hwnd = hwnd.0 as isize;
    let done = window.with_webview(move |v| {
        if let Err(e) = take_keys(&app, HWND(hwnd as _), &v.controller()) {
            eprintln!("panda: the menus' keys: {e}");
        }
    });
    if let Err(e) = done {
        eprintln!("panda: the menus' keys: {e}");
    }
}

fn take_keys(
    app: &AppHandle,
    hwnd: HWND,
    controller: &ICoreWebView2Controller,
) -> windows::core::Result<()> {
    let app = app.clone();
    // whether Alt went down with nothing since: let go alone, it opens the
    // menu bar
    let alone = Cell::new(false);
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
        if let Some(args) = args {
            let taken = key(&app, hwnd, &alone, &args)?;
            if taken {
                // SAFETY: the event's own arguments, during the event.
                unsafe { args.SetHandled(true)? };
            }
        }
        Ok(())
    }));
    let mut token = 0;
    // SAFETY: COM calls on the web view's own objects, on its thread
    // (`with_webview`); the handler lives as long as the web view holds it.
    unsafe {
        controller
            .CoreWebView2()?
            .Settings()?
            .cast::<ICoreWebView2Settings3>()?
            .SetAreBrowserAcceleratorKeysEnabled(false)?;
        controller.add_AcceleratorKeyPressed(&handler, &mut token)
    }
}

/// Whether the key is the menu bar's or the application's.
fn key(
    app: &AppHandle,
    hwnd: HWND,
    alone: &Cell<bool>,
    args: &ICoreWebView2AcceleratorKeyPressedEventArgs,
) -> windows::core::Result<bool> {
    let (mut kind, mut vk) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0);
    let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
    // SAFETY: the event's own arguments, during the event, into this
    // function's variables.
    unsafe {
        args.KeyEventKind(&mut kind)?;
        args.VirtualKey(&mut vk)?;
        args.PhysicalKeyStatus(&mut status)?;
    }
    let vk = VIRTUAL_KEY(vk as u16);
    // SAFETY: a number in, a number out.
    let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(k.0)) } < 0;
    let (ctrl, shift, alt) = (held(VK_CONTROL), held(VK_SHIFT), held(VK_MENU));
    let down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
        || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
    let again = status.WasKeyDown.as_bool();
    if !down {
        return Ok(vk == VK_MENU && alone.take() && menu_bar(hwnd, 0));
    }
    alone.set(vk == VK_MENU && !ctrl && !shift && (!again || alone.get()));
    let Some(c) = character(vk) else {
        return Ok(false);
    };
    if vk == VK_F10 && !ctrl && !shift && !alt {
        return Ok(menu_bar(hwnd, 0));
    }
    if alt && !ctrl && !shift && "feovh".contains(c) {
        return Ok(menu_bar(hwnd, u32::from(c)));
    }
    let key = Key {
        text: String::new(),
        equivalent: c.to_string(),
        cmd: false,
        ctrl,
        alt,
        shift,
    };
    Ok(super::pressed(app, &key, again))
}

/// Opens the menu bar's menu of the letter `letter` (0: its first title
/// lit), as Windows does for a window that has the focus itself.
fn menu_bar(hwnd: HWND, letter: u32) -> bool {
    // SAFETY: a message to the application's own window, no pointer in it.
    unsafe {
        PostMessageW(
            Some(hwnd),
            WM_SYSCOMMAND,
            WPARAM(SC_KEYMENU as usize),
            LPARAM(letter as isize),
        )
    }
    .is_ok()
}

/// The character of a key without Shift, as the menus' table writes it.
fn character(vk: VIRTUAL_KEY) -> Option<char> {
    if (VK_F1.0..=VK_F12.0).contains(&vk.0) {
        return char::from_u32(0xf704 + u32::from(vk.0 - VK_F1.0));
    }
    // SAFETY: a number in, a number out. (Its high bit marks a dead key.)
    let c = unsafe { MapVirtualKeyW(u32::from(vk.0), MAPVK_VK_TO_CHAR) } & 0x7fff_ffff;
    char::from_u32(c)
        .filter(|c| !c.is_control())
        .and_then(|c| c.to_lowercase().next())
}

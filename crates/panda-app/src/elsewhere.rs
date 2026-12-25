//! What Windows and Linux give the application, in the place of `macos.rs`
//! (DESIGN, "The Windows and Linux applications"): no sandbox, so a
//! library is opened again by its path; the menus in each window, with
//! their keys beside them; the browser and the file manager. The parts
//! that only one of them has are `linux.rs` and `windows.rs`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use panda_server::menubar::{self, Item, ItemNow, Key, Switch};
use tauri::menu::{CheckMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Manager, WebviewWindow, Wry};

use crate::{Action, Kind, Places, Shell, app_action, front, lock};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod here;
#[cfg(windows)]
#[path = "windows.rs"]
mod here;

pub use here::{copy, edit, home, open, reveal, single};

/// The application's folder among the person's, named by its identifier
/// (tauri.conf.json's).
const OWN_FOLDER: &str = "dev.kolen.panda";

/// Everything in one folder of the application's own
/// (`~/.local/share/dev.kolen.panda`, `%LOCALAPPDATA%\dev.kolen.panda`),
/// never the `panda` command's nor the person's Documents, as the Mac's
/// GitHub build has it.
pub fn places(home: &Path) -> Option<Places> {
    let own = here::own_folders(home)?.join(OWN_FOLDER);
    let data = own.join("data");
    Some(Places {
        settings: Some(data.join(panda_core::user::FILE_NAME)),
        data,
        drafts: own.join("Drafts"),
        manual: own.join("Panda Manual"),
        to_try: own.join("Try Panda"),
        temporary: own.join("tmp"),
    })
}

/// The folder of the application's other files (the page, the licences):
/// beside the program on Windows, and `/usr/lib/Panda` of `/usr/bin`'s.
pub fn resources() -> Option<PathBuf> {
    let exe = panda_core::paths::real(&std::env::current_exe().ok()?).ok()?;
    let beside = exe.parent()?;
    let system = beside.parent()?.join("lib/Panda");
    Some(if system.join("ui").is_dir() {
        system
    } else {
        beside.to_path_buf()
    })
}

pub struct Resolved {
    pub path: PathBuf,
    pub renewed: Option<Vec<u8>>,
}

/// The recent list's "bookmark" where no grant is needed: the path itself.
pub fn bookmark(path: &Path) -> Result<Vec<u8>, String> {
    path.to_str()
        .map(|p| p.as_bytes().to_vec())
        .ok_or_else(|| "its name is not text".into())
}

pub fn open_bookmark(bytes: &[u8]) -> Result<Resolved, String> {
    let path = PathBuf::from(std::str::from_utf8(bytes).map_err(|e| e.to_string())?);
    // (an error of the system's in its own words: not there, not mounted)
    std::fs::metadata(&path).map_err(|e| e.to_string())?;
    Ok(Resolved {
        path,
        renewed: None,
    })
}

pub fn let_go(_: &Path) {}
pub fn let_go_all() {}

/// Runs `then` on the main thread, after what it does now: a window made,
/// or a program started, inside a call of the web view's would wait for
/// that call to end (Windows).
pub fn later(app: &AppHandle, then: impl FnOnce(&AppHandle) + Send + 'static) {
    let app = app.clone();
    std::thread::spawn(move || {
        let main = app.clone();
        let _ = main.run_on_main_thread(move || then(&app));
    });
}

/// The menus' items that say their state, by `ItemNow::key`; one menu, and
/// one set of items, is every window's.
struct Items(HashMap<String, MenuKind>);

enum MenuKind {
    Plain(MenuItem<Wry>),
    Tick(CheckMenuItem<Wry>),
}

/// A title as the menus take it: `&` would mark the letter after it.
fn plain(title: &str) -> String {
    title.replace('&', "&&")
}

/// The menus' titles with the letter Alt gives them (Windows' and GNOME's
/// own for these: File, Edit, Format, View, Help).
fn marked(title: &str) -> String {
    match title {
        "Format" => "F&ormat".into(),
        _ => format!("&{title}"),
    }
}

/// A title with its key beside it. (Windows' menus show what is after a tab
/// character at the right; on Linux `here::dress` gives the key to the
/// item's label. Neither makes the menu take the key: the page has it
/// first.)
fn with_key(title: &str, key: Option<&Key>) -> String {
    match key {
        Some(k) if cfg!(windows) => format!("{}\t{}", plain(title), k.shown()),
        _ => plain(title),
    }
}

/// The menus, from their table (`menubar::menus`: DESIGN, "The menu bar"),
/// for every window; what each item does, by its id.
pub fn build_menu(
    app: &AppHandle,
    recent: &Submenu<Wry>,
) -> tauri::Result<HashMap<String, Action>> {
    let mut made = Made::default();
    let mut tops = Vec::new();
    for menu in menubar::menus() {
        let title = marked(&menu.title);
        tops.push(submenu(app, &title, &menu.items, recent, &mut made)?);
    }
    let tops: Vec<&dyn IsMenuItem<Wry>> = tops.iter().map(|s| s as &dyn IsMenuItem<Wry>).collect();
    app.set_menu(Menu::with_items(app, &tops)?)?;
    app.manage(Items(made.items));
    app.manage(Keys(made.keys));
    Ok(made.actions)
}

#[derive(Default)]
struct Made {
    actions: HashMap<String, Action>,
    items: HashMap<String, MenuKind>,
    keys: HashMap<String, Key>,
}

/// The keys beside the items, by `ItemNow::key` (a title that changes keeps
/// its key).
struct Keys(HashMap<String, Key>);

fn submenu(
    app: &AppHandle,
    title: &str,
    items: &'static [Item],
    recent: &Submenu<Wry>,
    made: &mut Made,
) -> tauri::Result<Submenu<Wry>> {
    let sub = Submenu::new(app, title, true)?;
    for item in items {
        let id = format!("menu-{}", made.actions.len());
        let words = |title: &str, key: &Option<Key>| with_key(title, key.as_ref());
        match item {
            Item::Separator => sub.append(&PredefinedMenuItem::separator(app)?)?,
            Item::Submenu { title, items } => {
                sub.append(&submenu(app, &plain(title), items, recent, made)?)?
            }
            // (a second key of an item above it: `menubar::action_of` knows it)
            Item::App { hidden: true, .. } => {}
            Item::App {
                name, title, key, ..
            } => {
                let i = MenuItem::with_id(app, id.clone(), words(title, key), true, None::<&str>)?;
                sub.append(&i)?;
                made.actions.insert(id, Action::App(name));
                made.keep(format!("app:{name}"), MenuKind::Plain(i), key);
            }
            Item::Command {
                name,
                title,
                key,
                switch,
            } => {
                let title = words(title, key);
                let i = if switch == &Some(Switch::Tick) {
                    let i = CheckMenuItem::with_id(app, &id, title, true, false, None::<&str>)?;
                    sub.append(&i)?;
                    MenuKind::Tick(i)
                } else {
                    let i = MenuItem::with_id(app, &id, title, true, None::<&str>)?;
                    sub.append(&i)?;
                    MenuKind::Plain(i)
                };
                made.actions.insert(id, Action::Page(name));
                made.keep(name.clone(), i, key);
            }
            Item::System { name, .. } if name == "open_recent" => sub.append(recent)?,
            Item::System { name, .. } => {
                if let Some(action) = here::system_item(app, &sub, name, &id)? {
                    made.actions.insert(id, action);
                }
            }
        }
    }
    Ok(sub)
}

impl Made {
    fn keep(&mut self, name: String, item: MenuKind, key: &Option<Key>) {
        if let Some(k) = key {
            self.keys.insert(name.clone(), k.clone());
        }
        self.items.insert(name, item);
    }
}

/// The items as they are to be now (`menubar::items_now`).
pub fn set_menu_items(app: &AppHandle, now: &[ItemNow]) {
    let (Some(items), Some(keys)) = (app.try_state::<Items>(), app.try_state::<Keys>()) else {
        return;
    };
    for i in now {
        let title = with_key(&i.title, keys.0.get(&i.key));
        match items.0.get(&i.key) {
            Some(MenuKind::Plain(m)) => {
                let _ = m.set_enabled(i.enabled);
                if m.text().is_ok_and(|t| t != title) {
                    let _ = m.set_text(title);
                }
            }
            Some(MenuKind::Tick(m)) => {
                let _ = m.set_enabled(i.enabled);
                let _ = m.set_checked(i.ticked);
            }
            None => {}
        }
    }
}

/// What a window needs once it is made: its menus' keys shown, the keys the
/// application takes (`pressed`).
pub fn dress(window: &WebviewWindow) {
    here::dress(window);
}

/// A key pressed in a window of the application's: whether it is one of its
/// own (`menubar::action_of`), which is then done.
fn pressed(app: &AppHandle, key: &Key, again: bool) -> bool {
    if menubar::action_of(key, &[]).is_none() {
        return false;
    }
    let theirs = here::keymap(app);
    let Some(name) = menubar::action_of(key, &theirs) else {
        return false;
    };
    // (a key held down opens one window, not twenty)
    if !again || name.starts_with("zoom-") {
        later(app, move |app| app_action(app, name));
    }
    true
}

/// The person's own keys (`keymap.json`, beside the settings file).
fn person_keymap(app: &AppHandle) -> Vec<panda_core::keymap::KeyBlock> {
    let shell = app.state::<Shell>();
    let file = shell
        .settings
        .as_deref()
        .map(|s| s.with_file_name(panda_core::keymap::FILE_NAME));
    file.map(|f| panda_core::keymap::read(&f, &[]).blocks)
        .unwrap_or_default()
}

/// The window the person is in: the one with the focus, else the library's
/// that came to the front last.
pub fn current(app: &AppHandle) -> Option<WebviewWindow> {
    app.webview_windows()
        .into_values()
        .find(|w| w.is_focused().unwrap_or(false))
        .or_else(|| app.get_webview_window(&front(app)?))
}

/// View > Full Screen (F11).
pub fn full_screen(app: &AppHandle) {
    if let Some(w) = current(app) {
        let now = w.is_fullscreen().unwrap_or(false);
        let _ = w.set_fullscreen(!now);
    }
}

/// A window's title: the page's (`note.md · Panda`) with its library's name
/// in it, which on a Mac is the window's tab (VS Code's way: the file, the
/// folder, the application).
pub fn title(app: &AppHandle, label: &str, page: &str) -> String {
    let shell = app.state::<Shell>();
    let root = lock(&shell.windows).get(label).map(|w| w.server.clone());
    let Some(root) = root else {
        return page.to_string();
    };
    let kind = lock(&shell.servers).get(&root).map(|s| s.kind);
    if kind == Some(Kind::Lone) {
        return page.to_string();
    }
    let library = crate::library_name(app, &root);
    match page.strip_suffix("Panda") {
        Some(note) => format!("{note}{library} · Panda"),
        None => page.to_string(),
    }
}

/// A second start of the application: its files and folders are opened by
/// the first (this one), or its window comes to the front. (`args` with the
/// program first; `cwd` the folder it was started in.)
fn started_again(app: &AppHandle, args: Vec<String>, cwd: String) {
    let paths: Vec<PathBuf> = args
        .into_iter()
        .skip(1)
        .filter(|a| !a.starts_with('-'))
        .map(|a| Path::new(&cwd).join(a))
        .collect();
    later(app, move |app| {
        for path in &paths {
            crate::open_path(app, crate::How::Chosen(path.clone()));
        }
        if paths.is_empty()
            && let Some(w) = current(app)
        {
            let _ = w.unminimize();
            let _ = w.set_focus();
        }
    });
}

/// Help > About Panda.
pub fn about(app: &AppHandle) {
    let text = format!(
        "Panda {}\n\nA Markdown editor on pandoc’s reading of Markdown.\n\n© Kolen Cheung, \
         GPL-2.0-or-later. The licences of what it is made of are in {}.\n\n\
         https://github.com/ickc/panda-editor",
        env!("CARGO_PKG_VERSION"),
        resources().unwrap_or_default().join("licences").display()
    );
    crate::say(app, text, tauri_plugin_dialog::MessageDialogKind::Info);
}

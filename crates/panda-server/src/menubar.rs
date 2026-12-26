//! The desktop applications' menus (DESIGN, "The menu bar"), read from
//! the one table that says them, `ui/src/menus.json`, which the page reads
//! too (`ui/src/appevent.ts`: the commands the application may ask of
//! it). Here, in plain Rust so that it is tested on Linux: the table
//! read for each system ([`System`]), a key as its menus take it, and the
//! zoom's steps and their file. `crates/panda-app` builds the menus from
//! [`menus`].

use std::io;
use std::path::Path;
use std::sync::{LazyLock, OnceLock};

use panda_core::keymap::KeyBlock;
use serde_json::{Value, json};

/// The table, as the repository has it (read when this crate is built).
const TABLE: &str = include_str!("../../../ui/src/menus.json");

/// The systems whose menus the table says: macOS's bar at the top of the
/// screen, Windows' and Linux's in each window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Mac,
    Windows,
    Linux,
}

impl System {
    /// The one this program is built for.
    pub const HERE: System = if cfg!(windows) {
        System::Windows
    } else if cfg!(target_vendor = "apple") {
        System::Mac
    } else {
        System::Linux
    };

    /// Its name in the table's `for`.
    fn name(self) -> &'static str {
        match self {
            System::Mac => "mac",
            System::Windows => "windows",
            System::Linux => "linux",
        }
    }
}

/// One of the menu bar's menus.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub title: String,
    pub items: Vec<Item>,
}

/// An item of a menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Separator,
    /// macOS's own item (`SYSTEM`), with a title and a key for the ones
    /// AppKit has no ready item for (the Window menu's tab items).
    System {
        name: String,
        title: Option<String>,
        key: Option<Key>,
    },
    /// The application's own action (`APP`).
    App {
        name: String,
        title: String,
        key: Option<Key>,
        /// A second key for an action already shown (Cmd-= for Zoom In):
        /// in the menu, never seen.
        hidden: bool,
    },
    /// The page's command `name`, told to the page by the one fixed line
    /// (`shell::ToPage::Command`).
    Command {
        name: String,
        title: String,
        key: Option<Key>,
        /// How it says that it is on, if it is a switch (DESIGN, "Menus
        /// that say their state").
        switch: Option<Switch>,
    },
    Submenu {
        title: String,
        items: Vec<Item>,
    },
}

/// How a switch of the menus says it is on (DESIGN, "Menus that say
/// their state"): one or the other, never both.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Switch {
    /// A tick beside it (an attribute in effect, one choice of several).
    Tick,
    /// Its words when on (`Hide Preview` for `Show Preview`: Apple's
    /// Show/Hide for what is shown and hidden).
    Words(String),
}

/// The application's own actions, which `crates/panda-app` does.
pub const APP: &[&str] = &[
    "settings",
    "new-note",
    "new-tab",
    "open",
    "open-folder",
    "open-remote",
    "close-tab",
    "close-window",
    "save",
    "save-as",
    "show-drafts",
    "zoom-in",
    "zoom-out",
    "actual-size",
    "help",
    "try",
    "install-command",
    // (Windows' and Linux's: on a Mac these are the system's items)
    "full-screen",
    "about",
    "quit",
];

/// macOS's own items: Tauri's ready ones, Open Recent, the Window menu's
/// four tab items, which are AppKit's own actions of a window
/// (`selectPreviousTab:`, `selectNextTab:`, `moveTabToNewWindow:`,
/// `mergeAllWindows:`), and Edit's Paste and Match Style, the web view's
/// own `pasteAsPlainText:` (Tauri has no ready one); these need a title.
pub const SYSTEM: &[&str] = &[
    "about",
    "services",
    "hide",
    "hide_others",
    "show_all",
    "quit",
    "open_recent",
    "cut",
    "copy",
    "paste",
    "paste_plain",
    "select_all",
    "fullscreen",
    "minimize",
    "zoom",
    "bring_all_to_front",
    "previous_tab",
    "next_tab",
    "move_tab",
    "merge_windows",
];

/// The items of [`SYSTEM`] that carry their own title: the tab items and
/// Paste and Match Style.
pub const TITLED_SYSTEM: &[&str] = &[
    "previous_tab",
    "next_tab",
    "move_tab",
    "merge_windows",
    "paste_plain",
];

/// A key as AppKit's menu items take it: the key equivalent (one
/// character, a lower-case letter for a letter) and its modifiers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// As keymap.json writes it (`secondary-shift-p`).
    pub text: String,
    pub equivalent: String,
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// `text`, a key as keymap.json writes it, as a menu item's on a Mac
/// (`secondary` is Command there); `None` for what a menu cannot show (a
/// sequence, a key with no character of its own).
pub fn key(text: &str) -> Option<Key> {
    if text.contains(' ') {
        return None;
    }
    // (the key itself may be `-`: `secondary--`)
    let (mods, name) = match text.strip_suffix("--") {
        Some(mods) => (mods, "-"),
        None => match text.rsplit_once('-') {
            Some((mods, name)) => (mods, name),
            None => ("", text),
        },
    };
    let mut k = Key {
        text: text.to_string(),
        equivalent: String::new(),
        cmd: false,
        ctrl: false,
        alt: false,
        shift: false,
    };
    for m in mods.split('-').filter(|m| !m.is_empty()) {
        match m {
            "secondary" | "cmd" => k.cmd = true,
            "ctrl" => k.ctrl = true,
            "alt" => k.alt = true,
            "shift" => k.shift = true,
            _ => return None,
        }
    }
    k.equivalent = match name {
        "enter" => "\r".into(),
        "tab" => "\t".into(),
        "escape" => "\u{1b}".into(),
        "space" => " ".into(),
        "backspace" => "\u{8}".into(),
        "delete" => "\u{7f}".into(),
        "up" => "\u{f700}".into(),
        "down" => "\u{f701}".into(),
        "left" => "\u{f702}".into(),
        "right" => "\u{f703}".into(),
        _ => match name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
            // F1 to F12: AppKit's function keys
            Some(n @ 1..=12) => char::from_u32(0xf703 + n)?.to_string(),
            _ => {
                let mut chars = name.chars();
                let c = chars.next()?;
                if chars.next().is_some() || c.is_control() {
                    return None;
                }
                c.to_lowercase().to_string()
            }
        },
    };
    Some(k)
}

impl Key {
    /// Ctrl held: on Windows and Linux `secondary` is Ctrl.
    fn control(&self) -> bool {
        self.cmd || self.ctrl
    }

    /// Whether it is typed with a character that Shift makes on some
    /// keyboards and not on others (`+`), so that Shift says nothing.
    fn sign(&self) -> bool {
        self.equivalent
            .chars()
            .all(|c| c.is_ascii_punctuation() || c.is_ascii_digit())
    }

    /// Whether the two are one key on Windows and Linux.
    pub fn same_elsewhere(&self, other: &Key) -> bool {
        self.equivalent == other.equivalent
            && self.control() == other.control()
            && self.alt == other.alt
            && (self.shift == other.shift || self.sign())
    }

    /// As Windows' menus write it: `Ctrl+Shift+P`.
    pub fn shown(&self) -> String {
        let mut out = String::new();
        for (held, name) in [
            (self.control(), "Ctrl+"),
            (self.shift, "Shift+"),
            (self.alt, "Alt+"),
        ] {
            if held {
                out.push_str(name);
            }
        }
        match self.equivalent.as_str() {
            "\r" => out.push_str("Enter"),
            "\t" => out.push_str("Tab"),
            "\u{1b}" => out.push_str("Esc"),
            " " => out.push_str("Space"),
            "\u{8}" => out.push_str("Backspace"),
            "\u{7f}" => out.push_str("Delete"),
            "\u{f700}" => out.push_str("Up"),
            "\u{f701}" => out.push_str("Down"),
            "\u{f702}" => out.push_str("Left"),
            "\u{f703}" => out.push_str("Right"),
            e => match e.chars().next().map(u32::from) {
                Some(n @ 0xf704..=0xf70f) => out.push_str(&format!("F{}", n - 0xf703)),
                _ => out.push_str(&e.to_uppercase()),
            },
        }
        out
    }
}

/// Whether the person's `keymap` gives the key `pressed` a command.
pub fn gives(keymap: &[KeyBlock], pressed: &Key) -> bool {
    keymap
        .iter()
        .flat_map(|b| &b.bindings)
        .any(|(k, command)| command.is_some() && key(k).is_some_and(|k| k.same_elsewhere(pressed)))
}

/// The application's action whose key was `pressed` in a window of
/// Windows or Linux, where no menu takes keys itself: the page has them
/// first (DESIGN, "The menu bar"). `keymap` is the person's: a key it
/// gives a command is the page's.
pub fn action_of(pressed: &Key, keymap: &[KeyBlock]) -> Option<&'static str> {
    if gives(keymap, pressed) {
        return None;
    }
    menus().iter().flat_map(|m| &m.items).find_map(|i| match i {
        Item::App {
            name, key: Some(k), ..
        } if k.same_elsewhere(pressed) => Some(name.as_str()),
        _ => None,
    })
}

/// The menus of the system this program is built for, from the table.
pub fn menus() -> &'static [Menu] {
    static MENUS: LazyLock<Vec<Menu>> = LazyLock::new(|| {
        let mut menus = menus_of(System::HERE);
        if let Some(left) = LEFT_OUT.get() {
            for menu in &mut menus {
                menu.items
                    .retain(|i| !matches!(i, Item::App { name, .. } if name == left));
            }
        }
        menus
    });
    &MENUS
}

static LEFT_OUT: OnceLock<&str> = OnceLock::new();

/// Leaves the application's action `name` out of [`menus`]: one that this
/// build of it cannot do. Said before the menus are first asked for.
pub fn leave_out(name: &'static str) {
    let _ = LEFT_OUT.set(name);
}

/// The menus of `system`, from the table.
pub fn menus_of(system: System) -> Vec<Menu> {
    read(TABLE, system).expect("ui/src/menus.json (its tests say what is wrong)")
}

/// The page's commands named in the menus, in their order.
pub fn commands() -> Vec<&'static str> {
    fn walk<'a>(items: &'a [Item], out: &mut Vec<&'a str>) {
        for item in items {
            match item {
                Item::Command { name, .. } => out.push(name),
                Item::Submenu { items, .. } => walk(items, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for menu in menus() {
        walk(&menu.items, &mut out);
    }
    out
}

/// Whether `name` is a page's command the menus name (the application
/// tells the page no other: `shell::to_page`).
pub fn is_command(name: &str) -> bool {
    commands().contains(&name)
}

/// The switch of the page's command `name`, if it is one.
pub fn switch_of(name: &str) -> Option<&'static Switch> {
    fn find<'a>(items: &'a [Item], name: &str) -> Option<&'a Switch> {
        items.iter().find_map(|item| match item {
            Item::Command {
                name: n, switch, ..
            } if n == name => switch.as_ref(),
            Item::Submenu { items, .. } => find(items, name),
            _ => None,
        })
    }
    menus().iter().find_map(|m| find(&m.items, name))
}

/// What the page says of the menus now (DESIGN, "Menus that say their
/// state"; the request `menus`): its commands that cannot act (greyed),
/// and its switches that are on. Read by [`menu_state`] only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MenuState {
    pub off: Vec<String>,
    pub on: Vec<String>,
}

/// The page's word on its menus, if it names only what the table has:
/// `off` commands of the menus, `on` switches of them, each once. Why
/// not, in words.
pub fn menu_state(off: Vec<String>, on: Vec<String>) -> Result<MenuState, String> {
    let once = |names: &[String]| {
        let mut seen = std::collections::HashSet::new();
        names.iter().all(|n| seen.insert(n.as_str()))
    };
    if !once(&off) || !once(&on) {
        return Err("a command named twice".into());
    }
    if let Some(n) = off.iter().find(|n| !is_command(n)) {
        return Err(format!("{n:?} is no command of the menus"));
    }
    if let Some(n) = on.iter().find(|n| switch_of(n).is_none()) {
        return Err(format!("{n:?} is no switch of the menus"));
    }
    Ok(MenuState { off, on })
}

/// An item of the menu bar as it is to be now (DESIGN, "Menus that say
/// their state"): the page's commands and the application's own actions,
/// each by its key in [`items_now`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemNow {
    /// The page's command (`view.preview`), or `app:` and the
    /// application's action (`app:close-tab`).
    pub key: String,
    pub enabled: bool,
    /// A tick beside it (a switch on whose convention is the tick).
    pub ticked: bool,
    /// Its words now (a switch's `on` words when it is on).
    pub title: String,
}

/// The application's actions that need a window of a library in front
/// (Close Tab, Close Window), and those that need a note in it (Save, Save
/// As…); every other one acts without (New Note makes one, the zoom is the
/// device's).
const NEED_WINDOW: &[&str] = &["close-tab", "close-window"];
const NEED_NOTE: &[&str] = &["save", "save-as"];

/// Every item of the menus that says its state, as it is to be now: with
/// `window`, a window of Panda's in front; `note`, its library's window
/// shows a note; `state`, what its page said of its menus last (none yet:
/// a page still loading, every command left as it was, enabled and
/// unticked). With no window, every page's command is greyed: there is no
/// page to act. macOS's own items are AppKit's (not here).
pub fn items_now(window: bool, note: bool, state: Option<&MenuState>) -> Vec<ItemNow> {
    fn walk(
        items: &[Item],
        window: bool,
        note: bool,
        state: Option<&MenuState>,
        out: &mut Vec<ItemNow>,
    ) {
        for item in items {
            match item {
                Item::Submenu { items, .. } => walk(items, window, note, state, out),
                Item::App {
                    name,
                    title,
                    hidden: false,
                    ..
                } => out.push(ItemNow {
                    key: format!("app:{name}"),
                    enabled: if NEED_NOTE.contains(&name.as_str()) {
                        window && note
                    } else {
                        window || !NEED_WINDOW.contains(&name.as_str())
                    },
                    ticked: false,
                    title: title.clone(),
                }),
                Item::Command {
                    name,
                    title,
                    switch,
                    ..
                } => {
                    let on = window && state.is_some_and(|s| s.on.contains(name));
                    out.push(ItemNow {
                        key: name.clone(),
                        enabled: window && !state.is_some_and(|s| s.off.contains(name)),
                        ticked: on && switch == &Some(Switch::Tick),
                        title: match switch {
                            Some(Switch::Words(words)) if on => words.clone(),
                            _ => title.clone(),
                        },
                    });
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for menu in menus() {
        walk(&menu.items, window, note, state, &mut out);
    }
    out
}

/// Whether the menu or item `v` of the table is one of `system`'s.
fn is_for(v: &Value, system: System) -> Result<bool, String> {
    match v.get("for") {
        None => Ok(true),
        Some(Value::Array(names))
            if !names.is_empty()
                && names
                    .iter()
                    .all(|n| matches!(n.as_str(), Some("mac" | "windows" | "linux"))) =>
        {
            Ok(names.iter().any(|n| n == system.name()))
        }
        Some(other) => Err(format!("for: {other}")),
    }
}

/// Reads a table for `system`: what is wrong with it, if anything.
fn read(text: &str, system: System) -> Result<Vec<Menu>, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let menus = value
        .get("menus")
        .and_then(Value::as_array)
        .ok_or("no \"menus\" list")?;
    menus
        .iter()
        .filter_map(|m| match is_for(m, system) {
            Ok(true) => Some(Ok(m)),
            Ok(false) => None,
            Err(e) => Some(Err(e)),
        })
        .map(|m| {
            let m = m?;
            let title = string(m, "title")?.ok_or("a menu with no title")?;
            let items = m
                .get("items")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{title}: no items"))?;
            Ok(Menu {
                items: read_items(&title, items, system)?,
                title,
            })
        })
        .collect()
}

fn string(v: &Value, field: &str) -> Result<Option<String>, String> {
    match v.get(field) {
        None => Ok(None),
        Some(Value::String(s)) if !s.is_empty() => Ok(Some(s.clone())),
        Some(other) => Err(format!("{field}: {other} is not a text")),
    }
}

fn read_items(menu: &str, items: &[Value], system: System) -> Result<Vec<Item>, String> {
    let mut out = Vec::new();
    for v in items {
        // (each is read, so that what is wrong is said on every system)
        let item = read_item(menu, v, system)?;
        if is_for(v, system)? {
            out.push(item);
        }
    }
    Ok(out)
}

fn read_item(menu: &str, v: &Value, system: System) -> Result<Item, String> {
    if v.as_str() == Some("-") {
        return Ok(Item::Separator);
    }
    let fields: Vec<&str> = v
        .as_object()
        .ok_or_else(|| format!("{menu}: {v} is no item"))?
        .keys()
        .map(String::as_str)
        .collect();
    let title = string(v, "title")?;
    let written = match string(v, "other_key")? {
        Some(other) if system != System::Mac => Some(other),
        _ => string(v, "key")?,
    };
    let key = match written {
        Some(text) => Some(key(&text).ok_or_else(|| format!("{menu}: the key {text}"))?),
        None => None,
    };
    let allowed = |names: &[&str]| -> Result<(), String> {
        match fields.iter().find(|f| !names.contains(f)) {
            Some(f) => Err(format!("{menu}: {f} is not known in {v}")),
            None => Ok(()),
        }
    };
    let titled = |t: Option<String>| t.ok_or_else(|| format!("{menu}: {v} has no title"));
    if v.get("separator") == Some(&Value::Bool(true)) {
        allowed(&["separator", "for"])?;
        return Ok(Item::Separator);
    }
    if let Some(name) = string(v, "system")? {
        allowed(&["system", "title", "key", "for"])?;
        if !SYSTEM.contains(&name.as_str()) {
            return Err(format!("{menu}: no system item {name}"));
        }
        if TITLED_SYSTEM.contains(&name.as_str()) != title.is_some() {
            return Err(format!("{menu}: {name}'s title"));
        }
        return Ok(Item::System { name, title, key });
    }
    if let Some(name) = string(v, "app")? {
        allowed(&["app", "title", "key", "hidden", "for"])?;
        if !APP.contains(&name.as_str()) {
            return Err(format!("{menu}: no action {name} of the application"));
        }
        let hidden = match v.get("hidden") {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(other) => return Err(format!("{menu}: hidden: {other}")),
        };
        return Ok(Item::App {
            name,
            title: titled(title)?,
            key,
            hidden,
        });
    }
    if let Some(name) = string(v, "command")? {
        allowed(&["command", "title", "key", "other_key", "when", "tick", "on"])?;
        // (`when` is the page's to read: a list of words)
        match v.get("when") {
            None => {}
            Some(Value::Array(w))
                if !w.is_empty() && w.iter().all(|n| n.as_str().is_some_and(|s| !s.is_empty())) => {
            }
            Some(other) => return Err(format!("{menu}: {name}'s when: {other}")),
        }
        let tick = match v.get("tick") {
            None => false,
            Some(Value::Bool(b)) => *b,
            Some(other) => return Err(format!("{menu}: {name}'s tick: {other}")),
        };
        let title = titled(title)?;
        let switch = match (string(v, "on")?, tick) {
            (Some(_), true) => {
                return Err(format!(
                    "{menu}: {name} has a tick and words: one or the other"
                ));
            }
            (Some(on), false) => {
                // (Apple's pair: the same words after Show and Hide)
                match (title.strip_prefix("Show "), on.strip_prefix("Hide ")) {
                    (Some(a), Some(b)) if a == b => {}
                    _ => {
                        return Err(format!(
                            "{menu}: {name}: {title:?} and {on:?} are not Show and Hide of one thing"
                        ));
                    }
                }
                Some(Switch::Words(on))
            }
            (None, true) => Some(Switch::Tick),
            (None, false) => None,
        };
        return Ok(Item::Command {
            name,
            title,
            key,
            switch,
        });
    }
    if let Some(title) = string(v, "submenu")? {
        allowed(&["submenu", "items"])?;
        let items = v
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{menu}: {title}: no items"))?;
        return Ok(Item::Submenu {
            items: read_items(&title, items, system)?,
            title,
        });
    }
    Err(format!("{menu}: {v} is no item"))
}

/// The zoom's steps (DESIGN, "The menu bar": the range measured), as a
/// share of the actual size: Zoom In and Zoom Out go to the next one;
/// Actual Size is 1. Safari's range, 50 % to 300 %: at 300 % the default
/// window (1280 by 840) is 427 by 240 CSS pixels, the phone's layout with
/// six lines of text and nothing scrolling sideways.
pub const ZOOMS: &[f64] = &[
    0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0,
];

/// The step after `zoom` (`up`) or before it, the ends kept.
pub fn zoom_step(zoom: f64, up: bool) -> f64 {
    let next = if up {
        ZOOMS.iter().find(|&&z| z > zoom + 1e-6)
    } else {
        ZOOMS.iter().rev().find(|&&z| z < zoom - 1e-6)
    };
    next.copied()
        .unwrap_or(if up { ZOOMS[ZOOMS.len() - 1] } else { ZOOMS[0] })
}

/// The data folder's file of the zoom (the device's, every window's).
const ZOOM_FILE: &str = "zoom.json";

/// The zoom kept in `data`: 1 when there is none, or it cannot be read,
/// or it is not one of [`ZOOMS`].
pub fn zoom(data: &Path) -> f64 {
    std::fs::read_to_string(data.join(ZOOM_FILE))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.get("zoom").and_then(Value::as_f64))
        .and_then(|z| ZOOMS.iter().copied().find(|s| (s - z).abs() < 1e-6))
        .unwrap_or(1.0)
}

/// Keeps `zoom` in `data` (a new file renamed over the old one).
pub fn write_zoom(data: &Path, zoom: f64) -> io::Result<()> {
    std::fs::create_dir_all(data)?;
    let new = data.join(format!("{ZOOM_FILE}.new"));
    std::fs::write(&new, json!({ "zoom": zoom }).to_string() + "\n")?;
    std::fs::rename(&new, data.join(ZOOM_FILE))
}

/// What Settings… writes when the person's settings file is not there
/// yet: Panda's defaults, as DESIGN ("The person's settings file") shows
/// them (strict JSON: no comment can say more).
pub const SETTINGS_TEMPLATE: &str = r#"{
  "write": { "ground": "auto", "font": "", "size": 16 },
  "read": { "ground": "auto", "font": "", "size": 17 },
  "code": { "font": "" },
  "math": { "font": "tex" },
  "indent": 4,
  "paste": "markdown"
}
"#;

/// Makes the settings file at `path` with [`SETTINGS_TEMPLATE`] when there
/// is none (never over one).
pub fn settings_file(path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut f) => io::Write::write_all(&mut f, SETTINGS_TEMPLATE.as_bytes()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn all(items: &[Item]) -> Vec<&Item> {
        let mut out = Vec::new();
        for item in items {
            out.push(item);
            if let Item::Submenu { items, .. } = item {
                out.extend(all(items));
            }
        }
        out
    }

    #[test]
    fn the_table_is_read() {
        let menus = menus_of(System::Mac);
        let titles: Vec<&str> = menus.iter().map(|m| m.title.as_str()).collect();
        // macOS's order: the application's menu, File, Edit, Format, View,
        // Window, Help
        assert_eq!(
            titles,
            ["Panda", "File", "Edit", "Format", "View", "Window", "Help"]
        );
        let commands = commands();
        assert!(commands.contains(&"format.strong"));
        assert!(commands.contains(&"commands.show"));
        assert!(is_command("find.open"));
        // (the application's own are not the page's to be told)
        assert!(!is_command("tab.close") && !is_command("save"));
        // each command once
        let unique: HashSet<&&str> = commands.iter().collect();
        assert_eq!(unique.len(), commands.len());
        // about fifty of the page's commands
        assert!((30..=60).contains(&commands.len()), "{}", commands.len());
    }

    #[test]
    fn every_item_is_one_the_application_knows_with_macs_wording() {
        let mut keys = HashSet::new();
        for menu in &menus_of(System::Mac) {
            for item in all(&menu.items) {
                let (title, key) = match item {
                    Item::Separator => continue,
                    Item::Submenu { title, .. } => (title.as_str(), None),
                    Item::System { title, key, .. } => match title {
                        Some(t) => (t.as_str(), key.as_ref()),
                        None => continue,
                    },
                    Item::App {
                        title, key, hidden, ..
                    } => {
                        // (a hidden item's key is another of a shown one)
                        if *hidden {
                            let k = key.as_ref().unwrap();
                            assert!(keys.insert((
                                k.equivalent.clone(),
                                k.cmd,
                                k.ctrl,
                                k.alt,
                                k.shift
                            )));
                            continue;
                        }
                        (title.as_str(), key.as_ref())
                    }
                    Item::Command {
                        title, key, switch, ..
                    } => {
                        if let Some(Switch::Words(on)) = switch {
                            assert!(
                                on.split(' ')
                                    .all(|w| w.chars().next().unwrap().is_uppercase()),
                                "{on}"
                            );
                        }
                        (title.as_str(), key.as_ref())
                    }
                };
                // title case, an ellipsis character (not three periods)
                assert!(!title.contains("..."), "{title}");
                let small = [
                    "a", "an", "and", "as", "at", "by", "for", "in", "of", "on", "or", "the", "to",
                ];
                for (i, word) in title.split(' ').enumerate() {
                    let first = word.chars().next().unwrap();
                    assert!(
                        first.is_uppercase()
                            || first.is_ascii_digit()
                            || (i > 0 && small.contains(&word)),
                        "{menu:?} {title}",
                        menu = menu.title
                    );
                }
                // no key twice
                if let Some(k) = key {
                    assert!(
                        keys.insert((k.equivalent.clone(), k.cmd, k.ctrl, k.alt, k.shift)),
                        "{} twice",
                        k.text
                    );
                }
            }
        }
        // the four tab items of the Window menu, with macOS's keys
        let menus = menus_of(System::Mac);
        let window = menus.iter().find(|m| m.title == "Window").unwrap();
        let tab = |name: &str| {
            window.items.iter().find_map(|i| match i {
                Item::System {
                    name: n,
                    title,
                    key,
                    ..
                } if n == name => {
                    Some((title.clone().unwrap(), key.as_ref().map(|k| k.text.clone())))
                }
                _ => None,
            })
        };
        assert_eq!(
            tab("next_tab"),
            Some(("Show Next Tab".into(), Some("ctrl-tab".into())))
        );
        assert_eq!(
            tab("previous_tab"),
            Some(("Show Previous Tab".into(), Some("ctrl-shift-tab".into())))
        );
        assert_eq!(
            tab("move_tab"),
            Some(("Move Tab to New Window".into(), None))
        );
        assert_eq!(
            tab("merge_windows"),
            Some(("Merge All Windows".into(), None))
        );
        // Edit's Paste and Match Style, under Paste, with macOS's key
        let edit = menus.iter().find(|m| m.title == "Edit").unwrap();
        let names: Vec<&str> = edit
            .items
            .iter()
            .filter_map(|i| match i {
                Item::System { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        let at = names.iter().position(|n| *n == "paste").unwrap();
        assert_eq!(names[at + 1], "paste_plain");
        let plain = edit
            .items
            .iter()
            .find_map(|i| match i {
                Item::System {
                    name, title, key, ..
                } if name == "paste_plain" => Some((title.clone(), key.clone())),
                _ => None,
            })
            .unwrap();
        assert_eq!(plain.0.as_deref(), Some("Paste and Match Style"));
        let key = plain.1.unwrap();
        assert!(key.cmd && key.alt && key.shift && !key.ctrl && key.equivalent == "v");
    }

    #[test]
    fn the_menus_keys_agree_with_the_applications_keymap_block() {
        // a key the application's block (`shell::keys`) gives the page is
        // shown beside the same command, or beside the application's item
        // the page leaves it to
        let block = &crate::shell::keys(false)[0].bindings;
        let leaves_to = [
            ("secondary-w", "close-tab"),
            ("secondary-t", "new-tab"),
            ("secondary-s", "save"),
        ];
        for menu in [System::Mac, System::Windows, System::Linux]
            .iter()
            .flat_map(|s| menus_of(*s))
        {
            for item in all(&menu.items) {
                match item {
                    Item::Command {
                        name, key: Some(k), ..
                    } => {
                        if let Some(bound) = block.get(&k.text) {
                            assert_eq!(bound.as_deref(), Some(name.as_str()), "{}", k.text);
                        }
                    }
                    Item::App {
                        name, key: Some(k), ..
                    } => {
                        if let Some(bound) = block.get(&k.text) {
                            assert!(
                                leaves_to.contains(&(k.text.as_str(), name.as_str())),
                                "{} is the page's {bound:?}, shown beside {name}",
                                k.text
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        // Cmd-Shift-T: the page's tab.reopen, in the menu as Reopen Closed Tab
        assert!(is_command("tab.reopen"));
    }

    #[test]
    fn the_menus_in_a_window_have_nothing_of_macs() {
        let mac: HashSet<String> = commands_of(&menus_of(System::Mac));
        for system in [System::Windows, System::Linux] {
            let menus = menus_of(system);
            let titles: Vec<&str> = menus.iter().map(|m| m.title.as_str()).collect();
            assert_eq!(titles, ["File", "Edit", "Format", "View", "Help"]);
            // the page's commands are the same ones
            assert_eq!(commands_of(&menus), mac);
            let mut keys = HashSet::new();
            for menu in &menus {
                // (no separator first, last or beside another)
                let ends = [menu.items.first(), menu.items.last()];
                assert!(!ends.contains(&Some(&Item::Separator)), "{}", menu.title);
                assert!(
                    !menu
                        .items
                        .windows(2)
                        .any(|w| w == [Item::Separator, Item::Separator])
                );
                for item in all(&menu.items) {
                    let key = match item {
                        Item::System { name, key, .. } => {
                            let known = [
                                "open_recent",
                                "cut",
                                "copy",
                                "paste",
                                "paste_plain",
                                "select_all",
                            ];
                            assert!(known.contains(&name.as_str()), "{name}");
                            key
                        }
                        Item::App {
                            name, title, key, ..
                        } => {
                            assert_ne!(name, "install-command");
                            assert!(!title.contains("Finder"));
                            key
                        }
                        Item::Command { key, .. } => key,
                        _ => &None,
                    };
                    if let Some(k) = key {
                        assert!(keys.insert(k.shown()), "{} twice", k.shown());
                    }
                }
            }
            let last = |menu: &str| match menus
                .iter()
                .find(|m| m.title == menu)
                .and_then(|m| m.items.last())
            {
                Some(Item::App { title, .. }) => title.clone(),
                other => panic!("{other:?}"),
            };
            let quit = if system == System::Windows {
                "Exit"
            } else {
                "Quit"
            };
            assert_eq!(last("File"), quit);
            assert_eq!(last("Help"), "About Panda");
        }
    }

    fn commands_of(menus: &[Menu]) -> HashSet<String> {
        menus
            .iter()
            .flat_map(|m| all(&m.items))
            .filter_map(|i| match i {
                Item::Command { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_key_in_words_and_the_action_it_asks_for() {
        for (written, shown) in [
            ("secondary-shift-p", "Ctrl+Shift+P"),
            ("ctrl-r", "Ctrl+R"),
            ("secondary-alt-enter", "Ctrl+Alt+Enter"),
            ("secondary--", "Ctrl+-"),
            ("secondary-+", "Ctrl++"),
            ("f11", "F11"),
            ("ctrl-shift-tab", "Ctrl+Shift+Tab"),
        ] {
            assert_eq!(key(written).unwrap().shown(), shown);
        }
        let asks = |written: &str| action_of(&key(written).unwrap(), &[]);
        assert_eq!(asks("ctrl-n"), Some("new-note"));
        assert_eq!(asks("ctrl-shift-s"), Some("save-as"));
        assert_eq!(asks("ctrl-s"), Some("save"));
        // (`+` with Shift or, on a German keyboard, without)
        assert_eq!(asks("ctrl-+"), Some("zoom-in"));
        assert_eq!(asks("ctrl-shift-+"), Some("zoom-in"));
        assert_eq!(asks("ctrl-="), Some("zoom-in"));
        // the page's own, and what is nobody's
        assert_eq!(asks("ctrl-b"), None);
        assert_eq!(asks("ctrl-alt-n"), None);
        assert_eq!(asks("n"), None);
        // the person's keymap comes first, and `null` gives a key back
        let theirs = |command: Option<&str>| {
            vec![KeyBlock {
                context: Some("editor".into()),
                bindings: [("secondary-n".to_string(), command.map(str::to_string))].into(),
            }]
        };
        let n = key("ctrl-n").unwrap();
        assert_eq!(action_of(&n, &theirs(Some("cursor.down"))), None);
        assert_eq!(action_of(&n, &theirs(None)), Some("new-note"));
    }

    #[test]
    fn a_key_as_a_menu_takes_it() {
        let k = key("secondary-shift-p").unwrap();
        assert_eq!(
            (k.equivalent.as_str(), k.cmd, k.ctrl, k.alt, k.shift),
            ("p", true, false, false, true)
        );
        let k = key("ctrl-shift-tab").unwrap();
        assert_eq!(
            (k.equivalent.as_str(), k.cmd, k.ctrl, k.shift),
            ("\t", false, true, true)
        );
        assert_eq!(key("secondary--").unwrap().equivalent, "-");
        assert_eq!(key("secondary-+").unwrap().equivalent, "+");
        assert_eq!(key("secondary-=").unwrap().equivalent, "=");
        assert_eq!(key("secondary-,").unwrap().equivalent, ",");
        assert_eq!(key("cmd-alt-enter").unwrap().equivalent, "\r");
        assert_eq!(key("f1").unwrap().equivalent, "\u{f704}");
        assert_eq!(key("f12").unwrap().equivalent, "\u{f70f}");
        assert_eq!(key("secondary-B").unwrap().equivalent, "b");
        for not in ["ctrl-k ctrl-s", "hyper-b", "secondary-pageup", "f13", ""] {
            assert_eq!(key(not), None, "{not}");
        }
    }

    #[test]
    fn a_table_that_is_wrong_is_said_so() {
        let bad = |items: &str| {
            read(
                &format!(r#"{{"menus": [{{"title": "M", "items": {items}}}]}}"#),
                System::Linux,
            )
        };
        assert!(bad(r#"["-"]"#).is_ok());
        assert!(bad(r#"[{"system": "nothing"}]"#).is_err());
        assert!(bad(r#"[{"system": "next_tab"}]"#).is_err());
        assert!(bad(r#"[{"system": "copy", "title": "Copy"}]"#).is_err());
        // (Undo and Redo are the page's commands since
        // Not macOS's items)
        assert!(bad(r#"[{"system": "undo"}]"#).is_err());
        assert!(bad(r#"[{"app": "format-disk", "title": "Format"}]"#).is_err());
        assert!(bad(r#"[{"app": "save"}]"#).is_err());
        assert!(bad(r#"[{"command": "format.strong"}]"#).is_err());
        assert!(
            bad(r#"[{"command": "format.strong", "title": "Strong", "key": "hyper-b"}]"#).is_err()
        );
        assert!(bad(r#"[{"command": "format.strong", "title": "Strong", "extra": 1}]"#).is_err());
        assert!(bad(r#"["--"]"#).is_err());
        assert!(bad(r#"[{"system": "copy", "for": ["amiga"]}]"#).is_err());
        assert!(bad(r#"[{"system": "copy", "for": []}]"#).is_err());
        assert!(bad(r#"[{"app": "nothing", "title": "N", "for": ["mac"]}]"#).is_err());
        assert!(bad(r#"[{"command": "a.b", "title": "N", "for": ["mac"]}]"#).is_err());
        assert_eq!(
            bad(r#"[{"system": "copy", "for": ["mac"]}]"#).unwrap()[0].items,
            []
        );
        assert!(bad(r#"[{"submenu": "S"}]"#).is_err());
        // a switch: a tick or Show/Hide words, never both
        let ok = r#"[{"command": "v.p", "title": "Show Preview", "on": "Hide Preview", "when": ["preview"]}]"#;
        assert_eq!(
            bad(ok).unwrap()[0].items[0],
            Item::Command {
                name: "v.p".into(),
                title: "Show Preview".into(),
                key: None,
                switch: Some(Switch::Words("Hide Preview".into())),
            }
        );
        assert!(bad(r#"[{"command": "v.w", "title": "Show Whitespace", "tick": true}]"#).is_ok());
        assert!(
            bad(r#"[{"command": "v.p", "title": "Show Preview", "on": "Hide Preview", "tick": true}]"#)
                .is_err()
        );
        assert!(bad(r#"[{"command": "v.p", "title": "Preview", "on": "No Preview"}]"#).is_err());
        assert!(
            bad(r#"[{"command": "v.p", "title": "Show Preview", "on": "Hide Files"}]"#).is_err()
        );
        assert!(bad(r#"[{"command": "v.w", "title": "W", "tick": 1}]"#).is_err());
        assert!(bad(r#"[{"command": "v.w", "title": "W", "when": "note"}]"#).is_err());
        assert!(bad(r#"[{"command": "v.w", "title": "W", "when": []}]"#).is_err());
        assert!(bad(r#"[{"app": "save", "title": "Save", "tick": true}]"#).is_err());
    }

    #[test]
    fn the_switches_say_their_state_by_a_tick_or_by_their_words() {
        // (DESIGN, "Menus that say their state": the table there)
        let words = |n: &str| match switch_of(n) {
            Some(Switch::Words(w)) => Some(w.clone()),
            _ => None,
        };
        assert_eq!(words("view.files").as_deref(), Some("Hide Sidebar"));
        assert_eq!(words("view.preview").as_deref(), Some("Hide Preview"));
        assert_eq!(words("view.right").as_deref(), Some("Hide Right Sidebar"));
        for tick in [
            "view.whitespace",
            "view.spelling",
            "view.hide_markup",
            "view.follow",
            "view.contents",
            "view.history",
            "view.show_text",
            "view.show_document",
        ] {
            assert_eq!(switch_of(tick), Some(&Switch::Tick), "{tick}");
        }
        assert_eq!(switch_of("format.strong"), None);
        assert_eq!(switch_of("nothing"), None);
    }

    #[test]
    fn the_menu_bar_follows_the_window_in_front() {
        let v = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let item =
            |items: &[ItemNow], key: &str| items.iter().find(|i| i.key == key).cloned().unwrap();
        // the document view, spelling on, the files shown: Show Whitespace
        // greyed, Check Spelling ticked, the sidebar's words Hide
        let state = MenuState {
            off: v(&["view.whitespace"]),
            on: v(&["view.spelling", "view.files"]),
        };
        let now = items_now(true, true, Some(&state));
        let w = item(&now, "view.whitespace");
        assert!(!w.enabled && !w.ticked && w.title == "Show Whitespace");
        let s = item(&now, "view.spelling");
        assert!(s.enabled && s.ticked && s.title == "Check Spelling While Typing");
        let f = item(&now, "view.files");
        assert!(f.enabled && !f.ticked && f.title == "Hide Sidebar");
        assert_eq!(item(&now, "view.preview").title, "Show Preview");
        assert!(item(&now, "format.strong").enabled);
        assert!(item(&now, "app:save").enabled && item(&now, "app:close-tab").enabled);
        // the text view, whitespace on: ticked, and nothing else changed
        let text = MenuState {
            off: v(&["view.hide_markup"]),
            on: v(&["view.whitespace"]),
        };
        let now = items_now(true, true, Some(&text));
        assert!(item(&now, "view.whitespace").enabled && item(&now, "view.whitespace").ticked);
        assert!(!item(&now, "view.hide_markup").enabled);
        // a window with no note: Save and Save As… greyed, Close Tab not
        let now = items_now(true, false, Some(&text));
        assert!(!item(&now, "app:save").enabled && !item(&now, "app:save-as").enabled);
        assert!(item(&now, "app:close-tab").enabled);
        // a page that said nothing yet: as before, all enabled, no tick
        let now = items_now(true, true, None);
        assert!(now.iter().all(|i| i.enabled && !i.ticked));
        // no window: every page's command greyed, and what needs a window;
        // New Note, Open…, Settings…, the zoom still act
        let now = items_now(false, false, Some(&state));
        for c in commands() {
            let i = item(&now, c);
            assert!(!i.enabled && !i.ticked, "{c}");
        }
        for a in ["close-tab", "close-window", "save", "save-as"] {
            assert!(!item(&now, &format!("app:{a}")).enabled, "{a}");
        }
        for a in [
            "new-note",
            "new-tab",
            "open",
            "open-folder",
            "open-remote",
            "settings",
            "zoom-in",
            "help",
            "try",
        ] {
            assert!(item(&now, &format!("app:{a}")).enabled, "{a}");
        }
        assert_eq!(item(&now, "view.files").title, "Show Sidebar");
        // each item once (the hidden Cmd-= not among them)
        let keys: std::collections::HashSet<&str> = now.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(keys.len(), now.len());
    }

    #[test]
    fn the_pages_word_on_its_menus_names_only_what_the_table_has() {
        let v = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let state = menu_state(
            v(&["view.whitespace", "format.strong"]),
            v(&["view.spelling"]),
        )
        .unwrap();
        assert_eq!(state.off, v(&["view.whitespace", "format.strong"]));
        assert_eq!(state.on, v(&["view.spelling"]));
        assert!(menu_state(vec![], vec![]).is_ok());
        // not a command of the menus, not a switch, twice
        assert!(menu_state(v(&["cursor.left"]), vec![]).is_err());
        assert!(menu_state(v(&["save"]), vec![]).is_err());
        assert!(menu_state(vec![], v(&["format.strong"])).is_err());
        assert!(menu_state(v(&["format.strong", "format.strong"]), vec![]).is_err());
        assert!(menu_state(vec![], v(&["view.spelling", "view.spelling"])).is_err());
        // every command at once, every switch on: the most a page says
        let all: Vec<String> = commands().iter().map(|c| c.to_string()).collect();
        let switches: Vec<String> = all
            .iter()
            .filter(|c| switch_of(c).is_some())
            .cloned()
            .collect();
        assert!(menu_state(all, switches).is_ok());
    }

    #[test]
    fn the_zoom_steps_and_their_file() {
        assert_eq!(zoom_step(1.0, true), 1.1);
        assert_eq!(zoom_step(1.0, false), 0.9);
        assert_eq!(zoom_step(2.0, true), 2.5);
        assert_eq!(zoom_step(3.0, true), 3.0);
        assert_eq!(zoom_step(0.5, false), 0.5);
        // (a value between two steps goes to the next)
        assert_eq!(zoom_step(1.05, true), 1.1);
        assert_eq!(zoom_step(1.05, false), 1.0);
        assert!(ZOOMS.contains(&1.0));
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        assert_eq!(zoom(&data), 1.0);
        write_zoom(&data, 1.25).unwrap();
        assert_eq!(zoom(&data), 1.25);
        // not a step, or not a number: the actual size
        std::fs::write(data.join(ZOOM_FILE), r#"{"zoom": 9}"#).unwrap();
        assert_eq!(zoom(&data), 1.0);
        std::fs::write(data.join(ZOOM_FILE), "zoom").unwrap();
        assert_eq!(zoom(&data), 1.0);
    }

    #[test]
    fn the_settings_file_made_once_with_the_defaults() {
        let parsed = panda_core::user::parse(SETTINGS_TEMPLATE, &Default::default());
        assert_eq!(parsed.settings, panda_core::user::UserSettings::default());
        assert!(parsed.notes.is_empty(), "{:?}", parsed.notes);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("panda/settings.json");
        settings_file(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), SETTINGS_TEMPLATE);
        // never over the person's own
        std::fs::write(&path, "{}").unwrap();
        settings_file(&path).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{}");
    }
}

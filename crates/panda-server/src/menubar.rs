//! The macOS application's menu bar (DESIGN, "The menu bar"), read from
//! the one table that says it, `ui/src/menus.json`, which the page reads
//! too (`ui/src/appevent.ts`: the commands the application may ask of
//! it). Here, in plain Rust so that it is tested on Linux: the table
//! read, a key as AppKit's menus take it, and the zoom's steps and their
//! file. `crates/panda-app` builds the menus from [`menus`].

use std::io;
use std::path::Path;
use std::sync::LazyLock;

use serde_json::{Value, json};

/// The table, as the repository has it (read when this crate is built).
const TABLE: &str = include_str!("../../../ui/src/menus.json");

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
    },
    Submenu {
        title: String,
        items: Vec<Item>,
    },
}

/// The application's own actions, which `crates/panda-app` does.
pub const APP: &[&str] = &[
    "settings",
    "new-note",
    "new-tab",
    "open",
    "open-folder",
    "close-tab",
    "close-window",
    "save",
    "save-as",
    "show-drafts",
    "zoom-in",
    "zoom-out",
    "actual-size",
    "help",
    "install-command",
];

/// macOS's own items: Tauri's ready ones, Open Recent, and the Window
/// menu's four tab items, which are AppKit's own actions of a window
/// (`selectPreviousTab:`, `selectNextTab:`, `moveTabToNewWindow:`,
/// `mergeAllWindows:`) and need a title.
pub const SYSTEM: &[&str] = &[
    "about",
    "services",
    "hide",
    "hide_others",
    "show_all",
    "quit",
    "open_recent",
    "undo",
    "redo",
    "cut",
    "copy",
    "paste",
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

/// The tab items of [`SYSTEM`], which carry their own title.
pub const TITLED_SYSTEM: &[&str] = &["previous_tab", "next_tab", "move_tab", "merge_windows"];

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

/// The menu bar, from the table.
pub fn menus() -> &'static [Menu] {
    static MENUS: LazyLock<Vec<Menu>> =
        LazyLock::new(|| read(TABLE).expect("ui/src/menus.json (its tests say what is wrong)"));
    &MENUS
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

/// Reads a table: what is wrong with it, if anything.
fn read(text: &str) -> Result<Vec<Menu>, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let menus = value
        .get("menus")
        .and_then(Value::as_array)
        .ok_or("no \"menus\" list")?;
    menus
        .iter()
        .map(|m| {
            let title = string(m, "title")?.ok_or("a menu with no title")?;
            let items = m
                .get("items")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{title}: no items"))?;
            Ok(Menu {
                items: read_items(&title, items)?,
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

fn read_items(menu: &str, items: &[Value]) -> Result<Vec<Item>, String> {
    items.iter().map(|v| read_item(menu, v)).collect()
}

fn read_item(menu: &str, v: &Value) -> Result<Item, String> {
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
    let key = match string(v, "key")? {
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
    if let Some(name) = string(v, "system")? {
        allowed(&["system", "title", "key"])?;
        if !SYSTEM.contains(&name.as_str()) {
            return Err(format!("{menu}: no system item {name}"));
        }
        if TITLED_SYSTEM.contains(&name.as_str()) != title.is_some() {
            return Err(format!("{menu}: {name}'s title"));
        }
        return Ok(Item::System { name, title, key });
    }
    if let Some(name) = string(v, "app")? {
        allowed(&["app", "title", "key", "hidden"])?;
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
        allowed(&["command", "title", "key"])?;
        return Ok(Item::Command {
            name,
            title: titled(title)?,
            key,
        });
    }
    if let Some(title) = string(v, "submenu")? {
        allowed(&["submenu", "items"])?;
        let items = v
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| format!("{menu}: {title}: no items"))?;
        return Ok(Item::Submenu {
            items: read_items(&title, items)?,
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
  "math": { "font": "tex" }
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
        let menus = menus();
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
        // about forty of the page's commands
        assert!((30..=50).contains(&commands.len()), "{}", commands.len());
    }

    #[test]
    fn every_item_is_one_the_application_knows_with_macs_wording() {
        let mut keys = HashSet::new();
        for menu in menus() {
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
                    Item::Command { title, key, .. } => (title.as_str(), key.as_ref()),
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
        let window = menus().iter().find(|m| m.title == "Window").unwrap();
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
        for menu in menus() {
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
            read(&format!(
                r#"{{"menus": [{{"title": "M", "items": {items}}}]}}"#
            ))
        };
        assert!(bad(r#"["-"]"#).is_ok());
        assert!(bad(r#"[{"system": "nothing"}]"#).is_err());
        assert!(bad(r#"[{"system": "next_tab"}]"#).is_err());
        assert!(bad(r#"[{"system": "undo", "title": "Undo"}]"#).is_err());
        assert!(bad(r#"[{"app": "format-disk", "title": "Format"}]"#).is_err());
        assert!(bad(r#"[{"app": "save"}]"#).is_err());
        assert!(bad(r#"[{"command": "format.strong"}]"#).is_err());
        assert!(
            bad(r#"[{"command": "format.strong", "title": "Strong", "key": "hyper-b"}]"#).is_err()
        );
        assert!(bad(r#"[{"command": "format.strong", "title": "Strong", "extra": 1}]"#).is_err());
        assert!(bad(r#"["--"]"#).is_err());
        assert!(bad(r#"[{"submenu": "S"}]"#).is_err());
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

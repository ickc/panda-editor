//! What the page remembers (DESIGN.md, "What the page remembers"): a few
//! values of the page's state (whether the files show, whether the
//! preview does, the right sidebar's panel, the view's switches (the
//! spelling's among them), the last
//! note), kept by the core in the
//! data folder of this device, never in the library. Two files: the
//! device's (`DATA/memory.json`, for every library served from that data
//! folder) and the library's (`DATA/ID/memory.json`, the values that are
//! the library's own: the last note, the open tabs).
//!
//! The page is not trusted with arbitrary writes: only the keys below are
//! kept, each value checked against its key, so that what the files can
//! hold is bounded (a few kilobytes). Every write replaces its file
//! atomically (`save::write_atomic`); the device's file is read again
//! before each write, since the servers of other libraries (the macOS
//! application keeps one per folder) write it too. A file that is bad JSON,
//! too large, or holds a key or a value not allowed loses only what is
//! wrong: these are conveniences, and nothing here may stop the server.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::save;

/// The file's name, in the data folder and in the library's folder there.
pub const MEMORY_FILE: &str = "memory.json";

/// A memory file larger than this is not read (its keys and values
/// cannot add up to it: `bounded`).
const FILE_MAX: u64 = 256 << 10;

/// The longest value: a note's path.
const VALUE_MAX: usize = 4096;

/// Whose a value is: the device's (every library), or this library's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Device,
    Library,
}

/// What a key's value may be.
#[derive(Clone, Copy, Debug)]
enum Kind {
    /// One of these words.
    OneOf(&'static [&'static str]),
    /// A panel's name (1 to 32 lower-case ASCII letters) or `closed`: the
    /// right sidebar's panels are the page's, and one added later needs no
    /// change here.
    Panel,
    /// A note's path, or empty: at most `VALUE_MAX` bytes, no control
    /// character. Only stored: the page opens it through `open`, which
    /// confines it as every path.
    Path,
    /// A Jupyter server's address (power mode): `http://` or `https://`,
    /// at most 2048 bytes, nothing that is not printable ASCII, and no
    /// user, query or fragment (`@`, `?`, `#`), so that no token pasted
    /// with it is ever kept.
    Address,
    /// A library's open tabs (DESIGN, "Tabs inside one page", a relaunch):
    /// `{"paths":[...],"current":"...","temporary":"..."}`, the paths in
    /// their order (each a path as [`Kind::Path`], not empty, once, at most
    /// `TABS_MAX` of them), the one shown and the temporary one (each one
    /// of them, or empty), and nothing else; at most `TABS_BYTES` in all.
    /// An empty list is the person's: every tab was closed.
    Tabs,
    /// The folded headings of a library's open notes (Contents):
    /// `{"path":["key",...],...}`, each path as in [`Kind::Tabs`], at most
    /// `TABS_MAX` of them, its keys the page's own strings (only stored),
    /// at most `FOLDS_BYTES` in all.
    Folds,
    /// A list of paths, a JSON array: each as in [`Kind::Tabs`], once, at
    /// most `RECENT_MAX` of them, at most `RECENT_BYTES` in all.
    Recent,
}

/// The most files opened last remembered (the start screen's).
pub const RECENT_MAX: usize = 6;

/// The longest list of them, in bytes of its JSON.
const RECENT_BYTES: usize = 8 << 10;

/// The most tabs remembered (DESIGN, "Tabs inside one page", the
/// measurement: a fresh page restoring them, each opened behind the one
/// shown).
pub const TABS_MAX: usize = 100;

/// The longest list of tabs, in bytes of its JSON: room for `TABS_MAX`
/// paths of 300 bytes. The page leaves out the tabs after the bound.
pub const TABS_BYTES: usize = 32 << 10;

/// Whether `value` is a list of tabs ([`Kind::Tabs`]).
fn tabs_ok(value: &str) -> bool {
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Tabs {
        paths: Vec<String>,
        current: String,
        temporary: String,
    }
    if value.len() > TABS_BYTES {
        return false;
    }
    let Ok(t) = serde_json::from_str::<Tabs>(value) else {
        return false;
    };
    let mut seen = std::collections::HashSet::new();
    t.paths.len() <= TABS_MAX
        && t.paths
            .iter()
            .all(|p| path_ok(p) && seen.insert(p.as_str()))
        && [&t.current, &t.temporary]
            .iter()
            .all(|p| p.is_empty() || seen.contains(p.as_str()))
}

/// The longest value of the folded headings, in bytes of its JSON (the
/// page leaves out the notes folded longest ago: `folds.ts`).
pub const FOLDS_BYTES: usize = 32 << 10;

/// Whether `value` is the folded headings of notes ([`Kind::Folds`]).
fn folds_ok(value: &str) -> bool {
    value.len() <= FOLDS_BYTES
        && serde_json::from_str::<BTreeMap<String, Vec<String>>>(value)
            .is_ok_and(|notes| notes.len() <= TABS_MAX && notes.keys().all(|p| path_ok(p)))
}

/// Whether `p` is a path a list may hold.
fn path_ok(p: &str) -> bool {
    !p.is_empty() && p.len() <= VALUE_MAX && !p.chars().any(char::is_control)
}

/// Whether `value` is a list of files opened last ([`Kind::Recent`]).
fn recent_ok(value: &str) -> bool {
    if value.len() > RECENT_BYTES {
        return false;
    }
    let Ok(paths) = serde_json::from_str::<Vec<String>>(value) else {
        return false;
    };
    let mut seen = std::collections::HashSet::new();
    paths.len() <= RECENT_MAX && paths.iter().all(|p| path_ok(p) && seen.insert(p.as_str()))
}

/// The keys kept, whose each is, and what each value may be.
const KEYS: &[(&str, Scope, Kind)] = &[
    // the files (the left side) shown on a wide screen
    ("left", Scope::Device, Kind::OneOf(&["shown", "hidden"])),
    // the preview's pane shown or hidden on a wide window (2026-11-28)
    ("preview", Scope::Device, Kind::OneOf(&["shown", "hidden"])),
    // the right sidebar's panel, or `closed` (2026-11-28)
    ("panel", Scope::Device, Kind::Panel),
    // before 2026-11-28, the one right side's panel (the preview among
    // them) or `closed`: still read, and sent as `preview` and `panel`
    // (`values`); a page of now never writes it
    ("right", Scope::Device, Kind::Panel),
    // markup hidden away from the cursor
    ("markup", Scope::Device, Kind::OneOf(&["hidden", "shown"])),
    // reading follows writing
    ("follow", Scope::Device, Kind::OneOf(&["on", "off"])),
    // whitespace shown in the text view (2026-12-01)
    (
        "whitespace",
        Scope::Device,
        Kind::OneOf(&["shown", "hidden"]),
    ),
    // the system's spelling checker in a note's text (2026-12-01)
    ("spelling", Scope::Device, Kind::OneOf(&["on", "off"])),
    // the event record (record.ts)
    ("record", Scope::Device, Kind::OneOf(&["on", "off"])),
    // the note open last in this library
    ("last", Scope::Library, Kind::Path),
    // the files opened last in this library (2026-12-23)
    ("recent", Scope::Library, Kind::Recent),
    // this library's open tabs, for a fresh page (2026-12-01)
    ("tabs", Scope::Library, Kind::Tabs),
    // the Site view chosen in place of the preview, for this library's
    // notes in a para site (2026-12-10)
    ("site", Scope::Library, Kind::OneOf(&["on", "off"])),
    // Contents' folded headings of this library's open notes
    ("folds", Scope::Library, Kind::Folds),
    // the Jupyter server last connected to (power mode; never its token)
    ("jupyter", Scope::Device, Kind::Address),
];

/// Whose the value of `key` is; `None` when it is no key.
pub fn scope(key: &str) -> Option<Scope> {
    KEYS.iter().find(|(k, _, _)| *k == key).map(|(_, s, _)| *s)
}

/// Whether `value` may be kept under `key`, and whose it is; or why not,
/// in a sentence.
pub fn check(key: &str, value: &str) -> Result<Scope, String> {
    let Some((_, scope, kind)) = KEYS.iter().find(|(k, _, _)| *k == key) else {
        return Err(format!("{key:?} is not a value the page may remember"));
    };
    let ok = match kind {
        Kind::OneOf(words) => words.contains(&value),
        Kind::Panel => {
            value == "closed"
                || (!value.is_empty()
                    && value.len() <= 32
                    && value.bytes().all(|b| b.is_ascii_lowercase()))
        }
        Kind::Path => value.len() <= VALUE_MAX && !value.chars().any(char::is_control),
        Kind::Address => {
            value.len() <= 2048
                && (value.starts_with("http://") || value.starts_with("https://"))
                && value
                    .bytes()
                    .all(|b| b.is_ascii_graphic() && !matches!(b, b'@' | b'?' | b'#'))
        }
        Kind::Tabs => tabs_ok(value),
        Kind::Recent => recent_ok(value),
        Kind::Folds => folds_ok(value),
    };
    if ok {
        Ok(*scope)
    } else {
        Err(format!("{value:?} is not a value of {key:?}"))
    }
}

/// What a device remembered of the one right side before 2026-11-28 (a
/// panel's name, the preview among them, or `closed`) as the preview's
/// switch and the right sidebar's panel: the preview shown with the
/// sidebar closed; the history (any other panel) as the sidebar's panel,
/// the preview shown; `closed`, both closed.
fn from_right(right: &str) -> (&'static str, String) {
    match right {
        "closed" => ("hidden", "closed".into()),
        "preview" => ("shown", "closed".into()),
        panel => ("shown", panel.into()),
    }
}

/// The values a file holds that [`check`] allows under `scope`; bad JSON,
/// a file too large or missing, is none.
fn read(path: &Path, scope: Scope) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Ok(f) = fs::File::open(path) else {
        return out;
    };
    let mut bytes = Vec::new();
    if f.take(FILE_MAX + 1).read_to_end(&mut bytes).is_err() || bytes.len() as u64 > FILE_MAX {
        return out;
    }
    let Ok(serde_json::Value::Object(map)) = serde_json::from_slice(&bytes) else {
        return out;
    };
    for (k, v) in map {
        if let serde_json::Value::String(v) = v
            && check(&k, &v) == Ok(scope)
        {
            out.insert(k, v);
        }
    }
    out
}

fn write(path: &Path, values: &BTreeMap<String, String>) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(values).map_err(io::Error::other)?;
    // (the first thing kept there, where the library is another computer's)
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    save::write_atomic(path, &bytes)
}

/// The page's remembered values: the device's file and the library's, or,
/// where there is no data folder, this run's memory only.
#[derive(Debug, Default)]
pub struct Memory {
    device_file: Option<PathBuf>,
    library_file: Option<PathBuf>,
    device: BTreeMap<String, String>,
    library: BTreeMap<String, String>,
}

impl Memory {
    /// Reads the files: `data` is the data folder (the device's file is
    /// in it), `library_dir` this library's folder there. Either may be
    /// `None` (no data folder could be used): its values are then kept
    /// for this run only.
    pub fn open(data: Option<&Path>, library_dir: Option<&Path>) -> Memory {
        let device_file = data.map(|d| d.join(MEMORY_FILE));
        let library_file = library_dir.map(|d| d.join(MEMORY_FILE));
        Memory {
            device: device_file
                .as_deref()
                .map(|f| read(f, Scope::Device))
                .unwrap_or_default(),
            library: library_file
                .as_deref()
                .map(|f| read(f, Scope::Library))
                .unwrap_or_default(),
            device_file,
            library_file,
        }
    }

    /// Every value remembered, the device's and the library's, for `hello`.
    /// The device's file is read again first: another library's server may
    /// have written it since.
    pub fn values(&mut self) -> BTreeMap<String, String> {
        if let Some(f) = &self.device_file {
            self.device = read(f, Scope::Device);
        }
        let mut all = self.device.clone();
        all.extend(self.library.iter().map(|(k, v)| (k.clone(), v.clone())));
        if let Some(right) = all.remove("right") {
            let (preview, panel) = from_right(&right);
            all.entry("preview".into())
                .or_insert_with(|| preview.into());
            all.entry("panel".into()).or_insert(panel);
        }
        all
    }

    /// Keeps `value` under `key` ([`check`]), and writes its file. A
    /// value refused is `InvalidInput` with the sentence; a write that
    /// failed keeps the value for this run and says why.
    pub fn remember(&mut self, key: &str, value: &str) -> io::Result<()> {
        let scope =
            check(key, value).map_err(|m| io::Error::new(io::ErrorKind::InvalidInput, m))?;
        let (values, file) = match scope {
            Scope::Device => {
                // (another library's server may have written it since)
                if let Some(f) = &self.device_file {
                    self.device = read(f, Scope::Device);
                }
                (&mut self.device, &self.device_file)
            }
            Scope::Library => (&mut self.library, &self.library_file),
        };
        if values.get(key).map(String::as_str) == Some(value) {
            return Ok(());
        }
        values.insert(key.to_string(), value.to_string());
        match file {
            Some(f) => write(f, values),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_jupyter_address_but_never_a_token() {
        assert_eq!(check("jupyter", "http://127.0.0.1:8888"), Ok(Scope::Device));
        assert_eq!(
            check("jupyter", "https://box.tail1.ts.net/jh/"),
            Ok(Scope::Device)
        );
        for bad in [
            "http://127.0.0.1:8888/lab?token=abc",
            "http://u:p@host",
            "http://host/#x",
            "ftp://host",
            "http://host/a b",
            "javascript:alert(1)",
        ] {
            assert!(check("jupyter", bad).is_err(), "{bad}");
        }
        assert!(check("jupyter", &format!("http://{}", "a".repeat(2048))).is_err());
    }

    #[test]
    fn folded_headings_checked_and_bounded() {
        for ok in ["{}", r#"{"a/b.md":["0 [\"A\"]"]}"#] {
            assert_eq!(check("folds", ok), Ok(Scope::Library), "{ok}");
        }
        for bad in [
            "",
            "[]",
            r#"{"":[]}"#,
            r#"{"a\nb":[]}"#,
            r#"{"a.md":[1]}"#,
            r#"{"a.md":"x"}"#,
        ] {
            assert!(check("folds", bad).is_err(), "{bad}");
        }
        let long = format!(r#"{{"a.md":["{}"]}}"#, "x".repeat(FOLDS_BYTES));
        assert!(check("folds", &long).is_err());
        let many: BTreeMap<String, Vec<String>> = (0..=TABS_MAX)
            .map(|i| (format!("{i}.md"), Vec::new()))
            .collect();
        assert!(check("folds", &serde_json::to_string(&many).unwrap()).is_err());
    }

    fn tabs(paths: &[&str], current: &str, temporary: &str) -> String {
        serde_json::json!({"paths": paths, "current": current, "temporary": temporary}).to_string()
    }

    #[test]
    fn a_librarys_tabs_checked_and_bounded() {
        for ok in [
            tabs(&["a.md", "b/c.md"], "b/c.md", "a.md"),
            tabs(&["a.md"], "a.md", ""),
            tabs(&["a.md"], "", ""),
            // every tab closed
            tabs(&[], "", ""),
        ] {
            assert_eq!(check("tabs", &ok), Ok(Scope::Library), "{ok}");
        }
        let many: Vec<String> = (0..TABS_MAX).map(|i| format!("n/{i}.md")).collect();
        let many: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(check("tabs", &tabs(&many, "n/0.md", "")).is_ok());
        let more: Vec<String> = (0..=TABS_MAX).map(|i| format!("n/{i}.md")).collect();
        let more: Vec<&str> = more.iter().map(String::as_str).collect();
        let long = "a".repeat(VALUE_MAX + 1);
        let wide = "a".repeat(VALUE_MAX);
        let wides: Vec<String> = (0..TABS_BYTES / VALUE_MAX + 1)
            .map(|i| format!("{i}{}", &wide[1..]))
            .collect();
        let wides: Vec<&str> = wides.iter().map(String::as_str).collect();
        for bad in [
            tabs(&more, "", ""),
            tabs(&[&long], "", ""),
            tabs(&wides, "", ""),
            tabs(&["a.md", "a.md"], "", ""),
            tabs(&[""], "", ""),
            tabs(&["a\nb.md"], "", ""),
            tabs(&["a.md"], "b.md", ""),
            tabs(&["a.md"], "a.md", "b.md"),
            r#"{"paths":["a.md"],"current":"a.md"}"#.into(),
            r#"{"paths":["a.md"],"current":"","temporary":"","library":"x"}"#.into(),
            r#"{"paths":"a.md","current":"","temporary":""}"#.into(),
            r#"["a.md"]"#.into(),
            "a.md".into(),
            String::new(),
        ] {
            assert!(check("tabs", &bad).is_err(), "{bad}");
        }
        // the library's, beside `last`
        let data = tempfile::tempdir().unwrap();
        let library_dir = data.path().join("abc");
        fs::create_dir(&library_dir).unwrap();
        let mut m = Memory::open(Some(data.path()), Some(&library_dir));
        let list = tabs(&["a.md", "b.md"], "b.md", "b.md");
        m.remember("tabs", &list).unwrap();
        assert_eq!(
            Memory::open(Some(data.path()), Some(&library_dir)).values()["tabs"],
            list
        );
        assert!(
            !fs::read_to_string(data.path().join(MEMORY_FILE))
                .unwrap_or_default()
                .contains("a.md")
        );
        // a file holding the longest list of the longest paths is still read
        let fat: Vec<String> = (0..TABS_BYTES / (2 * VALUE_MAX + 3))
            .map(|i| format!("{i}{}", "\"".repeat(VALUE_MAX - 4)))
            .collect();
        let fat: Vec<&str> = fat.iter().map(String::as_str).collect();
        let fat = tabs(&fat, "", "");
        assert!(fat.len() <= TABS_BYTES, "{}", fat.len());
        m.remember("tabs", &fat).unwrap();
        m.remember("last", &"\"".repeat(VALUE_MAX)).unwrap();
        assert_eq!(
            Memory::open(Some(data.path()), Some(&library_dir)).values()["tabs"],
            fat
        );
    }

    #[test]
    fn only_the_keys_and_values_allowed() {
        assert_eq!(check("left", "hidden"), Ok(Scope::Device));
        assert_eq!(check("right", "preview"), Ok(Scope::Device));
        assert_eq!(check("right", "outline"), Ok(Scope::Device));
        assert_eq!(check("right", "closed"), Ok(Scope::Device));
        assert_eq!(check("preview", "hidden"), Ok(Scope::Device));
        assert_eq!(check("panel", "contents"), Ok(Scope::Device));
        assert_eq!(check("panel", "closed"), Ok(Scope::Device));
        assert_eq!(check("last", "a/b.md"), Ok(Scope::Library));
        assert_eq!(check("last", ""), Ok(Scope::Library));
        assert_eq!(check("recent", r#"["a/b.md","c.csv"]"#), Ok(Scope::Library));
        assert_eq!(check("recent", "[]"), Ok(Scope::Library));
        assert_eq!(check("site", "on"), Ok(Scope::Library));
        assert!(check("site", "yes").is_err());
        assert_eq!(check("whitespace", "shown"), Ok(Scope::Device));
        assert_eq!(check("whitespace", "hidden"), Ok(Scope::Device));
        assert_eq!(check("spelling", "off"), Ok(Scope::Device));
        assert_eq!(check("spelling", "on"), Ok(Scope::Device));
        for (k, v) in [
            ("spelling", "shown"),
            ("left", "maybe"),
            ("right", ""),
            ("right", "Preview"),
            ("right", "a-b"),
            ("right", &"x".repeat(33)),
            ("preview", "closed"),
            ("panel", "Contents"),
            ("markup", "on"),
            ("whitespace", "on"),
            ("last", "a\nb.md"),
            ("recent", ""),
            ("recent", r#"["a.md","a.md"]"#),
            ("recent", r#"[""]"#),
            ("recent", r#"["a\nb.md"]"#),
            ("recent", r#"["1","2","3","4","5","6","7"]"#),
            ("last", &"a".repeat(VALUE_MAX + 1)),
            ("theme", "ink"),
            ("", ""),
        ] {
            assert!(check(k, v).is_err(), "{k:?} {v:?}");
        }
    }

    #[test]
    fn kept_across_runs_in_two_files() {
        let data = tempfile::tempdir().unwrap();
        let library_dir = data.path().join("abc");
        fs::create_dir(&library_dir).unwrap();
        let mut m = Memory::open(Some(data.path()), Some(&library_dir));
        assert!(m.values().is_empty());
        m.remember("left", "hidden").unwrap();
        m.remember("panel", "closed").unwrap();
        m.remember("last", "notes/a.md").unwrap();
        let mut again = Memory::open(Some(data.path()), Some(&library_dir));
        let v = again.values();
        assert_eq!(v["left"], "hidden");
        assert_eq!(v["panel"], "closed");
        assert_eq!(v["last"], "notes/a.md");
        // the library's value in the library's file, the rest in the device's
        let device = fs::read_to_string(data.path().join(MEMORY_FILE)).unwrap();
        assert!(device.contains("left") && !device.contains("notes/a.md"));
        let own = fs::read_to_string(library_dir.join(MEMORY_FILE)).unwrap();
        assert!(own.contains("notes/a.md") && !own.contains("left"));
        // another library of the same data folder shares the device's
        let other = data.path().join("def");
        fs::create_dir(&other).unwrap();
        let v = Memory::open(Some(data.path()), Some(&other)).values();
        assert_eq!(v.get("left").map(String::as_str), Some("hidden"));
        assert_eq!(v.get("last"), None);
    }

    #[test]
    fn the_one_right_side_of_before_maps_over() {
        let data = tempfile::tempdir().unwrap();
        let file = data.path().join(MEMORY_FILE);
        for (right, preview, panel) in [
            ("preview", "shown", "closed"),
            ("history", "shown", "history"),
            ("closed", "hidden", "closed"),
        ] {
            fs::write(&file, format!(r#"{{"left":"hidden","right":"{right}"}}"#)).unwrap();
            let v = Memory::open(Some(data.path()), None).values();
            assert_eq!(
                v.get("preview").map(String::as_str),
                Some(preview),
                "{right}"
            );
            assert_eq!(v.get("panel").map(String::as_str), Some(panel), "{right}");
            assert_eq!(v.get("right"), None);
            assert_eq!(v["left"], "hidden");
        }
        // what was remembered since wins over the old value
        let mut m = Memory::open(Some(data.path()), None);
        m.remember("panel", "contents").unwrap();
        let v = m.values();
        assert_eq!(v["panel"], "contents");
        assert_eq!(v["preview"], "hidden");
        m.remember("preview", "shown").unwrap();
        assert_eq!(m.values()["preview"], "shown");
    }

    #[test]
    fn refused_values_are_not_written() {
        let data = tempfile::tempdir().unwrap();
        let mut m = Memory::open(Some(data.path()), None);
        let e = m.remember("theme", "ink").unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
        assert!(m.remember("left", "<script>").is_err());
        assert!(!data.path().join(MEMORY_FILE).exists());
        assert!(m.values().is_empty());
    }

    #[test]
    fn two_servers_of_one_device_keep_each_others_values() {
        let data = tempfile::tempdir().unwrap();
        let mut a = Memory::open(Some(data.path()), None);
        let mut b = Memory::open(Some(data.path()), None);
        a.remember("left", "hidden").unwrap();
        b.remember("markup", "shown").unwrap();
        let v = Memory::open(Some(data.path()), None).values();
        assert_eq!(v["left"], "hidden");
        assert_eq!(v["markup"], "shown");
        // and each sees the other's at its next hello
        assert_eq!(a.values()["markup"], "shown");
    }

    #[test]
    fn a_bad_file_loses_only_what_is_wrong() {
        let data = tempfile::tempdir().unwrap();
        let file = data.path().join(MEMORY_FILE);
        fs::write(
            &file,
            r#"{"left":"hidden","theme":"ink","markup":7,"right":"BAD","last":"x.md"}"#,
        )
        .unwrap();
        // (`last` is the library's: not read from the device's file)
        let v = Memory::open(Some(data.path()), None).values();
        assert_eq!(v.len(), 1, "{v:?}");
        assert_eq!(v["left"], "hidden");
        fs::write(&file, "not json").unwrap();
        assert!(Memory::open(Some(data.path()), None).values().is_empty());
        // too large: not read at all
        let big = format!(
            r#"{{"left":"hidden","pad":"{}"}}"#,
            "x".repeat(FILE_MAX as usize)
        );
        fs::write(&file, big).unwrap();
        assert!(Memory::open(Some(data.path()), None).values().is_empty());
        // and a write replaces it with what is allowed
        let mut m = Memory::open(Some(data.path()), None);
        m.remember("follow", "off").unwrap();
        let v = Memory::open(Some(data.path()), None).values();
        assert_eq!(v.len(), 1);
        assert_eq!(v["follow"], "off");
    }

    #[test]
    fn without_a_data_folder_kept_for_the_run() {
        let mut m = Memory::open(None, None);
        m.remember("left", "hidden").unwrap();
        m.remember("last", "a.md").unwrap();
        let v = m.values();
        assert_eq!((v["left"].as_str(), v["last"].as_str()), ("hidden", "a.md"));
    }

    #[test]
    fn bounded() {
        // every key at its longest value: together far under what
        // a file may be to be read
        let longest = KEYS
            .iter()
            .map(|(k, _, kind)| {
                k.len()
                    + match kind {
                        Kind::OneOf(w) => w.iter().map(|w| w.len()).max().unwrap_or(0),
                        Kind::Panel => 32,
                        Kind::Path => VALUE_MAX * 6, // escaped as \uXXXX at worst
                        Kind::Address => 2048 * 2,   // `"` and `\\` escaped
                        // (no control character in it: `"` and `\\`
                        // escaped at worst)
                        Kind::Tabs => TABS_BYTES * 2,
                        Kind::Recent => RECENT_BYTES * 2,
                        Kind::Folds => FOLDS_BYTES * 2,
                    }
            })
            .sum::<usize>();
        assert!((longest as u64) < FILE_MAX, "{longest}");
    }
}

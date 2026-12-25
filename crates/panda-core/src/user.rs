//! The person's settings: `settings.json` in their configuration folder for
//! Panda (DESIGN, "The person's settings file"). Not the library's
//! `.panda/library.toml` (`settings.rs`), which travels with a library: this
//! one is the person's, the same for every library they open.
//!
//! A plain file they edit, read by the core. Two things in it can also be
//! chosen in the page, the text's size and light or dark ([`Look`]):
//! those keys alone are written, the rest left as the person wrote it
//! ([`with_look`]).
//! Strict JSON, version 0 of its schema, every key optional:
//!
//! ```json
//! {
//!   "write": { "ground": "auto", "font": "", "size": 16, "ligatures": false },
//!   "read": { "ground": "auto", "font": "", "size": 17, "ligatures": true },
//!   "code": { "font": "", "ligatures": false },
//!   "math": { "font": "tex" },
//!   "indent": 4,
//!   "paste": "markdown",
//!   "format_on_save": "off",
//!   "git": { "name": "Your Name", "email": "you@example.com" }
//! }
//! ```
//!
//! Nothing in it ever stops anything: bad JSON, an unknown key or a value
//! out of range each gives one plain sentence, and the last good values
//! (or the defaults) stay in force.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The file's name in the configuration folder.
pub const FILE_NAME: &str = "settings.json";

/// The sizes a side's text may take, in pixels.
pub const SIZES: std::ops::RangeInclusive<u64> = 12..=32;

/// The longest font list accepted, in characters.
pub const FONT_MAX: usize = 200;

/// Which ground a side is drawn on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ground {
    /// Side by side, writing on ink and reading on paper; one
    /// pane at a time, both follow the system's light or dark.
    Auto,
    /// The system's light or dark, everywhere.
    System,
    Ink,
    Paper,
}

impl Ground {
    const NAMES: [(&'static str, Ground); 4] = [
        ("auto", Ground::Auto),
        ("system", Ground::System),
        ("ink", Ground::Ink),
        ("paper", Ground::Paper),
    ];
}

/// One side's look: writing (the editor, the files, the bars) or reading
/// (the preview).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Side {
    pub ground: Ground,
    /// A CSS font-family list; empty for Panda's own.
    pub font: String,
    /// Pixels.
    pub size: u32,
    /// Whether the font's ligatures are drawn (`=>` as one glyph): off
    /// for writing, as VS Code's default, so each character typed is
    /// drawn as itself; on for reading.
    pub ligatures: bool,
}

/// The font of what is fixed-width and not the person's writing: code in
/// the preview, files of code, the text view, code spans and blocks in the
/// editor.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Code {
    /// A CSS font-family list; empty for Panda's own.
    pub font: String,
    /// Whether the font's ligatures are drawn: off by default (VS Code's).
    pub ligatures: bool,
}

/// The formulas' font: one of MathJax 4's own that Panda carries
/// ([`MATH_FONTS`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Math {
    pub font: String,
}

/// The formulas' fonts Panda carries: MathJax 4's TeX font (Panda's
/// default), then every other font of MathJax 4 by its short name
/// (`@mathjax/mathjax-NAME-font`): Asana Math, TeX Gyre Bonum Math, TeX Gyre
/// DejaVu Math, Fira Math, Latin Modern Math, New Computer Modern Math (the
/// default of MathJax 4 itself), TeX Gyre Pagella Math, TeX Gyre Schola
/// Math, STIX Two Math, TeX Gyre Termes Math. `scripts/math-fonts.mjs
/// --check` fails when the page's fonts are not these.
pub const MATH_FONTS: [&str; 11] = [
    "tex", "asana", "bonum", "dejavu", "fira", "modern", "newcm", "pagella", "schola", "stix2",
    "termes",
];

/// The fonts named as a sentence says them: `"a", "b" or "c"`.
fn font_names() -> String {
    let quoted: Vec<String> = MATH_FONTS.iter().map(|f| format!("\"{f}\"")).collect();
    match quoted.split_last() {
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    }
}

impl Default for Math {
    fn default() -> Self {
        Math {
            font: MATH_FONTS[0].to_string(),
        }
    }
}

/// The longest name, and the longest address, of [`GitPerson`], in
/// characters (git sets none; a commit's header line stays readable).
pub const GIT_PERSON_MAX: usize = 200;

/// Who commits where git's configuration, as Panda can read it, names no
/// one (the Mac application's sandbox
/// hides `~/.gitconfig`, and iOS has none): `"git": {"name": ...,
/// "email": ...}`, both or neither. Git's own always wins. The person's,
/// never a library's or a page's: not sent to the page (`serde(skip)` in
/// [`UserSettings`]), never written to a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitPerson {
    pub name: String,
    pub email: String,
}

/// A library of another computer, over SSH (`panda open ssh://…`). Read
/// where the person sits, never by the other computer, nor sent to a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Remote {
    /// Whether Panda is fetched to that computer where it is missing.
    pub install: bool,
}

impl Default for Remote {
    fn default() -> Self {
        Remote { install: true }
    }
}

/// The spaces a level of indentation may be.
pub const INDENT_SPACES: std::ops::RangeInclusive<u64> = 1..=8;

/// A level of indentation: what Tab, Shift-Tab and
/// the other commands that indent move a line or a list item by, in notes
/// and in files of text. Written as a number of spaces, or `"tab"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "IndentWritten", into = "IndentWritten")]
pub enum Indent {
    Spaces(u8),
    Tab,
}

impl Default for Indent {
    /// Four spaces.
    fn default() -> Self {
        Indent::Spaces(4)
    }
}

/// [`Indent`] as JSON has it: a number, or the word.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum IndentWritten {
    Spaces(u64),
    Word(String),
}

impl From<Indent> for IndentWritten {
    fn from(i: Indent) -> Self {
        match i {
            Indent::Spaces(n) => IndentWritten::Spaces(n.into()),
            Indent::Tab => IndentWritten::Word("tab".into()),
        }
    }
}

impl TryFrom<IndentWritten> for Indent {
    type Error = String;
    fn try_from(w: IndentWritten) -> Result<Self, String> {
        match w {
            IndentWritten::Spaces(n) if INDENT_SPACES.contains(&n) => Ok(Indent::Spaces(n as u8)),
            IndentWritten::Word(w) if w == "tab" => Ok(Indent::Tab),
            _ => Err("a number of spaces from 1 to 8, or \"tab\"".into()),
        }
    }
}

/// What a paste of formatted text (HTML: a web page's selection, a
/// document's) writes in a note: Markdown, or its
/// plain text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Paste {
    /// Its formatting as Markdown.
    #[default]
    Markdown,
    /// Its plain text, as every paste was before.
    Plain,
}

/// A switch written as a word, Zed's way (`format_on_save`: "on" or
/// "off").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnOff {
    On,
    #[default]
    Off,
}

impl OnOff {
    pub fn is_on(self) -> bool {
        self == OnOff::On
    }
}

/// The settings in force.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSettings {
    pub write: Side,
    pub read: Side,
    pub code: Code,
    pub math: Math,
    pub indent: Indent,
    pub paste: Paste,
    /// Whether Save (Cmd-S) formats the note (DESIGN, "Formatting"): off
    /// by default; a library's `.panda/library.toml` may say otherwise
    /// for itself.
    pub format_on_save: OnOff,
    /// Not in the page's settings: only a commit needs it, on the server.
    #[serde(skip)]
    pub git: Option<GitPerson>,
    #[serde(skip)]
    pub remote: Remote,
}

impl Default for UserSettings {
    fn default() -> Self {
        UserSettings {
            write: Side {
                ground: Ground::Auto,
                font: String::new(),
                size: 16,
                ligatures: false,
            },
            read: Side {
                ground: Ground::Auto,
                font: String::new(),
                size: 17,
                ligatures: true,
            },
            code: Code::default(),
            math: Math::default(),
            indent: Indent::default(),
            paste: Paste::default(),
            format_on_save: OnOff::Off,
            git: None,
            remote: Remote::default(),
        }
    }
}

/// What reading the file gave: the settings in force, and a sentence for
/// each thing in it that was not used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub settings: UserSettings,
    pub notes: Vec<String>,
}

/// The configuration folder's file: `$XDG_CONFIG_HOME/panda` or
/// `~/.config/panda` on Linux and other Unix systems, `~/Library/Application
/// Support/panda` on macOS and iOS, `%APPDATA%\panda` on Windows (the
/// roaming one: a person's settings may follow them). `None` when the
/// platform's variables do not say.
pub fn default_path() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
    };
    let base = if cfg!(windows) {
        var("APPDATA")?
    } else if cfg!(any(target_os = "macos", target_os = "ios")) {
        // (iOS: HOME is the application's container, as in macOS's sandbox)
        var("HOME")?.join("Library/Application Support")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))?
    };
    Some(base.join("panda").join(FILE_NAME))
}

/// Reads the file at `path`. A file that is not there is the defaults,
/// with nothing to say (it is never made); one that cannot be read keeps
/// `last`, with a sentence.
pub fn read(path: &Path, last: &UserSettings) -> Loaded {
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut loaded = match std::str::from_utf8(&bytes) {
                Ok(text) => parse(text, last),
                Err(_) => Loaded {
                    settings: last.clone(),
                    notes: vec!["it is not UTF-8 text, so nothing in it was used".into()],
                },
            };
            for n in &mut loaded.notes {
                *n = format!("{}: {n}", path.display());
            }
            loaded
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded {
            settings: UserSettings::default(),
            notes: Vec::new(),
        },
        Err(e) => Loaded {
            settings: last.clone(),
            notes: vec![format!(
                "{}: it cannot be read ({e}), so the settings stay as they were",
                path.display()
            )],
        },
    }
}

/// What the page may change in the file: nothing else of it is ever a
/// page's word.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Look {
    /// Both sides on this ground.
    Ground(Ground),
    /// Both sides' text larger or smaller by a pixel.
    Larger,
    Smaller,
}

/// The file's text with `look` chosen, `now` being the settings in force:
/// the values of the keys it changes replaced where they stand, or the keys
/// put first in their side when they are not there; every other byte kept.
/// Why not, in a sentence, when the text is not a settings file's.
pub fn with_look(text: &str, look: Look, now: &UserSettings) -> Result<String, String> {
    let mut text = text.to_string();
    for (name, side) in [("write", &now.write), ("read", &now.read)] {
        let (key, value) = match look {
            Look::Ground(g) => ("ground", serde_json::to_string(&g).expect("a word")),
            Look::Larger | Look::Smaller => {
                let by = if look == Look::Larger { 1 } else { -1 };
                let size =
                    (i64::from(side.size) + by).clamp(*SIZES.start() as i64, *SIZES.end() as i64);
                ("size", size.to_string())
            }
        };
        text = with_key(&text, name, key, &value)?;
    }
    Ok(text)
}

/// `text` with `value` (JSON) under `key` of the object `name` at its top.
fn with_key(text: &str, name: &str, key: &str, value: &str) -> Result<String, String> {
    type Object<'a> = std::collections::HashMap<String, &'a serde_json::value::RawValue>;
    let object = |t| serde_json::from_str::<Object>(t);
    /// `more` as the first member of the object that begins at `at`.
    fn first(text: &str, at: usize, more: &str, empty: bool) -> String {
        let inside = at + 1;
        let rest = &text[inside..];
        let space = &rest[..rest.len() - rest.trim_start().len()];
        let after = match (empty, space.is_empty()) {
            (true, true) => String::new(),
            (true, false) => space.to_string(),
            (false, true) => ", ".into(),
            (false, false) => format!(",{space}"),
        };
        let kept = if empty {
            &rest[space.len()..]
        } else {
            rest.trim_start()
        };
        format!("{}{space}{more}{after}{kept}", &text[..inside])
    }
    // (a value's place: the parser lends it from the text itself)
    let place = |part: &str| part.as_ptr() as usize - text.as_ptr() as usize;
    let top = object(text)
        .map_err(|e| format!("it is not JSON as it stands ({e}): put it right first"))?;
    let Some(side) = top.get(name).map(|v| v.get()) else {
        let at = text.len() - text.trim_start().len();
        let more = format!("\"{name}\": {{ \"{key}\": {value} }}");
        return Ok(first(text, at, &more, top.is_empty()));
    };
    let members =
        object(side).map_err(|_| format!("its {name:?} is not an object: put it right first"))?;
    Ok(match members.get(key).map(|v| v.get()) {
        Some(old) => {
            let at = place(old);
            format!("{}{value}{}", &text[..at], &text[at + old.len()..])
        }
        None => first(
            text,
            place(side),
            &format!("\"{key}\": {value}"),
            members.is_empty(),
        ),
    })
}

/// Reads the file's text. A key that is not there takes its default; a key
/// whose value is refused keeps its value in `last`; bad JSON keeps `last`
/// whole.
pub fn parse(text: &str, last: &UserSettings) -> Loaded {
    let mut notes = Vec::new();
    let top = match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(m)) => m,
        Ok(_) => {
            notes.push(
                "it must be a JSON object ({\"write\": {...}, \"read\": {...}}), so nothing in it \
                 was used"
                    .into(),
            );
            return Loaded {
                settings: last.clone(),
                notes,
            };
        }
        Err(e) => {
            notes.push(format!(
                "it is not valid JSON ({e}), so the settings stay as they were"
            ));
            return Loaded {
                settings: last.clone(),
                notes,
            };
        }
    };
    let defaults = UserSettings::default();
    let mut settings = defaults.clone();
    for (key, value) in &top {
        match key.as_str() {
            "write" => {
                settings.write = side("write", value, &defaults.write, &last.write, &mut notes)
            }
            "read" => settings.read = side("read", value, &defaults.read, &last.read, &mut notes),
            "code" => settings.code = code(value, &last.code, &mut notes),
            "math" => settings.math = math(value, &last.math, &mut notes),
            "indent" => settings.indent = indent(value, last.indent, &mut notes),
            "paste" => settings.paste = paste(value, last.paste, &mut notes),
            "format_on_save" => {
                settings.format_on_save = on_off(key, value, last.format_on_save, &mut notes)
            }
            "git" => settings.git = git(value, &mut notes),
            "remote" => settings.remote = remote(value, last.remote, &mut notes),
            _ => notes.push(format!(
                "the key \"{key}\" is not known (the keys are \"write\", \"read\", \"code\", \
                 \"math\", \"indent\", \"paste\", \"format_on_save\", \"git\" and \
                 \"remote\"), so it was left out"
            )),
        }
    }
    Loaded { settings, notes }
}

fn side(name: &str, value: &Value, default: &Side, last: &Side, notes: &mut Vec<String>) -> Side {
    let Value::Object(m) = value else {
        notes.push(format!(
            "\"{name}\" must be an object such as {{\"ground\": \"auto\"}}, so it stays as it was"
        ));
        return last.clone();
    };
    let mut out = default.clone();
    for (key, v) in m {
        match key.as_str() {
            "ground" => out.ground = ground(name, v, last.ground, notes),
            "font" => out.font = font(name, v, &last.font, notes),
            "size" => out.size = size(name, v, last.size, notes),
            "ligatures" => out.ligatures = flag(name, key, v, last.ligatures, notes),
            _ => notes.push(format!(
                "the key \"{name}.{key}\" is not known (the keys are \"ground\", \"font\", \
                 \"size\" and \"ligatures\"), so it was left out"
            )),
        }
    }
    out
}

/// The only key of `code` and of `math`, `font`, from the object `value`
/// (`None` with a sentence when it is not one, or has another key).
fn only_font<'a>(
    name: &str,
    value: &'a Value,
    example: &str,
    notes: &mut Vec<String>,
) -> Option<Option<&'a Value>> {
    let Value::Object(m) = value else {
        notes.push(format!(
            "\"{name}\" must be an object such as {example}, so it stays as it was"
        ));
        return None;
    };
    for key in m.keys().filter(|k| *k != "font") {
        notes.push(format!(
            "the key \"{name}.{key}\" is not known (the key is \"font\"), so it was left out"
        ));
    }
    Some(m.get("font"))
}

fn code(value: &Value, last: &Code, notes: &mut Vec<String>) -> Code {
    let Value::Object(m) = value else {
        notes.push(
            "\"code\" must be an object such as {\"font\": \"Menlo\"}, so it stays as it was"
                .to_string(),
        );
        return last.clone();
    };
    let mut out = Code::default();
    for (key, v) in m {
        match key.as_str() {
            "font" => out.font = font("code", v, &last.font, notes),
            "ligatures" => out.ligatures = flag("code", key, v, last.ligatures, notes),
            _ => notes.push(format!(
                "the key \"code.{key}\" is not known (the keys are \"font\" and \"ligatures\"), \
                 so it was left out"
            )),
        }
    }
    out
}

/// `true` or `false` for `name.key`; else a sentence and `last`.
fn flag(name: &str, key: &str, v: &Value, last: bool, notes: &mut Vec<String>) -> bool {
    match v {
        Value::Bool(b) => *b,
        _ => {
            notes.push(format!(
                "\"{name}.{key}\" is {v}; it takes true or false, so it stays {last}"
            ));
            last
        }
    }
}

fn math(value: &Value, last: &Math, notes: &mut Vec<String>) -> Math {
    match only_font("math", value, "{\"font\": \"tex\"}", notes) {
        None => last.clone(),
        Some(None) => Math::default(),
        Some(Some(v)) => match v.as_str().filter(|s| MATH_FONTS.contains(s)) {
            Some(s) => Math {
                font: s.to_string(),
            },
            None => {
                notes.push(format!(
                    "\"math.font\" is {v}; it takes one of the fonts Panda carries, {}, so it \
                     stays \"{}\"",
                    font_names(),
                    last.font
                ));
                last.clone()
            }
        },
    }
}

/// `git`: a name and an address as git takes them for a commit (not
/// empty, no `<`, `>` or line break, at most [`GIT_PERSON_MAX`]
/// characters), both there; anything else is none, said once.
fn git(value: &Value, notes: &mut Vec<String>) -> Option<GitPerson> {
    const EXAMPLE: &str = "{\"name\": \"Your Name\", \"email\": \"you@example.com\"}";
    let Value::Object(m) = value else {
        notes.push(format!(
            "\"git\" must be an object such as {EXAMPLE}, so no name is used for commits"
        ));
        return None;
    };
    for key in m.keys().filter(|k| *k != "name" && *k != "email") {
        notes.push(format!(
            "the key \"git.{key}\" is not known (the keys are \"name\" and \"email\"), so it \
             was left out"
        ));
    }
    let one = |key: &str, notes: &mut Vec<String>| -> Option<String> {
        let Some(v) = m.get(key) else {
            notes.push(format!(
                "\"git.{key}\" is missing: a commit needs both \"git.name\" and \"git.email\", \
                 so neither is used"
            ));
            return None;
        };
        let text = v.as_str().map(str::trim).unwrap_or_default();
        let fits = !text.is_empty()
            && text.chars().count() <= GIT_PERSON_MAX
            && !text.contains(['<', '>', '\n', '\r', '\0']);
        if !fits {
            notes.push(format!(
                "\"git.{key}\" is refused: it takes text git accepts for a commit (not empty, no \
                 <, > or line break, at most {GIT_PERSON_MAX} characters), so no name is used for \
                 commits"
            ));
            return None;
        }
        Some(text.to_string())
    };
    let (name, email) = (one("name", notes), one("email", notes));
    Some(GitPerson {
        name: name?,
        email: email?,
    })
}

fn remote(value: &Value, last: Remote, notes: &mut Vec<String>) -> Remote {
    let Value::Object(m) = value else {
        notes.push(
            "\"remote\" must be an object such as {\"install\": true}, so it stays as it was"
                .to_string(),
        );
        return last;
    };
    let mut out = Remote::default();
    for (key, v) in m {
        match key.as_str() {
            "install" => out.install = flag("remote", key, v, last.install, notes),
            _ => notes.push(format!(
                "the key \"remote.{key}\" is not known (the key is \"install\"), so it was \
                 left out"
            )),
        }
    }
    out
}

fn indent(v: &Value, last: Indent, notes: &mut Vec<String>) -> Indent {
    match serde_json::from_value::<Indent>(v.clone()) {
        Ok(i) => i,
        Err(_) => {
            notes.push(format!(
                "\"indent\" is {v}; it takes a number of spaces from {} to {}, or \"tab\", so it \
                 stays {}",
                INDENT_SPACES.start(),
                INDENT_SPACES.end(),
                serde_json::to_string(&last).unwrap_or_default()
            ));
            last
        }
    }
}

fn paste(v: &Value, last: Paste, notes: &mut Vec<String>) -> Paste {
    serde_json::from_value::<Paste>(v.clone()).unwrap_or_else(|_| {
        notes.push(format!(
            "\"paste\" is {v}; it takes \"markdown\" or \"plain\", so it stays {}",
            serde_json::to_string(&last).unwrap_or_default()
        ));
        last
    })
}

fn on_off(name: &str, v: &Value, last: OnOff, notes: &mut Vec<String>) -> OnOff {
    serde_json::from_value::<OnOff>(v.clone()).unwrap_or_else(|_| {
        notes.push(format!(
            "\"{name}\" is {v}; it takes \"on\" or \"off\", so it stays {}",
            serde_json::to_string(&last).unwrap_or_default()
        ));
        last
    })
}

fn ground(name: &str, v: &Value, last: Ground, notes: &mut Vec<String>) -> Ground {
    let found = v
        .as_str()
        .and_then(|s| Ground::NAMES.iter().find(|(n, _)| *n == s))
        .map(|(_, g)| *g);
    found.unwrap_or_else(|| {
        notes.push(format!(
            "\"{name}.ground\" is {v}; it takes \"auto\", \"system\", \"ink\" or \"paper\", so it \
             stays \"{}\"",
            Ground::NAMES
                .iter()
                .find(|(_, g)| *g == last)
                .map_or("auto", |(n, _)| n)
        ));
        last
    })
}

fn font(name: &str, v: &Value, last: &str, notes: &mut Vec<String>) -> String {
    let allowed =
        |c: char| c.is_alphanumeric() || matches!(c, ' ' | ',' | '"' | '\'' | '-' | '_' | '.');
    match v.as_str() {
        Some(s) if s.chars().count() <= FONT_MAX && s.chars().all(allowed) => s.to_string(),
        _ => {
            notes.push(format!(
                "\"{name}.font\" is refused: it takes a CSS font list (\"\" for Panda’s own) of at \
                 most {FONT_MAX} letters, digits, spaces, commas, quotes, hyphens, underscores \
                 and periods, so it stays {}",
                if last.is_empty() {
                    "Panda’s own".to_string()
                } else {
                    format!("{last:?}")
                }
            ));
            last.to_string()
        }
    }
}

fn size(name: &str, v: &Value, last: u32, notes: &mut Vec<String>) -> u32 {
    match v.as_u64() {
        Some(n) if SIZES.contains(&n) => n as u32,
        _ => {
            notes.push(format!(
                "\"{name}.size\" is {v}; it takes a whole number of pixels from {} to {}, so it \
                 stays {last}",
                SIZES.start(),
                SIZES.end()
            ));
            last
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> UserSettings {
        let l = parse(text, &UserSettings::default());
        assert!(l.notes.is_empty(), "{:?}", l.notes);
        l.settings
    }

    #[test]
    fn the_example_is_the_defaults() {
        let text = r#"{
          "write": { "ground": "auto", "font": "", "size": 16 },
          "read": { "ground": "auto", "font": "", "size": 17 }
        }"#;
        assert_eq!(ok(text), UserSettings::default());
        assert_eq!(ok("{}"), UserSettings::default());
    }

    #[test]
    fn values_are_read() {
        let s = ok(
            r#"{"write": {"ground": "paper", "font": "\"Iosevka Term\", monospace", "size": 18},
                "read": {"ground": "ink", "size": 20}}"#,
        );
        assert_eq!(s.write.ground, Ground::Paper);
        assert_eq!(s.write.font, "\"Iosevka Term\", monospace");
        assert_eq!(s.write.size, 18);
        assert_eq!(s.read.ground, Ground::Ink);
        assert_eq!(s.read.font, "");
        assert_eq!(s.read.size, 20);
        assert_eq!(
            ok(r#"{"read": {"ground": "system"}}"#).read.ground,
            Ground::System
        );
        // letters beyond ASCII are letters
        assert_eq!(
            ok(r#"{"read": {"font": "Noto Serif CJK 日本"}}"#).read.font,
            "Noto Serif CJK 日本"
        );
    }

    #[test]
    fn a_key_left_out_takes_its_default_again() {
        let mut last = UserSettings::default();
        last.write.size = 20;
        let l = parse("{}", &last);
        assert_eq!(l.settings.write.size, 16);
    }

    #[test]
    fn a_bad_value_keeps_the_last_good_one_and_says_so() {
        let mut last = UserSettings::default();
        last.write.size = 20;
        last.read.font = "Georgia".into();
        last.read.ground = Ground::Paper;
        let l = parse(
            r#"{"write": {"size": 40, "ground": "ink"}, "read": {"font": "x; color: red", "ground": "dark"}}"#,
            &last,
        );
        assert_eq!(l.settings.write.size, 20);
        assert_eq!(l.settings.write.ground, Ground::Ink);
        assert_eq!(l.settings.read.font, "Georgia");
        assert_eq!(l.settings.read.ground, Ground::Paper);
        assert_eq!(l.notes.len(), 3, "{:?}", l.notes);
        assert!(
            l.notes
                .iter()
                .any(|n| n.contains("\"write.size\" is 40") && n.contains("12 to 32"))
        );
        assert!(l.notes.iter().any(|n| n.contains("\"read.font\"")));
        assert!(
            l.notes
                .iter()
                .any(|n| n.contains("\"read.ground\" is \"dark\""))
        );
        for bad in [r#"11"#, r#"33"#, r#"16.5"#, r#""16""#, r#"-1"#, r#"null"#] {
            let l = parse(&format!(r#"{{"write": {{"size": {bad}}}}}"#), &last);
            assert_eq!(l.settings.write.size, 20, "{bad}");
            assert_eq!(l.notes.len(), 1, "{bad}");
        }
        let long = "a".repeat(FONT_MAX + 1);
        let l = parse(&format!(r#"{{"read": {{"font": "{long}"}}}}"#), &last);
        assert_eq!(l.settings.read.font, "Georgia");
        let fine = "a".repeat(FONT_MAX);
        assert_eq!(
            parse(&format!(r#"{{"read": {{"font": "{fine}"}}}}"#), &last)
                .settings
                .read
                .font,
            fine
        );
        for bad in ["a;b", "url(x)", "a\\\\b", "a{b}", "a/b", "a:b"] {
            let l = parse(&format!(r#"{{"read": {{"font": "{bad}"}}}}"#), &last);
            assert_eq!(l.settings.read.font, "Georgia", "{bad}");
        }
    }

    #[test]
    fn unknown_keys_are_named_and_left_out() {
        let l = parse(
            r#"{"theme": "x", "write": {"colour": 1, "size": 14}}"#,
            &UserSettings::default(),
        );
        assert_eq!(l.settings.write.size, 14);
        assert_eq!(l.notes.len(), 2);
        assert!(l.notes[0].contains("\"theme\""));
        assert!(l.notes[1].contains("\"write.colour\""));
        let l = parse(r#"{"write": 3}"#, &UserSettings::default());
        assert_eq!(l.settings, UserSettings::default());
        assert_eq!(l.notes.len(), 1);
    }

    #[test]
    fn a_name_for_commits() {
        let person = |name: &str, email: &str| {
            Some(GitPerson {
                name: name.into(),
                email: email.into(),
            })
        };
        assert_eq!(UserSettings::default().git, None);
        assert_eq!(
            ok(r#"{"git": {"name": "Ada Lovelace", "email": "ada@example.com"}}"#).git,
            person("Ada Lovelace", "ada@example.com")
        );
        // (trimmed, as git trims)
        assert_eq!(
            ok(r#"{"git": {"name": "  Ada ", "email": " ada@example.com\t"}}"#).git,
            person("Ada", "ada@example.com")
        );
        // never in what the page gets
        let json = serde_json::to_string(&ok(
            r#"{"git": {"name": "Ada", "email": "ada@example.com"}}"#,
        ))
        .unwrap();
        assert!(!json.contains("Ada") && !json.contains("git"), "{json}");
        // one missing, one refused, not an object: none, said
        let long = "a".repeat(GIT_PERSON_MAX + 1);
        for bad in [
            r#"{"git": {"name": "Ada"}}"#.to_string(),
            r#"{"git": {"email": "ada@example.com"}}"#.to_string(),
            r#"{"git": {"name": "", "email": "ada@example.com"}}"#.to_string(),
            r#"{"git": {"name": "   ", "email": "ada@example.com"}}"#.to_string(),
            r#"{"git": {"name": "Ada <x>", "email": "ada@example.com"}}"#.to_string(),
            r#"{"git": {"name": "Ada", "email": "<ada@example.com>"}}"#.to_string(),
            r#"{"git": {"name": "Ada\nB", "email": "ada@example.com"}}"#.to_string(),
            r#"{"git": {"name": 7, "email": "ada@example.com"}}"#.to_string(),
            format!(r#"{{"git": {{"name": "{long}", "email": "ada@example.com"}}}}"#),
            r#"{"git": "Ada <ada@example.com>"}"#.to_string(),
        ] {
            let last = UserSettings {
                git: person("Last", "last@example.com"),
                ..UserSettings::default()
            };
            let l = parse(&bad, &last);
            assert_eq!(l.settings.git, None, "{bad}");
            assert_eq!(l.notes.len(), 1, "{bad}: {:?}", l.notes);
            assert!(l.notes[0].contains("\"git"), "{:?}", l.notes);
        }
        // an unknown key is said; the two still used
        let l = parse(
            r#"{"git": {"name": "Ada", "email": "ada@example.com", "signingkey": "x"}}"#,
            &UserSettings::default(),
        );
        assert_eq!(l.settings.git, person("Ada", "ada@example.com"));
        assert_eq!(l.notes.len(), 1);
    }

    #[test]
    fn bad_json_keeps_the_last_settings_whole() {
        let mut last = UserSettings::default();
        last.read.ground = Ground::Ink;
        // strict JSON: no comments, no trailing commas
        for bad in ["{", "// c\n{}", r#"{"write": {"size": 16,}}"#, "[]", ""] {
            let l = parse(bad, &last);
            assert_eq!(l.settings, last, "{bad}");
            assert_eq!(l.notes.len(), 1, "{bad}");
        }
    }

    #[test]
    fn the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let mut last = UserSettings::default();
        last.write.size = 30;
        // not there: the defaults, nothing said, nothing made
        assert_eq!(
            read(&path, &last),
            Loaded {
                settings: UserSettings::default(),
                notes: vec![]
            }
        );
        assert!(!path.exists());
        std::fs::write(&path, r#"{"write": {"size": 13}}"#).unwrap();
        assert_eq!(read(&path, &last).settings.write.size, 13);
        // a sentence names the file
        std::fs::write(&path, "{").unwrap();
        let l = read(&path, &last);
        assert_eq!(l.settings, last);
        assert!(l.notes[0].starts_with(&path.display().to_string()));
        std::fs::write(&path, b"{\"write\": \"\xff\"}").unwrap();
        assert_eq!(read(&path, &last).settings, last);
        // a folder where the file would be cannot be read
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let l = read(&path, &last);
        assert_eq!(l.settings, last);
        assert_eq!(l.notes.len(), 1);
    }

    #[test]
    fn the_code_font_and_the_math_font() {
        let s = ok(
            r#"{"code": {"font": "\"JetBrainsMono Nerd Font\", monospace"}, "math": {"font": "schola"}}"#,
        );
        assert_eq!(s.code.font, "\"JetBrainsMono Nerd Font\", monospace");
        assert_eq!(s.math.font, "schola");
        assert_eq!(ok(r#"{"math": {"font": "tex"}}"#).math.font, "tex");
        assert_eq!(ok(r#"{"code": {}, "math": {}}"#), UserSettings::default());
        // the same check as the sides' fonts; an unknown math font names the
        // ones Panda carries; each keeps its last good value
        let mut last = UserSettings::default();
        last.code.font = "Menlo".into();
        last.math.font = "schola".into();
        let l = parse(
            r#"{"code": {"font": "a;b{}"}, "math": {"font": "cm"}}"#,
            &last,
        );
        assert_eq!(l.settings.code.font, "Menlo");
        assert_eq!(l.settings.math.font, "schola");
        assert_eq!(l.notes.len(), 2, "{:?}", l.notes);
        assert!(
            l.notes[0].contains("\"code.font\" is refused"),
            "{}",
            l.notes[0]
        );
        assert!(
            l.notes[1].contains("Panda carries, \"tex\", \"asana\", \"bonum\", \"dejavu\", \"fira\", \"modern\", \"newcm\", \"pagella\", \"schola\", \"stix2\" or \"termes\", so it stays \"schola\""),
            "{}",
            l.notes[1]
        );
        // each of the eleven is taken as it is written, and only so
        for font in MATH_FONTS {
            let s = ok(&format!(r#"{{"math": {{"font": "{font}"}}}}"#));
            assert_eq!(s.math.font, font);
        }
        for font in ["Fira", "fira ", "mathjax-fira", "stix", "newcm-font", ""] {
            let l = parse(&format!(r#"{{"math": {{"font": "{font}"}}}}"#), &last);
            assert_eq!(l.settings.math.font, "schola", "{font:?}");
            assert_eq!(l.notes.len(), 1, "{font:?}: {:?}", l.notes);
        }
        // not an object, another key
        let l = parse(
            r#"{"code": "Menlo", "math": {"font": "tex", "size": 3}}"#,
            &last,
        );
        assert_eq!(l.settings.code.font, "Menlo");
        assert_eq!(l.notes.len(), 2, "{:?}", l.notes);
        assert!(l.notes[1].contains("\"math.size\""), "{}", l.notes[1]);
    }

    #[test]
    fn the_folder_is_the_platforms() {
        if let Some(p) = default_path() {
            assert!(p.is_absolute());
            assert!(p.ends_with("panda/settings.json"));
        }
    }

    #[test]
    fn a_level_of_indentation() {
        assert_eq!(UserSettings::default().indent, Indent::Spaces(4));
        assert_eq!(ok(r#"{"indent": 2}"#).indent, Indent::Spaces(2));
        assert_eq!(ok(r#"{"indent": 8}"#).indent, Indent::Spaces(8));
        assert_eq!(ok(r#"{"indent": "tab"}"#).indent, Indent::Tab);
        let last = UserSettings {
            indent: Indent::Tab,
            ..UserSettings::default()
        };
        for bad in [
            r#"0"#,
            r#"9"#,
            r#"-1"#,
            r#"2.5"#,
            r#""tabs""#,
            r#""4""#,
            r#"true"#,
            r#"null"#,
        ] {
            let l = parse(&format!(r#"{{"indent": {bad}}}"#), &last);
            assert_eq!(l.settings.indent, Indent::Tab, "{bad}");
            assert_eq!(l.notes.len(), 1, "{bad}");
            assert!(l.notes[0].contains("stays \"tab\""), "{:?}", l.notes);
        }
        assert_eq!(serde_json::to_string(&Indent::Tab).unwrap(), r#""tab""#);
        assert_eq!(
            serde_json::from_str::<Indent>("3").unwrap(),
            Indent::Spaces(3)
        );
    }

    #[test]
    fn ligatures_on_and_off() {
        let s = ok(r#"{"write": {"ligatures": true}, "code": {"ligatures": true}}"#);
        assert!(s.write.ligatures && s.code.ligatures && s.read.ligatures);
        let s = ok(r#"{"read": {"ligatures": false}}"#);
        assert!(!s.write.ligatures && !s.code.ligatures && !s.read.ligatures);
        let mut last = UserSettings::default();
        last.code.ligatures = true;
        let l = parse(r#"{"code": {"ligatures": "yes"}}"#, &last);
        assert!(l.settings.code.ligatures);
        assert_eq!(l.notes.len(), 1, "{:?}", l.notes);
        assert!(l.notes[0].contains("takes true or false"), "{}", l.notes[0]);
    }

    #[test]
    fn written_as_the_protocol_sends_it() {
        assert_eq!(
            serde_json::to_string(&UserSettings::default()).unwrap(),
            r#"{"write":{"ground":"auto","font":"","size":16,"ligatures":false},"read":{"ground":"auto","font":"","size":17,"ligatures":true},"code":{"font":"","ligatures":false},"math":{"font":"tex"},"indent":4,"paste":"markdown","format_on_save":"off"}"#
        );
    }

    #[test]
    fn what_a_paste_writes() {
        assert_eq!(UserSettings::default().paste, Paste::Markdown);
        assert_eq!(ok(r#"{"paste": "plain"}"#).paste, Paste::Plain);
        assert_eq!(ok(r#"{"paste": "markdown"}"#).paste, Paste::Markdown);
        let last = UserSettings {
            paste: Paste::Plain,
            ..UserSettings::default()
        };
        for bad in [r#""html""#, r#"false"#, r#""Plain""#, r#"null"#] {
            let l = parse(&format!(r#"{{"paste": {bad}}}"#), &last);
            assert_eq!(l.settings.paste, Paste::Plain, "{bad}");
            assert_eq!(l.notes.len(), 1, "{bad}");
            assert!(l.notes[0].contains("stays \"plain\""), "{:?}", l.notes);
        }
    }

    #[test]
    fn format_on_save_is_a_word() {
        assert_eq!(UserSettings::default().format_on_save, OnOff::Off);
        assert_eq!(ok(r#"{"format_on_save": "on"}"#).format_on_save, OnOff::On);
        assert_eq!(
            ok(r#"{"format_on_save": "off"}"#).format_on_save,
            OnOff::Off
        );
        let last = UserSettings {
            format_on_save: OnOff::On,
            ..UserSettings::default()
        };
        for bad in [r#"true"#, r#""On""#, r#""always""#, r#"null"#] {
            let l = parse(&format!(r#"{{"format_on_save": {bad}}}"#), &last);
            assert_eq!(l.settings.format_on_save, OnOff::On, "{bad}");
            assert_eq!(l.notes.len(), 1, "{bad}");
            assert!(l.notes[0].contains("stays \"on\""), "{:?}", l.notes);
        }
    }

    /// The look chosen in the page: its keys alone change, wherever they
    /// stand; every other byte is the person's.
    #[test]
    fn a_look_changes_its_keys_alone() {
        let now = UserSettings::default();
        let set = |t: &str, l| with_look(t, l, &parse(t, &now).settings).unwrap();
        // in place, on lines or on one, the spacing and the rest kept
        let text = "{\n  \"indent\": 2,\n  \"write\": {\"font\":\"A, B\",\"size\" : 20 },\n  \"mine\": [1,  2],\n  \"read\": {\n    \"ground\": \"ink\"\n  }\n}\n";
        let larger = set(text, Look::Larger);
        assert_eq!(
            larger,
            "{\n  \"indent\": 2,\n  \"write\": {\"font\":\"A, B\",\"size\" : 21 },\n  \"mine\": [1,  2],\n  \"read\": {\n    \"size\": 18,\n    \"ground\": \"ink\"\n  }\n}\n"
        );
        let paper = set(&larger, Look::Ground(Ground::Paper));
        assert_eq!(
            paper,
            "{\n  \"indent\": 2,\n  \"write\": {\"ground\": \"paper\", \"font\":\"A, B\",\"size\" : 21 },\n  \"mine\": [1,  2],\n  \"read\": {\n    \"size\": 18,\n    \"ground\": \"paper\"\n  }\n}\n"
        );
        // sides not there, empty, at the bounds, a key written twice (the
        // last holds, as it is read)
        for text in [
            "{}",
            "{ }",
            "{\n}\n",
            " {\"indent\":2}",
            r#"{"write":{},"read":{ }}"#,
            r#"{"write":{"size":12,"size":31},"read":{"size":32}}"#,
            r#"{"write":{"size":"no"},"read":{"size":12}}"#,
        ] {
            for look in [Look::Larger, Look::Smaller, Look::Ground(Ground::System)] {
                let before = parse(text, &now).settings;
                let after = parse(&with_look(text, look, &before).unwrap(), &now);
                let mut want = before.clone();
                for side in [&mut want.write, &mut want.read] {
                    match look {
                        Look::Larger => side.size = (side.size + 1).min(32),
                        Look::Smaller => side.size = (side.size - 1).max(12),
                        Look::Ground(g) => side.ground = g,
                    }
                }
                assert_eq!(after.settings, want, "{text} {look:?}");
                assert!(
                    after.notes.len() <= parse(text, &now).notes.len(),
                    "{:?}",
                    after.notes
                );
            }
        }
        // not a settings file's text: said, nothing guessed
        for text in ["", "[1]", "{\"write\": 3}", "{\"write\": {}", "// no\n{}"] {
            assert!(with_look(text, Look::Larger, &now).is_err(), "{text}");
        }
    }
}

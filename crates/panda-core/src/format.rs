//! Format Document (DESIGN, "Formatting"): a note formatted by pandablack
//! (panblack's `.panblack.yaml` and guarantee, on pandadown), a TaskPaper
//! outline by pandadown's TaskPaper formatter.
//!
//! As a table's and an outline's operations, formatting is worked out on
//! the text of a version and answered as edits (UTF-16 places, as
//! everywhere in the protocol), which the page applies as one transaction
//! of its own: the document is not changed by the request.
//!
//! **Which style.** The profile of the `.panblack.yaml` nearest the file,
//! looked for from the file's folder up to the library's root (never above
//! it, never outside it), stopping at a folder that holds `.git` as the
//! command does; with none, pandablack's recommended profile for the
//! library's format (`wrap: preserve`, `columns: 72`, `check: [source,
//! html]`). **A library's configuration is hostile input**: it and its
//! `defaults:` files are read through [`library::confine`] (no `..`, no
//! absolute path, every name listed exactly, nothing that leads out by a
//! symbolic link), a `defaults:` file only inside the configuration's own
//! folder, each at most [`CONFIG_MAX`] bytes; a profile's `hooks` are
//! never run (the library has no way to run them: nothing here starts a
//! program).

use std::io;
use std::path::Path;

use pandablack::{Config, ConfigError, ErrorKind, Outcome, Profile};
use pandadown::Extensions;
use serde::{Deserialize, Serialize};

use crate::kind::Kind;
use crate::library::{self, Library, PathError};
use crate::outline;

/// The configuration's name, as panblack's.
pub const CONFIG: &str = ".panblack.yaml";

/// The largest configuration (or `defaults:` file) read, in bytes: a
/// configuration is a few lines; anything near this is not one.
pub const CONFIG_MAX: u64 = 1 << 20;

/// An edit of the text: UTF-16 places `from..to` replaced by `insert`
/// (the outline's shape).
pub type Edit = outline::Edit;

/// What Format Document gave: the edits (in the text's order, apart; none
/// when the text is formatted already), the version of the text they were
/// worked out on, and a sentence for the person when there is one to say
/// (the profile reads the note otherwise than the library does).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub version: u64,
    pub edits: Vec<Edit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
}

/// Why a note was not formatted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The formatted text would read differently (the guard): the sentence
    /// names the line. Formatting can act here; it did not this time.
    Rejected(String),
    /// Format Document cannot act on this file (no formatter for its kind,
    /// a configuration it cannot honour or read, no profile for the file):
    /// the sentence says why. The command is greyed for the file.
    Cannot(String),
}

/// The style a note is formatted in, and where it comes from.
#[derive(Clone, Debug)]
pub struct Style {
    pub profile: Profile,
    /// The configuration's path from the library's root; `None`: the
    /// recommended profile (no configuration).
    pub config: Option<String>,
    /// The profile reads the note otherwise than the library does (the
    /// profile is followed: it is what a project's CI checks).
    pub other_reading: bool,
}

/// The library as formatting reads it.
pub struct Context<'a> {
    pub library: &'a Library,
    /// The library's reading format (`.panda/library.toml`'s `format`, as
    /// pandadown names it), and its extensions.
    pub format: &'a str,
    pub extensions: Extensions,
}

/// Whether Format Document can act on the file `rel` of `kind`: `None` if
/// it can, else why not, in words (what greys the command).
pub fn cannot(cx: &Context<'_>, rel: &str, kind: Kind) -> Option<String> {
    match kind {
        Kind::TaskPaper => None,
        Kind::Markdown => style(cx, rel).err(),
        _ => Some(no_formatter(kind)),
    }
}

fn no_formatter(kind: Kind) -> String {
    let what = match kind {
        Kind::Notebook => "a notebook",
        Kind::Csv => "a CSV file",
        _ => "a file of code or plain text",
    };
    format!("Panda has no formatter for {what}.")
}

/// Formats the text of `rel` (a document of `kind`, at `version`).
pub fn format(
    cx: &Context<'_>,
    rel: &str,
    kind: Kind,
    text: &str,
    version: u64,
) -> Result<Answer, Refused> {
    match kind {
        Kind::TaskPaper => {
            let request = outline::Request {
                op: outline::Op::Format,
                at: [0, 0],
                today: None,
            };
            let a = outline::answer(text, &request).map_err(|r| Refused::Cannot(r.0))?;
            Ok(Answer {
                version,
                edits: a.edits,
                notice: None,
            })
        }
        Kind::Markdown => {
            let style = style(cx, rel).map_err(Refused::Cannot)?;
            let notice = style.other_reading.then(|| {
                format!(
                    "Formatted as {} reads this note ({}), which is not how the library reads it ({}).",
                    style.config.as_deref().unwrap_or(CONFIG),
                    style.profile.from,
                    cx.format
                )
            });
            let edits = format_with(text, &style.profile)?;
            Ok(Answer {
                version,
                edits,
                notice,
            })
        }
        _ => Err(Refused::Cannot(no_formatter(kind))),
    }
}

/// The edits that format `text` with `profile` (UTF-16 places).
pub fn format_with(text: &str, profile: &Profile) -> Result<Vec<Edit>, Refused> {
    match pandablack::format(text, profile) {
        Outcome::Unchanged => Ok(Vec::new()),
        Outcome::Formatted { edits, .. } => Ok(utf16(text, &edits)),
        Outcome::Rejected(r) => Err(Refused::Rejected(format!(
            "Not formatted: this note would read differently after formatting (line {}).",
            r.line
        ))),
    }
}

/// pandablack's edits (bytes, in order, apart) in UTF-16 places.
fn utf16(text: &str, edits: &[pandablack::Edit]) -> Vec<Edit> {
    let mut out = Vec::with_capacity(edits.len());
    let (mut byte, mut unit) = (0usize, 0u32);
    let mut at = |b: usize| {
        if b > byte {
            unit += u32::try_from(text[byte..b].encode_utf16().count()).unwrap_or(u32::MAX);
            byte = b;
        }
        unit
    };
    for e in edits {
        let from = at(e.range.start);
        let to = at(e.range.end);
        out.push(Edit {
            from,
            to,
            insert: e.text.clone(),
        });
    }
    out
}

/// The style of the note `rel`: its configuration's profile, or the
/// recommended one; or why it cannot be formatted, in words.
pub fn style(cx: &Context<'_>, rel: &str) -> Result<Style, String> {
    match find_config(cx.library, rel) {
        Found::None => {
            let profile = Profile::recommended(cx.format)
                .or_else(|_| Profile::recommended(crate::render::DEFAULT_FORMAT))
                .map_err(|e| not_formatted(&e))?;
            Ok(Style {
                profile,
                config: None,
                other_reading: false,
            })
        }
        Found::Refused(why) => Err(why),
        Found::At(dir) => {
            let config_rel = join(&dir, CONFIG);
            let text = read_text(cx.library, &config_rel)
                .map_err(|e| format!("Not formatted: {config_rel} cannot be read ({e})."))?;
            let mut defaults = |p: &str| read_defaults(cx.library, &dir, p);
            let config =
                Config::parse(&text, &config_rel, &mut defaults).map_err(|e| not_formatted(&e))?;
            let inside = rel.strip_prefix(&dir).map(|r| r.trim_start_matches('/'));
            let inside = if dir.is_empty() { Some(rel) } else { inside };
            let Some(inside) = inside else {
                return Err(format!("Not formatted: {config_rel} is not this note’s."));
            };
            let profile = match config.profile_for(inside) {
                Ok(Some(p)) => p.clone(),
                Ok(None) => {
                    return Err(format!(
                        "Not formatted: no profile of {config_rel} covers this note."
                    ));
                }
                Err(overlap) => return Err(format!("Not formatted: {config_rel}: {overlap}.")),
            };
            let other_reading = profile.reader != cx.extensions;
            Ok(Style {
                profile,
                config: Some(config_rel),
                other_reading,
            })
        }
    }
}

/// A configuration's refusal, for the person: its first line, and
/// panblack named when the message sends the person there.
fn not_formatted(e: &ConfigError) -> String {
    let mut lines = e.message().lines().map(str::trim);
    let first = lines.next().unwrap_or("").trim_end_matches('.');
    let to_panblack = e.kind == ErrorKind::Refused && e.message().contains("with panblack");
    if to_panblack {
        format!("Not formatted: {first}. Run panblack on it.")
    } else {
        format!("Not formatted: {first}.")
    }
}

enum Found {
    /// No configuration from the file's folder up to the root.
    None,
    /// The folder (from the root, `""` the root) whose configuration
    /// covers the file.
    At(String),
    /// A configuration is there but cannot be used (it leads out of the
    /// library): in words.
    Refused(String),
}

/// The nearest folder at or above the file `rel` holding a `.panblack.yaml`
/// of its own, up to the library's root, stopping at a folder that holds
/// `.git` (a repository's root, where panblack's command stops). A file
/// opened alone has no folder to look in (its folder is not the
/// library's): the recommended profile.
fn find_config(library: &Library, rel: &str) -> Found {
    if library.lone().is_some() {
        return Found::None;
    }
    let root = library.root();
    let mut dir: Option<&str> = Some(rel.rsplit_once('/').map_or("", |(d, _)| d));
    while let Some(d) = dir {
        let config = join(d, CONFIG);
        let at = root.join(&config);
        // (a cheap look first: most folders have none)
        if std::fs::symlink_metadata(&at).is_ok() {
            match library::confine(root, &config) {
                Ok(p) if p.is_file() => return Found::At(d.to_string()),
                Ok(_) | Err(PathError::NotFound) => {}
                Err(_) => {
                    return Found::Refused(format!(
                        "Not formatted: {config} leads out of the library."
                    ));
                }
            }
        }
        if root.join(d).join(".git").exists() {
            return Found::None;
        }
        dir = match d {
            "" => None,
            d => Some(d.rsplit_once('/').map_or("", |(p, _)| p)),
        };
    }
    Found::None
}

fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// A file of the library by its path from the root, confined, at most
/// [`CONFIG_MAX`] bytes, as UTF-8.
fn read_text(library: &Library, rel: &str) -> io::Result<String> {
    let path = library::confine(library.root(), rel).map_err(|e| match e {
        PathError::Io(e) => e,
        e => io::Error::other(e.to_string()),
    })?;
    let read = |p: &Path| -> io::Result<Vec<u8>> {
        use std::io::Read as _;
        let f = std::fs::File::open(p)?;
        let mut bytes = Vec::new();
        f.take(CONFIG_MAX + 1).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let bytes = match library.coordinated() {
        Some(c) => c.read(&path, read)?,
        None => read(&path)?,
    };
    if bytes.len() as u64 > CONFIG_MAX {
        return Err(io::Error::other(format!(
            "it is larger than {} KB",
            CONFIG_MAX >> 10
        )));
    }
    String::from_utf8(bytes).map_err(|_| io::Error::other("it is not UTF-8"))
}

/// A `defaults:` file named in the configuration of the folder `dir`: a
/// path from that folder, which must stay in it (no `..`, not absolute,
/// nothing that leads out by a link, every name as listed).
fn read_defaults(library: &Library, dir: &str, path: &str) -> Result<String, String> {
    let outside = || format!("{path}: a defaults file must be inside the config’s folder");
    if path.starts_with('/') || path.contains('\\') {
        return Err(outside());
    }
    let mut parts = Vec::new();
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => return Err(outside()),
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return Err(outside());
    }
    let rel = join(dir, &parts.join("/"));
    let root = library.root();
    let folder = if dir.is_empty() {
        root.to_path_buf()
    } else {
        match library::confine(root, dir) {
            Ok(f) => f,
            Err(_) => return Err(outside()),
        }
    };
    match library::confine(root, &rel) {
        Ok(p) if p.starts_with(&folder) && p.is_file() => {}
        Ok(_) | Err(PathError::Outside) | Err(PathError::Hidden) => return Err(outside()),
        Err(e) => return Err(format!("{path}: {e}")),
    }
    read_text(library, &rel).map_err(|e| format!("{path}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn cx(library: &Library) -> Context<'_> {
        Context {
            library,
            format: "pfm",
            extensions: crate::render::default_extensions(),
        }
    }

    fn library() -> (tempfile::TempDir, Library) {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path()).unwrap();
        (dir, lib)
    }

    /// The edits applied as a page applies them (UTF-16 places).
    fn applied(text: &str, edits: &[Edit]) -> String {
        let mut u: Vec<u16> = text.encode_utf16().collect();
        for e in edits.iter().rev() {
            u.splice(e.from as usize..e.to as usize, e.insert.encode_utf16());
        }
        String::from_utf16(&u).unwrap()
    }

    #[test]
    fn a_note_formatted_unchanged_and_rejected() {
        let (_d, lib) = library();
        let cx = cx(&lib);
        let text = "Title\n=====\n\nSome *text*  here.\n";
        let a = format(&cx, "a.md", Kind::Markdown, text, 3).unwrap();
        assert_eq!(a.version, 3);
        assert!(!a.edits.is_empty());
        let out = applied(text, &a.edits);
        assert_eq!(out, "# Title\n\nSome *text* here.\n");
        // formatted already: no edit
        let again = format(&cx, "a.md", Kind::Markdown, &out, 4).unwrap();
        assert!(again.edits.is_empty());
        assert_eq!(again.notice, None);
    }

    #[test]
    fn places_are_utf16_beyond_the_bmp() {
        let (_d, lib) = library();
        let cx = cx(&lib);
        // a character of two UTF-16 units (and four bytes) before the
        // change, and one after
        let text = "😀 a  b *x*\n\n😀😀\n=====\n";
        let a = format(&cx, "a.md", Kind::Markdown, text, 0).unwrap();
        let out = applied(text, &a.edits);
        assert_eq!(out, "😀 a b *x*\n\n# 😀😀\n");
        let first = &a.edits[0];
        // after "😀 a" (2 + 2 units)
        assert_eq!(first.from, 4);
    }

    #[test]
    fn a_rejection_names_the_line() {
        let (_d, lib) = library();
        let cx = cx(&lib);
        // emphasis inside emphasis that opens mid-word: pandadown's pfm
        // writer cannot write it (pandablack's own example), on its line
        let text = "x\n\no*b***b*o*\n";
        match format(&cx, "a.md", Kind::Markdown, text, 0) {
            Err(Refused::Rejected(m)) => assert_eq!(
                m,
                "Not formatted: this note would read differently after formatting (line 3)."
            ),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_nearest_configuration_up_to_the_root() {
        let (_d, lib) = library();
        let root = lib.root().to_path_buf();
        fs::create_dir_all(root.join("a/b")).unwrap();
        fs::write(
            root.join("a").join(CONFIG),
            "- paths: [.]\n  pandoc:\n    from: gfm\n    wrap: none\n",
        )
        .unwrap();
        let cx = cx(&lib);
        let s = style(&cx, "a/b/n.md").unwrap();
        assert_eq!(s.config.as_deref(), Some("a/.panblack.yaml"));
        assert_eq!(s.profile.from, "gfm");
        // gfm is not how the library reads: said
        assert!(s.other_reading);
        let a = format(&cx, "a/b/n.md", Kind::Markdown, "x\ny\n", 0).unwrap();
        assert!(a.notice.unwrap().contains("a/.panblack.yaml"));
        // outside `a`: the recommended profile, as the library reads
        let s = style(&cx, "n.md").unwrap();
        assert_eq!(s.config, None);
        assert!(!s.other_reading);
        // the root's own
        fs::write(
            root.join(CONFIG),
            "- paths: [.]\n  pandoc:\n    from: pfm\n",
        )
        .unwrap();
        assert_eq!(
            style(&cx, "n.md").unwrap().config.as_deref(),
            Some(".panblack.yaml")
        );
    }

    #[test]
    fn never_above_the_library() {
        let outer = tempfile::tempdir().unwrap();
        fs::write(
            outer.path().join(CONFIG),
            "- paths: [.]\n  pandoc:\n    from: markdown\n",
        )
        .unwrap();
        fs::create_dir(outer.path().join("lib")).unwrap();
        let lib = Library::open(outer.path().join("lib")).unwrap();
        let cx = cx(&lib);
        // the folder above holds a configuration pandablack refuses: not read
        let s = style(&cx, "n.md").unwrap();
        assert_eq!(s.config, None);
    }

    #[test]
    fn a_repository_inside_stops_the_search() {
        let (_d, lib) = library();
        let root = lib.root().to_path_buf();
        fs::create_dir_all(root.join("sub/.git")).unwrap();
        fs::write(
            root.join(CONFIG),
            "- paths: [.]\n  pandoc:\n    from: markdown\n",
        )
        .unwrap();
        let cx = cx(&lib);
        assert_eq!(style(&cx, "sub/n.md").unwrap().config, None);
        assert!(style(&cx, "n.md").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_configuration_by_a_link_out_is_refused() {
        let outer = tempfile::tempdir().unwrap();
        fs::write(
            outer.path().join("evil.yaml"),
            "- paths: [.]\n  pandoc: {from: gfm}\n",
        )
        .unwrap();
        fs::create_dir(outer.path().join("lib")).unwrap();
        std::os::unix::fs::symlink(
            outer.path().join("evil.yaml"),
            outer.path().join("lib").join(CONFIG),
        )
        .unwrap();
        let lib = Library::open(outer.path().join("lib")).unwrap();
        let cx = cx(&lib);
        let why = style(&cx, "n.md").unwrap_err();
        assert!(why.contains("leads out of the library"), "{why}");
        assert!(cannot(&cx, "n.md", Kind::Markdown).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn defaults_are_confined_to_the_configurations_folder() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("lib");
        fs::create_dir_all(root.join("a/d")).unwrap();
        fs::write(outer.path().join("out.yaml"), "wrap: none\n").unwrap();
        fs::write(root.join("up.yaml"), "wrap: none\n").unwrap();
        fs::write(root.join("a/d/ok.yaml"), "wrap: none\n").unwrap();
        std::os::unix::fs::symlink(outer.path().join("out.yaml"), root.join("a/link.yaml"))
            .unwrap();
        std::os::unix::fs::symlink(root.join("up.yaml"), root.join("a/up-link.yaml")).unwrap();
        let lib = Library::open(&root).unwrap();
        let cx = cx(&lib);
        let with = |defaults: &str| {
            fs::write(
                root.join("a").join(CONFIG),
                format!("- paths: [.]\n  defaults: {defaults}\n  pandoc:\n    from: pfm\n"),
            )
            .unwrap();
            style(&cx, "a/n.md")
        };
        let s = with("d/ok.yaml").unwrap();
        assert_eq!(s.profile.wrap, pandadown::Wrap::None);
        assert!(with("./d/ok.yaml").is_ok());
        for bad in [
            "../up.yaml",
            "/etc/passwd",
            "link.yaml",
            "up-link.yaml",
            "d/../../up.yaml",
        ] {
            let why = with(bad).unwrap_err();
            assert!(why.starts_with("Not formatted:"), "{bad}: {why}");
            assert!(why.contains("inside the config’s folder"), "{bad}: {why}");
        }
    }

    #[test]
    fn hooks_are_never_run() {
        let (_d, lib) = library();
        let root = lib.root().to_path_buf();
        let marker = root.join("ran");
        fs::write(
            root.join(CONFIG),
            format!(
                "- paths: [.]\n  hooks:\n    - [touch, {}]\n  pandoc:\n    from: pfm\n",
                marker.display()
            ),
        )
        .unwrap();
        let cx = cx(&lib);
        let s = style(&cx, "n.md").unwrap();
        assert_eq!(s.profile.hooks.len(), 1);
        let a = format(&cx, "n.md", Kind::Markdown, "a  b\n", 0).unwrap();
        assert_eq!(applied("a  b\n", &a.edits), "a b\n");
        assert!(!marker.exists());
    }

    #[test]
    fn what_cannot_be_formatted() {
        let (_d, lib) = library();
        let root = lib.root().to_path_buf();
        let cx = cx(&lib);
        assert!(
            cannot(&cx, "a.py", Kind::Text)
                .unwrap()
                .contains("no formatter")
        );
        assert!(cannot(&cx, "a.csv", Kind::Csv).is_some());
        assert!(cannot(&cx, "a.ipynb", Kind::Notebook).is_some());
        assert_eq!(cannot(&cx, "a.taskpaper", Kind::TaskPaper), None);
        assert_eq!(cannot(&cx, "a.md", Kind::Markdown), None);
        // pandoc's markdown: refused, panblack named
        fs::write(
            root.join(CONFIG),
            "- paths: [.]\n  pandoc:\n    from: markdown\n",
        )
        .unwrap();
        let why = cannot(&cx, "a.md", Kind::Markdown).unwrap();
        assert!(
            why.starts_with("Not formatted: .panblack.yaml, profile 1"),
            "{why}"
        );
        assert!(why.ends_with("Run panblack on it."), "{why}");
        match format(&cx, "a.md", Kind::Markdown, "x\n", 0) {
            Err(Refused::Cannot(m)) => assert_eq!(m, why),
            other => panic!("{other:?}"),
        }
        // not YAML
        fs::write(root.join(CONFIG), "- [\n").unwrap();
        assert!(
            cannot(&cx, "a.md", Kind::Markdown)
                .unwrap()
                .starts_with("Not formatted: .panblack.yaml")
        );
        // a file no profile covers
        fs::write(
            root.join(CONFIG),
            "- paths: [docs]\n  pandoc:\n    from: pfm\n",
        )
        .unwrap();
        assert!(
            cannot(&cx, "a.md", Kind::Markdown)
                .unwrap()
                .contains("no profile")
        );
        assert_eq!(cannot(&cx, "docs/a.md", Kind::Markdown), None);
    }

    #[test]
    fn the_librarys_format_with_extensions() {
        let (_d, lib) = library();
        let ext = crate::render::extensions("pfm+wikilinks_title_after_pipe").unwrap();
        let cx = Context {
            library: &lib,
            format: "pfm+wikilinks_title_after_pipe",
            extensions: ext,
        };
        let s = style(&cx, "n.md").unwrap();
        assert_eq!(s.profile.reader, ext);
        let text = "[[Page|title]]  here\n";
        let a = format(&cx, "n.md", Kind::Markdown, text, 0).unwrap();
        assert_eq!(applied(text, &a.edits), "[[Page|title]] here\n");
    }

    #[test]
    fn a_taskpaper_outline_by_its_own_formatter() {
        let (_d, lib) = library();
        let cx = cx(&lib);
        let text = "A:  \n  - x @a   @b\n";
        let a = format(&cx, "t.taskpaper", Kind::TaskPaper, text, 2).unwrap();
        assert!(!a.edits.is_empty());
        let out = applied(text, &a.edits);
        let again = format(&cx, "t.taskpaper", Kind::TaskPaper, &out, 3).unwrap();
        assert!(again.edits.is_empty(), "{out:?}");
    }

    /// The table editor's tables (the core's `table` operations, as the
    /// table editor asks them: `keep-pipe`) are formatted already under the
    /// default profile: the table editor and Format Document never rewrite
    /// each other's pipe tables.
    #[test]
    fn the_table_editors_pipe_tables_are_formatted_already() {
        let ext = crate::render::default_extensions();
        let profile = Profile::recommended("pfm").unwrap();
        let op = |text: &str, at: usize, op: serde_json::Value| -> String {
            let at = text[..at].encode_utf16().count();
            let r: crate::table::Request =
                serde_json::from_value(serde_json::json!({"at": at, "op": op, "keep-pipe": true}))
                    .unwrap();
            let a = crate::table::answer(text, ext, &r).unwrap();
            let e = a.edit.expect("an edit");
            let mut u: Vec<u16> = text.encode_utf16().collect();
            u.splice(e.from as usize..e.to as usize, e.insert.encode_utf16());
            String::from_utf16(&u).unwrap()
        };
        let check = |what: &str, text: &str| {
            let edits = format_with(text, &profile).unwrap();
            assert!(
                edits.is_empty(),
                "{what}: {text:?} becomes {:?}",
                applied(text, &edits)
            );
        };
        let pipe = "Before.\n\n| a | bb |\n|---|----|\n| ccc | d |\n\nAfter.\n";
        let at = pipe.find("| a").unwrap() + 2;
        let set = op(
            pipe,
            at,
            serde_json::json!({"do": "set-text", "text": "longer text"}),
        );
        check("set-text", &set);
        let at = set.find("| longer").unwrap() + 2;
        let rows = op(
            &set,
            at,
            serde_json::json!({"do": "insert-row", "below": true}),
        );
        check("insert-row", &rows);
        let at = rows.find("| longer").unwrap() + 2;
        let cols = op(
            &rows,
            at,
            serde_json::json!({"do": "insert-column", "right": true}),
        );
        check("insert-column", &cols);
        let at = cols.find("| longer").unwrap() + 2;
        let aligned = op(
            &cols,
            at,
            serde_json::json!({"do": "align", "align": "right"}),
        );
        check("align", &aligned);
    }

    /// Format Document leaves the names of notes, links by reference and
    /// examples as typed, and a note's definition after its paragraph.
    #[test]
    fn labels_stay_as_typed() {
        let profile = Profile::recommended("pfm").unwrap();
        let text =
            "A[^why], b^[aside] and [it][ref].\n\n[^why]: The reason.\n\nMore.\n\n[ref]: /url\n";
        assert!(format_with(text, &profile).unwrap().is_empty());
    }

    /// The text's table commands write grid tables (DESIGN, "Tables in
    /// the text"); the default profile keeps a grid table a grid table,
    /// even where it fits a pipe table (pandablack's pfm profiles read and
    /// write with pandadown's table_syntax),
    /// so Insert Table and Format Document leave each other's
    /// tables as they are.
    #[test]
    fn a_grid_table_that_fits_a_pipe_table_stays_a_grid_table() {
        let profile = Profile::recommended("pfm").unwrap();
        let grid = "+-----+----+\n| a   | bb |\n+=====+====+\n| ccc | d  |\n+-----+----+\n";
        assert!(format_with(grid, &profile).unwrap().is_empty());
        // drawn wider by hand: formatted, as a grid table
        let wide = "+---------+------+\n| a       | bb   |\n+=========+======+\n| ccc     | d    |\n+---------+------+\n";
        assert_eq!(applied(wide, &format_with(wide, &profile).unwrap()), grid);
        // with a caption: the table's syntax is not written
        let captioned = format!("{grid}\n: A table {{#t}}\n");
        assert!(format_with(&captioned, &profile).unwrap().is_empty());
    }

    /// A pipe table stays a pipe table.
    #[test]
    fn a_pipe_table_stays_a_pipe_table() {
        let profile = Profile::recommended("pfm").unwrap();
        let pipe = "| a   | bb |\n|-----|----|\n| ccc | d  |\n";
        assert!(format_with(pipe, &profile).unwrap().is_empty());
        let crooked = "|a|bb|\n|-|-|\n|ccc|d|\n";
        assert_eq!(
            applied(crooked, &format_with(crooked, &profile).unwrap()),
            pipe
        );
    }
}

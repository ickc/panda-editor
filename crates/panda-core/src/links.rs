//! Links kept working when a page renames or moves a note or a folder
//! (DESIGN.md, "Links kept through a rename"): the links in other notes
//! that lead to what moved, and the relative links of the notes that
//! moved, are found with pandadown's spans (the reader that styles the
//! text and makes the preview), and only their destinations' bytes are
//! changed: nothing else of a note is written again.
//!
//! What counts: an inline link's or an image's destination, a reference
//! definition's, and (when the library's format reads them) a wikilink's
//! page. A destination is read as pandoc reads it (its `<…>`, backslash
//! escapes, character references, percent-encoding) and resolved as the
//! page resolves it (`ui/src/paths.ts`: `resolveLink`, `resolveWikilink`).
//! A new destination keeps the old one's `?query` and `#fragment` as they
//! were written, its `<…>`, its `./`, a leading `/` (the library's root), a
//! trailing `/`, and its way of writing a space and letters beyond ASCII
//! (percent-encoded or not).
//!
//! Nothing is kept between scans: [`scan`] reads every note when asked,
//! as search does.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::io;
use std::ops::Range;
use std::path::Path;

use pandadown::{Extensions, Options, SpanKind};

use crate::changes::{ChangeSet, Section, utf16_len};
use crate::library::{self, Library};

/// A rename or a move: the item at `from` (a note or a folder, a path of
/// the library) is now at `to`, with everything under it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub from: String,
    pub to: String,
}

impl Move {
    pub fn new(from: impl Into<String>, to: impl Into<String>) -> Move {
        Move {
            from: from.into(),
            to: to.into(),
        }
    }

    /// Where `path` is after the move, if the move took it (it is the item
    /// or under it).
    pub fn map(&self, path: &str) -> Option<String> {
        if path == self.from {
            return Some(self.to.clone());
        }
        let rest = path.strip_prefix(&self.from)?.strip_prefix('/')?;
        Some(format!("{}/{rest}", self.to))
    }

    /// The move the other way, to undo it.
    pub fn back(&self) -> Move {
        Move::new(self.to.clone(), self.from.clone())
    }
}

/// One destination's new bytes: `range` (bytes of the text) becomes
/// `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

/// The library's Markdown notes, for a wikilink's page (found by its name
/// anywhere in the library, as `resolveWikilink` finds it).
#[derive(Clone, Debug, Default)]
pub struct Names {
    /// By the last part of the path, in lower case.
    by_name: HashMap<String, Vec<String>>,
}

impl Names {
    pub fn new<S: AsRef<str>>(paths: impl IntoIterator<Item = S>) -> Names {
        let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
        for p in paths {
            let p = p.as_ref();
            by_name
                .entry(last(p).to_lowercase())
                .or_default()
                .push(p.to_string());
        }
        Names { by_name }
    }

    /// The same notes after `mv`.
    pub fn moved(&self, mv: &Move) -> Names {
        Names::new(
            self.by_name
                .values()
                .flatten()
                .map(|p| mv.map(p).unwrap_or_else(|| p.clone())),
        )
    }

    /// The note a wikilink's page names (`Page`, `folder/Page`, with or
    /// without `.md`), if exactly one matches: the name exactly first, then
    /// with case ignored.
    pub fn resolve(&self, name: &str) -> Option<String> {
        let name = name.trim_start_matches('/');
        if name.is_empty() {
            return None;
        }
        let want = if library::is_markdown(name) {
            name.to_string()
        } else {
            format!("{name}.md")
        };
        let candidates = self.by_name.get(&last(&want).to_lowercase())?;
        let tail = format!("/{want}");
        let exact: Vec<&String> = candidates
            .iter()
            .filter(|p| **p == want || p.ends_with(&tail))
            .collect();
        let found = if exact.is_empty() {
            let (w, t) = (want.to_lowercase(), tail.to_lowercase());
            candidates
                .iter()
                .filter(|p| {
                    let p = p.to_lowercase();
                    p == w || p.ends_with(&t)
                })
                .collect()
        } else {
            exact
        };
        match found.as_slice() {
            [one] => Some((*one).clone()),
            _ => None,
        }
    }
}

fn last(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

/// A destination as written, read: the characters of the address it says
/// (the `<…>` gone, backslash escapes and character references read),
/// each with where it begins in the raw text.
struct Destination {
    chars: Vec<(char, usize)>,
    /// Written in `<…>`.
    angle: bool,
    /// Where the address is in the raw text (inside the `<…>`).
    inner: Range<usize>,
}

impl Destination {
    fn read(raw: &str) -> Destination {
        let angle = raw.len() >= 2 && raw.starts_with('<') && raw.ends_with('>');
        let inner = if angle {
            1..raw.len() - 1
        } else {
            0..raw.len()
        };
        let s = &raw[inner.clone()];
        let mut chars = Vec::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            let rest = &s[i..];
            let at = inner.start + i;
            if let Some(after) = rest.strip_prefix('\\')
                && let Some(c) = after.chars().next()
                && c.is_ascii_punctuation()
            {
                chars.push((c, at));
                i += 2;
                continue;
            }
            if let Some((c, len)) = reference(rest) {
                chars.push((c, at));
                i += len;
                continue;
            }
            let c = rest.chars().next().unwrap_or('\0');
            chars.push((c, at));
            i += c.len_utf8();
        }
        Destination {
            chars,
            angle,
            inner,
        }
    }

    fn text(&self) -> String {
        self.chars.iter().map(|(c, _)| *c).collect()
    }
}

/// A character reference at the start of `s` (`&amp;`, `&#35;`, `&#x23;`,
/// the few named ones a path would hold), and its length.
fn reference(s: &str) -> Option<(char, usize)> {
    let body = s.strip_prefix('&')?;
    let end = body.find(';')?;
    let name = &body[..end];
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => {
            let n = name.strip_prefix('#')?;
            let code = if let Some(hex) = n.strip_prefix(['x', 'X']) {
                (1..=6)
                    .contains(&hex.len())
                    .then(|| u32::from_str_radix(hex, 16).ok())??
            } else {
                (1..=7)
                    .contains(&n.len())
                    .then(|| n.parse::<u32>().ok())??
            };
            char::from_u32(code).filter(|&c| c != '\0')?
        }
    };
    Some((c, end + 2))
}

/// Whether `s` begins with what a reader would take for a character
/// reference (`&name;`, `&#…;`).
fn looks_like_reference(s: &str) -> bool {
    let Some(body) = s.strip_prefix('&') else {
        return false;
    };
    let body = body.strip_prefix('#').unwrap_or(body);
    let n = body.bytes().take_while(u8::is_ascii_alphanumeric).count();
    n > 0 && body.as_bytes().get(n) == Some(&b';')
}

/// `%XX` sequences read (as UTF-8); `None` when they are not UTF-8 or
/// make a `/` or a NUL (one part of a path cannot hold them).
fn percent_decode(s: &str) -> Option<String> {
    if !s.contains('%') {
        return Some(s.to_string());
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(h) = s.get(i + 1..i + 3)
            && h.bytes().all(|c| c.is_ascii_hexdigit())
            && let Ok(v) = u8::from_str_radix(h, 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let out = String::from_utf8(out).ok()?;
    (!out.contains(['/', '\0'])).then_some(out)
}

/// The path of the library that a relative link's path (as the address says
/// it, before its `?` or `#`) leads to from the note at `from`; `None` for
/// one that climbs out of the library, is empty, or cannot be read.
fn resolve_path(path: &str, from: &str) -> Option<String> {
    let rooted = path.starts_with('/');
    let mut parts: Vec<String> = if rooted || dir_of(from).is_empty() {
        Vec::new()
    } else {
        dir_of(from).split('/').map(str::to_string).collect()
    };
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(percent_decode(s)?),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The path of `to` relative to the folder of the note `from`, as
/// `relativePath` in `ui/src/paths.ts` writes it.
fn relative_path(from: &str, to: &str) -> String {
    let dir = dir_of(from);
    let a: Vec<&str> = if dir.is_empty() {
        Vec::new()
    } else {
        dir.split('/').collect()
    };
    let b: Vec<&str> = to.split('/').collect();
    let mut i = 0;
    while i < a.len() && i + 1 < b.len() && a[i] == b[i] {
        i += 1;
    }
    let mut out: Vec<&str> = vec![".."; a.len() - i];
    out.extend(&b[i..]);
    out.join("/")
}

fn is_scheme(s: &str) -> bool {
    let Some(colon) = s.find(':') else {
        return false;
    };
    let scheme = &s[..colon];
    let mut c = scheme.chars();
    c.next().is_some_and(|c| c.is_ascii_alphabetic())
        && c.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
}

fn percent(c: char, out: &mut String) {
    let mut buf = [0; 4];
    for b in c.encode_utf8(&mut buf).bytes() {
        out.push_str(&format!("%{b:02X}"));
    }
}

/// The new destination for a link written as `raw` (the old one, read as
/// `d`, its address's path ending at `cut` in `raw`), now leading to
/// `target` from the note at `note`: in the old one's way of writing.
fn write_destination(raw: &str, d: &Destination, cut: usize, target: &str, note: &str) -> String {
    let path_raw = &raw[d.inner.start..cut];
    let suffix = &raw[cut..d.inner.end];
    let rooted = path_raw.starts_with('/');
    let mut path = if rooted {
        format!("/{target}")
    } else {
        relative_path(note, target)
    };
    if path_raw.ends_with('/') && !path.ends_with('/') {
        path.push('/');
    }
    let pct_space = path_raw.contains("%20");
    let pct_high = path_raw
        .as_bytes()
        .windows(3)
        .any(|w| w[0] == b'%' && matches!(w[1], b'8'..=b'9' | b'a'..=b'f' | b'A'..=b'F'));
    let mut angle = d.angle;
    let mut out = String::with_capacity(path.len() + 8);
    for (i, c) in path.char_indices() {
        match c {
            '%' | '#' | '?' | '\\' | '<' | '>' => percent(c, &mut out),
            c if c.is_control() => percent(c, &mut out),
            '&' if looks_like_reference(&path[i..]) => percent(c, &mut out),
            ' ' | '(' | ')' if !angle && pct_space => percent(c, &mut out),
            ' ' | '(' | ')' => {
                angle = true;
                out.push(c);
            }
            c if !c.is_ascii() && pct_high => percent(c, &mut out),
            c => out.push(c),
        }
    }
    let first = out.split('/').next().unwrap_or("");
    if !rooted && ((path_raw.starts_with("./") && !out.starts_with("../")) || first.contains(':')) {
        out.insert_str(0, "./");
    }
    if angle {
        format!("<{out}{suffix}>")
    } else {
        out + suffix
    }
}

/// What a scan knows of the library before the move: its notes (for
/// wikilinks) before and after, and what is there (for a link's target).
pub struct World {
    pub extensions: Extensions,
    pub mv: Move,
    pub before: Names,
    pub after: Names,
    /// The notes and folders the list showed, before the move.
    listed: HashSet<String>,
    /// Other files asked about (an image, say), before the move.
    asked: RefCell<HashMap<String, bool>>,
    root: std::path::PathBuf,
    /// Whether the move has been made (a target is then looked for at its
    /// new place).
    moved: std::cell::Cell<bool>,
}

impl World {
    /// The library as listed now, before `mv`.
    pub fn new(library: &Library, extensions: Extensions, mv: Move) -> io::Result<World> {
        let listing = library.list()?;
        // (a wikilink names a note: only Markdown files)
        let before = Names::new(
            listing
                .files
                .iter()
                .filter(|f| f.kind == crate::kind::Kind::Markdown)
                .map(|f| f.path.as_str()),
        );
        let after = before.moved(&mv);
        let mut listed: HashSet<String> = listing.files.into_iter().map(|f| f.path).collect();
        listed.extend(listing.folders);
        Ok(World {
            extensions,
            mv,
            before,
            after,
            listed,
            asked: RefCell::new(HashMap::new()),
            root: library.root().to_path_buf(),
            moved: std::cell::Cell::new(false),
        })
    }

    /// A world for the tests: these notes and folders, nothing else.
    pub fn of(extensions: Extensions, mv: Move, paths: &[&str]) -> World {
        let before = Names::new(paths.iter().filter(|p| library::is_markdown(p)));
        let after = before.moved(&mv);
        World {
            extensions,
            mv,
            before,
            after,
            listed: paths.iter().map(|p| p.to_string()).collect(),
            asked: RefCell::new(HashMap::new()),
            root: std::path::PathBuf::new(),
            moved: std::cell::Cell::new(false),
        }
    }

    /// From now on, the move has been made.
    pub fn set_moved(&self) {
        self.moved.set(true);
    }

    /// The notes the scan reads every one of (the others only when they
    /// may name what moved): those under what moved.
    pub fn moves(&self, note: &str) -> bool {
        self.mv.map(note).is_some()
    }

    /// Whether `path` (as it was before the move) was there: a link to
    /// what was not there is left as it is.
    fn existed(&self, path: &str) -> bool {
        if self.listed.contains(path) {
            return true;
        }
        if self.root.as_os_str().is_empty() || path.split('/').any(|p| p.starts_with('.')) {
            return false;
        }
        let now = if self.moved.get() {
            self.mv.map(path).unwrap_or_else(|| path.to_string())
        } else {
            path.to_string()
        };
        *self
            .asked
            .borrow_mut()
            .entry(now.clone())
            .or_insert_with(|| library::confine(&self.root, &now).is_ok())
    }

    /// Whether a note's text may hold a link to what moved: it holds every
    /// run of ASCII letters and digits of the moved item's name (case
    /// ignored), which every link to it spells, unless it writes those
    /// letters as character references or `%XX` (not looked for). True
    /// for a name with no such run.
    pub fn may_link(&self, text: &str) -> bool {
        let name = last(&self.mv.from);
        let stem = if library::is_markdown(name) {
            name.rsplit_once('.').map_or(name, |(s, _)| s)
        } else {
            name
        };
        let mut runs: Vec<&str> = stem
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|r| !r.is_empty())
            .collect();
        // the longest first: the likeliest to be missing
        runs.sort_by_key(|r| std::cmp::Reverse(r.len()));
        runs.iter()
            .all(|r| contains_ascii_ci(text.as_bytes(), r.as_bytes()))
    }
}

/// Whether `hay` holds `needle`, ASCII letters' case ignored.
fn contains_ascii_ci(hay: &[u8], needle: &[u8]) -> bool {
    let (lo, up) = (
        needle[0].to_ascii_lowercase(),
        needle[0].to_ascii_uppercase(),
    );
    let n = needle.len();
    let mut i = 0;
    while i + n <= hay.len() {
        let b = hay[i];
        if (b == lo || b == up) && hay[i..i + n].eq_ignore_ascii_case(needle) {
            return true;
        }
        i += 1;
    }
    false
}

/// The spans of `text` that [`edits`] reads: destinations and wikilinks
/// alone (the memory of those spans, not of every span of the note).
fn link_spans(text: &str, extensions: Extensions) -> Vec<pandadown::Span> {
    pandadown::source_spans_where(text, &Options::new(extensions), |k| {
        matches!(k, SpanKind::LinkDestination | SpanKind::WikiLink)
    })
}

/// The edits that keep the links of `text` (the note at `note`, its path
/// before the move) leading where they led.
pub fn edits(text: &str, note: &str, world: &World) -> Vec<Edit> {
    let spans = link_spans(text, world.extensions);
    let mut out = Vec::new();
    // the end of the wikilink read last: a destination inside it is a page
    let mut wiki_end = 0;
    for s in &spans {
        let r = s.range.clone();
        match s.kind {
            SpanKind::WikiLink if r.len() >= 4 => {
                wiki_end = r.end;
                let inner = r.start + 2..r.end - 2;
                if !text[inner.clone()].contains('|') {
                    let part = &text[inner.clone()];
                    let start = inner.start + (part.len() - part.trim_start().len());
                    let end = inner.end - (part.len() - part.trim_end().len());
                    if start < end {
                        out.extend(wiki(text, start..end, world));
                    }
                }
            }
            SpanKind::LinkDestination if r.start < wiki_end => {
                out.extend(wiki(text, r, world));
            }
            SpanKind::LinkDestination => out.extend(relative(text, r, note, world)),
            _ => {}
        }
    }
    out
}

fn relative(text: &str, range: Range<usize>, note: &str, world: &World) -> Option<Edit> {
    let raw = &text[range.clone()];
    let d = Destination::read(raw);
    let href = d.text();
    let h = href.trim();
    if h.is_empty() || h.starts_with('#') || h.starts_with("//") || is_scheme(h) {
        return None;
    }
    // where the address's path ends: its first `?` or `#`
    let cut_at = d.chars.iter().position(|(c, _)| matches!(c, '?' | '#'));
    let cut = cut_at.map_or(d.inner.end, |i| d.chars[i].1);
    let path: String = d.chars[..cut_at.unwrap_or(d.chars.len())]
        .iter()
        .map(|(c, _)| *c)
        .collect();
    let path = path.trim();
    let old = resolve_path(path, note)?;
    let note_now = world.mv.map(note);
    let target_now = world.mv.map(&old);
    if note_now.is_none() && target_now.is_none() {
        return None;
    }
    let note_now = note_now.unwrap_or_else(|| note.to_string());
    let target_now = target_now.unwrap_or_else(|| old.clone());
    if !world.existed(&old) || resolve_path(path, &note_now).as_deref() == Some(&target_now) {
        return None;
    }
    let new = write_destination(raw, &d, cut, &target_now, &note_now);
    (new != raw).then_some(Edit { range, text: new })
}

/// A wikilink's page at `range`: wikilinks find their note by name
/// anywhere in the library, so only a page whose note moved, and that would
/// not find it at its new place, is written again: by its new name when
/// that finds it, by its path otherwise.
fn wiki(text: &str, range: Range<usize>, world: &World) -> Option<Edit> {
    let raw = &text[range.clone()];
    let hash = raw.find('#').unwrap_or(raw.len());
    let page_raw = raw[..hash].trim_end();
    if page_raw.is_empty() {
        return None;
    }
    let read: String = Destination::read(page_raw)
        .chars
        .iter()
        .map(|(c, _)| *c)
        .collect();
    let name = percent_decode(read.trim()).unwrap_or_else(|| read.trim().to_string());
    let old = world.before.resolve(&name)?;
    let new = world.mv.map(&old)?;
    if world.after.resolve(&name).as_deref() == Some(&new) {
        return None;
    }
    let keep_ext = library::is_markdown(&name);
    let form = |p: &str| -> String {
        if keep_ext {
            p.to_string()
        } else {
            p.rsplit_once('.').map_or(p, |(s, _)| s).to_string()
        }
    };
    let mut forms = Vec::new();
    if !name.contains('/') {
        forms.push(form(last(&new)));
    }
    forms.push(form(&new));
    let chosen = forms.into_iter().find(|f| {
        !f.contains(['[', ']', '|', '#', '\n'])
            && !f.char_indices().any(|(i, _)| looks_like_reference(&f[i..]))
            && world.after.resolve(f).as_deref() == Some(&new)
    })?;
    Some(Edit {
        range: range.start..range.start + page_raw.len(),
        text: chosen,
    })
}

/// `text` with `edits` (in order, apart) made.
pub fn apply(text: &str, edits: &[Edit]) -> String {
    let mut out = String::with_capacity(text.len() + 64);
    let mut at = 0;
    for e in edits {
        out.push_str(&text[at..e.range.start]);
        out.push_str(&e.text);
        at = e.range.end;
    }
    out.push_str(&text[at..]);
    out
}

/// The change set (CodeMirror's, in UTF-16 units) that makes `edits` in
/// `text`: an update of an open document like any other.
pub fn change_set(text: &str, edits: &[Edit]) -> ChangeSet {
    let mut sections = Vec::with_capacity(2 * edits.len() + 1);
    let mut at = 0;
    for e in edits {
        let keep = utf16_len(&text[at..e.range.start]);
        if keep > 0 {
            sections.push(Section::Keep(keep));
        }
        sections.push(Section::Replace {
            delete: utf16_len(&text[e.range.clone()]),
            insert: e.text.clone(),
        });
        at = e.range.end;
    }
    let keep = utf16_len(&text[at..]);
    if keep > 0 {
        sections.push(Section::Keep(keep));
    }
    ChangeSet::new(sections)
}

/// A note whose links a rename would change, and how many.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Counted {
    /// Its path before the move.
    pub path: String,
    pub links: usize,
}

/// What [`scan`] found.
#[derive(Debug)]
pub struct Found {
    /// In the order of their paths.
    pub notes: Vec<Counted>,
    /// The notes not read: not UTF-8, or larger than [`library::FILE_MAX`].
    pub skipped: u32,
}

/// Reads every note of the library (an open document's text from
/// `open_text`, by its file's real path) for the links that `world`'s
/// move would change. Each file once, confined again (as search reads).
pub fn scan(
    library: &Library,
    world: &World,
    open_text: impl Fn(&Path) -> Option<String>,
) -> io::Result<Found> {
    let mut found = Found {
        notes: Vec::new(),
        skipped: 0,
    };
    let mut seen = HashSet::new();
    for entry in library.list()?.files {
        let Ok(file) = library.resolve_listed_markdown(&entry.path) else {
            continue;
        };
        if !seen.insert(file.clone()) {
            continue;
        }
        let text = match open_text(&file) {
            Some(t) => t,
            None => match crate::library::read_capped(&file)
                .ok()
                .and_then(|b| crate::encoding::decode(&b).ok())
            {
                Some((t, _)) => t,
                None => {
                    found.skipped += 1;
                    continue;
                }
            },
        };
        if !world.moves(&entry.path) && !world.may_link(&text) {
            continue;
        }
        let n = edits(&text, &entry.path, world).len();
        if n > 0 {
            found.notes.push(Counted {
                path: entry.path,
                links: n,
            });
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{default_extensions, extensions};

    const LIBRARY: &[&str] = &[
        "a.md",
        "b.md",
        "notes",
        "notes/c.md",
        "notes/d e.md",
        "notes/pic.png",
        "notes/café.md",
        "other",
        "other/x.md",
    ];

    fn world(from: &str, to: &str) -> World {
        World::of(default_extensions(), Move::new(from, to), LIBRARY)
    }

    /// `text` in the note `note` after the move `from` to `to`.
    fn after(text: &str, note: &str, from: &str, to: &str) -> String {
        let w = world(from, to);
        apply(text, &edits(text, note, &w))
    }

    #[test]
    fn a_link_to_the_note_renamed_follows_it() {
        assert_eq!(
            after("See [c](notes/c.md).\n", "a.md", "notes/c.md", "notes/k.md"),
            "See [c](notes/k.md).\n"
        );
        // from a folder below, from beside it, to another folder
        assert_eq!(
            after(
                "[c](../notes/c.md)\n",
                "other/x.md",
                "notes/c.md",
                "other/c.md"
            ),
            "[c](c.md)\n"
        );
        assert_eq!(
            after("[c](c.md)\n", "notes/d e.md", "notes/c.md", "c.md"),
            "[c](../c.md)\n"
        );
        // the text, the title and everything else stay
        let t = "# H\n\n*[the C](notes/c.md \"its title\")* and [x](other/x.md)\n";
        assert_eq!(
            after(t, "a.md", "notes/c.md", "c2.md"),
            "# H\n\n*[the C](c2.md \"its title\")* and [x](other/x.md)\n"
        );
    }

    #[test]
    fn the_fragment_the_query_and_the_way_it_was_written_are_kept() {
        assert_eq!(
            after("[c](notes/c.md#part)\n", "a.md", "notes/c.md", "k.md"),
            "[c](k.md#part)\n"
        );
        assert_eq!(
            after("[c](notes/c.md?x=1#p)\n", "a.md", "notes/c.md", "k.md"),
            "[c](k.md?x=1#p)\n"
        );
        assert_eq!(
            after("[c](<notes/c.md>)\n", "a.md", "notes/c.md", "k.md"),
            "[c](<k.md>)\n"
        );
        assert_eq!(
            after("[c](./notes/c.md)\n", "a.md", "notes/c.md", "k.md"),
            "[c](./k.md)\n"
        );
        assert_eq!(
            after("[c](/notes/c.md)\n", "other/x.md", "notes/c.md", "k.md"),
            "[c](/k.md)\n"
        );
        // a space: in <…> unless the old one percent-encoded its spaces
        assert_eq!(
            after("[c](notes/c.md)\n", "a.md", "notes/c.md", "notes/new c.md"),
            "[c](<notes/new c.md>)\n"
        );
        assert_eq!(
            after(
                "[d](notes/d%20e.md)\n",
                "a.md",
                "notes/d e.md",
                "notes/f g.md"
            ),
            "[d](notes/f%20g.md)\n"
        );
        assert_eq!(
            after(
                "[d](<notes/d e.md>)\n",
                "a.md",
                "notes/d e.md",
                "notes/f g.md"
            ),
            "[d](<notes/f g.md>)\n"
        );
        // letters beyond ASCII as they were written
        assert_eq!(
            after(
                "[c](notes/caf%C3%A9.md)\n",
                "a.md",
                "notes/café.md",
                "notes/thé.md"
            ),
            "[c](notes/th%C3%A9.md)\n"
        );
        assert_eq!(
            after(
                "[c](notes/café.md)\n",
                "a.md",
                "notes/café.md",
                "notes/thé.md"
            ),
            "[c](notes/thé.md)\n"
        );
        // what a URL or the link would read otherwise is encoded
        assert_eq!(
            after("[c](notes/c.md)\n", "a.md", "notes/c.md", "notes/50% #1.md"),
            "[c](<notes/50%25 %231.md>)\n"
        );
        assert_eq!(
            after("[c](notes/c.md)\n", "a.md", "notes/c.md", "a:b.md"),
            "[c](./a:b.md)\n"
        );
        // backslash escapes and references are read
        assert_eq!(
            after("[c](notes/c\\.md)\n", "a.md", "notes/c.md", "k.md"),
            "[c](k.md)\n"
        );
        assert_eq!(
            after("[c](notes/&#99;.md)\n", "a.md", "notes/c.md", "k.md"),
            "[c](k.md)\n"
        );
    }

    #[test]
    fn references_and_images_too() {
        assert_eq!(
            after(
                "[c][r] ![p](notes/pic.png)\n\n[r]: notes/c.md 'T'\n",
                "a.md",
                "notes",
                "n"
            ),
            "[c][r] ![p](n/pic.png)\n\n[r]: n/c.md 'T'\n"
        );
    }

    #[test]
    fn only_links_to_what_moved() {
        let t = "[x](other/x.md) [w](https://e.com/notes/c.md) [m](mailto:a@b) [f](#c) [n](nowhere/c.md) [up](../c.md)\n";
        assert_eq!(after(t, "a.md", "notes/c.md", "k.md"), t);
        // a link that led nowhere stays as it was, even under what moved
        let t = "[gone](notes/gone.md)\n";
        assert_eq!(after(t, "a.md", "notes", "n"), t);
    }

    #[test]
    fn the_notes_that_moved_keep_their_own_links() {
        // c moved to another folder: its links to what stayed follow
        let t = "[a](../a.md) [x](../other/x.md) [d](<d e.md>) [p](pic.png) [self](c.md#s)\n";
        assert_eq!(
            after(t, "notes/c.md", "notes/c.md", "other/deep/c.md"),
            "[a](../../a.md) [x](../x.md) [d](<../../notes/d e.md>) [p](../../notes/pic.png) [self](c.md#s)\n"
        );
        // a folder moved: links between the notes in it stay, links out follow
        let t = "[d](<d e.md>) [a](../a.md)\n";
        assert_eq!(
            after(t, "notes/c.md", "notes", "other/notes"),
            "[d](<d e.md>) [a](../../a.md)\n"
        );
        // renamed in place: nothing to do for its own relative links
        let t = "[a](../a.md) [self](c.md)\n";
        assert_eq!(
            after(t, "notes/c.md", "notes/c.md", "notes/k.md"),
            "[a](../a.md) [self](k.md)\n"
        );
    }

    #[test]
    fn wikilinks_when_the_format_reads_them() {
        let wiki = extensions("pfm+wikilinks_title_after_pipe").unwrap();
        let w = World::of(wiki, Move::new("notes/c.md", "notes/k.md"), LIBRARY);
        let t = "[[c]] [[notes/c#s|C]] [[C]] [[x]]\n";
        assert_eq!(
            apply(t, &edits(t, "a.md", &w)),
            "[[k]] [[notes/k#s|C]] [[k]] [[x]]\n"
        );
        // moved to another folder with its name: [[c]] still finds it
        let w = World::of(wiki, Move::new("notes/c.md", "other/c.md"), LIBRARY);
        let t = "[[c]] [[notes/c.md]]\n";
        assert_eq!(apply(t, &edits(t, "a.md", &w)), "[[c]] [[other/c.md]]\n");
        // a name two notes would have after it: the path
        let w = World::of(wiki, Move::new("notes/c.md", "notes/x.md"), LIBRARY);
        let t = "[[c]]\n";
        assert_eq!(apply(t, &edits(t, "a.md", &w)), "[[notes/x]]\n");
        // without the extension, [[c]] is text
        let t = "[[c]]\n";
        assert!(edits(t, "a.md", &world("notes/c.md", "notes/k.md")).is_empty());
    }

    /// The link spans as filtering every span finds them.
    fn link_spans_by_all(text: &str, extensions: Extensions) -> Vec<pandadown::Span> {
        pandadown::source_spans(text, &Options::new(extensions))
            .into_iter()
            .filter(|s| matches!(s.kind, SpanKind::LinkDestination | SpanKind::WikiLink))
            .collect()
    }

    #[test]
    fn link_spans_are_every_spans_links_on_the_specs_examples() {
        // (pandadown's copy of the specs' examples, beside it as its
        // path dependency)
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../pandadown/tests/expected");
        let wiki = extensions("pfm+wikilinks_title_after_pipe").unwrap();
        let mut n = 0;
        for file in [
            "spec.commonmark.json",
            "spec.commonmark_x.json",
            "spec.gfm.json",
        ] {
            let suite: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(dir.join(file)).unwrap()).unwrap();
            for case in suite["cases"].as_array().unwrap() {
                let text = case["markdown"].as_str().unwrap();
                for ext in [default_extensions(), wiki] {
                    assert_eq!(
                        link_spans(text, ext),
                        link_spans_by_all(text, ext),
                        "{text:?}"
                    );
                    n += 1;
                }
            }
        }
        assert!(n > 1000, "{n} examples");
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(2000))]
        /// Notes made of links of every kind among what else a note has:
        /// the link spans are every span's links.
        #[test]
        fn link_spans_are_every_spans_links(parts in proptest::collection::vec(0usize..24, 0..40)) {
            const PARTS: [&str; 24] = [
                "[a](x.md)", "![p](i.png \"t\")", "[r][]", "[r]", "\n\n[r]: <y z.md> 'T'\n\n",
                "[[x]]", "[[x#h|X]]", "[[", "]]", "(u.md)", "*", "**b**", "`[c](d)`", "\n\n",
                "\n", "- ", "> ", "| a | [b](c) |\n|---|---|\n", "    [i](j)\n", "\n```\n[k](l)\n```\n",
                "<a href=\"m\">", "\\[", "[^n]\n\n[^n]: [o](p.md)\n", "é 𝑥 ",
            ];
            let text: String = parts.iter().map(|&p| PARTS[p]).collect();
            for ext in [default_extensions(), extensions("pfm+wikilinks_title_after_pipe").unwrap(), extensions("gfm").unwrap()] {
                proptest::prop_assert_eq!(link_spans(&text, ext), link_spans_by_all(&text, ext), "{:?}", text);
            }
        }
    }

    #[test]
    fn edits_are_one_change_set() {
        let t = "é [c](notes/c.md) 𝑥 [c](notes/c.md)\n";
        let w = world("notes/c.md", "k.md");
        let e = edits(t, "a.md", &w);
        let cs = change_set(t, &e);
        let mut rope = ropey::Rope::from_str(t);
        cs.apply(&mut rope).unwrap();
        assert_eq!(rope.to_string(), apply(t, &e));
        assert_eq!(rope.to_string(), "é [c](k.md) 𝑥 [c](k.md)\n");
    }

    #[test]
    fn the_scan_skips_what_cannot_name_it() {
        let w = world("notes/c.md", "k.md");
        assert!(w.may_link("see notes/C.md"));
        assert!(!w.may_link("see notes/d.md"));
        // a name of one letter is looked for as one letter
        let w = world("a.md", "z.md");
        assert!(w.may_link("a"));
        // no ASCII run: every note is read
        let w = World::of(
            default_extensions(),
            Move::new("日記.md", "x.md"),
            &["日記.md"],
        );
        assert!(w.may_link("nothing"));
    }

    #[test]
    fn paths_resolve_as_the_page_resolves_them() {
        assert_eq!(resolve_path("../a.md", "n/x.md").as_deref(), Some("a.md"));
        assert_eq!(resolve_path("../a.md", "x.md"), None);
        assert_eq!(resolve_path("/a/b.md", "n/x.md").as_deref(), Some("a/b.md"));
        assert_eq!(resolve_path("a%2Fb.md", "x.md"), None);
        assert_eq!(
            resolve_path("d%20e.md", "n/x.md").as_deref(),
            Some("n/d e.md")
        );
        assert_eq!(relative_path("a/b/c.md", "a/x.md"), "../x.md");
        assert_eq!(relative_path("c.md", "a/x.md"), "a/x.md");
        assert_eq!(relative_path("a/c.md", "a/x.md"), "x.md");
    }
}

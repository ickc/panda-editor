//! Search in the text of every note (DESIGN.md, "Search in the notes'
//! text"): a plain scan of the notes the list gives, at each search, with
//! nothing kept. The query is one phrase, found as it is typed with case
//! ignored (Unicode's lower case); a line is found once, at its first
//! match. The answer is bounded: at most [`HITS_MAX`] lines, each with at
//! most about [`TEXT_MAX`] characters around its match.
//!
//! What is searched is what the list shows (`Library::list`: no hidden
//! name, no link that leaves the library, no folder followed through a
//! link), each file once however many names lead to it, by its real path
//! confined again (integrity rule 7). A file that is not UTF-8 or is
//! larger than [`FILE_MAX`] is not searched, and counted. An open
//! document is searched by its text in the core (what the pages show),
//! not its file. A notebook is searched by its text (Jupytext's Markdown:
//! DESIGN, "Notebooks in the editor"), so that a hit's line is the
//! editor's. Made from its file, which holds its outputs too (images: a
//! notebook is mostly bytes that are not its text), the text is kept
//! between searches while the file's size and time are the same
//! ([`NotebookTexts`]: a notebook's text is a small part of its file), so
//! that a search costs a notebook's reading once.
//!
//! A note whose content is not on this device (iCloud Drive has not
//! downloaded it: `remote` in the list, as the application says; DESIGN,
//! "Coordinated reads and saves") is not searched, and counted, unless
//! the search is asked to fetch them: reading one waits about a second
//! while iOS fetches it, so a search would otherwise download every such
//! note, one after another, without saying so. Asked to, the application
//! is asked to fetch them all at once first, and they are read as they
//! come.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use crate::encoding;
use crate::library::Library;
use crate::protocol::SearchHit;

/// The most lines an answer gives.
pub const HITS_MAX: usize = 100;
/// About the most characters of a line an answer gives with a match: some
/// before it, the match, and what follows up to this.
pub const TEXT_MAX: usize = 160;
/// The most characters given before a match.
pub const BEFORE_MAX: usize = 40;
/// The longest query, in characters.
pub const QUERY_MAX: usize = 200;
/// The largest file searched, in bytes (Panda's one cap on a file read
/// whole: [`crate::library::FILE_MAX`]).
pub use crate::library::FILE_MAX;

/// What a search found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub hits: Vec<SearchHit>,
    /// More lines were found than [`HITS_MAX`] (the scan stopped there).
    pub more: bool,
    /// The files that were not searched: not UTF-8, too large, or a
    /// notebook that cannot be read.
    pub skipped: u32,
    /// The notes not searched because their content is not on this device
    /// (and fetching them was not asked).
    pub remote: u32,
}

/// The query as it is matched: in lower case; `None` for one that is
/// empty or only spaces.
pub fn needle(query: &str) -> Option<String> {
    let q = query.trim();
    (!q.is_empty()).then(|| q.to_lowercase())
}

/// Searches the notes of `library` for `query`; `open_text` gives the text
/// of an open document by its file's real path (`None`: not open, read
/// the file). Every hit is a line; the scan stops at the [`HITS_MAX`]th
/// line found.
pub fn search(
    library: &Library,
    query: &str,
    fetch: bool,
    open_text: impl Fn(&Path) -> Option<String>,
) -> io::Result<Found> {
    let mut found = Found::default();
    let Some(needle) = needle(query) else {
        return Ok(found);
    };
    let mut seen = HashSet::new();
    let files = library.list()?.files;
    if fetch && let Some(c) = library.coordinated() {
        let remote: Vec<PathBuf> = files
            .iter()
            .filter(|e| e.remote)
            .filter_map(|e| library.resolve_listed_document(&e.path).ok())
            .map(|(file, _)| file)
            .collect();
        c.fetch(&remote);
    }
    for entry in files {
        // confined again: the list was made a moment ago
        // (every kind's: a line of code is found as a note's)
        let Ok((file, _)) = library.resolve_listed_document(&entry.path) else {
            continue;
        };
        if !seen.insert(file.clone()) {
            continue; // another name of a file searched already
        }
        let text = match open_text(&file) {
            Some(t) => Cow::Owned(t),
            None if entry.remote && !fetch => {
                found.remote += 1;
                continue;
            }
            None => match read_text(&file) {
                Some(t) => t,
                None => {
                    found.skipped += 1;
                    continue;
                }
            },
        };
        if find_lines(&text, &needle, &entry.path, &mut found.hits, HITS_MAX) {
            found.more = true;
            break;
        }
    }
    Ok(found)
}

/// A file's text as the editor would have it (no byte order mark, `\n`
/// only; a notebook's text), or `None` when it is too large, not UTF-8 or
/// a notebook that cannot be read.
fn read_text(file: &Path) -> Option<Cow<'static, str>> {
    let notebook = file
        .file_name()
        .and_then(|n| crate::kind::kind_of(&n.to_string_lossy()))
        == Some(crate::kind::Kind::Notebook);
    if notebook {
        return NotebookTexts::text(file).map(|t| Cow::Owned(t.to_string()));
    }
    let bytes = crate::library::read_capped(file).ok()?;
    let plain = !bytes.contains(&b'\r') && !bytes.starts_with("\u{feff}".as_bytes());
    if plain {
        String::from_utf8(bytes).ok().map(Cow::Owned)
    } else {
        encoding::decode(&bytes).ok().map(|(t, _)| Cow::Owned(t))
    }
}

/// The texts of the notebooks searched, kept while their files' size and
/// time are the same, up to [`NotebookTexts::MAX`] bytes of text (then
/// forgotten all at once: the next search reads them again).
pub struct NotebookTexts;

type Stamped = (u64, Option<SystemTime>, Arc<str>);

impl NotebookTexts {
    /// The most text kept, in bytes.
    pub const MAX: usize = 32 << 20;

    fn kept() -> &'static Mutex<(usize, HashMap<PathBuf, Stamped>)> {
        static KEPT: OnceLock<Mutex<(usize, HashMap<PathBuf, Stamped>)>> = OnceLock::new();
        KEPT.get_or_init(Default::default)
    }

    /// The text of the notebook `file` (`None`: too large, or not a
    /// notebook Panda can read): the one kept when the file's size and
    /// time are those it was read at, else read now.
    fn text(file: &Path) -> Option<Arc<str>> {
        let stamp = std::fs::metadata(file)
            .ok()
            .map(|m| (m.len(), m.modified().ok()));
        let kept = Self::kept().lock().unwrap_or_else(|e| e.into_inner());
        if let (Some((len, time)), Some((l, t, text))) = (stamp, kept.1.get(file))
            && (len, time) == (*l, *t)
        {
            return Some(text.clone());
        }
        drop(kept);
        let bytes = crate::library::read_capped(file).ok()?;
        // (read since the size and time were taken: a file changed
        // meanwhile is kept under the older stamp, and read again next time)
        let stamp = stamp.filter(|(len, _)| *len == bytes.len() as u64);
        let text: Arc<str> = Arc::from(crate::notebook::Notebook::read(bytes).ok()?.text());
        if let Some((len, time)) = stamp {
            let mut kept = Self::kept().lock().unwrap_or_else(|e| e.into_inner());
            if kept.0 + text.len() > Self::MAX {
                *kept = Default::default();
            }
            kept.0 += text.len();
            kept.1.insert(file.to_path_buf(), (len, time, text.clone()));
        }
        Some(text)
    }

    /// Whether the text of `file` is kept now (for the tests).
    pub fn is_kept(file: &Path) -> bool {
        Self::kept()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .1
            .contains_key(file)
    }
}

/// Adds to `hits` the lines of `text` (of the note `path`) that hold
/// `needle` (in lower case), until `hits` has `limit`; true when it
/// stopped there with a line found that was not added.
pub fn find_lines(
    text: &str,
    needle: &str,
    path: &str,
    hits: &mut Vec<SearchHit>,
    limit: usize,
) -> bool {
    if needle.is_empty() {
        return false;
    }
    let low = Lowered::new(text);
    let mut from = 0; // in `low`
    let mut line = 1u32;
    let mut counted = 0; // in `text`: lines counted up to here
    let mut line_start = 0; // in `text`
    while let Some(i) = low.text[from..].find(needle) {
        let (start, end) = low.span(from + i, from + i + needle.len());
        if hits.len() >= limit {
            return true;
        }
        let before = &text.as_bytes()[counted..start];
        line += u32::try_from(before.iter().filter(|&&b| b == b'\n').count()).unwrap_or(u32::MAX);
        if let Some(nl) = before.iter().rposition(|&b| b == b'\n') {
            line_start = counted + nl + 1;
        }
        counted = start;
        hits.push(hit(text, path, line, line_start, start, end));
        // the next line: one hit a line
        let Some(nl) = text[end..].find('\n') else {
            break;
        };
        let next = end + nl + 1;
        from = low.position(next);
        if from >= low.text.len() {
            break;
        }
    }
    false
}

/// The hit for the match `start..end` (bytes of `text`) on the line that
/// begins at `line_start`: the text around it, at most about
/// [`TEXT_MAX`] characters, with `…` where the line was cut.
fn hit(
    text: &str,
    path: &str,
    line: u32,
    line_start: usize,
    start: usize,
    end: usize,
) -> SearchHit {
    let line_end = text[end..].find('\n').map_or(text.len(), |i| end + i);
    // the match itself, cut when it is longer than the whole
    let mut shown_end = start;
    for (n, (i, c)) in text[start..end].char_indices().enumerate() {
        if n >= TEXT_MAX {
            break;
        }
        shown_end = start + i + c.len_utf8();
    }
    let taken = text[start..shown_end].chars().count();
    // before it: up to BEFORE_MAX characters of its line, with no space
    // at the start
    let mut from = start;
    for (n, (i, _)) in text[line_start..start].char_indices().rev().enumerate() {
        if n >= BEFORE_MAX || taken + n >= TEXT_MAX {
            break;
        }
        from = line_start + i;
    }
    while from < start && text[from..].starts_with(char::is_whitespace) {
        from += text[from..].chars().next().map_or(1, char::len_utf8);
    }
    // after it: what is left of the whole
    let before = text[from..start].chars().count();
    let mut to = shown_end;
    for (n, (i, c)) in text[shown_end..line_end].char_indices().enumerate() {
        if before + taken + n >= TEXT_MAX {
            break;
        }
        to = shown_end + i + c.len_utf8();
    }
    let cut_before = text[line_start..from].chars().any(|c| !c.is_whitespace());
    let cut_after = to < line_end;
    let mut shown = String::new();
    if cut_before {
        shown.push('…');
    }
    let at = utf16(&shown) + utf16(&text[from..start]);
    shown.push_str(&text[from..to]);
    if cut_after {
        shown.push('…');
    }
    SearchHit {
        path: path.to_string(),
        line,
        col: utf16(&text[line_start..start]),
        text: shown,
        at,
        len: utf16(&text[start..shown_end]),
    }
}

fn utf16(s: &str) -> u32 {
    u32::try_from(s.encode_utf16().count()).unwrap_or(u32::MAX)
}

/// A text in lower case, and where each of its bytes came from.
struct Lowered<'a> {
    text: Cow<'a, str>,
    /// For each byte of `text`, the byte of the original where the
    /// character it was made from begins; empty when the two are alike
    /// byte for byte (ASCII).
    from: Vec<u32>,
    /// The original's length.
    len: usize,
    original: &'a str,
}

impl<'a> Lowered<'a> {
    fn new(original: &'a str) -> Lowered<'a> {
        if original.is_ascii() {
            return Lowered {
                text: Cow::Owned(original.to_ascii_lowercase()),
                from: Vec::new(),
                len: original.len(),
                original,
            };
        }
        let mut text = String::with_capacity(original.len());
        let mut from = Vec::with_capacity(original.len());
        for (i, c) in original.char_indices() {
            let i = u32::try_from(i).unwrap_or(u32::MAX);
            let before = text.len();
            text.extend(c.to_lowercase());
            from.resize(text.len(), i);
            debug_assert!(text.len() > before);
        }
        Lowered {
            text: Cow::Owned(text),
            from,
            len: original.len(),
            original,
        }
    }

    /// The original's bytes that `start..end` of the lower case came
    /// from: whole characters.
    fn span(&self, start: usize, end: usize) -> (usize, usize) {
        if self.from.is_empty() {
            return (start, end);
        }
        let s = self.from[start] as usize;
        let last = self.from[end - 1] as usize;
        let e = last
            + self.original[last..]
                .chars()
                .next()
                .map_or(0, char::len_utf8);
        (s, e.min(self.len))
    }

    /// The byte of the lower case where the original's byte `i` (a
    /// character's start) went.
    fn position(&self, i: usize) -> usize {
        if self.from.is_empty() {
            return i;
        }
        // (the first byte made from it: `from` never decreases)
        self.from.partition_point(|&f| (f as usize) < i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find(text: &str, q: &str) -> Vec<SearchHit> {
        let mut hits = Vec::new();
        find_lines(text, &needle(q).unwrap(), "n.md", &mut hits, HITS_MAX);
        hits
    }

    fn shown(h: &SearchHit) -> String {
        let units: Vec<u16> = h.text.encode_utf16().collect();
        String::from_utf16(&units[h.at as usize..(h.at + h.len) as usize]).unwrap()
    }

    #[test]
    fn a_line_is_found_once_case_ignored() {
        let hits = find("# Title\n\nThe cat and the CAT.\nno\nA cat\n", "cat");
        assert_eq!(hits.len(), 2);
        assert_eq!((hits[0].line, hits[0].col), (3, 4));
        assert_eq!(hits[0].text, "The cat and the CAT.");
        assert_eq!((hits[0].at, hits[0].len), (4, 3));
        assert_eq!((hits[1].line, hits[1].col), (5, 2));
        // the phrase as typed, spaces in it too
        assert_eq!(find("a  b\na b\n", "A B")[0].line, 2);
        assert!(needle("  ").is_none());
    }

    #[test]
    fn unicode_lower_case_and_places_in_utf16() {
        // İ lowers to two characters; the match is the whole of it
        let hits = find("x İstanbul 𝄞 ÉTÉ\n", "i̇stanbul");
        assert_eq!(hits.len(), 1);
        assert_eq!(shown(&hits[0]), "İstanbul");
        // after a character of two UTF-16 units
        let hits = find("𝄞 été", "ÉTÉ");
        assert_eq!((hits[0].col, hits[0].at, hits[0].len), (3, 3, 3));
        assert_eq!(shown(&hits[0]), "été");
        // a query that is part of a lowered character finds its whole
        let hits = find("İ", "i");
        assert_eq!(shown(&hits[0]), "İ");
        // after a non-ASCII line, the lines still count
        let hits = find("ü\nü x\nx\n", "x");
        assert_eq!(hits.iter().map(|h| h.line).collect::<Vec<_>>(), [2, 3]);
    }

    #[test]
    fn a_long_line_is_cut_around_its_match() {
        let line = format!("{}needle{}", "a".repeat(10_000), "b".repeat(10_000));
        let hits = find(&line, "NEEDLE");
        let h = &hits[0];
        assert!(h.text.chars().count() <= TEXT_MAX + 2);
        assert!(h.text.starts_with('…') && h.text.ends_with('…'));
        assert_eq!(shown(h), "needle");
        assert_eq!(h.col, 10_000);
        // a match longer than the whole is cut too
        let long = "x".repeat(QUERY_MAX);
        let hits = find(&format!("{long}{long}"), &long);
        assert!(hits[0].text.chars().count() <= TEXT_MAX + 1);
        assert_eq!(hits[0].len as usize, TEXT_MAX);
        // an indented line loses its spaces, not an ellipsis
        let h = &find("    - item\n", "item")[0];
        assert_eq!(h.text, "- item");
        assert_eq!((h.at, h.col), (2, 6));
    }

    #[test]
    fn the_cap() {
        let text = "x\n".repeat(HITS_MAX + 5);
        let mut hits = Vec::new();
        assert!(find_lines(&text, "x", "n.md", &mut hits, HITS_MAX));
        assert_eq!(hits.len(), HITS_MAX);
        let mut hits = Vec::new();
        assert!(!find_lines(
            &"x\n".repeat(HITS_MAX),
            "x",
            "n.md",
            &mut hits,
            HITS_MAX
        ));
        assert_eq!(hits.len(), HITS_MAX);
    }
}

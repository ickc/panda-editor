//! The history as a `git fast-import` stream (DESIGN.md, decision 3, and
//! "Exporting the history to Git"): one commit for each version, oldest
//! first, each changing the one file its version belongs to.
//!
//! A stream and not a Git library: it needs no dependency and no `git`
//! where the editor runs, the format is documented and stable (`git help
//! fast-import`), and any Git reads it. What is written:
//!
//! ```text
//! feature done
//! commit refs/heads/main
//! mark :N                                 (N: the version's number)
//! author NAME <ADDRESS> SECONDS +0000
//! committer NAME <ADDRESS> SECONDS +0000
//! data LENGTH
//! MESSAGE
//! M 100644 inline PATH
//! data LENGTH
//! BYTES
//!
//! ...
//! done
//! ```
//!
//! A removal's commit has `D PATH` instead of the `M` and its bytes; a
//! rename's has `D OLD` before them, so that the branch's last tree is the
//! library's Markdown as the history knows it.
//!
//! `feature done` makes `git fast-import` refuse a stream that ends without
//! `done`, so an export that stopped half way is never taken for a whole
//! one.

use std::borrow::Cow;
use std::fmt;
use std::io::{self, Write};

use crate::history::{self, History, VersionRecord};

/// The author and committer when none is given: a name that says where
/// the commits come from, at an address that cannot be anyone's (the
/// `.invalid` domain is reserved for that).
pub const DEFAULT_IDENTITY: &str = "Panda <panda@panda.invalid>";

/// The branch the commits are made on.
pub const BRANCH: &str = "refs/heads/main";

#[derive(Debug)]
pub enum ExportError {
    /// Reading the history.
    Db(history::Error),
    /// Writing the stream.
    Io(io::Error),
}

impl From<history::Error> for ExportError {
    fn from(e: history::Error) -> Self {
        ExportError::Db(e)
    }
}

impl From<io::Error> for ExportError {
    fn from(e: io::Error) -> Self {
        ExportError::Io(e)
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExportError::Db(e) => write!(f, "reading the history: {e}"),
            ExportError::Io(e) => write!(f, "writing the stream: {e}"),
        }
    }
}

impl std::error::Error for ExportError {}

/// What was written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Commits written.
    pub versions: u64,
    /// Versions left out: their path has a part Git refuses (`.git` in
    /// any of its spellings; see [`git_refuses`]).
    pub skipped: u64,
    pub bytes: u64,
}

/// Whether Git refuses `path` in a tree. `git fast-import` stops the whole
/// import at such a path ("invalid path"), so those versions are left out
/// and counted instead. Its documentation asks for a canonical path (no
/// empty part, no `.` or `..`), and `core.protectNTFS` (on by default)
/// and `core.protectHFS` (on by default on macOS) refuse what those file
/// systems would take for `.git`; tried with `git fast-import` 2.52 on
/// made-up streams (the test below has the names): a part is refused
/// when, with the code points HFS+ ignores taken out, what is before a
/// `:` (an NTFS stream), its trailing dots and spaces dropped, is `.git`
/// or `git~1` (NTFS's short name for it) in any case. A page cannot open a hidden path now; an older
/// history can hold one.
pub fn git_refuses(path: &str) -> bool {
    path.split('/').any(|part| {
        if matches!(part, "" | "." | "..") {
            return true;
        }
        let plain: String = part.chars().filter(|&c| !hfs_ignores(c)).collect();
        let name = plain.split(':').next().unwrap_or("");
        let name = name.trim_end_matches(['.', ' ']);
        name.eq_ignore_ascii_case(".git") || name.eq_ignore_ascii_case("git~1")
    })
}

/// The code points HFS+ leaves out of a name when it compares names (so
/// `.g\u{200c}it` is `.git` there).
fn hfs_ignores(c: char) -> bool {
    matches!(c, '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}')
}

/// Checks an identity given as `Name <address>`, as Git writes one: a
/// name, then an address in `<` and `>`; neither may hold `<`, `>` or a
/// line break (the stream could not say where they end).
pub fn parse_identity(s: &str) -> Result<String, String> {
    let bad = || format!("{s:?}: give the identity as \"Name <address>\"");
    let (name, rest) = s.split_once('<').ok_or_else(bad)?;
    let address = rest.strip_suffix('>').ok_or_else(bad)?;
    let forbidden = |t: &str| t.contains(['<', '>', '\n', '\r', '\0']);
    if forbidden(name) || forbidden(address) || name.trim().is_empty() {
        return Err(bad());
    }
    Ok(format!("{} <{address}>", name.trim()))
}

/// Writes the whole history of `history` to `out` as a fast-import stream;
/// `identity` is `Name <address>` (see [`parse_identity`]). Only one
/// version's bytes are in memory at a time.
pub fn write_stream(
    history: &History,
    out: impl Write,
    identity: &str,
) -> Result<Summary, ExportError> {
    let mut out = Counting {
        inner: io::BufWriter::with_capacity(1 << 16, out),
        bytes: 0,
    };
    let mut versions = 0;
    out.write_all(b"feature done\n")?;
    let mut skipped = 0;
    history.each_version(|v| -> Result<(), ExportError> {
        if git_refuses(v.path) {
            skipped += 1;
        } else {
            write_commit(&mut out, v, identity)?;
            versions += 1;
        }
        Ok(())
    })?;
    out.write_all(b"done\n")?;
    out.flush()?;
    Ok(Summary {
        versions,
        skipped,
        bytes: out.bytes,
    })
}

fn write_commit(out: &mut impl Write, v: &VersionRecord<'_>, identity: &str) -> io::Result<()> {
    // Git's times are whole seconds; the history's are milliseconds (the
    // message keeps the version's number, which leads back to them)
    let seconds = v.time.div_euclid(1000);
    let message = message(v);
    write!(
        out,
        "commit {BRANCH}\nmark :{}\nauthor {identity} {seconds} +0000\n\
         committer {identity} {seconds} +0000\ndata {}\n{message}\n",
        v.n,
        message.len(),
    )?;
    if v.origin == "removed" {
        // (a path the branch never had, a file removed before Panda ever
        // opened it, is deleted without complaint: an empty commit)
        return write!(out, "D {}\n\n", quote_path(v.path));
    }
    if v.origin == "renamed"
        && let Some(old) = v.parent_path
        && old != v.path
        && !git_refuses(old)
    {
        writeln!(out, "D {}", quote_path(old))?;
    }
    write!(
        out,
        "M 100644 inline {}\ndata {}\n",
        quote_path(v.path),
        v.bytes.len()
    )?;
    out.write_all(v.bytes)?;
    // (the line break after the bytes, and the empty line after the
    // commit, are the format's optional ones: not part of the file)
    out.write_all(b"\n\n")
}

/// The commit's message: what happened to which file, in words, then the
/// version's place in Panda's history.
fn message(v: &VersionRecord<'_>) -> String {
    // a line break in a name would split the subject: such a name is
    // shown quoted, as in the stream
    let path = if v.path.chars().any(char::is_control) {
        quote_path(v.path)
    } else {
        Cow::Borrowed(v.path)
    };
    let old = v.parent_path.unwrap_or_default();
    let old = if old.chars().any(char::is_control) {
        quote_path(old)
    } else {
        Cow::Borrowed(old)
    };
    let subject = match v.origin {
        "opened" => format!("Opened {path}"),
        "saved" => format!("Saved {path}"),
        "disk" => format!("Changed outside Panda: {path}"),
        "merged" => format!("Merged a change from outside into {path}"),
        "restored" => format!("Restored an earlier version of {path}"),
        "removed" => format!("Removed {path} (moved to the trash)"),
        "renamed" if v.parent_path.is_some_and(|p| p != v.path) => {
            format!("Renamed {old} to {path}")
        }
        other => format!("{other}: {path}"),
    };
    let parent = match v.parent {
        Some(p) => format!("its parent is version {p}"),
        None => "the file's first".to_string(),
    };
    format!(
        "{subject}\n\nPanda's history: version {}, {parent}; origin {}; time {} ms.\n",
        v.n, v.origin, v.time
    )
}

/// A path as the stream takes it: as it is when it holds only printable
/// ASCII other than `"`, `\` and space; otherwise C-style quoted, with
/// `\"`, `\\`, `\t`, `\n`, `\r` and every other byte that is not printable
/// ASCII in octal (`\303\251` for `é`), as Git shows such names itself.
/// (The format requires quoting only for a line break or a leading `"`;
/// quoting every unusual name keeps each line of the stream plain ASCII.)
pub fn quote_path(path: &str) -> Cow<'_, str> {
    let plain = |b: u8| b.is_ascii_graphic() && b != b'"' && b != b'\\';
    if path.bytes().all(plain) {
        return Cow::Borrowed(path);
    }
    let mut q = String::with_capacity(path.len() + 8);
    q.push('"');
    for b in path.bytes() {
        match b {
            b'"' => q.push_str("\\\""),
            b'\\' => q.push_str("\\\\"),
            b'\t' => q.push_str("\\t"),
            b'\n' => q.push_str("\\n"),
            b'\r' => q.push_str("\\r"),
            b' ' => q.push(' '),
            b if plain(b) => q.push(char::from(b)),
            b => {
                use fmt::Write as _;
                let _ = write!(q, "\\{b:03o}");
            }
        }
    }
    q.push('"');
    Cow::Owned(q)
}

/// Counts what passes, for the summary.
struct Counting<W> {
    inner: W,
    bytes: u64,
}

impl<W: Write> Write for Counting<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.bytes += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Origin;

    /// A small history with every awkward case: line endings, a byte
    /// order mark, no final line break, bytes that are not UTF-8, names
    /// with a space, a quote, a line break, a backslash and non-ASCII
    /// letters, every origin, two versions in the same second, a rename,
    /// a removal (of a file the history had, and of one it never had), and
    /// a restore after a removal.
    fn small() -> History {
        let mut h = History::in_memory().unwrap();
        let t = 1_790_000_000_000;
        let versions: [(&str, &[u8], Origin, i64); 9] = [
            ("a.md", b"# A\n", Origin::Opened, t + 123),
            (
                "notes/b c.md",
                "\u{feff}x\r\ny".as_bytes(),
                Origin::Opened,
                t + 1_000,
            ),
            ("a.md", b"# A\n\nmore\n", Origin::Saved, t + 1_500),
            ("a.md", b"caf\xe9\n", Origin::Disk, t + 2_000),
            ("say \"hi\".md", b"", Origin::Opened, t + 2_000),
            ("line\nbreak.md", b"one\rtwo\r", Origin::Opened, t + 2_999),
            (
                "caf\u{e9}/\u{1f600}\\x.md",
                "é\n".as_bytes(),
                Origin::Merged,
                t + 3_000,
            ),
            ("a.md", b"# A\n", Origin::Restored, t + 4_000),
            (
                "notes/b c.md",
                "\u{feff}x\r\ny\r\n".as_bytes(),
                Origin::Saved,
                t + 5_000,
            ),
        ];
        for (path, bytes, origin, time) in versions {
            h.record_at(path, bytes, origin, time).unwrap();
        }
        let renamed =
            |from: &str, to: &str, bytes: &[u8]| (from.into(), to.into(), Some(bytes.to_vec()));
        h.renamed_at(
            [renamed(
                "notes/b c.md",
                "notes/renamed.md",
                "\u{feff}x\r\ny\r\n".as_bytes(),
            )],
            t + 6_000,
        )
        .unwrap();
        h.removed_at(
            [
                ("a.md".into(), b"# A\n".to_vec()),
                ("never.md".into(), b"n".to_vec()),
            ],
            t + 7_000,
        )
        .unwrap();
        // the same bytes as the removal's: a version all the same
        h.record_at("a.md", b"# A\n", Origin::Restored, t + 8_000)
            .unwrap();
        h
    }

    fn stream(h: &History, identity: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let summary = write_stream(h, &mut out, identity).unwrap();
        assert_eq!(summary.bytes, out.len() as u64);
        out
    }

    #[test]
    fn the_stream_is_exactly_the_expected_bytes() {
        let got = stream(&small(), DEFAULT_IDENTITY);
        let mut want: Vec<u8> = Vec::new();
        let id = "Panda <panda@panda.invalid>";
        let mut commit_with = |n: u32, secs: u64, msg: &str, changes: &[u8]| {
            want.extend(
                format!(
                    "commit refs/heads/main\nmark :{n}\nauthor {id} {secs} +0000\n\
                     committer {id} {secs} +0000\ndata {}\n{msg}\n",
                    msg.len(),
                )
                .as_bytes(),
            );
            want.extend(changes);
            want.extend(b"\n");
        };
        let m = |path: &str, bytes: &[u8]| {
            let mut out = format!("M 100644 inline {path}\ndata {}\n", bytes.len()).into_bytes();
            out.extend(bytes);
            out.push(b'\n');
            out
        };
        let mut commit = |n: u32, secs: u64, msg: &str, path: &str, bytes: &[u8]| {
            commit_with(n, secs, msg, &m(path, bytes));
        };
        commit(
            1,
            1_790_000_000,
            "Opened a.md\n\nPanda's history: version 1, the file's first; origin opened; \
             time 1790000000123 ms.\n",
            "a.md",
            b"# A\n",
        );
        commit(
            2,
            1_790_000_001,
            "Opened notes/b c.md\n\nPanda's history: version 2, the file's first; origin \
             opened; time 1790000001000 ms.\n",
            "\"notes/b c.md\"",
            b"\xef\xbb\xbfx\r\ny",
        );
        commit(
            3,
            1_790_000_001,
            "Saved a.md\n\nPanda's history: version 3, its parent is version 1; origin saved; \
             time 1790000001500 ms.\n",
            "a.md",
            b"# A\n\nmore\n",
        );
        commit(
            4,
            1_790_000_002,
            "Changed outside Panda: a.md\n\nPanda's history: version 4, its parent is version \
             3; origin disk; time 1790000002000 ms.\n",
            "a.md",
            b"caf\xe9\n",
        );
        commit(
            5,
            1_790_000_002,
            "Opened say \"hi\".md\n\nPanda's history: version 5, the file's first; origin \
             opened; time 1790000002000 ms.\n",
            "\"say \\\"hi\\\".md\"",
            b"",
        );
        commit(
            6,
            1_790_000_002,
            "Opened \"line\\nbreak.md\"\n\nPanda's history: version 6, the file's first; \
             origin opened; time 1790000002999 ms.\n",
            "\"line\\nbreak.md\"",
            b"one\rtwo\r",
        );
        commit(
            7,
            1_790_000_003,
            "Merged a change from outside into caf\u{e9}/\u{1f600}\\x.md\n\nPanda's history: \
             version 7, the file's first; origin merged; time 1790000003000 ms.\n",
            "\"caf\\303\\251/\\360\\237\\230\\200\\\\x.md\"",
            "é\n".as_bytes(),
        );
        commit(
            8,
            1_790_000_004,
            "Restored an earlier version of a.md\n\nPanda's history: version 8, its parent is \
             version 4; origin restored; time 1790000004000 ms.\n",
            "a.md",
            b"# A\n",
        );
        commit(
            9,
            1_790_000_005,
            "Saved notes/b c.md\n\nPanda's history: version 9, its parent is version 2; origin \
             saved; time 1790000005000 ms.\n",
            "\"notes/b c.md\"",
            b"\xef\xbb\xbfx\r\ny\r\n",
        );
        let mut rename = b"D \"notes/b c.md\"\n".to_vec();
        rename.extend(m("notes/renamed.md", b"\xef\xbb\xbfx\r\ny\r\n"));
        commit_with(
            10,
            1_790_000_006,
            "Renamed notes/b c.md to notes/renamed.md\n\nPanda's history: version 10, its parent \
             is version 9; origin renamed; time 1790000006000 ms.\n",
            &rename,
        );
        commit_with(
            11,
            1_790_000_007,
            "Removed a.md (moved to the trash)\n\nPanda's history: version 11, its parent is \
             version 8; origin removed; time 1790000007000 ms.\n",
            b"D a.md\n",
        );
        commit_with(
            12,
            1_790_000_007,
            "Removed never.md (moved to the trash)\n\nPanda's history: version 12, the file's \
             first; origin removed; time 1790000007000 ms.\n",
            b"D never.md\n",
        );
        commit_with(
            13,
            1_790_000_008,
            "Restored an earlier version of a.md\n\nPanda's history: version 13, its parent is \
             version 11; origin restored; time 1790000008000 ms.\n",
            &m("a.md", b"# A\n"),
        );
        let mut whole = b"feature done\n".to_vec();
        whole.extend(want);
        whole.extend(b"done\n");
        assert_eq!(
            String::from_utf8_lossy(&got),
            String::from_utf8_lossy(&whole)
        );
        assert_eq!(got, whole);
    }

    /// A history with large files (kept in pieces) gives the stream, byte
    /// for byte, that the same history kept whole gives (as schema 2 kept
    /// every text), and each large version's bytes are in it exactly.
    #[test]
    fn large_files_in_pieces_give_the_same_stream_as_whole() {
        let noise = |len: usize, seed: u64| -> Vec<u8> {
            let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
            (0..len)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    x as u8
                })
                .collect()
        };
        let mut big = noise(2 << 20, 1);
        let other = noise(history::WHOLE_MAX + 1, 2);
        let build = |whole_max: usize| {
            let mut h = History::in_memory().unwrap();
            h.keep_whole_up_to(whole_max);
            let t = 1_790_000_000_000;
            let mut big = big.clone();
            h.record_at("n.ipynb", &big, Origin::Opened, t).unwrap();
            h.record_at("a.md", b"# A\n", Origin::Opened, t + 1)
                .unwrap();
            h.record_at("o.bin", &other, Origin::Opened, t + 2).unwrap();
            for i in 0..3 {
                big.splice(500_000 * (i + 1)..500_000 * (i + 1), *b"x\n");
                h.record_at("n.ipynb", &big, Origin::Saved, t + 10 + i as i64)
                    .unwrap();
            }
            h.renamed_at(
                [("n.ipynb".into(), "m.ipynb".into(), Some(big.clone()))],
                t + 20,
            )
            .unwrap();
            h.removed_at([("o.bin".into(), other.clone())], t + 30)
                .unwrap();
            h
        };
        let pieces = build(history::WHOLE_MAX);
        let whole = build(usize::MAX);
        assert!(pieces.sizes().unwrap().pieces > 0);
        assert_eq!(whole.sizes().unwrap().pieces, 0);
        let got = stream(&pieces, DEFAULT_IDENTITY);
        assert!(got == stream(&whole, DEFAULT_IDENTITY));
        big.splice(500_000..500_000, *b"x\n");
        let mut want = format!("M 100644 inline n.ipynb\ndata {}\n", big.len()).into_bytes();
        want.extend(&big);
        assert!(got.windows(want.len()).any(|w| w == want));
    }

    #[test]
    fn two_runs_give_the_same_bytes() {
        let h = small();
        assert_eq!(stream(&h, DEFAULT_IDENTITY), stream(&h, DEFAULT_IDENTITY));
        // and another identity changes only the identity's lines
        let other = stream(&h, "Someone <someone@example.org>");
        let text = String::from_utf8_lossy(&other);
        assert_eq!(text.matches("Someone <someone@example.org> ").count(), 26);
        assert!(!text.contains("panda.invalid"));
    }

    #[test]
    fn an_empty_history_is_a_stream_with_nothing_in_it() {
        let h = History::in_memory().unwrap();
        assert_eq!(stream(&h, DEFAULT_IDENTITY), b"feature done\ndone\n");
    }

    #[test]
    fn paths_through_a_git_folder_are_left_out_and_counted() {
        let mut h = History::in_memory().unwrap();
        for path in [".git/x.md", "a/.GIT/y.md", "a.git/z.md", ".gitx.md"] {
            h.record_at(path, b"x", Origin::Opened, 1000).unwrap();
        }
        let mut out = Vec::new();
        let summary = write_stream(&h, &mut out, DEFAULT_IDENTITY).unwrap();
        assert_eq!((summary.versions, summary.skipped), (2, 2));
        let text = String::from_utf8(out).unwrap();
        assert!(text.contains("inline a.git/z.md\n") && text.contains("inline .gitx.md\n"));
        assert!(!text.contains(".git/x.md") && !text.contains("y.md"));
    }

    /// The names `git fast-import` 2.52 refused, with `core.protectNTFS`
    /// and `core.protectHFS` on, and some it took (tried on made-up
    /// streams, 2026-11-25).
    #[test]
    fn every_spelling_git_refuses() {
        for refused in [
            ".git/x.md",
            ".GIT/x.md",
            "a/.git",
            "git~1/x.md",
            "GIT~1/x.md",
            ".git./x.md",
            ".git /x.md",
            ".git. ./x.md",
            "git~1./x.md",
            ".git::$INDEX_ALLOCATION/x.md",
            ".git:foo/x.md",
            "GiT~1::$x/y.md",
            ".git\u{200c}/x.md",
            ".g\u{200c}it/x.md",
            "\u{200c}.git/x.md",
            ".git\u{200d}/x.md",
            ".git\u{200e}/x.md",
            ".git\u{200f}/x.md",
            ".git\u{202a}/x.md",
            ".git\u{206a}/x.md",
            ".git\u{206f}/x.md",
            ".git\u{feff}/x.md",
            "a/./b.md",
            "a/../b.md",
            "a//b.md",
            "./x.md",
            "x/.",
            ".",
            "..",
        ] {
            assert!(git_refuses(refused), "{refused:?}");
        }
        for taken in [
            "ok/x.md",
            "a.git/z.md",
            ".gitx.md",
            ".gitmodules",
            ".git~1/x.md",
            "git~2/x.md",
            "\u{200b}.git/x.md",
            "a\\b.md",
        ] {
            assert!(!git_refuses(taken), "{taken:?}");
        }
    }

    #[test]
    fn identities() {
        assert_eq!(
            parse_identity("Ann Example <ann@example.org>").unwrap(),
            "Ann Example <ann@example.org>"
        );
        assert_eq!(parse_identity("  Ann   <a@b>").unwrap(), "Ann <a@b>");
        // an empty address is Git's own way to say there is none
        assert_eq!(parse_identity("Ann <>").unwrap(), "Ann <>");
        for bad in [
            "Ann",
            "<a@b>",
            "Ann <a@b",
            "Ann <a@b> x",
            "A<n <a@b>",
            "Ann <a<b>",
            "Ann\n <a@b>",
            "Ann <a\n@b>",
        ] {
            assert!(parse_identity(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn quoting() {
        assert_eq!(quote_path("a/b-c_d.md"), "a/b-c_d.md");
        assert_eq!(quote_path("a b.md"), "\"a b.md\"");
        assert_eq!(quote_path("\"q.md"), "\"\\\"q.md\"");
        assert_eq!(quote_path("t\tr\r.md"), "\"t\\tr\\r.md\"");
        assert_eq!(quote_path("\u{7}.md"), "\"\\007.md\"");
        assert_eq!(quote_path("é.md"), "\"\\303\\251.md\"");
    }
}

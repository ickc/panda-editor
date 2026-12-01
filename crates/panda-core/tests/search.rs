//! Search in the notes' text (`search.rs`) over a library on disk: what the
//! list hides is not searched, links out of the library are not followed,
//! files that are not UTF-8 or too large are counted and left, an open
//! document is searched by its text in the core, and the answer is
//! bounded.

use std::fs;
use std::path::Path;

use panda_core::Library;
use panda_core::search::{FILE_MAX, Found, HITS_MAX, search};

fn found(v: &Library, q: &str) -> Found {
    search(v, q, false, |_| None).unwrap()
}

fn places(f: &Found) -> Vec<(String, u32)> {
    f.hits.iter().map(|h| (h.path.clone(), h.line)).collect()
}

fn library() -> (tempfile::TempDir, Library) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path();
    fs::write(root.join("a.md"), "# A\n\nThe Kalman filter.\n").unwrap();
    fs::create_dir(root.join("sub")).unwrap();
    // CRLF, a byte order mark: lines as the editor counts them
    fs::write(root.join("sub/b.md"), "\u{feff}one\r\ntwo\r\nkalman\r\n").unwrap();
    fs::write(root.join("sub/old.md"), "x\ry\rKALMAN\r").unwrap();
    // a file of text: searched as a note is
    fs::write(root.join("notes.txt"), "kalman\n").unwrap();
    // of no kind, or hidden: never searched
    fs::write(root.join("img.png"), "kalman\n").unwrap();
    fs::create_dir(root.join(".hidden")).unwrap();
    fs::write(root.join(".hidden/h.md"), "kalman\n").unwrap();
    fs::write(root.join(".dot.md"), "kalman\n").unwrap();
    let v = Library::open(root).unwrap();
    (d, v)
}

#[test]
fn the_notes_the_list_shows_and_no_other() {
    let (_d, v) = library();
    let f = found(&v, "kalman");
    assert_eq!(
        places(&f),
        [
            ("a.md".into(), 3),
            ("notes.txt".into(), 1),
            ("sub/b.md".into(), 3),
            ("sub/old.md".into(), 3)
        ]
    );
    assert!(!f.more);
    assert_eq!(f.skipped, 0);
    // the byte order mark is not the text's
    assert_eq!(found(&v, "one").hits[0].col, 0);
    // nothing for an empty query
    assert!(found(&v, "  ").hits.is_empty());
}

#[cfg(unix)]
#[test]
fn links_out_of_the_library_are_not_followed() {
    use std::os::unix::fs::symlink;
    let (d, v) = library();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.md"), "secret kalman\n").unwrap();
    fs::create_dir(outside.path().join("dir")).unwrap();
    fs::write(outside.path().join("dir/s.md"), "secret kalman\n").unwrap();
    symlink(outside.path().join("secret.md"), d.path().join("out.md")).unwrap();
    symlink(outside.path().join("dir"), d.path().join("outdir")).unwrap();
    // a link to a note inside: the note is searched once
    symlink(d.path().join("a.md"), d.path().join("again.md")).unwrap();
    // a note's name for a file of another kind: not listed
    symlink(d.path().join("notes.txt"), d.path().join("txt.md")).unwrap();
    let f = found(&v, "kalman");
    assert!(f.hits.iter().all(|h| !h.text.contains("secret")));
    let paths: Vec<&str> = f.hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(paths, ["a.md", "notes.txt", "sub/b.md", "sub/old.md"]);
}

#[test]
fn files_that_are_not_text_or_too_large_are_counted_and_left() {
    let (d, v) = library();
    fs::write(d.path().join("latin1.md"), b"caf\xe9 kalman\n").unwrap();
    fs::write(d.path().join("binary.md"), [0xff, 0xfe, 0, 0, 1, 2, 3]).unwrap();
    // NUL bytes are UTF-8: searched as they are
    fs::write(d.path().join("nul.md"), "a\0b kalman\0\n").unwrap();
    let big = fs::File::create(d.path().join("big.md")).unwrap();
    big.set_len(FILE_MAX + 1).unwrap();
    let f = found(&v, "kalman");
    assert_eq!(f.skipped, 3);
    let paths: Vec<&str> = f.hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(
        paths,
        ["a.md", "notes.txt", "nul.md", "sub/b.md", "sub/old.md"]
    );
    assert_eq!(f.hits[2].text, "a\0b kalman\0");
}

#[test]
fn an_open_document_is_searched_by_its_text() {
    let (d, v) = library();
    let a = d.path().join("a.md").canonicalize().unwrap();
    let f = search(&v, "kalman", false, |p: &Path| {
        (p == a).then(|| "typed, not saved:\nno filter\nKalman again\n".to_string())
    })
    .unwrap();
    assert_eq!(f.hits[0].path, "a.md");
    assert_eq!(f.hits[0].line, 3);
    assert_eq!(f.hits[0].text, "Kalman again");
}

/// One folder that cannot be read (mode 000) is skipped: the rest of the
/// library is listed and searched (it once
/// emptied the tree and broke search). The root must be readable.
#[cfg(unix)]
#[test]
fn an_unreadable_folder_is_skipped() {
    use std::os::unix::fs::PermissionsExt;
    let (d, v) = library();
    let locked = d.path().join("locked");
    fs::create_dir(&locked).unwrap();
    fs::write(locked.join("l.md"), "kalman\n").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let readable_anyway = fs::read_dir(&locked).is_ok(); // run as root
    let listed = v.list();
    let f = search(&v, "kalman", false, |_| None);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if readable_anyway {
        eprintln!("skipped: a folder of mode 000 is readable here (root?)");
        return;
    }
    let listed = listed.unwrap();
    assert!(listed.folders.contains(&"locked".to_string()));
    assert!(listed.files.iter().any(|e| e.path == "a.md"));
    assert_eq!(places(&f.unwrap()).len(), 4);
    // the root itself still errs
    let root = tempfile::tempdir().unwrap();
    let rv = Library::open(root.path()).unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o000)).unwrap();
    let r = rv.list();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(r.is_err());
}

#[test]
fn the_answer_is_bounded() {
    let (d, v) = library();
    for i in 0..30 {
        fs::write(d.path().join(format!("n{i:02}.md")), "kalman\n".repeat(5)).unwrap();
    }
    let f = found(&v, "kalman");
    assert_eq!(f.hits.len(), HITS_MAX);
    assert!(f.more);
    // a very long line of one file: one hit, its text cut
    fs::write(d.path().join("long.md"), "kalman ".repeat(1 << 20)).unwrap();
    let f = found(&v, "Kalman");
    let long = f.hits.iter().find(|h| h.path == "long.md").unwrap();
    assert!(long.text.chars().count() <= panda_core::search::TEXT_MAX + 2);
    assert_eq!(f.hits.iter().filter(|h| h.path == "long.md").count(), 1);
}

/// The time of one search over a library of 3,000 notes as the browser
/// tests make (`e2e/global-setup.ts`), and over 3,000 notes of about
/// 3 KB each; printed, not checked. Run it in a release build:
///
///     cargo test --release -p panda-core --test search -- --ignored --nocapture
#[test]
#[ignore = "a measurement: run it by hand, in a release build"]
fn time_of_a_search() {
    let topics = [
        "algebra",
        "biology",
        "chemistry",
        "drafts",
        "economics",
        "physics",
        "reading",
        "travel",
    ];
    let make = |body: &dyn Fn(usize, &str) -> String| {
        let d = tempfile::tempdir().unwrap();
        for i in 0..3000 {
            let topic = topics[i % topics.len()];
            let year = 2010 + (i / topics.len()) % 15;
            let dir = d
                .path()
                .join(format!("many/{topic}/{year}/part-{}", i / 400));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(format!("note {i:04} {topic}.md")), body(i, topic)).unwrap();
        }
        d
    };
    let paragraph = "Some prose of a note, with a [link](other.md), *emphasis* and a formula \
                     $e^{i\\pi} + 1 = 0$, long enough to wrap in the editor at most widths.\n\n";
    for (what, d) in [
        (
            "the browser tests' library (3,000 notes of a few bytes)",
            make(&|i, topic| format!("# Note {i}\n\nAbout {topic}.\n")),
        ),
        (
            "3,000 notes of about 3 KB (9 MB)",
            make(&|i, topic| format!("# Note {i}\n\nAbout {topic}.\n\n{}", paragraph.repeat(20))),
        ),
    ] {
        let v = Library::open(d.path()).unwrap();
        for q in ["zebra crossing", "about physics", "Note"] {
            let _ = found(&v, q); // (the disk's cache)
            let runs = 10;
            let t = std::time::Instant::now();
            let mut f = Found::default();
            for _ in 0..runs {
                f = found(&v, q);
            }
            let each = t.elapsed() / runs;
            println!(
                "{what}: {q:?}: {each:.1?} a search ({} lines, more: {})",
                f.hits.len(),
                f.more
            );
        }
    }
}

/// A notebook of these Markdown cells' sources.
fn notebook(sources: &[&str]) -> String {
    let cells: Vec<serde_json::Value> = sources
        .iter()
        .map(|s| serde_json::json!({"cell_type": "markdown", "metadata": {}, "source": s}))
        .collect();
    serde_json::json!({"cells": cells, "metadata": {}, "nbformat": 4, "nbformat_minor": 4})
        .to_string()
}

#[test]
fn a_notebook_is_searched_by_its_text_kept_while_its_file_is_the_same() {
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("n.ipynb");
    fs::write(&file, notebook(&["# One", "The Kalman filter."])).unwrap();
    fs::write(d.path().join("broken.ipynb"), "{\"cells\": [").unwrap();
    let v = Library::open(d.path()).unwrap();
    // the line is the text's (the editor's), not the JSON's
    let text = panda_core::notebook::Notebook::read(fs::read(&file).unwrap())
        .unwrap()
        .text()
        .to_string();
    let line = text.lines().position(|l| l.contains("Kalman")).unwrap() as u32 + 1;
    let f = found(&v, "kalman");
    assert_eq!(places(&f), [("n.ipynb".into(), line)]);
    // one that is not a notebook is counted, not searched
    assert_eq!(f.skipped, 1);
    let file = file.canonicalize().unwrap();
    assert!(panda_core::search::NotebookTexts::is_kept(&file));
    // changed (another size): read again
    fs::write(&file, notebook(&["# One", "The Wiener filter, now."])).unwrap();
    assert!(found(&v, "kalman").hits.is_empty());
    assert_eq!(found(&v, "wiener").hits.len(), 1);
}

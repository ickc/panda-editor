//! DESIGN.md's integrity rules 1, 2, 4, 5 and 7, each with its tests.
//! (Rule 3, the journal, is in panda-server's `kills.rs`, and rule 6,
//! outside changes, in its `outside.rs`.)

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use panda_core::encoding::{self, Endings};
use panda_core::library::confine;
use panda_core::save::write_atomic;
use panda_core::{ChangeSet, Document, Library, LineEnding, PathError, Update};
use proptest::prelude::*;

const ENDINGS: [LineEnding; 3] = [LineEnding::Lf, LineEnding::Crlf, LineEnding::Cr];

/// A file: lines (of text that has no line break), each ended by one of
/// `endings`, the last maybe not ended, maybe a byte order mark.
fn file() -> impl Strategy<Value = (Vec<u8>, bool, Vec<usize>)> {
    let line = prop::collection::vec(
        prop::sample::select(&["a", "é", "😀", " ", "\u{feff}"][..]),
        0..6,
    )
    .prop_map(|p| p.concat());
    (
        prop::collection::vec((line, 0usize..3), 0..12),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(|(lines, bom, last_ended)| {
            let mut s = String::new();
            let mut used = Vec::new();
            if bom {
                s.push('\u{feff}');
            }
            let n = lines.len();
            for (i, (text, mut e)) in lines.into_iter().enumerate() {
                // `\r` then an empty line ended by `\n` is one `\r\n`
                if text.is_empty() && e == 0 && used.last() == Some(&2) {
                    e = 2;
                }
                s.push_str(&text);
                if i + 1 < n || last_ended {
                    s.push_str(ENDINGS[e].as_str());
                    used.push(e);
                }
            }
            // (a line may begin with U+FEFF too: at the start it is the
            // byte order mark)
            let bom = s.starts_with('\u{feff}');
            (s.into_bytes(), bom, used)
        })
}

/// The same file with every ending made `e`.
fn uniform(bytes: &[u8], e: LineEnding) -> Vec<u8> {
    let (text, f) = encoding::decode(bytes).unwrap();
    encoding::encode(&text, f.bom, e)
}

fn insert_at_end(doc: &mut Document, s: &str) {
    let len = doc.text().encode_utf16().count();
    let mut insert = vec![serde_json::json!(0)];
    insert.extend(s.split('\n').map(serde_json::Value::from));
    let set: ChangeSet = serde_json::from_value(serde_json::json!([len, insert])).unwrap();
    let v = doc.version();
    let u = Update {
        client: "t".into(),
        changes: set,
    };
    assert_eq!(doc.push(v, vec![u]), Ok(true));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    /// Rule 1: opened and saved with no edit, byte for byte the same; and a
    /// file with one kind of ending is written back from its text exactly
    /// (so an edit undone gives the file back too).
    #[test]
    fn rule_1_round_trip((bytes, _, _) in file(), e in 0usize..3) {
        let doc = Document::load(&bytes).unwrap();
        prop_assert_eq!(&doc.snapshot().bytes, &bytes);
        let one = uniform(&bytes, ENDINGS[e]);
        let (text, f) = encoding::decode(&one).unwrap();
        prop_assert!(matches!(f.endings, Endings::Uniform(_)));
        let ending = match f.endings { Endings::Uniform(x) | Endings::Mixed { most: x } => x };
        prop_assert_eq!(encoding::encode(&text, f.bom, ending), one);
    }

    /// Rule 4: after an edit (here a new line), every line ends with the
    /// file's ending, or with the most frequent one if it had several; the
    /// byte order mark is kept; the last line is ended only if it was (the
    /// edit adds a line break and text after it).
    #[test]
    fn rule_4_endings((bytes, bom, used) in file()) {
        let mut doc = Document::load(&bytes).unwrap();
        let mixed = matches!(doc.format().endings, Endings::Mixed { .. });
        insert_at_end(&mut doc, "\nnew");
        let s = doc.snapshot();
        prop_assert_eq!(s.normalized.is_some(), mixed);
        let (text, f) = encoding::decode(&s.bytes).unwrap();
        prop_assert_eq!(f.bom, bom);
        let mut counts = [0usize; 3];
        for e in &used { counts[*e] += 1; }
        let most = if counts[0] >= counts[1] && counts[0] >= counts[2] { 0 } else if counts[1] >= counts[2] { 1 } else { 2 };
        prop_assert_eq!(f.endings, Endings::Uniform(ENDINGS[most]));
        prop_assert!(text.ends_with("\nnew"));
    }
}

#[test]
fn rule_4_examples() {
    let mut doc = Document::load(b"one\r\ntwo\r\n").unwrap();
    insert_at_end(&mut doc, "three\nfour");
    assert_eq!(doc.snapshot().bytes, b"one\r\ntwo\r\nthree\r\nfour");
    let mut doc = Document::load("\u{feff}x\n".as_bytes()).unwrap();
    insert_at_end(&mut doc, "y");
    assert_eq!(doc.snapshot().bytes, "\u{feff}x\ny".as_bytes());
    // mixed: two `\r\n`, one `\n`; written with `\r\n` after the first edit
    let mut doc = Document::load(b"a\r\nb\nc\r\n").unwrap();
    insert_at_end(&mut doc, "d");
    let s = doc.snapshot();
    assert_eq!(s.bytes, b"a\r\nb\r\nc\r\nd");
    assert_eq!(s.normalized, Some(LineEnding::Crlf));
}

#[test]
fn rule_5_not_utf8_refused() {
    for bytes in [
        &b"caf\xe9"[..],
        b"\xff\xfeh\x00i\x00",
        b"\xc0\x80",
        b"ok\n\xed\xa0\x80",
    ] {
        assert!(Document::load(bytes).is_err(), "{bytes:?}");
    }
}

#[test]
fn rule_2_save_replaces_whole() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.md");
    fs::write(&path, "old").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    }
    write_atomic(&path, b"new text").unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"new text");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
    }
    // no temporary file is left
    let names: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, vec![std::ffi::OsString::from("a.md")]);
}

#[test]
fn rule_2_a_failed_save_leaves_the_file() {
    let dir = tempfile::tempdir().unwrap();
    // the target is a folder: the rename fails, the temporary file goes
    let path = dir.path().join("a.md");
    fs::create_dir(&path).unwrap();
    fs::write(path.join("inside"), "x").unwrap();
    assert!(write_atomic(&path, b"new").is_err());
    assert_eq!(fs::read(path.join("inside")).unwrap(), b"x");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

/// Rule 2 against a kill: a child process saves two contents in turn as
/// fast as it can; it is killed at varied moments, and the file must be
/// one of the two each time. (A kill tests the rename, not the flushes: a
/// power cut cannot be made here.)
#[test]
fn rule_2_kill_mid_save() {
    let a = vec![b'a'; 1 << 20];
    let b = vec![b'b'; 3 << 19];
    if let Some(target) = std::env::var_os("PANDA_SAVE_LOOP") {
        let target = Path::new(&target);
        loop {
            write_atomic(target, &a).unwrap();
            write_atomic(target, &b).unwrap();
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("doc.md");
    fs::write(&target, &a).unwrap();
    let exe = std::env::current_exe().unwrap();
    for i in 0..25u64 {
        let mut child = Command::new(&exe)
            .args([
                "rule_2_kill_mid_save",
                "--exact",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("PANDA_SAVE_LOOP", &target)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(20 + (i * 37) % 90));
        child.kill().unwrap();
        child.wait().unwrap();
        let now = fs::read(&target).unwrap();
        assert!(
            now == a || now == b,
            "a mix of {} bytes after kill {i}",
            now.len()
        );
    }
}

/// Rule 7: no absolute path, no `..`, no symbolic link out of the root.
#[test]
fn rule_7_paths_are_confined() {
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.md"), "secret").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("sub")).unwrap();
    fs::write(root.join("a.md"), "a").unwrap();
    fs::write(root.join("sub/b.md"), "b").unwrap();
    fs::write(root.join("notes.txt"), "t").unwrap();
    fs::create_dir(root.join(".hidden")).unwrap();
    fs::write(root.join(".hidden/h.md"), "h").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(outside.path().join("secret.md"), root.join("out.md")).unwrap();
        symlink(outside.path(), root.join("outdir")).unwrap();
        symlink(root.join("sub/b.md"), root.join("in.md")).unwrap();
        symlink("../a.md", root.join("sub/rel.md")).unwrap();
        symlink(root.join("notes.txt"), root.join("txt.md")).unwrap();
    }
    let library = Library::open(root).unwrap();
    let root = library.root().to_path_buf();
    for bad in [
        "",
        "/etc/passwd",
        "../x.md",
        "sub/../a.md",
        "./a.md",
        "sub//b.md",
        "sub/",
        "sub\\b.md",
        "a.md\0",
        "..",
    ] {
        assert!(
            matches!(confine(&root, bad), Err(PathError::Outside)),
            "{bad:?}"
        );
    }
    let outside_root = outside.path().canonicalize().unwrap();
    let up = format!("{}", outside_root.join("secret.md").display());
    assert!(matches!(library.resolve(&up), Err(PathError::Outside)));
    assert!(matches!(
        library.resolve("missing.md"),
        Err(PathError::NotFound)
    ));
    assert!(matches!(
        library.resolve_markdown("notes.txt"),
        Err(PathError::NotMarkdown)
    ));
    assert_eq!(
        library.resolve_markdown("sub/b.md").unwrap(),
        root.join("sub/b.md")
    );
    #[cfg(unix)]
    {
        assert!(matches!(library.resolve("out.md"), Err(PathError::Outside)));
        assert!(matches!(
            library.resolve("outdir/secret.md"),
            Err(PathError::Outside)
        ));
        // links that stay inside lead to their target
        assert_eq!(
            library.resolve_markdown("in.md").unwrap(),
            root.join("sub/b.md")
        );
        assert_eq!(
            library.resolve_markdown("sub/rel.md").unwrap(),
            root.join("a.md")
        );
        // a Markdown name for a file that is not Markdown
        assert!(matches!(
            library.resolve_markdown("txt.md"),
            Err(PathError::NotMarkdown)
        ));
        // a name of one kind for a file of another: not a document (a
        // file has one kind, whichever name it is reached by)
        assert!(matches!(
            library.resolve_document("txt.md"),
            Err(PathError::NotADocument)
        ));
    }
    // a file of text is a document of its own kind
    assert_eq!(
        library.resolve_document("notes.txt").unwrap(),
        (root.join("notes.txt"), panda_core::Kind::Text)
    );
    let listed: Vec<String> = library
        .list()
        .unwrap()
        .files
        .into_iter()
        .map(|f| f.path)
        .collect();
    #[cfg(unix)]
    assert_eq!(
        listed,
        ["a.md", "in.md", "notes.txt", "sub/b.md", "sub/rel.md"]
    );
    #[cfg(not(unix))]
    assert_eq!(listed, ["a.md", "notes.txt", "sub/b.md"]);
    // hidden: neither opened nor served, as given or through a link,
    // and not a history's name either
    for hidden in [".hidden/h.md", ".hidden", "sub/.x.md"] {
        assert!(
            matches!(library.resolve(hidden), Err(PathError::Hidden)),
            "{hidden}"
        );
    }
    assert!(matches!(
        library.key_of(".panda/trash/a.md"),
        Err(PathError::Hidden)
    ));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join(".hidden/h.md"), root.join("to-hidden.md")).unwrap();
        assert!(matches!(
            library.resolve_markdown("to-hidden.md"),
            Err(PathError::Hidden)
        ));
    }
}

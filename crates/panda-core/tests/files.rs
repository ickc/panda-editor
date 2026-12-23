//! Making, renaming, moving and removing notes and folders (`files.rs`),
//! on the file system alone: the rules for names, confinement to the library
//! with symbolic links, a rename that changes only the case, and a trash
//! that holds every byte of what was removed, whatever it is.

#[path = "../src/test_system.rs"]
mod test_system;

use std::fs;
use std::path::Path;

use panda_core::files::{OpError, TRASH, document_files};
use panda_core::{ErrorCode, Library};

fn library() -> (tempfile::TempDir, Library) {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("a.md"), "# A\n").unwrap();
    fs::create_dir(d.path().join("notes")).unwrap();
    fs::write(d.path().join("notes/b.md"), "b\r\n").unwrap();
    let v = Library::open(d.path()).unwrap();
    (d, v)
}

fn code<T: std::fmt::Debug>(r: Result<T, OpError>) -> ErrorCode {
    r.unwrap_err().code
}

/// Every file under `dir` with its bytes, relative, sorted.
fn tree(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let kind = e.file_type().unwrap();
            if kind.is_dir() {
                todo.push(e.path());
            } else {
                let rel = e
                    .path()
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                let bytes = if kind.is_symlink() {
                    format!("-> {}", fs::read_link(e.path()).unwrap().display()).into_bytes()
                } else {
                    fs::read(e.path()).unwrap()
                };
                out.push((rel, bytes));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn a_note_is_made_with_md_and_its_folders() {
    let (d, v) = library();
    assert_eq!(v.create_note("idea", "# Idea\n").unwrap(), "idea.md");
    assert_eq!(fs::read(d.path().join("idea.md")).unwrap(), b"# Idea\n");
    assert_eq!(
        v.create_note("projects/2026/plan.markdown", "").unwrap(),
        "projects/2026/plan.markdown"
    );
    assert!(d.path().join("projects/2026/plan.markdown").is_file());
    // refused when anything is there, a note or a folder, in any case
    assert_eq!(code(v.create_note("idea.md", "x")), ErrorCode::Exists);
    assert_eq!(code(v.create_note("a", "x")), ErrorCode::Exists);
    assert_eq!(code(v.create_note("IDEA", "x")), ErrorCode::BadName);
    assert_eq!(fs::read(d.path().join("idea.md")).unwrap(), b"# Idea\n");
    // a folder in the way of a folder's name
    fs::write(d.path().join("file"), "f").unwrap();
    assert_eq!(code(v.create_note("file/x", "")), ErrorCode::Exists);
    // a folder
    assert_eq!(v.create_folder("projects/empty").unwrap(), "projects/empty");
    assert!(d.path().join("projects/empty").is_dir());
    assert_eq!(code(v.create_folder("projects/empty")), ErrorCode::Exists);
    assert_eq!(code(v.create_folder("Projects")), ErrorCode::BadName);
}

#[test]
fn names_are_checked_where_they_are_new() {
    let (d, v) = library();
    for (rel, want) in [
        ("", ErrorCode::BadName),
        ("a/", ErrorCode::BadName),
        ("/a", ErrorCode::BadName),
        ("a//b", ErrorCode::BadName),
        (".hidden", ErrorCode::BadName),
        ("notes/.hidden", ErrorCode::BadName),
        (".panda/x", ErrorCode::BadName),
        ("..", ErrorCode::BadName),
        ("../outside", ErrorCode::BadName),
        ("x/../../outside", ErrorCode::BadName),
        ("con", ErrorCode::BadName),
        ("new folder/nul", ErrorCode::BadName),
        ("bad: name", ErrorCode::BadName),
        ("new./x", ErrorCode::BadName),
        ("tab\there", ErrorCode::BadName),
        ("back\\slash", ErrorCode::BadName),
    ] {
        assert_eq!(code(v.create_note(rel, "")), want, "{rel:?}");
        assert_eq!(code(v.create_folder(rel)), want, "{rel:?}");
    }
    // a note's name gets `.md`, so only a folder's can end with a full stop
    assert_eq!(code(v.create_folder("trailing.")), ErrorCode::BadName);
    assert_eq!(v.create_note("trailing.", "").unwrap(), "trailing..md");
    // only the new parts are checked: an existing folder keeps its name
    // (on Windows no folder has a name the rules refuse)
    #[cfg(unix)]
    {
        fs::create_dir(d.path().join("odd: name")).unwrap();
        assert_eq!(
            v.create_note("odd: name/fine", "").unwrap(),
            "odd: name/fine.md"
        );
    }
    // nothing was made by a refusal
    assert!(!d.path().join("new folder").exists() && !d.path().join("x").exists());
}

#[test]
fn names_that_differ_only_by_normalization_are_one_name() {
    let (_d, v) = library();
    // é composed, then decomposed (as macOS's older file system wrote it)
    v.create_note("caf\u{e9}", "").unwrap();
    let e = v.create_note("cafe\u{301}", "").unwrap_err();
    assert_eq!(e.code, ErrorCode::BadName);
    assert!(e.message.contains("only by case"), "{}", e.message);
}

#[test]
fn symbolic_links_do_not_lead_out() {
    let (d, v) = library();
    let outside = tempfile::tempdir().unwrap();
    test_system::symlink(outside.path(), d.path().join("out"));
    test_system::symlink(d.path().join("notes"), d.path().join("inside"));
    assert_eq!(code(v.create_note("out/x", "")), ErrorCode::OutsideLibrary);
    assert_eq!(code(v.create_folder("out/x")), ErrorCode::OutsideLibrary);
    let a = v.item("a.md").unwrap();
    assert_eq!(
        code(v.target("out/a.md", Some(&a))),
        ErrorCode::OutsideLibrary
    );
    assert_eq!(code(v.item("out/x.md")), ErrorCode::OutsideLibrary);
    // a link to a folder inside the library is that folder
    assert_eq!(v.create_note("inside/c", "c").unwrap(), "inside/c.md");
    assert!(d.path().join("notes/c.md").is_file());
    // a link is moved and removed as a link, never what it points to
    let link = v.item("out").unwrap();
    assert!(!link.folder);
    let (trash, _) = v.trash(&link).unwrap();
    assert!(
        fs::symlink_metadata(d.path().join(&trash))
            .unwrap()
            .is_symlink()
    );
    assert!(outside.path().is_dir());
    // a trash that leads out of the library is refused
    fs::rename(d.path().join(".panda"), d.path().join("old-panda")).unwrap();
    test_system::symlink(outside.path(), d.path().join(".panda"));
    assert_eq!(code(v.trash(&a)), ErrorCode::OutsideLibrary);
    assert!(d.path().join("a.md").is_file());
    assert!(fs::read_dir(outside.path()).unwrap().next().is_none());
}

#[test]
fn renames_and_moves() {
    let (d, v) = library();
    let a = v.item("a.md").unwrap();
    let to = v.target("notes/deeper/a2.md", Some(&a)).unwrap();
    v.move_item(&a, &to).unwrap();
    assert_eq!(
        fs::read(d.path().join("notes/deeper/a2.md")).unwrap(),
        b"# A\n"
    );
    assert!(!d.path().join("a.md").exists());
    // a folder, with what is in it
    let notes = v.item("notes").unwrap();
    assert!(notes.folder);
    let to = v.target("archive/notes", Some(&notes)).unwrap();
    v.move_item(&notes, &to).unwrap();
    assert_eq!(
        fs::read(d.path().join("archive/notes/b.md")).unwrap(),
        b"b\r\n"
    );
    // into itself: refused
    let archive = v.item("archive").unwrap();
    let to = v.target("archive/notes/archive", Some(&archive)).unwrap();
    assert_eq!(code(v.move_item(&archive, &to)), ErrorCode::BadRequest);
    // onto something: refused
    fs::write(d.path().join("x.md"), "x").unwrap();
    let x = v.item("x.md").unwrap();
    assert_eq!(
        code(v.target("archive/notes/b.md", Some(&x))),
        ErrorCode::Exists
    );
    assert_eq!(code(v.target("archive", Some(&x))), ErrorCode::Exists);
    // what is not there, or hidden, cannot be moved
    assert_eq!(code(v.item("nothing.md")), ErrorCode::NotFound);
    assert_eq!(code(v.item(".panda")), ErrorCode::BadName);
    assert_eq!(code(v.item("")), ErrorCode::BadName);
}

#[test]
fn a_rename_that_changes_only_the_case() {
    let (d, v) = library();
    let a = v.item("a.md").unwrap();
    let to = v.target("A.md", Some(&a)).unwrap();
    v.move_item(&a, &to).unwrap();
    let names: Vec<String> = fs::read_dir(d.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.ends_with(".md"))
        .collect();
    assert_eq!(names, ["A.md"]);
    assert_eq!(fs::read(d.path().join("A.md")).unwrap(), b"# A\n");
    // and a folder's, and a normalization's
    let notes = v.item("notes").unwrap();
    v.move_item(&notes, &v.target("Notes", Some(&notes)).unwrap())
        .unwrap();
    assert!(d.path().join("Notes/b.md").is_file());
    v.create_note("caf\u{e9}", "c").unwrap();
    let cafe = v.item("caf\u{e9}.md").unwrap();
    v.move_item(&cafe, &v.target("cafe\u{301}.md", Some(&cafe)).unwrap())
        .unwrap();
    assert_eq!(fs::read(d.path().join("cafe\u{301}.md")).unwrap(), b"c");
    // the same name: nothing to do
    let same = v.item("A.md").unwrap();
    assert_eq!(
        code(v.move_item(&same, &v.target("A.md", Some(&same)).unwrap())),
        ErrorCode::BadRequest
    );
    // no temporary name left
    assert!(tree(d.path()).iter().all(|(n, _)| !n.contains(".panda-")));
}

#[test]
fn the_trash_holds_every_byte_of_what_was_removed() {
    let (d, v) = library();
    // a folder of notes and files that are not notes, hidden ones too
    let dir = d.path().join("project");
    fs::create_dir_all(dir.join("img")).unwrap();
    fs::write(dir.join("plan.md"), "\u{feff}plan\r\n").unwrap();
    fs::write(dir.join("img/dot.png"), [0u8, 159, 146, 150, 255]).unwrap();
    fs::write(dir.join(".hidden"), "h").unwrap();
    fs::write(dir.join("run.py"), "print(1)\n").unwrap();
    fs::create_dir_all(dir.join("node_modules/x")).unwrap();
    fs::write(dir.join("node_modules/x/index.js"), "x\n").unwrap();
    fs::write(dir.join("node_modules/x/README.md"), "x\n").unwrap();
    fs::create_dir(dir.join("empty")).unwrap();
    let before = tree(&dir);
    let item = v.item("project").unwrap();
    let (trash, at) = v.trash(&item).unwrap();
    assert!(
        trash.starts_with(&format!("{TRASH}/")) && trash.ends_with("/project"),
        "{trash}"
    );
    assert_eq!(at, panda_core::paths::real(d.path()).unwrap().join(&trash));
    assert!(!dir.exists());
    assert_eq!(tree(&at), before);
    assert!(at.join("empty").is_dir());
    // the documents under it, for the history: as the list has them (no
    // file of text under a folder of dependencies)
    let docs: Vec<String> = document_files(&at, "project")
        .into_iter()
        .map(|(rel, _)| rel)
        .collect();
    assert_eq!(docs, ["node_modules/x/README.md", "plan.md", "run.py"]);
    // a note, twice in the same moment: two folders, nothing replaced
    let a = v.item("a.md").unwrap();
    let (t1, _) = v.trash(&a).unwrap();
    fs::write(d.path().join("a.md"), "second").unwrap();
    let a = v.item("a.md").unwrap();
    let (t2, _) = v.trash(&a).unwrap();
    assert_ne!(t1, t2);
    assert_eq!(fs::read(d.path().join(&t1)).unwrap(), b"# A\n");
    assert_eq!(fs::read(d.path().join(&t2)).unwrap(), b"second");
    // the trash is hidden from the list
    let l = v.list().unwrap();
    assert!(l.files.iter().all(|f| !f.path.starts_with('.')));
    assert!(l.folders.iter().all(|f| !f.starts_with('.')));
    assert_eq!(
        document_files(&d.path().join("notes/b.md"), "notes/b.md"),
        [("".into(), d.path().join("notes/b.md"))]
    );
}

#[test]
fn the_list_has_every_folder() {
    let (d, v) = library();
    fs::create_dir_all(d.path().join("empty/inner")).unwrap();
    fs::create_dir_all(d.path().join(".git/x")).unwrap();
    let l = v.list().unwrap();
    assert_eq!(l.folders, ["empty", "empty/inner", "notes"]);
    let under = v.list_under("empty");
    assert_eq!(under.folders, ["empty", "empty/inner"]);
    assert!(under.files.is_empty());
}

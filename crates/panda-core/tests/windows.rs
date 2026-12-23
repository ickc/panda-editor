//! What a name can mean on Windows and nowhere else (DESIGN, "Windows"),
//! and rule 7 against it: streams, devices, the names a file has besides
//! its own (another case, a full stop or a space added, the short name),
//! junctions, links to servers.

#![cfg(windows)]

#[path = "../src/test_system.rs"]
mod test_system;

use std::fs;
use std::path::Path;
use std::time::Instant;

use panda_core::files::TRASH;
use panda_core::{ErrorCode, Library};
use test_system::{junction, symlink};

/// The names that Windows takes for `a.md`, for something of it, or for a
/// device.
const OTHER_NAMES: [&str; 17] = [
    "A.md",
    "a.MD",
    "a.md.",
    "a.md ",
    "a.md::$DATA",
    "a.md:stream",
    "a.md:stream.md",
    r"sub\b.md",
    r"\a.md",
    "C:a.md",
    "nul",
    "nul.md",
    "con.md",
    "COM1",
    r"\\?\C:\Windows\win.ini",
    r"//localhost/C$/Windows/win.ini",
    "C:/Windows/win.ini",
];

fn library() -> (tempfile::TempDir, Library) {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("library");
    fs::create_dir_all(root.join("sub")).unwrap();
    fs::write(root.join("a.md"), "a").unwrap();
    fs::write(root.join("sub/b.md"), "b").unwrap();
    fs::write(d.path().join("secret.md"), "secret").unwrap();
    let l = Library::open(&root).unwrap();
    (d, l)
}

fn listed(l: &Library) -> Vec<String> {
    l.list()
        .unwrap()
        .files
        .into_iter()
        .map(|f| f.path)
        .collect()
}

#[test]
fn a_file_has_one_name() {
    let (_d, l) = library();
    for name in OTHER_NAMES {
        assert!(l.resolve(name).is_err(), "{name}");
        assert!(l.resolve_document(name).is_err(), "{name}");
        assert!(l.item(name).is_err(), "{name}");
        let item = l.item("a.md").unwrap();
        if name.eq_ignore_ascii_case("a.md") {
            // (`a.md` renamed to another case of it)
            continue;
        }
        assert!(l.target(name, Some(&item)).is_err(), "{name}");
        assert_eq!(l.create_folder(name).unwrap_err().code, ErrorCode::BadName);
        assert!(l.create_file(name, b"x").is_err(), "{name}");
    }
    assert_eq!(listed(&l), ["a.md", "sub/b.md"]);
    assert!(l.root().join("a.md").is_file());
    assert_eq!(fs::read(l.root().join("a.md")).unwrap(), b"a");
}

/// The short name Windows may give a file besides its own (`NOTEOF~1.MD`)
/// is not the library's: neither read nor a way into a hidden folder.
#[test]
fn a_short_name_is_no_name() {
    let (_d, l) = library();
    fs::write(l.root().join("a note of a long name.md"), "x").unwrap();
    fs::create_dir(l.root().join(".hidden folder")).unwrap();
    fs::write(l.root().join(".hidden folder/h.md"), "x").unwrap();
    for short in ["ANOTEO~1.MD", "HIDDEN~1/h.md", "HIDDEN~1"] {
        assert!(l.resolve(short).is_err(), "{short}");
        assert!(l.item(short).is_err(), "{short}");
    }
    // (a disk may give no short names, and Windows' own since 8 may be set
    // so: the name is then a new one)
    if l.root().join("HIDDEN~1").is_dir() {
        assert!(l.create_note("HIDDEN~1/new", "x").is_err());
    }
    assert!(!l.root().join(".hidden folder/new.md").exists());
}

/// A junction, which anyone may make (a symbolic link asks for a right),
/// is a link to a folder: one that leads out is not gone through.
#[test]
fn a_junction_does_not_lead_out() {
    let (d, l) = library();
    let outside = d.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("x.md"), "x").unwrap();
    junction(&outside, &l.root().join("out"));
    junction(&l.root().join("sub"), &l.root().join("in"));
    symlink(d.path().join("secret.md"), l.root().join("s.md"));
    for bad in ["out/x.md", "out", "s.md"] {
        assert!(l.resolve(bad).is_err(), "{bad}");
    }
    assert!(l.create_note("out/new", "x").is_err());
    assert_eq!(l.create_note("in/new", "x").unwrap(), "in/new.md");
    assert!(l.root().join("sub/new.md").is_file());
    // neither is walked, and the file link is not listed
    assert_eq!(listed(&l), ["a.md", "sub/b.md", "sub/new.md"]);
    // removed as a link: what it leads to stays
    let link = l.item("out").unwrap();
    l.trash(&link).unwrap();
    assert!(outside.join("x.md").is_file());
    // a folder with a junction in it, removed: the same
    junction(&outside, &l.root().join("sub/deep"));
    let sub = l.item("sub").unwrap();
    l.trash(&sub).unwrap();
    assert!(outside.join("x.md").is_file());
    // the trash itself led out by one
    let trash = l.root().join(TRASH);
    fs::rename(&trash, d.path().join("old trash")).unwrap();
    junction(&outside, &trash);
    let a = l.item("a.md").unwrap();
    assert!(l.trash(&a).is_err());
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
}

/// A link to a server is not followed to see where it leads: following it
/// would tell the server who asks.
#[test]
fn a_link_to_a_server_is_not_asked_about() {
    let (_d, l) = library();
    let to = Path::new(r"\\panda-test.invalid\share");
    let made = std::os::windows::fs::symlink_file(to.join("x.md"), l.root().join("f.md")).is_ok()
        && std::os::windows::fs::symlink_dir(to, l.root().join("d")).is_ok();
    if !made {
        eprintln!("no symbolic link can be made here");
        return;
    }
    let at = Instant::now();
    assert_eq!(listed(&l), ["a.md", "sub/b.md"]);
    for p in ["f.md", "d", "d/x.md"] {
        assert!(l.resolve(p).is_err(), "{p}");
        assert!(l.resolve_document(p).is_err(), "{p}");
    }
    assert!(l.create_note("d/new", "x").is_err());
    // (a name asked of the network takes seconds to be found nowhere)
    assert!(at.elapsed().as_secs() < 2, "{:?}", at.elapsed());
}

/// A name another system made that Windows' programs cannot use is not in
/// the list, and what has a plain name beside it is.
#[test]
fn names_windows_cannot_use_are_not_listed() {
    let (_d, l) = library();
    let odd = |n: &str| {
        let root = l.root().to_string_lossy().into_owned();
        format!(r"\\?\{root}\{n}")
    };
    for name in ["nul.md", "dot.md.", "space.md "] {
        fs::write(odd(name), "x").unwrap();
    }
    assert_eq!(listed(&l), ["a.md", "sub/b.md"]);
    for name in ["nul.md", "dot.md.", "space.md "] {
        assert!(l.resolve(name).is_err());
        fs::remove_file(odd(name)).unwrap();
    }
}

/// A library deeper than Windows' old limit of 260 letters.
#[test]
fn a_long_path() {
    let (_d, l) = library();
    let folder = format!("{}/{}", "x".repeat(120), "y".repeat(120));
    let note = l.create_note(&format!("{folder}/deep"), "deep").unwrap();
    let at = l.resolve_markdown(&note).unwrap();
    assert!(at.as_os_str().len() > 260);
    panda_core::save::write_atomic(&at, b"deeper").unwrap();
    assert_eq!(fs::read(&at).unwrap(), b"deeper");
    let item = l.item(&note).unwrap();
    l.trash(&item).unwrap();
    assert!(!at.exists());
}

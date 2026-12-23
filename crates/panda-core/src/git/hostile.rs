//! Hostile repositories against git in Panda, each case
//! made here by script at a size that keeps the suite fast: what the core
//! decides (DESIGN, "Git in Panda", "What a hostile repository can do").
//! Each failed before its rule was written and passes here; a test that
//! would wait for good there runs on a thread of its own and is given a
//! few seconds.

use super::tests::{commit_all, init, sig};
use super::*;
use std::sync::mpsc;
use std::time::Duration;

const LONG: Duration = Duration::from_secs(3600);

fn write(path: &Path, bytes: &[u8]) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    fs::write(path, bytes).unwrap();
}

fn found(root: &Path) -> Repo {
    match find(&crate::paths::real(root).unwrap()) {
        Found::Repository(r) => r,
        _ => panic!("no repository at {}", root.display()),
    }
}

/// `f`'s result, or `None` if it has not ended in `secs` seconds (its
/// thread is then left: the test fails).
fn within<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_secs(secs)).ok()
}

/// A pack's object header: its type and size.
fn obj_header(kind: u8, mut size: u64) -> Vec<u8> {
    let mut b = (kind << 4) | (size & 0x0f) as u8;
    size >>= 4;
    let mut out = Vec::new();
    while size > 0 {
        out.push(b | 0x80);
        b = (size & 0x7f) as u8;
        size >>= 7;
    }
    out.push(b);
    out
}

fn varint(mut n: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let b = (n & 0x7f) as u8;
        n >>= 7;
        if n > 0 {
            out.push(b | 0x80);
        } else {
            out.push(b);
            return out;
        }
    }
}

fn deflate(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(bytes).unwrap();
    z.finish().unwrap()
}

/// Writes into `objects/pack` a pack of two objects: an object of `kind` of `base` zero
/// bytes, and `note` as a delta (`OFS_DELTA`) against it that only
/// inserts its bytes (so of the same kind). Returns the note's id.
/// (libgit2 does not check a pack's checksum when it reads an object: a
/// made-up one is enough.)
fn delta_pack(objects: &Path, kind: ObjectType, base: usize, note: &[u8]) -> git2::Oid {
    let zeros = vec![0u8; base];
    let base_id = git2::Oid::hash_object(kind, &zeros).unwrap();
    let note_id = git2::Oid::hash_object(kind, note).unwrap();
    let mut pack = b"PACK".to_vec();
    pack.extend(2u32.to_be_bytes());
    pack.extend(2u32.to_be_bytes());
    let base_at = pack.len() as u64;
    let code = match kind {
        ObjectType::Commit => 1,
        ObjectType::Tree => 2,
        _ => 3,
    };
    pack.extend(obj_header(code, base as u64));
    pack.extend(deflate(&zeros));
    let note_at = pack.len() as u64;
    let mut delta = varint(base as u64);
    delta.extend(varint(note.len() as u64));
    for part in note.chunks(127) {
        delta.push(part.len() as u8);
        delta.extend(part);
    }
    pack.extend(obj_header(6, delta.len() as u64));
    // (the base's distance back, in git's offset encoding)
    let mut back = note_at - base_at;
    let mut ofs = vec![(back & 0x7f) as u8];
    back >>= 7;
    while back > 0 {
        back -= 1;
        ofs.push(0x80 | (back & 0x7f) as u8);
        back >>= 7;
    }
    ofs.reverse();
    pack.extend(ofs);
    pack.extend(deflate(&delta));
    let sum = [7u8; 20];
    pack.extend(sum);
    let mut entries = [(base_id, base_at), (note_id, note_at)];
    entries.sort();
    let mut idx = vec![0xff, b't', b'O', b'c', 0, 0, 0, 2];
    for i in 0..256usize {
        let n = entries
            .iter()
            .filter(|(id, _)| id.as_bytes()[0] as usize <= i)
            .count() as u32;
        idx.extend(n.to_be_bytes());
    }
    for (id, _) in &entries {
        idx.extend(id.as_bytes());
    }
    for _ in &entries {
        idx.extend(0u32.to_be_bytes());
    }
    for (_, at) in &entries {
        idx.extend((*at as u32).to_be_bytes());
    }
    idx.extend(sum);
    idx.extend([9u8; 20]);
    write(&objects.join("pack/pack-made-up.pack"), &pack);
    write(&objects.join("pack/pack-made-up.idx"), &idx);
    note_id
}

/// A commit of the tree `{name: blob}`, `HEAD` at it.
fn commit_blob(repo: &Repository, name: &str, blob: git2::Oid) -> git2::Oid {
    let mut t = repo.treebuilder(None).unwrap();
    t.insert(name, blob, 0o100644).unwrap();
    let tree = repo.find_tree(t.write().unwrap()).unwrap();
    repo.commit(Some("HEAD"), &sig(), &sig(), "A delta", &tree, &[])
        .unwrap()
}

/// A note of a few bytes stored as a delta against a base past
/// what libgit2 may allocate ([`ALLOC_MAX`]; zeros, which compress to
/// almost nothing): refused when libgit2 asks for the base's memory, before
/// it inflates it. A base past the note's own cap but under that is read:
/// the note is what is capped, and the memory is bounded all the same.
#[test]
fn a_delta_against_a_base_past_the_cap_is_not_read() {
    let note = b"# A note\n\nMade-up text.\n";
    for (base, read) in [
        (ALLOC_MAX + 1, false),
        (library::FILE_MAX as usize + 1, true),
    ] {
        let t = tempfile::tempdir().unwrap();
        let repo = init(t.path());
        let id = delta_pack(&t.path().join(".git/objects"), ObjectType::Blob, base, note);
        let c = commit_blob(&repo, "note.md", id);
        write(&t.path().join("note.md"), note);
        let r = found(t.path());
        let got = r.committed("note.md");
        let shown = r.show(&c.to_string(), "note.md");
        if read {
            assert_eq!(got.unwrap().unwrap(), note);
            assert_eq!(shown.unwrap().0.unwrap(), note);
        } else {
            assert_eq!(got.unwrap_err(), TOO_LARGE);
            assert!(shown.is_err());
        }
    }
}

/// The commit's tree and the commit itself, each as such a delta: libgit2
/// reads them whole for the status and for a page of commits; refused the
/// same way, at once.
#[test]
fn a_tree_or_commit_past_the_cap_is_not_read() {
    let note = b"# A note\n";
    for kind in [ObjectType::Tree, ObjectType::Commit] {
        let t = tempfile::tempdir().unwrap();
        let repo = init(t.path());
        write(&t.path().join("note.md"), note);
        let blob = repo.blob(note).unwrap();
        let mut tree = b"100644 note.md\0".to_vec();
        tree.extend(blob.as_bytes());
        let objects = t.path().join(".git/objects");
        let tree_id = match kind {
            ObjectType::Tree => delta_pack(&objects, kind, ALLOC_MAX + 1, &tree),
            _ => repo.odb().unwrap().write(ObjectType::Tree, &tree).unwrap(),
        };
        let commit = format!(
            "tree {tree_id}\nauthor made-up <m@example.invalid> 1700000000 +0000\n\
             committer made-up <m@example.invalid> 1700000000 +0000\n\nFirst\n"
        );
        let id = match kind {
            ObjectType::Commit => delta_pack(&objects, kind, ALLOC_MAX + 1, commit.as_bytes()),
            _ => repo
                .odb()
                .unwrap()
                .write(ObjectType::Commit, commit.as_bytes())
                .unwrap(),
        };
        write(
            &t.path().join(".git/refs/heads/main"),
            format!("{id}\n").as_bytes(),
        );
        let root = t.path().to_path_buf();
        let (marks, log) = within(10, move || {
            let r = found(&root);
            (r.marks(), r.log("note.md", None, 50, true, LONG))
        })
        .expect("ended");
        assert_eq!(marks.unwrap_err(), TOO_LARGE, "{kind:?}");
        assert!(log.is_err(), "{kind:?}");
    }
}

/// The commit a loose object file of a gigabyte, all of it but its first
/// bytes a hole (a sparse file: nothing on disk): libgit2 reads a loose
/// file whole, whatever its header says; refused at once.
#[test]
fn a_sparse_loose_object_is_not_read() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("note.md"), b"# A note\n");
    let c = commit_all(&repo, "First").to_string();
    let loose = t.path().join(".git/objects").join(&c[..2]).join(&c[2..]);
    let mut p = fs::metadata(&loose).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    p.set_readonly(false);
    fs::set_permissions(&loose, p).unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(&loose)
        .unwrap()
        .set_len(1 << 30)
        .unwrap();
    let root = t.path().to_path_buf();
    let got = within(10, move || found(&root).marks()).expect("ended");
    assert_eq!(got.unwrap_err(), TOO_LARGE);
}

/// A named pipe at `path` (git writes none in `.git`).
#[cfg(unix)]
fn fifo(path: &Path) {
    let _ = fs::remove_file(path);
    assert!(
        std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .unwrap()
            .success()
    );
}

/// `HEAD` or the index a named pipe, or `HEAD` far larger than a name:
/// refused at once.
#[cfg(unix)]
#[test]
fn head_and_index_that_are_not_files_are_refused() {
    for which in ["HEAD", "index"] {
        let t = tempfile::tempdir().unwrap();
        let repo = init(t.path());
        write(&t.path().join("note.md"), b"# A note\n");
        commit_all(&repo, "First");
        let r = found(t.path());
        let file = t.path().join(".git").join(which);
        fifo(&file);
        let got = within(5, move || (r.head().is_err(), r.marks().is_err())).expect("ended");
        assert_eq!(got, (true, true), "{which}");
    }
    // one just past the bound here
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("note.md"), b"# A note\n");
    commit_all(&repo, "First");
    let r = found(t.path());
    let name = "b".repeat(HEAD_MAX as usize);
    write(
        &t.path().join(".git/HEAD"),
        format!("ref: refs/heads/{name}\n").as_bytes(),
    );
    assert_eq!(r.head().unwrap_err(), NOT_FILES);
}

/// A branch name longer than [`NAME_MAX`] is cut for the status line. (Not
/// on Windows, where libgit2 makes no file of a longer path in `.git`.)
#[cfg(unix)]
#[test]
fn a_long_branch_name_is_cut() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("note.md"), b"# A note\n");
    commit_all(&repo, "First");
    // (in parts: each a file's name, at most 255 bytes)
    let long = vec!["b".repeat(100); 4].join("/");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    repo.branch(&long, &head, false).unwrap();
    repo.set_head(&format!("refs/heads/{long}")).unwrap();
    let r = found(t.path());
    let b = r.head().unwrap().branch.unwrap();
    assert_eq!(b.chars().count(), NAME_MAX + 1);
    assert!(b.ends_with('…'));
}

/// An index of entries added and not on disk, their names long, past
/// the bound on the marks' bytes: no marks, `too_many` said; below it,
/// every mark.
#[test]
fn too_many_marks_are_not_sent() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("note.md"), b"# A note\n");
    commit_all(&repo, "First");
    let empty = repo.blob(b"").unwrap();
    let folder = vec!["d".repeat(199); 20].join("/");
    let each = folder.len() + 10;
    let add = |n: usize| {
        let mut index = repo.index().unwrap();
        for i in 0..n {
            let path = format!("{folder}/{i:08}.md");
            index
                .add(&git2::IndexEntry {
                    ctime: git2::IndexTime::new(0, 0),
                    mtime: git2::IndexTime::new(0, 0),
                    dev: 0,
                    ino: 0,
                    mode: 0o100644,
                    uid: 0,
                    gid: 0,
                    file_size: 0,
                    id: empty,
                    flags: 0,
                    flags_extended: 0,
                    path: path.into_bytes(),
                })
                .unwrap();
        }
        index.write().unwrap();
    };
    let below = MARKS_BYTES / each - 10;
    add(below);
    let m = found(t.path()).marks().unwrap();
    assert!(!m.too_many);
    assert_eq!(m.files.len(), below);
    add(MARKS_BYTES / each + 10);
    let m = found(t.path()).marks().unwrap();
    assert!(m.too_many);
    assert!(m.files.is_empty() && m.untracked.is_empty() && m.ignored.is_empty());
}

/// A page of commits ends once its budget is spent, with a cursor
/// after the last commit walked; the pages go on to the note's commit (a
/// budget of nothing: one commit walked a page).
#[test]
fn a_page_of_commits_ends_on_its_budget() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("note.md"), b"# A note\n");
    let first = commit_all(&repo, "The note");
    for i in 0..5 {
        write(&t.path().join("other.md"), format!("{i}\n").as_bytes());
        commit_all(&repo, "Another");
    }
    let r = found(t.path());
    let whole = r.log("note.md", None, 50, true, LONG).unwrap();
    assert_eq!(whole.commits.len(), 1);
    assert!(whole.next.is_none());
    let mut pages = 0;
    let mut from: Option<Cursor> = None;
    let mut seen = Vec::new();
    loop {
        let l = r
            .log("note.md", from.as_ref(), 50, true, Duration::ZERO)
            .unwrap();
        pages += 1;
        seen.extend(l.commits.into_iter().map(|c| c.id));
        match l.next {
            Some(n) => from = Some(n),
            None => break,
        }
        assert!(pages < 20);
    }
    assert_eq!(seen, [first.to_string()]);
    assert_eq!(pages, 6, "one commit walked a page");
}

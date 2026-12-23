//! The module against made-up repositories, each built in a temporary
//! folder by libgit2 itself: every state read,
//! the hostile configuration, a foreign lock, and `.git` unchanged after
//! all of it.

use super::*;
use git2::{IndexAddOption, Signature};
use std::collections::BTreeMap;

const LONG: std::time::Duration = std::time::Duration::from_secs(3600);

pub(crate) fn sig() -> Signature<'static> {
    Signature::new(
        "Made Up",
        "made-up@example.invalid",
        &git2::Time::new(1_790_000_000, 0),
    )
    .unwrap()
}

/// A repository whose branch is `main`, at `dir`.
pub(crate) fn init(dir: &Path) -> Repository {
    Repository::init_opts(dir, git2::RepositoryInitOptions::new().initial_head("main")).unwrap()
}

/// Everything in the working tree committed (what is ignored left out).
pub(crate) fn commit_all(repo: &Repository, message: &str) -> git2::Oid {
    let mut index = repo.index().unwrap();
    index.add_all(["*"], IndexAddOption::DEFAULT, None).unwrap();
    index.update_all(["*"], None).unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    let parent = repo.head().ok().map(|h| h.peel_to_commit().unwrap());
    let parents: Vec<&git2::Commit> = parent.iter().collect();
    repo.commit(Some("HEAD"), &sig(), &sig(), message, &tree, &parents)
        .unwrap()
}

fn write(path: &Path, text: &str) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    fs::write(path, text).unwrap();
}

fn found(root: &Path) -> Repo {
    match find(&crate::paths::real(root).unwrap()) {
        Found::Repository(r) => r,
        Found::None => panic!("no repository at {}", root.display()),
        Found::Refused(why) => panic!("refused: {why}"),
    }
}

/// Every file under `dir` (links not followed) by its path, with its bytes
/// (a link: its target), for "byte for byte the same".
pub(crate) fn snapshot(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let t = e.file_type().unwrap();
            let p = e.path();
            if t.is_dir() {
                all.insert(p.clone(), b"<folder>".to_vec());
                todo.push(p);
            } else if t.is_symlink() {
                all.insert(
                    p.clone(),
                    fs::read_link(&p)
                        .unwrap()
                        .into_os_string()
                        .into_encoded_bytes(),
                );
            } else {
                all.insert(p.clone(), fs::read(&p).unwrap());
            }
        }
    }
    all
}

/// Everything this module does, once.
fn everything(root: &Path) {
    let r = found(root);
    r.head().unwrap();
    r.marks().unwrap();
    let _ = r.committed("a.md");
    let _ = r.git_folders();
    sign_of(root);
}

#[test]
fn no_repository_is_none() {
    let t = tempfile::tempdir().unwrap();
    // (a temporary folder may itself be inside one: only a folder of its
    // own is asked)
    let lib = t.path().join("lib");
    fs::create_dir(&lib).unwrap();
    if sign_of(&lib).is_none() {
        assert!(matches!(
            find(&crate::paths::real(&lib).unwrap()),
            Found::None
        ));
    }
}

#[test]
fn unborn_then_a_branch_then_detached() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("a.md"), "# A\n");
    let r = found(t.path());
    let h = r.head().unwrap();
    assert_eq!(h.branch.as_deref(), Some("main"));
    assert!(h.unborn);
    assert_eq!(h.commit, None);
    assert_eq!(r.marks().unwrap().files.get("a.md"), Some(&Mark::Untracked));

    let first = commit_all(&repo, "first");
    let h = r.head().unwrap();
    assert!(!h.unborn && !h.detached && h.doing.is_none());
    assert_eq!(h.branch.as_deref(), Some("main"));
    assert_eq!(h.commit.as_deref(), Some(&first.to_string()[..8]));
    assert_eq!(r.marks().unwrap(), Marks::default());

    repo.set_head_detached(first).unwrap();
    let h = r.head().unwrap();
    assert!(h.detached);
    assert_eq!(h.branch, None);
    assert_eq!(h.commit.as_deref(), Some(&first.to_string()[..8]));
}

#[test]
fn marks_say_what_changed() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("a.md"), "a\n");
    write(&t.path().join("b.md"), "b\n");
    write(&t.path().join("gone.md"), "gone\n");
    write(&t.path().join("Folder/c.md"), "c\n");
    write(&t.path().join(".gitignore"), "*.log\nbuild/\n");
    commit_all(&repo, "first");

    write(&t.path().join("a.md"), "a changed\n");
    write(&t.path().join("new.md"), "new\n");
    write(&t.path().join("Fresh/one.md"), "1\n");
    write(&t.path().join("Fresh/two.md"), "2\n");
    write(&t.path().join("x.log"), "ignored\n");
    write(&t.path().join("build/out.md"), "ignored\n");
    fs::remove_file(t.path().join("gone.md")).unwrap();
    write(&t.path().join("staged.md"), "staged\n");
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("staged.md")).unwrap();
    index.write().unwrap();

    let m = found(t.path()).marks().unwrap();
    assert_eq!(
        m.files,
        BTreeMap::from([
            ("a.md".to_string(), Mark::Modified),
            ("new.md".to_string(), Mark::Untracked),
            ("staged.md".to_string(), Mark::Added),
        ])
    );
    assert_eq!(m.untracked, vec!["Fresh"]);
    assert_eq!(m.ignored, vec!["build", "x.log"]);
    assert_eq!(m.removed, 1);
}

/// The library is a folder inside the repository: only its own paths,
/// relative to it; the repository's other folders are not asked about.
#[test]
fn a_library_inside_a_repository_sees_its_folder_only() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("top.md"), "top\n");
    write(&t.path().join("notes/a.md"), "a\n");
    write(&t.path().join("notes/sub/b.md"), "b\n");
    write(&t.path().join("other/c.md"), "c\n");
    commit_all(&repo, "first");
    write(&t.path().join("top.md"), "top changed\n");
    write(&t.path().join("other/c.md"), "c changed\n");
    write(&t.path().join("other/new.md"), "new\n");
    write(&t.path().join("notes-not/x.md"), "x\n");
    write(&t.path().join("notes/a.md"), "a changed\n");
    write(&t.path().join("notes/new.md"), "new\n");

    let lib = t.path().join("notes");
    let r = found(&lib);
    assert_eq!(r.prefix(), "notes/");
    let m = r.marks().unwrap();
    assert_eq!(
        m.files,
        BTreeMap::from([
            ("a.md".to_string(), Mark::Modified),
            ("new.md".to_string(), Mark::Untracked),
        ])
    );
    assert!(m.untracked.is_empty() && m.ignored.is_empty(), "{m:?}");
    assert_eq!(
        r.committed("sub/b.md").unwrap().as_deref(),
        Some(&b"b\n"[..])
    );
    assert_eq!(r.committed("a.md").unwrap().as_deref(), Some(&b"a\n"[..]));
    // (the library's own path, never the repository's)
    assert_eq!(r.committed("top.md").unwrap(), None);
    assert_eq!(r.committed("../top.md").unwrap(), None);

    // a library git does not know at all: its whole folder is new
    let fresh = t.path().join("fresh");
    write(&fresh.join("one.md"), "1\n");
    let m = found(&fresh).marks().unwrap();
    assert_eq!(m.untracked, vec![""], "{m:?}");
    assert!(m.files.is_empty());
}

#[test]
fn a_merge_and_a_rebase_in_progress_are_said() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("a.md"), "one\ntwo\nthree\n");
    let base = commit_all(&repo, "base");
    // a branch `side` changing line 2 one way, main the other
    let base_commit = repo.find_commit(base).unwrap();
    repo.branch("side", &base_commit, false).unwrap();
    write(&t.path().join("a.md"), "one\nmain\nthree\n");
    commit_all(&repo, "main's");
    repo.set_head("refs/heads/side").unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();
    write(&t.path().join("a.md"), "one\nside\nthree\n");
    let side = commit_all(&repo, "side's");
    repo.set_head("refs/heads/main").unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();

    let annotated = repo.find_annotated_commit(side).unwrap();
    repo.merge(&[&annotated], None, None).unwrap();
    let r = found(t.path());
    let h = r.head().unwrap();
    assert_eq!(h.doing, Some(Doing::Merge));
    assert_eq!(h.branch.as_deref(), Some("main"));
    assert_eq!(
        r.marks().unwrap().files.get("a.md"),
        Some(&Mark::Conflicted)
    );
    repo.cleanup_state().unwrap();
    repo.checkout_head(Some(git2::build::CheckoutBuilder::new().force()))
        .unwrap();

    // a rebase of `side` onto main, stopped at its conflict
    let upstream = repo
        .find_annotated_commit(repo.refname_to_id("refs/heads/main").unwrap())
        .unwrap();
    let branch = repo
        .reference_to_annotated_commit(&repo.find_reference("refs/heads/side").unwrap())
        .unwrap();
    let mut rebase = repo
        .rebase(Some(&branch), Some(&upstream), None, None)
        .unwrap();
    let _ = rebase.next();
    let h = found(t.path()).head().unwrap();
    assert_eq!(h.doing, Some(Doing::Rebase));
    assert_eq!(h.branch.as_deref(), Some("side"), "{h:?}");
    assert!(!h.detached);
}

/// Another git holds the index's lock: Panda reads all the same, takes no
/// lock, and leaves the other's where it is; and `.git` is the same, byte
/// for byte, after everything this module does.
#[test]
fn a_foreign_lock_and_nothing_written() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("a.md"), "a\n");
    write(&t.path().join("b.md"), "b\n");
    commit_all(&repo, "first");
    // a file whose stat no longer matches the index (libgit2 hashes it,
    // and would write the index back if asked to refresh it)
    std::thread::sleep(std::time::Duration::from_millis(1100));
    write(&t.path().join("b.md"), "b\n");
    write(&t.path().join("a.md"), "a changed\n");
    let git = t.path().join(".git");
    let before = snapshot(&git);
    for _ in 0..3 {
        everything(t.path());
    }
    assert_eq!(snapshot(&git), before, "nothing written to .git");

    fs::write(git.join("index.lock"), b"another git's").unwrap();
    let before = snapshot(&git);
    let m = found(t.path()).marks().unwrap();
    assert_eq!(m.files.get("a.md"), Some(&Mark::Modified));
    everything(t.path());
    assert_eq!(snapshot(&git), before, "the lock is the other's");
}

/// `core.worktree` naming another folder: refused, in words.
#[test]
fn a_working_tree_elsewhere_is_refused() {
    let t = tempfile::tempdir().unwrap();
    let lib = t.path().join("lib");
    let repo = init(&lib);
    write(&lib.join("a.md"), "a\n");
    commit_all(&repo, "first");
    repo.config()
        .unwrap()
        .set_str("core.worktree", t.path().to_str().unwrap())
        .unwrap();
    match find(&crate::paths::real(&lib).unwrap()) {
        Found::Refused(why) => assert_eq!(why, WORKTREE),
        _ => panic!("not refused"),
    }
}

/// Submodules are not opened: one whose `.git` names nothing that exists
/// changes nothing (libgit2 would fail opening it).
#[test]
fn a_submodule_is_left_alone() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("a.md"), "a\n");
    // a gitlink in the index, as `git submodule add` leaves it
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("a.md")).unwrap();
    let entry = git2::IndexEntry {
        ctime: git2::IndexTime::new(0, 0),
        mtime: git2::IndexTime::new(0, 0),
        dev: 0,
        ino: 0,
        mode: 0o160000,
        uid: 0,
        gid: 0,
        file_size: 0,
        id: git2::Oid::from_str("1234567890123456789012345678901234567890").unwrap(),
        flags: 3,
        flags_extended: 0,
        path: b"sub".to_vec(),
    };
    index.add(&entry).unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    repo.commit(Some("HEAD"), &sig(), &sig(), "first", &tree, &[])
        .unwrap();
    write(
        &t.path().join(".gitmodules"),
        "[submodule \"sub\"]\n\tpath = sub\n\turl = ../nowhere\n",
    );
    write(&t.path().join("sub/.git"), "gitdir: ../nowhere/at/all\n");
    write(&t.path().join("sub/inside.md"), "x\n");
    let m = found(t.path()).marks().unwrap();
    assert!(!m.files.keys().any(|p| p.starts_with("sub")), "{m:?}");
    assert!(!m.untracked.iter().any(|p| p.starts_with("sub")), "{m:?}");
}

/// A Git LFS file is the pointer it is: committed, it is unchanged (no
/// filter runs, even one the configuration says is required).
#[test]
fn an_lfs_pointer_is_a_pointer() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    let pointer = "version https://git-lfs.github.com/spec/v1\n\
                   oid sha256:4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393\n\
                   size 12345\n";
    write(
        &t.path().join(".gitattributes"),
        "*.png filter=lfs diff=lfs merge=lfs -text\n",
    );
    write(&t.path().join("picture.png"), pointer);
    commit_all(&repo, "first");
    let mut c = repo.config().unwrap();
    c.set_str("filter.lfs.clean", "git-lfs clean -- %f")
        .unwrap();
    c.set_str("filter.lfs.smudge", "git-lfs smudge -- %f")
        .unwrap();
    c.set_bool("filter.lfs.required", true).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1100));
    write(&t.path().join("picture.png"), pointer);
    let r = found(t.path());
    assert_eq!(r.marks().unwrap(), Marks::default());
    assert_eq!(
        r.committed("picture.png").unwrap().as_deref(),
        Some(pointer.as_bytes())
    );
}

/// Everything in a repository's configuration (and its folder) that makes
/// git run a program, set to a program that leaves a witness: after all
/// this module does, nothing ran.
#[test]
fn a_hostile_configuration_runs_nothing() {
    let t = tempfile::tempdir().unwrap();
    let lib = t.path().join("lib");
    let witnesses = t.path().join("ran");
    fs::create_dir(&witnesses).unwrap();
    let repo = init(&lib);
    write(&lib.join("a.md"), "a\n");
    write(&lib.join("b.md"), "b\n");
    commit_all(&repo, "first");

    // a program that leaves its name in `ran`
    let program = t.path().join("program.sh");
    write(
        &program,
        &format!(
            "#!/bin/sh\ntouch '{}'/\"$1\"\ncat\n",
            crate::test_system::posix(&witnesses)
        ),
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let program = crate::test_system::posix(&program);
    // (it does leave one: so that none, below, says something)
    let ran = std::process::Command::new(crate::test_system::bash())
        .args([program.as_str(), "witness"])
        .stdin(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(ran.success());
    fs::remove_file(witnesses.join("witness")).unwrap();
    let run = |name: &str| format!("{program} {name}");
    let mut c = repo.config().unwrap();
    for (key, name) in [
        ("core.fsmonitor", "fsmonitor"),
        ("core.sshCommand", "sshCommand"),
        ("core.editor", "editor"),
        ("core.pager", "pager"),
        ("core.askPass", "askPass"),
        ("diff.external", "diff-external"),
        ("diff.x.textconv", "textconv"),
        ("diff.x.command", "diff-command"),
        ("filter.x.clean", "clean"),
        ("filter.x.smudge", "smudge"),
        ("filter.x.process", "process"),
        ("merge.x.driver", "merge-driver"),
        ("credential.helper", "credential"),
        ("gpg.program", "gpg"),
        ("sequence.editor", "sequence-editor"),
        ("remote.origin.uploadpack", "uploadpack"),
        ("remote.origin.receivepack", "receivepack"),
        ("uploadpack.packObjectsHook", "pack-objects-hook"),
        ("protocol.ext.allow", "always"),
    ] {
        let value = if name == "always" {
            "always".to_string()
        } else {
            run(name)
        };
        c.set_str(key, &value).unwrap();
    }
    c.set_str("remote.origin.url", &format!("ext::{}", run("ext-url")))
        .unwrap();
    c.set_bool("filter.x.required", true).unwrap();
    c.set_bool("commit.gpgSign", true).unwrap();
    c.set_str("core.hooksPath", lib.join(".git/hooks").to_str().unwrap())
        .unwrap();
    for hook in [
        "pre-commit",
        "post-commit",
        "post-checkout",
        "post-merge",
        "pre-push",
        "post-rewrite",
        "reference-transaction",
        "post-index-change",
        "fsmonitor-watchman",
        "pre-auto-gc",
        "prepare-commit-msg",
        "commit-msg",
    ] {
        let h = lib.join(".git/hooks").join(hook);
        write(
            &h,
            &format!(
                "#!/bin/sh\ntouch '{}'/hook-{hook}\n",
                crate::test_system::posix(&witnesses)
            ),
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&h, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    write(&lib.join(".gitattributes"), "* filter=x diff=x merge=x\n");
    // files libgit2 must read and hash (a filter would run on them)
    std::thread::sleep(std::time::Duration::from_millis(1100));
    write(&lib.join("a.md"), "a changed\n");
    write(&lib.join("b.md"), "b\n");
    write(&lib.join("new.md"), "new\n");

    let git = lib.join(".git");
    let before = snapshot(&git);
    everything(&lib);
    let r = found(&lib);
    let m = r.marks().unwrap();
    assert_eq!(m.files.get("a.md"), Some(&Mark::Modified), "{m:?}");
    assert_eq!(r.committed("a.md").unwrap().as_deref(), Some(&b"a\n"[..]));
    let ran: Vec<_> = fs::read_dir(&witnesses)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(ran.is_empty(), "programs ran: {ran:?}");
    assert_eq!(snapshot(&git), before, "nothing written to .git");
}

#[test]
fn the_sign_is_a_name_only() {
    let t = tempfile::tempdir().unwrap();
    let lib = t.path().join("a/b");
    fs::create_dir_all(&lib).unwrap();
    fs::create_dir(t.path().join("a/.git")).unwrap();
    assert_eq!(sign_of(&lib), Some(t.path().join("a")));
    fs::write(lib.join(".git"), "gitdir: nowhere\n").unwrap();
    assert_eq!(sign_of(&lib), Some(lib.clone()));
}

/// A note's commits (the History's): newest first, only those that
/// changed it, a page at a time, a rename followed or not, each commit's
/// text and its parent's; nothing written.
#[test]
fn a_notes_commits_with_pages_and_a_rename() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    let long = |w: &str| {
        format!(
            "# A note\n\n{}\n",
            format!("{w} words of the note. ").repeat(40)
        )
    };
    write(&t.path().join("a.md"), &long("first"));
    write(&t.path().join("b.md"), "b\n");
    let c1 = commit_all(&repo, "First\n\nwith a body");
    write(&t.path().join("a.md"), &long("second"));
    let c2 = commit_all(&repo, "Second");
    write(&t.path().join("b.md"), "b changed\n");
    commit_all(&repo, "Only b");
    // renamed, its text the same
    fs::rename(t.path().join("a.md"), t.path().join("c.md")).unwrap();
    let c4 = commit_all(&repo, "Renamed");
    let mut text = long("second");
    text.push_str("One more line.\n");
    write(&t.path().join("c.md"), &text);
    let c5 = commit_all(&repo, "Third");
    let git = t.path().join(".git");
    let before = snapshot(&git);

    let r = found(t.path());
    let ids = |l: &Log| l.commits.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    let s = |o: git2::Oid| o.to_string();
    // not followed: the note's own name only
    let l = r.log("c.md", None, 10, false, LONG).unwrap();
    assert_eq!(ids(&l), [s(c5), s(c4)]);
    assert!(l.next.is_none());
    assert_eq!(l.commits[0].summary, "Third");
    assert_eq!(l.commits[0].author, "Made Up");
    assert_eq!(l.commits[0].time, 1_790_000_000_000);
    // followed through the rename
    let l = r.log("c.md", None, 10, true, LONG).unwrap();
    assert_eq!(ids(&l), [s(c5), s(c4), s(c2), s(c1)]);
    let paths: Vec<_> = l.commits.iter().map(|c| c.path.as_str()).collect();
    assert_eq!(paths, ["c.md", "c.md", "a.md", "a.md"]);
    assert_eq!(l.commits[3].summary, "First");
    // a page at a time
    let p1 = r.log("c.md", None, 2, true, LONG).unwrap();
    assert_eq!(ids(&p1), [s(c5), s(c4)]);
    let next = p1.next.clone().unwrap();
    assert_eq!(
        next,
        Cursor {
            after: s(c4),
            path: "a.md".into()
        }
    );
    let p2 = r.log("c.md", Some(&next), 2, true, LONG).unwrap();
    assert_eq!(ids(&p2), [s(c2), s(c1)]);
    assert!(p2.next.is_none(), "{:?}", p2.next);
    // a cursor whose commit is gone (a rebase meanwhile): said
    let gone = Cursor {
        after: "0".repeat(40),
        path: "a.md".into(),
    };
    assert!(r.log("c.md", Some(&gone), 2, true, LONG).is_err());
    // a commit's changes: its text and its parent's
    let (after, before_) = r.show(&s(c5), "c.md").unwrap();
    assert_eq!(after.unwrap(), text.as_bytes());
    assert_eq!(before_.unwrap(), long("second").as_bytes());
    let (after, before_) = r.show(&s(c1), "a.md").unwrap();
    assert_eq!(after.unwrap(), long("first").as_bytes());
    assert!(before_.is_none());
    assert!(r.show("not an id", "a.md").is_err());
    // a note never committed: no commits
    write(&t.path().join("new.md"), "new\n");
    assert!(
        r.log("new.md", None, 10, true, LONG)
            .unwrap()
            .commits
            .is_empty()
    );
    assert_eq!(snapshot(&git), before, "nothing written");
}

/// A library inside a repository: its notes' commits by their names in
/// the library; a rename from outside it is not followed out.
#[test]
fn a_notes_commits_in_a_library_below_the_root() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    let text = format!("# Moved\n\n{}\n", "Words that stay the same. ".repeat(40));
    write(&t.path().join("outside.md"), &text);
    let c1 = commit_all(&repo, "Outside");
    fs::create_dir_all(t.path().join("notes")).unwrap();
    fs::rename(t.path().join("outside.md"), t.path().join("notes/n.md")).unwrap();
    let c2 = commit_all(&repo, "Moved in");
    let r = found(&t.path().join("notes"));
    let l = r.log("n.md", None, 10, true, LONG).unwrap();
    assert_eq!(l.commits.len(), 1, "{l:?}");
    assert_eq!(l.commits[0].id, c2.to_string());
    assert_eq!(l.commits[0].path, "n.md");
    let _ = c1;
    let (after, before) = r.show(&c2.to_string(), "n.md").unwrap();
    assert_eq!(after.unwrap(), text.as_bytes());
    assert!(before.is_none());
}

/// A note larger in a commit than Panda opens (`library::FILE_MAX`) is not
/// read whole: the last commit's text and a commit's changes are said to
/// be too large; the same note small again is read.
#[test]
fn a_note_too_large_in_a_commit_is_not_read() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    let big = "x".repeat(crate::library::FILE_MAX as usize + 1);
    write(&t.path().join("big.md"), &big);
    let c1 = commit_all(&repo, "Large");
    let r = found(t.path());
    let e = r.committed("big.md").unwrap_err();
    assert!(e.contains("larger than 16 MB in the last commit"), "{e}");
    let e = r.show(&c1.to_string(), "big.md").unwrap_err();
    assert!(e.contains("in that commit"), "{e}");
    write(&t.path().join("big.md"), "small\n");
    let c2 = commit_all(&repo, "Small");
    assert_eq!(r.committed("big.md").unwrap().unwrap(), b"small\n");
    let e = r.show(&c2.to_string(), "big.md").unwrap_err();
    assert!(e.contains("before that commit"), "{e}");
    // at the cap exactly: read
    let at = "y".repeat(crate::library::FILE_MAX as usize);
    write(&t.path().join("big.md"), &at);
    commit_all(&repo, "At the cap");
    assert_eq!(r.committed("big.md").unwrap().unwrap().len(), at.len());
}

/// A note renamed and changed in one commit is followed when most of it
/// stayed (git's rename detection by similarity, as `git log --follow`).
#[test]
fn a_rename_with_changes_is_followed() {
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    let text: String = (0..60)
        .map(|i| format!("Line {i} of the note.\n"))
        .collect();
    write(&t.path().join("old.md"), &text);
    let c1 = commit_all(&repo, "Old");
    fs::remove_file(t.path().join("old.md")).unwrap();
    write(
        &t.path().join("new.md"),
        &format!("{text}And one line more.\n"),
    );
    let c2 = commit_all(&repo, "Renamed and changed");
    let r = found(t.path());
    let l = r.log("new.md", None, 10, true, LONG).unwrap();
    let got: Vec<_> = l
        .commits
        .iter()
        .map(|c| (c.id.clone(), c.path.clone()))
        .collect();
    assert_eq!(
        got,
        [
            (c2.to_string(), "new.md".to_string()),
            (c1.to_string(), "old.md".to_string())
        ]
    );
}

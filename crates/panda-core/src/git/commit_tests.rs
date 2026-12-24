//! The writes (`write.rs`) against made-up repositories: what a
//! commit takes and leaves, each refusal with nothing changed, a kill at
//! each step, a hostile repository, and the discards' plans. Where the git
//! command is installed, git itself is asked after each commit (`git
//! status`, `git fsck`): what Panda wrote is what git would have.

use super::tests::{init, sig, snapshot};
use super::*;
use proptest::prelude::*;
use std::collections::BTreeMap;
use std::process::Command;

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

/// A repository with its own identity, unsigned, no line-ending
/// conversion (whatever the person running the tests has in their own
/// configuration: the repository's wins).
fn repo_at(dir: &Path) -> Repository {
    let repo = init(dir);
    let mut c = repo.config().unwrap();
    c.set_str("user.name", "Made Up").unwrap();
    c.set_str("user.email", "made-up@example.invalid").unwrap();
    c.set_bool("commit.gpgsign", false).unwrap();
    c.set_str("core.autocrlf", "false").unwrap();
    repo
}

/// Everything committed by libgit2 (the test's own setup).
fn commit_all(repo: &Repository, message: &str) -> git2::Oid {
    super::tests::commit_all(repo, message)
}

/// `git` in `dir`, as a terminal would run it, without the person's own
/// configuration; `None` where git is not installed.
fn git(dir: &Path, args: &[&str]) -> Option<(bool, String)> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .ok()?;
    Some((
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    ))
}

/// git's own word on the repository: `fsck` finds nothing wrong, and
/// `status` says what is still changed (porcelain), when git is there.
fn git_says(dir: &Path) -> Option<String> {
    let (ok, out) = git(dir, &["fsck", "--strict", "--no-dangling"])?;
    assert!(ok, "git fsck: {out}");
    let (ok, out) = git(dir, &["status", "--porcelain", "--untracked-files=all"])?;
    assert!(ok, "git status: {out}");
    Some(out)
}

/// `.git` without its objects (which a commit refused may leave, unreferenced).
fn git_but_objects(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let objects = dir.join(".git/objects");
    snapshot(&dir.join(".git"))
        .into_iter()
        .filter(|(p, _)| !p.starts_with(&objects))
        .collect()
}

/// The working tree, `.git` aside.
fn tree_of(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let g = dir.join(".git");
    snapshot(dir)
        .into_iter()
        .filter(|(p, _)| !p.starts_with(&g))
        .collect()
}

fn head_text(repo: &Repository, path: &str) -> Option<String> {
    let tree = repo.head().ok()?.peel_to_tree().ok()?;
    let e = tree.get_path(Path::new(path)).ok()?;
    let b = repo.find_blob(e.id()).ok()?;
    Some(String::from_utf8(b.content().to_vec()).unwrap())
}

fn paths(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// Two notes committed, then one changed, one removed, two new (one in a
/// new folder): Commit… lists the four, and a commit of all of them makes
/// the branch's tree the disk's, the index git's, the working tree as it
/// was; git agrees.
#[test]
fn a_commit_of_every_change() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    write(&t.path().join("b.md"), "b\n");
    let first = commit_all(&repo, "first");
    write(&t.path().join("a.md"), "a changed\n");
    fs::remove_file(t.path().join("b.md")).unwrap();
    write(&t.path().join("c.md"), "c\n");
    write(&t.path().join("d/e.md"), "e\n");
    let r = found(t.path());
    let c = r.changes().unwrap();
    assert_eq!(c.refused, None);
    assert_eq!(c.branch.as_deref(), Some("main"));
    assert_eq!(
        c.author.as_deref(),
        Some("Made Up <made-up@example.invalid>")
    );
    let listed: Vec<(&str, Mark)> = c.files.iter().map(|f| (f.path.as_str(), f.mark)).collect();
    assert_eq!(
        listed,
        [
            ("a.md", Mark::Modified),
            ("b.md", Mark::Removed),
            ("c.md", Mark::Untracked),
            ("d/e.md", Mark::Untracked)
        ]
    );
    let tree_before = tree_of(t.path());
    let all: Vec<String> = c.files.iter().map(|f| f.path.clone()).collect();
    let done = r.commit(&all, "Four notes\n\nThe body.  \n\n").unwrap();
    assert_eq!(done.count, 4);
    assert_eq!(done.branch, "main");
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.id().to_string(), done.id);
    assert_eq!(head.parent_id(0).unwrap(), first);
    assert_eq!(head.message(), Ok("Four notes\n\nThe body.\n"));
    assert_eq!(head.author().name(), Ok("Made Up"));
    assert_eq!(head_text(&repo, "a.md").as_deref(), Some("a changed\n"));
    assert_eq!(head_text(&repo, "b.md"), None);
    assert_eq!(head_text(&repo, "c.md").as_deref(), Some("c\n"));
    assert_eq!(head_text(&repo, "d/e.md").as_deref(), Some("e\n"));
    assert_eq!(tree_of(t.path()), tree_before, "the working tree as it was");
    assert!(!t.path().join(".git/index.lock").exists());
    // libgit2's status and git's: nothing changed now
    assert!(found(t.path()).changes().unwrap().files.is_empty());
    if let Some(s) = git_says(t.path()) {
        assert_eq!(s, "", "git status");
        let (_, log) = git(t.path(), &["reflog", "-1", "--format=%gs"]).unwrap();
        assert_eq!(log.trim(), "commit: Four notes");
    }
}

/// Only the notes ticked: the others stay changed, and what another git
/// staged (a file not ticked) stays staged and out of the commit.
#[test]
fn a_commit_of_the_notes_ticked_only() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    for n in ["a", "b", "s"] {
        write(&t.path().join(format!("{n}.md")), &format!("{n}\n"));
    }
    commit_all(&repo, "first");
    write(&t.path().join("a.md"), "a changed\n");
    write(&t.path().join("b.md"), "b changed\n");
    write(&t.path().join("s.md"), "s staged\n");
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("s.md")).unwrap();
    index.write().unwrap();
    write(&t.path().join("s.md"), "s staged, then changed again\n");
    let staged = repo
        .index()
        .unwrap()
        .get_path(Path::new("s.md"), 0)
        .unwrap()
        .id;

    let r = found(t.path());
    r.commit(&paths(&["a.md"]), "a only").unwrap();
    assert_eq!(head_text(&repo, "a.md").as_deref(), Some("a changed\n"));
    assert_eq!(head_text(&repo, "b.md").as_deref(), Some("b\n"));
    assert_eq!(head_text(&repo, "s.md").as_deref(), Some("s\n"));
    let index = repo.index().unwrap();
    assert_eq!(
        index.get_path(Path::new("s.md"), 0).unwrap().id,
        staged,
        "still staged"
    );
    let left: Vec<String> = found(t.path())
        .changes()
        .unwrap()
        .files
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert_eq!(left, ["b.md", "s.md"]);
    if let Some(s) = git_says(t.path()) {
        assert_eq!(s, " M b.md\nMM s.md\n");
    }
}

/// The first commit of a repository just made (no index yet, an unborn
/// branch).
#[test]
fn the_first_commit() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    write(&t.path().join("f/b.md"), "b\n");
    assert!(!t.path().join(".git/index").exists());
    let r = found(t.path());
    assert_eq!(r.changes().unwrap().branch.as_deref(), Some("main"));
    let done = r.commit(&paths(&["a.md", "f/b.md"]), "First").unwrap();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.id().to_string(), done.id);
    assert_eq!(head.parent_count(), 0);
    if let Some(s) = git_says(t.path()) {
        assert_eq!(s, "");
        let (_, log) = git(t.path(), &["reflog", "-1", "--format=%gs"]).unwrap();
        assert_eq!(log.trim(), "commit (initial): First");
    }
}

/// Each refusal says why, and changes nothing at all in `.git`: a detached
/// HEAD, a merge under way, another git's lock, signing asked for, no
/// identity, no message, nothing changed among the notes asked.
#[test]
fn refusals_change_nothing() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    let first = commit_all(&repo, "first");
    write(&t.path().join("a.md"), "a changed\n");
    let r = found(t.path());
    let a = paths(&["a.md"]);
    let refused = |why: &str, f: &dyn Fn() -> Result<Committed>| {
        let before = snapshot(&t.path().join(".git"));
        let tree = tree_of(t.path());
        assert_eq!(f().unwrap_err(), why);
        assert_eq!(snapshot(&t.path().join(".git")), before, "{why}");
        assert_eq!(tree_of(t.path()), tree);
    };
    refused(EMPTY_MESSAGE, &|| r.commit(&a, "  \n\n"));
    refused(NOTHING, &|| {
        r.commit(&paths(&["b.md", "../a.md", ".git/config"]), "m")
    });
    // a detached HEAD
    repo.set_head_detached(first).unwrap();
    assert_eq!(r.changes().unwrap().refused.as_deref(), Some(DETACHED));
    refused(DETACHED, &|| r.commit(&a, "m"));
    repo.set_head("refs/heads/main").unwrap();
    // another git's lock
    fs::write(t.path().join(".git/index.lock"), "theirs").unwrap();
    assert_eq!(r.changes().unwrap().refused.as_deref(), Some(LOCKED));
    refused(LOCKED, &|| r.commit(&a, "m"));
    assert_eq!(
        fs::read(t.path().join(".git/index.lock")).unwrap(),
        b"theirs"
    );
    fs::remove_file(t.path().join(".git/index.lock")).unwrap();
    // signing asked for
    repo.config()
        .unwrap()
        .set_bool("commit.gpgsign", true)
        .unwrap();
    refused(SIGNED, &|| r.commit(&a, "m"));
    repo.config()
        .unwrap()
        .set_bool("commit.gpgsign", false)
        .unwrap();
    // a merge under way (git's MERGE_HEAD)
    fs::write(t.path().join(".git/MERGE_HEAD"), format!("{first}\n")).unwrap();
    let why = r.commit(&a, "m").unwrap_err();
    assert!(why.contains("in the middle of a merge"), "{why}");
    assert!(r.changes().unwrap().refused.unwrap().contains("merge"));
    fs::remove_file(t.path().join(".git/MERGE_HEAD")).unwrap();
    // and then it commits
    r.commit(&a, "m").unwrap();
}

/// No name or address: none is made up.
#[test]
fn no_identity_is_said() {
    let t = tempfile::tempdir().unwrap();
    let file = t.path().join("config");
    write(&file, "[user]\n\tname = Someone\n");
    let c = git2::Config::open(&file).unwrap();
    assert_eq!(identity_in(&c), None);
    write(
        &file,
        "[user]\n\tname = Someone\n\temail = s@example.invalid\n[author]\n\tname = Writer\n",
    );
    let c = git2::Config::open(&file).unwrap();
    let i = identity_in(&c).unwrap();
    assert_eq!(i.author.0, "Writer");
    assert_eq!(i.committer.0, "Someone");
    assert!(no_identity(&Fallback::default()).contains("user.name"));
}

fn ada() -> Fallback {
    Fallback {
        person: Some(crate::user::GitPerson {
            name: "Ada Lovelace".into(),
            email: "ada@example.com".into(),
        }),
        ..Fallback::default()
    }
}

/// The words for no name fit the build:
/// the server's name git's global configuration first, then Panda's
/// settings; an application's (which cannot read the global one) Panda's
/// settings, by the Mac's menu item or Panda's menu's line, then this
/// repository's own configuration, never `--global`.
#[test]
fn the_words_for_no_name_fit_the_build() {
    let keys = r#""git": {"name": "Your Name", "email": "you@example.com"}"#;
    let server = no_identity(&Fallback::default());
    assert!(server.contains("git config --global user.name"), "{server}");
    assert!(
        server.contains(keys) && server.contains("the manual’s page Settings says where it is")
    );
    let mac = no_identity(&Fallback {
        application: true,
        settings_menu: Some("Panda > Settings…".into()),
        ..Fallback::default()
    });
    assert!(
        mac.contains("cannot read git’s global configuration"),
        "{mac}"
    );
    assert!(
        mac.contains("(Panda > Settings…)") && mac.contains(keys),
        "{mac}"
    );
    assert!(mac.contains("git config user.name \"Your Name\", then git config user.email"));
    assert!(!mac.contains("--global"), "{mac}");
    let ios = no_identity(&Fallback {
        application: true,
        ..Fallback::default()
    });
    assert!(
        ios.contains("(settings.json: the manual’s page Settings says where it is)"),
        "{ios}"
    );
}

/// Git's name always wins over the settings': the repository's here.
#[test]
fn gits_name_wins_over_the_settings() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    commit_all(&repo, "first");
    write(&t.path().join("a.md"), "a changed\n");
    let r = found(t.path());
    let c = r.changes_as(&ada()).unwrap();
    assert_eq!(
        c.author.as_deref(),
        Some("Made Up <made-up@example.invalid>")
    );
    assert!(!c.from_settings);
    r.commit_as(&paths(&["a.md"]), "m", &ada(), &mut |_| false)
        .unwrap();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    assert_eq!(head.author().name().ok(), Some("Made Up"));
    assert_eq!(head.committer().name().ok(), Some("Made Up"));
}

/// Where git names no one (no global configuration, none in the
/// repository: the Mac application's sandbox), the settings' name and
/// address commit, as author and committer, and Commit… says so; without
/// them, the build's words. Run in a child process whose HOME is empty,
/// so that the person's own `~/.gitconfig` is not read.
#[test]
fn the_settings_name_where_git_has_none() {
    const ME: &str = "git::commit_tests::the_settings_name_where_git_has_none";
    if std::env::var_os("PANDA_TEST_NO_GLOBAL").is_none() {
        let home = tempfile::tempdir().unwrap();
        let out = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", ME, "--test-threads=1"])
            .env("PANDA_TEST_NO_GLOBAL", "1")
            .env("HOME", home.path())
            .env("XDG_CONFIG_HOME", home.path())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success(),
            "{said}{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(said.contains("1 passed"), "{said}");
        return;
    }
    if git2::Config::open_default()
        .ok()
        .and_then(|c| identity_in(&c))
        .is_some()
    {
        // (a name in the system's configuration: nothing to prove here)
        println!("the system's git configuration names someone");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    let repo = init(t.path());
    write(&t.path().join("a.md"), "a\n");
    commit_all(&repo, "first");
    write(&t.path().join("a.md"), "a changed\n");
    let r = found(t.path());
    let none = Fallback::default();
    assert_eq!(
        r.changes_as(&none).unwrap().refused,
        Some(no_identity(&none))
    );
    assert_eq!(
        r.commit_as(&paths(&["a.md"]), "m", &none, &mut |_| false),
        Err(no_identity(&none))
    );
    let c = r.changes_as(&ada()).unwrap();
    assert_eq!(c.author.as_deref(), Some("Ada Lovelace <ada@example.com>"));
    assert!(c.from_settings);
    assert_eq!(c.refused, None);
    r.commit_as(&paths(&["a.md"]), "m", &ada(), &mut |_| false)
        .unwrap();
    let head = repo.head().unwrap().peel_to_commit().unwrap();
    for s in [head.author(), head.committer()] {
        assert_eq!(
            (s.name().ok(), s.email().ok()),
            (Some("Ada Lovelace"), Some("ada@example.com"))
        );
    }
    // nothing of it written to the repository's configuration
    let config = fs::read_to_string(t.path().join(".git/config")).unwrap();
    assert!(!config.contains("Ada"), "{config}");
}

/// Links are never committed, nor anything through a folder that is a
/// link; a submodule is left as it is.
#[test]
fn links_are_refused_and_submodules_left() {
    let t = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    write(&outside.path().join("secret.md"), "outside\n");
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    commit_all(&repo, "first");
    {
        crate::test_system::symlink(outside.path().join("secret.md"), t.path().join("l.md"));
        crate::test_system::symlink(outside.path(), t.path().join("dir"));
        let r = found(t.path());
        let git_before = snapshot(&t.path().join(".git"));
        let why = r.commit(&paths(&["l.md"]), "m").unwrap_err();
        assert!(why.contains("link"), "{why}");
        // (a folder that is a link: git lists it as one entry, a link)
        let listed: Vec<String> = r
            .changes()
            .unwrap()
            .files
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert!(!listed.iter().any(|p| p.starts_with("dir/")), "{listed:?}");
        let why = r.commit(&paths(&["dir"]), "m").unwrap_err();
        assert!(why.contains("link"), "{why}");
        assert_eq!(
            git_but_objects(t.path()),
            git_but_objects_of(&git_before, t.path())
        );
        assert_eq!(head_text(&repo, "secret.md"), None);
    }
}

fn git_but_objects_of(s: &BTreeMap<PathBuf, Vec<u8>>, dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let objects = dir.join(".git/objects");
    s.iter()
        .filter(|(p, _)| !p.starts_with(&objects))
        .map(|(p, b)| (p.clone(), b.clone()))
        .collect()
}

/// A submodule in the library: not listed, and a commit of the rest
/// leaves its entry in the tree and the index as it was.
#[test]
fn a_submodule_is_left_as_it_is() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("a.md")).unwrap();
    let gitlink = git2::Oid::from_str("1234567890123456789012345678901234567890").unwrap();
    index
        .add(&git2::IndexEntry {
            ctime: git2::IndexTime::new(0, 0),
            mtime: git2::IndexTime::new(0, 0),
            dev: 0,
            ino: 0,
            mode: 0o160000,
            uid: 0,
            gid: 0,
            file_size: 0,
            id: gitlink,
            flags: 3,
            flags_extended: 0,
            path: b"sub".to_vec(),
        })
        .unwrap();
    index.write().unwrap();
    let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
    repo.commit(Some("HEAD"), &sig(), &sig(), "first", &tree, &[])
        .unwrap();
    write(&t.path().join("sub/.git"), "gitdir: ../nowhere\n");
    write(&t.path().join("sub/inside.md"), "x\n");
    write(&t.path().join("a.md"), "a changed\n");
    let r = found(t.path());
    let listed: Vec<String> = r
        .changes()
        .unwrap()
        .files
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert_eq!(listed, ["a.md"]);
    assert!(r.commit(&paths(&["sub", "sub/inside.md"]), "m").is_err());
    r.commit(&paths(&["a.md"]), "m").unwrap();
    let tree = repo.head().unwrap().peel_to_tree().unwrap();
    let e = tree.get_path(Path::new("sub")).unwrap();
    assert_eq!((e.id(), e.filemode()), (gitlink, 0o160000));
    assert_eq!(
        repo.index()
            .unwrap()
            .get_path(Path::new("sub"), 0)
            .unwrap()
            .id,
        gitlink
    );
}

/// A library below the repository's root: only its own notes are listed
/// and committed; a change above it, and its index entry, are left.
#[test]
fn a_library_below_the_root_commits_its_own_notes() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("notes/a.md"), "a\n");
    write(&t.path().join("code.rs"), "fn main() {}\n");
    commit_all(&repo, "first");
    write(&t.path().join("notes/a.md"), "a changed\n");
    write(&t.path().join("code.rs"), "fn main() { changed }\n");
    write(&t.path().join("other.md"), "other\n");
    let r = found(&t.path().join("notes"));
    let listed: Vec<String> = r
        .changes()
        .unwrap()
        .files
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert_eq!(listed, ["a.md"]);
    r.commit(
        &paths(&["a.md", "../code.rs", "code.rs", "other.md"]),
        "notes",
    )
    .unwrap();
    assert_eq!(
        head_text(&repo, "notes/a.md").as_deref(),
        Some("a changed\n")
    );
    assert_eq!(
        head_text(&repo, "code.rs").as_deref(),
        Some("fn main() {}\n")
    );
    assert_eq!(head_text(&repo, "other.md"), None);
    if let Some(s) = git_says(t.path()) {
        assert_eq!(s, " M code.rs\n?? other.md\n");
    }
}

/// What git would change on its way into a commit is git's to commit:
/// a filter (Git LFS's), line endings git converts in a file with a
/// carriage return (converted on Windows:
/// `git_for_windows_line_endings_go_in_and_out`), `ident`. A file with no
/// carriage return under `text=auto` is committed (git would store the same
/// bytes).
#[test]
fn files_git_would_filter_are_refused() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(
        &t.path().join(".gitattributes"),
        "*.png filter=lfs -text\n* text=auto\n*.id ident\n",
    );
    write(&t.path().join("a.md"), "a\n");
    commit_all(&repo, "first");
    write(&t.path().join("p.png"), "a picture\n");
    write(&t.path().join("crlf.md"), "one\r\ntwo\r\n");
    write(&t.path().join("lf.md"), "one\ntwo\n");
    write(&t.path().join("x.id"), "$Id$\n");
    let r = found(t.path());
    for (p, what) in [
        ("p.png", "filter"),
        #[cfg(not(windows))]
        ("crlf.md", "line endings"),
        ("x.id", "ident"),
    ] {
        let why = r.commit(&paths(&[p]), "m").unwrap_err();
        assert!(why.contains(what) && why.contains(p), "{why}");
    }
    r.commit(&paths(&["lf.md"]), "m").unwrap();
    if let Some(s) = git_says(t.path()) {
        assert!(!s.contains("lf.md") || s.contains("crlf.md"), "{s}");
        assert!(!s.lines().any(|l| l.ends_with(" lf.md")), "{s}");
    }
}

/// Git for Windows as it is installed (`core.autocrlf=true`): a note with
/// CRLF is LF in the commit and git sees nothing changed; its changes
/// discarded, it has CRLF again; so by `eol=crlf`. One committed with CRLF
/// stays so.
#[cfg(windows)]
#[test]
fn git_for_windows_line_endings_go_in_and_out() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("old.md"), "one\r\n");
    write(&t.path().join(".gitattributes"), "*.txt eol=crlf\n");
    commit_all(&repo, "with CRLF, before");
    repo.config()
        .unwrap()
        .set_str("core.autocrlf", "true")
        .unwrap();
    write(&t.path().join("a.md"), "one\r\ntwo\r\n");
    write(&t.path().join("a.txt"), "one\r\ntwo\r\n");
    write(&t.path().join("old.md"), "one\r\ntwo\r\n");
    let all = ["a.md", "a.txt", "old.md"];
    found(t.path()).commit(&paths(&all), "m").unwrap();
    let r = found(t.path());
    assert_eq!(r.committed("a.md").unwrap().unwrap(), b"one\ntwo\n");
    assert_eq!(r.committed("a.txt").unwrap().unwrap(), b"one\ntwo\n");
    assert_eq!(r.committed("old.md").unwrap().unwrap(), b"one\r\ntwo\r\n");
    assert_eq!(git_says(t.path()).unwrap(), "");
    for p in ["a.md", "a.txt", "old.md"] {
        write(&t.path().join(p), "changed\r\n");
        assert_eq!(
            found(t.path()).discard(p).unwrap(),
            Discard::Restore(b"one\r\ntwo\r\n".to_vec()),
            "{p}"
        );
    }
}

/// A file at the cap is committed; a byte more is refused, in words.
#[test]
fn the_largest_file_a_commit_takes() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    commit_all(&repo, "first");
    let big = vec![b'x'; COMMIT_FILE_MAX as usize];
    fs::write(t.path().join("big.ipynb"), &big).unwrap();
    let r = found(t.path());
    r.commit(&paths(&["big.ipynb"]), "big").unwrap();
    let tree = repo.head().unwrap().peel_to_tree().unwrap();
    let id = tree.get_path(Path::new("big.ipynb")).unwrap().id();
    assert_eq!(repo.find_blob(id).unwrap().size(), big.len());
    let mut more = big;
    more.push(b'x');
    fs::write(t.path().join("big.ipynb"), &more).unwrap();
    let why = found(t.path())
        .commit(&paths(&["big.ipynb"]), "big")
        .unwrap_err();
    assert!(why.contains("larger than Panda commits (64 MB)"), "{why}");
}

/// A kill after each step leaves a repository git reads, with nothing
/// lost: after the objects, nothing but loose objects; with the lock held,
/// the lock (git's own words then say to remove it), the branch and the
/// index as they were; after the branch moved, the commit there and the
/// lock behind, the index as it was.
#[test]
fn a_kill_at_each_step() {
    for step in [Step::Objects, Step::Locked, Step::Moved] {
        let t = tempfile::tempdir().unwrap();
        let repo = repo_at(t.path());
        write(&t.path().join("a.md"), "a\n");
        let first = commit_all(&repo, "first");
        write(&t.path().join("a.md"), "a changed\n");
        let before = git_but_objects(t.path());
        let tree = tree_of(t.path());
        let r = found(t.path());
        assert!(
            r.commit_with(&paths(&["a.md"]), "m", &mut |s| s == step)
                .is_err()
        );
        assert_eq!(tree_of(t.path()), tree, "{step:?}: the working tree");
        let lock = t.path().join(".git/index.lock");
        let head = repo.refname_to_id("refs/heads/main").unwrap();
        match step {
            Step::Objects => {
                assert_eq!(git_but_objects(t.path()), before, "{step:?}");
                assert_eq!(head, first);
            }
            Step::Locked => {
                assert!(lock.exists());
                assert_eq!(head, first);
                let mut now = git_but_objects(t.path());
                now.remove(&lock);
                assert_eq!(now, before, "{step:?}: nothing but the lock");
            }
            Step::Moved => {
                assert!(lock.exists());
                assert_ne!(head, first);
                assert_eq!(head_text(&repo, "a.md").as_deref(), Some("a changed\n"));
            }
            Step::Sized { .. } => unreachable!(),
        }
        // another try waits for the lock, in git's words
        if lock.exists() {
            assert_eq!(
                found(t.path()).commit(&paths(&["a.md"]), "m").unwrap_err(),
                LOCKED
            );
            if let Some((ok, out)) = git(t.path(), &["add", "a.md"]) {
                assert!(!ok && out.contains("index.lock"), "{out}");
            }
            fs::remove_file(&lock).unwrap();
        }
        if let Some(s) = git_says(t.path()) {
            match step {
                Step::Moved => assert_eq!(s, "MM a.md\n", "the index as before the commit"),
                _ => assert_eq!(s, " M a.md\n"),
            }
        }
        // and the next commit (or `git reset`) mends it
        if step != Step::Moved {
            found(t.path()).commit(&paths(&["a.md"]), "m").unwrap();
            if let Some(s) = git_says(t.path()) {
                assert_eq!(s, "");
            }
        }
    }
}

/// Another git commits while Panda holds the index's lock (it moves the
/// branch, which needs no index): Panda's compare-and-swap fails, the
/// lock is removed, the index and the other's commit are as they were.
#[test]
fn the_branch_moved_meanwhile() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    commit_all(&repo, "first");
    write(&t.path().join("a.md"), "a changed\n");
    let index_before = fs::read(t.path().join(".git/index")).unwrap();
    let r = found(t.path());
    let mut theirs = None;
    let why = r
        .commit_with(&paths(&["a.md"]), "m", &mut |s| {
            if s == Step::Locked {
                let parent = repo.head().unwrap().peel_to_commit().unwrap();
                let tree = parent.tree().unwrap();
                theirs = Some(
                    repo.commit(
                        Some("refs/heads/main"),
                        &sig(),
                        &sig(),
                        "theirs",
                        &tree,
                        &[&parent],
                    )
                    .unwrap(),
                );
            }
            false
        })
        .unwrap_err();
    assert_eq!(why, MOVED);
    assert_eq!(
        repo.refname_to_id("refs/heads/main").unwrap(),
        theirs.unwrap()
    );
    assert!(!t.path().join(".git/index.lock").exists());
    assert_eq!(fs::read(t.path().join(".git/index")).unwrap(), index_before);
}

/// The hostile configuration of `tests.rs` (every program a
/// configuration can name, every hook), signing aside: a commit runs none
/// of them; and a note whose attributes name a filter is refused.
#[test]
fn a_commit_runs_nothing_of_the_repositorys() {
    let t = tempfile::tempdir().unwrap();
    let lib = t.path().join("lib");
    let witnesses = t.path().join("ran");
    fs::create_dir(&witnesses).unwrap();
    let repo = repo_at(&lib);
    write(&lib.join("a.md"), "a\n");
    commit_all(&repo, "first");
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
        ("core.editor", "editor"),
        ("core.pager", "pager"),
        ("core.askPass", "askPass"),
        ("filter.x.clean", "clean"),
        ("filter.x.smudge", "smudge"),
        ("filter.x.process", "process"),
        ("gpg.program", "gpg"),
        ("credential.helper", "credential"),
    ] {
        c.set_str(key, &run(name)).unwrap();
    }
    c.set_bool("filter.x.required", true).unwrap();
    c.set_str("core.hooksPath", lib.join(".git/hooks").to_str().unwrap())
        .unwrap();
    for hook in [
        "pre-commit",
        "prepare-commit-msg",
        "commit-msg",
        "post-commit",
        "reference-transaction",
        "post-index-change",
        "fsmonitor-watchman",
        "pre-auto-gc",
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
    write(&lib.join(".gitattributes"), "*.txt filter=x\n");
    write(&lib.join("a.md"), "a changed\n");
    write(&lib.join("b.txt"), "b\n");
    let r = found(&lib);
    assert!(
        r.commit(&paths(&["b.txt"]), "m")
            .unwrap_err()
            .contains("filter")
    );
    r.commit(&paths(&["a.md"]), "m").unwrap();
    let ran: Vec<_> = fs::read_dir(&witnesses)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(ran.is_empty(), "programs ran: {ran:?}");
}

/// A damaged repository (the last commit's tree missing): refused in
/// words, nothing but loose objects written.
#[test]
fn a_damaged_repository_is_refused() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    let first = commit_all(&repo, "first");
    let tree = repo.find_commit(first).unwrap().tree_id().to_string();
    fs::remove_file(
        t.path()
            .join(".git/objects")
            .join(&tree[..2])
            .join(&tree[2..]),
    )
    .unwrap();
    write(&t.path().join("a.md"), "a changed\n");
    let before = git_but_objects(t.path());
    let r = found(t.path());
    assert!(r.commit(&paths(&["a.md"]), "m").is_err());
    assert_eq!(git_but_objects(t.path()), before);
}

/// What a discard writes: a changed note its last commit's text; a new
/// note removed; a removed one made again. Refused where git staged
/// something else, or the note is a link; and `.git` is never written.
#[test]
fn what_a_discard_writes() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    write(&t.path().join("b.md"), "b\n");
    write(&t.path().join("s.md"), "s\n");
    commit_all(&repo, "first");
    write(&t.path().join("a.md"), "a changed\n");
    fs::remove_file(t.path().join("b.md")).unwrap();
    write(&t.path().join("new.md"), "new\n");
    write(&t.path().join("s.md"), "s staged\n");
    let mut index = repo.index().unwrap();
    index.add_path(Path::new("s.md")).unwrap();
    index.write().unwrap();
    let before = snapshot(&t.path().join(".git"));
    let r = found(t.path());
    assert_eq!(
        r.discard("a.md").unwrap(),
        Discard::Restore(b"a\n".to_vec())
    );
    assert_eq!(
        r.discard("b.md").unwrap(),
        Discard::Revive(b"b\n".to_vec(), false)
    );
    assert_eq!(r.discard("new.md").unwrap(), Discard::Remove);
    assert!(r.discard("s.md").unwrap_err().contains("staged"));
    assert!(r.discard("none.md").unwrap_err().contains("no changes"));
    {
        crate::test_system::symlink("a.md", t.path().join("l.md"));
        assert!(r.discard("l.md").unwrap_err().contains("link"));
    }
    fs::write(t.path().join(".git/index.lock"), "theirs").unwrap();
    assert_eq!(r.discard("a.md").unwrap_err(), LOCKED);
    fs::remove_file(t.path().join(".git/index.lock")).unwrap();
    assert_eq!(
        snapshot(&t.path().join(".git")),
        before,
        "nothing written to .git"
    );
}

/// What a page asks of a library below the root, by its own names.
#[test]
fn a_discard_below_the_root() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("notes/a.md"), "a\n");
    commit_all(&repo, "first");
    write(&t.path().join("notes/a.md"), "a changed\n");
    let r = found(&t.path().join("notes"));
    assert_eq!(
        r.discard("a.md").unwrap(),
        Discard::Restore(b"a\n".to_vec())
    );
}

/// A change made between the listing and the commit is the commit's (the
/// file as it is when committed); a note committed by another git
/// meanwhile is left out.
#[test]
fn what_changed_since_the_listing() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    write(&t.path().join("b.md"), "b\n");
    commit_all(&repo, "first");
    write(&t.path().join("a.md"), "a changed\n");
    write(&t.path().join("b.md"), "b changed\n");
    let r = found(t.path());
    let listed = r.changes().unwrap();
    assert_eq!(listed.files.len(), 2);
    write(&t.path().join("a.md"), "a changed again\n");
    commit_all(&repo, "theirs: everything");
    write(&t.path().join("a.md"), "a changed a third time\n");
    let done = r.commit(&paths(&["a.md", "b.md"]), "m").unwrap();
    assert_eq!(done.count, 1);
    assert_eq!(
        head_text(&repo, "a.md").as_deref(),
        Some("a changed a third time\n")
    );
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, .. ProptestConfig::default() })]

    /// Any changes to eight notes (each kept, changed, removed, or new),
    /// any of them ticked: the new commit's tree is the last one's with the
    /// ticked notes as on disk, the rest as they were; the working tree is
    /// untouched; the ticked notes are unchanged to git after it, the
    /// others as changed as before.
    #[test]
    fn a_commit_takes_exactly_the_notes_ticked(
        what in proptest::collection::vec(0u8..4, 8),
        ticked in proptest::collection::vec(any::<bool>(), 8),
    ) {
        let t = tempfile::tempdir().unwrap();
        let repo = repo_at(t.path());
        for (i, w) in what.iter().enumerate() {
            if *w != 3 {
                write(&t.path().join(format!("d{}/n{i}.md", i % 3)), &format!("n{i}\n"));
            }
        }
        write(&t.path().join("keep.md"), "keep\n");
        commit_all(&repo, "first");
        for (i, w) in what.iter().enumerate() {
            let p = t.path().join(format!("d{}/n{i}.md", i % 3));
            match w {
                1 => write(&p, &format!("n{i} changed\n")),
                2 => fs::remove_file(&p).unwrap(),
                3 => write(&p, &format!("n{i} new\n")),
                _ => {}
            }
        }
        let tree = tree_of(t.path());
        let r = found(t.path());
        let before: BTreeMap<String, Mark> = r.changes().unwrap().files.into_iter().map(|c| (c.path, c.mark)).collect();
        let chosen: Vec<String> = (0..8).filter(|&i| ticked[i]).map(|i| format!("d{}/n{i}.md", i % 3)).collect();
        let old = repo.head().unwrap().peel_to_commit().unwrap();
        let result = r.commit(&chosen, "m");
        let any = chosen.iter().any(|p| before.contains_key(p));
        prop_assert_eq!(result.is_ok(), any, "{:?}", result);
        prop_assert_eq!(tree_of(t.path()), tree);
        for (i, tick) in ticked.iter().enumerate() {
            let p = format!("d{}/n{i}.md", i % 3);
            let on_disk = fs::read_to_string(t.path().join(&p)).ok();
            let then = old.tree().unwrap().get_path(Path::new(&p)).ok()
                .map(|e| String::from_utf8(repo.find_blob(e.id()).unwrap().content().to_vec()).unwrap());
            let expect = if *tick { on_disk } else { then };
            prop_assert_eq!(head_text(&repo, &p), expect, "{}", p);
        }
        let after: BTreeMap<String, Mark> = found(t.path()).changes().unwrap().files.into_iter().map(|c| (c.path, c.mark)).collect();
        let left: BTreeMap<String, Mark> = before.into_iter().filter(|(p, _)| !chosen.contains(p)).collect();
        prop_assert_eq!(after, left);
        prop_assert!(!t.path().join(".git/index.lock").exists());
    }
}

// Repositories that once made a commit or a discard do wrong, kept.

/// A library whose `.git` is a file, or a
/// link, naming another repository's git folder is not read and never
/// written: the other repository is byte for byte as it was.
#[test]
fn a_git_folder_elsewhere_is_neither_read_nor_written() {
    let t = tempfile::tempdir().unwrap();
    let other = t.path().join("dotfiles");
    fs::create_dir_all(&other).unwrap();
    let o = repo_at(&other);
    write(&other.join("profile"), "export PATH=...\n");
    commit_all(&o, "dotfiles");
    let before = snapshot(&other.join(".git"));
    // a `.git` file, relative, as git writes for a worktree
    let lib = t.path().join("Downloads/notes");
    write(&lib.join("hello.md"), "# Hello\n");
    write(&lib.join(".git"), "gitdir: ../../dotfiles/.git\n");
    // and a `.git` that is a link to it
    let lib2 = t.path().join("linked");
    write(&lib2.join("hello.md"), "# Hello\n");
    crate::test_system::symlink(other.join(".git"), lib2.join(".git"));
    for l in [&lib, &lib2] {
        match find(&crate::paths::real(l).unwrap()) {
            Found::Refused(why) => assert_eq!(why, ELSEWHERE),
            Found::Repository(_) => panic!("{}: read", l.display()),
            Found::None => panic!("{}: not seen", l.display()),
        }
    }
    assert_eq!(snapshot(&other.join(".git")), before);
}

/// What is still allowed: a linked worktree and a submodule's
/// checkout name their git folder back, and commit in their own.
#[test]
fn a_linked_worktree_and_a_submodule_commit_in_their_own() {
    let t = tempfile::tempdir().unwrap();
    let main = t.path().join("main");
    fs::create_dir_all(&main).unwrap();
    let repo = repo_at(&main);
    write(&main.join("a.md"), "a\n");
    commit_all(&repo, "first");
    let wt = t.path().join("wt");
    let Some((ok, out)) = git(
        &main,
        &["worktree", "add", "-q", "-b", "side", wt.to_str().unwrap()],
    ) else {
        return;
    };
    assert!(ok, "{out}");
    write(&wt.join("w.md"), "w\n");
    let r = found(&wt);
    r.commit(&paths(&["w.md"]), "in the worktree").unwrap();
    assert_eq!(
        head_text(&Repository::open(&wt).unwrap(), "w.md").as_deref(),
        Some("w\n")
    );
    assert_eq!(head_text(&repo, "w.md"), None, "main's branch untouched");
    // a submodule: its `.git` a file naming `.git/modules/sub`, whose
    // configuration names the checkout back
    let sub_src = t.path().join("subsrc");
    fs::create_dir_all(&sub_src).unwrap();
    let s = repo_at(&sub_src);
    write(&sub_src.join("s.md"), "s\n");
    commit_all(&s, "sub");
    let (ok, out) = git(
        &main,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            sub_src.to_str().unwrap(),
            "sub",
        ],
    )
    .unwrap();
    assert!(ok, "{out}");
    let sub = main.join("sub");
    assert!(sub.join(".git").is_file());
    for (k, v) in [
        ("user.name", "Made Up"),
        ("user.email", "made-up@example.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        git(&sub, &["config", k, v]).unwrap();
    }
    write(&sub.join("s.md"), "s changed\n");
    found(&sub)
        .commit(&paths(&["s.md"]), "in the submodule")
        .unwrap();
    assert_eq!(
        head_text(&Repository::open(&sub).unwrap(), "s.md").as_deref(),
        Some("s changed\n")
    );
}

/// A sparse checkout's files not checked out
/// (the skip-worktree bit) are not removed: not listed, not counted, not
/// committed as deletions by "every change", not brought back by a discard.
#[test]
fn a_sparse_checkouts_absent_files_are_not_removed() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    write(&t.path().join("sub/b.md"), "b\n");
    commit_all(&repo, "first");
    let Some((ok, out)) = git(t.path(), &["sparse-checkout", "set", "--no-cone", "/*.md"]) else {
        return;
    };
    assert!(ok, "{out}");
    assert!(!t.path().join("sub/b.md").exists());
    write(&t.path().join("a.md"), "a changed\n");
    let r = found(t.path());
    let c = r.changes().unwrap();
    let listed: Vec<&str> = c.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(listed, ["a.md"]);
    assert_eq!(r.marks().unwrap().removed, 0);
    let all: Vec<String> = c.files.iter().map(|f| f.path.clone()).collect();
    r.commit(&all, "edit a").unwrap();
    assert_eq!(head_text(&repo, "sub/b.md").as_deref(), Some("b\n"));
    assert!(
        r.discard("sub/b.md")
            .unwrap_err()
            .contains("sparse checkout")
    );
    assert_eq!(git_says(t.path()).unwrap_or_default(), "");
}

/// A split index and a
/// sparse index are refused in a sentence of ours.
#[test]
fn a_split_or_sparse_index_is_refused_in_words() {
    for args in [
        &["update-index", "--split-index"][..],
        &["sparse-checkout", "init", "--cone", "--sparse-index"][..],
    ] {
        let t = tempfile::tempdir().unwrap();
        let repo = repo_at(t.path());
        write(&t.path().join("a.md"), "a\n");
        write(&t.path().join("sub/b.md"), "b\n");
        commit_all(&repo, "first");
        let Some((ok, out)) = git(t.path(), args) else {
            return;
        };
        assert!(ok, "{out}");
        if args[0] == "sparse-checkout" {
            git(t.path(), &["sparse-checkout", "set", "nothere"]).unwrap();
        }
        write(&t.path().join("a.md"), "a changed\n");
        let r = found(t.path());
        assert_eq!(r.changes().unwrap_err(), INDEX_FORM, "{args:?}");
        assert_eq!(r.marks().unwrap_err(), INDEX_FORM, "{args:?}");
        let before = git_but_objects(t.path());
        assert_eq!(r.commit(&paths(&["a.md"]), "m").unwrap_err(), INDEX_FORM);
        assert_eq!(git_but_objects(t.path()), before);
    }
}

/// A branch's lock left behind is named, by the
/// listing and by a commit, and nothing is written.
#[test]
fn a_branchs_lock_is_named() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    commit_all(&repo, "first");
    write(&t.path().join("a.md"), "a changed\n");
    write(&t.path().join(".git/refs/heads/main.lock"), "");
    let before = git_but_objects(t.path());
    let r = found(t.path());
    let c = r.changes().unwrap();
    assert_eq!(c.refused.as_deref(), Some(branch_locked("main").as_str()));
    assert_eq!(c.branch.as_deref(), Some("main"));
    assert!(branch_locked("main").contains(".git/refs/heads/main.lock"));
    assert_eq!(
        r.commit(&paths(&["a.md"]), "m").unwrap_err(),
        branch_locked("main")
    );
    assert_eq!(git_but_objects(t.path()), before);
}

/// A discard refuses what a commit refuses,
/// a file git changes on its way out (Git LFS's pointer, a
/// `working-tree-encoding`, line endings made CRLF).
#[test]
fn a_discard_refuses_what_git_would_change_on_checkout() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(
        &t.path().join(".gitattributes"),
        "big.md filter=lfs diff=lfs merge=lfs -text\nu.md working-tree-encoding=UTF-16LE\nc.md eol=crlf\n",
    );
    write(
        &t.path().join("big.md"),
        "version https://git-lfs.github.com/spec/v1\noid sha256:4d7a\nsize 12\n",
    );
    write(&t.path().join("u.md"), "hello\n");
    write(&t.path().join("c.md"), "one\ntwo\n");
    write(&t.path().join("plain.md"), "plain\n");
    commit_all(&repo, "first");
    for (p, what) in [
        ("big.md", "Git LFS"),
        ("u.md", "working-tree-encoding"),
        #[cfg(not(windows))]
        ("c.md", "CRLF"),
    ] {
        write(&t.path().join(p), "changed\n");
        let why = found(t.path()).discard(p).unwrap_err();
        assert!(
            why.contains(what) && why.contains("git restore"),
            "{p}: {why}"
        );
    }
    write(&t.path().join("plain.md"), "changed\n");
    assert_eq!(
        found(t.path()).discard("plain.md").unwrap(),
        Discard::Restore(b"plain\n".to_vec())
    );
}

/// A change that takes another's place goes with
/// it or not at all: a note become a folder, a folder become a note.
#[test]
fn a_change_that_takes_anothers_place_goes_with_it() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("Ideas"), "old ideas\n");
    write(&t.path().join("Old/x.md"), "x\n");
    write(&t.path().join("keep.md"), "k\n");
    let first = commit_all(&repo, "one");
    fs::remove_file(t.path().join("Ideas")).unwrap();
    write(&t.path().join("Ideas/one.md"), "new\n");
    fs::remove_dir_all(t.path().join("Old")).unwrap();
    write(&t.path().join("Old"), "now a file\n");
    let r = found(t.path());
    let before = git_but_objects(t.path());
    let why = r.commit(&paths(&["Ideas/one.md"]), "m").unwrap_err();
    assert!(
        why.contains("Ideas/one.md takes the place of Ideas,"),
        "{why}"
    );
    let why = r.commit(&paths(&["Old"]), "m").unwrap_err();
    assert!(why.contains("Old takes the place of Old/x.md,"), "{why}");
    assert_eq!(git_but_objects(t.path()), before);
    assert_eq!(repo.head().unwrap().target().unwrap(), first);
    r.commit(
        &paths(&["Ideas", "Ideas/one.md", "Old", "Old/x.md"]),
        "both",
    )
    .unwrap();
    assert_eq!(head_text(&repo, "Ideas/one.md").as_deref(), Some("new\n"));
    assert_eq!(head_text(&repo, "Old").as_deref(), Some("now a file\n"));
    assert_eq!(git_says(t.path()).unwrap_or_default(), "");
}

/// A discard brings back only a file Panda
/// opens, executable if it was so in the last commit; a removed file
/// Panda does not open is git's (and the listing says so).
#[test]
fn a_discard_brings_back_only_what_panda_opens() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("run.sh"), "#!/bin/sh\necho hi\n");
    write(&t.path().join("data.bin"), "\u{1}\u{2}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(t.path().join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    commit_all(&repo, "first");
    fs::remove_file(t.path().join("run.sh")).unwrap();
    fs::remove_file(t.path().join("data.bin")).unwrap();
    let r = found(t.path());
    let c = r.changes().unwrap();
    let no_discard: Vec<(&str, bool)> = c
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.no_discard))
        .collect();
    assert_eq!(no_discard, [("data.bin", true), ("run.sh", false)]);
    assert_eq!(
        r.discard("run.sh").unwrap(),
        Discard::Revive(b"#!/bin/sh\necho hi\n".to_vec(), cfg!(unix))
    );
    assert!(
        r.discard("data.bin")
            .unwrap_err()
            .contains("Panda does not open data.bin")
    );
}

/// A link is listed, marked a link (its box off
/// in the page), and does not stop the commit of everything else.
#[test]
fn a_link_is_listed_apart_and_stops_nothing_else() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    commit_all(&repo, "first");
    let outside = tempfile::tempdir().unwrap();
    write(&outside.path().join("secret.md"), "secret\n");
    crate::test_system::symlink(outside.path().join("secret.md"), t.path().join("l.md"));
    crate::test_system::symlink(outside.path(), t.path().join("d"));
    write(&t.path().join("a.md"), "a changed\n");
    let r = found(t.path());
    let c = r.changes().unwrap();
    let rows: Vec<(&str, bool, bool)> = c
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.link, f.no_discard))
        .collect();
    assert_eq!(
        rows,
        [
            ("a.md", false, false),
            ("d", true, true),
            ("l.md", true, true)
        ]
    );
    // "every change", as the page sends it: the links left out
    let every: Vec<String> = c
        .files
        .iter()
        .filter(|f| !f.link)
        .map(|f| f.path.clone())
        .collect();
    r.commit(&every, "a").unwrap();
    assert_eq!(head_text(&repo, "a.md").as_deref(), Some("a changed\n"));
    assert_eq!(head_text(&repo, "l.md"), None);
    // a link chosen by name: refused, in words
    assert!(
        r.commit(&paths(&["l.md"]), "l")
            .unwrap_err()
            .contains("l.md is a link")
    );
}

/// A commit says what it takes before it
/// reads any of it (the server's allowance grows from that), and refuses
/// more bytes than it may store at once, before writing anything.
#[test]
fn a_commit_is_sized_before_it_reads() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    write(&t.path().join("a.md"), "a\n");
    commit_all(&repo, "first");
    write(&t.path().join("a.md"), "a changed\n");
    write(&t.path().join("b.md"), &"b".repeat(3000));
    let mut seen = Vec::new();
    found(t.path())
        .commit_with(&paths(&["a.md", "b.md"]), "m", &mut |s| {
            seen.push(s);
            false
        })
        .unwrap();
    assert_eq!(
        seen[0],
        Step::Sized {
            notes: 2,
            bytes: 3010
        }
    );
    assert_eq!(&seen[1..], [Step::Objects, Step::Locked, Step::Moved]);
}

/// Names a Mac's file system
/// takes for one file (two cases, two Unicode forms) are two entries to
/// git. On Linux they are two files: a commit and a discard of one leave
/// the other as it was, entry and file (DESIGN, "Commit and discard": what
/// a Mac does with them is for the launch check). Not on a Mac nor on
/// Windows, where the test cannot make its files: a pair is one there.
#[cfg(not(any(target_os = "macos", windows)))]
#[test]
fn names_a_mac_folds_together_are_kept_apart() {
    let t = tempfile::tempdir().unwrap();
    let repo = repo_at(t.path());
    let (nfc, nfd) = ("caf\u{e9}.md", "cafe\u{301}.md");
    write(&t.path().join("Note.md"), "upper\n");
    write(&t.path().join("note.md"), "lower\n");
    write(&t.path().join(nfc), "composed\n");
    write(&t.path().join(nfd), "decomposed\n");
    commit_all(&repo, "first");
    write(&t.path().join("note.md"), "lower changed\n");
    write(&t.path().join(nfd), "decomposed changed\n");
    let r = found(t.path());
    let listed: Vec<String> = r
        .changes()
        .unwrap()
        .files
        .iter()
        .map(|f| f.path.clone())
        .collect();
    assert_eq!(listed, [nfd.to_string(), "note.md".to_string()]);
    r.commit(&paths(&["note.md"]), "lower").unwrap();
    assert_eq!(head_text(&repo, "Note.md").as_deref(), Some("upper\n"));
    assert_eq!(
        head_text(&repo, "note.md").as_deref(),
        Some("lower changed\n")
    );
    assert_eq!(
        found(t.path()).discard(nfd).unwrap(),
        Discard::Restore(b"decomposed\n".to_vec())
    );
    assert_eq!(head_text(&repo, nfc).as_deref(), Some("composed\n"));
    assert_eq!(
        fs::read_to_string(t.path().join(nfc)).unwrap(),
        "composed\n"
    );
    if let Some(s) = git_says(t.path()) {
        assert_eq!(s.lines().count(), 1, "{s}");
    }
}

// A `.git` that is not the library's own: two more ways, and their kin.

/// A made-up other repository ("dotfiles", one commit) and a library
/// folder beside it; the other's `.git` as bytes, to compare after.
fn victim(t: &Path) -> (PathBuf, PathBuf) {
    let other = t.join("home/dotfiles");
    fs::create_dir_all(&other).unwrap();
    let o = repo_at(&other);
    write(&other.join("profile"), "export PATH=...\n");
    commit_all(&o, "dotfiles");
    let lib = t.join("home/notes");
    fs::create_dir_all(&lib).unwrap();
    (other, lib)
}

/// The library is refused at `find` (no git is shown) with `why`,
/// and the other repository's `.git` is as it was.
fn refused_and_untouched(lib: &Path, other: &Path, why: &dyn Fn(&str) -> bool) {
    let before = snapshot(&other.join(".git"));
    match find(&crate::paths::real(lib).unwrap()) {
        Found::Refused(w) => assert!(why(&w), "{}: {w}", lib.display()),
        Found::Repository(r) => {
            let _ = r.commit(&paths(&["hello.md"]), "notes");
            panic!("{}: read", lib.display())
        }
        Found::None => panic!("{}: not seen", lib.display()),
    }
    assert_eq!(snapshot(&other.join(".git")), before);
}

/// The library's `.git` is a folder
/// of its own holding `HEAD` and a `commondir` naming another
/// repository's git folder, with or without a `gitdir` file naming it
/// back: not read, nothing written there.
#[test]
fn a_git_folder_sharing_anothers_is_neither_read_nor_written() {
    for back in ["abs", "rel", "none"] {
        let t = tempfile::tempdir().unwrap();
        let (other, lib) = victim(t.path());
        write(&lib.join("hello.md"), "# Hello\n");
        write(&lib.join(".git/HEAD"), "ref: refs/heads/main\n");
        write(&lib.join(".git/commondir"), "../../dotfiles/.git\n");
        match back {
            "abs" => write(
                &lib.join(".git/gitdir"),
                &format!("{}\n", lib.join(".git").display()),
            ),
            "rel" => write(&lib.join(".git/gitdir"), ".git\n"),
            _ => {}
        }
        // (without the `gitdir` file libgit2 takes the other's folder for
        // the working tree, and the working tree's rule refuses it first)
        refused_and_untouched(&lib, &other, &|w| w == ELSEWHERE || w == WORKTREE);
    }
}

/// Its kin: a `.git` file naming a
/// folder inside the library, which names the `.git` back as a linked
/// worktree's does (`gitdir`, a `commondir` naming the other repository;
/// even under a `worktrees` folder of the library's), or as a
/// submodule's (`core.worktree = ..`): the library made it, so it names
/// nothing back. Refused.
#[test]
fn a_git_folder_inside_the_library_names_nothing_back() {
    for case in ["worktree", "worktrees", "submodule"] {
        let t = tempfile::tempdir().unwrap();
        let (other, lib) = victim(t.path());
        write(&lib.join("hello.md"), "# Hello\n");
        let hidden = match case {
            "worktrees" => "x/worktrees/n",
            _ => "hidden",
        };
        let g = lib.join(hidden);
        if case == "submodule" {
            drop(repo_at(&lib));
            fs::rename(lib.join(".git"), &g).unwrap();
            let mut c = git2::Config::open(&g.join("config")).unwrap();
            c.set_str("core.worktree", "..").unwrap();
            // (its branch's folder a link into the other's, for good measure)
            fs::remove_dir_all(g.join("refs/heads")).unwrap();
            crate::test_system::symlink(other.join(".git/refs/heads"), g.join("refs/heads"));
        } else {
            write(&g.join("HEAD"), "ref: refs/heads/main\n");
            write(
                &g.join("commondir"),
                &format!("{}\n", crate::paths::slashed(&other.join(".git"))),
            );
            write(
                &g.join("gitdir"),
                &format!("{}\n", crate::paths::slashed(&lib.join(".git"))),
            );
        }
        write(&lib.join(".git"), &format!("gitdir: ./{hidden}\n"));
        refused_and_untouched(&lib, &other, &|w| w == ELSEWHERE);
    }
}

/// The library's own repository with a link where a commit writes (its
/// branch's folder, its refs, its objects or one of their folders, its
/// logs), or a log with a second name (a hard link to another's log, to
/// which a commit appends): refused, saying where, before anything is
/// read or written; the other repository as it was.
#[test]
fn a_link_where_a_commit_writes_is_refused() {
    use crate::test_system::symlink;
    type Make<'a> = &'a dyn Fn(&Path, &Path);
    let cases: [(&str, Make); 8] = [
        ("refs/heads", &|lib, other| {
            fs::remove_dir_all(lib.join(".git/refs/heads")).unwrap();
            symlink(other.join(".git/refs/heads"), lib.join(".git/refs/heads"));
            write(
                &lib.join(".git/objects/info/alternates"),
                &format!("{}\n", other.join(".git/objects").display()),
            );
        }),
        ("refs", &|lib, other| {
            fs::remove_dir_all(lib.join(".git/refs")).unwrap();
            symlink(other.join(".git/refs"), lib.join(".git/refs"));
        }),
        ("objects", &|lib, other| {
            fs::rename(lib.join(".git/objects"), lib.join(".git/objects.kept")).unwrap();
            symlink(other.join(".git/objects"), lib.join(".git/objects"));
        }),
        ("objects/", &|lib, other| {
            // (a folder not there yet: the next object's)
            for i in 0..=255u8 {
                let h = format!("{i:02x}");
                if !lib.join(".git/objects").join(&h).exists() {
                    symlink(
                        other.join(".git/objects"),
                        lib.join(".git/objects").join(&h),
                    );
                }
            }
        }),
        ("refs/heads/main", &|lib, other| {
            fs::remove_file(lib.join(".git/refs/heads/main")).unwrap();
            symlink(
                other.join(".git/refs/heads/main"),
                lib.join(".git/refs/heads/main"),
            );
        }),
        ("logs", &|lib, other| {
            fs::remove_dir_all(lib.join(".git/logs")).unwrap();
            symlink(other.join(".git/logs"), lib.join(".git/logs"));
        }),
        ("logs/HEAD", &|lib, other| {
            fs::remove_file(lib.join(".git/logs/HEAD")).unwrap();
            fs::hard_link(other.join(".git/logs/HEAD"), lib.join(".git/logs/HEAD")).unwrap();
        }),
        ("logs/refs/heads/main", &|lib, other| {
            fs::remove_file(lib.join(".git/logs/refs/heads/main")).unwrap();
            fs::hard_link(
                other.join(".git/logs/refs/heads/main"),
                lib.join(".git/logs/refs/heads/main"),
            )
            .unwrap();
        }),
    ];
    for (what, make) in cases {
        let t = tempfile::tempdir().unwrap();
        let (other, lib) = victim(t.path());
        let mine = repo_at(&lib);
        write(&lib.join("hello.md"), "# Hello\n");
        commit_all(&mine, "first");
        // (libgit2's own commits keep no logs: git's do, as a terminal's)
        for g in [&lib, &other] {
            fs::create_dir_all(g.join(".git/logs/refs/heads")).unwrap();
            write(&g.join(".git/logs/HEAD"), "x\n");
            write(&g.join(".git/logs/refs/heads/main"), "x\n");
        }
        write(&lib.join("hello.md"), "# Hello\nmore\n");
        make(&lib, &other);
        refused_and_untouched(&lib, &other, &|w| {
            w.contains("has a link where a commit writes") && w.contains(&format!("({what}"))
        });
    }
}

/// L, once found: a link made after the library was opened is seen
/// before the commit writes (`writable`), and nothing is written.
#[test]
fn a_link_made_after_opening_stops_the_commit() {
    let t = tempfile::tempdir().unwrap();
    let (other, lib) = victim(t.path());
    let mine = repo_at(&lib);
    write(&lib.join("hello.md"), "# Hello\n");
    commit_all(&mine, "first");
    write(&lib.join("hello.md"), "# Hello\nmore\n");
    let r = found(&lib);
    fs::remove_dir_all(lib.join(".git/refs/heads")).unwrap();
    crate::test_system::symlink(other.join(".git/refs/heads"), lib.join(".git/refs/heads"));
    let before = snapshot(&other.join(".git"));
    let why = r.commit(&paths(&["hello.md"]), "notes").unwrap_err();
    assert!(why.contains("(refs/heads)"), "{why}");
    assert_eq!(snapshot(&other.join(".git")), before);
}

/// Objects borrowed for reading
/// (`objects/info/alternates`, as `git clone --shared` leaves) are
/// allowed: the commit's parent is found in the borrowed store, the new
/// objects and the branch are written in the library's own, and the
/// store lent is as it was.
#[test]
fn a_shared_clone_commits_in_its_own() {
    let t = tempfile::tempdir().unwrap();
    let (other, lib) = victim(t.path());
    let Some((ok, out)) = git(
        t.path(),
        &[
            "clone",
            "-q",
            "--shared",
            other.to_str().unwrap(),
            lib.to_str().unwrap(),
        ],
    ) else {
        return;
    };
    assert!(ok, "{out}");
    for (k, v) in [
        ("user.name", "Made Up"),
        ("user.email", "made-up@example.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        git(&lib, &["config", k, v]).unwrap();
    }
    write(&lib.join("profile"), "export PATH=more\n");
    let before = snapshot(&other.join(".git"));
    found(&lib).commit(&paths(&["profile"]), "mine").unwrap();
    assert_eq!(snapshot(&other.join(".git")), before);
    assert_eq!(
        head_text(&Repository::open(&lib).unwrap(), "profile").as_deref(),
        Some("export PATH=more\n")
    );
    assert_eq!(git_says(&lib).unwrap_or_default(), "");
}

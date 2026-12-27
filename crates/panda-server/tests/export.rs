//! `panda export-git`: the history, made by a real server (opened, saved,
//! changed outside, merged, restored, removed and renamed by a page,
//! removed by another program, names and bytes of every awkward kind), exported while that server runs, the same at every run,
//! and, where `git` is on the PATH, imported into a repository whose every
//! commit holds its version's bytes exactly. The export changes nothing,
//! is consistent while the server writes, and streams a large history in
//! bounded memory.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use common::*;
use panda_core::history::History;
use serde_json::{Value, json};

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// A version as the database holds it.
#[derive(Clone, Debug, PartialEq)]
struct Version {
    n: i64,
    path: String,
    parent_path: Option<String>,
    time: i64,
    origin: String,
    bytes: Vec<u8>,
}

fn database(data: &Path, library: &Path) -> PathBuf {
    let id = panda_core::settings::peek(&panda_core::paths::real(library).unwrap()).id;
    data.join(id).join("history.sqlite")
}

/// The versions the export writes: all but those Git refuses.
fn exported(db: &Path) -> Vec<Version> {
    let mut all = versions(db);
    all.retain(|v| !panda_core::git_export::git_refuses(&v.path));
    all
}

fn versions(db: &Path) -> Vec<Version> {
    let h = History::open_read_only(db).unwrap();
    let mut out = Vec::new();
    h.each_version(|v| -> Result<(), panda_core::history::Error> {
        out.push(Version {
            n: v.n,
            path: v.path.to_string(),
            parent_path: v.parent_path.map(str::to_string),
            time: v.time,
            origin: v.origin.to_string(),
            bytes: v.bytes.to_vec(),
        });
        Ok(())
    })
    .unwrap();
    out
}

/// `panda export-git LIBRARY --data DATA ARGS...`.
fn export(library: &Path, data: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_panda"))
        .arg("export-git")
        .arg(library)
        .arg("--data")
        .arg(data)
        .args(args)
        .output()
        .unwrap()
}

fn stream(library: &Path, data: &Path) -> Vec<u8> {
    let out = export(library, data, &[]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

async fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ok() {
        assert!(start.elapsed() < PATIENCE, "never: {what}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Opens `path`, appends `word`, closes it (the server saves when the last
/// page leaves), and waits until the file holds the edit.
async fn append_and_save(s: &Server, c: &mut Client, path: &str, word: &str) {
    let open = c.request(json!({"t": "open", "path": path})).await;
    assert_eq!(open["t"], "ok", "{path}: {open}");
    let len = utf16_len(open["text"].as_str().unwrap());
    let before = std::fs::read(s.file(path)).unwrap();
    let a = c
        .request(
            json!({"t": "push", "path": path, "version": open["version"],
            "updates": [{"client": "c", "changes": insert(len, len, word)}]}),
        )
        .await;
    assert_eq!(a["accepted"], true, "{a}");
    c.request(json!({"t": "close", "path": path})).await;
    let file = s.file(path);
    wait_until(&format!("{path} saved"), || {
        std::fs::read(&file).is_ok_and(|b| b != before)
    })
    .await;
}

fn origins_of(c: &Value) -> Vec<String> {
    c["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["origin"].as_str().unwrap().to_string())
        .collect()
}

/// A name in a folder with an accent.
const TAB: &str = match cfg!(windows) {
    true => "caf\u{e9}/\u{1f600} it's.md",
    false => "caf\u{e9}/\u{1f600} tab\there.md",
};

/// Names that the stream must quote, and bytes that must pass exactly. (A
/// name decomposed, NFD, as an older Mac wrote it: the history and the
/// stream keep the name as the disk lists it.) Windows takes some of them
/// for no name.
const AWKWARD: &[(&str, &[u8])] = &[
    ("with space.md", b"one\r\ntwo\r\n"),
    #[cfg(unix)]
    ("say \"hi\".md", b"\xef\xbb\xbfbom and no final break"),
    #[cfg(unix)]
    ("line\nbreak.md", b"lone\rreturns\r"),
    (TAB, "é ü\n".as_bytes()),
    ("nai\u{308}ve.md", b"decomposed\n"),
    ("plain.md", b""),
];

/// A history made through the server: every origin, a removal, a file
/// that is no longer UTF-8. The server runs on; its address is returned
/// with it. (A minute's pause: an edit is saved only when its page
/// leaves, so that a change from outside meets unsaved edits when the
/// test wants it to.)
async fn a_real_history() -> Server {
    let s = start_with(Duration::from_secs(60), None).await;
    for (name, bytes) in AWKWARD {
        let file = s.file(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
    std::fs::write(s.file("m.md"), "one\ntwo\nthree\nfour\n").unwrap();
    let mut c = Client::connect(&s).await;
    // opened and saved, each awkward name
    for (name, _) in AWKWARD {
        append_and_save(&s, &mut c, name, "+").await;
    }
    // saved twice, then changed outside with no unsaved edits
    append_and_save(&s, &mut c, "a.md", "x").await;
    append_and_save(&s, &mut c, "a.md", "y").await;
    c.request(json!({"t": "open", "path": "a.md"})).await;
    std::fs::write(s.file("a.md"), b"# Title\r\n\r\nFrom outside.\r\n").unwrap();
    c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
        .await;
    // restored to the version first opened
    let v = c.request(json!({"t": "versions", "path": "a.md"})).await;
    let first = v["versions"].as_array().unwrap().last().unwrap()["n"].clone();
    let r = c
        .request(json!({"t": "restore", "path": "a.md", "n": first}))
        .await;
    assert_eq!(r["t"], "ok", "{r}");
    c.request(json!({"t": "close", "path": "a.md"})).await;
    let a = s.file("a.md");
    wait_until("a.md restored", || {
        std::fs::read(&a).unwrap() == b"# Title\n\nSome text.\n"
    })
    .await;
    // merged: an unsaved edit meets a change from outside
    c.request(json!({"t": "open", "path": "m.md"})).await;
    c.request(json!({"t": "push", "path": "m.md", "version": 0,
        "updates": [{"client": "c", "changes": [[3, "ONE"], 16]}]}))
        .await;
    std::fs::write(s.file("m.md"), "one\ntwo\nthree\nFOUR\n").unwrap();
    c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
        .await;
    c.request(json!({"t": "close", "path": "m.md"})).await;
    let m = s.file("m.md");
    wait_until("m.md merged", || {
        std::fs::read(&m).unwrap() == b"ONE\ntwo\nthree\nFOUR\n"
    })
    .await;
    // no longer UTF-8: recorded, and kept beside the document
    c.request(json!({"t": "open", "path": "crlf.md"})).await;
    std::fs::write(s.file("crlf.md"), b"caf\xe9\r\n").unwrap();
    c.wait(|m| m["t"] == "conflict").await;
    c.request(json!({"t": "close", "path": "crlf.md"})).await;
    // in a folder named .git, which Git refuses: the export leaves it out.
    // (A page can no longer open a hidden path,
    // nor through a link; a history made before can hold
    // one, so it is written into the database here, beside the server.)
    {
        let mut h = History::open(&database(s.data.path(), s.library.path())).unwrap();
        let origin = panda_core::history::Origin::Opened;
        h.record(".git/notes.md", b"a link opened it\n", origin)
            .unwrap();
        let origin = panda_core::history::Origin::Saved;
        h.record(".git/notes.md", b"a link opened it\n!", origin)
            .unwrap();
    }
    // removed by something else: the history records no removal
    append_and_save(&s, &mut c, "sub/b.md", "z").await;
    c.request(json!({"t": "open", "path": "sub/b.md"})).await;
    std::fs::remove_file(s.file("sub/b.md")).unwrap();
    c.wait(|m| m["t"] == "removed").await;
    // renamed and removed by a page: a rename of a note with a history,
    // of a folder with a note in it, a removal of a note with a history
    // and of one Panda never opened (its bytes are a version, its
    // commit deletes a path the branch never had)
    for (r, want) in [
        (
            json!({"t": "rename", "from": "m.md", "to": "moved/m2.md"}),
            "path",
        ),
        (
            json!({"t": "rename", "from": "caf\u{e9}", "to": "Caf\u{e9}"}),
            "path",
        ),
        (json!({"t": "remove", "path": "plain.md"}), "trash"),
        (json!({"t": "remove", "path": "img.svg"}), "trash"),
    ] {
        let a = c.request(r.clone()).await;
        assert!(a.get(want).is_some(), "{r}: {a}");
    }
    std::fs::write(s.file("untouched.md"), "never opened\n").unwrap();
    let a = c
        .request(json!({"t": "remove", "path": "untouched.md"}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    let all: Vec<_> = ["a.md", "moved/m2.md", "crlf.md", "sub/b.md", "untouched.md"]
        .into_iter()
        .chain(AWKWARD.iter().map(|(n, _)| *n))
        .collect();
    let mut seen = Vec::new();
    for path in all {
        let v = c.request(json!({"t": "versions", "path": path})).await;
        seen.extend(origins_of(&v));
    }
    for origin in [
        "opened", "saved", "disk", "merged", "restored", "removed", "renamed",
    ] {
        assert!(seen.iter().any(|o| o == origin), "{origin}: {seen:?}");
    }
    s
}

#[tokio::test(flavor = "multi_thread")]
async fn a_real_history_exports_the_same_at_every_run_while_the_server_runs() {
    let s = a_real_history().await;
    let db = database(s.data.path(), s.library.path());
    let all = exported(&db);
    assert_eq!(
        versions(&db).len(),
        all.len() + 2,
        "the .git file's two versions"
    );
    let first = stream(s.library.path(), s.data.path());
    let second = stream(s.library.path(), s.data.path());
    assert_eq!(first, second, "two runs differ");
    // one commit a version, in order, ending with `done`
    let text = String::from_utf8_lossy(&first);
    let marks: Vec<i64> = text
        .lines()
        .filter_map(|l| l.strip_prefix("mark :"))
        .map(|n| n.parse().unwrap())
        .collect();
    assert_eq!(marks, all.iter().map(|v| v.n).collect::<Vec<_>>());
    assert!(first.starts_with(b"feature done\n") && first.ends_with(b"\n\ndone\n"));
    // to a file, the same bytes; and another identity
    let out = s.data.path().join("stream");
    let o = export(
        s.library.path(),
        s.data.path(),
        &["-o", out.to_str().unwrap()],
    );
    assert!(o.status.success());
    assert!(o.stdout.is_empty());
    assert_eq!(std::fs::read(&out).unwrap(), first);
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert!(
        stderr.contains(&format!("exported {} versions", all.len()))
            && stderr.contains("2 versions were left out"),
        "{stderr}"
    );
    let o = export(
        s.library.path(),
        s.data.path(),
        &["--author", "Ann Example <ann@example.org>"],
    );
    assert!(String::from_utf8_lossy(&o.stdout).contains("author Ann Example <ann@example.org> "));
    let o = export(s.library.path(), s.data.path(), &["--author", "nobody"]);
    assert_eq!(o.status.code(), Some(2));
}

/// `git`, with no configuration of the machine's or the user's.
fn git(dir: &Path, args: &[&str]) -> Output {
    git_with(dir, args, None)
}

fn git_with(dir: &Path, args: &[&str], stdin: Option<&Path>) -> Output {
    let mut cmd = Command::new("git");
    // (macOS's Git composes the names given on its command line, NFC, by
    // default: the decomposed name would not be found)
    cmd.current_dir(dir)
        .args(["-c", "core.precomposeunicode=false"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("HOME", dir)
        .env("LC_ALL", "C");
    if let Some(file) = stdin {
        cmd.stdin(std::fs::File::open(file).unwrap());
    } else {
        cmd.stdin(Stdio::null());
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

fn have_git() -> bool {
    let found = Command::new("git")
        .arg("--version")
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !found {
        eprintln!("SKIPPED: no `git` on the PATH, so the stream is not imported");
    }
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn imported_by_git_every_commit_is_its_version_exactly() {
    if !have_git() {
        return;
    }
    let s = a_real_history().await;
    let db = database(s.data.path(), s.library.path());
    let all = exported(&db);
    assert_eq!(
        versions(&db).len(),
        all.len() + 2,
        "the .git file's two versions"
    );
    let work = tempfile::tempdir().unwrap();
    let file = work.path().join("stream");
    std::fs::write(&file, stream(s.library.path(), s.data.path())).unwrap();
    let repo = work.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    git(&repo, &["init", "--quiet"]);
    // as DESIGN.md's command imports it: `git init` on a file system that
    // ignores case (macOS's) sets `core.ignorecase`, with which fast-import
    // puts `M Café/...` into the tree's `café/` it was renaming from
    git_with(
        &repo,
        &[
            "-c",
            "core.ignorecase=false",
            "fast-import",
            "--quiet",
            "--export-marks=../marks",
        ],
        Some(&file),
    );
    let marks: BTreeMap<i64, String> = std::fs::read_to_string(work.path().join("marks"))
        .unwrap()
        .lines()
        .map(|l| {
            let (m, sha) = l.split_once(' ').unwrap();
            (m[1..].parse().unwrap(), sha.to_string())
        })
        .collect();
    assert_eq!(marks.len(), all.len());
    // the branch is the versions in order, one commit each
    let list = git(&repo, &["rev-list", "--reverse", "main"]);
    let commits: Vec<String> = String::from_utf8(list.stdout)
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect();
    assert_eq!(commits, marks.values().cloned().collect::<Vec<_>>());
    // what each commit leaves, version after version: the last tree
    let mut tree: BTreeMap<&str, &[u8]> = BTreeMap::new();
    for v in &all {
        let sha = &marks[&v.n];
        // the files it changes, in Git's order
        let mut want: Vec<&str> = vec![];
        match v.origin.as_str() {
            "removed" => {
                // a path the branch never had: an empty commit
                if tree.remove(v.path.as_str()).is_some() {
                    want.push(&v.path);
                }
                let at = Command::new("git")
                    .current_dir(&repo)
                    .args(["cat-file", "-e", &format!("{sha}:{}", v.path)])
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .stderr(Stdio::null())
                    .status()
                    .unwrap();
                assert!(
                    !at.success(),
                    "{:?} is still there after its removal",
                    v.path
                );
            }
            origin => {
                if origin == "renamed"
                    && let Some(old) = v.parent_path.as_deref()
                    && old != v.path
                {
                    tree.remove(old);
                    want.push(old);
                }
                tree.insert(&v.path, &v.bytes);
                want.push(&v.path);
                // its bytes, exactly
                let blob = git(&repo, &["cat-file", "blob", &format!("{sha}:{}", v.path)]);
                assert_eq!(blob.stdout, v.bytes, "version {} of {:?}", v.n, v.path);
            }
        }
        want.sort();
        let want: Vec<u8> = want
            .iter()
            .flat_map(|p| format!("{p}\0").into_bytes())
            .collect();
        let changed = git(
            &repo,
            &[
                "diff-tree",
                "--root",
                "--no-commit-id",
                "-r",
                "-z",
                "--name-only",
                sha,
            ],
        );
        assert_eq!(
            String::from_utf8_lossy(&changed.stdout),
            String::from_utf8_lossy(&want),
            "version {} ({})",
            v.n,
            v.origin
        );
        // its time, in seconds, as author and committer
        let times = git(&repo, &["show", "-s", "--format=%at %ct%n%B", sha]);
        let times = String::from_utf8(times.stdout).unwrap();
        let secs = v.time / 1000;
        assert!(times.starts_with(&format!("{secs} {secs}\n")), "{times}");
        assert!(times.contains(&format!("origin {};", v.origin)), "{times}");
    }
    // the final tree: the library's Markdown as the history knows it (a
    // file removed by another program too: the history records only
    // Panda's removals)
    let newest = tree;
    assert!(
        newest.contains_key("moved/m2.md")
            && newest.contains_key(TAB.replacen('c', "C", 1).as_str())
    );
    for gone in ["m.md", "plain.md", "untouched.md", TAB] {
        assert!(!newest.contains_key(gone), "{gone}");
    }
    let listed = git(&repo, &["ls-tree", "-r", "-z", "--name-only", "main"]);
    let mut names: Vec<String> = String::from_utf8(listed.stdout)
        .unwrap()
        .split('\0')
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect();
    names.sort();
    assert_eq!(
        names,
        newest.keys().map(|k| k.to_string()).collect::<Vec<_>>()
    );
    assert!(newest.contains_key("sub/b.md"));
    git(&repo, &["checkout", "--quiet", "main"]);
    for (path, bytes) in &newest {
        assert_eq!(std::fs::read(repo.join(path)).unwrap(), *bytes, "{path:?}");
    }
    let fsck = git(&repo, &["fsck", "--full", "--strict"]);
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&fsck.stdout),
        String::from_utf8_lossy(&fsck.stderr)
    );
    assert!(said.trim().is_empty(), "{said}");
}

/// Every file under `dir`, with its size and the SHA-256 of its bytes.
fn contents(dir: &Path) -> Vec<(PathBuf, usize, [u8; 32])> {
    files_under(dir)
        .into_iter()
        .map(|f| {
            let bytes = std::fs::read(dir.join(&f)).unwrap();
            (f, bytes.len(), panda_core::history::hash(&bytes))
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_export_changes_neither_the_library_nor_the_data_folder() {
    let library = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "a\n").unwrap();
    let data = tempfile::tempdir().unwrap();
    let (mut child, addr) = spawn_server(library.path(), data.path(), 0);
    let mut c = Client::connect_to(addr).await;
    let open = c.request(json!({"t": "open", "path": "a.md"})).await;
    c.request(
        json!({"t": "push", "path": "a.md", "version": open["version"],
        "updates": [{"client": "c", "changes": insert(2, 2, "b")}]}),
    )
    .await;
    c.saved_after(open["version"].as_u64().unwrap()).await;
    // killed: its last commits are in the WAL file, which the export
    // reads without checkpointing it
    child.kill();
    let wal = database(data.path(), library.path()).with_extension("sqlite-wal");
    assert!(wal.is_file());
    let (library_before, data_before) = (contents(library.path()), contents(data.path()));
    let all = versions(&database(data.path(), library.path()));
    assert_eq!(all.len(), 2);
    let s = stream(library.path(), data.path());
    assert!(String::from_utf8_lossy(&s).contains("Saved a.md"));
    assert_eq!(contents(library.path()), library_before);
    // The database and its WAL are as they were. The `-shm` file is
    // SQLite's index of the WAL in shared memory, which every reader
    // writes (its read marks; after a crash the index, rebuilt from the
    // WAL): a cache, not the database, so only its name and size are
    // compared.
    let shm_as_name = |files: Vec<(PathBuf, usize, [u8; 32])>| -> Vec<_> {
        files
            .into_iter()
            .map(|(f, len, hash)| {
                let shm = f.to_string_lossy().ends_with("-shm");
                (f, len, if shm { [0; 32] } else { hash })
            })
            .collect()
    };
    assert_eq!(shm_as_name(contents(data.path())), shm_as_name(data_before));
}

#[test]
fn a_library_with_no_history_is_refused_and_nothing_is_made() {
    let top = tempfile::tempdir().unwrap();
    let library = top.path().join("library");
    std::fs::create_dir(&library).unwrap();
    std::fs::write(library.join("a.md"), "a\n").unwrap();
    let data = top.path().join("data");
    let o = export(&library, &data, &[]);
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("no history of"), "{err}");
    assert!(o.stdout.is_empty());
    // no settings file made in the library, no data folder made
    assert_eq!(files_under(&library), [PathBuf::from("a.md")]);
    assert!(!data.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn while_the_server_writes_each_export_is_one_consistent_state() {
    let s = start().await;
    let addr = s.addr;
    // a page typing and saving all along
    let typing = tokio::spawn(async move {
        let mut c = Client::connect_to(addr).await;
        let open = c.request(json!({"t": "open", "path": "a.md"})).await;
        let start = utf16_len(open["text"].as_str().unwrap());
        for v in 0..150u64 {
            // (one character typed each time)
            let len = start + v as usize;
            let a = c
                .request(json!({"t": "push", "path": "a.md", "version": v,
                    "updates": [{"client": "c", "changes": insert(len, len, "k")}]}))
                .await;
            assert_eq!(a["accepted"], true);
            if v % 3 == 0 {
                c.wait(|m| m["t"] == "saved" && m["version"] == v + 1).await;
            }
        }
    });
    let mut streams = Vec::new();
    while !typing.is_finished() {
        let (library, data) = (s.library.path().to_path_buf(), s.data.path().to_path_buf());
        streams.push(
            tokio::task::spawn_blocking(move || stream(&library, &data))
                .await
                .unwrap(),
        );
    }
    typing.await.unwrap();
    let last = stream(s.library.path(), s.data.path());
    assert!(streams.len() >= 2, "{}", streams.len());
    // each is the start of the last, whole commits only, then `done`:
    // the state of the database at one moment
    for st in &streams {
        let body = st.strip_suffix(b"done\n").unwrap();
        assert!(
            last.starts_with(body),
            "an export is not a prefix of the last"
        );
        assert!(body.ends_with(b"\n\n") || body == b"feature done\n");
        let rest = &last[body.len()..];
        assert!(rest.starts_with(b"commit ") || rest == b"done\n");
    }
}

/// The memory a process has asked for and uses now, in KiB, from Linux's
/// `/proc` (none elsewhere, or once the process is gone). Not the pages of
/// the program's own file, which are more the larger the program is,
/// whatever it does.
fn own_kib(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status
        .lines()
        .find_map(|l| l.strip_prefix("RssAnon:"))
        .and_then(|v| v.trim().trim_end_matches("kB").trim().parse().ok())
}

#[test]
fn a_few_thousand_versions_stream_in_bounded_memory() {
    const FILES: usize = 30;
    const VERSIONS: usize = 3000;
    let top = tempfile::tempdir().unwrap();
    let library = top.path().join("library");
    std::fs::create_dir_all(library.join(".panda")).unwrap();
    std::fs::write(library.join(".panda/library.toml"), "id = \"big\"\n").unwrap();
    let data = top.path().join("data");
    std::fs::create_dir_all(data.join("big")).unwrap();
    // documents growing from 10 KB to about 40 KB, saved in turn
    let made = Instant::now();
    let mut h = History::open(&data.join("big/history.sqlite")).unwrap();
    let mut texts: Vec<String> = (0..FILES)
        .map(|f| {
            format!(
                "# Note {f}\n\n{}",
                "Some words of a paragraph. ".repeat(1100)
            )
        })
        .collect();
    for i in 0..VERSIONS {
        let f = i % FILES;
        texts[f].push_str(&format!(
            "\nLine {i}, written in a later save. {}\n",
            "x".repeat(30)
        ));
        h.record(
            &format!("notes/{f}.md"),
            texts[f].as_bytes(),
            panda_core::history::Origin::Saved,
        )
        .unwrap();
    }
    drop(h);
    let made = made.elapsed();
    let out = top.path().join("stream");
    let start = Instant::now();
    let mut child = Command::new(env!("CARGO_BIN_EXE_panda"))
        .arg("export-git")
        .arg(&library)
        .arg("--data")
        .arg(&data)
        .arg("-o")
        .arg(&out)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut peak = None;
    while child.try_wait().unwrap().is_none() {
        peak = peak.max(own_kib(child.id()));
        std::thread::sleep(Duration::from_millis(2));
    }
    let took = start.elapsed();
    assert!(child.wait().unwrap().success());
    let size = std::fs::metadata(&out).unwrap().len();
    eprintln!(
        "{VERSIONS} versions of {FILES} files (made in {made:.1?}): exported in {took:.2?}, \
         a stream of {:.1} MB, its own memory at most {}",
        size as f64 / 1e6,
        peak.map_or("not measured here".to_string(), |k| format!(
            "{:.1} MB",
            k as f64 / 1024.0
        ))
    );
    // every version's whole bytes are in the stream...
    assert!(size > 90_000_000, "{size}");
    // ...but only one at a time in memory
    if let Some(k) = peak {
        // (6 MB with glibc, 15 to 18 on musl)
        assert!(k < 32 * 1024, "{k} KiB");
    }
    assert!(
        cfg!(all(target_os = "macos", target_arch = "x86_64")) || took < Duration::from_secs(60),
        "{took:?}"
    );
}

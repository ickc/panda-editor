//! The sync (`sync.rs`, `ssh.rs`) against local bare repositories,
//! through a stand-in `ssh` that each test writes (a small bash program
//! that runs `git-upload-pack` or `git-receive-pack` on the local bare
//! repository, or plays a failure). Needs `git` and `bash`, as the other
//! git tests that ask git itself.

use super::ssh::{Connect, Ended, Limits, Ssh};
use super::sync::{Failed, SyncError, SyncStep, Synced};
use super::*;
use crate::test_system::{environment, killed_here, posix, script as script_at};
use git2::{ObjectType, Oid};
use std::collections::BTreeMap;
use std::process::Command;
use std::time::Duration;

/// `git` in `dir`, without the person's own configuration.
fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_DATE", "2026-12-07T10:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-12-07T10:00:00Z")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn write(path: &Path, text: &str) {
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).unwrap();
    }
    fs::write(path, text).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// The stand-in's modes.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Mode {
    /// Runs the command on the local repository.
    Ok,
    /// As batch mode does with a key whose passphrase is in no agent.
    Passphrase,
    /// An unknown host key.
    HostKey,
    /// The host's name not found.
    Offline,
    /// Answers nothing, for good.
    Silent,
    /// A banner of control characters, then works.
    Banner,
    /// The refs, then progress messages for good.
    Endless,
    /// The refs, then progress messages, slowly.
    Trickle,
    /// The remote refuses: not a repository.
    Refuse,
}

/// The stand-in's body for `mode` (the remote's command in `$last`).
fn body(mode: Mode) -> &'static str {
    match mode {
        Mode::Ok => "exec sh -c \"$last\"",
        Mode::Passphrase => "echo 'git@test: Permission denied (publickey).' >&2; exit 255",
        Mode::HostKey => {
            "printf 'No ED25519 host key is known for test and you have requested strict checking.\\r\\nHost key verification failed.\\r\\n' >&2; exit 255"
        }
        Mode::Offline => {
            "echo 'ssh: Could not resolve hostname test: Name or service not known' >&2; exit 255"
        }
        Mode::Silent => "exec sleep 600",
        Mode::Banner => {
            "printf '\\033[2J\\033[31mWELCOME\\a\\033]0;owned\\a\\r\\n\\xe2\\x80\\xaeevil\\n' >&2; exec sh -c \"$last\""
        }
        Mode::Endless => {
            "eval \"set -- $last\"; git upload-pack --advertise-refs \"$2\"; printf '0008NAK\\n'; while :; do printf '0019\\002Counting objects...\\n'; done"
        }
        Mode::Trickle => {
            "eval \"set -- $last\"; git upload-pack --advertise-refs \"$2\"; printf '0008NAK\\n'; while :; do printf '0006\\002.'; sleep 0.5; done"
        }
        Mode::Refuse => "echo \"fatal: '/x' does not appear to be a git repository\" >&2; exit 128",
    }
}

/// The stand-in's environment.
fn test_env() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut env = environment();
    env.push(("GIT_CONFIG_NOSYSTEM".into(), "1".into()));
    env.push(("GIT_CONFIG_GLOBAL".into(), "/dev/null".into()));
    env
}

pub(crate) fn stand_in(dir: &Path, mode: Mode) -> Ssh {
    let bin = dir.join(format!("bin-{mode:?}"));
    fs::create_dir_all(&bin).unwrap();
    let log = dir.join("ssh.log");
    let body = body(mode);
    let script = format!(
        "#!/bin/bash\nprintf '%s\\n' \"$*\" >> '{}'\nfor a; do last=$a; done\n{body}\n",
        posix(&log)
    );
    Ssh {
        program: script_at(&bin.join("ssh"), &script),
        env: test_env(),
    }
}

/// A remote (a bare repository) and the people syncing with it.
pub(crate) struct World {
    pub root: PathBuf,
    pub bare: PathBuf,
    pub limits: Limits,
    /// Panda's own SSH and the tests' SSH server (`None`: the system's
    /// `ssh`, a stand-in).
    #[cfg(feature = "own-ssh")]
    pub own: Option<OwnSide>,
    // (last: the folder removed after the server ended)
    _dir: tempfile::TempDir,
}

/// Panda's own SSH, its key and known hosts in `root/data/ssh`, and the
/// tests' SSH server serving `root`.
#[cfg(feature = "own-ssh")]
pub(crate) struct OwnSide {
    pub sshd: super::test_sshd::Sshd,
    pub own: std::sync::Arc<super::own::Own>,
}

#[cfg(feature = "own-ssh")]
impl OwnSide {
    pub fn new(root: &Path) -> OwnSide {
        let folder = root.join("data").join(super::own::FOLDER);
        let store = std::sync::Arc::new(super::key::FileStore::new(&folder));
        let own = std::sync::Arc::new(super::own::Own::new(store, &folder, "panda".into()));
        let public = own.key().public().unwrap();
        let sshd = super::test_sshd::Sshd::start(root, vec![public], &root.join("ssh.log"));
        own.hosts()
            .add("127.0.0.1", sshd.port, &sshd.host_key())
            .unwrap();
        OwnSide { sshd, own }
    }
}

thread_local! {
    /// The transport this test's worlds sync by ([`both!`]).
    static OWN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A test run twice, through each transport: `name::system` (the system's
/// `ssh`, a stand-in) and `name::own` (Panda's own SSH and the tests' SSH
/// server).
macro_rules! both {
    ($(#[$m:meta])* fn $name:ident() $body:block) => {
        mod $name {
            #[allow(unused_imports)]
            use super::*;
            fn run() $body
            $(#[$m])*
            #[test]
            fn system() {
                run()
            }
            $(#[$m])*
            #[cfg(feature = "own-ssh")]
            #[test]
            fn own() {
                OWN.with(|o| o.set(true));
                run()
            }
        }
    };
}

/// The bounds where a server's silence is what is tested.
const QUICK: Limits = Limits {
    idle: Duration::from_secs(2),
    grace: Duration::from_secs(3),
    rate: 1,
    bytes: 64 << 20,
    connect: Duration::from_secs(2),
};

/// The bounds of every other sync: Panda's own on silence, since the disks
/// of GitHub's Windows machines take up to 6 s over a flush of git's.
const ORDINARY: Limits = Limits {
    idle: sync::IDLE,
    grace: sync::GRACE,
    ..QUICK
};

impl World {
    /// A remote with one commit (`README.md`), or none.
    pub fn new(seeded: bool) -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::paths::real(dir.path()).unwrap();
        let bare = root.join("remote.git");
        git(
            &root,
            &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
        );
        // (git's maintenance, started in the background by a push, may pack
        // its objects while a clone copies them)
        git(&bare, &["config", "maintenance.auto", "false"]);
        if seeded {
            let seed = root.join("seed");
            git(&root, &["init", "-q", "-b", "main", seed.to_str().unwrap()]);
            ident(&seed, "Seed");
            write(&seed.join("README.md"), "# Notes\n");
            git(&seed, &["add", "-A"]);
            git(&seed, &["commit", "-q", "-m", "first"]);
            git(&seed, &["push", "-q", bare.to_str().unwrap(), "main"]);
        }
        World {
            #[cfg(feature = "own-ssh")]
            own: OWN.with(|o| o.get()).then(|| OwnSide::new(&root)),
            root,
            bare,
            limits: ORDINARY,
            _dir: dir,
        }
    }

    /// How a sync connects, the stand-in or the server playing `mode`.
    pub fn connect(&self, mode: Mode) -> Connect {
        #[cfg(feature = "own-ssh")]
        if let Some(o) = &self.own {
            use super::test_sshd::Serve;
            o.sshd.serve(match mode {
                Mode::Ok => Serve::Git,
                Mode::Passphrase => Serve::RefuseAuth,
                Mode::HostKey => {
                    let name = super::hosts::name("127.0.0.1", o.sshd.port);
                    let _ = o.own.hosts().forget(&name);
                    Serve::Git
                }
                Mode::Offline => panic!("the stand-in's only"),
                Mode::Silent => Serve::Script("exec sleep 600".into()),
                m => Serve::Script(body(m).into()),
            });
            return Connect::Own(o.own.clone());
        }
        Connect::System(stand_in(&self.root, mode))
    }

    /// A person's clone, its remote's address the ssh form Panda takes.
    pub fn person(&self, name: &str) -> PathBuf {
        let dir = self.root.join(name);
        git(
            &self.root,
            &[
                "clone",
                "-q",
                self.bare.to_str().unwrap(),
                dir.to_str().unwrap(),
            ],
        );
        ident(&dir, name);
        // (an empty remote: the branch named, its upstream set)
        git(&dir, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        git(&dir, &["config", "branch.main.remote", "origin"]);
        git(&dir, &["config", "branch.main.merge", "refs/heads/main"]);
        git(&dir, &["config", "remote.origin.url", &self.url()]);
        dir
    }

    pub fn url(&self) -> String {
        #[cfg(feature = "own-ssh")]
        if let Some(o) = &self.own {
            return format!("ssh://127.0.0.1:{}{}", o.sshd.port, posix(&self.bare));
        }
        format!("ssh://test{}", posix(&self.bare))
    }

    pub fn sync(&self, who: &Path) -> std::result::Result<Synced, SyncError> {
        self.sync_by(who, Mode::Ok, &mut |_| false)
    }

    pub fn sync_by(
        &self,
        who: &Path,
        mode: Mode,
        kill: &mut dyn FnMut(SyncStep) -> bool,
    ) -> std::result::Result<Synced, SyncError> {
        let repo = found(who);
        repo.sync_with(
            &self.connect(mode),
            &journal(who),
            self.limits,
            &Fallback::default(),
            name_of(who),
            "2026-12-07 10-00",
            None,
            None,
            kill,
        )
    }

    /// Changes made and committed in a person's clone by git.
    pub fn commit(&self, who: &Path, files: &[(&str, Option<&str>)], message: &str) {
        for (p, text) in files {
            match text {
                Some(t) => write(&who.join(p), t),
                None => {
                    let _ = fs::remove_file(who.join(p));
                }
            }
        }
        git(who, &["add", "-A"]);
        git(who, &["commit", "-q", "--allow-empty", "-m", message]);
    }

    pub fn remote_head(&self) -> Option<String> {
        git2::Repository::open(&self.bare)
            .unwrap()
            .refname_to_id("refs/heads/main")
            .ok()
            .map(|o| o.to_string())
    }
}

fn name_of(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("x")
}

fn ident(dir: &Path, name: &str) {
    git(dir, &["config", "user.name", name]);
    git(
        dir,
        &["config", "user.email", &format!("{name}@example.invalid")],
    );
    git(dir, &["config", "commit.gpgsign", "false"]);
    git(dir, &["config", "core.autocrlf", "false"]);
    // (Git for Windows' own, for a path over 260 letters)
    git(dir, &["config", "core.longpaths", "true"]);
    // git's commit starts its maintenance in the background, which (seen
    // with 2.56) may remove an emptied folder of objects as libgit2 writes
    // one into it: refused, and right the next time
    git(dir, &["config", "maintenance.auto", "false"]);
}

/// Where a person's syncs keep their journal: a folder beside the
/// library (as the server's data folder is), never in it.
fn journal(who: &Path) -> PathBuf {
    let d = who.with_file_name(format!("{}-data", name_of(who)));
    fs::create_dir_all(&d).unwrap();
    d.join("git-sync.json")
}

fn found(root: &Path) -> Repo {
    match find(&crate::paths::real(root).unwrap()) {
        Found::Repository(r) => r,
        Found::None => panic!("no repository at {}", root.display()),
        Found::Refused(why) => panic!("refused: {why}"),
    }
}

/// git's own word: `fsck` clean, and `status` (porcelain).
fn status(dir: &Path) -> String {
    git(dir, &["fsck", "--strict", "--no-dangling"]);
    git(dir, &["status", "--porcelain", "--untracked-files=all"])
}

fn head(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"]).trim().to_string()
}

/// The library's files (not `.git`), by path, with their text.
fn files(dir: &Path) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for e in fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                continue;
            }
            if p.is_dir() {
                walk(base, &p, out);
            } else {
                let rel = p.strip_prefix(base).unwrap().to_string_lossy().into_owned();
                out.insert(rel, fs::read_to_string(&p).unwrap_or_default());
            }
        }
    }
    walk(dir, dir, &mut out);
    out
}

fn no_markers(dir: &Path) {
    for (p, t) in files(dir) {
        for m in ["<<<<<<<", ">>>>>>>", "|||||||"] {
            assert!(!t.contains(m), "{p} has a conflict marker");
        }
    }
}

// --- the transport ---

#[test]
fn a_sync_runs_panda_s_command_line_only() {
    let w = World::new(true);
    let a = w.person("a");
    w.commit(&a, &[("one.md", Some("one\n"))], "one");
    let s = w.sync(&a).unwrap();
    assert_eq!(s.sent, 1);
    assert_eq!(w.remote_head(), Some(head(&a)));
    let log = read(&w.root.join("ssh.log"));
    let bare = posix(&w.bare);
    let fixed = "-o BatchMode=yes -o ForwardAgent=no -o ForwardX11=no -o ClearAllForwardings=yes \
                 -o PermitLocalCommand=no -T -o ConnectTimeout=2 -- test";
    assert_eq!(
        log.lines().collect::<Vec<_>>(),
        [
            format!("{fixed} git-upload-pack '{bare}'"),
            format!("{fixed} git-receive-pack '{bare}'"),
        ]
    );
}

#[test]
fn ssh_s_words_reach_the_person_and_each_failure_has_its_state() {
    let mut w = World::new(true);
    let a = w.person("a");
    let before = head(&a);
    for (mode, kind, words) in [
        (Mode::Passphrase, Failed::Refused, "ssh-add"),
        (
            Mode::Passphrase,
            Failed::Refused,
            "Permission denied (publickey)",
        ),
        (
            Mode::HostKey,
            Failed::Refused,
            "Host key verification failed",
        ),
        (Mode::Offline, Failed::Offline, "offline"),
        (Mode::Silent, Failed::NotAnswering, "test does not answer"),
        (
            Mode::Refuse,
            Failed::Refused,
            "does not appear to be a git repository",
        ),
    ] {
        w.limits = match mode {
            Mode::Silent => QUICK,
            _ => ORDINARY,
        };
        let t = std::time::Instant::now();
        let e = w.sync_by(&a, mode, &mut |_| false).unwrap_err();
        assert_eq!(e.kind, kind, "{mode:?}: {}", e.message);
        assert!(e.message.contains(words), "{mode:?}: {}", e.message);
        assert!(
            cfg!(all(target_os = "macos", target_arch = "x86_64"))
                || t.elapsed() < Duration::from_secs(10),
            "{mode:?} took {:?}",
            t.elapsed()
        );
    }
    assert_eq!(head(&a), before);
    assert_eq!(status(&a), "");
}

both! {
fn a_banner_s_control_characters_never_reach_the_person() {
    let w = World::new(true);
    let a = w.person("a");
    // works, the banner ignored
    w.sync_by(&a, Mode::Banner, &mut |_| false).unwrap();
    // and the words of a failure are cleaned
    let o = ssh::clean(
        "\u{1b}[2J\u{1b}[31mWELCOME\u{7}\u{1b}]0;owned\u{7}\r\n\u{202e}evil",
        400,
    );
    assert!(
        !o.chars().any(|c| c.is_control() || c == '\u{202e}'),
        "{o:?}"
    );
}
}

both! {
fn a_pack_that_never_ends_is_ended_by_its_size_and_one_that_trickles_by_its_rate() {
    let w = World::new(true);
    let a = w.person("a");
    git(
        &w.root.join("seed"),
        &["commit", "-q", "--allow-empty", "-m", "more"],
    );
    git(
        &w.root.join("seed"),
        &["push", "-q", w.bare.to_str().unwrap(), "main"],
    );
    let mut w2 = World {
        limits: Limits {
            bytes: 1 << 20,
            ..ORDINARY
        },
        ..w
    };
    let t = std::time::Instant::now();
    let e = w2.sync_by(&a, Mode::Endless, &mut |_| false).unwrap_err();
    assert!(e.message.contains("more than Panda takes"), "{}", e.message);
    assert!(cfg!(all(target_os = "macos", target_arch = "x86_64")) || t.elapsed() < Duration::from_secs(10));
    w2.limits = Limits {
        rate: 1000,
        grace: Duration::from_secs(2),
        ..ORDINARY
    };
    let e = w2.sync_by(&a, Mode::Trickle, &mut |_| false).unwrap_err();
    assert_eq!(e.kind, Failed::NotAnswering, "{}", e.message);
    assert!(e.message.contains("answers too slowly"), "{}", e.message);
    // nothing believed: the remote-tracking branch did not move
    assert_eq!(status(&a), "");
    let tracking = git(&a, &["rev-parse", "refs/remotes/origin/main"]);
    assert_ne!(tracking.trim(), w2.remote_head().unwrap());
    let _ = Ended::Idle;
}
}

// --- the address and the configuration ---

both! {
fn only_ssh_addresses_of_the_two_forms_are_synced() {
    let w = World::new(true);
    let a = w.person("a");
    let witness = w.root.join("witness");
    for url in [
        w.bare.display().to_string(),
        format!("file://{}", posix(&w.bare)),
        format!("ext::sh -c touch% {}", posix(&witness)),
        "https://github.com/example/notes.git".to_string(),
        "ssh://-oProxyCommand=touch%20x/y".to_string(),
        "-oProxyCommand=touch:x".to_string(),
    ] {
        git(&a, &["config", "remote.origin.url", &url]);
        let e = w.sync(&a).unwrap_err();
        assert!(
            e.message.contains("Panda syncs over ssh only"),
            "{url}: {}",
            e.message
        );
    }
    assert!(!witness.exists());
    assert!(!w.root.join("ssh.log").exists(), "ssh ran");
}
}

both! {
fn a_configuration_that_would_change_what_runs_or_where_is_refused() {
    let w = World::new(true);
    let witness = w.root.join("witness");
    let touch = format!("touch {}", posix(&witness));
    for (k, v, words, i) in [
        ("remote.origin.pushurl", w.url(), "pushurl"),
        ("remote.origin.uploadpack", touch.clone(), "uploadpack"),
        ("remote.origin.receivepack", touch.clone(), "receivepack"),
        ("remote.origin.proxy", "http://proxy:1".to_string(), "proxy"),
        ("core.sshCommand", touch.clone(), "core.sshCommand"),
        ("url.file:///elsewhere.insteadOf", w.url(), "insteadOf"),
        (
            "url.ssh://other/x.pushInsteadOf",
            "ssh://".to_string(),
            "insteadOf",
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (k, v, words))| (k, v, words, i))
    {
        let a = w.person(&format!("c{i}"));
        git(&a, &["config", k, &v]);
        let e = w.sync(&a).unwrap_err();
        assert!(e.message.contains(words), "{k}: {}", e.message);
        assert!(!w.root.join("ssh.log").exists(), "{k}: ssh ran");
    }
    assert!(!witness.exists());
}
}

both! {
fn a_rewriting_that_matches_panda_s_own_url_is_caught_too() {
    // libgit2 applies insteadOf to the remote it is given: a rewriting of
    // Panda's own fixed URL into a local path is seen and refused
    let w = World::new(true);
    let a = w.person("a");
    git(
        &a,
        &[
            "config",
            &format!("url.{}.insteadOf", w.bare.display()),
            ssh::URL,
        ],
    );
    let e = w.sync(&a).unwrap_err();
    assert!(e.message.contains("rewrites"), "{}", e.message);
    assert!(!w.root.join("ssh.log").exists());
}
}

both! {
fn no_upstream_and_a_library_inside_the_repository_are_said() {
    let w = World::new(true);
    let a = w.person("a");
    git(&a, &["config", "--unset", "branch.main.merge"]);
    let e = w.sync(&a).unwrap_err();
    assert!(
        e.message.contains("git push -u origin main"),
        "{}",
        e.message
    );
    git(&a, &["config", "branch.main.merge", "refs/heads/main"]);
    fs::create_dir(a.join("sub")).unwrap();
    let inner = match find(&crate::paths::real(&a.join("sub")).unwrap()) {
        Found::Repository(r) => r,
        _ => panic!(),
    };
    let e = inner
        .sync_with(
            &w.connect(Mode::Ok),
            &journal(&a),
            ORDINARY,
            &Fallback::default(),
            "d",
            "x",
            None,
            None,
            &mut |_| false,
        )
        .unwrap_err();
    assert_eq!(e.message, sync::ABOVE);
}
}

// --- bringing in, and the conflict rule ---

both! {
fn a_first_push_to_an_empty_remote_then_a_fast_forward_elsewhere() {
    let w = World::new(false);
    let a = w.person("a");
    w.commit(
        &a,
        &[("one.md", Some("one\n")), ("sub/two.md", Some("two\n"))],
        "first",
    );
    let s = w.sync(&a).unwrap();
    assert_eq!((s.sent, s.brought), (1, 0));
    let b = w.person("b");
    // (a clone of the remote as it is now has the commit; another fresh
    // library with no commit brings it in)
    let c = w.root.join("c");
    git(&w.root, &["init", "-q", "-b", "main", c.to_str().unwrap()]);
    ident(&c, "c");
    git(&c, &["config", "branch.main.remote", "origin"]);
    git(&c, &["config", "branch.main.merge", "refs/heads/main"]);
    git(&c, &["remote", "add", "origin", &w.url()]);
    let s = w.sync(&c).unwrap();
    assert_eq!(s.brought, 1);
    assert_eq!(files(&c), files(&b));
    assert_eq!(status(&c), "");
    assert_eq!(head(&c), head(&a));
}
}

both! {
fn changes_on_different_lines_are_merged() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.commit(&a, &[("n.md", Some("1\n2\n3\n4\n5\n"))], "n");
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    w.commit(&a, &[("n.md", Some("one\n2\n3\n4\n5\n"))], "a");
    w.commit(&b, &[("n.md", Some("1\n2\n3\n4\nfive\n"))], "b");
    w.sync(&a).unwrap();
    let s = w.sync(&b).unwrap();
    assert!(s.copies.is_empty());
    assert_eq!(read(&b.join("n.md")), "one\n2\n3\n4\nfive\n");
    assert_eq!(status(&b), "");
    // a merge commit of the two, with git pull's message
    let parents = git(&b, &["log", "-1", "--format=%P"]);
    assert_eq!(parents.split_whitespace().count(), 2);
    assert!(
        git(&b, &["log", "-1", "--format=%s"])
            .starts_with(&format!("Merge branch 'main' of {}", w.url()))
    );
    w.sync(&a).unwrap();
    assert_eq!(files(&a), files(&b));
    assert_eq!(head(&a), head(&b));
}
}

both! {
fn the_same_lines_changed_keep_both_beside_each_other() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.commit(&a, &[("Ideas.md", Some("title\nbody\n"))], "n");
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    w.commit(&a, &[("Ideas.md", Some("title\nA's body\n"))], "a");
    w.commit(&b, &[("Ideas.md", Some("title\nB's body\n"))], "b");
    w.sync(&a).unwrap();
    let s = w.sync(&b).unwrap();
    let copy = "Ideas (conflict, b, 2026-12-07 10-00).md";
    assert_eq!(
        s.copies,
        [sync::Copy {
            path: "Ideas.md".into(),
            copy: copy.into(),
            commit: head(&b),
        }]
    );
    // what came keeps the name; this device's is beside it
    assert_eq!(read(&b.join("Ideas.md")), "title\nA's body\n");
    assert_eq!(read(&b.join(copy)), "title\nB's body\n");
    no_markers(&b);
    assert_eq!(status(&b), "");
    w.sync(&a).unwrap();
    assert_eq!(files(&a), files(&b));
}
}

both! {
fn not_text_and_added_on_both_sides_keep_both() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.commit(
        &a,
        &[("new.md", Some("from a\n")), ("pic.bin", Some("a\0a"))],
        "a",
    );
    w.commit(
        &b,
        &[("new.md", Some("from b\n")), ("pic.bin", Some("b\0b"))],
        "b",
    );
    w.sync(&a).unwrap();
    let s = w.sync(&b).unwrap();
    assert_eq!(s.copies.len(), 2);
    assert_eq!(read(&b.join("new.md")), "from a\n");
    assert_eq!(
        read(&b.join("new (conflict, b, 2026-12-07 10-00).md")),
        "from b\n"
    );
    assert_eq!(
        fs::read(b.join("pic (conflict, b, 2026-12-07 10-00).bin")).unwrap(),
        b"b\0b"
    );
    no_markers(&b);
}
}

both! {
fn removed_on_one_side_and_changed_on_the_other_the_changed_one_is_kept() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.commit(&a, &[("x.md", Some("x\n")), ("y.md", Some("y\n"))], "n");
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    w.commit(
        &a,
        &[("x.md", None), ("y.md", Some("y changed by a\n"))],
        "a",
    );
    w.commit(
        &b,
        &[("x.md", Some("x changed by b\n")), ("y.md", None)],
        "b",
    );
    w.sync(&a).unwrap();
    let s = w.sync(&b).unwrap();
    let mut kept = s.kept.clone();
    kept.sort_by(|p, q| p.path.cmp(&q.path));
    assert_eq!(
        kept,
        [
            sync::Kept {
                path: "x.md".into(),
                removed_here: false
            },
            sync::Kept {
                path: "y.md".into(),
                removed_here: true
            },
        ]
    );
    assert_eq!(read(&b.join("x.md")), "x changed by b\n");
    assert_eq!(read(&b.join("y.md")), "y changed by a\n");
    assert_eq!(status(&b), "");
}
}

both! {
fn a_change_not_committed_where_one_comes_is_refused_and_one_elsewhere_stays() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.commit(&a, &[("n.md", Some("n\n")), ("m.md", Some("m\n"))], "n");
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    w.commit(&a, &[("n.md", Some("n by a\n"))], "a");
    w.sync(&a).unwrap();
    write(&b.join("n.md"), "typed in b, not committed\n");
    let before = head(&b);
    let e = w.sync(&b).unwrap_err();
    assert!(e.message.contains("commit it first"), "{}", e.message);
    assert_eq!(head(&b), before);
    assert_eq!(read(&b.join("n.md")), "typed in b, not committed\n");
    // an untracked file where one comes: the same
    git(&b, &["checkout", "-q", "n.md"]);
    w.commit(&a, &[("new.md", Some("new by a\n"))], "a2");
    w.sync(&a).unwrap();
    write(&b.join("new.md"), "mine\n");
    assert!(w.sync(&b).is_err());
    assert_eq!(read(&b.join("new.md")), "mine\n");
    fs::remove_file(b.join("new.md")).unwrap();
    // a change elsewhere stays as it is, not committed
    write(&b.join("m.md"), "m typed in b\n");
    w.sync(&b).unwrap();
    assert_eq!(read(&b.join("n.md")), "n by a\n");
    assert_eq!(read(&b.join("m.md")), "m typed in b\n");
    assert_eq!(status(&b), " M m.md\n");
}
}

// --- what comes back, hostile ---

/// A commit on top of the remote's branch whose tree has `entries` (raw:
/// names git itself would refuse), pushed into the bare repository
/// directly.
fn push_raw(w: &World, entries: &[(&str, i32, &[u8])]) {
    let bare = git2::Repository::open(&w.bare).unwrap();
    let parent = bare
        .find_commit(bare.refname_to_id("refs/heads/main").unwrap())
        .unwrap();
    let odb = bare.odb().unwrap();
    // the parent's entries, then the hostile ones, sorted as git sorts
    let mut all: Vec<(Vec<u8>, i32, git2::Oid)> = Vec::new();
    for e in parent.tree().unwrap().iter() {
        all.push((e.name_bytes().to_vec(), e.filemode(), e.id()));
    }
    for (name, mode, bytes) in entries {
        let id = if *mode == 0o160000 {
            git2::Oid::from_str("1234567890123456789012345678901234567890").unwrap()
        } else if *mode == 0o040000 {
            git2::Oid::from_bytes(bytes).unwrap()
        } else {
            odb.write(ObjectType::Blob, bytes).unwrap()
        };
        all.push((name.as_bytes().to_vec(), *mode, id));
    }
    all.sort_by(|a, b| {
        let k = |x: &(Vec<u8>, i32, git2::Oid)| {
            let mut n = x.0.clone();
            if x.1 == 0o040000 {
                n.push(b'/');
            }
            n
        };
        k(a).cmp(&k(b))
    });
    let mut raw = Vec::new();
    for (name, mode, id) in &all {
        raw.extend_from_slice(format!("{mode:o} ").as_bytes());
        raw.extend_from_slice(name);
        raw.push(0);
        raw.extend_from_slice(id.as_bytes());
    }
    let tree = odb.write(ObjectType::Tree, &raw).unwrap();
    let tree = bare.find_tree(tree).unwrap();
    let s = super::tests::sig();
    bare.commit(
        Some("refs/heads/main"),
        &s,
        &s,
        "hostile",
        &tree,
        &[&parent],
    )
    .unwrap();
}

/// A tree object holding one file `name` (for a folder named so).
fn raw_folder(w: &World, name: &str, bytes: &[u8]) -> git2::Oid {
    let bare = git2::Repository::open(&w.bare).unwrap();
    let odb = bare.odb().unwrap();
    let blob = odb.write(ObjectType::Blob, bytes).unwrap();
    let mut raw = format!("100644 {name}\0").into_bytes();
    raw.extend_from_slice(blob.as_bytes());
    odb.write(ObjectType::Tree, &raw).unwrap()
}

/// A hostile tree's case: its name, and what pushes it.
type Case = (&'static str, Box<dyn Fn(&World)>);

both! {
fn a_tree_with_names_panda_does_not_write_is_refused_whole() {
    let cases: Vec<Case> = vec![
        (
            ".git folder",
            Box::new(|w| {
                let t = raw_folder(w, "config", b"[core]\n\tfsmonitor = touch /tmp/x\n");
                push_raw(w, &[(".git", 0o040000, t.as_bytes())]);
            }),
        ),
        (
            ".GIT folder",
            Box::new(|w| {
                let t = raw_folder(w, "hooks", b"x");
                push_raw(w, &[(".GIT", 0o040000, t.as_bytes())]);
            }),
        ),
        (
            "git~1",
            Box::new(|w| {
                let t = raw_folder(w, "config", b"x");
                push_raw(w, &[("GIT~1", 0o040000, t.as_bytes())]);
            }),
        ),
        (
            ".git with an ignorable",
            Box::new(|w| {
                let t = raw_folder(w, "config", b"x");
                push_raw(w, &[(".g\u{200c}it", 0o040000, t.as_bytes())]);
            }),
        ),
        (
            ".panda",
            Box::new(|w| {
                let t = raw_folder(w, "settings.toml", b"x");
                push_raw(w, &[(".panda", 0o040000, t.as_bytes())]);
            }),
        ),
        (
            "..",
            Box::new(|w| {
                let t = raw_folder(w, "escape.md", b"x");
                push_raw(w, &[("..", 0o040000, t.as_bytes())]);
            }),
        ),
        (
            "a backslash",
            Box::new(|w| push_raw(w, &[("a\\..\\b.md", 0o100644, b"x")])),
        ),
        (
            "a control character",
            Box::new(|w| push_raw(w, &[("a\u{1b}[2J.md", 0o100644, b"x")])),
        ),
        (
            "a link",
            Box::new(|w| push_raw(w, &[("link.md", 0o120000, b"/etc/passwd")])),
        ),
        (
            "a submodule",
            Box::new(|w| push_raw(w, &[("sub", 0o160000, b"")])),
        ),
        (
            "names a Mac folds",
            Box::new(|w| {
                push_raw(
                    w,
                    &[("Note.md", 0o100644, b"1"), ("note.md", 0o100644, b"2")],
                )
            }),
        ),
        (
            "names a Mac folds by Unicode form",
            Box::new(|w| {
                push_raw(
                    w,
                    &[
                        ("caf\u{e9}.md", 0o100644, b"1"),
                        ("cafe\u{301}.md", 0o100644, b"2"),
                    ],
                )
            }),
        ),
    ];
    for (what, make) in cases {
        let w = World::new(true);
        let a = w.person("a");
        let before_head = head(&a);
        let before = files(&a);
        make(&w);
        let e = w.sync(&a).unwrap_err();
        assert_eq!(e.kind, Failed::Refused, "{what}: {}", e.message);
        assert_eq!(head(&a), before_head, "{what}");
        assert_eq!(files(&a), before, "{what}");
        assert!(!journal(&a).exists(), "{what}");
        assert!(!w.root.join("escape.md").exists(), "{what}");
        assert!(
            !e.message.chars().any(|c| c.is_control()),
            "{what}: {:?}",
            e.message
        );
    }
}
}

both! {
fn an_unrelated_history_is_refused() {
    let w = World::new(true);
    let a = w.person("a");
    let other = w.root.join("other");
    git(
        &w.root,
        &["init", "-q", "-b", "main", other.to_str().unwrap()],
    );
    ident(&other, "o");
    write(&other.join("x.md"), "x\n");
    git(&other, &["add", "-A"]);
    git(&other, &["commit", "-q", "-m", "x"]);
    git(
        &other,
        &["push", "-q", "-f", w.bare.to_str().unwrap(), "main"],
    );
    let e = w.sync(&a).unwrap_err();
    assert!(e.message.contains("nothing in common"), "{}", e.message);
}
}

both! {
fn a_file_too_large_to_write_is_refused() {
    let w = World::new(true);
    let a = w.person("a");
    let big = vec![b'x'; (COMMIT_FILE_MAX + 1) as usize];
    push_raw(&w, &[("big.md", 0o100644, &big)]);
    let e = w.sync(&a).unwrap_err();
    assert!(
        e.message.contains("larger than Panda writes"),
        "{}",
        e.message
    );
    assert!(!a.join("big.md").exists());
}
}

both! {
/// A file git would change on its way out of a commit (a filter, as Git
/// LFS's; line endings made CRLF): Panda writes bytes as they are, so it
/// is git's to bring in. Refused whole, nothing written. (Line endings are
/// converted on Windows: `line_endings_of_git_for_windows`.)
fn a_file_git_would_change_on_its_way_out_is_refused() {
    let mut refused = vec![("*.md filter=lfs\n", "a filter")];
    if !cfg!(windows) {
        refused.push(("*.md text eol=crlf\n", "CRLF"));
    }
    for (attributes, what) in refused {
        let w = World::new(true);
        let a = w.person("a");
        let b = w.person("b");
        w.commit(&a, &[(".gitattributes", Some(attributes))], "attributes");
        w.sync(&a).unwrap();
        w.sync(&b).unwrap();
        w.commit(&a, &[("Ideas.md", Some("one\ntwo\n"))], "a note");
        w.sync(&a).unwrap();
        let before = files(&b);
        let e = w.sync(&b).unwrap_err();
        assert!(e.message.contains(what), "{}", e.message);
        assert!(
            e.message.contains("sync this library with git"),
            "{}",
            e.message
        );
        assert_eq!(files(&b), before, "{attributes}");
    }
}
}

#[cfg(windows)]
both! {
/// Git for Windows' `core.autocrlf=true`: what comes is written with CRLF,
/// what changed on both sides on different lines is merged all the same,
/// and git sees nothing changed; the commits have LF.
fn line_endings_of_git_for_windows() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    git(&b, &["config", "core.autocrlf", "true"]);
    let lines = |first: &str, last: &str| format!("{first}\n2\n3\n4\n5\n6\n{last}\n");
    w.commit(&a, &[("Ideas.md", Some(&lines("1", "7")))], "a note");
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    let at = b.join("Ideas.md");
    let crlf = |s: String| s.replace('\n', "\r\n");
    assert_eq!(std::fs::read_to_string(&at).unwrap(), crlf(lines("1", "7")));
    w.commit(&a, &[("Ideas.md", Some(&lines("one", "7")))], "above");
    w.sync(&a).unwrap();
    w.commit(&b, &[("Ideas.md", Some(&crlf(lines("1", "seven"))))], "below");
    w.sync(&b).unwrap();
    assert_eq!(
        std::fs::read_to_string(&at).unwrap(),
        crlf(lines("one", "seven"))
    );
    assert_eq!(git(&b, &["status", "--porcelain"]), "");
    w.sync(&a).unwrap();
    assert_eq!(
        std::fs::read_to_string(a.join("Ideas.md")).unwrap(),
        lines("one", "seven")
    );
}
}

// --- sending ---

both! {
fn a_remote_that_moved_between_the_fetch_and_the_push_is_brought_in_again() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.commit(&a, &[("a.md", Some("a\n"))], "a");
    let mut once = true;
    let s = w
        .sync_by(&a, Mode::Ok, &mut |step| {
            if step == SyncStep::Fetched && once {
                once = false;
                // another device sends meanwhile
                w.commit(&b, &[("b.md", Some("b\n"))], "b");
                git(&b, &["push", "-q", w.bare.to_str().unwrap(), "main"]);
            }
            false
        })
        .unwrap();
    assert_eq!(s.sent, 2, "{s:?}");
    assert_eq!(read(&a.join("b.md")), "b\n");
    assert_eq!(w.remote_head(), Some(head(&a)));
    assert_eq!(status(&a), "");
}
}

both! {
fn nothing_but_the_branch_is_sent_and_never_forced() {
    let w = World::new(true);
    let a = w.person("a");
    git(&a, &["branch", "other"]);
    git(&a, &["tag", "t1"]);
    w.commit(&a, &[("a.md", Some("a\n"))], "a");
    w.sync(&a).unwrap();
    let refs = git(&w.bare, &["for-each-ref", "--format=%(refname)"]);
    assert_eq!(refs.trim(), "refs/heads/main");
}
}

// --- half way ---

both! {
fn a_sync_killed_at_any_step_finishes_at_the_next_or_changed_nothing() {
    for stop in [
        SyncStep::Downloaded,
        SyncStep::Fetched,
        SyncStep::Objects,
        SyncStep::Journal,
        SyncStep::Wrote(1),
        SyncStep::Wrote(2),
        SyncStep::Indexed,
        SyncStep::Moved,
        SyncStep::Pushed,
    ] {
        let w = World::new(true);
        let a = w.person("a");
        let b = w.person("b");
        w.commit(
            &a,
            &[("x.md", Some("1\n2\n3\n")), ("y.md", Some("y\n"))],
            "n",
        );
        w.sync(&a).unwrap();
        w.sync(&b).unwrap();
        w.commit(
            &a,
            &[
                ("x.md", Some("one\n2\n3\n")),
                ("z.md", Some("z\n")),
                ("y.md", None),
            ],
            "a",
        );
        w.commit(
            &b,
            &[("x.md", Some("1\n2\nthree\n")), ("w.md", Some("w\n"))],
            "b",
        );
        w.sync(&a).unwrap();
        let before = head(&b);
        let e = w.sync_by(&b, Mode::Ok, &mut |s| s == stop);
        assert!(e.is_err(), "{stop:?}");
        // the repository is one git reads: fsck clean
        git(&b, &["fsck", "--strict", "--no-dangling"]);
        let after_kill = head(&b);
        assert!(
            after_kill == before || matches!(stop, SyncStep::Moved | SyncStep::Pushed),
            "{stop:?}"
        );
        // the next sync goes on from there
        let s = w.sync(&b).unwrap();
        let _ = s;
        assert_eq!(read(&b.join("x.md")), "one\n2\nthree\n", "{stop:?}");
        assert!(!b.join("y.md").exists(), "{stop:?}");
        assert_eq!(status(&b), "", "{stop:?}");
        assert!(!journal(&b).exists());
        w.sync(&a).unwrap();
        assert_eq!(files(&a), files(&b), "{stop:?}");
    }
}
}

both! {
fn another_git_at_work_is_refused_as_a_commit_refuses_it() {
    let w = World::new(true);
    let a = w.person("a");
    fs::write(a.join(".git/index.lock"), "").unwrap();
    let e = w.sync(&a).unwrap_err();
    assert_eq!(e.message, LOCKED);
    fs::remove_file(a.join(".git/index.lock")).unwrap();
    fs::write(a.join(".git/MERGE_HEAD"), head(&a)).unwrap();
    let e = w.sync(&a).unwrap_err();
    assert!(
        e.message.contains("in the middle of a merge"),
        "{}",
        e.message
    );
    assert!(!w.root.join("ssh.log").exists());
}
}

// --- two people ---

/// Two made-up people editing one library through one remote, syncing in
/// a random order: no line of either is ever lost (it is in a note or in
/// a conflict copy), no conflict marker is written, and both end with the
/// same files once both have synced twice.
fn two_people(seed: u64, rounds: usize) {
    let w = World::new(true);
    let people = [w.person("a"), w.person("b")];
    let mut rng = seed;
    let mut next = |n: u64| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng % n
    };
    let notes = ["n1.md", "n2.md", "dir/n3.md"];
    let mut written: Vec<String> = Vec::new();
    let mut replaced: std::collections::BTreeSet<String> = Default::default();
    let mut counter = 0;
    for _ in 0..rounds {
        let who = &people[next(2) as usize];
        match next(4) {
            0 | 1 => {
                // a line added or changed in a note, committed
                let note = notes[next(3) as usize];
                let p = who.join(note);
                let mut lines: Vec<String> = fs::read_to_string(&p)
                    .map(|t| t.lines().map(str::to_string).collect())
                    .unwrap_or_default();
                counter += 1;
                let line = format!("{} line {counter}", name_of(who));
                if lines.is_empty() || next(2) == 0 {
                    let at = next(lines.len() as u64 + 1) as usize;
                    lines.insert(at, line.clone());
                } else {
                    let at = next(lines.len() as u64) as usize;
                    replaced.insert(std::mem::replace(&mut lines[at], line.clone()));
                }
                written.push(line);
                write(&p, &(lines.join("\n") + "\n"));
                git(who, &["add", "-A"]);
                git(who, &["commit", "-q", "-m", "edit"]);
            }
            _ => {
                w.sync(who).unwrap();
            }
        }
    }
    for _ in 0..2 {
        for who in &people {
            w.sync(who).unwrap();
        }
    }
    let (fa, fb) = (files(&people[0]), files(&people[1]));
    assert_eq!(fa, fb, "seed {seed}");
    no_markers(&people[0]);
    // every line written and never replaced by an edit stands in a note
    // or a conflict copy; every line there is one that was written
    let all: String = fa.values().cloned().collect();
    let present: std::collections::BTreeSet<&str> = all.lines().collect();
    for l in &written {
        assert!(
            replaced.contains(l) || present.contains(l.as_str()),
            "seed {seed}: {l} lost"
        );
    }
    for l in &present {
        assert!(
            l.is_empty() || *l == "# Notes" || written.iter().any(|w| w == l),
            "{l}"
        );
    }
    assert_eq!(status(&people[0]), "");
    assert_eq!(status(&people[1]), "");
}

both! {
fn two_people_syncing_in_a_random_order_lose_nothing() {
    for seed in 1..=4u64 {
        two_people(seed * 7919, 24);
    }
}
}

/// Run large once: `cargo test -p panda-core --lib two_people_large --
/// --ignored` (the count is in DESIGN).
#[test]
#[ignore]
fn two_people_large() {
    let n: u64 = std::env::var("PANDA_TWO_PEOPLE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);
    for seed in 1..=n {
        two_people(seed * 104_729, 40);
    }
}

/// For DESIGN's list of what a sync writes in the git folder: run under
/// `strace -f`, between the two markers (`TRACE-START`, `TRACE-END`).
#[test]
#[ignore]
fn trace_one_sync() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.commit(
        &a,
        &[("n.md", Some("1\n2\n3\n")), ("sub/m.md", Some("m\n"))],
        "n",
    );
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    w.commit(
        &a,
        &[("n.md", Some("one\n2\n3\n")), ("sub/new.md", Some("new\n"))],
        "a",
    );
    w.commit(&b, &[("n.md", Some("1\n2\nthree\n"))], "b");
    w.sync(&a).unwrap();
    let _ = fs::File::open(w.root.join("TRACE-START"));
    w.sync(&b).unwrap();
    let _ = fs::File::open(w.root.join("TRACE-END"));
}

// --- syncs that once went wrong ---

impl World {
    /// [`World::sync_by`] through `ssh`, with the person's stop.
    fn sync_through(
        &self,
        who: &Path,
        ssh: &Connect,
        stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
        kill: &mut dyn FnMut(SyncStep) -> bool,
    ) -> std::result::Result<Synced, SyncError> {
        found(who).sync_with(
            ssh,
            &journal(who),
            self.limits,
            &Fallback::default(),
            name_of(who),
            "2026-12-07 10-00",
            None,
            stop,
            kill,
        )
    }
}

/// A stand-in `ssh` running `prelude` (bash) first, then the remote's
/// command on the local repository.
fn stand_in_with(dir: &Path, name: &str, prelude: &str) -> Ssh {
    let mut ssh = stand_in(dir, Mode::Ok);
    let p = dir.join(format!("bin-{name}")).join("ssh");
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    ssh.program = script_at(
        &p,
        &format!("for a; do last=$a; done\n{prelude}\nexec sh -c \"$last\"\n"),
    );
    ssh
}

/// Appends a line to a file (a save of the editor's).
fn append(path: &Path, line: &str) {
    use std::io::Write as _;
    let mut f = fs::OpenOptions::new().append(true).open(path).unwrap();
    writeln!(f, "{line}").unwrap();
}

/// Two people with `a.md` and `z.md`; `a` changed both at the remote's
/// (`z`'s first line); `b` not synced since.
fn two_notes_changed_there(w: &World) -> (PathBuf, PathBuf) {
    let a = w.person("a");
    let b = w.person("b");
    w.commit(
        &a,
        &[
            ("a.md", Some("a\n")),
            ("z.md", Some("z line 1\nz line 2\n")),
        ],
        "n",
    );
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    w.commit(
        &a,
        &[
            ("a.md", Some("a changed there\n")),
            ("z.md", Some("z line 1, changed there\nz line 2\n")),
        ],
        "there",
    );
    w.sync(&a).unwrap();
    (a, b)
}

both! {
/// A note saved while the sync writes (the editor's autosave
/// between two files written) is not skipped: the conflict rule, with
/// what it held before as the base. Lines apart: merged, the index saying
/// what came, so the note shows as changed and not committed.
fn a_note_saved_while_the_sync_writes_is_merged_not_skipped() {
    let w = World::new(true);
    let (_, b) = two_notes_changed_there(&w);
    let z = b.join("z.md");
    let s = w
        .sync_by(&b, Mode::Ok, &mut |s| {
            if s == SyncStep::Wrote(1) {
                append(&z, "typed while the sync ran");
            }
            false
        })
        .unwrap();
    assert_eq!(
        read(&z),
        "z line 1, changed there\nz line 2\ntyped while the sync ran\n"
    );
    assert!(s.written.contains(&"z.md".to_string()), "{s:?}");
    assert_eq!(
        git(&b, &["show", "HEAD:z.md"]),
        "z line 1, changed there\nz line 2\n"
    );
    assert_eq!(status(&b), " M z.md\n");
    assert!(!journal(&b).exists());
}
}

both! {
/// A: the same lines saved while the sync writes: what came keeps the
/// name, the person's text beside it as a conflict copy, said.
fn the_same_lines_saved_while_the_sync_writes_keep_both() {
    let w = World::new(true);
    let (_, b) = two_notes_changed_there(&w);
    let z = b.join("z.md");
    let s = w
        .sync_by(&b, Mode::Ok, &mut |s| {
            if s == SyncStep::Wrote(1) {
                fs::write(&z, "z line 1, typed here\nz line 2\n").unwrap();
            }
            false
        })
        .unwrap();
    let copy = "z (conflict, b, 2026-12-07 10-00).md";
    assert_eq!(read(&z), "z line 1, changed there\nz line 2\n");
    assert_eq!(read(&b.join(copy)), "z line 1, typed here\nz line 2\n");
    assert_eq!(s.copies.len(), 1, "{s:?}");
    assert_eq!(
        (s.copies[0].path.as_str(), s.copies[0].copy.as_str()),
        ("z.md", copy)
    );
    // (in no commit: Compare is not offered for it)
    assert_eq!(s.copies[0].commit, "");
    let st = status(&b);
    assert!(
        st.starts_with("?? ") && st.contains(copy) && st.lines().count() == 1,
        "{st}"
    );
}
}

/// With a real kill: the process syncing is killed (SIGKILL: no
/// drop runs, no lock removed by Rust) at a step of the writing, the
/// person saves a line, then Sync now: the resumed journal merges the
/// line with what came, reports what it wrote, and the branch moves.
#[test]
fn a_real_kill_then_a_save_then_sync_now_keeps_both() {
    // (the child: the sync, killed at the step named)
    if let Ok(lib) = std::env::var("PANDA_TEST_KILL_LIB") {
        let root = PathBuf::from(std::env::var("PANDA_TEST_KILL_ROOT").unwrap());
        let at = std::env::var("PANDA_TEST_KILL_AT").unwrap();
        let _ = found(Path::new(&lib)).sync_with(
            &Connect::System(stand_in(&root, Mode::Ok)),
            &journal(Path::new(&lib)),
            ORDINARY,
            &Fallback::default(),
            "b",
            "2026-12-07 10-00",
            None,
            None,
            &mut |s| {
                if format!("{s:?}") == at {
                    killed_here();
                }
                false
            },
        );
        panic!("not killed at {at}");
    }
    for at in ["Journal", "Wrote(1)", "Wrote(2)", "Indexed"] {
        let w = World::new(true);
        let (_, b) = two_notes_changed_there(&w);
        let before = head(&b);
        killed_at(&w, &b, at);
        assert_eq!(head(&b), before, "{at}");
        assert!(journal(&b).exists(), "{at}");
        append(&b.join("z.md"), "typed after the restart");
        let s = w.sync(&b).unwrap();
        assert!(s.resumed, "{at}");
        assert!(s.written.contains(&"z.md".to_string()), "{at}: {s:?}");
        assert_eq!(
            read(&b.join("z.md")),
            "z line 1, changed there\nz line 2\ntyped after the restart\n",
            "{at}"
        );
        assert_eq!(read(&b.join("a.md")), "a changed there\n", "{at}");
        assert_eq!(
            git(&b, &["show", "HEAD:z.md"]),
            "z line 1, changed there\nz line 2\n",
            "{at}"
        );
        assert_eq!(status(&b), " M z.md\n", "{at}");
    }
}

/// A sync of `b` in a process of its own, killed by `SIGKILL` at the step
/// `at` (the test binary run again: the child's part of
/// `a_real_kill_then_a_save_then_sync_now_keeps_both`).
fn killed_at(w: &World, b: &Path, at: &str) {
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "git::sync_tests::a_real_kill_then_a_save_then_sync_now_keeps_both",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("PANDA_TEST_KILL_LIB", b)
        .env("PANDA_TEST_KILL_ROOT", &w.root)
        .env("PANDA_TEST_KILL_AT", at)
        .output()
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(child.status.signal(), Some(9), "{at}: {child:?}");
    }
    #[cfg(windows)]
    {
        assert_eq!(child.status.code(), Some(1), "{at}: {child:?}");
        let said = String::from_utf8_lossy(&child.stderr);
        assert!(!said.contains("panicked"), "{at}: {said}");
    }
}

/// A pack that leaves out an object the new history needs (a
/// blob of an earlier commit, or of the tip) is not believed: no
/// reference moves, the remote-tracking branch neither.
#[test]
fn a_pack_with_a_hole_is_not_believed() {
    for case in ["history", "tip"] {
        let w = World::new(true);
        let a = w.person("a");
        let b = w.person("b");
        w.sync(&b).unwrap();
        let old = git(&w.bare, &["rev-parse", "main"]).trim().to_string();
        let hole = if case == "history" {
            w.commit(&a, &[("draft.md", Some("secret draft\n"))], "draft");
            let hole = git(&a, &["rev-parse", "HEAD:draft.md"]).trim().to_string();
            w.commit(&a, &[("draft.md", None), ("b.md", Some("b\n"))], "b");
            hole
        } else {
            w.commit(&a, &[("new.md", Some("new\n"))], "new");
            git(&a, &["rev-parse", "HEAD:new.md"]).trim().to_string()
        };
        w.sync(&a).unwrap();
        let list: String = git(
            &w.bare,
            &["rev-list", "--objects", "main", &format!("^{old}")],
        )
        .lines()
        .map(|l| l.split(' ').next().unwrap())
        .filter(|id| *id != hole)
        .map(|id| format!("{id}\n"))
        .collect();
        let ssh = serving_only(&w, &list);
        let (head_before, tracking_before) = (head(&b), git(&b, &["rev-parse", "origin/main"]));
        let e = w
            .sync_through(&b, &Connect::System(ssh), None, &mut |_| false)
            .unwrap_err();
        assert!(
            e.message.contains("cannot be read whole"),
            "{case}: {}",
            e.message
        );
        assert_eq!(head(&b), head_before, "{case}");
        assert_eq!(
            git(&b, &["rev-parse", "origin/main"]),
            tracking_before,
            "{case}"
        );
        git(&b, &["fsck", "--strict", "--no-dangling"]);
        assert_eq!(status(&b), "", "{case}");
    }
}

/// A stand-in `ssh` whose server sends, whatever is asked, a pack of the
/// objects listed (one id a line): `uploadpack.packObjectsHook`, given
/// through the server's own global configuration.
fn serving_only(w: &World, list: &str) -> Ssh {
    fs::write(w.root.join("objects.list"), list).unwrap();
    // (git's own `sh` runs it, on Windows too)
    let hook = w.root.join("hook.sh");
    script_at(
        &hook,
        &format!(
            "cat > /dev/null\nexec git pack-objects --stdout --quiet < '{}'\n",
            posix(&w.root.join("objects.list"))
        ),
    );
    let config = w.root.join("server.gitconfig");
    fs::write(
        &config,
        format!(
            "[uploadpack]\n\tpackObjectsHook = {}\n",
            crate::paths::slashed(&hook)
        ),
    )
    .unwrap();
    let mut ssh = stand_in(&w.root, Mode::Ok);
    for (k, v) in &mut ssh.env {
        if k == "GIT_CONFIG_GLOBAL" {
            *v = config.clone().into();
        }
    }
    ssh
}

/// An object that is there, of another kind than its referrer
/// says, is not believed, in Panda's words, no reference moved: a file's
/// text the library has named as a folder, a folder it has named as a
/// file, a commit whose tree is a file's text or whose parent is a file's
/// text or a folder (each written raw at the remote: git's own commands
/// refuse to make them).
#[test]
fn an_object_of_another_kind_is_not_believed() {
    let raw_tree = |entries: &[(&str, &str, Oid)]| -> Vec<u8> {
        let mut out = Vec::new();
        for (mode, name, id) in entries {
            out.extend_from_slice(format!("{mode} {name}\0").as_bytes());
            out.extend_from_slice(id.as_bytes());
        }
        out
    };
    let raw_commit = |tree: Oid, parent: Oid| -> Vec<u8> {
        format!(
            "tree {tree}\nparent {parent}\nauthor M <m@example.invalid> 1765101600 +0000\n\
             committer M <m@example.invalid> 1765101600 +0000\n\nodd\n"
        )
        .into_bytes()
    };
    for case in [
        "a file's text named as a folder",
        "a folder named as a file",
        "the commit's tree a file's text",
        "the commit's parent a file's text",
        "the commit's parent a folder",
    ] {
        let w = World::new(true);
        let b = w.person("b");
        w.sync(&b).unwrap();
        let bare = git2::Repository::open_bare(&w.bare).unwrap();
        let odb = bare.odb().unwrap();
        let old = bare.refname_to_id("refs/heads/main").unwrap();
        let old_tree = bare.find_commit(old).unwrap().tree_id();
        let readme = bare
            .find_tree(old_tree)
            .unwrap()
            .get_name("README.md")
            .unwrap()
            .id();
        let mut sent = Vec::new();
        let (tree, parent) = match case {
            "a file's text named as a folder" => {
                let t = odb
                    .write(
                        ObjectType::Tree,
                        &raw_tree(&[("100644", "README.md", readme), ("40000", "folder", readme)]),
                    )
                    .unwrap();
                sent.push(t);
                (t, old)
            }
            "a folder named as a file" => {
                let t = odb
                    .write(
                        ObjectType::Tree,
                        &raw_tree(&[
                            ("100644", "README.md", readme),
                            ("100644", "file.md", old_tree),
                        ]),
                    )
                    .unwrap();
                sent.push(t);
                (t, old)
            }
            "the commit's tree a file's text" => (readme, old),
            "the commit's parent a file's text" => (old_tree, readme),
            _ => (old_tree, old_tree),
        };
        let c = odb
            .write(ObjectType::Commit, &raw_commit(tree, parent))
            .unwrap();
        sent.insert(0, c);
        fs::write(w.bare.join("refs/heads/main"), format!("{c}\n")).unwrap();
        let list: String = sent.iter().map(|id| format!("{id}\n")).collect();
        let ssh = serving_only(&w, &list);
        let (head_before, tracking_before) = (head(&b), git(&b, &["rev-parse", "origin/main"]));
        let e = w
            .sync_through(&b, &Connect::System(ssh), None, &mut |_| false)
            .unwrap_err();
        assert!(
            e.message.contains("cannot be read whole") || e.message.contains("not a commit"),
            "{case}: {}",
            e.message
        );
        assert_eq!(head(&b), head_before, "{case}");
        assert_eq!(
            git(&b, &["rev-parse", "origin/main"]),
            tracking_before,
            "{case}"
        );
        // (the pack received stays, referred to by nothing, as git leaves a
        // refused fetch's: what the library reaches is whole, and git's
        // own repack lets the odd objects go)
        git(&b, &["fsck", "--connectivity-only", "--no-dangling"]);
        git(&b, &["repack", "-a", "-d", "-q"]);
        assert_eq!(status(&b), "", "{case}");
    }
}

both! {
/// What `put` and `remove` would refuse is refused before the
/// journal: nothing written, no sync left half way.
fn what_cannot_be_written_is_refused_before_anything_is() {
    // an untracked file where a folder comes
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.commit(&a, &[("a.md", Some("a\n"))], "a");
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    w.commit(
        &a,
        &[
            ("a.md", Some("a changed there\n")),
            ("dir/x.md", Some("x\n")),
        ],
        "there",
    );
    w.sync(&a).unwrap();
    write(&b.join("dir"), "an untracked file of the person's\n");
    let e = w.sync(&b).unwrap_err();
    assert!(e.message.contains("dir is a file here"), "{}", e.message);
    assert_eq!(read(&b.join("a.md")), "a\n");
    assert!(!found(&b).half_way(&journal(&b)));
    // a path longer than the system takes
    let w = World::new(true);
    let b = w.person("b");
    w.sync(&b).unwrap();
    // ("deep/" and folders, then "x.md": a path Panda's names take (at
    // most 4096 bytes), whole with the library's folder one more than
    // the system's 4096)
    let want = 4096 - b.as_os_str().len();
    let mut parts = Vec::new();
    let mut len = "deep/x.md".len();
    while len < want {
        let n = (want - len - 1).min(250);
        parts.push("p".repeat(n.max(1)));
        len += n.max(1) + 1;
    }
    let mut tree = raw_folder(&w, "x.md", b"deep\n");
    let bare = git2::Repository::open(&w.bare).unwrap();
    for part in parts.iter().rev() {
        let mut raw = format!("40000 {part}\0").into_bytes();
        raw.extend_from_slice(tree.as_bytes());
        tree = bare.odb().unwrap().write(ObjectType::Tree, &raw).unwrap();
    }
    push_raw(
        &w,
        &[
            ("a.md", 0o100644, b"a there\n"),
            ("deep", 0o040000, tree.as_bytes()),
        ],
    );
    let e = w.sync(&b).unwrap_err();
    assert!(
        e.message.contains("longer than this system takes"),
        "{}",
        e.message
    );
    assert!(!b.join("a.md").exists());
    assert!(!found(&b).half_way(&journal(&b)));
}
}

both! {
/// A journal planted in the git folder is not a
/// journal: nothing of it is done, whatever commit it names (one nothing
/// refers to; a merge of `from` and a commit the remote-tracking branch
/// reaches; one the remote-tracking branch, planted too, names), the sync
/// goes on as if it were not there, and the file is left where it is
/// (not Panda's to remove).
fn a_journal_planted_in_the_git_folder_is_not_acted_on() {
    for case in [
        "p6 nothing refers to it",
        "p6b a merge",
        "p6c tracking moved",
    ] {
        let w = World::new(true);
        let b = w.person("b");
        w.commit(&b, &[("note.md", Some("Meeting at 10.\n"))], "a note");
        w.sync(&b).unwrap();
        let repo = git2::Repository::open(&b).unwrap();
        let head_c = repo.head().unwrap().peel_to_commit().unwrap();
        let parent = head_c.parent(0).unwrap();
        let before = git(&b, &["rev-parse", "HEAD:note.md"]).trim().to_string();
        let blob = repo
            .blob(b"Meeting moved to 11, at another address.\n")
            .unwrap();
        let mut idx = git2::Index::new().unwrap();
        idx.read_tree(&head_c.tree().unwrap()).unwrap();
        idx.add(&git2::IndexEntry {
            ctime: git2::IndexTime::new(0, 0),
            mtime: git2::IndexTime::new(0, 0),
            dev: 0,
            ino: 0,
            mode: 0o100644,
            uid: 0,
            gid: 0,
            file_size: 0,
            id: blob,
            flags: 7,
            flags_extended: 0,
            path: b"note.md".to_vec(),
        })
        .unwrap();
        let tree = repo.find_tree(idx.write_tree_to(&repo).unwrap()).unwrap();
        let s = super::tests::sig();
        let parents: Vec<&git2::Commit<'_>> = if case.starts_with("p6b") {
            vec![&head_c, &parent]
        } else {
            vec![&head_c]
        };
        let planted = repo
            .commit(None, &s, &s, "update", &tree, &parents)
            .unwrap();
        if case.starts_with("p6c") {
            git(
                &b,
                &[
                    "update-ref",
                    "refs/remotes/origin/main",
                    &planted.to_string(),
                ],
            );
        }
        let text = format!(
            r#"{{"branch":"refs/heads/main","from":"{}","to":"{planted}","writes":[{{"path":"note.md","before":"{before}","after":"{blob}","exec":false}}]}}"#,
            head_c.id()
        );
        let at = b.join(".git/panda-sync.json");
        fs::write(&at, &text).unwrap();
        assert!(!found(&b).half_way(&journal(&b)), "{case}");
        let remote = w.remote_head();
        let r = w.sync(&b);
        assert_eq!(read(&b.join("note.md")), "Meeting at 10.\n", "{case}");
        assert_eq!(head(&b), head_c.id().to_string(), "{case}");
        assert_eq!(w.remote_head(), remote, "{case}");
        // (as if it were not there: synced; p6c's planted tracking ref is
        // what a fetch corrects)
        let s = r.unwrap_or_else(|e| panic!("{case}: {}", e.message));
        assert!(!s.resumed && s.written.is_empty(), "{case}: {s:?}");
        assert_eq!((s.sent, s.brought), (0, 0), "{case}");
        assert_eq!(
            git(&b, &["rev-parse", "refs/remotes/origin/main"]).trim(),
            head_c.id().to_string(),
            "{case}"
        );
        assert_eq!(read(&at), text, "{case}");
        assert!(!journal(&b).exists(), "{case}");
    }
}
}

both! {
/// D: a journal in Panda's data folder that cannot be read, or whose form
/// is not Panda's (damage), is set aside beside it and said once; the
/// next sync goes on.
fn a_damaged_journal_is_set_aside_and_said() {
    let w = World::new(true);
    let b = w.person("b");
    w.sync(&b).unwrap();
    for (what, text) in [
        ("not json", "{half a file".to_string()),
        (
            "not Panda’s form",
            r#"{"branch":"refs/heads/main","from":null,"to":"x","writes":[]}"#.to_string(),
        ),
    ] {
        fs::write(journal(&b), &text).unwrap();
        assert!(found(&b).half_way(&journal(&b)), "{what}");
        let e = w.sync(&b).unwrap_err();
        assert!(e.message.contains("set it aside"), "{what}: {}", e.message);
        assert!(!journal(&b).exists(), "{what}");
        let aside = journal(&b).with_file_name("git-sync.json.set-aside");
        assert_eq!(read(&aside), text, "{what}");
        w.sync(&b).unwrap();
    }
}
}

/// D, a journal lost (the data folder wiped, the library moved to another
/// machine half way, two servers with different data folders on one
/// library): what was written is a change not committed until the next
/// Sync now, which takes the files that already hold what comes as its
/// own: a real kill half way, the journal deleted, Sync now: synced,
/// nothing refused, nothing lost, `git status` clean.
#[test]
fn a_journal_lost_after_a_real_kill_heals_at_the_next_sync() {
    for (at, merge) in [
        ("Wrote(1)", false),
        ("Wrote(2)", false),
        ("Indexed", false),
        ("Wrote(1)", true),
        ("Indexed", true),
    ] {
        let at_ = format!("{at}, merge {merge}");
        let at = at_.as_str().split(',').next().unwrap();
        let w = World::new(true);
        let (_, b) = two_notes_changed_there(&w);
        if merge {
            w.commit(&b, &[("b.md", Some("b's own\n"))], "b's own");
        }
        let before = head(&b);
        killed_at(&w, &b, at);
        let at = at_.as_str();
        assert_eq!(head(&b), before, "{at}");
        fs::remove_file(journal(&b)).unwrap();
        assert!(!found(&b).half_way(&journal(&b)), "{at}");
        let s = w.sync(&b).unwrap_or_else(|e| panic!("{at}: {}", e.message));
        assert!(!s.resumed, "{at}");
        assert_eq!(read(&b.join("a.md")), "a changed there\n", "{at}");
        assert_eq!(
            read(&b.join("z.md")),
            "z line 1, changed there\nz line 2\n",
            "{at}"
        );
        assert_eq!(status(&b), "", "{at}");
        assert_eq!(
            git(&b, &["rev-parse", "HEAD"]).trim(),
            git(&b, &["rev-parse", "origin/main"]).trim(),
            "{at}"
        );
    }
}

both! {
/// A journal whose branch is already at its `to` (killed after the
/// branch moved, before the journal was removed) is finished: nothing
/// written again; one whose branch another git or another Panda moved
/// elsewhere since is dropped, nothing of it done.
fn a_stale_journal_is_finished_or_dropped() {
    // the branch at `to`
    let w = World::new(true);
    let (_, b) = two_notes_changed_there(&w);
    let e = w
        .sync_by(&b, Mode::Ok, &mut |s| s == SyncStep::Moved)
        .unwrap_err();
    assert_eq!(e.message, sync::KILLED);
    assert!(found(&b).half_way(&journal(&b)));
    let moved = head(&b);
    let s = w.sync(&b).unwrap();
    assert!(s.resumed);
    assert_eq!(head(&b), moved);
    assert_eq!(status(&b), "");
    assert!(!journal(&b).exists());
    // the branch moved elsewhere since (git, in a terminal)
    let w = World::new(true);
    let (_, b) = two_notes_changed_there(&w);
    let e = w
        .sync_by(&b, Mode::Ok, &mut |s| s == SyncStep::Journal)
        .unwrap_err();
    assert_eq!(e.message, sync::KILLED);
    w.commit(&b, &[("mine.md", Some("mine\n"))], "made with git");
    let mine = head(&b);
    // (the journal dropped: nothing of it done; then the sync as any)
    let s = w.sync(&b).unwrap();
    assert_eq!((s.brought, s.sent), (1, 2), "{s:?}");
    assert!(!journal(&b).exists());
    assert_eq!(read(&b.join("mine.md")), "mine\n");
    assert!(
        git2::Repository::open(&b)
            .unwrap()
            .graph_descendant_of(
                Oid::from_str(&head(&b)).unwrap(),
                Oid::from_str(&mine).unwrap()
            )
            .unwrap()
    );
    assert_eq!(status(&b), "");
}
}

both! {
/// A folder become a note at the remote, and a note become a
/// folder, are brought in as git brings them (the removals first); a
/// folder holding a file not committed where a note comes is refused in
/// its own words.
fn a_folder_become_a_note_and_back_are_brought_in() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.commit(&a, &[("Ideas/one.md", Some("one\n"))], "ideas");
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    w.commit(&a, &[("Ideas/one.md", None)], "rm");
    fs::remove_dir(a.join("Ideas")).unwrap();
    w.commit(&a, &[("Ideas", Some("now a note\n"))], "a note");
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    assert_eq!(read(&b.join("Ideas")), "now a note\n");
    assert_eq!(status(&b), "");
    w.commit(&a, &[("Ideas", None)], "rm");
    w.commit(&a, &[("Ideas/two.md", Some("two\n"))], "a folder");
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    assert_eq!(read(&b.join("Ideas/two.md")), "two\n");
    assert_eq!(status(&b), "");
    // a file not committed in the folder: its own words, nothing written
    w.commit(&a, &[("Ideas/two.md", None)], "rm");
    fs::remove_dir(a.join("Ideas")).unwrap();
    w.commit(&a, &[("Ideas", Some("a note again\n"))], "a note");
    w.sync(&a).unwrap();
    write(&b.join("Ideas/mine.md"), "not committed\n");
    let e = w.sync(&b).unwrap_err();
    assert!(
        e.message.contains("holding files not committed"),
        "{}",
        e.message
    );
    assert_eq!(read(&b.join("Ideas/two.md")), "two\n");
}
}

both! {
/// A conflict on a note with a long name: the copy's name is
/// shortened (by whole characters of its stem) to what the disk takes,
/// and the sync goes on.
fn a_long_name_s_conflict_copy_is_shortened_to_fit() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    let name = format!("{} é.md", "Minutes of the weekly meeting".repeat(8));
    assert!(name.len() > 210 && name.len() <= 255, "{}", name.len());
    w.commit(&a, &[(&name, Some("1\n"))], "n");
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    w.commit(&a, &[(&name, Some("one\n"))], "a");
    w.commit(&b, &[(&name, Some("uno\n"))], "b");
    w.sync(&a).unwrap();
    let s = w.sync(&b).unwrap();
    assert_eq!(s.copies.len(), 1, "{s:?}");
    let copy = &s.copies[0].copy;
    assert!(copy.len() <= 255, "{}", copy.len());
    assert!(
        copy.ends_with(" (conflict, b, 2026-12-07 10-00).md"),
        "{copy}"
    );
    assert_eq!(read(&b.join(copy)), "uno\n");
    assert_eq!(read(&b.join(&name)), "one\n");
    // (cut by whole characters)
    // (five bytes of room: two characters of two bytes)
    let n = sync::copy_name("ééééé.md", "d", "t", 25, &|_| false);
    assert_eq!(n, "éé (conflict, d, t).md");
}
}

both! {
/// The remote's branch removed or renamed is said plainly, and
/// no push is tried against what was seen before.
fn a_remote_branch_removed_is_said_plainly() {
    let w = World::new(true);
    let b = w.person("b");
    w.sync(&b).unwrap();
    git(&w.bare, &["branch", "-m", "main", "trunk"]);
    w.commit(&b, &[("b.md", Some("b\n"))], "b");
    for _ in 0..2 {
        let e = w.sync(&b).unwrap_err();
        assert!(
            e.message.contains("has no branch main any more"),
            "{}",
            e.message
        );
    }
    let refs = git(&w.bare, &["for-each-ref", "--format=%(refname)"]);
    assert_eq!(refs.trim(), "refs/heads/trunk");
}
}

both! {
/// At every door: attributes that come in the same sync (the
/// root's file, a folder's, a macro of the root's used in a folder), and
/// those of the repository's own (`info/attributes`,
/// `core.attributesFile`).
fn attributes_are_read_at_every_door() {
    type Door = (&'static str, Vec<(&'static str, &'static str)>);
    let coming: Vec<Door> = vec![
        (
            "root",
            vec![
                (".gitattributes", "*.md filter=lfs\n"),
                ("Report.md", "x\n"),
            ],
        ),
        (
            "folder",
            vec![
                ("sub/.gitattributes", "*.md filter=lfs\n"),
                ("sub/Report.md", "x\n"),
            ],
        ),
        (
            "macro",
            vec![
                (".gitattributes", "[attr]big filter=lfs\n"),
                ("sub/.gitattributes", "*.md big\n"),
                ("sub/Report.md", "x\n"),
            ],
        ),
    ];
    for (door, made) in coming {
        let w = World::new(true);
        let a = w.person("a");
        let b = w.person("b");
        w.sync(&b).unwrap();
        let f: Vec<(&str, Option<&str>)> = made.iter().map(|(p, t)| (*p, Some(*t))).collect();
        w.commit(&a, &f, "lfs");
        w.sync(&a).unwrap();
        let e = w.sync(&b).unwrap_err();
        assert!(e.message.contains("a filter"), "{door}: {}", e.message);
        assert_eq!(files(&b).len(), 1, "{door}");
    }
    for door in ["info/attributes", "core.attributesFile"] {
        let w = World::new(true);
        let a = w.person("a");
        let b = w.person("b");
        w.sync(&b).unwrap();
        if door == "info/attributes" {
            write(&b.join(".git/info/attributes"), "*.md filter=lfs\n");
        } else {
            write(&w.root.join("attributes"), "*.md filter=lfs\n");
            git(
                &b,
                &[
                    "config",
                    "core.attributesFile",
                    w.root.join("attributes").to_str().unwrap(),
                ],
            );
        }
        w.commit(&a, &[("Report.md", Some("x\n"))], "a note");
        w.sync(&a).unwrap();
        let e = w.sync(&b).unwrap_err();
        assert!(e.message.contains("a filter"), "{door}: {}", e.message);
        assert!(!b.join("Report.md").exists(), "{door}");
    }
}
}

both! {
/// Where git would fetch or push elsewhere (several addresses,
/// a push remote of the branch's or the repository's), refused in words;
/// a push remote that is the same remote is git's own place.
fn another_place_git_would_push_to_is_refused_in_words() {
    let w = World::new(true);
    let b = w.person("b");
    git(
        &b,
        &[
            "config",
            "--add",
            "remote.origin.url",
            "ssh://test/second.git",
        ],
    );
    let e = w.sync(&b).unwrap_err();
    assert!(e.message.contains("several addresses"), "{}", e.message);
    git(&b, &["config", "--unset-all", "remote.origin.url"]);
    git(&b, &["config", "remote.origin.url", &w.url()]);
    for key in ["branch.main.pushRemote", "remote.pushDefault"] {
        git(&b, &["config", key, "elsewhere"]);
        let e = w.sync(&b).unwrap_err();
        assert!(
            e.message.contains("another remote (elsewhere"),
            "{key}: {}",
            e.message
        );
        git(&b, &["config", key, "origin"]);
        w.sync(&b).unwrap();
        git(&b, &["config", "--unset", key]);
    }
}
}

both! {
/// J: the person's stop ends a sync at once, in its own words: on the
/// network (a server that trickles for good), nothing believed; while it
/// writes, as a kill: the next Sync now finishes it.
fn the_person_s_stop_ends_a_sync_at_once() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let w = World::new(true);
    let b = w.person("b");
    w.sync(&b).unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let s2 = stop.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(500));
        s2.store(true, Ordering::Relaxed);
    });
    let started = std::time::Instant::now();
    let tracking = git(&b, &["rev-parse", "origin/main"]);
    let e = w
        .sync_through(
            &b,
            &w.connect(Mode::Silent),
            Some(stop),
            &mut |_| false,
        )
        .unwrap_err();
    t.join().unwrap();
    assert_eq!(e.kind, Failed::Stopped);
    assert_eq!(e.message, sync::STOPPED);
    assert!(cfg!(all(target_os = "macos", target_arch = "x86_64")) ||
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(git(&b, &["rev-parse", "origin/main"]), tracking);
    // while it writes
    let (_, b2) = {
        let w2 = World::new(true);
        let p = two_notes_changed_there(&w2);
        let stop = Arc::new(AtomicBool::new(false));
        let s3 = stop.clone();
        let e = w2
            .sync_through(&p.1, &w2.connect(Mode::Ok), Some(stop), &mut |s| {
                if s == SyncStep::Wrote(1) {
                    s3.store(true, Ordering::Relaxed);
                }
                false
            })
            .unwrap_err();
        assert_eq!(e.message, sync::STOPPED_WRITING);
        assert!(found(&p.1).half_way(&journal(&p.1)));
        let s = w2.sync(&p.1).unwrap();
        assert!(s.resumed);
        assert_eq!(
            read(&p.1.join("z.md")),
            "z line 1, changed there\nz line 2\n"
        );
        assert_eq!(status(&p.1), "");
        (w2, p.1)
    };
    let _ = b2;
}
}

both! {
/// Two syncs at once (two Pandas on one library): the loser is
/// refused in Panda's words, not libgit2's.
fn a_sync_under_way_elsewhere_is_said_in_words() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.sync(&b).unwrap();
    w.commit(&a, &[("a.md", Some("a\n"))], "a");
    w.sync(&a).unwrap();
    fs::write(b.join(".git/refs/remotes/origin/main.lock"), "").unwrap();
    let e = w.sync(&b).unwrap_err();
    assert!(
        e.message
            .contains("Another sync of this library is under way"),
        "{}",
        e.message
    );
    fs::remove_file(b.join(".git/refs/remotes/origin/main.lock")).unwrap();
    w.sync(&b).unwrap();
}
}

both! {
/// A link in the library where a file comes (p17): its own words.
fn a_link_where_a_file_comes_is_said_as_a_link() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.commit(&a, &[("notes/x.md", Some("x\n"))], "x");
    w.sync(&a).unwrap();
    w.sync(&b).unwrap();
    w.commit(&a, &[("notes/x.md", Some("x there\n"))], "x");
    w.sync(&a).unwrap();
    let outside = w.root.join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("x.md"), "x\n").unwrap();
    fs::remove_dir_all(b.join("notes")).unwrap();
    crate::test_system::symlink(&outside, b.join("notes"));
    let e = w.sync(&b).unwrap_err();
    assert!(e.message.contains("notes is a link here"), "{}", e.message);
    assert_eq!(read(&outside.join("x.md")), "x\n");
}
}

/// A link made in the git folder while the fetch runs (by a local
/// program; here the stand-in `ssh`) is found just before the
/// remote-tracking branch is written: nothing written through it.
#[test]
fn a_link_made_in_the_git_folder_during_the_fetch_is_found_before_the_write() {
    let w = World::new(true);
    let a = w.person("a");
    let b = w.person("b");
    w.sync(&b).unwrap();
    w.commit(&a, &[("a.md", Some("a\n"))], "a");
    w.sync(&a).unwrap();
    let outside = w.root.join("outside");
    fs::create_dir(&outside).unwrap();
    let logs = b.join(".git/logs/refs/remotes");
    let ssh = stand_in_with(
        &w.root,
        "plant",
        &format!(
            "export MSYS=winsymlinks:nativestrict; if [ ! -L '{l}' ]; then mv '{l}' '{o}/was'; ln -s '{o}' '{l}'; fi",
            l = posix(&logs),
            o = posix(&outside)
        ),
    );
    let e = w
        .sync_through(&b, &Connect::System(ssh), None, &mut |_| false)
        .unwrap_err();
    assert!(e.message.contains("link"), "{}", e.message);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);
}

/// Panda's own SSH's failures, each in words that say what happened and
/// what to do; a changed key never offers to trust it, and GitHub's says
/// where GitHub lists its keys.
#[cfg(feature = "own-ssh")]
#[test]
fn own_ssh_s_failures_say_what_happened_and_what_to_do() {
    use super::ssh::{Failure, HostKey, Outcome};
    let o = Outcome {
        ended: None,
        code: None,
        stderr: String::new(),
        received: 0,
        sent: 0,
        started: true,
        failure: None,
        own: true,
    };
    let key = HostKey {
        host: "github.com".into(),
        port: 22,
        kind: "ssh-ed25519".into(),
        fingerprint: "SHA256:abc".into(),
        key: "ssh-ed25519 AAAA".into(),
    };
    let say = |f: Failure| sync::own_error("github.com", &o, &f);
    let e = say(Failure::Changed {
        seen: key.clone(),
        known: vec!["SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU".into()],
        built_in: true,
    });
    assert_eq!(e.kind, Failed::Refused);
    for w in [
        "not one of the keys Panda knows",
        "Someone may be between",
        "nothing was sent",
        "docs.github.com",
        "a newer Panda",
    ] {
        assert!(e.message.contains(w), "{w}: {}", e.message);
    }
    assert!(!e.message.to_lowercase().contains("trust"), "{}", e.message);
    let e = say(Failure::NewHost(key.clone()));
    assert_eq!((e.kind, e.host), (Failed::NewHost, Some(Box::new(key))));
    let e = say(Failure::Offline("x".into()));
    assert_eq!(e.kind, Failed::Offline);
    let e = say(Failure::Key(
        "The Keychain did not give Panda its key.".into(),
    ));
    assert!(e.message.contains("Keychain"), "{}", e.message);
    let e = say(Failure::Weak {
        what: "cipher".into(),
        theirs: "aes128-cbc".into(),
    });
    assert!(
        e.message.contains("no cipher that Panda accepts"),
        "{}",
        e.message
    );
}

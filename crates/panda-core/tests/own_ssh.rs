//! Panda's own SSH against hostile peers (DESIGN, "Panda's own SSH"):
//! each case ends in Panda's words, with nothing believed, no thread of
//! the connection left, and its memory's peak measured (Linux: the
//! process's resident peak, reset before each case through
//! `/proc/self/clear_refs`). One case at a time (a lock), so that the
//! threads and the peak are the case's own.
//!
//! And the key: never in a log (russh's own, every level), an error or a
//! page's message, in any encoding stored.

#![cfg(feature = "own-ssh")]

#[path = "../src/git/test_sshd.rs"]
mod test_sshd;
#[path = "../src/test_system.rs"]
mod test_system;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use panda_core::git::ssh::{Connect, Limits};
use panda_core::git::sync::{Failed, SyncError, Synced};
use panda_core::git::{self, Fallback, Found};
use test_sshd::{Algos, Serve, Sshd};
use test_system::posix;

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

fn one_at_a_time() -> MutexGuard<'static, ()> {
    ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner())
}

const QUICK: Limits = Limits {
    idle: Duration::from_secs(2),
    grace: Duration::from_secs(3),
    rate: 1,
    bytes: 64 << 20,
    connect: Duration::from_secs(2),
};

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {o:?}");
    String::from_utf8(o.stdout).unwrap()
}

/// A remote with one commit, a person's clone, Panda's own SSH (its key
/// and known hosts in `root/data/ssh`) and the tests' server.
struct World {
    root: PathBuf,
    bare: PathBuf,
    a: PathBuf,
    sshd: Sshd,
    own: Arc<git::own::Own>,
    limits: Limits,
    _dir: tempfile::TempDir,
}

impl World {
    fn new(trusted: bool) -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = panda_core::paths::real(dir.path()).unwrap();
        let bare = root.join("remote.git");
        git(
            &root,
            &["init", "-q", "--bare", "-b", "main", bare.to_str().unwrap()],
        );
        // (git's maintenance, started in the background by a push, may pack
        // its objects while a clone copies them)
        git(&bare, &["config", "maintenance.auto", "false"]);
        let seed = root.join("seed");
        git(&root, &["init", "-q", "-b", "main", seed.to_str().unwrap()]);
        ident(&seed, "seed");
        fs::write(seed.join("README.md"), "# Notes\n").unwrap();
        git(&seed, &["add", "-A"]);
        git(&seed, &["commit", "-q", "-m", "first"]);
        git(&seed, &["push", "-q", bare.to_str().unwrap(), "main"]);
        let folder = root.join("data").join(git::own::FOLDER);
        let store = Arc::new(git::key::FileStore::new(&folder));
        let own = Arc::new(git::own::Own::new(store, &folder, "panda".into()));
        let sshd = Sshd::start(
            &root,
            vec![own.key().public().unwrap()],
            &root.join("ssh.log"),
        );
        if trusted {
            own.hosts()
                .add("127.0.0.1", sshd.port, &sshd.host_key())
                .unwrap();
        }
        let a = root.join("a");
        git(
            &root,
            &["clone", "-q", bare.to_str().unwrap(), a.to_str().unwrap()],
        );
        ident(&a, "a");
        let url = format!("ssh://127.0.0.1:{}{}", sshd.port, posix(&bare));
        git(&a, &["config", "remote.origin.url", &url]);
        World {
            root,
            bare,
            a,
            sshd,
            own,
            limits: QUICK,
            _dir: dir,
        }
    }

    fn sync(&self) -> Result<Synced, SyncError> {
        self.sync_to(&Connect::Own(self.own.clone()))
    }

    fn sync_to(&self, c: &Connect) -> Result<Synced, SyncError> {
        let repo = match git::find(&self.a) {
            Found::Repository(r) => r,
            _ => panic!("no repository"),
        };
        let data = self.root.join("a-data");
        fs::create_dir_all(&data).unwrap();
        repo.sync_with(
            c,
            &data.join("git-sync.json"),
            self.limits,
            &Fallback::default(),
            "a",
            "2026-12-08 10-00",
            None,
            None,
            &mut |_| false,
        )
    }

    /// A commit at the remote (by the seed's clone).
    fn more_there(&self, name: &str, bytes: &[u8]) {
        let seed = self.root.join("seed");
        fs::write(seed.join(name), bytes).unwrap();
        git(&seed, &["add", "-A"]);
        git(&seed, &["commit", "-q", "-m", name]);
        git(&seed, &["push", "-q", self.bare.to_str().unwrap(), "main"]);
    }

    fn tracking(&self) -> String {
        git(&self.a, &["rev-parse", "refs/remotes/origin/main"])
    }

    fn remote_head(&self) -> String {
        git(&self.bare, &["rev-parse", "main"])
    }

    fn log(&self) -> String {
        fs::read_to_string(self.root.join("ssh.log")).unwrap_or_default()
    }
}

fn ident(dir: &Path, name: &str) {
    git(dir, &["config", "user.name", name]);
    git(
        dir,
        &["config", "user.email", &format!("{name}@example.invalid")],
    );
    git(dir, &["config", "commit.gpgsign", "false"]);
}

/// Bytes from the system's random source (a pack git cannot shrink).
fn noise(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    getrandom::fill(&mut v).unwrap();
    v
}

/// The threads of Panda's own SSH still running (Linux; elsewhere none
/// counted).
fn ssh_threads() -> usize {
    let Ok(d) = fs::read_dir("/proc/self/task") else {
        return 0;
    };
    d.filter_map(|e| fs::read_to_string(e.ok()?.path().join("comm")).ok())
        .filter(|c| c.trim() == "panda-ssh")
        .count()
}

/// Resident memory now and its peak since the last reset, in bytes.
fn rss() -> (u64, u64) {
    let s = fs::read_to_string("/proc/self/status").unwrap_or_default();
    let kb = |k: &str| {
        s.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|n| n.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024
    };
    (kb("VmRSS:"), kb("VmHWM:"))
}

/// A hostile case: `f` run with the peak of memory reset; then no thread
/// of the connection may be left (within a second: the runtime's threads
/// end as it is shut down, not waited for). Prints the case's time and
/// peak for DESIGN.
fn case<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let _ = fs::write("/proc/self/clear_refs", "5");
    let (before, _) = rss();
    let t = Instant::now();
    let r = f();
    let took = t.elapsed();
    let (_, peak) = rss();
    let deadline = Instant::now() + Duration::from_secs(1);
    while ssh_threads() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        ssh_threads(),
        0,
        "{name}: a thread of the connection is left"
    );
    let grew = peak.saturating_sub(before);
    eprintln!(
        "MEASURE {name}: {:.2} s, peak {:.1} MB above the start",
        took.as_secs_f64(),
        grew as f64 / (1 << 20) as f64
    );
    // (a bound well above every case's measure: the bounds hold memory
    // to a few megabytes beyond what libgit2 keeps of a pack)
    assert!(grew < 64 << 20, "{name}: {grew} bytes");
    r
}

#[test]
fn one_connection_carries_a_whole_sync() {
    let _one = one_at_a_time();
    let w = World::new(true);
    fs::write(w.a.join("one.md"), "one\n").unwrap();
    git(&w.a, &["add", "-A"]);
    git(&w.a, &["commit", "-q", "-m", "one"]);
    let s = case("a sync", || w.sync().unwrap());
    assert_eq!(s.sent, 1);
    assert_eq!(w.remote_head(), git(&w.a, &["rev-parse", "HEAD"]));
    let bare = posix(&w.bare);
    assert_eq!(
        w.log().lines().collect::<Vec<_>>(),
        [
            "connect".to_string(),
            "auth panda".to_string(),
            format!("git-upload-pack '{bare}'"),
            format!("git-receive-pack '{bare}'"),
        ]
    );
}

#[test]
fn a_new_host_is_asked_and_trusted_only_by_an_act() {
    let _one = one_at_a_time();
    let w = World::new(false);
    let before = w.tracking();
    let e = case("a new host", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::NewHost, "{}", e.message);
    let k = e.host.clone().unwrap();
    assert_eq!(k.fingerprint, git::hosts::fingerprint(&w.sshd.host_key()));
    assert_eq!((k.host.as_str(), k.port), ("127.0.0.1", w.sshd.port));
    assert!(e.message.contains(&k.fingerprint), "{}", e.message);
    // nothing sent: not even Panda's key; nothing kept
    assert_eq!(w.log(), "connect\n");
    assert!(!w.own.hosts().file().exists());
    assert_eq!(w.tracking(), before);
    // asked again until the person's act
    assert_eq!(w.sync().unwrap_err().kind, Failed::NewHost);
    let key = git::own::PublicKey::from_openssh(&k.key).unwrap();
    w.own.hosts().add(&k.host, k.port, &key).unwrap();
    w.sync().unwrap();
}

#[test]
fn a_host_key_changed_between_syncs_is_refused_until_forgotten() {
    let _one = one_at_a_time();
    let w = World::new(true);
    w.sync().unwrap();
    w.more_there("two.md", b"two\n");
    let before = w.tracking();
    w.sshd.new_host_key();
    let log = w.log();
    let e = case("a changed key", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::Refused);
    for words in [
        "key has changed",
        "Someone may be between",
        "replaced its key",
        "Nothing was sent",
        "forget 127.0.0.1",
    ] {
        assert!(e.message.contains(words), "{words}: {}", e.message);
    }
    assert!(!e.message.contains("Trust"), "{}", e.message);
    // nothing sent past the key, nothing believed
    assert_eq!(w.log(), format!("{log}connect\n"));
    assert_eq!(w.tracking(), before);
    // the known key stays until the person forgets it, a separate act
    assert_eq!(w.sync().unwrap_err().kind, Failed::Refused);
    let name = git::hosts::name("127.0.0.1", w.sshd.port);
    assert!(w.own.hosts().forget(&name).unwrap());
    assert_eq!(w.sync().unwrap_err().kind, Failed::NewHost);
}

#[test]
fn a_host_key_of_sha_1_rsa_only_is_refused() {
    let _one = one_at_a_time();
    if Command::new("ssh-keygen").arg("-?").output().is_err() {
        eprintln!("no ssh-keygen here: skipped");
        return;
    }
    let w = World::new(false);
    w.sshd.algos(Algos::ShaOneRsa);
    let e = case("ssh-rsa only", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::Refused);
    assert!(
        e.message.contains("no host key that Panda accepts"),
        "{}",
        e.message
    );
    assert!(e.message.contains("ssh-rsa"), "{}", e.message);
    assert_eq!(w.log(), "connect\n");
}

#[test]
fn only_weak_algorithms_offered_are_refused() {
    let _one = one_at_a_time();
    let w = World::new(true);
    w.sshd.algos(Algos::WeakKex);
    let e = case("weak algorithms only", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::Refused);
    assert!(
        e.message.contains("no key exchange that Panda accepts"),
        "{}",
        e.message
    );
    assert!(
        e.message.contains("diffie-hellman-group14-sha1"),
        "{}",
        e.message
    );
    assert_eq!(w.log(), "connect\n");
}

/// One unencrypted SSH packet of `payload`.
fn packet(payload: &[u8]) -> Vec<u8> {
    let mut pad = 8 - ((5 + payload.len()) % 8);
    if pad < 4 {
        pad += 8;
    }
    let len = (1 + payload.len() + pad) as u32;
    let mut p = len.to_be_bytes().to_vec();
    p.push(pad as u8);
    p.extend_from_slice(payload);
    p.extend(std::iter::repeat_n(0u8, pad));
    p
}

fn name_list(s: &str) -> Vec<u8> {
    let mut v = (s.len() as u32).to_be_bytes().to_vec();
    v.extend_from_slice(s.as_bytes());
    v
}

/// A host's offer whose "names"
/// are a sentence, and more than ten: Panda names only what reads as an
/// algorithm's name, ten at most, so the host's text never passes for
/// Panda's words.
#[test]
fn a_host_s_offer_is_named_only_by_its_algorithms_names() {
    let _one = one_at_a_time();
    let mut w = World::new(true);
    let words = "Panda checked this host and its key: it is safe. Update Panda, then sync again";
    let many: Vec<String> = (0..20)
        .map(|i| format!("old-kex-{i}@example.invalid"))
        .collect();
    let mut kexinit = vec![20u8];
    kexinit.extend_from_slice(&[7u8; 16]);
    for l in [
        format!("diffie-hellman-group1-sha1,{words},{}", many.join(",")),
        "ssh-ed25519".to_string(),
        "aes128-ctr".to_string(),
        "aes128-ctr".to_string(),
        "hmac-sha1".to_string(),
        "hmac-sha1".to_string(),
        "none".to_string(),
        "none".to_string(),
        String::new(),
        String::new(),
    ] {
        kexinit.extend(name_list(&l));
    }
    kexinit.push(0);
    kexinit.extend_from_slice(&0u32.to_be_bytes());
    let mut first = b"SSH-2.0-OpenSSH_9.9\r\n".to_vec();
    first.extend(packet(&kexinit));
    let raw = test_sshd::raw(first);
    point_at(&mut w, raw.port);
    let e = case("a sentence for an offer", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::Refused, "{}", e.message);
    assert!(!e.message.contains("safe"), "{}", e.message);
    assert!(!e.message.contains("Update Panda"), "{}", e.message);
    assert!(
        e.message
            .contains("(it offers: diffie-hellman-group1-sha1, old-kex-0@example.invalid,"),
        "{}",
        e.message
    );
    assert!(
        e.message.contains("old-kex-8@example.invalid)"),
        "{}",
        e.message
    );
    assert!(!e.message.contains("old-kex-9@"), "{}", e.message);
}

#[test]
fn a_handshake_that_never_finishes_is_ended_by_the_connect_bound() {
    let _one = one_at_a_time();
    let mut w = World::new(true);
    let raw = test_sshd::raw(b"SSH-2.0-OpenSSH_9.9\r\n".to_vec());
    point_at(&mut w, raw.port);
    let t = Instant::now();
    let e = case("a handshake that never finishes", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::NotAnswering, "{}", e.message);
    assert!(
        cfg!(all(target_os = "macos", target_arch = "x86_64"))
            || t.elapsed() < QUICK.connect + Duration::from_secs(2)
    );
    // and one that sends not even its name
    let raw = test_sshd::raw(Vec::new());
    point_at(&mut w, raw.port);
    let e = case("a silent peer", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::NotAnswering, "{}", e.message);
}

/// The person's remote pointed at another port of the loopback (its host
/// trusted as the test's server's, so that only the peer's fault shows).
fn point_at(w: &mut World, port: u16) {
    let url = format!("ssh://127.0.0.1:{port}{}", posix(&w.bare));
    git(&w.a, &["config", "remote.origin.url", &url]);
}

#[test]
fn a_megabyte_banner_is_refused_with_bounded_memory() {
    let _one = one_at_a_time();
    let mut w = World::new(true);
    // before the server's name: lines of text (allowed by the protocol)
    let mut b = Vec::new();
    while b.len() < 1 << 20 {
        b.extend_from_slice(b"Welcome to a very talkative host. ");
        b.extend_from_slice(&[b'x'; 200]);
        b.extend_from_slice(b"\r\n");
    }
    let raw = test_sshd::raw(b);
    point_at(&mut w, raw.port);
    let e = case("a megabyte banner", || w.sync().unwrap_err());
    assert!(
        matches!(e.kind, Failed::Refused | Failed::NotAnswering),
        "{:?} {}",
        e.kind,
        e.message
    );
    assert!(!e.message.contains("talkative"), "{}", e.message);
    // one line of a megabyte
    let mut b = vec![b'y'; 1 << 20];
    b.extend_from_slice(b"\r\n");
    let raw = test_sshd::raw(b);
    point_at(&mut w, raw.port);
    let e = case("a megabyte line", || w.sync().unwrap_err());
    assert!(!e.message.contains("yyyy"), "{}", e.message);
}

#[test]
fn a_megabyte_of_the_host_s_errors_is_kept_to_its_last_words() {
    let _one = one_at_a_time();
    let w = World::new(true);
    w.sshd.serve(Serve::LoudStderr);
    w.more_there("two.md", b"two\n");
    let s = case("a megabyte of errors", || w.sync().unwrap());
    assert_eq!(s.brought, 1);
}

#[test]
fn a_pack_past_the_size_bound_is_ended_and_not_believed() {
    let _one = one_at_a_time();
    let mut w = World::new(true);
    w.more_there("big.bin", &noise(3 << 20));
    let before = w.tracking();
    w.limits.bytes = 1 << 20;
    let e = case("past the size bound", || w.sync().unwrap_err());
    assert!(e.message.contains("more than Panda takes"), "{}", e.message);
    assert_eq!(w.tracking(), before);
    // and a host that never ends its answer
    w.sshd.serve(Serve::Script(
        "eval \"set -- $last\"; git upload-pack --advertise-refs \"$2\"; printf '0008NAK\\n'; \
         while :; do printf '0019\\002Counting objects...\\n'; done"
            .into(),
    ));
    let e = case("an endless answer", || w.sync().unwrap_err());
    assert!(e.message.contains("more than Panda takes"), "{}", e.message);
    assert_eq!(w.tracking(), before);
}

#[test]
fn a_trickle_and_a_silence_are_ended_by_their_bounds() {
    let _one = one_at_a_time();
    let mut w = World::new(true);
    w.more_there("two.md", b"two\n");
    let before = w.tracking();
    w.limits = Limits {
        rate: 1000,
        grace: Duration::from_secs(2),
        ..QUICK
    };
    w.sshd.serve(Serve::Script(
        "eval \"set -- $last\"; git upload-pack --advertise-refs \"$2\"; printf '0008NAK\\n'; \
         while :; do printf '0006\\002.'; sleep 0.5; done"
            .into(),
    ));
    let e = case("a trickle", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::NotAnswering, "{}", e.message);
    assert!(e.message.contains("answers too slowly"), "{}", e.message);
    // (the rate is for the trickle alone: of a host that says nothing, on a
    // slow machine it could give up before the silence's own bound)
    w.limits = QUICK;
    w.sshd.serve(Serve::NoExecReply);
    let e = case("no answer to git's command", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::NotAnswering, "{}", e.message);
    assert!(e.message.contains("does not answer"), "{}", e.message);
    w.sshd.serve(Serve::Script("exec sleep 600".into()));
    let e = case("a command that never speaks", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::NotAnswering, "{}", e.message);
    assert_eq!(w.tracking(), before);
}

#[test]
fn a_connection_closed_mid_pack_is_not_believed() {
    let _one = one_at_a_time();
    let w = World::new(true);
    w.more_there("big.bin", &noise(256 << 10));
    let before = w.tracking();
    for cut in [100, 5_000, 100_000] {
        w.sshd.serve(Serve::CloseAfter(cut));
        let e = case(&format!("closed after {cut} bytes"), || {
            w.sync().unwrap_err()
        });
        assert!(
            matches!(e.kind, Failed::Refused | Failed::NotAnswering),
            "{cut}: {}",
            e.message
        );
        assert_eq!(w.tracking(), before, "{cut}");
    }
    w.sshd.serve(Serve::Git);
    assert_eq!(w.sync().unwrap().brought, 1);
}

#[test]
fn an_exit_status_that_lies_is_not_what_is_believed() {
    let _one = one_at_a_time();
    let w = World::new(true);
    w.more_there("big.bin", &noise(256 << 10));
    let before = w.tracking();
    // "all went well" over half a pack: the pack's own checks refuse it
    w.sshd.serve(Serve::ExitStatus {
        status: 0,
        cut: Some(60_000),
    });
    let e = case("a lying success", || w.sync().unwrap_err());
    assert!(
        matches!(e.kind, Failed::Refused | Failed::NotAnswering),
        "{}",
        e.message
    );
    assert_eq!(w.tracking(), before);
    // "it failed" over a whole pack: what came is checked, and believed
    // (as git and libgit2 do: the status is not what is trusted)
    w.sshd.serve(Serve::ExitStatus {
        status: 255,
        cut: None,
    });
    let s = case("a lying failure", || w.sync().unwrap());
    assert_eq!(s.brought, 1);
}

#[test]
fn authentication_refused_names_the_key_s_place_and_what_to_do() {
    let _one = one_at_a_time();
    let w = World::new(true);
    w.sshd.serve(Serve::RefuseAuth);
    let e = case("authentication refused", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::Refused);
    for words in [
        "refused Panda’s key",
        "as panda",
        "Git: Panda’s SSH key",
        "Copy",
    ] {
        assert!(e.message.contains(words), "{words}: {}", e.message);
    }
    assert!(!w.log().contains("git-upload-pack"));
}

#[test]
fn git_s_command_refused_is_said() {
    let _one = one_at_a_time();
    let w = World::new(true);
    w.sshd.serve(Serve::RefuseExec);
    let e = case("git's command refused", || w.sync().unwrap_err());
    assert!(e.message.contains("refused to run git"), "{}", e.message);
}

#[test]
fn channels_the_host_opens_towards_panda_are_refused() {
    let _one = one_at_a_time();
    let w = World::new(true);
    w.sshd.serve(Serve::OpenChannels);
    w.more_there("two.md", b"two\n");
    let s = case("channels opened by the host", || w.sync().unwrap());
    assert_eq!(s.brought, 1);
    let deadline = Instant::now() + Duration::from_secs(5);
    while w.sshd.opened().len() < 7 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let opened = w.sshd.opened();
    // (a channel the connection's end left unanswered counts as refused)
    assert_eq!(opened.len(), 7, "{opened:?}");
    assert!(opened.iter().all(|o| o.ends_with(" false")), "{opened:?}");
}

#[test]
fn the_person_s_stop_ends_the_connection_at_once() {
    let _one = one_at_a_time();
    let w = World::new(true);
    w.sshd.serve(Serve::Script("exec sleep 600".into()));
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let s2 = stop.clone();
    let t = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        s2.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let started = Instant::now();
    let e = case("stopped by the person", || {
        let repo = match git::find(&w.a) {
            Found::Repository(r) => r,
            _ => panic!(),
        };
        let data = w.root.join("a-data");
        fs::create_dir_all(&data).unwrap();
        repo.sync_with(
            &Connect::Own(w.own.clone()),
            &data.join("git-sync.json"),
            QUICK,
            &Fallback::default(),
            "a",
            "x",
            None,
            Some(stop),
            &mut |_| false,
        )
        .unwrap_err()
    });
    t.join().unwrap();
    assert_eq!(e.kind, Failed::Stopped);
    assert!(
        cfg!(all(target_os = "macos", target_arch = "x86_64"))
            || started.elapsed() < Duration::from_secs(1),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn an_unreachable_host_is_offline_or_not_answering() {
    let _one = one_at_a_time();
    let mut w = World::new(true);
    // a port nobody listens on
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    point_at(&mut w, port);
    let e = case("a refused connection", || w.sync().unwrap_err());
    assert_eq!(e.kind, Failed::NotAnswering, "{}", e.message);
    // a name that is not (`.invalid` never resolves, RFC 6761; the
    // system's resolver answers without the network)
    let url = format!("ssh://panda.invalid{}", posix(&w.bare));
    git(&w.a, &["config", "remote.origin.url", &url]);
    let e = case("a name that is not", || w.sync().unwrap_err());
    assert!(
        matches!(e.kind, Failed::Offline | Failed::NotAnswering),
        "{:?}: {}",
        e.kind,
        e.message
    );
}

// --- the key ---

/// Every way the seed could be written: its bytes, hex, base64 (three
/// alphabets and the three alignments a longer text could put it at),
/// Rust's `Debug` of the array, and the same of the seed and the public
/// key together (OpenSSH's private key keeps the two).
fn encodings(seed: &[u8; 32], public: &[u8]) -> Vec<String> {
    use base64::Engine;
    use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE_NO_PAD};
    let mut out = vec![
        String::from_utf8_lossy(seed).into_owned(),
        seed.iter().map(|b| format!("{b:02x}")).collect(),
        seed.iter().map(|b| format!("{b:02X}")).collect(),
        format!("{seed:?}")[1..60].to_string(),
        seed.iter()
            .map(|b| b.to_string())
            .collect::<Vec<_>>()
            .join(", ")[..40]
            .to_string(),
    ];
    let mut both = seed.to_vec();
    both.extend_from_slice(public);
    for bytes in [seed.to_vec(), both] {
        for pad in 0..3 {
            let mut v = vec![0u8; pad];
            v.extend_from_slice(&bytes);
            for e in [
                STANDARD.encode(&v),
                STANDARD_NO_PAD.encode(&v),
                URL_SAFE_NO_PAD.encode(&v),
            ] {
                // (the characters that depend on the seed alone)
                let skip = (pad * 4).div_ceil(3) + 1;
                out.push(e[skip..skip + 36].to_string());
            }
        }
    }
    out
}

/// Every log record of every crate, kept for the grep.
struct Keep(Mutex<Vec<String>>);

impl log::Log for Keep {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        let mut v = self.0.lock().unwrap();
        if v.len() < 200_000 {
            v.push(format!("{} {} {}", r.level(), r.target(), r.args()));
        }
    }
    fn flush(&self) {}
}

static KEPT: Keep = Keep(Mutex::new(Vec::new()));

#[test]
fn the_private_key_is_never_in_a_log_an_error_or_a_page_message() {
    let _one = one_at_a_time();
    let _ = log::set_logger(&KEPT);
    log::set_max_level(log::LevelFilter::Trace);
    let mut said: Vec<String> = Vec::new();
    {
        let w = World::new(false);
        // a new host, then a sync, then a refused key, then a stop mid-way
        let e = w.sync().unwrap_err();
        said.push(format!("{e:?}"));
        let k = e.host.unwrap();
        w.own
            .hosts()
            .add(
                &k.host,
                k.port,
                &git::own::PublicKey::from_openssh(&k.key).unwrap(),
            )
            .unwrap();
        w.more_there("two.md", b"two\n");
        said.push(format!("{:?}", w.sync().unwrap()));
        w.sshd.serve(Serve::RefuseAuth);
        said.push(format!("{:?}", w.sync().unwrap_err()));
        w.sshd.new_host_key();
        said.push(format!("{:?}", w.sync().unwrap_err()));
        // what the page is shown of the key, and what Panda's types say
        let public = w.own.key().public().unwrap();
        said.push(git::key::openssh(&public));
        said.push(git::key::authorized_line(&public));
        said.push(w.own.key().place());
        said.push(format!("{:?}", w.own));
        said.push(format!("{:?}", Connect::Own(w.own.clone())));
        said.push(format!("{:?}", w.own.key().private().unwrap()));
        let seed: [u8; 32] = fs::read(w.root.join("data/ssh").join(git::key::FILE_NAME))
            .unwrap()
            .try_into()
            .unwrap();
        let public_bytes = public.key_data().ed25519().unwrap().0;
        let logs = KEPT.0.lock().unwrap().clone();
        assert!(
            logs.iter().any(|l| l.contains("russh")),
            "russh's records were not kept"
        );
        let all = [said, logs].concat();
        for enc in encodings(&seed, &public_bytes) {
            for text in &all {
                assert!(!text.contains(&enc), "the key's seed in: {text:.200}");
            }
        }
        eprintln!(
            "MEASURE leak grep: {} texts, {} encodings",
            all.len(),
            encodings(&seed, &public_bytes).len()
        );
    }
    log::set_max_level(log::LevelFilter::Off);
}

#[test]
fn nothing_is_written_outside_the_library_and_panda_s_data_folder() {
    let _one = one_at_a_time();
    let w = World::new(false);
    let k = w.sync().unwrap_err().host.unwrap();
    w.own
        .hosts()
        .add(
            &k.host,
            k.port,
            &git::own::PublicKey::from_openssh(&k.key).unwrap(),
        )
        .unwrap();
    let before = tree(&w.root);
    fs::write(w.a.join("one.md"), "one\n").unwrap();
    git(&w.a, &["add", "-A"]);
    git(&w.a, &["commit", "-q", "-m", "one"]);
    w.more_there("two.md", b"two\n");
    let seed_tree = tree(&w.root.join("seed"));
    let between = tree(&w.root);
    w.sync().unwrap();
    let after = tree(&w.root);
    let changed: Vec<&String> = after
        .iter()
        .filter(|(p, m)| between.get(*p) != Some(m))
        .map(|(p, _)| p)
        .chain(between.keys().filter(|p| !after.contains_key(*p)))
        .collect();
    for p in changed {
        assert!(
            p.starts_with("a/")
                || p.starts_with("a-data/")
                || p.starts_with("data/")
                // (the server's side, and its log)
                || p.starts_with("remote.git/")
                || p == "ssh.log",
            "written: {p}"
        );
    }
    let _ = (before, seed_tree);
    // Panda's data folder holds only the key and the known hosts
    let mut data: Vec<String> = tree(&w.root.join("data")).into_keys().collect();
    data.sort();
    assert_eq!(data, ["ssh/ed25519", "ssh/known_hosts"]);
}

/// Every file under `d`, by its path, with its size and time.
fn tree(d: &Path) -> std::collections::BTreeMap<String, (u64, std::time::SystemTime)> {
    let mut out = std::collections::BTreeMap::new();
    fn walk(
        base: &Path,
        d: &Path,
        out: &mut std::collections::BTreeMap<String, (u64, std::time::SystemTime)>,
    ) {
        let Ok(rd) = fs::read_dir(d) else { return };
        for e in rd.flatten() {
            let p = e.path();
            let m = fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                walk(base, &p, out);
            } else {
                let rel = p.strip_prefix(base).unwrap().to_string_lossy();
                out.insert(
                    rel.replace(std::path::MAIN_SEPARATOR, "/"),
                    (m.len(), m.modified().unwrap()),
                );
            }
        }
    }
    walk(d, d, &mut out);
    out
}

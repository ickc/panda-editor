//! The hosts Panda's own SSH knows (DESIGN, "Git in Panda", "Panda's
//! own SSH"): a host's key is trusted on first use, by the person's act
//! after its fingerprint is shown (never silently), and kept in a file of
//! Panda's data folder (`known_hosts`, OpenSSH's form, never the library,
//! never `~/.ssh/known_hosts`); GitHub's keys are built in. A host whose
//! key is not the one kept is refused, and only a separate act in the
//! key's place ("Forget") lets a new key be trusted: never "accept anyway"
//! in the same breath, as OpenSSH refuses a changed key until its line is
//! removed by hand.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use russh::keys::{HashAlg, PublicKey};

/// GitHub's SSH host keys, from its published list (`api.github.com/meta`,
/// `ssh_keys`; their fingerprints are on GitHub's page "GitHub's SSH key
/// fingerprints"). Its ECDSA key is left out: Panda's client takes no
/// ECDSA host key. Checked against GitHub's list by
/// `scripts/github-host-keys.mjs` (with each release and each libgit2 or
/// russh bump); a key GitHub replaces is refused until a Panda with the
/// new one (the words say so).
pub const GITHUB_KEYS: &[&str] = &[
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl",
    "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABgQCj7ndNxQowgcQnjshcLrqPEiiphnt+VTTvDP6mHBL9j1aNUkY4Ue1gvwnGLVlOhGeYrnZaMgRK6+PKCUXaDbC7qtbW8gIkhL7aGCsOr/C56SJMy/BCZfxd1nWzAOxSDPgVsmerOBYfNqltV9/hWCqBywINIR+5dIg6JTJ72pcEpEjcYgXkE2YEFXV1JHnsKgbLWNlhScqb2UmyRkQyytRLtL+38TGxkxCflmO+5Z8CSSNY7GidjMIZ7Q4zMjA2n1nGrlTDkzwDCsw+wqFPGQA179cnfGWOWRVruj16z6XyvxvjJwbz0wQZ75XK5tKSb7FNyeIEs4TT4jk+S4dhPeAUC5y+bDYirYgM4GC7uEnztnZyaVWQ7B381AK4Qdrwt51ZqExKbQpTUNn+EjqoTwvqNj4kqx5QUCI0ThS/YkOxJCXmPUWZbhjpCg56i+2aB6CmK2JGhn57K5mj0MNdBXA4/WnwH6XoPWJzK5Nyu2zB3nAZp+S5hpQs+p1vN1/wsjk=",
];

/// The names GitHub's keys are built in for: its SSH host, and the same
/// over port 443 (GitHub's own way through a firewall).
pub const GITHUB_HOSTS: &[(&str, u16)] = &[("github.com", 22), ("ssh.github.com", 443)];

/// GitHub's page of its keys' fingerprints, for the words.
pub use super::sync::GITHUB_KEYS_PAGE as GITHUB_PAGE;

/// The largest `known_hosts` read (a person's list of hosts is a few
/// lines; past this, the file is not Panda's).
pub const FILE_MAX: u64 = 1 << 20;

pub use super::ssh::HostKey;

/// `key` as the person is shown it, for `host` at `port`.
pub fn host_key(host: &str, port: u16, key: &PublicKey) -> HostKey {
    let mut k = key.clone();
    k.set_comment("");
    HostKey {
        host: host.to_string(),
        port,
        kind: key.algorithm().as_str().to_string(),
        fingerprint: fingerprint(key),
        key: k.to_openssh().unwrap_or_default(),
    }
}

/// A known host, for the key's place.
pub use super::sync::KnownHost as Known;

/// OpenSSH's fingerprint of `key`.
pub fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

/// What a host's key is to Panda.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The host is known with this key.
    Known,
    /// The host is not known: the person is asked, with its fingerprint.
    New,
    /// The host is known with other keys: refused.
    Changed {
        /// The fingerprints Panda knows for it.
        known: Vec<String>,
        /// Built in (GitHub's): only a newer Panda knows a new one.
        built_in: bool,
    },
}

/// A host's name as Panda keeps and compares it: in lower case, one
/// trailing dot dropped (`github.com.` is DNS's fully qualified spelling
/// of `github.com`, the same host).
fn plain(host: &str) -> String {
    let host = host.to_ascii_lowercase();
    match host.strip_suffix('.') {
        Some(h) if !h.is_empty() => h.to_string(),
        _ => host,
    }
}

/// OpenSSH's name of a host in `known_hosts`: `host`, or `[host]:port`.
pub fn name(host: &str, port: u16) -> String {
    let host = plain(host);
    if port == 22 {
        host
    } else {
        format!("[{host}]:{port}")
    }
}

/// GitHub's keys, if `host` and `port` are GitHub's.
pub fn built_in(host: &str, port: u16) -> Option<Vec<PublicKey>> {
    let host = plain(host);
    GITHUB_HOSTS
        .iter()
        .any(|(h, p)| *h == host && *p == port)
        .then(|| {
            GITHUB_KEYS
                .iter()
                .filter_map(|l| PublicKey::from_openssh(l).ok())
                .collect()
        })
}

/// The hosts kept in a file of Panda's data folder.
pub struct KnownHosts {
    file: PathBuf,
    /// Writes one at a time (two first connections at once).
    writing: Mutex<()>,
}

impl KnownHosts {
    pub fn new(file: PathBuf) -> KnownHosts {
        KnownHosts {
            file,
            writing: Mutex::new(()),
        }
    }

    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The file's entries: `(name, key)`. A line Panda cannot read is
    /// skipped (it names no host Panda trusts).
    fn read(&self) -> Vec<(String, PublicKey)> {
        let Ok(m) = fs::symlink_metadata(&self.file) else {
            return Vec::new();
        };
        if !m.is_file() || m.len() > FILE_MAX {
            return Vec::new();
        }
        let mut text = String::new();
        if fs::File::open(&self.file)
            .and_then(|f| f.take(FILE_MAX).read_to_string(&mut text))
            .is_err()
        {
            return Vec::new();
        }
        text.lines()
            .filter_map(|l| {
                let l = l.trim();
                if l.is_empty() || l.starts_with('#') {
                    return None;
                }
                let (name, key) = l.split_once(' ')?;
                let key = PublicKey::from_openssh(key.trim()).ok()?;
                Some((name.to_string(), key))
            })
            .collect()
    }

    /// The keys Panda knows for `host` at `port`, and whether they are
    /// built in; empty: not known.
    pub fn keys(&self, host: &str, port: u16) -> (Vec<PublicKey>, bool) {
        if let Some(k) = built_in(host, port) {
            return (k, true);
        }
        let n = name(host, port);
        (
            self.read()
                .into_iter()
                .filter(|(m, _)| *m == n)
                .map(|(_, k)| k)
                .collect(),
            false,
        )
    }

    /// What `key` is for `host` at `port`.
    pub fn verdict(&self, host: &str, port: u16, key: &PublicKey) -> Verdict {
        let (known, built_in) = self.keys(host, port);
        if known.is_empty() {
            return Verdict::New;
        }
        if known.iter().any(|k| k.key_data() == key.key_data()) {
            return Verdict::Known;
        }
        Verdict::Changed {
            known: known.iter().map(fingerprint).collect(),
            built_in,
        }
    }

    /// `key` kept for `host` at `port` (the person's act, after its
    /// fingerprint was shown). Refused for a host built in, or one known
    /// with another key (forgotten first, by another act).
    pub fn add(&self, host: &str, port: u16, key: &PublicKey) -> Result<(), String> {
        let _w = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        match self.verdict(host, port, key) {
            Verdict::Known => return Ok(()),
            Verdict::Changed { built_in: true, .. } => {
                return Err(format!(
                    "{host}'s keys are built into Panda: they are not changed here."
                ));
            }
            Verdict::Changed { .. } => {
                return Err(format!(
                    "Panda knows another key for {host}: forget it first, in Panda's SSH key."
                ));
            }
            Verdict::New => {}
        }
        let mut k = key.clone();
        k.set_comment("");
        let line = format!(
            "{} {}\n",
            name(host, port),
            k.to_openssh().map_err(|e| e.to_string())?
        );
        let mut lines: Vec<String> = self
            .read()
            .into_iter()
            .filter_map(|(n, k)| Some(format!("{n} {}\n", k.to_openssh().ok()?)))
            .collect();
        lines.push(line);
        self.write(&lines.concat())
    }

    /// `host` (its name as [`KnownHosts::list`] gives it) no longer known:
    /// its next connection asks again. Whether it was known.
    pub fn forget(&self, listed: &str) -> Result<bool, String> {
        let _w = self.writing.lock().unwrap_or_else(|e| e.into_inner());
        let all = self.read();
        let kept: Vec<String> = all
            .iter()
            .filter(|(n, _)| n != listed)
            .filter_map(|(n, k)| Some(format!("{n} {}\n", k.to_openssh().ok()?)))
            .collect();
        if kept.len() == all.len() {
            return Ok(false);
        }
        self.write(&kept.concat())?;
        Ok(true)
    }

    /// Every known host: GitHub's, then the file's.
    pub fn list(&self) -> Vec<Known> {
        let mut out: Vec<Known> = GITHUB_HOSTS
            .iter()
            .flat_map(|(h, p)| {
                built_in(h, *p)
                    .unwrap_or_default()
                    .into_iter()
                    .map(move |k| Known {
                        name: name(h, *p),
                        kind: k.algorithm().as_str().to_string(),
                        fingerprint: fingerprint(&k),
                        built_in: true,
                    })
            })
            .collect();
        out.extend(self.read().into_iter().map(|(n, k)| Known {
            name: n,
            kind: k.algorithm().as_str().to_string(),
            fingerprint: fingerprint(&k),
            built_in: false,
        }));
        out
    }

    /// The file written whole: a temporary beside it, flushed, renamed.
    fn write(&self, text: &str) -> Result<(), String> {
        let words = |e: std::io::Error| {
            format!(
                "Panda's list of known hosts could not be written ({}): {e}.",
                self.file.display()
            )
        };
        if let Some(d) = self.file.parent() {
            super::key::private_folder(d).map_err(words)?;
        }
        let tmp = self
            .file
            .with_file_name(format!(".known_hosts.{}.tmp", std::process::id()));
        let _ = fs::remove_file(&tmp);
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
            .map_err(words)?;
        f.write_all(text.as_bytes())
            .and_then(|()| f.sync_all())
            .map_err(words)?;
        drop(f);
        fs::rename(&tmp, &self.file).map_err(words)?;
        if let Some(d) = self.file.parent()
            && let Ok(d) = fs::File::open(d)
        {
            let _ = d.sync_all();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The built-in keys are GitHub's, by the fingerprints GitHub
    /// publishes (its page, and `api.github.com/meta`'s
    /// `ssh_key_fingerprints`, 2026-12-07).
    #[test]
    fn github_s_keys_are_the_ones_github_publishes() {
        let fps: Vec<String> = built_in("github.com", 22)
            .unwrap()
            .iter()
            .map(fingerprint)
            .collect();
        assert_eq!(
            fps,
            [
                "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU",
                "SHA256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s",
            ]
        );
        assert!(built_in("GitHub.com", 22).is_some());
        // (the fully qualified spelling)
        assert!(built_in("github.com.", 22).is_some());
        assert!(built_in("github.com..", 22).is_none());
        assert_eq!(name("Box.", 22), "box");
        assert_eq!(name("box.", 2222), "[box]:2222");
        assert!(built_in("ssh.github.com", 443).is_some());
        assert!(built_in("github.com", 2222).is_none());
        assert!(built_in("github.com.evil.example", 22).is_none());
    }

    fn key(n: u8) -> PublicKey {
        use russh::keys::ssh_key::private::Ed25519Keypair;
        russh::keys::PrivateKey::from(Ed25519Keypair::from_seed(&[n; 32]))
            .public_key()
            .clone()
    }

    /// `github.com.` is GitHub,
    /// never a new host to be asked about; a host known without its dot is
    /// known with it.
    #[test]
    fn a_host_s_fully_qualified_name_is_the_same_host() {
        let d = tempfile::tempdir().unwrap();
        let h = KnownHosts::new(d.path().join("ssh").join("known_hosts"));
        let github = PublicKey::from_openssh(GITHUB_KEYS[0]).unwrap();
        assert_eq!(h.verdict("github.com.", 22, &github), Verdict::Known);
        assert!(matches!(
            h.verdict("github.com.", 22, &key(9)),
            Verdict::Changed { built_in: true, .. }
        ));
        h.add("box", 22, &key(1)).unwrap();
        assert_eq!(h.verdict("box.", 22, &key(1)), Verdict::Known);
        assert!(h.add("box.", 22, &key(2)).is_err());
    }

    #[test]
    fn a_host_is_new_then_known_then_a_changed_key_is_refused_until_forgotten() {
        let d = tempfile::tempdir().unwrap();
        let h = KnownHosts::new(d.path().join("ssh").join("known_hosts"));
        assert_eq!(h.verdict("box", 22, &key(1)), Verdict::New);
        h.add("box", 22, &key(1)).unwrap();
        h.add("Box", 2222, &key(2)).unwrap();
        assert_eq!(h.verdict("BOX", 22, &key(1)), Verdict::Known);
        assert_eq!(h.verdict("box", 2222, &key(2)), Verdict::Known);
        let Verdict::Changed { known, built_in } = h.verdict("box", 22, &key(3)) else {
            panic!()
        };
        assert_eq!(known, [fingerprint(&key(1))]);
        assert!(!built_in);
        // never "accept anyway": the changed key is not added
        assert!(h.add("box", 22, &key(3)).is_err());
        assert_eq!(
            h.list().iter().filter(|k| !k.built_in).count(),
            2,
            "{:?}",
            h.list()
        );
        assert!(h.forget("box").unwrap());
        assert_eq!(h.verdict("box", 22, &key(3)), Verdict::New);
        assert_eq!(h.verdict("box", 2222, &key(2)), Verdict::Known);
        // the file is OpenSSH's form, readable by ssh-keygen -F
        let text = fs::read_to_string(h.file()).unwrap();
        assert!(text.starts_with("[box]:2222 ssh-ed25519 AAAA"), "{text}");
    }

    #[test]
    fn github_s_keys_are_neither_replaced_nor_forgotten() {
        let d = tempfile::tempdir().unwrap();
        let h = KnownHosts::new(d.path().join("known_hosts"));
        assert!(matches!(
            h.verdict("github.com", 22, &key(1)),
            Verdict::Changed { built_in: true, .. }
        ));
        assert!(h.add("github.com", 22, &key(1)).is_err());
        assert!(!h.forget("github.com").unwrap());
        // a line planted for github.com in the file is not read for it
        fs::write(
            h.file(),
            format!("github.com {}\n", key(1).to_openssh().unwrap()),
        )
        .unwrap();
        assert!(matches!(
            h.verdict("github.com", 22, &key(1)),
            Verdict::Changed { built_in: true, .. }
        ));
    }

    #[test]
    fn a_file_panda_cannot_read_knows_nothing() {
        let d = tempfile::tempdir().unwrap();
        let h = KnownHosts::new(d.path().join("known_hosts"));
        fs::write(h.file(), "garbage\nbox not-a-key\n\n# a comment\n").unwrap();
        assert_eq!(h.verdict("box", 22, &key(1)), Verdict::New);
        // a link is not followed
        #[cfg(unix)]
        {
            let real = d.path().join("elsewhere");
            fs::write(&real, format!("box {}\n", key(1).to_openssh().unwrap())).unwrap();
            fs::remove_file(h.file()).unwrap();
            std::os::unix::fs::symlink(&real, h.file()).unwrap();
            assert_eq!(h.verdict("box", 22, &key(1)), Verdict::New);
        }
    }
}

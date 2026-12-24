//! Git in Panda (DESIGN, "Git in Panda", "Sync"):
//! **Sync now**, by hand, in the server build started with `--git`. Fetch,
//! bring in, push, in that order, through the system's `ssh` started by
//! Panda (`ssh.rs`).
//!
//! - **Only the branch checked out, with its own upstream** (`branch.B.remote`
//!   and `branch.B.merge`), at an address of the two forms Panda takes
//!   ([`ssh::address`]); a configuration that would make git talk to
//!   another place or run another program for that remote (`pushurl`,
//!   several `url`s, a push remote of another name, `uploadpack`,
//!   `receivepack`, `url.*.insteadOf` matching it, `core.sshCommand`) is
//!   refused in words, so that Panda never syncs with another place than
//!   git would.
//! - **What is fetched is checked before it is believed**: the pack is
//!   downloaded (libgit2 checks each object's name against its content),
//!   then git's connectivity check, Panda's own (`Repo::connected`):
//!   every object the new history needs and this repository did not have
//!   is there and of its kind, before any reference moves.
//! - **Bringing in** is Panda's own (no checkout of libgit2's, which knows
//!   nothing of the library's rules): every file checked before anything
//!   is written (its name, its kind, its size, the attributes here and
//!   those coming, `Repo::plan`; the working tree's links, folders,
//!   limits and room, and changes not committed, `Repo::check_disk`);
//!   then written by Panda's rules, inside the working tree, never
//!   through a link, never into `.git` or `.panda`. The conflict rule, in
//!   `merged`, never writes a conflict marker; a note saved while the
//!   files are written goes through it too (`Repo::finish`).
//! - **Never left half way but by a crash**: a journal lists the files to
//!   write, kept where the caller says (Panda's own data folder, never the
//!   library: nothing in a repository can say who wrote a file in it); the
//!   files, then the index, then the branch, moved last by compare-and-swap;
//!   a sync killed anywhere (or stopped by the person while it writes) is
//!   finished by the next one (`Repo::resume`), or has changed nothing. A
//!   journal lost meanwhile heals: a file that already holds what comes is
//!   not a change of the person's (`Repo::check_disk`).
//! - **Push**: the branch to its upstream only, never forced; refused by
//!   Panda itself when the remote's branch is not where this sync's fetch
//!   saw it (then fetched and brought in again, once).
//! - **The person's stop** ends a sync at once (`stop` of
//!   [`Repo::sync_with`]); no whole-sync deadline (DESIGN says why).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use git2::{ErrorCode, ObjectType, Oid};
use serde::{Deserialize, Serialize};

use super::ssh::{self, Address, Connect, Ended, Failure, Limits, Session};
use super::write::{Fallback, Lock, entry_of};
use super::{Repo, Result, bounded, words};
use crate::library;

/// The most bytes one connection may receive (DESIGN, "Sync
/// ", measured): past it the connection is ended and nothing of it
/// is believed.
pub const PACK_MAX: u64 = 2 << 30;

/// A connection that moves nothing for this long is ended ("HOST does
/// not answer").
pub const IDLE: Duration = Duration::from_secs(30);

/// After this long spent waiting on it, a connection must have moved
/// [`RATE`] bytes a second on average. Measured: a server preparing a
/// pack of 1 GB (16 files of 64 MB, git's delta search) sends nothing
/// but its progress lines for over two minutes; at 60 s this ended
/// honest syncs. Five minutes leave room for a pack of twice that.
pub const GRACE: Duration = Duration::from_secs(300);

/// The least average rate after [`GRACE`], in bytes a second.
pub const RATE: u64 = 16 << 10;

/// `ssh`'s own `ConnectTimeout`.
pub const CONNECT: Duration = Duration::from_secs(20);

/// The bounds of a sync's connections.
pub const LIMITS: Limits = Limits {
    idle: IDLE,
    grace: GRACE,
    rate: RATE,
    bytes: PACK_MAX,
    connect: CONNECT,
};

/// The largest journal read.
const JOURNAL_MAX: u64 = 64 << 20;

/// The most commits counted as not sent (the status line says "more").
pub const COUNT_MAX: usize = 10_000;

/// What kind of failure, for the status line's states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Failed {
    /// The host's name not found, no network: "Offline".
    Offline,
    /// Nothing came in time, the connection refused or cut: "HOST does
    /// not answer".
    NotAnswering,
    /// Anything else, in words (`ssh`'s, the server's, Panda's rules).
    Refused,
    /// Stopped by the person.
    Stopped,
    /// A host Panda's own SSH has never connected to: the person is
    /// asked whether to trust its key ([`SyncError::host`]).
    NewHost,
}

/// A sync that did not end, in words, and its kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncError {
    pub kind: Failed,
    pub message: String,
    /// The host's key Panda's own SSH asks the person about
    /// ([`Failed::NewHost`]) or refused as changed.
    pub host: Option<Box<ssh::HostKey>>,
}

impl SyncError {
    fn refused(m: impl Into<String>) -> SyncError {
        SyncError::of(Failed::Refused, m)
    }

    fn of(kind: Failed, m: impl Into<String>) -> SyncError {
        SyncError {
            kind,
            message: m.into(),
            host: None,
        }
    }
}

impl From<String> for SyncError {
    fn from(m: String) -> SyncError {
        SyncError::refused(m)
    }
}

/// The library's branch, its upstream and where that is: what a sync
/// talks to, all checked.
#[derive(Clone, Debug)]
pub struct Upstream {
    /// `refs/heads/B`, checked out.
    pub branch: String,
    /// The remote's name (`origin`).
    pub remote: String,
    /// The remote's branch (`refs/heads/Y`).
    pub merge: String,
    /// Where git keeps what it last saw of it (`refs/remotes/origin/Y`).
    pub tracking: String,
    pub address: Address,
    /// The remote's URL as configured.
    pub url: String,
}

impl Upstream {
    /// `origin/main`, as git says it.
    pub fn name(&self) -> String {
        format!(
            "{}/{}",
            self.remote,
            self.merge.trim_start_matches("refs/heads/")
        )
    }
}

/// How far the branch and its upstream are apart, as git last saw the
/// remote (no network): commits to send, commits to bring in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub ahead: usize,
    pub behind: usize,
}

/// A note kept beside another by the conflict rule.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copy {
    /// The note as it came (it keeps its name).
    pub path: String,
    /// This device's text, beside it.
    pub copy: String,
    /// The merge commit that holds both (Compare reads them from it);
    /// empty for a copy made of the person's text saved while the sync
    /// wrote (in no commit: no Compare).
    #[serde(default)]
    pub commit: String,
}

/// A note removed on one side and changed on the other: kept, changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub path: String,
    /// Removed here (and changed elsewhere); `false`: removed elsewhere,
    /// changed here.
    pub removed_here: bool,
}

/// What a sync did.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Synced {
    /// Commits brought in.
    pub brought: usize,
    /// Files written in the library by bringing in.
    pub written: Vec<String>,
    /// Commits sent.
    pub sent: usize,
    pub copies: Vec<Copy>,
    pub kept: Vec<Kept>,
    /// A sync stopped half way, finished first.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resumed: bool,
    pub counts: Counts,
}

/// What the status line shows of sync (in the `git` event's view, with
/// `writes`, where this server syncs: `panda serve` and `panda open`
/// started with `--git`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncView {
    /// `origin/main`, when the branch has an upstream Panda syncs with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    /// The upstream's host, as the person wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Commits to send and to bring in, as last fetched.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ahead: usize,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub behind: usize,
    /// Why Sync now does not run here (no upstream, an address Panda does
    /// not take, no ssh), for the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
    /// The last sync that ended well, in milliseconds since 1970.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub synced_at: Option<i64>,
    /// The last sync failed: how, since when (the first of failures of
    /// that kind in a row), and in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<Failed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_since: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// A bringing in was stopped half way: Sync now finishes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub half_way: bool,
    /// The conflict rule's notices not dismissed yet (they stay).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<Copy>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Kept>,
    /// This Panda syncs with its own SSH (the applications): its key's
    /// place is offered ("Git: Panda's SSH key").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// A host the last sync met for the first time: its key, for the
    /// person's question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new_host: Option<ssh::HostKey>,
}

/// Panda's own SSH key, as its place shows it (`git-key`): the public
/// half only.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyView {
    /// OpenSSH's one line: `ssh-ed25519 AAAA… Panda`.
    pub public: String,
    /// `SHA256:…`.
    pub fingerprint: String,
    /// Where the private half is kept, in words.
    pub place: String,
    /// The line for `authorized_keys` on a computer of the person's own.
    pub authorized: String,
    /// The hosts Panda knows.
    pub hosts: Vec<KnownHost>,
}

/// The host waiting for the person's word (`git-host`), if any.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostWaiting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<ssh::HostKey>,
}

/// A host Panda's own SSH knows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownHost {
    /// `host`, or `[host]:port` (OpenSSH's form).
    pub name: String,
    pub kind: String,
    pub fingerprint: String,
    /// GitHub's, built in: not forgotten.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub built_in: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// This device's name for a conflict copy (the machine's host name,
/// [`device_name`]).
pub fn device() -> String {
    #[cfg(unix)]
    {
        let u = rustix::system::uname();
        device_name(&u.nodename().to_string_lossy())
    }
    #[cfg(not(unix))]
    {
        device_name(&std::env::var("COMPUTERNAME").unwrap_or_default())
    }
}

/// A conflict copy's date: `YYYY-MM-DD HH-MM`, UTC (as integrity rule 6's
/// copies are named in UTC).
pub fn date_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    crate::files::utc(secs).chars().take(16).collect()
}

/// A step of a sync, for the tests' kills ([`Repo::sync_with`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStep {
    /// A fetch about to start.
    Started,
    /// Bringing in done (or nothing to bring in), the push not started.
    Brought,
    /// A commit of the new history walked (the check of what came).
    Walked,
    /// The pack downloaded, nothing believed yet.
    Downloaded,
    /// The remote-tracking branch moved.
    Fetched,
    /// The merge's objects written (referenced by nothing).
    Objects,
    /// The journal written.
    Journal,
    /// One more file written (how many so far).
    Wrote(usize),
    /// The index written.
    Indexed,
    /// The branch moved.
    Moved,
    /// The push done.
    Pushed,
}

/// The words a kill of the tests' leaves ([`Repo::sync_with`]).
pub const KILLED: &str = "(killed)";

/// What a sync is given besides the repository and the remote: the
/// names of a conflict copy, the person's stop, the tests' kill.
struct Run<'a> {
    /// Where the journal of a bringing in is: the caller's, outside the
    /// library (`Repo::sync_with`).
    journal: &'a Path,
    device: &'a str,
    date: &'a str,
    stop: Option<Arc<AtomicBool>>,
    kill: &'a mut dyn FnMut(SyncStep) -> bool,
}

impl Run<'_> {
    fn stopped(&self) -> bool {
        self.stop
            .as_ref()
            .is_some_and(|s| s.load(Ordering::Relaxed))
    }

    /// A step reached: killed there (the tests'), or stopped by the
    /// person (`writing`: a journal is there, which the next Sync now
    /// finishes).
    fn at(&mut self, s: SyncStep) -> std::result::Result<(), SyncError> {
        if (self.kill)(s) {
            return Err(SyncError::refused(KILLED));
        }
        if self.stopped() {
            let writing = matches!(
                s,
                SyncStep::Journal | SyncStep::Wrote(_) | SyncStep::Indexed
            );
            return Err(stopped(writing));
        }
        Ok(())
    }
}

/// The words when the library is not the repository's own folder.
pub const ABOVE: &str = "This library is a folder inside a repository whose root is above it: \
     Panda syncs a library that is the repository’s own folder only, so that it writes nothing \
     outside it. Sync it with git.";

/// The words for no `ssh` here.
pub const NO_SSH: &str = "Panda finds no ssh program here (on the PATH it was started with, or \
     in /usr/bin): it syncs through the system’s ssh.";

fn no_upstream(branch: &str) -> String {
    format!(
        "The branch {branch} has no upstream: Panda syncs a branch with its own upstream only. \
         Set it once with git: git push -u origin {branch}."
    )
}

/// Whether `s` is a remote's name git makes (and nothing a path or an
/// option could be read into).
fn good_remote_name(s: &str) -> bool {
    !s.is_empty()
        && s != "."
        && s != ".."
        && !s.starts_with('-')
        && s.len() <= 255
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// Whether a path of the repository's may be written by bringing in: its
/// parts plain names (not empty, `.`, `..`; no backslash, no control
/// character), none `.git` or `.panda` in any spelling a file system
/// takes for them (case, trailing dots and spaces, the characters macOS
/// ignores, Windows' short name `GIT~1`).
pub fn writable_path(p: &str) -> bool {
    !p.is_empty()
        && p.len() <= 4096
        && p.split('/').all(|c| {
            !c.is_empty()
                && c != "."
                && c != ".."
                && c.len() <= 255
                && !c.chars().any(|ch| ch.is_control() || ch == '\\')
                && !reserved_name(c)
                && crate::paths::nameable(c)
        })
}

/// `.git` or `.panda`, as a file system may read the name.
fn reserved_name(c: &str) -> bool {
    let folded: String = c
        .chars()
        .filter(|ch| !ignorable(*ch))
        .collect::<String>()
        .to_lowercase();
    let folded = folded.trim_end_matches(['.', ' ']);
    // (the short name Windows gives, `~1` unless something had it)
    let short = |name: &str| {
        folded
            .strip_prefix(name)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    matches!(folded, ".git" | ".panda") || short("git~") || short("panda~")
}

/// The code points HFS+ ignores in a name (git's own list for `.git`).
fn ignorable(c: char) -> bool {
    matches!(c,
        '\u{200c}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{206a}'..='\u{206f}' | '\u{feff}')
}

/// A blob entry of a tree: its id and git's mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Entry {
    id: Oid,
    mode: i32,
}

const FILE: i32 = 0o100644;
const EXEC: i32 = 0o100755;
const TREE: i32 = 0o040000;
const GITLINK: i32 = 0o160000;

impl Entry {
    fn plain(self) -> bool {
        self.mode == FILE || self.mode == EXEC
    }
}

/// Every file of a tree (blobs, links, submodules), by its path.
fn flatten(
    repo: &git2::Repository,
    tree: Option<&git2::Tree<'_>>,
) -> Result<BTreeMap<String, Entry>> {
    let mut out = BTreeMap::new();
    let Some(tree) = tree else {
        return Ok(out);
    };
    let mut bad = None;
    tree.walk(git2::TreeWalkMode::PreOrder, |dir, e| {
        if e.kind() == Some(ObjectType::Tree) {
            return git2::TreeWalkResult::Ok;
        }
        let Ok(name) = e.name() else {
            bad = Some(
                "A file of the remote’s has a name that is not UTF-8: sync with git.".to_string(),
            );
            return git2::TreeWalkResult::Abort;
        };
        out.insert(
            format!("{dir}{name}"),
            Entry {
                id: e.id(),
                mode: e.filemode(),
            },
        );
        git2::TreeWalkResult::Ok
    })
    .map_err(|e| words(&e))?;
    let _ = repo;
    match bad {
        Some(b) => Err(b),
        None => Ok(out),
    }
}

/// The merge's result: the new tree's files, and what was said.
struct Merge {
    tree: BTreeMap<String, Entry>,
    copies: Vec<Copy>,
    kept: Vec<Kept>,
}

/// What names a conflict copy: this device, the time, and the longest
/// name the disk takes.
struct Names<'a> {
    device: &'a str,
    date: &'a str,
    max: usize,
}

/// The conflict copy's name for `path`: `NAME (conflict, DEVICE, DATE).ext`
/// beside it, free in `taken`; its stem shortened by whole characters so
/// that the name is at most `max` bytes (the disk's longest).
pub fn copy_name(
    path: &str,
    device: &str,
    date: &str,
    max: usize,
    taken: &dyn Fn(&str) -> bool,
) -> String {
    let (dir, name) = match path.rsplit_once('/') {
        Some((d, n)) => (format!("{d}/"), n),
        None => (String::new(), path),
    };
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && e.len() < 32 => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    let mut i = 1;
    loop {
        let tag = if i == 1 {
            format!(" (conflict, {device}, {date})")
        } else {
            format!(" (conflict, {device}, {date}, {i})")
        };
        let mut cut = stem.len().min(max.saturating_sub(tag.len() + ext.len()));
        while !stem.is_char_boundary(cut) {
            cut -= 1;
        }
        let n = format!("{dir}{}{tag}{ext}", &stem[..cut]);
        if !taken(&n) {
            return n;
        }
        i += 1;
    }
}

/// A device's name for a conflict copy's: what a name may hold
/// (`names::refused_char` taken out), at most 40 characters, or "this
/// device".
pub fn device_name(raw: &str) -> String {
    let s: String = raw
        .chars()
        .filter(|c| {
            !crate::names::refused_char(*c) && !ignorable(*c) && *c != '(' && *c != ')' && *c != ','
        })
        .take(40)
        .collect();
    let s = s.trim().trim_end_matches('.').trim();
    if s.is_empty() || s.starts_with('.') {
        "this device".to_string()
    } else {
        s.to_string()
    }
}

/// Bytes as text for a line merge, when they are text Panda merges: at
/// most a note's cap, UTF-8, no NUL.
fn bytes_text(bytes: &[u8]) -> Option<String> {
    if bytes.len() as u64 > library::FILE_MAX || bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok().map(str::to_string)
}

/// The text of a blob for a line merge, when it is text Panda merges: at
/// most a note's cap, UTF-8, no NUL.
fn text_of(repo: &git2::Repository, id: Oid) -> Option<String> {
    let odb = repo.odb().ok()?;
    let (size, kind) = odb.read_header(id).ok()?;
    if kind != ObjectType::Blob || size as u64 > library::FILE_MAX {
        return None;
    }
    let blob = repo.find_blob(id).ok()?;
    let bytes = blob.content();
    if bytes.contains(&0) {
        return None;
    }
    std::str::from_utf8(bytes).ok().map(str::to_string)
}

/// The conflict rule (DESIGN, "Sync"), file by file,
/// from the common commit's files `base`, this device's `ours` and the
/// remote's `theirs`:
///
/// - changed on one side only: that side's;
/// - changed the same way on both: once;
/// - changed on both, text, and the changes on different lines: merged
///   (`merge::merge3`, integrity rule 6's merge);
/// - changed on both otherwise (the same lines, not text, added on both):
///   the remote's keeps the name, this device's is put beside it as
///   [`copy_name`];
/// - removed on one side, changed on the other: the changed one, said.
///
/// No conflict marker is ever written. A link or a submodule changed on
/// both sides is refused.
fn merged(
    repo: &git2::Repository,
    base: &BTreeMap<String, Entry>,
    ours: &BTreeMap<String, Entry>,
    theirs: &BTreeMap<String, Entry>,
    names: &Names<'_>,
) -> Result<Merge> {
    let mut tree = ours.clone();
    let mut copies = Vec::new();
    let mut kept = Vec::new();
    let paths: BTreeSet<&String> = base
        .keys()
        .chain(ours.keys())
        .chain(theirs.keys())
        .collect();
    let mut wanted_copies: Vec<(String, Entry)> = Vec::new();
    for p in paths {
        let (b, o, t) = (base.get(p), ours.get(p), theirs.get(p));
        if o == t || t == b {
            continue;
        }
        if o == b {
            match t {
                Some(t) => tree.insert(p.clone(), *t),
                None => tree.remove(p),
            };
            continue;
        }
        // changed on both sides, differently
        match (o, t) {
            (None, Some(t)) => {
                tree.insert(p.clone(), *t);
                kept.push(Kept {
                    path: p.clone(),
                    removed_here: true,
                });
            }
            (Some(_), None) => kept.push(Kept {
                path: p.clone(),
                removed_here: false,
            }),
            (Some(o), Some(t)) => {
                if !o.plain() || !t.plain() || b.is_some_and(|b| !b.plain()) {
                    return Err(format!(
                        "{p} is a link or a submodule changed on both sides: Panda does not merge \
                         those. Sync with git."
                    ));
                }
                let text = b.and_then(|b| {
                    let (bt, ot, tt) = (
                        text_of(repo, b.id)?,
                        text_of(repo, o.id)?,
                        text_of(repo, t.id)?,
                    );
                    Some(crate::merge::merge3(&bt, &ot, &tt))
                });
                match text {
                    Some(m) if !m.conflict => {
                        let id = repo.blob(m.text.as_bytes()).map_err(|e| words(&e))?;
                        let mode = match b {
                            Some(b) if o.mode == b.mode => t.mode,
                            _ => o.mode,
                        };
                        tree.insert(p.clone(), Entry { id, mode });
                    }
                    _ => {
                        tree.insert(p.clone(), *t);
                        wanted_copies.push((p.clone(), *o));
                    }
                }
            }
            (None, None) => {}
        }
    }
    for (p, o) in wanted_copies {
        let copy = copy_name(&p, names.device, names.date, names.max, &|n| {
            tree.contains_key(n) || ours.contains_key(n) || theirs.contains_key(n)
        });
        tree.insert(copy.clone(), o);
        copies.push(Copy {
            path: p,
            copy,
            commit: String::new(),
        });
    }
    Ok(Merge { tree, copies, kept })
}

/// Refuses a tree where a file is also a folder of another (`a` and
/// `a/b`): a note made a folder on one side.
fn no_file_folder(tree: &BTreeMap<String, Entry>) -> Result<()> {
    for p in tree.keys() {
        let mut at = p.as_str();
        while let Some(i) = at.rfind('/') {
            at = &at[..i];
            if tree.contains_key(at) {
                return Err(format!(
                    "{at} is a file on one side and a folder ({p}) on the other: Panda does not \
                     bring that in. Sync with git."
                ));
            }
        }
    }
    Ok(())
}

/// One file to write in the working tree: from `before` (what the last
/// commit has, and the disk must have) to `after` (`None`: removed).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Write {
    path: String,
    before: Option<String>,
    after: Option<String>,
    #[serde(default)]
    exec: bool,
}

/// A bringing in under way, kept in the git folder until it is finished.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Journal {
    branch: String,
    from: Option<String>,
    to: String,
    writes: Vec<Write>,
}

/// The file system's limits where the library is ([`Repo::disk_limits`]).
struct DiskLimits {
    name_max: usize,
    path_max: usize,
    /// Bytes free for this user (`None`: not known).
    free: Option<u64>,
}

/// The longest path the system's calls take, with its terminating NUL.
#[cfg(any(target_os = "macos", target_os = "ios"))]
const PATH_MAX: usize = 1024;
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
const PATH_MAX: usize = 4096;

/// What finishing a bringing in did (its journal's files).
#[derive(Default)]
struct Finished {
    written: Vec<String>,
    copies: Vec<Copy>,
    kept: Vec<Kept>,
}

/// What the disk holds at a path, as git would name it: absent, a
/// file's blob id, or something Panda does not write over (a link, a
/// folder, a file too large to read).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OnDisk {
    Absent,
    File(Oid),
    Other,
}

impl Repo {
    /// The branch checked out and its upstream, checked (the address rule
    /// and the configuration's), or why Panda does not sync it.
    pub fn upstream(&self) -> Result<Upstream> {
        if self.above() {
            return Err(ABOVE.to_string());
        }
        let (branch, _) = self.branch()?;
        let short = branch.trim_start_matches("refs/heads/");
        let config = self
            .repo
            .config()
            .and_then(|mut c| c.snapshot())
            .map_err(|e| words(&e))?;
        let get = |k: &str| config.get_string(k).ok();
        let Some(remote) = get(&format!("branch.{short}.remote")) else {
            return Err(no_upstream(short));
        };
        let Some(merge) = get(&format!("branch.{short}.merge")) else {
            return Err(no_upstream(short));
        };
        if !good_remote_name(&remote) {
            return Err(format!(
                "The branch {short}’s upstream is not a remote Panda syncs with ({}): Panda syncs \
                 with a remote of the repository’s (git remote). Sync with git.",
                ssh::clean(&remote, 80)
            ));
        }
        if !merge.starts_with("refs/heads/") || !git2::Reference::is_valid_name(&merge) {
            return Err(format!(
                "The branch {short}’s upstream branch is not one Panda takes ({}). Sync with git.",
                ssh::clean(&merge, 80)
            ));
        }
        let Some(url) = get(&format!("remote.{remote}.url")) else {
            return Err(format!(
                "The remote {remote} has no address (remote.{remote}.url). Sync with git."
            ));
        };
        // (git fetches from the first address and pushes to every one)
        let addresses = config
            .multivar(&format!("remote.{remote}.url"), None)
            .map(|mut e| {
                let mut n = 0;
                while let Some(Ok(_)) = e.next() {
                    n += 1;
                }
                n
            })
            .unwrap_or(0);
        if addresses > 1 {
            return Err(format!(
                "The remote {remote} has several addresses (remote.{remote}.url): git fetches \
                 from the first and pushes to all of them, and Panda syncs with one address \
                 only. Sync with git."
            ));
        }
        // (where git pushes this branch: another remote than it fetches from)
        for key in [
            format!("branch.{short}.pushRemote"),
            "remote.pushDefault".to_string(),
        ] {
            if let Some(other) = get(&key)
                && other != remote
            {
                return Err(format!(
                    "git pushes the branch {short} to another remote ({}, by {key}) than it \
                     fetches it from ({remote}): Panda syncs with one remote only. Sync with git.",
                    ssh::clean(&other, 80)
                ));
            }
        }
        for (key, what) in [
            ("pushurl", "a second address to push to"),
            ("uploadpack", "a program of its own to fetch with"),
            ("receivepack", "a program of its own to push with"),
            ("proxy", "a proxy"),
        ] {
            if config
                .entries(Some(&format!("remote\\.{}\\.{key}", regex_quote(&remote))))
                .is_ok_and(|mut e| e.next().is_some())
            {
                return Err(format!(
                    "The remote {remote} has {what} (remote.{remote}.{key}): Panda fetches and \
                     pushes with its address only and runs git-upload-pack and git-receive-pack \
                     there. Sync with git."
                ));
            }
        }
        if get("core.sshcommand").is_some() {
            return Err(
                "git is told to run another program than ssh (core.sshCommand): Panda runs \
                        the system’s ssh only. Put what that command does in ~/.ssh/config, then \
                        sync again."
                    .to_string(),
            );
        }
        // a rewriting of the address that git would apply to it
        if let Ok(mut entries) = config.entries(Some("^url\\..*\\.(insteadof|pushinsteadof)$")) {
            while let Some(Ok(e)) = entries.next() {
                if let Ok(v) = e.value()
                    && !v.is_empty()
                    && url.starts_with(v)
                {
                    return Err(format!(
                        "git rewrites this remote’s address (url.….insteadOf): Panda syncs only \
                         with the address as written. Sync with git, or remove the rewriting for \
                         {}.",
                        ssh::clean(v, 80)
                    ));
                }
            }
        }
        let address = ssh::address(&url)?;
        let tracking = format!(
            "refs/remotes/{remote}/{}",
            merge.trim_start_matches("refs/heads/")
        );
        if !git2::Reference::is_valid_name(&tracking) {
            return Err(no_upstream(short));
        }
        Ok(Upstream {
            branch,
            remote,
            merge,
            tracking,
            address,
            url,
        })
    }

    /// A reference's commit, `None` when it is not there.
    fn tip(&self, name: &str) -> Result<Option<Oid>> {
        match self.repo.find_reference(name) {
            Ok(r) => Ok(r.target()),
            Err(e) if e.code() == ErrorCode::NotFound => Ok(None),
            Err(e) => Err(words(&e)),
        }
    }

    /// How far the branch and its upstream are apart, as last fetched.
    pub fn counts(&self, up: &Upstream) -> Result<Counts> {
        bounded(|| {
            let (_, local) = self.branch()?;
            let remote = self.tip(&up.tracking)?;
            Ok(match (local, remote) {
                (None, None) => Counts::default(),
                (Some(l), None) => Counts {
                    ahead: self.count(l, None)?,
                    behind: 0,
                },
                (None, Some(r)) => Counts {
                    ahead: 0,
                    behind: self.count(r, None)?,
                },
                (Some(l), Some(r)) => {
                    let (a, b) = self.repo.graph_ahead_behind(l, r).map_err(|e| words(&e))?;
                    Counts {
                        ahead: a.min(COUNT_MAX),
                        behind: b.min(COUNT_MAX),
                    }
                }
            })
        })
    }

    /// Commits from `from` not in `hide`, at most [`COUNT_MAX`].
    fn count(&self, from: Oid, hide: Option<Oid>) -> Result<usize> {
        let mut w = self.repo.revwalk().map_err(|e| words(&e))?;
        w.push(from).map_err(|e| words(&e))?;
        if let Some(h) = hide {
            w.hide(h).map_err(|e| words(&e))?;
        }
        Ok(w.take(COUNT_MAX).count())
    }

    /// Whether a bringing in was stopped half way (its journal, at
    /// `journal`, is there).
    pub fn half_way(&self, journal: &Path) -> bool {
        fs::symlink_metadata(journal).is_ok()
    }

    /// Fetch, bring in, push: Sync now. `journal` is where the journal of
    /// a bringing in is kept: the caller's, in Panda's own data folder for
    /// this library, never in the library or its git folder (a file there
    /// can be written by anything that writes the library, and nothing in
    /// the repository can say who wrote it). `device` names this device in
    /// a conflict copy's name, `date` the time (`YYYY-MM-DD HH-MM`).
    pub fn sync(
        &self,
        ssh: &Connect,
        journal: &Path,
        who: &Fallback,
        device: &str,
        date: &str,
        alive: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> std::result::Result<Synced, SyncError> {
        self.sync_with(
            ssh,
            journal,
            LIMITS,
            who,
            device,
            date,
            alive,
            None,
            &mut |_| false,
        )
    }

    /// [`Repo::sync`] with the bounds given; `stop`, set by the person,
    /// stops it (the connection under way ended, nothing of it believed;
    /// in the writing, as a kill: the next Sync now finishes it); `kill`
    /// asked after each step (`true`: stopped there, as a killed process
    /// would be; the tests').
    #[allow(clippy::too_many_arguments)]
    pub fn sync_with(
        &self,
        ssh: &Connect,
        journal: &Path,
        limits: Limits,
        who: &Fallback,
        device: &str,
        date: &str,
        alive: Option<Arc<dyn Fn() + Send + Sync>>,
        stop: Option<Arc<AtomicBool>>,
        kill: &mut dyn FnMut(SyncStep) -> bool,
    ) -> std::result::Result<Synced, SyncError> {
        panda_gitmem::take_refused();
        let mut run = Run {
            journal,
            device,
            date,
            stop,
            kill,
        };
        let r = self.sync_inner(ssh, limits, who, alive, &mut run);
        if panda_gitmem::take_refused() && r.is_err() {
            return Err(SyncError::refused(super::TOO_LARGE));
        }
        r
    }

    fn sync_inner(
        &self,
        ssh: &Connect,
        limits: Limits,
        who: &Fallback,
        alive: Option<Arc<dyn Fn() + Send + Sync>>,
        run: &mut Run<'_>,
    ) -> std::result::Result<Synced, SyncError> {
        let up = self.upstream()?;
        self.writable_for_sync(&up)?;
        let mut out = Synced::default();
        if self.half_way(run.journal) {
            let f = self.resume(&up, run)?;
            out.written.extend(f.written);
            out.copies.extend(f.copies);
            out.kept.extend(f.kept);
            out.resumed = true;
        }
        // one session for the whole sync: with Panda's own SSH, one
        // connection carries the fetch, the push and a second round (measured:
        // 0.69 s of each operation was connecting); with the
        // system's `ssh`, each operation is an `ssh` of its own, as before
        let session = Session::new(
            ssh.clone(),
            up.address.clone(),
            limits,
            alive.map(|a| Box::new(move || a()) as Box<dyn Fn() + Send + Sync>),
            run.stop.clone(),
        );
        for attempt in 0..2 {
            run.at(SyncStep::Started)?;
            let fetched = self.fetch(&up, &session, run)?;
            let b = self.bring_in(&up, fetched, who, run)?;
            out.brought += b.brought;
            out.written.extend(b.written);
            out.copies.extend(b.copies);
            out.kept.extend(b.kept);
            run.at(SyncStep::Brought)?;
            match self.push(&up, fetched, &session) {
                Ok(n) => {
                    out.sent += n;
                    run.at(SyncStep::Pushed)?;
                    break;
                }
                Err(e) if e.message == MOVED_THERE && attempt == 0 => continue,
                Err(e) => return Err(e),
            }
        }
        out.counts = self.counts(&up)?;
        out.written.sort();
        out.written.dedup();
        Ok(out)
    }

    /// As [`Repo::writable`], no shallow history, and the git folder's
    /// places a fetch and a push write in reached without a link
    /// ([`Repo::sync_links`]).
    fn writable_for_sync(&self, up: &Upstream) -> Result<()> {
        self.writable()?;
        if self.repo.is_shallow() {
            return Err(
                "This repository has a shallow history (a clone with --depth): Panda \
                        does not sync it. Sync it with git."
                    .to_string(),
            );
        }
        self.sync_links(up)
    }

    /// The git folder's places a sync writes in reached without a link:
    /// a commit's ([`super::confined`]), and `objects/pack`, the
    /// remote-tracking branch and its log, the journal. Checked before the
    /// fetch, and again just before each write in the git folder and in
    /// the working tree (the fetch may take minutes: a link a local
    /// program makes meanwhile is found then).
    fn sync_links(&self, up: &Upstream) -> Result<()> {
        super::confined(&self.gitdir, &self.commondir, &self.repo)?;
        for rel in [
            "objects/pack".to_string(),
            "objects/info".to_string(),
            up.tracking.clone(),
            format!("logs/{}", up.tracking),
        ] {
            let mut at = self.commondir.clone();
            for part in rel.split('/') {
                at.push(part);
                match fs::symlink_metadata(&at) {
                    Ok(m) if m.file_type().is_symlink() => {
                        return Err(super::linked_words(&rel));
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
        // (appended to: no second name, as a commit's logs)
        let log = self.commondir.join("logs").join(&up.tracking);
        if fs::symlink_metadata(&log).is_ok_and(|m| super::names_of(&log, &m) > 1) {
            return Err(super::linked_words(&format!("logs/{}", up.tracking)));
        }
        // (libgit2 1.9's download writes `shallow`, by a lock, and removes
        // it when the list is empty: traced)
        for name in ["shallow", "shallow.lock"] {
            if fs::symlink_metadata(self.gitdir.join(name)).is_ok_and(|m| !m.is_file()) {
                return Err(super::linked_words(name));
            }
        }
        Ok(())
    }

    /// Fetches the upstream's branch: its pack downloaded, then every
    /// object the new history needs and this repository did not have
    /// walked and checked ([`Repo::connected`]), then the remote-tracking
    /// branch moved. The remote's commit, `None` when it has no such
    /// branch and never had (an empty repository: the push makes it).
    fn fetch(
        &self,
        up: &Upstream,
        session: &Arc<Session>,
        run: &mut Run<'_>,
    ) -> std::result::Result<Option<Oid>, SyncError> {
        let host = up.address.host().to_string();
        let mut heads: Vec<(String, Oid)> = Vec::new();
        let ran = ssh::with_session(session, || -> std::result::Result<(), git2::Error> {
            let mut remote = self.repo.remote_anonymous(ssh::URL)?;
            if remote.url().ok() != Some(ssh::URL) || remote.pushurl().is_ok_and(|p| p.is_some()) {
                return Err(git2::Error::from_str(REWRITTEN));
            }
            let mut fo = git2::FetchOptions::new();
            // (a progress callback, so that libgit2 does not ask the
            // server for silence: a server preparing a large pack says
            // "Counting objects" every second, which keeps the connection
            // alive under `Limits::idle`; measured: a pack of 1 GB is
            // prepared for longer than 30 s in silence otherwise)
            let mut cb = git2::RemoteCallbacks::new();
            cb.sideband_progress(|_| true);
            fo.remote_callbacks(cb);
            fo.download_tags(git2::AutotagOption::None)
                .update_fetchhead(false)
                .prune(git2::FetchPrune::Off);
            // (given at the connection too: libgit2 decides there whether
            // to ask for the server's progress)
            let mut at_connect = git2::RemoteCallbacks::new();
            at_connect.sideband_progress(|_| true);
            let mut conn = remote.connect_auth(git2::Direction::Fetch, Some(at_connect), None)?;
            for h in conn.list()? {
                if h.name() == up.merge {
                    heads.push((h.name().to_string(), h.oid()));
                }
            }
            let spec = format!("{}:{}", up.merge, up.tracking);
            if heads.is_empty() {
                return Ok(());
            }
            // (the same connection: the list above, then the pack)
            conn.remote().download(&[spec.as_str()], Some(&mut fo))?;
            conn.remote().disconnect()?;
            Ok(())
        });
        let Some(ran) = ran else {
            return Err(SyncError::refused(
                "Panda’s ssh transport could not be set up (libgit2 refused it).",
            ));
        };
        if let Err(e) = ran {
            return Err(network_error(&host, &session.outcome(), &e));
        }
        run.at(SyncStep::Downloaded)?;
        let old = self.tip(&up.tracking)?;
        let Some((_, theirs)) = heads.into_iter().next() else {
            // (the branch was there when last fetched: removed or renamed
            // at the remote; no push is tried against what was seen then)
            if old.is_some() {
                return Err(SyncError::refused(format!(
                    "The remote has no branch {} any more (at {host}: removed or renamed there): \
                     Panda syncs a branch with its own upstream only. Set another with git (git \
                     branch -u), or sync with git.",
                    ssh::clean(up.merge.trim_start_matches("refs/heads/"), 120)
                )));
            }
            return Ok(None);
        };
        // believed only once read: a commit, no shallow history made, and
        // every object of the new history here, of its kind
        if self.repo.is_shallow() {
            return Err(SyncError::refused(format!(
                "{host} sent a shallow history (part of it left out): Panda does not believe it. \
                 Sync with git."
            )));
        }
        self.repo.find_commit(theirs).map_err(|_| {
            SyncError::refused(format!(
                "{host}’s branch is not a commit Panda can read (left out of what was sent): \
                 nothing was brought in."
            ))
        })?;
        let (_, local) = self.branch()?;
        let hide: Vec<Oid> = local.into_iter().chain(old).collect();
        self.connected(theirs, &hide, &host, run)?;
        if old != Some(theirs) {
            let msg = match old {
                Some(o) if self.repo.graph_descendant_of(theirs, o).unwrap_or(false) => {
                    "fetch: fast-forward"
                }
                Some(_) => "fetch: forced-update",
                None => "fetch: storing head",
            };
            // (the git folder's places checked again just before: the
            // fetch took minutes, maybe)
            self.sync_links(up)?;
            self.repo
                .reference(&up.tracking, theirs, true, msg)
                .map_err(|e| ref_error(&e, up))?;
        }
        run.at(SyncStep::Fetched)?;
        Ok(Some(theirs))
    }

    /// Git's check of what a fetch brought (its "connectivity check"):
    /// every object reachable from `tip` and not from `hide` (what was
    /// here) is in the repository and of the kind that names it: each
    /// commit a commit, its tree a tree, each entry of a tree a tree or a
    /// blob as its mode says (a submodule's commit is another
    /// repository's, not looked for). A pack that leaves one out, or sends
    /// one of another kind, is not believed: no reference moves. The kinds
    /// are kept apart: an id known here as a file's text is no folder, and
    /// a folder known here is no file's text, so each is looked at again
    /// when named as the other.
    fn connected(
        &self,
        tip: Oid,
        hide: &[Oid],
        host: &str,
        run: &mut Run<'_>,
    ) -> std::result::Result<(), SyncError> {
        let odb = self.repo.odb().map_err(|e| words(&e))?;
        let mut trees: std::collections::HashSet<Oid> = std::collections::HashSet::new();
        let mut blobs: std::collections::HashSet<Oid> = std::collections::HashSet::new();
        // what was here: the trees of the commits hidden, each opened as a
        // tree, and the files they name (git's rule: what a reference here
        // reaches is here, of the kind it is named as)
        for h in hide {
            if let Ok(c) = self.repo.find_commit(*h) {
                let mut todo = vec![c.tree_id()];
                while let Some(t) = todo.pop() {
                    if trees.contains(&t) {
                        continue;
                    }
                    let Ok(tree) = self.repo.find_tree(t) else {
                        continue;
                    };
                    trees.insert(t);
                    for e in tree.iter() {
                        match e.filemode() {
                            TREE => todo.push(e.id()),
                            GITLINK => {}
                            _ => {
                                blobs.insert(e.id());
                            }
                        }
                    }
                }
            }
        }
        let mut walk = self.repo.revwalk().map_err(|e| words(&e))?;
        walk.push(tip).map_err(|_| unreadable(host))?;
        for h in hide {
            let _ = walk.hide(*h);
        }
        for id in walk {
            let id = id.map_err(|_| unreadable(host))?;
            let c = self.repo.find_commit(id).map_err(|_| unreadable(host))?;
            let mut todo = vec![c.tree_id()];
            while let Some(t) = todo.pop() {
                if trees.contains(&t) {
                    continue;
                }
                let tree = self.repo.find_tree(t).map_err(|_| unreadable(host))?;
                trees.insert(t);
                for e in tree.iter() {
                    match e.filemode() {
                        TREE => todo.push(e.id()),
                        GITLINK => {}
                        _ => {
                            if !blobs.contains(&e.id()) {
                                let (_, kind) =
                                    odb.read_header(e.id()).map_err(|_| unreadable(host))?;
                                if kind != ObjectType::Blob {
                                    return Err(unreadable(host));
                                }
                                blobs.insert(e.id());
                            }
                        }
                    }
                }
            }
            run.at(SyncStep::Walked)?;
        }
        Ok(())
    }

    /// What the disk holds at the repository's `path` (a file by the blob
    /// git would make of it).
    fn on_disk(&self, path: &str) -> Result<OnDisk> {
        Ok(self.read_disk(path)?.0)
    }

    /// What the disk holds at the repository's `path`, and a file's bytes.
    fn read_disk(&self, path: &str) -> Result<(OnDisk, Option<Vec<u8>>)> {
        let found = match self.look(path, path) {
            Ok(f) => f,
            Err(_) => return Ok((OnDisk::Other, None)),
        };
        let Some((at, m)) = found else {
            // (a folder where a file was, or a part that is not a folder)
            return Ok(match fs::symlink_metadata(self.workdir.join(path)) {
                Ok(_) => (OnDisk::Other, None),
                Err(_) => (OnDisk::Absent, None),
            });
        };
        if m.len() > super::COMMIT_FILE_MAX {
            return Ok((OnDisk::Other, None));
        }
        let mut bytes = Vec::new();
        fs::File::open(&at)
            .and_then(|f| f.take(super::COMMIT_FILE_MAX + 1).read_to_end(&mut bytes))
            .map_err(|e| format!("{path} could not be read: {e}."))?;
        let config = self.settled_config()?;
        let stored = self.as_stored(path, &bytes, &config)?;
        let id = Oid::hash_object(ObjectType::Blob, &stored).map_err(|e| words(&e))?;
        Ok((OnDisk::File(id), Some(bytes)))
    }

    fn settled_config(&self) -> Result<git2::Config> {
        self.repo
            .config()
            .and_then(|mut c| c.snapshot())
            .map_err(|e| words(&e))
    }

    /// A commit's `bytes` written at the repository's `path`, as git
    /// writes them out ([`Repo::put`]).
    fn put_out(&self, path: &str, bytes: &[u8], exec: bool) -> Result<()> {
        let config = self.settled_config()?;
        self.put(path, &self.as_written(path, bytes, &config)?, exec)
    }

    /// The file system's own limits where the library is: the longest
    /// name, asked of it (`statvfs`), and the longest path the system's
    /// calls take (`PATH_MAX`: the system's constant; no call answers it
    /// without code that is unsafe), and the room free on it.
    fn disk_limits(&self) -> DiskLimits {
        #[cfg(unix)]
        let (name_max, free) = match rustix::fs::statvfs(&self.workdir) {
            Ok(v) => (
                usize::try_from(v.f_namemax).unwrap_or(255).max(1),
                Some(v.f_bavail.saturating_mul(v.f_frsize)),
            ),
            Err(_) => (255, None),
        };
        // (255 UTF-16 units, which is never fewer than 255 bytes)
        #[cfg(windows)]
        let (name_max, free) = (255, panda_windows::free_space(&self.workdir).ok());
        DiskLimits {
            name_max,
            path_max: PATH_MAX,
            free,
        }
    }

    /// What changes in the working tree from `ours` to `target`, each file
    /// checked: its name, a plain file, its size, and what git would do to
    /// it on its way out by the attributes here and by those `target`
    /// brings ([`Repo::attributes_of`]). Removals first, so that a folder
    /// become a note, and a note become a folder, are written as git
    /// writes them.
    fn plan(
        &self,
        ours: &BTreeMap<String, Entry>,
        target: &BTreeMap<String, Entry>,
        host: &str,
    ) -> std::result::Result<Vec<Write>, SyncError> {
        let mut writes = Vec::new();
        let config = self
            .repo
            .config()
            .and_then(|mut c| c.snapshot())
            .map_err(|e| words(&e))?;
        let incoming = self.attributes_of(target)?;
        let sources = [
            (&self.repo, git2::AttrCheckFlags::FILE_THEN_INDEX),
            (&incoming, git2::AttrCheckFlags::INDEX_ONLY),
        ];
        let odb = self.repo.odb().map_err(|e| words(&e))?;
        let names: BTreeSet<&String> = ours.keys().chain(target.keys()).collect();
        for p in names {
            let (before, after) = (ours.get(p), target.get(p));
            if before == after {
                continue;
            }
            if !writable_path(p) {
                return Err(SyncError::refused(format!(
                    "{host} sent a file whose name Panda does not write ({}): nothing was \
                     brought in. Sync with git.",
                    ssh::clean(p, 120)
                )));
            }
            if let Some(a) = after {
                if !a.plain() {
                    return Err(SyncError::refused(format!(
                        "{} is a link or a submodule in what came from {host}: Panda writes \
                         plain files only. Sync with git.",
                        ssh::clean(p, 120)
                    )));
                }
                let (size, kind) = odb.read_header(a.id).map_err(|_| unreadable(host))?;
                if kind != ObjectType::Blob {
                    return Err(unreadable(host));
                }
                if size as u64 > super::COMMIT_FILE_MAX {
                    return Err(SyncError::refused(format!(
                        "{} is larger than Panda writes ({} MB) in what came from {host}. Sync \
                         with git.",
                        ssh::clean(p, 120),
                        super::COMMIT_FILE_MAX >> 20
                    )));
                }
                // (git would change it on its way out: a filter, LFS's,
                // CRLF; by the attributes here and those coming)
                let blob = self.repo.find_blob(a.id).map_err(|_| unreadable(host))?;
                self.check_checkout_from(
                    &sources,
                    p,
                    &ssh::clean(p, 120),
                    blob.content(),
                    &config,
                    "sync this library with git",
                )?;
            }
            if before.is_some_and(|b| !b.plain()) {
                return Err(SyncError::refused(format!(
                    "{p} is a link or a submodule here, and changed at {host}: Panda writes plain \
                     files only. Sync with git."
                )));
            }
            writes.push(Write {
                path: p.clone(),
                before: before.map(|b| b.id.to_string()),
                after: after.map(|a| a.id.to_string()),
                exec: after.is_some_and(|a| a.mode == EXEC),
            });
        }
        writes.sort_by(|a, b| (a.after.is_some(), &a.path).cmp(&(b.after.is_some(), &b.path)));
        Ok(writes)
    }

    /// The repository again, its index made of the `.gitattributes` files
    /// of `target` (at every level), for libgit2's attributes read from an
    /// index only: what git reads when it writes `target` out. The
    /// repository's `info/attributes` and `core.attributesFile` are read
    /// by libgit2 in both, and the macros of the root's file.
    fn attributes_of(&self, target: &BTreeMap<String, Entry>) -> Result<git2::Repository> {
        let r = git2::Repository::open_ext(
            &self.gitdir,
            git2::RepositoryOpenFlags::NO_SEARCH,
            std::iter::empty::<&std::ffi::OsStr>(),
        )
        .map_err(|e| words(&e))?;
        let mut idx = git2::Index::new().map_err(|e| words(&e))?;
        for (p, e) in target {
            if (p == ".gitattributes" || p.ends_with("/.gitattributes")) && e.plain() {
                idx.add(&tree_entry(p, e.id, e.mode as u32))
                    .map_err(|e| words(&e))?;
            }
        }
        r.set_index(&mut idx).map_err(|e| words(&e))?;
        Ok(r)
    }

    /// The working tree checked for what `writes` do, before the journal,
    /// so that only a crash stops a bringing in half way: no link on the
    /// way or at the place, a folder where a folder must be (a file there
    /// only when this sync removes it), a folder where a note comes only
    /// when it holds nothing but files this sync removes, every name and
    /// path within what the system takes, the folders writable, room on
    /// the disk; and nothing written over a change not committed (git's
    /// "would be overwritten by merge"), nor over a file git staged
    /// otherwise.
    fn check_disk(&self, writes: &[Write], host: &str) -> std::result::Result<(), SyncError> {
        let limits = self.disk_limits();
        let removed: BTreeSet<&str> = writes
            .iter()
            .filter(|w| w.after.is_none())
            .map(|w| w.path.as_str())
            .collect();
        let odb = self.repo.odb().map_err(|e| words(&e))?;
        let index = self.repo.index().map_err(|e| words(&e))?;
        let mut need: u64 = 0;
        let mut folders: BTreeSet<PathBuf> = BTreeSet::new();
        let mut dirty = Vec::new();
        let root_len = self.workdir.as_os_str().len();
        for w in writes {
            let rel = ssh::clean(&w.path, 120);
            if let Some(a) = w.after.as_deref() {
                if let Some(c) = w.path.split('/').find(|c| c.len() > limits.name_max) {
                    return Err(SyncError::refused(format!(
                        "{rel}: the name {} is longer than this disk takes ({} bytes), in what \
                         came from {host}: nothing was brought in. Rename it on the device that \
                         made it, then sync again.",
                        ssh::clean(c, 60),
                        limits.name_max
                    )));
                }
                if root_len + 1 + w.path.len() >= limits.path_max {
                    return Err(SyncError::refused(format!(
                        "{rel} is longer than this system takes for a path ({} bytes with the \
                         library’s folder), in what came from {host}: nothing was brought in. \
                         Rename it on the device that made it, then sync again.",
                        limits.path_max
                    )));
                }
                let id = Oid::from_str(a).map_err(|e| words(&e))?;
                let (size, _) = odb.read_header(id).map_err(|_| unreadable(host))?;
                need = need.saturating_add(size as u64);
            }
            // the way to it, and what is at its place
            let parts: Vec<&str> = w.path.split('/').collect();
            let mut at = self.workdir.clone();
            let mut folder_ok = false;
            for (i, part) in parts.iter().enumerate() {
                at.push(part);
                let prefix = parts[..=i].join("/");
                let last = i + 1 == parts.len();
                let m = match fs::symlink_metadata(&at) {
                    Ok(m) => m,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        if w.after.is_some()
                            && let Some(d) = at.parent()
                        {
                            folders.insert(d.to_path_buf());
                        }
                        break;
                    }
                    Err(e) => return Err(format!("{rel} could not be read: {e}.").into()),
                };
                if m.file_type().is_symlink() {
                    return Err(SyncError::refused(format!(
                        "{} is a link here, and what came from {host} writes {rel}: Panda does \
                         not write through links. Sync with git.",
                        ssh::clean(&prefix, 120)
                    )));
                }
                if !last {
                    if m.is_dir() {
                        continue;
                    }
                    // a file where a folder must be: written over only when
                    // this sync removes it (its own check below)
                    if w.after.is_none() || removed.contains(prefix.as_str()) {
                        break;
                    }
                    return Err(SyncError::refused(format!(
                        "{} is a file here where what came from {host} has a folder ({rel}): \
                         move or rename it, then sync again.",
                        ssh::clean(&prefix, 120)
                    )));
                }
                if m.is_dir() {
                    // a folder where a note comes: only one this sync
                    // empties (git's own rule)
                    if w.before.is_none() && w.after.is_some() {
                        if !self.only_removed(&at, &w.path, &removed) {
                            return Err(SyncError::refused(format!(
                                "{rel} is a folder here holding files not committed, where what \
                                 came from {host} has a note of that name: move them, then sync \
                                 again."
                            )));
                        }
                        folder_ok = true;
                    }
                } else if !m.is_file() {
                    return Err(SyncError::refused(format!(
                        "{rel} is not a file here (a device, a pipe), and changed at {host}: \
                         Panda writes files only. Sync with git."
                    )));
                }
                if w.after.is_some()
                    && let Some(d) = at.parent()
                {
                    folders.insert(d.to_path_buf());
                }
            }
            let before = w
                .before
                .as_deref()
                .map(|s| Oid::from_str(s).unwrap_or(Oid::ZERO_SHA1));
            let disk = self.on_disk(&w.path)?;
            let staged = index.get_path(Path::new(&w.path), 0).map(|e| e.id);
            let conflicted = (1..=3).any(|s| index.get_path(Path::new(&w.path), s).is_some());
            let after = w
                .after
                .as_deref()
                .map(|s| Oid::from_str(s).unwrap_or(Oid::ZERO_SHA1));
            // (a file that already holds what comes, staged as it was or
            // as it comes: a bringing in of the same stopped half way whose
            // journal was lost, which this one finishes; not the person's)
            let holds_after = match (after, disk) {
                (None, OnDisk::Absent) => true,
                (Some(a), OnDisk::File(d)) => a == d,
                _ => false,
            };
            let clean = holds_after
                || match (before, disk) {
                    (None, OnDisk::Absent) => true,
                    (None, OnDisk::Other) => folder_ok,
                    (Some(b), OnDisk::File(d)) => b == d,
                    _ => false,
                };
            let staged_ok = staged == before || (holds_after && staged == after);
            if !clean || !staged_ok || conflicted {
                dirty.push(w.path.clone());
            }
        }
        if !dirty.is_empty() {
            let n = dirty.len();
            let list: Vec<String> = dirty.iter().take(5).map(|p| ssh::clean(p, 120)).collect();
            return Err(SyncError::refused(format!(
                "{} changed here and not committed, and changed at {host} too: commit {} first \
                 (Commit…), then sync. ({}{})",
                if n == 1 { "A note is" } else { "Notes are" },
                if n == 1 { "it" } else { "them" },
                list.join(", "),
                if n > 5 {
                    format!(" and {} more", n - 5)
                } else {
                    String::new()
                }
            )));
        }
        for d in &folders {
            #[cfg(unix)]
            let may = rustix::fs::access(
                d,
                rustix::fs::Access::WRITE_OK | rustix::fs::Access::EXEC_OK,
            )
            .is_ok();
            #[cfg(windows)]
            let may = panda_windows::may_write_in(d);
            if !may {
                let shown = d
                    .strip_prefix(&self.workdir)
                    .map_or_else(|_| d.display().to_string(), |r| r.display().to_string());
                return Err(SyncError::refused(format!(
                    "Panda may not write in {} (the system refuses it), where what came from \
                     {host} goes: nothing was brought in.",
                    if shown.is_empty() {
                        "the library’s folder".to_string()
                    } else {
                        ssh::clean(&shown, 120)
                    }
                )));
            }
        }
        if let Some(free) = limits.free
            && need > free
        {
            return Err(SyncError::refused(format!(
                "There is not room on this disk for what came from {host} ({} MB to write, {} MB \
                 free): nothing was brought in. Make room, then sync again.",
                need.div_ceil(1 << 20),
                free >> 20
            )));
        }
        Ok(())
    }

    /// Whether the folder `at` (the repository's `rel`) holds nothing but
    /// files `removed` (no link, nothing else).
    fn only_removed(&self, at: &Path, rel: &str, removed: &BTreeSet<&str>) -> bool {
        let mut folders = vec![(at.to_path_buf(), rel.to_string())];
        while let Some((dir, rel)) = folders.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                return false;
            };
            for e in entries {
                let Ok(e) = e else { return false };
                let Some(name) = e.file_name().to_str().map(str::to_string) else {
                    return false;
                };
                let (path, child) = (e.path(), format!("{rel}/{name}"));
                match e.file_type() {
                    Ok(t) if t.is_dir() => folders.push((path, child)),
                    Ok(t) if t.is_file() && removed.contains(child.as_str()) => {}
                    _ => return false,
                }
            }
        }
        true
    }

    /// Brings in what was fetched: nothing (nothing came), the branch
    /// moved forward to it, or a merge commit of the two with the conflict
    /// rule; every file checked before the journal, the files written
    /// first, the branch moved last.
    fn bring_in(
        &self,
        up: &Upstream,
        theirs: Option<Oid>,
        who: &Fallback,
        run: &mut Run<'_>,
    ) -> std::result::Result<Synced, SyncError> {
        let mut out = Synced::default();
        let Some(theirs) = theirs else {
            return Ok(out);
        };
        let host = up.address.host();
        let (branch, ours) = self.branch()?;
        let base = match ours {
            None => None,
            Some(o) if o == theirs => return Ok(out),
            Some(o) => match self.repo.merge_base(o, theirs) {
                Ok(b) => Some(b),
                Err(e) if e.code() == ErrorCode::NotFound => {
                    return Err(SyncError::refused(format!(
                        "The history at {host} has nothing in common with this one: Panda does \
                         not bring it in. Sync with git."
                    )));
                }
                Err(e) => return Err(words(&e).into()),
            },
        };
        // nothing came that is not here already
        if base == Some(theirs) {
            return Ok(out);
        }
        let ours_files = self.files_of(ours)?;
        let theirs_files = self.files_of(Some(theirs))?;
        let forward = base == ours;
        let (target, copies, kept) = if forward {
            (theirs_files.clone(), Vec::new(), Vec::new())
        } else {
            let base_files = self.files_of(base)?;
            let m = merged(
                &self.repo,
                &base_files,
                &ours_files,
                &theirs_files,
                &Names {
                    device: run.device,
                    date: run.date,
                    max: self.disk_limits().name_max,
                },
            )?;
            (m.tree, m.copies, m.kept)
        };
        no_file_folder(&target)?;
        let writes = self.plan(&ours_files, &target, host)?;
        self.folds(&target, &writes, host)?;
        self.check_disk(&writes, host)?;
        // the merge commit, when there are two lines of history
        let to = if forward {
            theirs
        } else {
            let (who, _) = self.who(who).ok_or_else(|| super::no_identity(who))?;
            if self.signs() {
                return Err(super::SIGNED.to_string().into());
            }
            self.sync_links(up)?;
            let mut idx = git2::Index::new().map_err(|e| words(&e))?;
            for (p, e) in &target {
                idx.add(&tree_entry(p, e.id, e.mode as u32))
                    .map_err(|e| words(&e))?;
            }
            let tree_id = idx.write_tree_to(&self.repo).map_err(|e| words(&e))?;
            let tree = self.repo.find_tree(tree_id).map_err(|e| words(&e))?;
            let sig = |p: &(String, String)| {
                git2::Signature::now(&p.0, &p.1).map_err(|e| {
                    format!(
                        "Git’s name or email address for your commits cannot be put in a commit ({}).",
                        words(&e)
                    )
                })
            };
            let (author, committer) = (sig(&who.author)?, sig(&who.committer)?);
            let ours_c = self
                .repo
                .find_commit(ours.unwrap_or(Oid::ZERO_SHA1))
                .map_err(|e| words(&e))?;
            let theirs_c = self.repo.find_commit(theirs).map_err(|e| words(&e))?;
            let mut message = format!(
                "Merge branch '{}' of {}\n",
                up.merge.trim_start_matches("refs/heads/"),
                ssh::clean(&up.url, 300)
            );
            if !copies.is_empty() {
                message.push_str("\nKept both (the same lines changed on both sides):\n");
                for c in &copies {
                    message.push_str(&format!(
                        "\t{} (as it came)\n\t{} (this device's)\n",
                        c.path, c.copy
                    ));
                }
            }
            if !kept.is_empty() {
                message.push_str("\nRemoved on one side, changed on the other: kept, changed:\n");
                for k in &kept {
                    message.push_str(&format!("\t{}\n", k.path));
                }
            }
            self.repo
                .commit(
                    None,
                    &author,
                    &committer,
                    &message,
                    &tree,
                    &[&ours_c, &theirs_c],
                )
                .map_err(|e| words(&e))?
        };
        run.at(SyncStep::Objects)?;
        let journal = Journal {
            branch,
            from: ours.map(|o| o.to_string()),
            to: to.to_string(),
            writes,
        };
        self.sync_links(up)?;
        write_journal(run.journal, &journal)?;
        run.at(SyncStep::Journal)?;
        let f = self.finish(up, &journal, run)?;
        out.written = f.written;
        out.brought = self.count(theirs, ours)?;
        out.copies = copies
            .into_iter()
            .map(|c| Copy {
                commit: to.to_string(),
                ..c
            })
            .chain(f.copies)
            .collect();
        out.kept = kept.into_iter().chain(f.kept).collect();
        Ok(out)
    }

    /// A commit's files (`None`: none).
    fn files_of(&self, id: Option<Oid>) -> Result<BTreeMap<String, Entry>> {
        match id {
            None => Ok(BTreeMap::new()),
            Some(id) => {
                let c = self.repo.find_commit(id).map_err(|e| words(&e))?;
                let t = c.tree().map_err(|e| words(&e))?;
                flatten(&self.repo, Some(&t))
            }
        }
    }

    /// Refuses names a Mac or Windows takes for one (case, Unicode form)
    /// where bringing in writes one of them.
    fn folds(
        &self,
        tree: &BTreeMap<String, Entry>,
        writes: &[Write],
        host: &str,
    ) -> std::result::Result<(), SyncError> {
        let written: BTreeSet<&str> = writes
            .iter()
            .filter(|w| w.after.is_some())
            .map(|w| w.path.as_str())
            .collect();
        if written.is_empty() {
            return Ok(());
        }
        let mut seen: BTreeMap<String, String> = BTreeMap::new();
        for p in tree.keys() {
            // (each folder on the way too: `A/x` and `a/y` are one folder)
            let mut prefix = String::new();
            for (i, part) in p.split('/').enumerate() {
                if i > 0 {
                    prefix.push('/');
                }
                prefix.push_str(part);
                let key = crate::names::key(&prefix);
                match seen.get(&key) {
                    Some(other) if *other != prefix => {
                        let other = other.as_str();
                        let touches = |x: &str| {
                            written
                                .iter()
                                .any(|w| *w == x || w.starts_with(&format!("{x}/")))
                        };
                        if touches(other) || touches(&prefix) {
                            return Err(SyncError::refused(format!(
                                "{} and {} are one name on a Mac or Windows (they differ by case \
                                 or Unicode form only), in what came from {host}: Panda does not \
                                 write that. Rename one with git.",
                                ssh::clean(other, 120),
                                ssh::clean(&prefix, 120)
                            )));
                        }
                    }
                    Some(_) => {}
                    None => {
                        seen.insert(key, prefix.clone());
                    }
                }
            }
        }
        Ok(())
    }

    /// Finishes a bringing in stopped half way (its journal there): when
    /// the branch is still where it was, the files, the index and the
    /// branch; when it moved to where the journal says, the files and the
    /// index; when another git or another Panda moved it elsewhere
    /// meanwhile, or another branch is checked out, nothing (the journal
    /// is dropped: what was written is then a change not committed, which
    /// git shows, and which a later bringing in of the same takes as its
    /// own, `Repo::check_disk`). A journal that cannot be read, or whose
    /// form is not Panda's, is set aside and said.
    fn resume(&self, up: &Upstream, run: &mut Run<'_>) -> std::result::Result<Finished, SyncError> {
        let j = match read_journal(run.journal) {
            Ok(j) => j,
            Err(why) => return Err(set_aside(run.journal, &why)),
        };
        let (branch, tip) = self.branch()?;
        let from = j
            .from
            .as_deref()
            .map(|f| Oid::from_str(f).unwrap_or(Oid::ZERO_SHA1));
        let to = Oid::from_str(&j.to).map_err(|e| words(&e))?;
        if branch != j.branch || (tip != from && tip != Some(to)) {
            let _ = fs::remove_file(run.journal);
            flush_folder_of(run.journal);
            return Ok(Finished::default());
        }
        self.finish(up, &j, run)
    }

    /// The journal's files written, the index's entries for them, the
    /// branch moved from `from` to `to`, the journal removed. Each file
    /// holds, when its turn comes, what it held before (then it is
    /// written), what it is to hold (written already), or the person's
    /// text saved since the check (typed while this sync wrote, or after
    /// a kill): then the conflict rule, with "before" as the base, what
    /// came as theirs, the disk as ours: the merged text written (the
    /// index says what came, so the note shows as changed and not
    /// committed, which it is), or what came under the name and the
    /// disk's text beside it as a conflict copy. None is skipped; a
    /// folder or a link come meanwhile stops the sync before the branch
    /// moves, in words.
    fn finish(
        &self,
        up: &Upstream,
        j: &Journal,
        run: &mut Run<'_>,
    ) -> std::result::Result<Finished, SyncError> {
        let host = up.address.host();
        let id = |s: &Option<String>| s.as_deref().and_then(|x| Oid::from_str(x).ok());
        let to = Oid::from_str(&j.to).map_err(|e| words(&e))?;
        // (the folders the files coming need: a note removed there and
        // changed here meanwhile goes beside, out of the way)
        let needed: BTreeSet<String> = j
            .writes
            .iter()
            .filter(|w| w.after.is_some())
            .flat_map(|w| {
                let parts: Vec<&str> = w.path.split('/').collect();
                (1..parts.len())
                    .map(|i| parts[..i].join("/"))
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut to_files: Option<BTreeMap<String, Entry>> = None;
        let max = self.disk_limits().name_max;
        let mut out = Finished::default();
        let mut n = 0;
        self.sync_links(up)?;
        for w in &j.writes {
            let (before, after) = (id(&w.before), id(&w.after));
            let (disk, bytes) = self.read_disk(&w.path)?;
            let now = match disk {
                OnDisk::Absent => None,
                OnDisk::File(d) => Some(d),
                OnDisk::Other => {
                    return Err(SyncError::refused(format!(
                        "{} became a folder, a link or a file too large to read while Panda was \
                         bringing in what came from {host}: Panda does not write over it. Move \
                         it, then sync again (Sync now finishes what was begun).",
                        ssh::clean(&w.path, 120)
                    )));
                }
            };
            if now == after {
                // (written already, by this sync before a kill or a stop)
                out.written.push(w.path.clone());
                continue;
            }
            let mut copy_beside = |bytes: &[u8]| -> std::result::Result<String, SyncError> {
                if to_files.is_none() {
                    to_files = Some(self.files_of(Some(to))?);
                }
                let tree = to_files.as_ref().map_or(&BTreeMap::new(), |t| t).clone();
                let copy = copy_name(&w.path, run.device, run.date, max, &|c| {
                    tree.contains_key(c) || fs::symlink_metadata(self.workdir.join(c)).is_ok()
                });
                self.put(&copy, bytes, false)?;
                Ok(copy)
            };
            match (now == before, after, bytes) {
                (true, Some(a), _) => {
                    let blob = self.repo.find_blob(a).map_err(|e| words(&e))?;
                    self.put_out(&w.path, blob.content(), w.exec)?;
                    out.written.push(w.path.clone());
                }
                (true, None, _) => {
                    self.remove(&w.path)?;
                    out.written.push(w.path.clone());
                }
                // changed here and there: the conflict rule
                (false, Some(a), Some(mine)) => {
                    let stored = self.as_stored(&w.path, &mine, &self.settled_config()?)?;
                    let text = before.and_then(|b| {
                        let m = crate::merge::merge3(
                            &text_of(&self.repo, b)?,
                            &bytes_text(&stored)?,
                            &text_of(&self.repo, a)?,
                        );
                        (!m.conflict).then_some(m.text)
                    });
                    match text {
                        Some(t) => self.put_out(&w.path, t.as_bytes(), w.exec)?,
                        None => {
                            // (the person's text safe first)
                            let copy = copy_beside(&mine)?;
                            let blob = self.repo.find_blob(a).map_err(|e| words(&e))?;
                            self.put_out(&w.path, blob.content(), w.exec)?;
                            out.written.push(copy.clone());
                            out.copies.push(Copy {
                                path: w.path.clone(),
                                copy,
                                commit: String::new(),
                            });
                        }
                    }
                    out.written.push(w.path.clone());
                }
                // removed here meanwhile, changed there: the changed one kept
                (false, Some(a), None) => {
                    let blob = self.repo.find_blob(a).map_err(|e| words(&e))?;
                    self.put_out(&w.path, blob.content(), w.exec)?;
                    out.written.push(w.path.clone());
                    out.kept.push(Kept {
                        path: w.path.clone(),
                        removed_here: true,
                    });
                }
                // removed there, changed here meanwhile: kept; beside, when
                // a folder comes at its place
                (false, None, Some(mine)) => {
                    if needed.contains(&w.path) {
                        let copy = copy_beside(&mine)?;
                        self.remove(&w.path)?;
                        out.written.push(w.path.clone());
                        out.written.push(copy.clone());
                        out.copies.push(Copy {
                            path: w.path.clone(),
                            copy,
                            commit: String::new(),
                        });
                    } else {
                        out.kept.push(Kept {
                            path: w.path.clone(),
                            removed_here: false,
                        });
                    }
                }
                (false, None, None) => {}
            }
            n += 1;
            run.at(SyncStep::Wrote(n))?;
        }
        self.sync_links(up)?;
        self.index_to(j)?;
        run.at(SyncStep::Indexed)?;
        let from = id(&j.from);
        let (_, tip) = self.branch()?;
        if tip != Some(to) {
            if tip != from {
                return Err(MOVED_HERE.to_string().into());
            }
            let moved = match from {
                Some(f) => self.repo.reference_matching(
                    &j.branch,
                    to,
                    true,
                    f,
                    "pull: brought in by Panda",
                ),
                None => self
                    .repo
                    .reference(&j.branch, to, false, "pull: brought in by Panda"),
            };
            if let Err(e) = moved {
                return Err(match e.code() {
                    ErrorCode::Modified | ErrorCode::Exists => MOVED_HERE.to_string(),
                    ErrorCode::Locked => {
                        super::branch_locked(j.branch.trim_start_matches("refs/heads/"))
                    }
                    _ => words(&e),
                }
                .into());
            }
        }
        run.at(SyncStep::Moved)?;
        fs::remove_file(run.journal)
            .map_err(|e| format!("Panda’s journal could not be removed: {e}."))?;
        flush_folder_of(run.journal);
        Ok(out)
    }

    /// A file of the working tree written: every folder on the way a
    /// folder (made where absent; a link refused), the file a regular file
    /// or absent (a link refused), written as a save is (a temporary
    /// beside it, renamed over it), executable or not as git says.
    fn put(&self, path: &str, bytes: &[u8], exec: bool) -> Result<()> {
        if !writable_path(path) {
            return Err(format!("{path} is not a name Panda writes."));
        }
        let parts: Vec<&str> = path.split('/').collect();
        let mut at = self.workdir.clone();
        for part in &parts[..parts.len() - 1] {
            at.push(part);
            match fs::symlink_metadata(&at) {
                Ok(m) if m.is_dir() => {}
                Ok(_) => return Err(format!("{path}: a folder on its way is a link or a file.")),
                Err(_) => fs::create_dir(&at).map_err(|e| format!("{path}: {e}."))?,
            }
        }
        at.push(parts[parts.len() - 1]);
        if let Ok(m) = fs::symlink_metadata(&at)
            && !m.is_file()
        {
            return Err(format!(
                "{path} is a link or a folder here: Panda does not write over it."
            ));
        }
        crate::save::write_atomic(&at, bytes).map_err(|e| format!("{path}: {e}."))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(m) = fs::symlink_metadata(&at) {
                let mode = m.permissions().mode();
                let want = if exec {
                    mode | ((mode & 0o444) >> 2)
                } else {
                    mode & !0o111
                };
                if want != mode {
                    let _ = fs::set_permissions(&at, fs::Permissions::from_mode(want));
                }
            }
        }
        #[cfg(not(unix))]
        let _ = exec;
        Ok(())
    }

    /// A file of the working tree removed (a regular file only), and the
    /// folders it leaves empty.
    fn remove(&self, path: &str) -> Result<()> {
        if !writable_path(path) {
            return Err(format!("{path} is not a name Panda writes."));
        }
        let Some((at, _)) = self.look(path, path)? else {
            return Ok(());
        };
        fs::remove_file(&at).map_err(|e| format!("{path}: {e}."))?;
        let mut dir = at.parent().map(Path::to_path_buf);
        while let Some(d) = dir {
            if d == self.workdir || !d.starts_with(&self.workdir) {
                break;
            }
            if fs::remove_dir(&d).is_err() {
                break;
            }
            dir = d.parent().map(Path::to_path_buf);
        }
        Ok(())
    }

    /// The index's entries for the journal's files made what the journal
    /// says (`after`), under git's lock, as a commit writes them.
    fn index_to(&self, j: &Journal) -> Result<()> {
        if j.writes.is_empty() {
            return Ok(());
        }
        let lock_path = self.gitdir.join("index.lock");
        let lock_file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(super::LOCKED.to_string());
            }
            Err(e) => return Err(format!("The index could not be locked: {e}.")),
        };
        let mut lock = Lock {
            path: lock_path.clone(),
            armed: true,
        };
        let index_path = self.gitdir.join("index");
        let mut lock_file = lock_file;
        let existed = match fs::File::open(&index_path) {
            Ok(f) => {
                let m = f.metadata().map_err(|e| e.to_string())?;
                if !m.is_file() || m.len() > super::ALLOC_MAX as u64 {
                    return Err(super::NOT_FILES.to_string());
                }
                std::io::copy(&mut f.take(super::ALLOC_MAX as u64), &mut lock_file)
                    .map_err(|e| format!("The index could not be copied: {e}."))?;
                true
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            Err(e) => return Err(format!("The index could not be read: {e}.")),
        };
        drop(lock_file);
        let fresh = self.gitdir.join("index.lock.panda");
        let at = if existed {
            lock_path.clone()
        } else {
            fresh.clone()
        };
        if !existed {
            let _ = fs::remove_file(&fresh);
        }
        let mut fresh_lock = Lock {
            path: fresh.clone(),
            armed: !existed,
        };
        {
            let mut index = git2::Index::open(&at).map_err(|e| words(&e))?;
            for w in &j.writes {
                let p = Path::new(&w.path);
                match w.after.as_deref().and_then(|a| Oid::from_str(a).ok()) {
                    Some(a) => {
                        let mode = if w.exec { EXEC } else { FILE } as u32;
                        let entry = match (self.look(&w.path, &w.path), self.on_disk(&w.path)) {
                            (Ok(Some((_, m))), Ok(OnDisk::File(d))) if d == a => {
                                entry_of(&w.path, a, mode, &m)
                            }
                            // (the disk holds another text: git looks
                            // at it again, and shows it changed)
                            _ => tree_entry(&w.path, a, mode),
                        };
                        index.add(&entry).map_err(|e| words(&e))?;
                    }
                    None => {
                        if index.get_path(p, 0).is_some() {
                            index.remove_path(p).map_err(|e| words(&e))?;
                        }
                    }
                }
            }
            index.write().map_err(|e| words(&e))?;
        }
        if !existed {
            crate::save::rename(&fresh, &lock_path).map_err(|e| e.to_string())?;
            fresh_lock.armed = false;
        }
        crate::save::sync_file(&lock_path).map_err(|e| e.to_string())?;
        crate::save::rename(&lock_path, &index_path).map_err(|e| e.to_string())?;
        lock.armed = false;
        if let Ok(d) = fs::File::open(&self.gitdir) {
            let _ = d.sync_all();
        }
        Ok(())
    }

    /// Sends the branch to its upstream, never forced: refused by Panda
    /// itself unless the remote's branch is where this sync's fetch saw it
    /// (`confirmed`; `None`: the remote has no such branch) (then
    /// [`MOVED_THERE`]); the commits sent.
    fn push(
        &self,
        up: &Upstream,
        confirmed: Option<Oid>,
        session: &Arc<Session>,
    ) -> std::result::Result<usize, SyncError> {
        let host = up.address.host().to_string();
        let (_, local) = self.branch()?;
        let Some(local) = local else {
            return Ok(0);
        };
        let tracking = confirmed;
        if tracking == Some(local) {
            return Ok(0);
        }
        if let Some(t) = tracking
            && !self
                .repo
                .graph_descendant_of(local, t)
                .map_err(|e| words(&e))?
        {
            return Err(SyncError::refused(format!(
                "The branch is behind {}: sync again to bring it in first.",
                up.name()
            )));
        }
        let n = self.count(local, tracking)?;
        let expected = tracking.unwrap_or(Oid::ZERO_SHA1);
        let mut moved = false;
        let mut rejected: Option<String> = None;
        let spec = format!("{}:{}", up.branch, up.merge);
        let ran = ssh::with_session(session, || -> std::result::Result<(), git2::Error> {
            let mut remote = self.repo.remote_anonymous(ssh::URL)?;
            if remote.url().ok() != Some(ssh::URL) || remote.pushurl().is_ok_and(|p| p.is_some()) {
                return Err(git2::Error::from_str(REWRITTEN));
            }
            let mut cb = git2::RemoteCallbacks::new();
            cb.push_negotiation(|updates| {
                for u in updates {
                    let ours = u.dst_refname().ok() == Some(up.merge.as_str())
                        && u.src_refname().ok() == Some(up.branch.as_str())
                        && u.dst() == local;
                    if !ours {
                        return Err(git2::Error::from_str("Panda sends its branch only"));
                    }
                    if u.src() != expected {
                        moved = true;
                        return Err(git2::Error::from_str(MOVED_THERE));
                    }
                }
                if updates.len() != 1 {
                    return Err(git2::Error::from_str("Panda sends its branch only"));
                }
                Ok(())
            });
            cb.push_update_reference(|_, status| {
                if let Some(s) = status {
                    rejected = Some(ssh::clean(s, ssh::WORDS_SHOWN));
                }
                Ok(())
            });
            let mut po = git2::PushOptions::new();
            po.remote_callbacks(cb);
            remote.push(&[spec.as_str()], Some(&mut po))
        });
        let Some(ran) = ran else {
            return Err(SyncError::refused(
                "Panda’s ssh transport could not be set up (libgit2 refused it).",
            ));
        };
        if moved {
            return Err(SyncError::refused(MOVED_THERE));
        }
        if let Err(e) = ran {
            return Err(network_error(&host, &session.outcome(), &e));
        }
        if let Some(r) = rejected {
            return Err(SyncError::refused(format!(
                "{host} refused the branch ({r}): nothing was sent."
            )));
        }
        self.sync_links(up)?;
        self.repo
            .reference(&up.tracking, local, true, "update by push")
            .map_err(|e| ref_error(&e, up))?;
        Ok(n)
    }
}

/// The words when the remote's branch moved between the fetch and the
/// push (then Panda fetches and brings in again, once).
pub const MOVED_THERE: &str = "The remote’s branch moved while Panda was syncing (another device \
     sent changes meanwhile): sync again.";

/// The words when the branch moved here while a sync brought changes in.
pub const MOVED_HERE: &str = "The branch moved while Panda was bringing changes in (another git \
     committed): what came is written in the notes but not committed; sync again.";

const REWRITTEN: &str = "the remote’s address was rewritten by the repository’s configuration";

/// A sync stopped by the person: while it was writing what came (then
/// the next Sync now finishes it), or before (nothing of it believed).
fn stopped(writing: bool) -> SyncError {
    SyncError::of(
        Failed::Stopped,
        if writing { STOPPED_WRITING } else { STOPPED },
    )
}

/// The words for a sync the person stopped before it wrote anything.
pub const STOPPED: &str = "Sync stopped by you: nothing of what came was brought in or sent.";

/// The words for a sync the person stopped while it wrote what came.
pub const STOPPED_WRITING: &str = "Sync stopped by you while it was writing what came: Sync now \
     finishes it.";

/// A remote-tracking branch not moved: another sync at work (another
/// Panda's, or git's own fetch) holds its lock.
/// The folder that holds `file` flushed (a rename or a removal in it
/// made durable).
fn flush_folder_of(file: &Path) {
    if let Some(d) = file.parent()
        && let Ok(f) = fs::File::open(d)
    {
        let _ = f.sync_all();
    }
}

/// The journal written at `at`: a temporary beside it made exclusively,
/// flushed, renamed over it, the folder flushed.
fn write_journal(at: &Path, j: &Journal) -> Result<()> {
    use std::io::Write as _;
    let mut name = at.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    let tmp = at.with_file_name(name);
    let _ = fs::remove_file(&tmp);
    let bytes = serde_json::to_vec(j).map_err(|e| e.to_string())?;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| format!("Panda’s journal could not be written: {e}."))?;
    f.write_all(&bytes)
        .and_then(|()| f.sync_all())
        .map_err(|e| format!("Panda’s journal could not be written: {e}."))?;
    drop(f);
    crate::save::rename(&tmp, at)
        .map_err(|e| format!("Panda’s journal could not be written: {e}."))?;
    flush_folder_of(at);
    Ok(())
}

/// The journal at `at`, read with care: a regular file (not a link), at
/// most [`JOURNAL_MAX`], of Panda's form (a branch's name, commits' and
/// blobs' ids, paths Panda writes). The form guards against damage (a
/// disk's, a half-written file's); it proves nothing about who wrote the
/// file: that the journal is Panda's own comes from where it is, Panda's
/// data folder, which nothing in the library names or reaches.
fn read_journal(at: &Path) -> Result<Journal> {
    let m = fs::symlink_metadata(at).map_err(|e| e.to_string())?;
    if !m.is_file() || m.len() > JOURNAL_MAX {
        return Err("it is not a file Panda writes".to_string());
    }
    let mut bytes = Vec::new();
    fs::File::open(at)
        .and_then(|f| f.take(JOURNAL_MAX).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    let j: Journal = serde_json::from_slice(&bytes).map_err(|_| "it cannot be read".to_string())?;
    let oid = |s: &str| Oid::from_str(s).is_ok();
    if !j.branch.starts_with("refs/heads/")
        || !git2::Reference::is_valid_name(&j.branch)
        || !oid(&j.to)
        || j.from.as_deref().is_some_and(|f| !oid(f))
        || j.writes.iter().any(|w| {
            !writable_path(&w.path)
                || w.before.as_deref().is_some_and(|b| !oid(b))
                || w.after.as_deref().is_some_and(|a| !oid(a))
        })
    {
        return Err("its form is not Panda’s".to_string());
    }
    Ok(j)
}

/// A journal that cannot be read set aside (renamed beside it, not acted
/// on), and the words that say so, once. What it had written is then a
/// change not committed, which the next bringing in of the same takes as
/// its own.
fn set_aside(at: &Path, why: &str) -> SyncError {
    let mut name = at.file_name().unwrap_or_default().to_os_string();
    name.push(".set-aside");
    let aside = at.with_file_name(name);
    let moved = crate::save::rename(at, &aside).is_ok();
    flush_folder_of(at);
    let why = ssh::clean(why, 300);
    SyncError::refused(if moved {
        format!(
            "Panda’s record of a sync stopped half way, in its data folder, cannot be read \
             ({why}): it did nothing of it, and set it aside ({}). Sync again.",
            aside.display()
        )
    } else {
        format!(
            "Panda’s record of a sync stopped half way, in its data folder, cannot be read \
             ({why}), and could not be set aside: remove {}, then sync again.",
            at.display()
        )
    })
}

fn ref_error(e: &git2::Error, up: &Upstream) -> SyncError {
    if e.code() == ErrorCode::Locked {
        return SyncError::refused(format!(
            "Another sync of this library is under way (another Panda, or git) and holds {}: sync \
             again when it has ended.",
            up.name()
        ));
    }
    SyncError::refused(words(e))
}

fn unreadable(host: &str) -> SyncError {
    SyncError::refused(format!(
        "What came from {host} cannot be read whole (part of it left out, or damaged): nothing \
         was brought in. Sync with git."
    ))
}

/// An index entry for a file not on disk as committed (no times: git
/// looks at the file again).
fn tree_entry(path: &str, id: Oid, mode: u32) -> git2::IndexEntry {
    let zero = git2::IndexTime::new(0, 0);
    git2::IndexEntry {
        ctime: zero,
        mtime: zero,
        dev: 0,
        ino: 0,
        mode,
        uid: 0,
        gid: 0,
        file_size: 0,
        id,
        flags: path.len().min(0xfff) as u16,
        flags_extended: 0,
        path: path.as_bytes().to_vec(),
    }
}

/// A regex's special characters escaped (a remote's name is plain, but
/// `.` is one).
fn regex_quote(s: &str) -> String {
    s.chars()
        .flat_map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                vec![c]
            } else {
                vec!['\\', c]
            }
        })
        .collect()
}

/// A failed fetch or push, in words: Panda's ending of the connection,
/// then `ssh`'s own words, then libgit2's.
fn network_error(host: &str, o: &ssh::Outcome, e: &git2::Error) -> SyncError {
    let said = if o.stderr.is_empty() {
        String::new()
    } else {
        format!(" ssh said: {}", o.stderr)
    };
    let has = |needles: &[&str]| needles.iter().any(|n| o.stderr.contains(n));
    match o.ended {
        Some(Ended::Idle) => {
            return SyncError::of(
                Failed::NotAnswering,
                format!(
                    "{host} does not answer: nothing came for {} s, and Panda ended the \
                     connection.",
                    IDLE.as_secs()
                ),
            );
        }
        Some(Ended::Slow) => {
            return SyncError::of(
                Failed::NotAnswering,
                format!(
                    "{host} answers too slowly (less than {} KB a second after {} minutes): \
                     Panda ended the connection. Sync this library with git once.",
                    RATE >> 10,
                    GRACE.as_secs() / 60
                ),
            );
        }
        Some(Ended::TooLarge) => {
            return SyncError::refused(format!(
                "{host} sent more than Panda takes in one sync ({} MB): nothing of it was \
                 believed. Sync this library with git once.",
                PACK_MAX >> 20
            ));
        }
        Some(Ended::Stopped) => return stopped(false),
        None => {}
    }
    if let Some(f) = &o.failure {
        return own_error(host, o, f);
    }
    if o.own && o.started {
        // (the host's own words, never read as ssh's: a host could write
        // anything there)
        let said = if o.stderr.is_empty() {
            String::new()
        } else {
            format!(" {host} said: {}", o.stderr)
        };
        return SyncError::refused(format!(
            "Sync with {host} failed ({}).{said}",
            ssh::clean(e.message(), 200)
        ));
    }
    if !o.started {
        if e.message() == REWRITTEN {
            return SyncError::refused(
                "The repository’s configuration rewrites the remote’s address for libgit2: \
                 Panda does not sync it. Sync with git.",
            );
        }
        return SyncError::refused(format!(
            "ssh could not be started: {}.",
            ssh::clean(e.message(), 200)
        ));
    }
    if has(&[
        "Could not resolve hostname",
        "Name or service not known",
        "Temporary failure in name resolution",
        "nodename nor servname",
        "Network is unreachable",
        "No route to host",
    ]) {
        return SyncError::of(
            Failed::Offline,
            format!("{host} cannot be reached: this device seems offline.{said}"),
        );
    }
    if has(&[
        "Connection timed out",
        "Operation timed out",
        "Connection refused",
        "Connection reset",
        "Connection closed by",
        "timed out during banner exchange",
    ]) {
        return SyncError::of(
            Failed::NotAnswering,
            format!("{host} does not answer.{said}"),
        );
    }
    if has(&["Host key verification failed", "IDENTIFICATION HAS CHANGED"]) {
        return SyncError::refused(format!(
            "{host}’s key is not known to ssh here, or it changed: connect once with ssh {host} \
             in a terminal to check it, then sync again.{said}"
        ));
    }
    if has(&["Permission denied"]) {
        return SyncError::refused(format!(
            "{host} refused the keys ssh offered. If your key has a passphrase, add it to your \
             agent (ssh-add) and sync again: Panda never asks for it.{said}"
        ));
    }
    if !said.is_empty() {
        return SyncError::refused(format!("Sync with {host} failed.{said}"));
    }
    SyncError::refused(format!(
        "Sync with {host} failed: {}.",
        ssh::clean(e.message().trim_end_matches('.'), ssh::WORDS_SHOWN)
    ))
}

/// GitHub's page of its SSH keys' fingerprints.
pub const GITHUB_KEYS_PAGE: &str = "https://docs.github.com/en/authentication/keeping-your-account-and-data-secure/githubs-ssh-key-fingerprints";

/// Panda's own SSH's failure, in words: what happened, what it may mean,
/// what to do (DESIGN, "Panda's own SSH").
pub(crate) fn own_error(host: &str, o: &ssh::Outcome, f: &Failure) -> SyncError {
    let said = if o.stderr.is_empty() {
        String::new()
    } else {
        format!(" {host} said: {}", o.stderr)
    };
    match f {
        Failure::Offline(why) => SyncError::of(
            Failed::Offline,
            format!("{host} cannot be reached: this device seems offline ({why})."),
        ),
        Failure::NotAnswering(why) => SyncError::of(
            Failed::NotAnswering,
            format!("{host} does not answer ({why})."),
        ),
        Failure::NewHost(k) => SyncError {
            kind: Failed::NewHost,
            message: format!(
                "Panda has not connected to {host} before. Its key’s fingerprint is {} ({}): \
                 trust it only if it is the one {host}’s owner publishes, then sync again.",
                k.fingerprint, k.kind
            ),
            host: Some(Box::new(k.clone())),
        },
        Failure::Changed {
            seen,
            known,
            built_in: true,
        } => SyncError {
            kind: Failed::Refused,
            message: format!(
                "{host}’s key is not one of the keys Panda knows for it (it sent {}; Panda knows \
                 {}). Someone may be between this device and {host}: nothing was sent. If GitHub \
                 has replaced its keys (it announces it, and lists them at {}), a newer Panda \
                 knows the new ones.",
                seen.fingerprint,
                known.join(", "),
                GITHUB_KEYS_PAGE
            ),
            host: Some(Box::new(seen.clone())),
        },
        Failure::Changed { seen, known, .. } => SyncError {
            kind: Failed::Refused,
            message: format!(
                "{host}’s key has changed: it sent {}, and Panda knows {}. Someone may be \
                 between this device and {host}, or {host}’s owner replaced its key. Nothing \
                 was sent. Ask {host}’s owner which key is its own before anything else; if \
                 they replaced it, forget {host} in Panda’s SSH key (the command list’s \"Git: \
                 Panda’s SSH key\"), then sync again.",
                seen.fingerprint,
                known.join(", ")
            ),
            host: Some(Box::new(seen.clone())),
        },
        Failure::Weak { what, theirs } => SyncError::refused(format!(
            "{host} offers no {what} that Panda accepts (it offers: {theirs}): Panda accepts \
             only today’s ways of securing a connection, and does not sync with it. Its owner \
             can update its SSH server; or sync this library with git."
        )),
        Failure::AuthRefused { user } => SyncError::refused(format!(
            "{host} refused Panda’s key (as {user}). Add Panda’s key to your account on \
             {host}: the command list’s “Git: Panda’s SSH key” shows it, with Copy and the \
             way to add it; then sync again.{said}"
        )),
        Failure::Key(why) => SyncError::refused(format!("Panda’s key could not be used: {why}")),
        Failure::ExecRefused => SyncError::refused(format!(
            "{host} refused to run git for this repository: it may not be there, or your \
             account may not reach it.{said}"
        )),
        Failure::Protocol(why) => SyncError::refused(format!(
            "The connection to {host} failed ({why}): nothing of it was believed.{said}"
        )),
    }
}

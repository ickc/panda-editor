//! Git in Panda (DESIGN, "Git in Panda", "Commit and discard"):
//! the first writes to a repository. **Commit…** takes every change of the
//! library, or the notes ticked, as `git commit --only PATHS` takes them
//! (the paths' text in the working tree, nothing else of the index); a
//! **note's changes discarded** go back to the last commit's text, written
//! by the server as any restore is (so the note's History keeps what was
//! discarded): this module only says what to write.
//!
//! The server lets a page reach these only when the process was started
//! with `--git` (the applications: always; DESIGN, decision 5).
//!
//! What a commit writes, in this order, and what a kill leaves at each
//! step (each tested, `commit_tests`):
//!
//! 1. **Objects**: a blob for each note taken (its bytes as they are on
//!    disk, read by Panda through the checks of [`Repo::read_plain`]: no
//!    link, no filter), the tree, the commit. Content-addressed and
//!    referenced by nothing yet: a kill here leaves loose objects git's
//!    own `gc` removes, and nothing else changed.
//! 2. **The index's lock** (`index.lock`, made exclusively, git's own
//!    lock): another git at work now is refused. The index is copied into
//!    it and the notes' entries changed there (the other entries, what
//!    another git staged included, untouched), then flushed to disk.
//! 3. **The branch**, moved from the commit read at the start to the new
//!    one by compare-and-swap (libgit2 locks the reference): another git
//!    that committed meanwhile makes this fail, the lock is removed, and
//!    nothing is changed (the objects of 1 are left to `gc`).
//! 4. **The index**: the lock renamed over it, the folder flushed.
//!
//! A kill between 3 and 4 (microseconds) leaves the branch moved and the
//! lock behind: git then says "Another git process seems to be running"
//! and the person removes `.git/index.lock`, as after a `git commit`
//! killed at that moment; the notes' text is in the commit and on disk.
//! The working tree is never written; hooks never run (libgit2 has none);
//! nothing is signed (a repository that asks for signed commits is
//! refused); a commit is never amended and no other commit rewritten.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use git2::{
    AttrCheckFlags, AttrValue, ErrorCode, IndexEntry, IndexTime, ObjectType, Status, StatusOptions,
};
use serde::{Deserialize, Serialize};

use super::{Mark, Repo, Result, bounded, endings, words};
use crate::library;

/// The largest file a commit takes: the largest Panda reads whole (a
/// notebook's cap, [`library::NOTEBOOK_MAX`]), which libgit2 writes under
/// its allocator's cap ([`super::ALLOC_MAX`]; measured: DESIGN).
pub const COMMIT_FILE_MAX: u64 = library::NOTEBOOK_MAX;

/// The most changes listed for Commit… (as the marks: [`super::MARKS_MAX`]
/// and [`super::MARKS_BYTES`]); past either, none are, and Commit… says to
/// commit with git.
pub const CHANGES_MAX: usize = super::MARKS_MAX;

/// The most bytes one commit reads and stores (DESIGN, "Commit
/// and discard"; measured): 8 GB took 107 s (13 ms a
/// MB, the bytes zlib cannot shrink), as long as the first commit of the
/// most notes listed (100,000: 139 s); past it, commit fewer at a time.
pub const COMMIT_BYTES_MAX: u64 = 8 << 30;

fn too_much(total: u64) -> String {
    format!(
        "The files chosen are {} MB together, more than Panda commits at once ({} MB): commit \
         fewer at a time, or commit them with git.",
        total >> 20,
        COMMIT_BYTES_MAX >> 20
    )
}

/// The words for no name and address, in this build (the
/// global name is one the sandboxed application
/// could not read).
pub fn no_identity(f: &Fallback) -> String {
    const KEYS: &str = "\"git\": {\"name\": \"Your Name\", \"email\": \"you@example.com\"}";
    let opener = f
        .settings_menu
        .as_deref()
        .unwrap_or("settings.json: the manual’s page Settings says where it is");
    if f.application {
        format!(
            "Git has no name and email address for your commits here, and Panda’s application \
             cannot read git’s global configuration. Put them in Panda’s settings ({opener}): \
             {KEYS}. Or set them for this repository only, in a terminal in its folder: git \
             config user.name \"Your Name\", then git config user.email you@example.com."
        )
    } else {
        format!(
            "Git has no name and email address for your commits here: Panda uses git’s \
             (user.name and user.email) and makes none up. Set them in a terminal: git config \
             --global user.name \"Your Name\", then git config --global user.email \
             you@example.com. Or put them in Panda’s settings ({opener}): {KEYS}."
        )
    }
}

/// Who commits where git names no one, and how this build says what to do:
/// the server's own (its settings file, its build), never a page's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fallback {
    /// The person's settings' `git` (`crate::user::GitPerson`).
    pub person: Option<crate::user::GitPerson>,
    /// An application's server (the Mac's, sandboxed; iOS's): git's global
    /// configuration is not read there, by the shell's word.
    pub application: bool,
    /// The menu item that opens the settings file (the Mac application's
    /// "Panda > Settings…", say); `None`: Panda's menu's line that names it.
    pub settings_menu: Option<String>,
}
pub const LOCKED: &str = "Another git is at work in this repository (its index is locked: \
     .git/index.lock). Panda waits for it: try again when it is done. If no git is running, one \
     was stopped half way: remove .git/index.lock.";
pub const DETACHED: &str = "No branch is checked out (a detached HEAD): Panda commits only on a \
     branch, so that the commit is not lost at the next checkout. Check out a branch with git first.";
pub const SIGNED: &str = "This repository signs its commits (commit.gpgSign): Panda does not sign, \
     so it does not commit here. Commit with git.";
pub const NOTHING: &str = "Nothing to commit: the notes chosen are as they are in the last commit.";
pub const MOVED: &str = "The branch moved while Panda was committing (another git committed): \
     nothing was committed. Look at the changes again and commit.";
pub const EMPTY_MESSAGE: &str = "A commit needs a message.";
pub const TOO_MANY: &str = "Too many changes to list here (more than 100,000 files, or 8 MB of \
     their names): commit with git.";
/// The words for a branch's lock left behind.
pub fn branch_locked(branch: &str) -> String {
    format!(
        "Another git is at work on the branch {branch} (its lock is there: \
         .git/refs/heads/{branch}.lock). Panda waits for it: try again when it is done. If no git \
         is running, one was stopped half way: remove .git/refs/heads/{branch}.lock."
    )
}
pub const STAGED: &str = "has changes staged with git that are not the last commit’s: Panda does \
     not change what git staged. Discard them with git (git restore --staged --worktree).";

/// The words for another git's operation under way.
pub(super) fn doing_words(state: git2::RepositoryState) -> Option<&'static str> {
    use git2::RepositoryState as S;
    Some(match state {
        S::Clean => return None,
        S::Merge => "merge",
        S::Revert | S::RevertSequence => "revert",
        S::CherryPick | S::CherryPickSequence => "cherry-pick",
        S::Bisect => "bisect",
        S::Rebase | S::RebaseInteractive | S::RebaseMerge => "rebase",
        S::ApplyMailbox | S::ApplyMailboxOrRebase => "git am",
    })
}

/// A changed file of the library, for Commit… (VS Code's letters; `D`
/// removed, which the marks only count).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub mark: Mark,
    /// A link (or a file that became one, or the other way): Panda
    /// commits and discards none; listed, its box off, left out of "every
    /// change".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub link: bool,
    /// Its changes cannot be discarded by Panda (a file Panda does not
    /// open, removed or changed; a link; added or conflicted with git):
    /// git's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_discard: bool,
}

/// What Commit… shows: the changes, the branch, who commits, and why it
/// cannot now (in words), if it cannot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Changes {
    pub files: Vec<Change>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub too_many: bool,
    /// The branch a commit goes on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// `Name <email>`, as git reads them, or from the person's settings
    /// where git names no one; absent: none ([`no_identity`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// `author` is the person's settings', git naming no one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_settings: bool,
    /// Why nothing can be committed or discarded now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// A commit made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Committed {
    /// The commit's whole id.
    pub id: String,
    /// How many notes it took.
    pub count: usize,
    pub branch: String,
}

/// What a note's changes discarded writes (the server writes it, as a
/// restore: DESIGN, "Commit and discard").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Discard {
    /// The note's text becomes these bytes (its text in the last commit).
    Restore(Vec<u8>),
    /// A note not in git: removed (to Panda's trash).
    Remove,
    /// A note removed since the last commit: made again with these bytes,
    /// executable if it was so in the last commit.
    Revive(Vec<u8>, bool),
}

/// Who a commit is by: `author.*` over `user.*`, and `committer.*` over
/// `user.*`, as git reads them (no guess from the machine's name or an
/// environment variable).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub author: (String, String),
    pub committer: (String, String),
}

/// The identity in `config`, or `None` when a name or an address is
/// missing.
pub fn identity_in(config: &git2::Config) -> Option<Identity> {
    let get = |k: &str| config.get_string(k).ok().filter(|s| !s.trim().is_empty());
    let user = (get("user.name"), get("user.email"));
    let author = (
        get("author.name").or_else(|| user.0.clone())?,
        get("author.email").or_else(|| user.1.clone())?,
    );
    let committer = (
        get("committer.name").or_else(|| user.0.clone())?,
        get("committer.email").or_else(|| user.1.clone())?,
    );
    Some(Identity { author, committer })
}

/// A step of a commit, for the tests' kills ([`Repo::commit_with`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The notes taken, checked and sized (before any is read): how many,
    /// and their bytes on disk (the server's allowance grows with them).
    Sized { notes: usize, bytes: u64 },
    /// The blobs, the tree and the commit written.
    Objects,
    /// The index's lock taken and the new index written into it.
    Locked,
    /// The branch moved.
    Moved,
}

/// `index.lock`, held: removed when dropped unless kept (a commit
/// finished, the lock renamed over the index) or the process "killed" (a
/// test's).
pub(super) struct Lock {
    pub(super) path: std::path::PathBuf,
    pub(super) armed: bool,
}

impl Drop for Lock {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// A file read for a commit: its bytes and what `fstat` said of it.
struct Read_ {
    bytes: Vec<u8>,
    meta: fs::Metadata,
}

impl Repo {
    /// Why nothing can be written in this repository now, in words:
    /// another git's operation under way, its lock, `HEAD` or the index not
    /// plain files. (A detached `HEAD` and signing are the commit's.)
    pub fn writable(&self) -> Result<()> {
        self.plain_files()?;
        // (found so, and still so: nothing written through a link)
        super::confined(&self.gitdir, &self.commondir, &self.repo)?;
        if let Some(d) = doing_words(self.repo.state()) {
            return Err(format!(
                "Another git is in the middle of a {d} in this repository: Panda changes nothing \
                 until it is finished or aborted."
            ));
        }
        if fs::symlink_metadata(self.gitdir.join("index.lock")).is_ok() {
            return Err(LOCKED.to_string());
        }
        // (the branch's own lock: a commit moves it; a detached HEAD is
        // the commit's to say)
        if let Ok((branch, _)) = self.branch()
            && fs::symlink_metadata(self.commondir.join(format!("{branch}.lock"))).is_ok()
        {
            return Err(branch_locked(branch.trim_start_matches("refs/heads/")));
        }
        Ok(())
    }

    /// The branch `HEAD` names (`refs/heads/NAME`) and the commit it is at
    /// (`None`: no commit yet); a detached `HEAD`, or one that names
    /// something else, is refused.
    pub(super) fn branch(&self) -> Result<(String, Option<git2::Oid>)> {
        let head = self.repo.find_reference("HEAD").map_err(|e| words(&e))?;
        let target = match head.symbolic_target() {
            Ok(Some(t)) => t.to_string(),
            _ => return Err(DETACHED.to_string()),
        };
        if !target.starts_with("refs/heads/") || !git2::Reference::is_valid_name(&target) {
            return Err(DETACHED.to_string());
        }
        match self.repo.find_reference(&target) {
            Ok(r) => match (r.kind(), r.target()) {
                (Some(git2::ReferenceType::Direct), Some(id)) => Ok((target, Some(id))),
                _ => Err(DETACHED.to_string()),
            },
            Err(e) if e.code() == ErrorCode::NotFound => Ok((target, None)),
            Err(e) => Err(words(&e)),
        }
    }

    /// Who commits here, as git reads it (the repository's configuration,
    /// then the person's and the system's).
    pub fn identity(&self) -> Option<Identity> {
        let mut c = self.repo.config().ok()?;
        identity_in(&c.snapshot().ok()?)
    }

    pub(super) fn signs(&self) -> bool {
        self.repo
            .config()
            .and_then(|mut c| c.snapshot())
            .and_then(|c| c.get_bool("commit.gpgsign"))
            .unwrap_or(false)
    }

    /// Who commits: git's identity, or else the person's settings' (then
    /// `true`); author and committer the same pair from the settings.
    pub(super) fn who(&self, f: &Fallback) -> Option<(Identity, bool)> {
        if let Some(i) = self.identity() {
            return Some((i, false));
        }
        let p = f.person.as_ref()?;
        let pair = (p.name.clone(), p.email.clone());
        Some((
            Identity {
                author: pair.clone(),
                committer: pair,
            },
            true,
        ))
    }

    /// What Commit… shows (never writes), git's identity only.
    pub fn changes(&self) -> Result<Changes> {
        self.changes_as(&Fallback::default())
    }

    /// [`Repo::changes`], with who commits where git names no one.
    pub fn changes_as(&self, f: &Fallback) -> Result<Changes> {
        bounded(|| self.changes_read(f))
    }

    fn changes_read(&self, f: &Fallback) -> Result<Changes> {
        let (files, too_many) = self.changed_files()?;
        let who = self.who(f);
        let mut out = Changes {
            files,
            too_many,
            author: who
                .as_ref()
                .map(|(i, _)| format!("{} <{}>", i.author.0, i.author.1)),
            from_settings: who.is_some_and(|(_, s)| s),
            ..Changes::default()
        };
        if let Ok((b, _)) = self.branch() {
            out.branch = Some(super::cut_name(b.trim_start_matches("refs/heads/")));
        }
        let refused = self.writable().and_then(|()| self.branch()).and_then(|_| {
            if self.signs() {
                Err(SIGNED.to_string())
            } else {
                Ok(())
            }
        });
        out.refused = refused.err();
        if out.refused.is_none() && out.author.is_none() {
            out.refused = Some(no_identity(f));
        }
        if out.refused.is_none() && too_many {
            out.refused = Some(TOO_MANY.to_string());
        }
        Ok(out)
    }

    /// Every changed file of the library, as the files' list names them
    /// (not hidden, UTF-8), files under a new folder one by one, removed
    /// ones too; submodules and ignored files left out.
    fn changed_files(&self) -> Result<(Vec<Change>, bool)> {
        self.plain_files()?;
        let mut o = StatusOptions::new();
        o.include_untracked(true)
            .recurse_untracked_dirs(true)
            .include_ignored(false)
            .include_unmodified(false)
            .exclude_submodules(true)
            .renames_head_to_index(false)
            .renames_index_to_workdir(false)
            .update_index(false);
        if !self.prefix.is_empty() {
            o.pathspec(self.prefix.trim_end_matches('/'))
                .disable_pathspec_match(true);
        }
        let statuses = self.repo.statuses(Some(&mut o)).map_err(|e| words(&e))?;
        let sparse = self.sparse()?;
        let mut files = Vec::new();
        let mut bytes = 0usize;
        for e in statuses.iter() {
            let Ok(path) = std::str::from_utf8(e.path_bytes()) else {
                continue;
            };
            let Some(rel) = self.in_library(path) else {
                continue;
            };
            if rel.is_empty() || !super::plain_path(rel) {
                continue;
            }
            let Some(mark) = mark_of(sparse.status(&e)) else {
                continue;
            };
            bytes += rel.len();
            if files.len() >= CHANGES_MAX || bytes > super::MARKS_BYTES {
                return Ok((Vec::new(), true));
            }
            // (libgit2 lists a link as one entry and never goes through it:
            // only the entry itself can be one)
            let link = mark == Mark::TypeChanged
                || (mark == Mark::Untracked
                    && fs::symlink_metadata(self.workdir.join(path))
                        .is_ok_and(|m| m.file_type().is_symlink()));
            let opens = crate::kind::kind_of(rel).is_some();
            let no_discard = link
                || matches!(mark, Mark::Conflicted | Mark::Added)
                || (matches!(mark, Mark::Modified | Mark::Removed) && !opens);
            files.push(Change {
                path: rel.to_string(),
                mark,
                link,
                no_discard,
            });
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok((files, false))
    }

    /// Commits `chosen` (the library's paths, as [`Repo::changes`] listed
    /// them) with `message`: a commit on the branch checked out whose tree
    /// is the last commit's with these notes as they are on disk now
    /// (added, changed, or removed), the index's entries for them made the
    /// same; nothing else of the index or the working tree changed.
    /// Refused, with nothing changed, when anything is not as it should be
    /// (the words say what).
    pub fn commit(&self, chosen: &[String], message: &str) -> Result<Committed> {
        self.commit_with(chosen, message, &mut |_| false)
    }

    /// [`Repo::commit`], `kill` asked after each step: `true` stops there
    /// as a killed process would (nothing undone, the lock left).
    pub fn commit_with(
        &self,
        chosen: &[String],
        message: &str,
        kill: &mut dyn FnMut(Step) -> bool,
    ) -> Result<Committed> {
        self.commit_as(chosen, message, &Fallback::default(), kill)
    }

    /// [`Repo::commit_with`], with who commits where git names no one.
    pub fn commit_as(
        &self,
        chosen: &[String],
        message: &str,
        f: &Fallback,
        kill: &mut dyn FnMut(Step) -> bool,
    ) -> Result<Committed> {
        bounded(|| self.commit_inner(chosen, message, f, kill))
    }

    fn commit_inner(
        &self,
        chosen: &[String],
        message: &str,
        f: &Fallback,
        kill: &mut dyn FnMut(Step) -> bool,
    ) -> Result<Committed> {
        const KILLED: &str = "(killed)";
        let message = git2::message_prettify(message, None).map_err(|e| words(&e))?;
        if message.trim().is_empty() {
            return Err(EMPTY_MESSAGE.to_string());
        }
        self.writable()?;
        let (branch, parent) = self.branch()?;
        if self.signs() {
            return Err(SIGNED.to_string());
        }
        let (who, _) = self.who(f).ok_or_else(|| no_identity(f))?;
        let config = self
            .repo
            .config()
            .and_then(|mut c| c.snapshot())
            .map_err(|e| words(&e))?;
        // what is changed now, by path: what the page chose and is not
        // changed any more is left out; what it did not choose is not taken
        let (now, too_many) = self.changed_files()?;
        if too_many {
            return Err(TOO_MANY.to_string());
        }
        let now: BTreeMap<&str, &Change> = now.iter().map(|c| (c.path.as_str(), c)).collect();
        // (each once, in the listing's order, whatever the page sent)
        let chosen: std::collections::BTreeSet<&str> = chosen.iter().map(String::as_str).collect();
        let taken: Vec<(&str, Mark)> = now
            .iter()
            .filter(|(k, _)| chosen.contains(*k))
            .map(|(k, c)| (*k, c.mark))
            .collect();
        if taken.is_empty() {
            return Err(NOTHING.to_string());
        }
        for (p, m) in &taken {
            if now.get(p).is_some_and(|c| c.link) {
                return Err(format!(
                    "{p} is a link: Panda does not commit links. Untick it, or commit it with git."
                ));
            }
            match m {
                Mark::Conflicted => {
                    return Err(format!(
                        "{p} is conflicted: finish the merge with git first."
                    ));
                }
                Mark::TypeChanged => {
                    return Err(format!(
                        "{p} became a link, or a link became a file: Panda does not commit links. \
                         Commit it with git."
                    ));
                }
                _ => {}
            }
        }
        let head_commit = match parent {
            Some(id) => Some(self.repo.find_commit(id).map_err(|e| words(&e))?),
            None => None,
        };
        let head_tree = match &head_commit {
            Some(c) => Some(c.tree().map_err(|e| words(&e))?),
            None => None,
        };
        // a change that takes another's place (a note become a folder, a
        // folder become a note) goes with it or not at all, as `git commit
        // --only` has it
        let taken_names: std::collections::BTreeSet<&str> = taken.iter().map(|(p, _)| *p).collect();
        if let Some(t) = &head_tree {
            self.clashes(t, &taken_names)?;
        }
        // sized before any is read: the names are the listing's, each looked
        // at (no link), each at most `COMMIT_FILE_MAX`
        let mut total = 0u64;
        for (rel, _) in &taken {
            if let Some((_, m)) = self.look(&self.in_repo(rel), rel)? {
                if m.len() > COMMIT_FILE_MAX {
                    return Err(format!(
                        "{rel} is larger than Panda commits ({} MB): commit it with git.",
                        COMMIT_FILE_MAX >> 20
                    ));
                }
                total += m.len();
            }
        }
        if total > COMMIT_BYTES_MAX {
            return Err(too_much(total));
        }
        if kill(Step::Sized {
            notes: taken.len(),
            bytes: total,
        }) {
            return Err(KILLED.to_string());
        }
        // (a repository copied to Windows may say that files have a mode:
        // none has there, and the last commit's is kept)
        let filemode = cfg!(unix) && config.get_bool("core.filemode").unwrap_or(true);
        // 1. the objects: each note's blob, then the tree and the commit
        let mut tree_index = git2::Index::new().map_err(|e| words(&e))?;
        if let Some(t) = &head_tree {
            tree_index.read_tree(t).map_err(|e| words(&e))?;
        }
        let mut entries: Vec<(String, Option<IndexEntry>)> = Vec::new();
        for (rel, _) in &taken {
            let path = self.in_repo(rel);
            let before = head_tree
                .as_ref()
                .and_then(|t| t.get_path(Path::new(&path)).ok())
                .map(|e| (e.kind(), e.filemode()));
            // (a folder there in the last commit: its files are taken too,
            // `clashes` saw to it)
            if let Some((kind, mode)) = before
                && ((kind != Some(ObjectType::Blob) && kind != Some(ObjectType::Tree))
                    || mode == 0o120000)
            {
                return Err(format!(
                    "{rel} is not a plain file in the last commit (a link, or a submodule): \
                     commit it with git."
                ));
            }
            match self.read_plain(&path, rel)? {
                None => {
                    if tree_index.get_path(Path::new(&path), 0).is_some() {
                        tree_index
                            .remove_path(Path::new(&path))
                            .map_err(|e| words(&e))?;
                    }
                    entries.push((path, None));
                }
                Some(read) => {
                    self.check_filters(&path, rel, &read.bytes, &config)?;
                    let bytes = self.as_stored(&path, &read.bytes, &config)?;
                    let id = self.repo.blob(&bytes).map_err(|e| words(&e))?;
                    let exec = executable(&read.meta);
                    let mode = match (filemode, before) {
                        (true, _) => {
                            if exec {
                                0o100755
                            } else {
                                0o100644
                            }
                        }
                        (false, Some((_, 0o100755))) => 0o100755,
                        (false, _) => 0o100644,
                    };
                    let entry = entry_of(&path, id, mode, &read.meta);
                    entries.push((path, Some(entry)));
                }
            }
        }
        // (what is removed first, then what is added: a file in the place
        // of a folder removed, or the other way)
        entries.sort_by_key(|(_, e)| e.is_some());
        for (_, e) in &entries {
            if let Some(e) = e {
                tree_index.add(e).map_err(|e| words(&e))?;
            }
        }
        let tree_id = tree_index
            .write_tree_to(&self.repo)
            .map_err(|e| words(&e))?;
        if head_tree.as_ref().map(|t| t.id()) == Some(tree_id)
            || (head_tree.is_none() && tree_index.is_empty())
        {
            return Err(NOTHING.to_string());
        }
        let tree = self.repo.find_tree(tree_id).map_err(|e| words(&e))?;
        let bad_name = |e: git2::Error| {
            format!(
                "Git’s name or email address for your commits cannot be put in a commit ({}).",
                words(&e)
            )
        };
        let author = git2::Signature::now(&who.author.0, &who.author.1).map_err(bad_name)?;
        let committer =
            git2::Signature::now(&who.committer.0, &who.committer.1).map_err(bad_name)?;
        let parents: Vec<&git2::Commit> = head_commit.iter().collect();
        let commit = self
            .repo
            .commit(None, &author, &committer, &message, &tree, &parents)
            .map_err(|e| words(&e))?;
        if kill(Step::Objects) {
            return Err(KILLED.to_string());
        }
        // 2. the index's lock, and the new index in it
        let lock_path = self.gitdir.join("index.lock");
        let mut lock_file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(LOCKED.to_string());
            }
            Err(e) => return Err(format!("The index could not be locked: {e}.")),
        };
        let mut lock = Lock {
            path: lock_path.clone(),
            armed: true,
        };
        let index_path = self.gitdir.join("index");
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
        // the index's copy changed in the lock (libgit2 writes
        // `index.lock.lock` and renames it over `index.lock`: the lock's
        // path is there all along); with no index yet (a repository just
        // made), a new one written beside it and renamed over it
        let fresh = self.gitdir.join("index.lock.panda");
        let at = if existed {
            lock_path.clone()
        } else {
            fresh.clone()
        };
        if !existed {
            let _ = fs::remove_file(&fresh);
        }
        // (removed on every way out but its rename)
        let mut fresh_lock = Lock {
            path: fresh.clone(),
            armed: !existed,
        };
        {
            let mut index = git2::Index::open(&at).map_err(|e| words(&e))?;
            if index.has_conflicts() {
                return Err("The index holds a conflict: finish it with git first.".to_string());
            }
            for (path, entry) in &entries {
                match entry {
                    Some(e) => index.add(e).map_err(|e| words(&e))?,
                    None => {
                        if index.get_path(Path::new(path), 0).is_some() {
                            index.remove_path(Path::new(path)).map_err(|e| words(&e))?;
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
        if kill(Step::Locked) {
            lock.armed = false;
            return Err(KILLED.to_string());
        }
        // 3. the branch, by compare-and-swap; `HEAD` still names it (a
        // checkout needs the index's lock, which is held)
        if self.branch().ok() != Some((branch.clone(), parent)) {
            return Err(MOVED.to_string());
        }
        let subject = message.lines().next().unwrap_or("");
        let log = match parent {
            Some(_) => format!("commit: {subject}"),
            None => format!("commit (initial): {subject}"),
        };
        let moved = match parent {
            Some(p) => self.repo.reference_matching(&branch, commit, true, p, &log),
            None => self.repo.reference(&branch, commit, false, &log),
        };
        if let Err(e) = moved {
            return Err(match e.code() {
                ErrorCode::Modified | ErrorCode::Exists => MOVED.to_string(),
                ErrorCode::Locked => branch_locked(branch.trim_start_matches("refs/heads/")),
                _ => words(&e),
            });
        }
        if kill(Step::Moved) {
            lock.armed = false;
            return Err(KILLED.to_string());
        }
        // 4. the index
        crate::save::rename(&lock_path, &index_path)
            .map_err(|e| format!("The commit is made, but the index was not updated: {e}."))?;
        lock.armed = false;
        if let Ok(d) = fs::File::open(&self.gitdir) {
            let _ = d.sync_all();
        }
        Ok(Committed {
            id: commit.to_string(),
            count: taken.len(),
            branch: super::cut_name(branch.trim_start_matches("refs/heads/")),
        })
    }

    /// Refuses a change taken that takes the place of one not taken:
    /// a file of the last commit at a folder above
    /// it, or a folder of the last commit at its name with files in it.
    fn clashes(
        &self,
        head: &git2::Tree<'_>,
        taken: &std::collections::BTreeSet<&str>,
    ) -> Result<()> {
        let clash = |rel: &str, other: &str| {
            format!(
                "{rel} takes the place of {other}, which is a change of its own: tick both, or \
                 neither (git commit --only refuses it too)."
            )
        };
        for rel in taken {
            let mut above = *rel;
            while let Some(i) = above.rfind('/') {
                above = &above[..i];
                if let Ok(e) = head.get_path(Path::new(&self.in_repo(above)))
                    && e.kind() != Some(ObjectType::Tree)
                    && !taken.contains(above)
                {
                    return Err(clash(rel, above));
                }
            }
            if let Ok(e) = head.get_path(Path::new(&self.in_repo(rel)))
                && e.kind() == Some(ObjectType::Tree)
            {
                let sub = self.repo.find_tree(e.id()).map_err(|e| words(&e))?;
                let mut other = None;
                sub.walk(git2::TreeWalkMode::PreOrder, |dir, e| {
                    if e.kind() == Some(ObjectType::Tree) {
                        return git2::TreeWalkResult::Ok;
                    }
                    let name = format!("{rel}/{dir}{}", e.name().unwrap_or(""));
                    if taken.contains(name.as_str()) {
                        git2::TreeWalkResult::Ok
                    } else {
                        other = Some(name);
                        git2::TreeWalkResult::Abort
                    }
                })
                .ok();
                if let Some(o) = other {
                    return Err(clash(rel, &o));
                }
            }
        }
        Ok(())
    }

    /// The file at the repository's `path` (`rel` in the library, for the
    /// words), looked at, or `None` when it is not there: every folder on
    /// the way a folder (no link), the file a regular file (no link).
    pub(super) fn look(
        &self,
        path: &str,
        rel: &str,
    ) -> Result<Option<(std::path::PathBuf, fs::Metadata)>> {
        let parts: Vec<&str> = path.split('/').collect();
        let mut at = self.workdir.clone();
        for (i, part) in parts.iter().enumerate() {
            at.push(part);
            let m = match fs::symlink_metadata(&at) {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(format!("{rel} could not be read: {e}.")),
            };
            if m.file_type().is_symlink() {
                return Err(format!(
                    "{rel} is a link, or in a folder that is one: Panda does not commit or \
                     discard links. Use git for it."
                ));
            }
            let last = i + 1 == parts.len();
            if !last && !m.is_dir() {
                return Ok(None);
            }
            if last {
                // (a file become a folder: the file is not there)
                if m.is_dir() {
                    return Ok(None);
                }
                if !m.is_file() {
                    return Err(format!("{rel} is not a file: Panda commits files only."));
                }
                return Ok(Some((at, m)));
            }
        }
        Ok(None)
    }

    /// The file at the repository's `path` for a commit, or `None` when it
    /// is not there ([`Repo::look`]), at most [`COMMIT_FILE_MAX`]; the file
    /// opened is the one looked at (a link swapped in meanwhile is
    /// refused).
    fn read_plain(&self, path: &str, rel: &str) -> Result<Option<Read_>> {
        let Some((at, looked)) = self.look(path, rel)? else {
            return Ok(None);
        };
        let too_large = || {
            format!(
                "{rel} is larger than Panda commits ({} MB): commit it with git.",
                COMMIT_FILE_MAX >> 20
            )
        };
        if looked.len() > COMMIT_FILE_MAX {
            return Err(too_large());
        }
        let f = fs::File::open(&at).map_err(|e| format!("{rel} could not be read: {e}."))?;
        let meta = f.metadata().map_err(|e| e.to_string())?;
        #[cfg(unix)]
        let same = same_file(&looked, &meta);
        // (Windows gives a file's number only once it is open: the way to
        // it is looked at again, now that it is, and leads to it; a link
        // there has a number of its own)
        #[cfg(windows)]
        let same = self.look(path, rel)?.is_some()
            && panda_windows::identity(&f).ok() == panda_windows::identity_at(&at).ok();
        if !same || !meta.is_file() {
            return Err(format!(
                "{rel} was replaced while Panda read it (by a link?): commit it again, or with git."
            ));
        }
        let mut bytes = Vec::new();
        f.take(COMMIT_FILE_MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("{rel} could not be read: {e}."))?;
        if bytes.len() as u64 > COMMIT_FILE_MAX {
            return Err(too_large());
        }
        Ok(Some(Read_ { bytes, meta }))
    }

    /// Refuses a file git would change on its way into a commit (its
    /// "clean" filters): Panda stores the bytes as they are, so a file git
    /// would have stored otherwise is git's to commit. A filter driver
    /// (Git LFS's), `ident`, a `working-tree-encoding`, or line endings git
    /// would convert (`text`, `eol`, `crlf`, `core.autocrlf`) in a file that
    /// has a carriage return (not on Windows, where Panda converts them as
    /// git does: [`endings`]).
    fn check_filters(
        &self,
        path: &str,
        rel: &str,
        bytes: &[u8],
        config: &git2::Config,
    ) -> Result<()> {
        let attr = |name: &str| -> Result<AttrValue<'_>> {
            let v = self
                .repo
                .get_attr_bytes(Path::new(path), name, AttrCheckFlags::FILE_THEN_INDEX)
                .map_err(|e| words(&e))?;
            Ok(AttrValue::from_bytes(v))
        };
        let set = |v: &AttrValue<'_>| {
            matches!(
                v,
                AttrValue::True | AttrValue::String(_) | AttrValue::Bytes(_)
            )
        };
        let git_s = |what: &str| {
            format!(
                "{rel}: git changes this file on its way into a commit ({what}), and Panda stores \
                 files as they are: commit it with git."
            )
        };
        if set(&attr("filter")?) {
            return Err(git_s("a filter, as Git LFS’s"));
        }
        if set(&attr("working-tree-encoding")?) {
            return Err(git_s("working-tree-encoding"));
        }
        if set(&attr("ident")?) && bytes.windows(3).any(|w| w == b"$Id") {
            return Err(git_s("ident"));
        }
        if !endings::CONVERTS && bytes.contains(&b'\r') {
            let text = attr("text")?;
            let explicit =
                matches!(text, AttrValue::True) || set(&attr("eol")?) || set(&attr("crlf")?);
            let auto = matches!(text, AttrValue::String("auto"))
                || matches!(text, AttrValue::Unspecified)
                    && match config.get_string("core.autocrlf") {
                        Ok(v) => {
                            v.eq_ignore_ascii_case("input")
                                || config.get_bool("core.autocrlf").unwrap_or(false)
                        }
                        Err(_) => false,
                    };
            let binary = bytes.contains(&0);
            if (explicit && !matches!(text, AttrValue::False)) || (auto && !binary) {
                return Err(git_s("its line endings"));
            }
        }
        Ok(())
    }

    /// What discarding the changes of the library's note `rel` writes:
    /// its text in the last commit, its removal (a note not in git), or
    /// the note made again (removed since the last commit). Refused when
    /// another git is at work, when git staged something else for it, or
    /// when it is not a plain file.
    pub fn discard(&self, rel: &str) -> Result<Discard> {
        bounded(|| self.discard_read(rel))
    }

    fn discard_read(&self, rel: &str) -> Result<Discard> {
        self.writable()?;
        let path = self.in_repo(rel);
        let head_tree = match self.repo.head() {
            Ok(h) => Some(h.peel_to_tree().map_err(|e| words(&e))?),
            Err(e) if e.code() == ErrorCode::UnbornBranch => None,
            Err(e) => return Err(words(&e)),
        };
        let in_head = head_tree
            .as_ref()
            .and_then(|t| t.get_path(Path::new(&path)).ok())
            .map(|e| (e.kind(), e.filemode(), e.id()));
        if let Some((kind, mode, _)) = in_head
            && (kind != Some(ObjectType::Blob) || mode == 0o120000)
        {
            return Err(format!(
                "{rel} is not a plain file in the last commit (a link, or a submodule): discard \
                 its changes with git."
            ));
        }
        let index = self.repo.index().map_err(|e| words(&e))?;
        if (1..=3).any(|stage| index.get_path(Path::new(&path), stage).is_some()) {
            return Err(format!(
                "{rel} is conflicted: finish the merge with git first."
            ));
        }
        let entry = index.get_path(Path::new(&path), 0);
        if entry.as_ref().is_some_and(|e| {
            git2::IndexEntryExtendedFlag::from_bits_truncate(e.flags_extended)
                .contains(git2::IndexEntryExtendedFlag::SKIP_WORKTREE)
        }) {
            return Err(format!(
                "{rel} is not checked out here (git’s sparse checkout leaves it out): Panda does not \
                 bring it back. Use git sparse-checkout."
            ));
        }
        let staged = entry.map(|e| (e.mode, e.id));
        let committed = in_head.map(|(_, m, id)| (u32::try_from(m).unwrap_or(0), id));
        if staged != committed {
            return Err(format!("{rel} {STAGED}"));
        }
        let on_disk = self.look(&path, rel)?.is_some();
        // what is written back is a file Panda opens, written as git would
        // check it out, or not at all
        let back = |id: git2::Oid| -> Result<Vec<u8>> {
            if crate::kind::kind_of(rel).is_none() {
                return Err(format!(
                    "Panda does not open {rel}: discard its changes with git (git restore)."
                ));
            }
            let bytes = self.blob_capped(id, rel, "in the last commit")?;
            let config = self
                .repo
                .config()
                .and_then(|mut c| c.snapshot())
                .map_err(|e| words(&e))?;
            self.check_checkout(
                &path,
                rel,
                &bytes,
                &config,
                "discard its changes with git (git restore)",
            )?;
            Ok(self.as_written(&path, &bytes, &config)?.into_owned())
        };
        match (on_disk, in_head) {
            (true, None) => Ok(Discard::Remove),
            (true, Some((_, _, id))) => Ok(Discard::Restore(back(id)?)),
            (false, Some((_, mode, id))) => Ok(Discard::Revive(back(id)?, mode == 0o100755)),
            (false, None) => Err(format!("{rel} has no changes to discard.")),
        }
    }

    /// Refuses a file git would change on its way out of a commit (its
    /// "smudge"): Panda writes the committed
    /// bytes as they are, so a file git would have written otherwise is
    /// git's to bring back. A filter driver (Git LFS's: its pointer would
    /// be written as the note), `ident`, a `working-tree-encoding`, or line
    /// endings git would make CRLF (`eol=crlf`, `crlf`, `core.autocrlf`,
    /// `core.eol=crlf`) in a text with a line feed (not on Windows:
    /// [`endings`]).
    pub(super) fn check_checkout(
        &self,
        path: &str,
        rel: &str,
        bytes: &[u8],
        config: &git2::Config,
        then: &str,
    ) -> Result<()> {
        self.check_checkout_from(
            &[(&self.repo, AttrCheckFlags::FILE_THEN_INDEX)],
            path,
            rel,
            bytes,
            config,
            then,
        )
    }

    /// [`Repo::check_checkout`] by the attributes of each of `sources` (a
    /// repository, and where libgit2 reads its `.gitattributes`): refused
    /// when any of them says git would change the file.
    pub(super) fn check_checkout_from(
        &self,
        sources: &[(&git2::Repository, AttrCheckFlags)],
        path: &str,
        rel: &str,
        bytes: &[u8],
        config: &git2::Config,
        then: &str,
    ) -> Result<()> {
        let mut ends = None;
        for (repo, flags) in sources {
            check_attributes(repo, *flags, path, rel, bytes, config, then)?;
            if endings::CONVERTS {
                let e = endings::endings_of(repo, *flags, path, config, true)?;
                if ends.is_some_and(|other| other != e) {
                    return Err(format!(
                        "{rel}: what git does with its line endings changes too \
                         (.gitattributes): {then}."
                    ));
                }
                ends = Some(e);
            }
        }
        Ok(())
    }

    /// The file's `bytes` as git stores them in a commit: as they are, but
    /// for line endings on Windows ([`endings`]).
    pub(super) fn as_stored<'a>(
        &self,
        path: &str,
        bytes: &'a [u8],
        config: &git2::Config,
    ) -> Result<Cow<'a, [u8]>> {
        if !endings::CONVERTS || !bytes.contains(&b'\r') {
            return Ok(Cow::Borrowed(bytes));
        }
        let e = self.endings(path, config)?;
        let blob = self
            .repo
            .index()
            .ok()
            .and_then(|i| i.get_path(Path::new(path), 0))
            .and_then(|entry| self.repo.find_blob(entry.id).ok());
        Ok(e.stored(bytes, blob.as_ref().map(git2::Blob::content)))
    }

    /// A commit's `bytes` as git writes them in the working tree: as they
    /// are, but for line endings on Windows ([`endings`]).
    pub(super) fn as_written<'a>(
        &self,
        path: &str,
        bytes: &'a [u8],
        config: &git2::Config,
    ) -> Result<Cow<'a, [u8]>> {
        if !endings::CONVERTS {
            return Ok(Cow::Borrowed(bytes));
        }
        Ok(self.endings(path, config)?.written(bytes))
    }

    fn endings(&self, path: &str, config: &git2::Config) -> Result<endings::Endings> {
        endings::endings_of(
            &self.repo,
            AttrCheckFlags::FILE_THEN_INDEX,
            path,
            config,
            true,
        )
    }
}

/// What git would do to a file on its way out of a commit, by the
/// attributes `repo` reads with `flags`.
fn check_attributes(
    repo: &git2::Repository,
    flags: AttrCheckFlags,
    path: &str,
    rel: &str,
    bytes: &[u8],
    config: &git2::Config,
    then: &str,
) -> Result<()> {
    {
        let attr = |name: &str| -> Result<AttrValue<'_>> {
            let v = repo
                .get_attr_bytes(Path::new(path), name, flags)
                .map_err(|e| words(&e))?;
            Ok(AttrValue::from_bytes(v))
        };
        let set = |v: &AttrValue<'_>| {
            matches!(
                v,
                AttrValue::True | AttrValue::String(_) | AttrValue::Bytes(_)
            )
        };
        let git_s = |what: &str| {
            format!(
                "{rel}: git changes this file on its way out of a commit ({what}), and Panda writes \
                 files as they are: {then}."
            )
        };
        if set(&attr("filter")?) {
            return Err(git_s("a filter, as Git LFS’s"));
        }
        if set(&attr("working-tree-encoding")?) {
            return Err(git_s("working-tree-encoding"));
        }
        if set(&attr("ident")?) && bytes.windows(3).any(|w| w == b"$Id") {
            return Err(git_s("ident"));
        }
        if !endings::CONVERTS && bytes.contains(&b'\n') && !bytes.contains(&0) {
            let text = attr("text")?;
            if !matches!(text, AttrValue::False) {
                let eol = attr("eol")?;
                let crlf_attr = matches!(eol, AttrValue::String("crlf"))
                    || matches!(attr("crlf")?, AttrValue::True);
                let autocrlf = config.get_bool("core.autocrlf").unwrap_or(false);
                let core_eol = config
                    .get_string("core.eol")
                    .is_ok_and(|v| v.eq_ignore_ascii_case("crlf"));
                let texty = matches!(text, AttrValue::True | AttrValue::String("auto"))
                    || set(&eol)
                    || autocrlf;
                if crlf_attr || (texty && (autocrlf || core_eol)) {
                    return Err(git_s("its line endings, made CRLF"));
                }
            }
        }
    }
    Ok(())
}

/// A status's letter for Commit… (`None`: nothing to commit).
fn mark_of(s: Status) -> Option<Mark> {
    Some(if s.contains(Status::CONFLICTED) {
        Mark::Conflicted
    } else if s.intersects(Status::WT_TYPECHANGE | Status::INDEX_TYPECHANGE) {
        Mark::TypeChanged
    } else if s.contains(Status::WT_NEW) {
        Mark::Untracked
    } else if s.contains(Status::INDEX_NEW) {
        Mark::Added
    } else if s.intersects(Status::WT_DELETED | Status::INDEX_DELETED) {
        Mark::Removed
    } else if s.intersects(
        Status::WT_MODIFIED | Status::INDEX_MODIFIED | Status::WT_RENAMED | Status::INDEX_RENAMED,
    ) {
        Mark::Modified
    } else {
        return None;
    })
}

#[cfg(unix)]
pub(super) fn executable(m: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    m.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
pub(super) fn executable(_: &fs::Metadata) -> bool {
    false
}

#[cfg(unix)]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

/// The index's entry for a file committed: its blob, its mode and what
/// `fstat` said of it (so that git need not read it again to know it is
/// unchanged).
pub(super) fn entry_of(path: &str, id: git2::Oid, mode: u32, m: &fs::Metadata) -> IndexEntry {
    #[cfg(unix)]
    let (ctime, mtime, dev, ino, uid, gid) = {
        use std::os::unix::fs::MetadataExt;
        (
            IndexTime::new(m.ctime() as i32, m.ctime_nsec() as u32),
            IndexTime::new(m.mtime() as i32, m.mtime_nsec() as u32),
            m.dev() as u32,
            m.ino() as u32,
            m.uid(),
            m.gid(),
        )
    };
    #[cfg(not(unix))]
    let (ctime, mtime, dev, ino, uid, gid) = {
        let t = |s: Option<std::time::SystemTime>| {
            let d = s
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .unwrap_or_default();
            IndexTime::new(d.as_secs() as i32, d.subsec_nanos())
        };
        (t(m.created().ok()), t(m.modified().ok()), 0, 0, 0, 0)
    };
    IndexEntry {
        ctime,
        mtime,
        dev,
        ino,
        mode,
        uid,
        gid,
        file_size: m.len() as u32,
        id,
        flags: path.len().min(0xfff) as u16,
        flags_extended: 0,
        path: path.as_bytes().to_vec(),
    }
}

//! Git in Panda (DESIGN, "Git in Panda", "Reading a repository"): the
//! repository around a library, seen and never changed. This module owns
//! every call to `git2` (libgit2, built in, with no network at all); the
//! rest of the core and the server speak in its types.
//!
//! **Read only.** Nothing here writes to the repository: no index written
//! back (libgit2's status refreshes it only when asked, and it is never
//! asked: `update_index(false)`), no lock taken, no reference moved, no
//! file of `.git` made, changed or removed. The tests check `.git` byte for
//! byte after everything this module does.
//!
//! **A repository is hostile input**, read by C code. What keeps it in
//! bounds, each tested (`tests` below):
//!
//! - nothing is read at all unless the library is trusted on this device
//!   (the server asks; [`sign_of`] alone, which looks for `.git` by its
//!   name, says what is there in a restricted one);
//! - libgit2's ownership check (git's `safe.directory`) stays on: a
//!   repository of another user is [`Found::Refused`], in words;
//! - a working tree that is not the folder holding the `.git` found
//!   (`core.worktree` naming another) is refused: it would make libgit2
//!   walk a folder of the repository's choosing;
//! - nothing of the repository's configuration runs a program: libgit2
//!   has no hooks, no `core.fsmonitor`, no external diff, no textconv, no
//!   filter driver of its own (only those an application registers: none
//!   are), and this build has no transport at all (no SSH, no HTTPS), so
//!   no `core.sshCommand`;
//! - paths from the repository (the status's, a tree's entries) are never
//!   handed to the file system: they are only matched against the
//!   library's own list (`Library::list`), by the page;
//! - a library inside a repository whose root is above it asks libgit2
//!   about its own folder only (a literal pathspec), and every path
//!   outside it is dropped;
//! - submodules are not opened (`exclude_submodules`), Git LFS files are
//!   compared as the pointers they are (no filter is registered).

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use git2::{
    ErrorCode, ObjectType, Repository, RepositoryOpenFlags, RepositoryState, Status, StatusOptions,
};
use serde::{Deserialize, Serialize};

/// What a library is, to git.
pub enum Found {
    /// Not inside a git repository's working tree.
    None,
    /// The repository around the library, read only.
    Repository(Repo),
    /// A repository Panda does not read, and why, for the person.
    Refused(String),
}

/// The words when libgit2's ownership check refuses a repository.
pub const OWNER: &str = "This repository belongs to another user of this computer: Panda does not \
     read it, as git itself refuses it (git's `safe.directory`). If you trust it, `git config \
     --global --add safe.directory PATH` allows it for git and for Panda.";

/// The words when the configuration names another working tree.
pub const WORKTREE: &str = "This repository's configuration names a working tree elsewhere \
     (`core.worktree`): Panda does not read it.";

/// The folder holding the `.git` around `root` (the library's folder, or
/// one of the folders above it), looked for by its name only: nothing in
/// it is read. For a restricted library, where git is not read at all, so
/// that the person can be told there is a repository. Stops at the first
/// `.git` (a folder or a file), as git does.
pub fn sign_of(root: &Path) -> Option<PathBuf> {
    let mut dir = Some(root);
    while let Some(d) = dir {
        if fs::symlink_metadata(d.join(".git")).is_ok() {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    None
}

/// The repository around the library at `root` (canonical): libgit2's own
/// discovery, from the library's folder up (it reads `.git` in each folder
/// on the way, and the repository's configuration once found). Never
/// writes.
pub fn find(root: &Path) -> Found {
    // (no `.git` by its name in the library's folder or above it: nothing
    // is asked of libgit2)
    let Some(holder) = sign_of(root) else {
        return Found::None;
    };
    let above = holder != root;
    let repo = match Repository::open_ext(
        root,
        RepositoryOpenFlags::empty(),
        std::iter::empty::<&std::ffi::OsStr>(),
    ) {
        Ok(r) => r,
        Err(e) if e.code() == ErrorCode::NotFound => return Found::None,
        Err(e) if e.code() == ErrorCode::Owner => return Found::Refused(OWNER.to_string()),
        // a `.git` above the library that cannot be read (outside what
        // macOS's sandbox lets the application read): not a repository,
        // to Panda
        Err(_) if above => return Found::None,
        Err(e) => {
            return Found::Refused(format!(
                "This repository cannot be read: {}.",
                e.message().trim_end_matches('.')
            ));
        }
    };
    let Some(workdir) = repo.workdir() else {
        // (a bare repository has no working tree: no note is in it)
        return Found::None;
    };
    // the working tree must be the folder whose `.git` was found: a
    // `core.worktree` naming another would have libgit2 walk it
    match (workdir.canonicalize(), holder.canonicalize()) {
        (Ok(w), Ok(h)) if w == h => {}
        _ => return Found::Refused(WORKTREE.to_string()),
    }
    let workdir = holder;
    let Ok(rel) = root.strip_prefix(&workdir) else {
        return Found::Refused(WORKTREE.to_string());
    };
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    let Some(parts) = parts else {
        return Found::Refused(
            "The library's folder has a name that is not UTF-8 in this repository.".to_string(),
        );
    };
    let prefix = if parts.is_empty() {
        String::new()
    } else {
        format!("{}/", parts.join("/"))
    };
    Found::Repository(Repo {
        gitdir: repo.path().to_path_buf(),
        commondir: repo.commondir().to_path_buf(),
        workdir,
        prefix,
        repo,
    })
}

/// A repository around a library, read only. Not shared between threads
/// (libgit2's objects are not): the server keeps it on one thread.
pub struct Repo {
    repo: Repository,
    /// The working tree's folder (canonical).
    workdir: PathBuf,
    /// The library's folder in it, with a `/` at its end; empty when the
    /// library is the whole working tree.
    prefix: String,
    /// `.git` (for a worktree, its own folder in the main one's), and the
    /// folder its references and objects are in (the same, but for a
    /// worktree).
    gitdir: PathBuf,
    commondir: PathBuf,
}

/// What the pages are told of git (protocol 0's `git` event, added
/// 2026-12-03; DESIGN, "Git in Panda"), whenever it changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub state: State,
    /// Why git is not read here, for the person (`off`, `refused`,
    /// `slow`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// `repository`: what `HEAD` is, and the files' marks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<Head>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<Marks>,
    /// The repository's root is a folder above the library's.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub above: bool,
}

/// What git is to a library, for the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// Not in a repository: nothing is shown.
    #[default]
    None,
    /// In a repository, not read: the library is restricted.
    Restricted,
    /// In a repository Panda leaves alone here (a folder iOS's Files
    /// coordinates), `message` says why.
    Off,
    /// A repository Panda does not read (another user's, a working tree
    /// elsewhere, one that cannot be read), `message` says why.
    Refused,
    /// Reading the repository has not ended for a long while (`message`).
    Slow,
    /// Read: `head` and `marks`.
    Repository,
}

/// What `HEAD` is, as the status line says it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Head {
    /// The branch checked out (its short name); during a rebase, the
    /// branch being rebased.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// The commit checked out, its first 8 hexadecimal digits (VS Code's
    /// length), when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// No branch is checked out: `HEAD` is a commit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub detached: bool,
    /// The branch has no commit yet (a repository just made).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unborn: bool,
    /// What another git is in the middle of.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doing: Option<Doing>,
}

/// An operation in progress in the repository (another git's: Panda
/// starts none).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Doing {
    Merge,
    Rebase,
    CherryPick,
    Revert,
    Bisect,
    /// `git am`
    Apply,
}

/// A file's mark in the files' list, VS Code's letter for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Mark {
    /// Changed since the last commit (in the working tree or the index).
    #[serde(rename = "M")]
    Modified,
    /// New in the index (added, not committed).
    #[serde(rename = "A")]
    Added,
    /// New, not in git (untracked).
    #[serde(rename = "U")]
    Untracked,
    /// A file that became a link, or a link a file.
    #[serde(rename = "T")]
    TypeChanged,
    /// Conflicted (a merge or a rebase stopped on it).
    #[serde(rename = "!")]
    Conflicted,
}

/// The files' marks: what changed since the last commit, in the library
/// (paths relative to its folder, with `/`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marks {
    /// Each changed, new or conflicted file, by its path.
    #[serde(default)]
    pub files: BTreeMap<String, Mark>,
    /// Folders git does not know at all (everything under each is new);
    /// `""` is the library's own folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub untracked: Vec<String>,
    /// Files and folders `.gitignore` (or `info/exclude`) leaves out;
    /// everything under an ignored folder is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignored: Vec<String>,
    /// Files removed since the last commit (not in the list: counted).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub removed: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

pub type Result<T> = std::result::Result<T, String>;

fn words(e: &git2::Error) -> String {
    e.message().trim_end_matches('.').to_string()
}

/// A small file of `.git`'s, read whole up to `max` bytes (a rebase's
/// `head-name`): nothing larger is believed.
fn read_small(file: &Path, max: u64) -> Option<String> {
    let f = fs::File::open(file).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut s = String::new();
    f.take(max).read_to_string(&mut s).ok()?;
    Some(s)
}

impl Repo {
    /// The working tree's folder.
    pub fn workdir(&self) -> &Path {
        &self.workdir
    }

    /// The library's folder in the working tree (`notes/`), empty when the
    /// library is the working tree.
    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    /// The repository's root is a folder above the library's.
    pub fn above(&self) -> bool {
        !self.prefix.is_empty()
    }

    /// The folders a commit, a checkout or another git's work changes
    /// (`.git`, and for a worktree the main repository's too), for the
    /// watcher.
    pub fn git_folders(&self) -> Vec<PathBuf> {
        let mut v = vec![self.gitdir.clone()];
        if self.commondir != self.gitdir && !self.commondir.starts_with(&self.gitdir) {
            v.push(self.commondir.clone());
        }
        v
    }

    /// What `HEAD` is now.
    pub fn head(&self) -> Result<Head> {
        let mut h = Head {
            doing: match self.repo.state() {
                RepositoryState::Clean => None,
                RepositoryState::Merge => Some(Doing::Merge),
                RepositoryState::Revert | RepositoryState::RevertSequence => Some(Doing::Revert),
                RepositoryState::CherryPick | RepositoryState::CherryPickSequence => {
                    Some(Doing::CherryPick)
                }
                RepositoryState::Bisect => Some(Doing::Bisect),
                RepositoryState::Rebase
                | RepositoryState::RebaseInteractive
                | RepositoryState::RebaseMerge => Some(Doing::Rebase),
                RepositoryState::ApplyMailbox | RepositoryState::ApplyMailboxOrRebase => {
                    Some(Doing::Apply)
                }
            },
            ..Head::default()
        };
        match self.repo.head() {
            Ok(r) => {
                h.commit = r.target().map(|id| id.to_string()[..8].to_string());
                if r.is_branch() {
                    h.branch = r.shorthand().ok().map(str::to_string);
                } else {
                    h.detached = true;
                }
            }
            Err(e) if e.code() == ErrorCode::UnbornBranch => {
                h.unborn = true;
                h.branch = self
                    .repo
                    .find_reference("HEAD")
                    .ok()
                    .and_then(|r| r.symbolic_target().ok().flatten().map(str::to_string))
                    .map(|t| t.strip_prefix("refs/heads/").unwrap_or(&t).to_string());
            }
            Err(e) => return Err(words(&e)),
        }
        if h.detached && h.doing == Some(Doing::Rebase) {
            // the branch being rebased, as git keeps it (a line of a few
            // bytes in `.git`)
            for dir in ["rebase-merge", "rebase-apply"] {
                if let Some(name) = read_small(&self.gitdir.join(dir).join("head-name"), 1024) {
                    let name = name.trim();
                    if let Some(b) = name.strip_prefix("refs/heads/") {
                        h.branch = Some(b.to_string());
                        h.detached = false;
                        break;
                    }
                }
            }
        }
        Ok(h)
    }

    /// What changed since the last commit in the library's folder:
    /// libgit2's status (the working tree and the index against `HEAD`),
    /// `.gitignore` honoured, submodules left out, nothing written.
    pub fn marks(&self) -> Result<Marks> {
        let mut o = StatusOptions::new();
        o.include_untracked(true)
            // (an untracked folder is one entry: everything under it is new)
            .recurse_untracked_dirs(false)
            .include_ignored(true)
            .recurse_ignored_dirs(false)
            .include_unmodified(false)
            .exclude_submodules(true)
            .renames_head_to_index(false)
            .renames_index_to_workdir(false)
            // (never written back: the index is the person's git's)
            .update_index(false);
        if !self.prefix.is_empty() {
            // only the library's folder is asked about, literally
            o.pathspec(self.prefix.trim_end_matches('/'))
                .disable_pathspec_match(true);
        }
        let statuses = self.repo.statuses(Some(&mut o)).map_err(|e| words(&e))?;
        let mut m = Marks::default();
        for e in statuses.iter() {
            let Ok(path) = std::str::from_utf8(e.path_bytes()) else {
                continue;
            };
            let Some(rel) = self.in_library(path) else {
                continue;
            };
            // (what the files' list hides is not marked: `.panda`, a
            // `.gitignore`, a folder of dot-files)
            if rel.split('/').any(|c| c.starts_with('.')) {
                continue;
            }
            let s = e.status();
            let folder = rel.is_empty() || rel.ends_with('/');
            let rel = rel.trim_end_matches('/').to_string();
            if s.contains(Status::IGNORED) {
                m.ignored.push(rel);
            } else if s.contains(Status::CONFLICTED) {
                m.files.insert(rel, Mark::Conflicted);
            } else if s.contains(Status::WT_NEW) && folder {
                m.untracked.push(rel);
            } else if s.intersects(Status::WT_DELETED | Status::INDEX_DELETED)
                && !s.intersects(Status::INDEX_NEW | Status::WT_NEW)
            {
                m.removed += 1;
            } else if s.contains(Status::WT_NEW) {
                m.files.insert(rel, Mark::Untracked);
            } else if s.contains(Status::INDEX_NEW) {
                m.files.insert(rel, Mark::Added);
            } else if s.intersects(Status::WT_TYPECHANGE | Status::INDEX_TYPECHANGE) {
                m.files.insert(rel, Mark::TypeChanged);
            } else if s.intersects(
                Status::WT_MODIFIED
                    | Status::INDEX_MODIFIED
                    | Status::WT_RENAMED
                    | Status::INDEX_RENAMED,
            ) {
                m.files.insert(rel, Mark::Modified);
            }
        }
        m.untracked.sort();
        m.ignored.sort();
        Ok(m)
    }

    /// A path of the repository's, relative to the library (`None`
    /// outside it). Only ever compared with the library's own list.
    fn in_library<'a>(&self, path: &'a str) -> Option<&'a str> {
        if self.prefix.is_empty() {
            return Some(path);
        }
        if path == self.prefix {
            return Some("");
        }
        path.strip_prefix(&self.prefix)
    }

    /// The library's path `rel` in the repository.
    fn in_repo(&self, rel: &str) -> String {
        format!("{}{rel}", self.prefix)
    }

    /// A note's bytes in the last commit (`HEAD`), `None` when it is not
    /// in it (new, or no commit yet). Read from git's objects, never from
    /// a file named by the repository.
    pub fn committed(&self, rel: &str) -> Result<Option<Vec<u8>>> {
        let head = match self.repo.head() {
            Ok(h) => h,
            Err(e) if e.code() == ErrorCode::UnbornBranch => return Ok(None),
            Err(e) => return Err(words(&e)),
        };
        let tree = head.peel_to_tree().map_err(|e| words(&e))?;
        let entry = match tree.get_path(Path::new(&self.in_repo(rel))) {
            Ok(e) => e,
            Err(e) if e.code() == ErrorCode::NotFound => return Ok(None),
            Err(e) => return Err(words(&e)),
        };
        if entry.kind() != Some(ObjectType::Blob) {
            return Ok(None);
        }
        let blob = self.repo.find_blob(entry.id()).map_err(|e| words(&e))?;
        Ok(Some(blob.content().to_vec()))
    }
}

#[cfg(test)]
mod tests;

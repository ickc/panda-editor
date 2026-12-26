//! Git in Panda (DESIGN, "Git in Panda", "Reading a repository"): the
//! repository around a library, seen. This module owns every call to
//! `git2` (libgit2, built in, with no network at all); the rest of the core
//! and the server speak in its types. The writes, Commit… and a
//! note's changes discarded, are `write.rs`'s, the only place anything is
//! written to a repository.
//!
//! **Read only** here. Nothing in this file writes to the repository: no index written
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

use crate::library;
use crate::paths;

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
     read it, as git itself refuses it (git’s `safe.directory`). If you trust it, `git config \
     --global --add safe.directory PATH` allows it for git and for Panda.";

/// The words when the configuration names another working tree.
pub const WORKTREE: &str = "This repository’s configuration names a working tree elsewhere \
     (`core.worktree`): Panda does not read it.";

/// The words when the library's `.git` is not its own:
/// a `.git` file, or a link, naming a git folder
/// that does not name this working tree back.
pub const ELSEWHERE: &str = "This folder’s .git points to, or shares, the git folder of a \
     repository elsewhere, which does not name this folder back (it is not a linked worktree or a \
     submodule of it): Panda neither reads nor changes that repository here. Open the \
     repository’s own folder, or use git.";

/// The words for a git folder with a link (or a second name) where a
/// commit writes.
fn linked(what: &Path) -> String {
    format!(
        "This repository’s git folder has a link where a commit writes ({}): a commit would \
         write through it, outside this repository. Panda neither reads nor changes it here; use \
         git.",
        paths::slashed(what)
    )
}

/// [`linked`], for a path of the git folder's.
pub(crate) fn linked_words(what: &str) -> String {
    linked(Path::new(what))
}

/// The words for an index git wrote in a form libgit2 does not read (a
/// split index, a sparse index).
pub const INDEX_FORM: &str = "This repository’s index is split or sparse (git’s split-index or \
     sparse-index), which Panda’s git does not read: Panda neither reads nor changes it. Use \
     git, or turn them off (git update-index --no-split-index; git sparse-checkout init \
     --no-sparse-index).";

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
    // (libgit2's memory bounded before its first repository: panda-gitmem)
    panda_gitmem::install(ALLOC_MAX);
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
    match (paths::real(workdir), paths::real(&holder)) {
        (Ok(w), Ok(h)) if w == h => {}
        _ => return Found::Refused(WORKTREE.to_string()),
    }
    // and the git folder must be the working tree's own: its `.git`
    // folder, or one that names it back (a linked worktree, a submodule);
    // a `.git` file or link naming another repository's would have its
    // files shown as removed here, and a commit written into it
    if !own_gitdir(&holder, &repo) {
        return Found::Refused(ELSEWHERE.to_string());
    }
    // and nothing a commit writes in it reached through a link:
    // the same rule as before each write
    if let Err(why) = confined(repo.path(), repo.commondir(), &repo) {
        return Found::Refused(why);
    }
    let workdir = holder;
    let Ok(rel) = root.strip_prefix(&workdir) else {
        return Found::Refused(WORKTREE.to_string());
    };
    let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
    let Some(parts) = parts else {
        return Found::Refused(
            "The library’s folder has a name that is not UTF-8 in this repository.".to_string(),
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

/// Whether the repository's git folder is the working tree's own:
///
/// - `holder/.git` is a folder (not a link to one), the git folder
///   itself, and its own common folder (no `commondir` naming another's
///   refs and objects);
/// - or `holder/.git` is a file naming a git folder outside this working
///   tree (a folder inside it is the library's own to make, and could
///   name anything back) that names this working tree back: a linked
///   worktree's, which lies where git puts it, at
///   `<common>/worktrees/<name>`, its `gitdir` file naming this `.git`; or
///   a submodule's, its own common folder, its configuration's
///   `core.worktree` naming this folder.
///
/// Read without following anything the repository names but those two
/// small files.
fn own_gitdir(holder: &Path, repo: &Repository) -> bool {
    let dot = holder.join(".git");
    let Ok(m) = fs::symlink_metadata(&dot) else {
        return false;
    };
    let canon = |p: &Path| paths::real(p).ok();
    let (Some(gitdir), Some(common), Some(tree)) =
        (canon(repo.path()), canon(repo.commondir()), canon(holder))
    else {
        return false;
    };
    if m.is_dir() {
        return canon(&dot) == Some(gitdir.clone()) && common == gitdir;
    }
    if !m.is_file() || gitdir.starts_with(&tree) {
        return false;
    }
    // (a small text file, plainly read: a named pipe is not waited on)
    let small = |p: &Path| -> Option<String> {
        let m = fs::symlink_metadata(p).ok()?;
        if !m.is_file() || m.len() > 4096 {
            return None;
        }
        fs::read_to_string(p).ok()
    };
    if common != gitdir {
        // a linked worktree: its git folder in the common folder's
        // `worktrees`, and its `gitdir` file holding this `.git` file's
        // path (absolute, or relative to the git folder)
        return gitdir.parent() == Some(common.join("worktrees").as_path())
            && small(&gitdir.join("gitdir"))
                .is_some_and(|back| canon(&gitdir.join(back.trim())) == canon(&dot));
    }
    // a submodule: the git folder's own configuration names this folder
    // as its working tree
    let worktree = repo
        .config()
        .and_then(|c| c.open_level(git2::ConfigLevel::Local))
        .and_then(|c| c.get_string("core.worktree"));
    worktree.is_ok_and(|w| canon(&gitdir.join(w)) == Some(tree))
}

/// Whether everything a commit writes under the git folder is reached
/// without a link (DESIGN, "Commit
/// and discard", lists what libgit2 writes, traced): below the git folder
/// `HEAD`, `index` and `logs/HEAD` (appended to); below the common folder
/// `objects` and each of its 256 folders, the branch's file under
/// `refs/heads` and its log under `logs/refs/heads` (appended to), and
/// every folder on the way. What is not there yet is made by libgit2, a
/// folder, not a link. A file appended to must have no second name (a
/// hard link would append to another repository's log). Called when the
/// repository is found and again before each write.
pub(crate) fn confined(gitdir: &Path, common: &Path, repo: &Repository) -> Result<()> {
    // (the branch HEAD names, when it names a valid one: a detached HEAD
    // writes no branch, and a commit refuses it)
    let branch = repo
        .find_reference("HEAD")
        .ok()
        .and_then(|h| h.symbolic_target().ok().flatten().map(str::to_string))
        .filter(|t| t.starts_with("refs/heads/") && git2::Reference::is_valid_name(t));
    let mut paths: Vec<(&Path, String, bool)> = vec![
        (gitdir, "HEAD".into(), false),
        (gitdir, "index".into(), false),
        (gitdir, "logs/HEAD".into(), true),
    ];
    for i in 0..=255u8 {
        paths.push((common, format!("objects/{i:02x}"), false));
    }
    if let Some(b) = &branch {
        paths.push((common, b.clone(), false));
        paths.push((common, format!("logs/{b}"), true));
    }
    for (base, rel, appended) in paths {
        let mut at = base.to_path_buf();
        let parts: Vec<&str> = rel.split('/').collect();
        for (i, part) in parts.iter().enumerate() {
            at.push(part);
            let Ok(m) = fs::symlink_metadata(&at) else {
                break;
            };
            if m.file_type().is_symlink() {
                return Err(linked(at.strip_prefix(base).unwrap_or(&at)));
            }
            if appended && i + 1 == parts.len() && names_of(&at, &m) > 1 {
                return Err(linked(at.strip_prefix(base).unwrap_or(&at)));
            }
        }
    }
    Ok(())
}

/// How many names the file `at` has (hard links): in its metadata `m`, but
/// asked of the file on Windows.
#[allow(unused_variables)]
fn names_of(at: &Path, m: &fs::Metadata) -> u64 {
    #[cfg(unix)]
    return std::os::unix::fs::MetadataExt::nlink(m);
    #[cfg(windows)]
    panda_windows::identity_at(at).map_or(1, |i| i.links.into())
}

/// A sparse checkout's index (`None` when no entry has the
/// skip-worktree bit, the usual case).
struct Sparse(Option<git2::Index>);

impl Sparse {
    /// Whether the repository's `path` is one git did not check out.
    fn skipped(&self, path: &[u8]) -> bool {
        let Some(index) = &self.0 else {
            return false;
        };
        let Ok(p) = std::str::from_utf8(path) else {
            return false;
        };
        index.get_path(Path::new(p), 0).is_some_and(|e| {
            git2::IndexEntryExtendedFlag::from_bits_truncate(e.flags_extended)
                .contains(git2::IndexEntryExtendedFlag::SKIP_WORKTREE)
        })
    }

    /// An entry's status as git says it: a file
    /// git did not check out is absent on purpose, not removed.
    fn status(&self, e: &git2::StatusEntry<'_>) -> Status {
        let s = e.status();
        if s.contains(Status::WT_DELETED) && self.skipped(e.path_bytes()) {
            s - Status::WT_DELETED
        } else {
            s
        }
    }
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
    /// Panda may write to this repository (Commit…, a note's changes
    /// discarded; added 2026-12-04): the applications, and a
    /// server started with `--git`. Only with `repository`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub writes: bool,
    /// Sync, where this server syncs (`panda serve` and `panda
    /// open` started with `--git`; added 2026-12-07). Only with `writes`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<sync::SyncView>,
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
    /// Removed since the last commit (Commit…'s list only: the marks
    /// count them; added 2026-12-04).
    #[serde(rename = "D")]
    Removed,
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
    /// Too many changes to mark ([`MARKS_MAX`], [`MARKS_BYTES`]): none
    /// are sent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub too_many: bool,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// The most marks sent to the pages, and the most bytes of their names
/// (DESIGN, "What a hostile repository can do", measured): past either,
/// none are sent, and `too_many` says so.
pub const MARKS_MAX: usize = 100_000;
pub const MARKS_BYTES: usize = 8 << 20;

impl Marks {
    /// Itself, or none and `too_many` when past [`MARKS_MAX`] or
    /// [`MARKS_BYTES`].
    fn bounded(self) -> Marks {
        let count = self.files.len() + self.untracked.len() + self.ignored.len();
        let bytes: usize = self.files.keys().map(String::len).sum::<usize>()
            + self.untracked.iter().map(String::len).sum::<usize>()
            + self.ignored.iter().map(String::len).sum::<usize>();
        if count > MARKS_MAX || bytes > MARKS_BYTES {
            Marks {
                too_many: true,
                removed: self.removed,
                ..Marks::default()
            }
        } else {
            self
        }
    }
}

/// The most files removed by one commit among which a renamed note's old
/// name is looked for by likeness (git's `diff.renameLimit`, 1,000 by
/// default); an exact rename is always found.
pub const RENAME_CANDIDATES: usize = 1000;

/// The longest branch name shown, in characters (the rest cut, with
/// `…`): a name git makes is a file's path under `refs/heads`.
pub const NAME_MAX: usize = 255;

fn cut_name(s: &str) -> String {
    match s.char_indices().nth(NAME_MAX) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// The largest `HEAD` read: `ref: refs/heads/NAME`, NAME a path a file
/// system holds (4,096 bytes on Linux, 1,024 on macOS).
pub const HEAD_MAX: u64 = 8 << 10;

/// The words for `HEAD`, the index or an object that is not a file git
/// writes.
pub const NOT_FILES: &str = "This repository’s HEAD or index is not a file git writes (a named \
     pipe, a link, or far too large): Panda does not read it.";

pub type Result<T> = std::result::Result<T, String>;

fn words(e: &git2::Error) -> String {
    if e.message().contains("unsupported mandatory extension") {
        return INDEX_FORM.to_string();
    }
    e.message().trim_end_matches('.').to_string()
}

/// `f`'s result, or [`TOO_LARGE`] when the allocator refused libgit2
/// memory meanwhile (on this thread: a library's git work is on one):
/// whatever libgit2 made of the refusal on its way up (a tree "cannot be
/// peeled"; a commit's tree unreadable is "not changed" to a page of
/// commits), the result may lack what was refused.
fn bounded<T>(f: impl FnOnce() -> Result<T>) -> Result<T> {
    panda_gitmem::take_refused();
    let r = f();
    if panda_gitmem::take_refused() {
        return Err(TOO_LARGE.to_string());
    }
    r
}

/// Whether `file` is absent or a regular file (one `lstat`): what git
/// writes as `HEAD` and the index.
fn absent_or_regular(file: &Path) -> bool {
    match fs::symlink_metadata(file) {
        Ok(m) => m.is_file(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// The largest single allocation libgit2 may make (panda-gitmem): the
/// largest object Panda reads whole, a notebook ([`library::NOTEBOOK_MAX`]),
/// with room for its header and a delta's instructions (DESIGN, "What a
/// hostile repository can do", measured: an honest repository's largest
/// is far below).
pub const ALLOC_MAX: usize = (library::NOTEBOOK_MAX + (1 << 20)) as usize;

/// The words when libgit2 was refused memory past [`ALLOC_MAX`].
/// (Honest repositories meet it in one case, measured: a tracked file past
/// it, under a text filter, touched but not changed, which status reads
/// whole to hash; `git status` brings the index up to date, and then it is
/// not read.)
pub const TOO_LARGE: &str = "Part of this repository is larger than Panda reads (past 65 MB), so \
     it is not read. If a large file was only touched, `git status` in a terminal brings Git up \
     to date.";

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
        bounded(|| self.head_read())
    }

    fn head_read(&self) -> Result<Head> {
        self.plain_files()?;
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
                    h.branch = r.shorthand().ok().map(cut_name);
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
                    .map(|t| cut_name(t.strip_prefix("refs/heads/").unwrap_or(&t)));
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
                        h.branch = Some(cut_name(b));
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
        bounded(|| self.marks_read())
    }

    fn marks_read(&self) -> Result<Marks> {
        self.plain_files()?;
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
        let sparse = self.sparse()?;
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
            let s = sparse.status(&e);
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
        Ok(m.bounded())
    }

    /// The index's entries git did not check out (a sparse checkout's
    /// skip-worktree bit), for statuses to be read as git reads them.
    fn sparse(&self) -> Result<Sparse> {
        let index = self.repo.index().map_err(|e| words(&e))?;
        let any = index.iter().any(|e| {
            git2::IndexEntryExtendedFlag::from_bits_truncate(e.flags_extended)
                .contains(git2::IndexEntryExtendedFlag::SKIP_WORKTREE)
        });
        Ok(Sparse(any.then_some(index)))
    }

    /// `HEAD` and the index are regular files, if there (one `lstat`
    /// each: a named pipe there stops libgit2 for good), and `HEAD` is at
    /// most [`HEAD_MAX`] bytes.
    fn plain_files(&self) -> Result<()> {
        let head = self.gitdir.join("HEAD");
        let index = self.gitdir.join("index");
        if !absent_or_regular(&head) || !absent_or_regular(&index) {
            return Err(NOT_FILES.to_string());
        }
        if fs::symlink_metadata(&head).is_ok_and(|m| m.len() > HEAD_MAX) {
            return Err(NOT_FILES.to_string());
        }
        Ok(())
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
    /// a file named by the repository; larger than the note may be to be
    /// opened ([`library::cap_of`]), an error read no further.
    pub fn committed(&self, rel: &str) -> Result<Option<Vec<u8>>> {
        bounded(|| self.committed_read(rel))
    }

    fn committed_read(&self, rel: &str) -> Result<Option<Vec<u8>>> {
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
        self.blob_capped(entry.id(), rel, "in the last commit")
            .map(Some)
    }

    /// A blob's bytes, when it has at most the cap on reading `rel` whole
    /// ([`library::cap_of`]: the size at which Panda refuses to open the
    /// note); a larger one is an error saying so, its size taken from
    /// git's object header before anything is read. (`when` says in
    /// which commit, for the words.)
    fn blob_capped(&self, oid: git2::Oid, rel: &str, when: &str) -> Result<Vec<u8>> {
        let cap = library::cap_of(Path::new(rel));
        let too_large = || {
            format!(
                "{rel} is larger than {} MB {when}: its changes are not shown.",
                cap >> 20
            )
        };
        // (its size from its header; what it is made from, a delta's
        // bases, bounded by the allocator: `ALLOC_MAX`)
        let odb = self.repo.odb().map_err(|e| words(&e))?;
        let (size, _) = odb.read_header(oid).map_err(|e| words(&e))?;
        if size as u64 > cap {
            return Err(too_large());
        }
        let blob = self.repo.find_blob(oid).map_err(|e| words(&e))?;
        // (git checks an object's size against its header; checked again)
        if blob.size() as u64 > cap {
            return Err(too_large());
        }
        Ok(blob.content().to_vec())
    }

    /// The commits that changed a note, newest first (`git log -- PATH`'s
    /// rule: a commit is listed when the note differs from each of its
    /// parents, or it has none), at most `limit`, from `from` on (`None`:
    /// from `HEAD`). With `follow`, a note added by a commit where its
    /// parent had a note of the same text under another name (git's
    /// rename detection, as `git log --follow`) is followed under that
    /// name, as long as it is in the library. Read from git's objects
    /// only. A page ends early, with a `next` that goes on from the last
    /// commit walked, once it has walked for `budget` (a history whose
    /// every commit is costly to read: a hostile case);
    /// it walks at least one commit, so that the pages go on.
    pub fn log(
        &self,
        rel: &str,
        from: Option<&Cursor>,
        limit: usize,
        follow: bool,
        budget: std::time::Duration,
    ) -> Result<Log> {
        bounded(|| self.log_read(rel, from, limit, follow, budget))
    }

    fn log_read(
        &self,
        rel: &str,
        from: Option<&Cursor>,
        limit: usize,
        follow: bool,
        budget: std::time::Duration,
    ) -> Result<Log> {
        let started = std::time::Instant::now();
        let mut walk = self.repo.revwalk().map_err(|e| words(&e))?;
        // newest first by commit time, as `git log`, walked as it goes
        // (`Sort::NONE`, libgit2's default: `TIME` and `TOPOLOGICAL` sort
        // the whole history before the first commit comes, 100 to 180 ms in
        // 20,000 commits, at every page)
        walk.set_sorting(git2::Sort::NONE).map_err(|e| words(&e))?;
        // a later page starts at the last commit shown, which is skipped
        let (mut path, mut skipping) = match from {
            Some(c) => {
                let oid = git2::Oid::from_str(&c.after)
                    .map_err(|_| "This note’s history changed meanwhile.".to_string())?;
                walk.push(oid)
                    .map_err(|_| "This note’s history changed meanwhile.".to_string())?;
                (self.in_repo(&c.path), Some(c.after.as_str()))
            }
            None => {
                match walk.push_head() {
                    Ok(()) => {}
                    Err(e)
                        if e.code() == ErrorCode::UnbornBranch
                            || e.code() == ErrorCode::NotFound =>
                    {
                        return Ok(Log::default());
                    }
                    Err(e) => return Err(words(&e)),
                }
                (self.in_repo(rel), None)
            }
        };
        let mut out = Log::default();
        let mut walked: Option<git2::Oid> = None;
        for oid in walk {
            let oid = oid.map_err(|e| words(&e))?;
            if let Some(after) = skipping {
                if oid.to_string() == after {
                    skipping = None;
                }
                continue;
            }
            if let Some(last) = walked
                && started.elapsed() >= budget
            {
                match self.in_library(&path) {
                    Some(here) => {
                        out.next = Some(Cursor {
                            after: last.to_string(),
                            path: here.to_string(),
                        })
                    }
                    None => out.next = None,
                }
                break;
            }
            walked = Some(oid);
            let commit = self.repo.find_commit(oid).map_err(|e| words(&e))?;
            let mine = blob_in(&commit, &path);
            let Some(mine) = mine else { continue };
            let parents: Vec<Option<git2::Oid>> =
                commit.parents().map(|p| blob_in(&p, &path)).collect();
            if !parents.iter().all(|p| *p != Some(mine)) {
                continue;
            }
            if out.commits.len() == limit {
                out.next = Some(Cursor {
                    after: out.commits.last().map(|c| c.id.clone()).unwrap_or_default(),
                    path: self.in_library(&path).unwrap_or_default().to_string(),
                });
                break;
            }
            let Some(here) = self.in_library(&path).map(str::to_string) else {
                break;
            };
            out.commits.push(CommitInfo::of(&commit, here));
            // added here: under another name before?
            if follow
                && !parents.is_empty()
                && parents.iter().all(Option::is_none)
                && let Some(old) = self.renamed_from(&commit, &path)
            {
                if self.in_library(&old).is_none() {
                    break;
                }
                path = old;
            }
        }
        // (the cursor's commit was not found: the history changed under
        // it, a rebase; the page asks again from the top)
        if skipping.is_some() {
            return Err("This note’s history changed meanwhile.".to_string());
        }
        Ok(out)
    }

    /// The name `path` had in `commit`'s first parent, when `commit` added
    /// it as a rename (git's rename detection, on that commit only): a
    /// file removed by the commit with the same text, else the likest
    /// (libgit2's `find_similar`, at least half alike) among those removed
    /// whose size, from its header, is at most the note's cap: libgit2
    /// reads each candidate whole to compare them.
    fn renamed_from(&self, commit: &git2::Commit, path: &str) -> Option<String> {
        let parent = commit.parent(0).ok()?;
        let (old, new) = (parent.tree().ok()?, commit.tree().ok()?);
        let added = blob_in(commit, path)?;
        // (trees compared by their ids: nothing of a blob is read)
        let diff = self
            .repo
            .diff_tree_to_tree(Some(&old), Some(&new), None)
            .ok()?;
        let removed: Vec<(String, git2::Oid)> = diff
            .deltas()
            .filter(|d| d.status() == git2::Delta::Deleted)
            .filter_map(|d| {
                let p = std::str::from_utf8(d.old_file().path_bytes()?).ok()?;
                Some((p.to_string(), d.old_file().id()))
            })
            .collect();
        if let Some((p, _)) = removed.iter().find(|(_, id)| *id == added) {
            return Some(p.clone());
        }
        if removed.len() > RENAME_CANDIDATES {
            return None;
        }
        let cap = library::cap_of(Path::new(path));
        let odb = self.repo.odb().ok()?;
        let sized = |id: &git2::Oid| odb.read_header(*id).is_ok_and(|(n, _)| n as u64 <= cap);
        if !sized(&added) {
            return None;
        }
        let candidates: Vec<&String> = removed
            .iter()
            .filter(|(_, id)| sized(id))
            .map(|(p, _)| p)
            .collect();
        if candidates.is_empty() {
            return None;
        }
        let mut o = git2::DiffOptions::new();
        o.disable_pathspec_match(true).pathspec(path);
        for c in &candidates {
            o.pathspec(c.as_str());
        }
        let mut diff = self
            .repo
            .diff_tree_to_tree(Some(&old), Some(&new), Some(&mut o))
            .ok()?;
        let mut f = git2::DiffFindOptions::new();
        f.renames(true);
        diff.find_similar(Some(&mut f)).ok()?;
        diff.deltas()
            .find(|d| {
                d.status() == git2::Delta::Renamed
                    && d.new_file().path_bytes() == Some(path.as_bytes())
            })
            .and_then(|d| {
                d.old_file()
                    .path_bytes()
                    .map(|b| String::from_utf8_lossy(b).into_owned())
            })
    }

    /// A note's bytes in a commit, and in its first parent (`None` where it
    /// is not: added, or the first commit), for that commit's changes.
    /// `id` must be a commit of this repository; `rel` the note's name in
    /// it. Either larger than the note may be to be opened
    /// ([`library::cap_of`]) is an error, read no further.
    pub fn show(&self, id: &str, rel: &str) -> Result<Shown> {
        bounded(|| self.show_read(id, rel))
    }

    fn show_read(&self, id: &str, rel: &str) -> Result<Shown> {
        let oid = git2::Oid::from_str(id).map_err(|_| "Not a commit.".to_string())?;
        let commit = self.repo.find_commit(oid).map_err(|e| words(&e))?;
        let path = self.in_repo(rel);
        let bytes = |c: &git2::Commit, when: &str| -> Result<Option<Vec<u8>>> {
            blob_in(c, &path)
                .map(|b| self.blob_capped(b, rel, when))
                .transpose()
        };
        let after = bytes(&commit, "in that commit")?;
        let before = match commit.parent(0) {
            Ok(p) => bytes(&p, "before that commit")?,
            Err(_) => None,
        };
        Ok((after, before))
    }
}

/// Whether a page's path may be looked up in git's trees: relative, `/`
/// between its parts, none empty, `.`, `..` or hidden. (Looked up in
/// git's objects only, never on disk: a renamed note's old name is not a
/// file.)
pub fn plain_path(rel: &str) -> bool {
    !rel.is_empty()
        && !rel.contains('\\')
        && !rel.contains('\0')
        && rel.split('/').all(|c| !c.is_empty() && !c.starts_with('.'))
}

/// A note's bytes in a commit, then in its first parent (`None`: not
/// there).
pub type Shown = (Option<Vec<u8>>, Option<Vec<u8>>);

/// The blob at `path` in a commit's tree (`None`: not there, or not a
/// file).
fn blob_in(commit: &git2::Commit, path: &str) -> Option<git2::Oid> {
    let tree = commit.tree().ok()?;
    let entry = tree.get_path(Path::new(path)).ok()?;
    (entry.kind() == Some(ObjectType::Blob)).then(|| entry.id())
}

/// The longest summary and author sent (a commit's words are the
/// repository's: a line of a megabyte is not shown whole).
pub const WORDS_MAX: usize = 300;

fn cut(s: &str) -> String {
    match s.char_indices().nth(WORDS_MAX) {
        Some((i, _)) => format!("{}…", &s[..i]),
        None => s.to_string(),
    }
}

/// A commit that changed a note (protocol 0's `git-log`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommitInfo {
    /// The commit's whole id.
    pub id: String,
    /// When it was written (its author's time), in milliseconds since
    /// 1970.
    pub time: i64,
    pub author: String,
    /// The message's first line.
    pub summary: String,
    /// The note's name in the library at that commit (another before a
    /// rename, when renames are followed).
    pub path: String,
}

impl CommitInfo {
    fn of(c: &git2::Commit, path: String) -> CommitInfo {
        let author = c.author();
        let message = String::from_utf8_lossy(c.message_bytes());
        CommitInfo {
            id: c.id().to_string(),
            time: author.when().seconds().saturating_mul(1000),
            author: cut(&String::from_utf8_lossy(author.name_bytes())),
            summary: cut(message.lines().next().unwrap_or("").trim()),
            path,
        }
    }
}

/// Where a note's list of commits goes on: after the commit `after`, the
/// note then named `path`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub after: String,
    pub path: String,
}

/// A page of a note's commits.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Log {
    pub commits: Vec<CommitInfo>,
    /// Where the next page starts; `None`: no more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<Cursor>,
}

mod endings;
#[cfg(feature = "own-ssh")]
pub mod hosts;
#[cfg(feature = "own-ssh")]
pub mod key;
#[cfg(feature = "own-ssh")]
pub mod own;
#[cfg(feature = "own-ssh")]
pub mod run;
pub mod ssh;
pub mod sync;
#[cfg(all(test, feature = "own-ssh"))]
mod test_sshd;
mod write;
pub use write::{
    CHANGES_MAX, COMMIT_BYTES_MAX, COMMIT_FILE_MAX, Change, Changes, Committed, Discard, Fallback,
    Identity, Step, identity_in,
};
pub use write::{
    DETACHED, EMPTY_MESSAGE, LOCKED, MOVED, NOTHING, SIGNED, STAGED, TOO_MANY, branch_locked,
    no_identity,
};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod commit_tests;

#[cfg(test)]
mod hostile;

#[cfg(test)]
pub(crate) mod sync_tests;

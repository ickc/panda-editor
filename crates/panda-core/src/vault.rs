//! A vault: a folder of Markdown files. Every path a client gives is
//! relative to its root and confined to it (integrity rule 7).

use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::protocol::{ErrorCode, FileEntry};

/// What [`Vault::list`] finds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// The Markdown files.
    pub files: Vec<FileEntry>,
    /// The folders, with `/`: every folder the list walks, so that one
    /// with no note in it is shown too.
    pub folders: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Vault {
    /// Canonical: no symbolic link, no `..`.
    root: PathBuf,
}

/// Why a path was refused.
#[derive(Debug)]
pub enum PathError {
    /// Not a plain relative path, or it leaves the root (rule 7).
    Outside,
    NotFound,
    NotMarkdown,
    /// A part of it, as given or once links are followed, begins with
    /// `.`: `.panda` (the settings, the trash), `.git`, what the list
    /// hides. Not Panda's to open or serve.
    Hidden,
    Io(io::Error),
}

impl PathError {
    pub fn code(&self) -> ErrorCode {
        match self {
            PathError::Outside => ErrorCode::OutsideVault,
            PathError::NotFound => ErrorCode::NotFound,
            PathError::NotMarkdown => ErrorCode::NotMarkdown,
            PathError::Hidden => ErrorCode::OutsideVault,
            PathError::Io(_) => ErrorCode::Io,
        }
    }
}

impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PathError::Outside => f.write_str("the path is not inside the vault"),
            PathError::NotFound => f.write_str("no such file"),
            PathError::NotMarkdown => f.write_str("not a Markdown file (.md, .markdown)"),
            PathError::Hidden => {
                f.write_str("a hidden name (one that begins with .) is not opened or served")
            }
            PathError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PathError {}

/// The canonical path of the existing file or folder `rel` under `root`
/// (which must be canonical), if it stays there. `rel` is a path with `/`:
/// not absolute, no empty part, no `.` or `..`, no `\`; after symbolic
/// links are followed it must still be under `root`. Every part must be a
/// name its folder lists exactly, byte for byte ([`lists`]): on a file
/// system that ignores case or Unicode normalization (macOS's, Windows'),
/// `A.md` or a decomposed `café.md` would reach `a.md` or a composed
/// `café.md` there, and not on Linux; refused as not found everywhere, so
/// that a file has one name in the core whatever the system.
pub fn confine(root: &Path, rel: &str) -> Result<PathBuf, PathError> {
    let path = confine_listed(root, rel)?;
    let mut dir = root.to_path_buf();
    for part in rel.split('/') {
        if !lists(&dir, part) {
            return Err(PathError::NotFound);
        }
        dir.push(part);
    }
    Ok(path)
}

/// As [`confine`], for a path whose names come from a listing of the
/// folders (exact already): its parts are not looked for again.
fn confine_listed(root: &Path, rel: &str) -> Result<PathBuf, PathError> {
    if !is_plain(rel) {
        return Err(PathError::Outside);
    }
    let path = root.join(rel).canonicalize().map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => PathError::NotFound,
        _ => PathError::Io(e),
    })?;
    if path.starts_with(root) {
        Ok(path)
    } else {
        Err(PathError::Outside)
    }
}

/// Whether the folder `dir` lists an entry named exactly `name`, byte for
/// byte. Asking the file system for `dir/name` is not enough: one that
/// ignores case or Unicode normalization answers for another spelling too.
pub fn lists(dir: &Path, name: &str) -> bool {
    fs::read_dir(dir).is_ok_and(|mut entries| {
        entries.any(|e| e.is_ok_and(|e| e.file_name() == std::ffi::OsStr::new(name)))
    })
}

/// Whether `rel` is a path with `/` whose every part is one plain name, as
/// this system reads it (on Windows that also refuses `C:`): not absolute,
/// no empty part, no `.` or `..`, no `\`.
fn is_plain(rel: &str) -> bool {
    let plain = |part: &str| {
        let mut c = Path::new(part).components();
        matches!((c.next(), c.next()), (Some(Component::Normal(n)), None) if n == part)
    };
    !rel.is_empty() && !rel.contains(['\\', '\0']) && rel.split('/').all(plain)
}

/// The largest file Panda reads whole, in bytes: a note to open, a file to
/// search, a file a removal or a rename copies into the history. A note is
/// far smaller; a file of the vault larger than this is never read whole
/// into memory (`/vault/` streams it).
pub const FILE_MAX: u64 = 16 << 20;

/// The bytes of `file` when it has at most [`FILE_MAX`]; a larger one is
/// an error of kind [`io::ErrorKind::FileTooLarge`], read no further
/// (bounded whatever its size said: it may grow meanwhile).
pub fn read_capped(file: &Path) -> io::Result<Vec<u8>> {
    let too_large = || {
        io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("it is larger than {} MB", FILE_MAX >> 20),
        )
    };
    let f = fs::File::open(file)?;
    if f.metadata()?.len() > FILE_MAX {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    f.take(FILE_MAX + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > FILE_MAX {
        return Err(too_large());
    }
    Ok(bytes)
}

/// A hidden name: one that begins with `.` (`.` and `..` are not names,
/// and [`confine`] refuses them).
fn is_hidden(part: &str) -> bool {
    part.starts_with('.') && part != "." && part != ".."
}

pub fn is_markdown(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

impl Vault {
    pub fn open(root: impl AsRef<Path>) -> io::Result<Vault> {
        let root = root.as_ref().canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, "not a folder"));
        }
        Ok(Vault { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Whether `path` (canonical, inside the vault) has a hidden part
    /// below the root.
    fn is_hidden_path(&self, path: &Path) -> bool {
        path.strip_prefix(&self.root).map_or(true, |rel| {
            rel.components()
                .any(|c| c.as_os_str().to_str().is_none_or(is_hidden))
        })
    }

    /// The folder's name.
    pub fn name(&self) -> String {
        self.root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The canonical path of a file of the vault (rule 7), not hidden: no
    /// part of `rel`, nor of the path it leads to, begins with `.` (what
    /// the list hides is neither opened nor served: `.panda`, `.git`).
    /// Every part is the name on disk exactly ([`confine`]).
    pub fn resolve(&self, rel: &str) -> Result<PathBuf, PathError> {
        self.resolve_with(rel, confine)
    }

    fn resolve_with(
        &self,
        rel: &str,
        confine: fn(&Path, &str) -> Result<PathBuf, PathError>,
    ) -> Result<PathBuf, PathError> {
        if is_plain(rel) && rel.split('/').any(is_hidden) {
            return Err(PathError::Hidden);
        }
        let path = confine(&self.root, rel)?;
        if self.is_hidden_path(&path) {
            return Err(PathError::Hidden);
        }
        if path.is_file() {
            Ok(path)
        } else {
            Err(PathError::NotFound)
        }
    }

    /// As [`Vault::resolve`], for a Markdown file to edit: the name as
    /// given and the file it leads to must both be Markdown.
    pub fn resolve_markdown(&self, rel: &str) -> Result<PathBuf, PathError> {
        Self::markdown(rel, self.resolve(rel)?)
    }

    /// As [`Vault::resolve_markdown`], for a path just found by
    /// [`Vault::list`] (its names are the disk's): confined again (rule
    /// 7), its names not looked for again.
    pub fn resolve_listed_markdown(&self, rel: &str) -> Result<PathBuf, PathError> {
        Self::markdown(rel, self.resolve_with(rel, confine_listed)?)
    }

    fn markdown(rel: &str, path: PathBuf) -> Result<PathBuf, PathError> {
        let target = path.file_name().map(|n| n.to_string_lossy());
        if is_markdown(rel) && target.is_some_and(|n| is_markdown(&n)) {
            Ok(path)
        } else {
            Err(PathError::NotMarkdown)
        }
    }

    /// The path of `file` (canonical, inside the vault) relative to the
    /// root, with `/`: the history's name for it.
    pub fn key(&self, file: &Path) -> Option<String> {
        let rel = file.strip_prefix(&self.root).ok()?;
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        parts.map(|p| p.join("/")).filter(|k| !k.is_empty())
    }

    /// The history's name for `rel`, a file that may not be there any
    /// more (removed, its folders too): its nearest existing folder's real
    /// path, which must be inside the vault (rule 7), then the rest as
    /// given, each part one plain name.
    pub fn key_of(&self, rel: &str) -> Result<String, PathError> {
        let parts: Vec<&str> = rel.split('/').collect();
        let plain =
            |p: &&str| !p.is_empty() && *p != "." && *p != ".." && !p.contains(['\\', '\0']);
        if !parts.iter().all(plain) {
            return Err(PathError::Outside);
        }
        if parts.iter().any(|p| is_hidden(p)) {
            return Err(PathError::Hidden);
        }
        // the longest part of it that is there, then the rest
        let mut path = self.root.clone();
        let mut there = 0;
        while there < parts.len() {
            match confine(&self.root, &parts[..=there].join("/")) {
                Ok(p) => path = p,
                Err(PathError::NotFound) => break,
                Err(e) => return Err(e),
            }
            there += 1;
        }
        path.extend(&parts[there..]);
        self.key(&path).ok_or(PathError::Outside)
    }

    /// Checks again, just before it is read or written, that `file` (a
    /// real path of the vault, kept since it was resolved) is still inside
    /// it (rule 7): no folder between the root and the file has been
    /// replaced by a symbolic link since (a real path has none), and the
    /// file itself, if it is a link now, leads inside the vault. A folder
    /// that is not there is allowed ([`Vault::make_folder`] checks what it
    /// makes). What another program swaps in between this check and the
    /// read or the write (microseconds) is not caught: the system calls
    /// that would (`openat` with `O_NOFOLLOW` on each part) are not
    /// portable.
    pub fn still_inside(&self, file: &Path) -> io::Result<()> {
        let outside = || {
            io::Error::other(
                "its folder is no longer inside the vault (a symbolic link put in its place?): \
                 nothing is read or written there",
            )
        };
        let dir = file
            .parent()
            .filter(|d| d.starts_with(&self.root))
            .ok_or_else(outside)?;
        for at in dir.ancestors().take_while(|a| *a != self.root) {
            match fs::symlink_metadata(at) {
                Ok(m) if m.file_type().is_symlink() => return Err(outside()),
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        }
        match file.canonicalize() {
            Ok(real) if !real.starts_with(&self.root) => Err(outside()),
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Whether `file` (a path of the vault, kept since it was resolved) is
    /// still there under its own name: every part below the root listed
    /// exactly by its folder ([`lists`]). An open document's file renamed
    /// by another program to another case or normalization (`a.md` to
    /// `A.md`) is gone from its path, as it is on Linux, although a file
    /// system that ignores case still answers for the old one.
    pub fn named_exactly(&self, file: &Path) -> bool {
        let Ok(rel) = file.strip_prefix(&self.root) else {
            return false;
        };
        let mut dir = self.root.clone();
        rel.components().all(|c| {
            let name = c.as_os_str();
            let listed = name.to_str().is_some_and(|n| lists(&dir, n));
            dir.push(name);
            listed
        })
    }

    /// Makes the folder `dir` again (a document's, removed with its file by
    /// something else, so that the next edit can write the file), after
    /// checking that the part of it that exists is inside the vault.
    pub fn make_folder(&self, dir: &Path) -> io::Result<()> {
        let to_be = crate::settings::canonical_to_be(dir).map_err(io::Error::other)?;
        if !to_be.starts_with(&self.root) {
            return Err(io::Error::other("the folder is not inside the vault"));
        }
        fs::create_dir_all(dir)?;
        if !dir.canonicalize()?.starts_with(&self.root) {
            return Err(io::Error::other("the folder is not inside the vault"));
        }
        Ok(())
    }

    /// The Markdown files and the folders, sorted by path. Names that
    /// begin with `.` are skipped (`.git`, `.obsidian`, the temporary files of a save). A
    /// symbolic link to a file inside the vault is listed; a link that
    /// leaves the vault is not, and links to folders are not followed (no
    /// cycles).
    pub fn list(&self) -> io::Result<Listing> {
        let mut l = Listing::default();
        self.walk(&self.root, "", &mut l)?;
        l.files.sort_by(|a, b| a.path.cmp(&b.path));
        l.folders.sort();
        Ok(l)
    }

    /// The Markdown files and the folders at or under `rel` (a file or a
    /// folder of the vault, which is a folder of the listing too), as
    /// [`Vault::list`] gives them; none if it is not there.
    pub fn list_under(&self, rel: &str) -> Listing {
        let mut l = Listing::default();
        let Ok(path) = confine(&self.root, rel) else {
            return l;
        };
        if path.is_dir() {
            l.folders.push(rel.to_string());
            let _ = self.walk(&path, &format!("{rel}/"), &mut l);
        } else if let Some(entry) = self.entry(rel) {
            l.files.push(entry);
        }
        l
    }

    /// The list's entry for `rel`, if it is a Markdown file of the vault
    /// (its names exact: listed, or checked by [`Vault::list_under`]).
    fn entry(&self, rel: &str) -> Option<FileEntry> {
        let name = rel.rsplit('/').next()?;
        if !is_markdown(name) {
            return None;
        }
        let path = self.resolve_listed_markdown(rel).ok()?;
        let meta = fs::metadata(&path).ok()?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        Some(FileEntry {
            path: rel.to_string(),
            size: meta.len(),
            modified,
        })
    }

    /// The root's folder must be readable; below it, a folder or an entry
    /// that cannot be read is skipped (a folder of mode 000, one removed
    /// meanwhile), so that one does not empty the whole list.
    fn walk(&self, dir: &Path, prefix: &str, l: &mut Listing) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let Ok(entry) = entry else {
                continue;
            };
            let Ok(name) = entry.file_name().into_string() else {
                continue; // not UTF-8: no path of protocol 0 can name it
            };
            if name.starts_with('.') {
                continue;
            }
            let rel = format!("{prefix}{name}");
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                // (unreadable: listed, with nothing in it)
                let _ = self.walk(&entry.path(), &format!("{rel}/"), l);
                l.folders.push(rel);
            } else if let Some(e) = self.entry(&rel) {
                l.files.push(e);
            }
        }
        Ok(())
    }
}

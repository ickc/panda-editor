//! A vault: a folder of Markdown files. Every path a client gives is
//! relative to its root and confined to it (integrity rule 7).

use std::fs;
use std::io;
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
    Io(io::Error),
}

impl PathError {
    pub fn code(&self) -> ErrorCode {
        match self {
            PathError::Outside => ErrorCode::OutsideVault,
            PathError::NotFound => ErrorCode::NotFound,
            PathError::NotMarkdown => ErrorCode::NotMarkdown,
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
            PathError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for PathError {}

/// The canonical path of the existing file or folder `rel` under `root`
/// (which must be canonical), if it stays there. `rel` is a path with `/`:
/// not absolute, no empty part, no `.` or `..`, no `\`; after symbolic
/// links are followed it must still be under `root`.
pub fn confine(root: &Path, rel: &str) -> Result<PathBuf, PathError> {
    if rel.is_empty() || rel.contains(['\\', '\0']) {
        return Err(PathError::Outside);
    }
    // each part must be one plain name, as this system reads it (on
    // Windows that also refuses `C:`)
    let plain = |part: &str| {
        let mut c = Path::new(part).components();
        matches!((c.next(), c.next()), (Some(Component::Normal(n)), None) if n == part)
    };
    if !rel.split('/').all(plain) {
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

    /// The folder's name.
    pub fn name(&self) -> String {
        self.root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The canonical path of a file of the vault (rule 7).
    pub fn resolve(&self, rel: &str) -> Result<PathBuf, PathError> {
        let path = confine(&self.root, rel)?;
        if path.is_file() {
            Ok(path)
        } else {
            Err(PathError::NotFound)
        }
    }

    /// As [`Vault::resolve`], for a Markdown file to edit: the name as
    /// given and the file it leads to must both be Markdown.
    pub fn resolve_markdown(&self, rel: &str) -> Result<PathBuf, PathError> {
        let path = self.resolve(rel)?;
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

    /// The list's entry for `rel`, if it is a Markdown file of the vault.
    fn entry(&self, rel: &str) -> Option<FileEntry> {
        let name = rel.rsplit('/').next()?;
        if !is_markdown(name) {
            return None;
        }
        let path = self.resolve_markdown(rel).ok()?;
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

    fn walk(&self, dir: &Path, prefix: &str, l: &mut Listing) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let Ok(name) = entry.file_name().into_string() else {
                continue; // not UTF-8: no path of protocol 0 can name it
            };
            if name.starts_with('.') {
                continue;
            }
            let rel = format!("{prefix}{name}");
            let kind = entry.file_type()?;
            if kind.is_dir() {
                self.walk(&entry.path(), &format!("{rel}/"), l)?;
                l.folders.push(rel);
            } else if let Some(e) = self.entry(&rel) {
                l.files.push(e);
            }
        }
        Ok(())
    }
}

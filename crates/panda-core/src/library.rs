//! A library: a folder of Markdown files. Every path a client gives is
//! relative to its root and confined to it (integrity rule 7).

use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::kind::{DEPENDENCY_FOLDERS, Kind, kind_of};
use crate::protocol::{ErrorCode, FileEntry};

/// What [`Library::list`] finds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listing {
    /// The files Panda opens (each with its kind).
    pub files: Vec<FileEntry>,
    /// The folders, with `/`: every folder the list walks, so that one
    /// with no note in it is shown too.
    pub folders: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Library {
    /// Canonical: no symbolic link, no `..`. For a file opened alone, its
    /// folder.
    root: PathBuf,
    /// A file opened alone ([`Library::open_lone`]): its name, the only one
    /// this library has.
    lone: Option<String>,
}

/// Why a path was refused.
#[derive(Debug)]
pub enum PathError {
    /// Not a plain relative path, or it leaves the root (rule 7).
    Outside,
    NotFound,
    /// Not a Markdown file, where only Markdown will do.
    NotMarkdown,
    /// A file of no kind (an image, a binary): not opened for editing.
    /// (Its code in the protocol is `not-markdown`, as before kinds.)
    NotADocument,
    /// A part of it, as given or once links are followed, begins with
    /// `.`: `.panda` (the settings, the trash), `.git`, what the list
    /// hides. Not Panda's to open or serve.
    Hidden,
    Io(io::Error),
}

impl PathError {
    pub fn code(&self) -> ErrorCode {
        match self {
            PathError::Outside => ErrorCode::OutsideLibrary,
            PathError::NotFound => ErrorCode::NotFound,
            PathError::NotMarkdown | PathError::NotADocument => ErrorCode::NotMarkdown,
            PathError::Hidden => ErrorCode::OutsideLibrary,
            PathError::Io(_) => ErrorCode::Io,
        }
    }
}

impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PathError::Outside => f.write_str("the path is not inside the library"),
            PathError::NotFound => f.write_str("no such file"),
            PathError::NotMarkdown => {
                f.write_str("not a Markdown file (.md, .markdown, .qmd, .Rmd)")
            }
            PathError::NotADocument => f.write_str(
                "not a file Panda edits (Markdown, or code and plain text by their extension)",
            ),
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
/// far smaller; a file of the library larger than this is never read whole
/// into memory (`/library/` streams it). A notebook has its own cap,
/// [`NOTEBOOK_MAX`].
pub const FILE_MAX: u64 = 16 << 20;

/// The largest notebook Panda reads whole (DESIGN, "Notebooks in the
/// editor": notebooks carry their outputs' images, and the notebook library reads
/// 50 MB in 30 ms; the cap and its memory are measured there).
pub const NOTEBOOK_MAX: u64 = 64 << 20;

/// The cap on reading the file `file` whole: [`NOTEBOOK_MAX`] for a
/// notebook (by its name, as every kind), else [`FILE_MAX`].
pub fn cap_of(file: &Path) -> u64 {
    let notebook =
        file.file_name().and_then(|n| kind_of(&n.to_string_lossy())) == Some(Kind::Notebook);
    if notebook { NOTEBOOK_MAX } else { FILE_MAX }
}

/// The bytes of `file` when it has at most its cap ([`cap_of`]); a larger
/// one is an error of kind [`io::ErrorKind::FileTooLarge`], read no
/// further (bounded whatever its size said: it may grow meanwhile).
pub fn read_capped(file: &Path) -> io::Result<Vec<u8>> {
    let cap = cap_of(file);
    let too_large = || {
        io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("it is larger than {} MB", cap >> 20),
        )
    };
    let f = fs::File::open(file)?;
    if f.metadata()?.len() > cap {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    f.take(cap + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > cap {
        return Err(too_large());
    }
    Ok(bytes)
}

/// A hidden name: one that begins with `.` (`.` and `..` are not names,
/// and [`confine`] refuses them).
fn is_hidden(part: &str) -> bool {
    part.starts_with('.') && part != "." && part != ".."
}

/// Whether a folder named `name` holds what a build made or a package
/// manager fetched ([`DEPENDENCY_FOLDERS`]): its files of text are not
/// listed.
fn is_dependencies(name: &str) -> bool {
    DEPENDENCY_FOLDERS.contains(&name)
}

/// Whether the folder `dir` (a path of the library, `""` for the root) is,
/// or is under, a folder of dependencies.
pub fn under_dependencies(dir: &str) -> bool {
    !dir.is_empty() && dir.split('/').any(is_dependencies)
}

/// Whether `name` is a Markdown file's (`kind::kind_of`).
pub fn is_markdown(name: &str) -> bool {
    kind_of(name) == Some(Kind::Markdown)
}

impl Library {
    pub fn open(root: impl AsRef<Path>) -> io::Result<Library> {
        let root = root.as_ref().canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, "not a folder"));
        }
        Ok(Library { root, lone: None })
    }

    /// A library of one file opened alone, with no folder around it
    /// (DESIGN, "A file opened alone"): in macOS's sandbox, a file given
    /// by the system lets its own path be read and written, and nothing
    /// else in its folder, not even the list. Its root is the file's
    /// folder; its list is that file, by its own metadata; no other name
    /// is resolved; its folder is never listed. A hidden name, or one that
    /// is not UTF-8 or of no kind (`kind::kind_of`), is refused, as a
    /// library's list would not show it.
    pub fn open_lone(file: impl AsRef<Path>) -> io::Result<Library> {
        let file = file.as_ref().canonicalize()?;
        if !file.is_file() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a file"));
        }
        let refused = |why: &str| io::Error::new(io::ErrorKind::InvalidInput, why.to_string());
        let name = file
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| refused("a name that is not UTF-8 is not opened"))?;
        if is_hidden(name) {
            return Err(refused(
                "a hidden name (one that begins with .) is not opened",
            ));
        }
        if kind_of(name).is_none() {
            return Err(refused(&PathError::NotADocument.to_string()));
        }
        let root = file
            .parent()
            .ok_or_else(|| refused("a file with no folder"))?
            .to_path_buf();
        Ok(Library {
            root,
            lone: Some(name.to_string()),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// For a file opened alone, its name.
    pub fn lone(&self) -> Option<&str> {
        self.lone.as_deref()
    }

    /// What this library stands for: its folder, or the file opened alone
    /// (canonical both). The history's database records it, and the
    /// application keys its servers by it.
    pub fn home(&self) -> PathBuf {
        match &self.lone {
            Some(name) => self.root.join(name),
            None => self.root.clone(),
        }
    }

    /// For a file opened alone, why `to` (what the person asked for, as a
    /// verb: "make a note") is refused: nothing but the file is written.
    pub fn alone(&self, to: &str) -> Option<String> {
        self.lone.as_ref().map(|name| {
            format!(
                "{name} is open on its own, with no folder: Panda writes only that file. Open its \
                 folder (File > Open Folder…) to {to}."
            )
        })
    }

    /// Whether `rel` (a plain path) is there by its exact name, as
    /// [`confine`] finds it; for a file opened alone, only its name, by
    /// its path (its folder is not listed).
    pub fn has(&self, rel: &str) -> bool {
        match &self.lone {
            Some(name) => rel == name && self.root.join(name).exists(),
            None => confine(&self.root, rel).is_ok(),
        }
    }

    /// Whether `path` (canonical, inside the library) has a hidden part
    /// below the root.
    fn is_hidden_path(&self, path: &Path) -> bool {
        path.strip_prefix(&self.root).map_or(true, |rel| {
            rel.components()
                .any(|c| c.as_os_str().to_str().is_none_or(is_hidden))
        })
    }

    /// The folder's name; a file opened alone's own.
    pub fn name(&self) -> String {
        if let Some(name) = &self.lone {
            return name.clone();
        }
        self.root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The canonical path of a file of the library (rule 7), not hidden: no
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
        if let Some(name) = &self.lone {
            return self.resolve_lone(name, rel);
        }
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

    /// [`Library::resolve`] for a file opened alone: its name exactly, byte
    /// for byte (its folder cannot be listed, so another spelling that a
    /// file system ignoring case would answer for is refused by the name
    /// alone), and the file itself, not a link put in its place.
    fn resolve_lone(&self, name: &str, rel: &str) -> Result<PathBuf, PathError> {
        if !is_plain(rel) {
            return Err(PathError::Outside);
        }
        if rel != name {
            return Err(PathError::NotFound);
        }
        let path = self.root.join(name);
        match path.canonicalize() {
            Ok(real) if real == path => {}
            Ok(_) => return Err(PathError::Outside),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(PathError::NotFound),
            Err(e) => return Err(PathError::Io(e)),
        }
        if path.is_file() {
            Ok(path)
        } else {
            Err(PathError::NotFound)
        }
    }

    /// As [`Library::resolve`], for a Markdown file to edit: the name as
    /// given and the file it leads to must both be Markdown.
    pub fn resolve_markdown(&self, rel: &str) -> Result<PathBuf, PathError> {
        match self.resolve_document(rel) {
            Ok((path, Kind::Markdown)) => Ok(path),
            Ok(_) | Err(PathError::NotADocument) => Err(PathError::NotMarkdown),
            Err(e) => Err(e),
        }
    }

    /// As [`Library::resolve_markdown`], for a path just found by
    /// [`Library::list`] (its names are the disk's): confined again (rule
    /// 7), its names not looked for again.
    pub fn resolve_listed_markdown(&self, rel: &str) -> Result<PathBuf, PathError> {
        match self.resolve_listed_document(rel) {
            Ok((path, Kind::Markdown)) => Ok(path),
            Ok(_) | Err(PathError::NotADocument) => Err(PathError::NotMarkdown),
            Err(e) => Err(e),
        }
    }

    /// As [`Library::resolve`], for a file to edit, of any kind: the name as
    /// given and the file it leads to (a symbolic link's target) must be
    /// of the same kind, which is returned.
    pub fn resolve_document(&self, rel: &str) -> Result<(PathBuf, Kind), PathError> {
        Self::document(rel, self.resolve(rel)?)
    }

    /// As [`Library::resolve_document`], for a path just found by
    /// [`Library::list`].
    pub fn resolve_listed_document(&self, rel: &str) -> Result<(PathBuf, Kind), PathError> {
        Self::document(rel, self.resolve_with(rel, confine_listed)?)
    }

    fn document(rel: &str, path: PathBuf) -> Result<(PathBuf, Kind), PathError> {
        let target = path.file_name().and_then(|n| kind_of(&n.to_string_lossy()));
        match kind_of(rel) {
            Some(kind) if target == Some(kind) => Ok((path, kind)),
            _ => Err(PathError::NotADocument),
        }
    }

    /// The path of `file` (canonical, inside the library) relative to the
    /// root, with `/`: the history's name for it.
    pub fn key(&self, file: &Path) -> Option<String> {
        let rel = file.strip_prefix(&self.root).ok()?;
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        parts.map(|p| p.join("/")).filter(|k| !k.is_empty())
    }

    /// The history's name for `rel`, a file that may not be there any
    /// more (removed, its folders too): its nearest existing folder's real
    /// path, which must be inside the library (rule 7), then the rest as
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
        if let Some(name) = &self.lone {
            // (its folder is not looked into)
            return if rel == name {
                Ok(name.clone())
            } else {
                Err(PathError::Outside)
            };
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
    /// real path of the library, kept since it was resolved) is still inside
    /// it (rule 7): no folder between the root and the file has been
    /// replaced by a symbolic link since (a real path has none), and the
    /// file itself, if it is a link now, leads inside the library. A folder
    /// that is not there is allowed ([`Library::make_folder`] checks what it
    /// makes). What another program swaps in between this check and the
    /// read or the write (microseconds) is not caught: the system calls
    /// that would (`openat` with `O_NOFOLLOW` on each part) are not
    /// portable.
    pub fn still_inside(&self, file: &Path) -> io::Result<()> {
        let outside = || {
            io::Error::other(
                "its folder is no longer inside the library (a symbolic link put in its place?): \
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

    /// Whether `file` (a path of the library, kept since it was resolved) is
    /// still there under its own name: every part below the root listed
    /// exactly by its folder ([`lists`]). An open document's file renamed
    /// by another program to another case or normalization (`a.md` to
    /// `A.md`) is gone from its path, as it is on Linux, although a file
    /// system that ignores case still answers for the old one.
    ///
    /// A file opened alone is answered for by its path alone, since its
    /// folder cannot be listed: a rename by another program that changes
    /// only its case is not seen as a removal on such a file system.
    pub fn named_exactly(&self, file: &Path) -> bool {
        if let Some(name) = &self.lone {
            return file == self.root.join(name);
        }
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
    /// checking that the part of it that exists is inside the library.
    /// Refused for a file opened alone (its folder is not Panda's).
    pub fn make_folder(&self, dir: &Path) -> io::Result<()> {
        if let Some(why) = self.alone("write anywhere else") {
            return Err(io::Error::other(why));
        }
        let to_be = crate::settings::canonical_to_be(dir).map_err(io::Error::other)?;
        if !to_be.starts_with(&self.root) {
            return Err(io::Error::other("the folder is not inside the library"));
        }
        fs::create_dir_all(dir)?;
        if !dir.canonicalize()?.starts_with(&self.root) {
            return Err(io::Error::other("the folder is not inside the library"));
        }
        Ok(())
    }

    /// The files Panda opens (`kind::kind_of`) and the folders, sorted by
    /// path. Names that
    /// begin with `.` are skipped (`.git`, `.obsidian`, the temporary files of a save). A
    /// symbolic link to a file inside the library is listed; a link that
    /// leaves the library is not, and links to folders are not followed (no
    /// cycles).
    ///
    /// A file opened alone: that file, if it is there (its folder is never
    /// listed).
    pub fn list(&self) -> io::Result<Listing> {
        let mut l = Listing::default();
        if let Some(name) = &self.lone {
            l.files.extend(self.entry(name, false));
            return Ok(l);
        }
        self.walk(&self.root, "", false, &mut l)?;
        l.files.sort_by(|a, b| a.path.cmp(&b.path));
        l.folders.sort();
        Ok(l)
    }

    /// The files and the folders at or under `rel` (a file or a
    /// folder of the library, which is a folder of the listing too), as
    /// [`Library::list`] gives them; none if it is not there.
    pub fn list_under(&self, rel: &str) -> Listing {
        let mut l = Listing::default();
        if let Some(name) = &self.lone {
            if rel == name {
                l.files.extend(self.entry(name, false));
            }
            return l;
        }
        let Ok(path) = confine(&self.root, rel) else {
            return l;
        };
        let (dir, _) = rel.rsplit_once('/').unwrap_or(("", rel));
        let deps = under_dependencies(dir);
        if path.is_dir() {
            l.folders.push(rel.to_string());
            let deps = deps || is_dependencies(rel.rsplit('/').next().unwrap_or(rel));
            let _ = self.walk(&path, &format!("{rel}/"), deps, &mut l);
        } else if let Some(entry) = self.entry(rel, deps) {
            l.files.push(entry);
        }
        l
    }

    /// The list's entry for `rel`, if it is a file of the library that
    /// Panda opens (its names exact: listed, or checked by
    /// [`Library::list_under`]). `deps`: it is under a folder of
    /// dependencies ([`DEPENDENCY_FOLDERS`]), where only Markdown is
    /// listed.
    fn entry(&self, rel: &str, deps: bool) -> Option<FileEntry> {
        if kind_of(rel)? != Kind::Markdown && deps {
            return None;
        }
        let (path, kind) = self.resolve_listed_document(rel).ok()?;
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
            kind,
        })
    }

    /// The root's folder must be readable; below it, a folder or an entry
    /// that cannot be read is skipped (a folder of mode 000, one removed
    /// meanwhile), so that one does not empty the whole list.
    fn walk(&self, dir: &Path, prefix: &str, deps: bool, l: &mut Listing) -> io::Result<()> {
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
                let deps = deps || is_dependencies(&name);
                let _ = self.walk(&entry.path(), &format!("{rel}/"), deps, l);
                l.folders.push(rel);
            } else if let Some(e) = self.entry(&rel, deps) {
                l.files.push(e);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file opened alone answers for its own name only, and never lists
    /// its folder: here a folder that cannot be listed (mode 300, as macOS's
    /// sandbox leaves a file's folder), where it works as with any folder.
    #[test]
    fn a_file_opened_alone() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("dir");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a b.md"), "# A\n").unwrap();
        fs::write(dir.join("other.md"), "other\n").unwrap();
        fs::write(dir.join("img.png"), "png").unwrap();
        let root = dir.canonicalize().unwrap();
        #[cfg(unix)]
        let mode = |m: u32| {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&dir, fs::Permissions::from_mode(m)).unwrap();
        };
        #[cfg(unix)]
        mode(0o300);
        let v = Library::open_lone(dir.join("a b.md")).unwrap();
        assert_eq!(v.lone(), Some("a b.md"));
        assert_eq!(v.root(), root);
        assert_eq!(v.home(), root.join("a b.md"));
        assert_eq!(v.name(), "a b.md");
        let l = v.list().unwrap();
        assert_eq!(l.files.len(), 1);
        assert_eq!(l.files[0].path, "a b.md");
        assert_eq!(l.files[0].size, 4);
        assert!(l.folders.is_empty());
        assert_eq!(v.list_under("a b.md").files.len(), 1);
        assert!(v.list_under("other.md").files.is_empty());
        assert_eq!(v.resolve_markdown("a b.md").unwrap(), root.join("a b.md"));
        for other in ["other.md", "img.png", "A B.md", "x/a b.md"] {
            assert!(
                matches!(v.resolve(other), Err(PathError::NotFound)),
                "{other}"
            );
        }
        for out in ["../a b.md", "/etc/passwd", "", "./a b.md"] {
            assert!(matches!(v.resolve(out), Err(PathError::Outside)), "{out}");
        }
        assert!(v.resolve(".panda/library.toml").is_err());
        assert_eq!(v.key_of("a b.md").unwrap(), "a b.md");
        assert!(v.key_of("other.md").is_err());
        assert!(v.has("a b.md") && !v.has("other.md"));
        assert!(v.named_exactly(&root.join("a b.md")));
        assert!(!v.named_exactly(&root.join("other.md")));
        assert!(v.still_inside(&root.join("a b.md")).is_ok());
        let e = v.make_folder(&root.join("sub")).unwrap_err();
        assert!(e.to_string().contains("open on its own"), "{e}");
        assert!(v.alone("make a note").unwrap().ends_with("to make a note."));
        #[cfg(unix)]
        mode(0o700);
        assert!(!root.join("sub").exists());
        // removed: not listed, not found; back: there again
        fs::remove_file(root.join("a b.md")).unwrap();
        assert!(v.list().unwrap().files.is_empty());
        assert!(!v.has("a b.md"));
        assert!(matches!(v.resolve("a b.md"), Err(PathError::NotFound)));
        // a link put in its place is not followed, even to its folder
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("other.md"), root.join("a b.md")).unwrap();
            assert!(matches!(v.resolve("a b.md"), Err(PathError::Outside)));
        }
        // and a plain library answers as before
        assert!(Library::open(&root).unwrap().lone().is_none());
    }

    #[test]
    fn what_is_not_opened_alone() {
        let d = tempfile::tempdir().unwrap();
        for name in [
            ".hidden.md",
            ".hidden.py",
            ".hidden.ipynb",
            "a.png",
            "noext",
        ] {
            fs::write(d.path().join(name), "x").unwrap();
            assert!(Library::open_lone(d.path().join(name)).is_err(), "{name}");
        }
        // a file of text is opened alone as a note is
        // (a notebook too: its name says a kind; its content is read when
        // it is opened)
        for name in ["a.txt", "b.py", "Makefile", "c.qmd", "d.ipynb"] {
            fs::write(d.path().join(name), "x").unwrap();
            let v = Library::open_lone(d.path().join(name)).unwrap();
            assert_eq!(v.list().unwrap().files[0].path, name);
            assert!(v.resolve_document(name).is_ok(), "{name}");
        }
        assert!(Library::open_lone(d.path()).is_err());
        assert!(Library::open_lone(d.path().join("none.md")).is_err());
    }
}

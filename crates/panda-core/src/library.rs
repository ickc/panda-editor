//! A library: a folder of Markdown files. Every path a client gives is
//! relative to its root and confined to it (integrity rule 7).

use std::collections::VecDeque;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Component, Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, mpsc};
use std::time::UNIX_EPOCH;

use crate::coordinated::{Coordinated, Seen};
use crate::kind::{DEPENDENCY_FOLDERS, Kind, kind_of};
use crate::paths;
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
    /// The person's own files the library shows at its root under their
    /// names, from outside it ([`Library::with_own`]: the macOS
    /// application's Drafts, its person's settings file): each name and
    /// its path (its folder canonical).
    own: Vec<(String, PathBuf)>,
    /// The system's file coordination, when the application asks for it
    /// ([`Library::with_coordinated`]: a folder picked on iOS). `None`:
    /// every read and write is plain, as always.
    coordinated: Option<Coordinated>,
    /// Nothing is written in it ([`Library::read_only`]: the manual the
    /// macOS application carries).
    read_only: bool,
}

/// Why a write is refused in a read-only library ([`Library::read_only`]),
/// in words for the person.
pub const READ_ONLY: &str = "This library is read only: Panda’s manual, which comes with the \
     application and is laid out again from it. Nothing in it can be changed here.";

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
    let path = root.join(rel);
    // (a link to a server is refused before it is followed)
    if !paths::stays_on_disk(root, &path) {
        return Err(PathError::Outside);
    }
    let path = paths::real(&path).map_err(|e| match e.kind() {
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
/// this system reads it (on Windows that also refuses `C:`, a stream, a
/// device, a name with a full stop at its end: `paths::nameable`): not
/// absolute, no empty part, no `.` or `..`, no `\`.
fn is_plain(rel: &str) -> bool {
    let plain = |part: &str| {
        let mut c = Path::new(part).components();
        matches!((c.next(), c.next()), (Some(Component::Normal(n)), None) if n == part)
            && paths::nameable(part)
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
/// Whether the person's own file `path` ([`Library::with_own`]: its folder
/// canonical when the library was made) is still itself: its folder not
/// replaced by a link since (it is still canonical), the file a regular
/// file and not a link.
fn own_still(path: &Path) -> Result<(), PathError> {
    let dir = path.parent().ok_or(PathError::Outside)?;
    match paths::real(dir) {
        Ok(real) if real == dir => {}
        Ok(_) => return Err(PathError::Outside),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(PathError::NotFound),
        Err(e) => return Err(PathError::Io(e)),
    }
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_file() => Ok(()),
        Ok(m) if m.file_type().is_symlink() => Err(PathError::Outside),
        Ok(_) => Err(PathError::NotFound),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(PathError::NotFound),
        Err(e) => Err(PathError::Io(e)),
    }
}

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
        let root = paths::real(root.as_ref())?;
        if !root.is_dir() {
            return Err(io::Error::new(io::ErrorKind::NotADirectory, "not a folder"));
        }
        Ok(Library {
            root,
            lone: None,
            own: Vec::new(),
            coordinated: None,
            read_only: false,
        })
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
        let file = paths::real(file.as_ref())?;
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
            own: Vec::new(),
            coordinated: None,
            read_only: false,
        })
    }

    /// The library with `files` of the person's own, from outside it, shown
    /// at its root under their names (DESIGN, "The person's settings file":
    /// the macOS application's Drafts shows the settings file, which is in
    /// the application's data folder). The exception to "nothing outside
    /// the library", and the whole of it:
    /// - a file is reached by its name exactly, byte for byte (no other
    ///   case, normalization or path: `./settings.json`, `a/../settings.json`
    ///   and `Settings.json` are the library's own names, resolved in it);
    /// - it is that file itself, a regular file, never a symbolic link put
    ///   in its place, in its folder as it was when the library was made
    ///   (the folder not replaced since);
    /// - nothing else of its folder is listed, read or written: its name is
    ///   the only way to it;
    /// - while it is not there it is neither listed nor made: a name of the
    ///   library's own (a file of the library's root by that name is not
    ///   shown, the person's file standing in its place).
    ///
    /// Refused: a file of no kind, a hidden or non-UTF-8 name, one inside
    /// the library, a folder that is not there, two of one name, and any
    /// for a file opened alone. Renaming, moving and removing it are the
    /// server's to refuse ([`Library::is_own`]).
    pub fn with_own(mut self, files: &[PathBuf]) -> io::Result<Library> {
        let refused = |why: String| io::Error::new(io::ErrorKind::InvalidInput, why);
        if self.lone.is_some() {
            return Err(refused("a file opened alone shows nothing else".into()));
        }
        for file in files {
            let name = file
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !is_hidden(n) && kind_of(n).is_some())
                .ok_or_else(|| {
                    refused(format!(
                        "{}: not a name of a file Panda opens",
                        file.display()
                    ))
                })?;
            let dir = file
                .parent()
                .ok_or_else(|| refused(format!("{}: no folder", file.display())))?;
            let dir = paths::real(dir)?;
            if dir.starts_with(&self.root) {
                return Err(refused(format!("{}: inside the library", file.display())));
            }
            if self.own.iter().any(|(n, _)| n == name) {
                return Err(refused(format!("{name}: twice")));
            }
            self.own.push((name.to_string(), dir.join(name)));
        }
        Ok(self)
    }

    /// The library with its reads and writes through the system's file
    /// coordination (DESIGN, "Coordinated reads and saves"; the module
    /// `coordinated`): a folder picked on iOS, or a file opened alone there
    /// (DESIGN, "A file opened alone", on iOS). Refused for a library with
    /// the person's own files and a read-only one: neither is coordinated,
    /// and a combination no test runs is not offered.
    pub fn with_coordinated(mut self, c: Coordinated) -> io::Result<Library> {
        if !self.own.is_empty() || self.read_only {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a library with the person’s own files, or a read-only one, is not coordinated",
            ));
        }
        self.coordinated = Some(c);
        Ok(self)
    }

    /// The library read only (DESIGN, "The manual"): nothing is written in
    /// it, by any request; its server refuses each with [`READ_ONLY`]
    /// (`ErrorCode::ReadOnly`), and the lowest writes (a note's save, a
    /// folder made again) refuse too. Refused with the person's own files
    /// and with coordination: no library has both.
    pub fn read_only(mut self) -> io::Result<Library> {
        if self.lone.is_some() || !self.own.is_empty() || self.coordinated.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a file opened alone, a library with the person’s own files or a coordinated one \
                 is not read only",
            ));
        }
        self.read_only = true;
        Ok(self)
    }

    /// Whether nothing is written in this library ([`Library::read_only`]).
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// The system's file coordination, when the library has it.
    pub fn coordinated(&self) -> Option<&Coordinated> {
        self.coordinated.as_ref()
    }

    /// Whether `rel` is the name of one of the person's own files
    /// ([`Library::with_own`]), there or not: never made, renamed, moved
    /// or removed through the library.
    pub fn is_own(&self, rel: &str) -> bool {
        self.own.iter().any(|(n, _)| n == rel)
    }

    /// The person's own file `file` is (its path, as resolved), by name.
    fn own_of(&self, file: &Path) -> Option<&str> {
        self.own
            .iter()
            .find(|(_, p)| p == file)
            .map(|(n, _)| n.as_str())
    }

    /// The person's own file named `rel` exactly: the file itself (a
    /// regular file, not a link), in its folder as it was.
    fn resolve_own(&self, rel: &str) -> Option<Result<PathBuf, PathError>> {
        let (_, path) = self.own.iter().find(|(n, _)| n == rel)?;
        Some(own_still(path).map(|()| path.clone()))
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
        // (where a folder is opened: the Mac's menu, or on iOS the library
        // switcher's last row)
        let how = if cfg!(target_os = "ios") {
            "Open a folder… in the list of libraries"
        } else {
            "File > Open Folder…"
        };
        self.lone.as_ref().map(|name| {
            format!(
                "{name} is open on its own, with no folder: Panda writes only that file. Open its \
                 folder ({how}) to {to}."
            )
        })
    }

    /// Whether `rel` (a plain path) is there by its exact name, as
    /// [`confine`] finds it; for a file opened alone, only its name, by
    /// its path (its folder is not listed).
    pub fn has(&self, rel: &str) -> bool {
        if let Some(own) = self.resolve_own(rel) {
            return own.is_ok();
        }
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
        let path = self.there(rel, confine)?;
        if path.is_file() {
            Ok(path)
        } else {
            Err(PathError::NotFound)
        }
    }

    /// The canonical path of what is at `rel`, a file or a folder: every
    /// check of [`Library::resolve`] but the last.
    fn there(
        &self,
        rel: &str,
        confine: fn(&Path, &str) -> Result<PathBuf, PathError>,
    ) -> Result<PathBuf, PathError> {
        if let Some(name) = &self.lone {
            return self.resolve_lone(name, rel);
        }
        if let Some(own) = self.resolve_own(rel) {
            return own;
        }
        if is_plain(rel) && rel.split('/').any(is_hidden) {
            return Err(PathError::Hidden);
        }
        let path = confine(&self.root, rel)?;
        if self.is_hidden_path(&path) {
            return Err(PathError::Hidden);
        }
        Ok(path)
    }

    /// Where the note or the folder `rel` is on this computer, for the
    /// person (their file manager, a path copied: DESIGN, "A file's place
    /// on the computer"): checked as [`Library::resolve`] checks a path to
    /// open, then named as the list names it, so that a link is shown
    /// where the link is, not where it leads.
    pub fn place(&self, rel: &str) -> Result<PathBuf, PathError> {
        let real = self.there(rel, confine)?;
        if self.lone.is_some() || self.is_own(rel) {
            return Ok(real);
        }
        let mut path = self.root.clone();
        path.extend(rel.split('/'));
        Ok(path)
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
        match paths::real_in(&self.root, &path) {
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
        if let Some(name) = self.own_of(file) {
            return Some(name.to_string());
        }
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
        if self.is_own(rel) {
            return Ok(rel.to_string());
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
        if self.own_of(file).is_some() {
            // (the person's own file: itself, in its folder as it was)
            return own_still(file).map_err(|e| match e {
                PathError::Io(e) => e,
                e => io::Error::other(format!("the person’s own file: {e}")),
            });
        }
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
        match paths::real_in(&self.root, file) {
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
        if self.own_of(file).is_some() {
            return own_still(file).is_ok();
        }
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
        if self.read_only {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, READ_ONLY));
        }
        if let Some(why) = self.alone("write anywhere else") {
            return Err(io::Error::other(why));
        }
        if !paths::stays_on_disk(&self.root, dir) {
            return Err(io::Error::other("the folder is not inside the library"));
        }
        let to_be = crate::settings::canonical_to_be(dir).map_err(io::Error::other)?;
        if !to_be.starts_with(&self.root) {
            return Err(io::Error::other("the folder is not inside the library"));
        }
        fs::create_dir_all(dir)?;
        if !paths::real_in(&self.root, dir)?.starts_with(&self.root) {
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
        self.list_in_parts(LISTING_THREADS, &mut |_| {})
    }

    /// [`Library::list`], told as it comes: `part` is given each folder's
    /// reading as it is read (the folder itself in `folders`, the root's
    /// part with none, and the files directly in it), by `threads` threads
    /// reading folders at once, breadth first (a folder's sub-folders are
    /// read after the folders found before them), so that the top of the
    /// tree comes first. A folder's part always comes before its
    /// sub-folders' parts. A folder swapped for a link since its name was
    /// read gives no part (nothing of it is listed, rule 7, "Listed"); one
    /// that cannot be read gives its name with nothing in it. The whole is
    /// returned at the end, sorted by path, the same as `list`'s. With 0
    /// threads, one.
    pub fn list_in_parts(
        &self,
        threads: usize,
        part: &mut dyn FnMut(Listing),
    ) -> io::Result<Listing> {
        let mut whole = Listing::default();
        if let Some(name) = &self.lone {
            whole.files = self.entries(self.found(name, false).into_iter().collect());
            part(whole.clone());
            return Ok(whole);
        }
        let queue = Queue {
            state: Mutex::new(Waiting {
                folders: VecDeque::from([Folder {
                    dir: self.root.clone(),
                    rel: String::new(),
                    deps: false,
                }]),
                busy: 0,
                failed: None,
            }),
            changed: Condvar::new(),
        };
        let mut paths: Vec<PathBuf> = Vec::new();
        std::thread::scope(|s| {
            let (tx, rx) = mpsc::channel();
            // (each named as the thread that asked: the re-scan's, a
            // page's listing; what the system answers there is theirs)
            let name = std::thread::current()
                .name()
                .unwrap_or("listing")
                .to_string();
            let mut spawned = 0;
            for _ in 0..threads.max(1) {
                let (tx, queue) = (tx.clone(), &queue);
                spawned += usize::from(
                    std::thread::Builder::new()
                        .name(name.clone())
                        .spawn_scoped(s, move || self.read_folders(queue, &tx))
                        .is_ok(),
                );
            }
            if spawned == 0 {
                // (no thread to be had: read here, the parts all at the end)
                self.read_folders(&queue, &tx);
            }
            drop(tx);
            for (l, found) in rx {
                paths.extend(found);
                whole.files.extend(l.files.iter().cloned());
                whole.folders.extend(l.folders.iter().cloned());
                part(l);
            }
        });
        if let Some(e) = lock(&queue.state).failed.take() {
            return Err(e);
        }
        if let Some(c) = &self.coordinated {
            // (the answers of files that went let go)
            c.keep_answers(&paths.iter().map(PathBuf::as_path).collect());
        }
        whole.files.sort_by(|a, b| a.path.cmp(&b.path));
        whole.folders.sort();
        Ok(whole)
    }

    /// One thread of [`Library::list_in_parts`]: takes the next folder to
    /// read until none is left and no other thread is reading one (which
    /// could find more), and sends each folder's part (with the paths of
    /// its files) before its sub-folders are queued.
    fn read_folders(&self, queue: &Queue, tx: &mpsc::Sender<(Listing, Vec<PathBuf>)>) {
        loop {
            let folder = {
                let mut q = lock(&queue.state);
                loop {
                    if let Some(f) = q.folders.pop_front() {
                        q.busy += 1;
                        break Some(f);
                    }
                    if q.busy == 0 {
                        break None;
                    }
                    q = queue
                        .changed
                        .wait(q)
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            };
            let Some(folder) = folder else {
                queue.changed.notify_all();
                return;
            };
            let root = folder.rel.is_empty();
            let prefix = if root {
                String::new()
            } else {
                format!("{}/", folder.rel)
            };
            let mut l = Listing::default();
            let mut next = Vec::new();
            let mut paths = Vec::new();
            let mut failed = None;
            match self.read_folder(&folder.dir, &prefix, folder.deps) {
                Ok(Some(read)) => {
                    let mut found = read.found;
                    if root {
                        // the person's own files, in the place of the
                        // root's of their names
                        found.retain(|f| !self.is_own(&f.rel));
                        let own: Vec<String> = self.own.iter().map(|(n, _)| n.clone()).collect();
                        for name in own {
                            found.extend(self.found(&name, false));
                        }
                    } else {
                        l.folders.push(folder.rel);
                    }
                    paths = found.iter().map(|f| f.path.clone()).collect();
                    l.files = self.entries(found);
                    next = read.folders;
                }
                // (swapped for a link since its name was read: nothing)
                Ok(None) if !root => {}
                Ok(None) => {
                    failed = Some(io::Error::other(
                        "the library’s folder is no longer where it was (a symbolic link put in \
                         its place?): nothing is listed",
                    ));
                }
                Err(e) if root => failed = Some(e),
                // (unreadable: listed, with nothing in it)
                Err(_) => l.folders.push(folder.rel),
            }
            if failed.is_none() && (root || !l.folders.is_empty()) {
                let _ = tx.send((l, paths));
            }
            let mut q = lock(&queue.state);
            q.busy -= 1;
            if failed.is_some() {
                q.failed = failed;
            }
            q.folders.extend(next);
            drop(q);
            queue.changed.notify_all();
        }
    }

    /// The files and the folders at or under `rel` (a file or a
    /// folder of the library, which is a folder of the listing too), as
    /// [`Library::list`] gives them; none if it is not there.
    pub fn list_under(&self, rel: &str) -> Listing {
        let mut l = Listing::default();
        let mut found = Vec::new();
        if self.is_own(rel) {
            found.extend(self.found(rel, false));
        } else if let Some(name) = &self.lone {
            if rel == name {
                found.extend(self.found(name, false));
            }
        } else if let Ok(path) = confine(&self.root, rel) {
            let (dir, _) = rel.rsplit_once('/').unwrap_or(("", rel));
            let deps = under_dependencies(dir);
            if path.is_dir() {
                l.folders.push(rel.to_string());
                let deps = deps || is_dependencies(rel.rsplit('/').next().unwrap_or(rel));
                if let Ok(false) = self.walk(&path, &format!("{rel}/"), deps, &mut l, &mut found) {
                    // (swapped for a link since it was confined)
                    return Listing::default();
                }
            } else {
                found.extend(self.found(rel, deps));
            }
        }
        l.files = self.entries(found);
        l
    }

    /// The file `rel`, if it is a file of the library that Panda opens
    /// (its names exact: listed, or checked by [`Library::list_under`]),
    /// with what the list says of it but whether it is downloaded.
    /// `deps`: it is under a folder of dependencies
    /// ([`DEPENDENCY_FOLDERS`]), where only Markdown is listed.
    fn found(&self, rel: &str, deps: bool) -> Option<Found> {
        if kind_of(rel)? != Kind::Markdown && deps {
            return None;
        }
        let (path, kind) = self.resolve_listed_document(rel).ok()?;
        let meta = fs::metadata(&path).ok()?;
        Some(Found {
            rel: rel.to_string(),
            path,
            kind,
            meta,
        })
    }

    /// The list's entries of the files `found`: in a coordinated library,
    /// whether each is downloaded asked of the application once for them
    /// all, and only for those it has not answered for as they are now
    /// (`Coordinated::remote_of`; only the application knows: the core
    /// never guesses from a name).
    fn entries(&self, found: Vec<Found>) -> Vec<FileEntry> {
        let remote = match &self.coordinated {
            Some(c) if !found.is_empty() => c.remote_of(
                &found
                    .iter()
                    .map(|f| (f.path.clone(), Seen::of(&f.meta)))
                    .collect::<Vec<_>>(),
            ),
            _ => vec![false; found.len()],
        };
        found
            .into_iter()
            .zip(remote)
            .map(|(f, remote)| FileEntry {
                modified: f
                    .meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs()),
                size: f.meta.len(),
                path: f.rel,
                kind: f.kind,
                remote,
            })
            .collect()
    }

    /// The files and folders under the folder `dir` (a real path of the
    /// library: canonical, inside), `prefix` its path in the library.
    /// Rule 7 is checked once a folder, not once a file (DESIGN, rule 7,
    /// "Listed"): the folder's names are read, then the folder is made
    /// canonical; if that is not `dir` (a symbolic link put in its place,
    /// or in a folder above it, since it was found), nothing of it is
    /// listed (`Ok(false)`). In a folder so checked, an entry the system
    /// says is a regular file is inside by its name alone, and its
    /// metadata is the entry's own (`DirEntry::metadata`, which does not
    /// follow a link: a file swapped for a link meanwhile is seen as the
    /// link); a folder is walked by its name (and checked in its turn); a
    /// link is resolved in full, as a path a page gives
    /// ([`Library::found`]), and a link to a folder is never walked.
    ///
    /// The root's folder must be readable; below it, a folder or an entry
    /// that cannot be read is skipped (a folder of mode 000, one removed
    /// meanwhile), so that one does not empty the whole list. The files
    /// go to `found`, the folders to `l`. (`list_under`'s walk, one folder
    /// after another; [`Library::list_in_parts`] reads the same folders
    /// by [`Library::read_folder`] too, a few at once.)
    fn walk(
        &self,
        dir: &Path,
        prefix: &str,
        deps: bool,
        l: &mut Listing,
        found: &mut Vec<Found>,
    ) -> io::Result<bool> {
        let Some(read) = self.read_folder(dir, prefix, deps)? else {
            return Ok(false);
        };
        found.extend(read.found);
        for f in read.folders {
            // (unreadable: listed, with nothing in it)
            if !matches!(
                self.walk(&f.dir, &format!("{}/", f.rel), f.deps, l, found),
                Ok(false)
            ) {
                l.folders.push(f.rel);
            }
        }
        Ok(true)
    }

    /// One folder of [`Library::walk`] (its rules, rule 7 checked once):
    /// its files, and its sub-folders to read next; `None` if it is no
    /// longer at its real path (nothing of it is listed).
    fn read_folder(&self, dir: &Path, prefix: &str, deps: bool) -> io::Result<Option<Read>> {
        if let Some(c) = &self.coordinated {
            c.reading_folder(dir);
        }
        let entries: Vec<fs::DirEntry> = fs::read_dir(dir)?.flatten().collect();
        // (after the names are read: a swap for a link while they were
        // read is caught too)
        if paths::real_in(&self.root, dir)? != dir {
            return Ok(None);
        }
        let mut read = Read {
            found: Vec::new(),
            folders: Vec::new(),
        };
        let found = &mut read.found;
        for entry in entries {
            let Ok(name) = entry.file_name().into_string() else {
                continue; // not UTF-8: no path of protocol 0 can name it
            };
            if name.starts_with('.') || !is_plain(&name) {
                continue;
            }
            let rel = format!("{prefix}{name}");
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                read.folders.push(Folder {
                    dir: entry.path(),
                    rel,
                    deps: deps || is_dependencies(&name),
                });
            } else if kind.is_file() {
                let Some(kind) = kind_of(&name) else {
                    continue;
                };
                if kind != Kind::Markdown && deps {
                    continue;
                }
                match entry.metadata() {
                    Ok(meta) if meta.is_file() => found.push(Found {
                        rel,
                        path: entry.path(),
                        kind,
                        meta,
                    }),
                    // (a link put in its place since the names were read)
                    Ok(meta) if meta.is_symlink() => found.extend(self.found(&rel, deps)),
                    _ => {}
                }
            } else if kind.is_symlink() {
                found.extend(self.found(&rel, deps));
            }
        }
        Ok(Some(read))
    }
}

/// How many folders [`Library::list`] reads at once (DESIGN, "The first
/// opening of a library, shown as it happens"). In a library in iCloud
/// Drive the one measurement there is, on a
/// phone: 221 folders never listed by the device, the tree whole in 29 s
/// read one folder at a time, in 17 s eight at a time (iOS fetches a
/// folder's list as it is read, 70 to 750 ms a folder, and sets the pace).
/// On a local disk, measured (`examples/list_scale.rs --threads`): 100,000
/// notes in 170 to 190 ms by one thread, about 40 ms by eight, no
/// faster by sixteen; the simulator's walk on the Mac's disk the same
/// (past eight no faster).
pub const LISTING_THREADS: usize = 8;

/// A file of a listing, before whether it is downloaded is known.
struct Found {
    rel: String,
    path: PathBuf,
    kind: Kind,
    meta: fs::Metadata,
}

/// A folder to read: its real path, its path in the library (`""` for the
/// root), and whether it is, or is under, a folder of dependencies.
struct Folder {
    dir: PathBuf,
    rel: String,
    deps: bool,
}

/// What one folder's reading found ([`Library::read_folder`]).
struct Read {
    found: Vec<Found>,
    folders: Vec<Folder>,
}

/// The folders a listing has still to read, shared by its threads
/// ([`Library::list_in_parts`]).
struct Queue {
    state: Mutex<Waiting>,
    changed: Condvar,
}

struct Waiting {
    folders: VecDeque<Folder>,
    /// The threads reading a folder now (each may queue more).
    busy: usize,
    /// The root could not be read, or is no longer where it was.
    failed: Option<io::Error>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A library (`drafts`) showing the person's own files of another
    /// folder (`data`, as the application's data folder), and that folder's
    /// other files.
    fn with_own() -> (tempfile::TempDir, Library, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let drafts = d.path().join("drafts");
        let data = d.path().join("data");
        fs::create_dir(&drafts).unwrap();
        fs::create_dir(&data).unwrap();
        fs::write(drafts.join("Untitled.md"), "draft\n").unwrap();
        fs::write(data.join("settings.json"), "{}\n").unwrap();
        fs::write(data.join("recent.json"), "secret\n").unwrap();
        fs::write(data.join("other.json"), "other\n").unwrap();
        fs::create_dir(data.join("0123")).unwrap();
        fs::write(data.join("0123/history.md"), "history\n").unwrap();
        let lib = Library::open(&drafts)
            .unwrap()
            .with_own(&[data.join("settings.json"), data.join("keymap.json")])
            .unwrap();
        let data = crate::paths::real(&data).unwrap();
        (d, lib, data)
    }

    #[test]
    fn the_persons_own_files_by_their_names_only() {
        let (_d, lib, data) = with_own();
        let settings = data.join("settings.json");
        // its name exactly: the file itself, as a document of its kind
        assert_eq!(lib.resolve("settings.json").unwrap(), settings);
        assert_eq!(
            lib.resolve_document("settings.json").unwrap(),
            (settings.clone(), Kind::Text)
        );
        assert_eq!(lib.key(&settings).as_deref(), Some("settings.json"));
        assert_eq!(lib.key_of("settings.json").unwrap(), "settings.json");
        assert!(lib.has("settings.json") && lib.is_own("settings.json"));
        assert!(lib.named_exactly(&settings));
        lib.still_inside(&settings).unwrap();
        // listed at the root, with the drafts; not the folder's others; the
        // keymap not there: not listed, not found
        let names: Vec<String> = lib
            .list()
            .unwrap()
            .files
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(names, ["Untitled.md", "settings.json"]);
        assert_eq!(lib.list_under("settings.json").files.len(), 1);
        assert!(matches!(
            lib.resolve("keymap.json"),
            Err(PathError::NotFound)
        ));
        assert!(lib.is_own("keymap.json") && !lib.has("keymap.json"));
        // no other spelling, path or file of its folder
        for other in [
            "./settings.json",
            "a/../settings.json",
            "Settings.json",
            "SETTINGS.JSON",
            "settings.json/",
            "/settings.json",
            "settings.json\0",
            "../data/settings.json",
            "recent.json",
            "other.json",
            "../data/recent.json",
            "../data/other.json",
            "0123/history.md",
            "../data/0123/history.md",
        ] {
            assert!(lib.resolve(other).is_err(), "{other}");
            assert!(!lib.has(other) || lib.resolve(other).is_ok(), "{other}");
        }
        assert!(lib.key(&data.join("recent.json")).is_none());
        assert!(lib.still_inside(&data.join("other.json")).is_err());
        assert!(
            lib.still_inside(&data.join("settings (conflict).json"))
                .is_err()
        );
        assert!(!lib.named_exactly(&data.join("other.json")));
        // nothing of its folder is made
        assert!(lib.make_folder(&data.join("new")).is_err());
    }

    #[test]
    fn the_persons_own_file_replaced_by_a_link_or_its_folder_moved() {
        let (d, lib, data) = with_own();
        let settings = data.join("settings.json");
        // a link in its place (to another file of the folder): refused
        fs::remove_file(&settings).unwrap();
        crate::test_system::symlink(data.join("recent.json"), &settings);
        assert!(matches!(
            lib.resolve("settings.json"),
            Err(PathError::Outside)
        ));
        assert!(lib.still_inside(&settings).is_err());
        assert!(!lib.named_exactly(&settings));
        assert!(
            lib.list()
                .unwrap()
                .files
                .iter()
                .all(|f| f.path != "settings.json")
        );
        // a folder in its place: not a file
        fs::remove_file(&settings).unwrap();
        fs::create_dir(&settings).unwrap();
        assert!(lib.resolve("settings.json").is_err());
        fs::remove_dir(&settings).unwrap();
        fs::write(&settings, "{}").unwrap();
        lib.resolve("settings.json").unwrap();
        // its folder replaced by a link to another: refused
        let moved = d.path().join("moved");
        fs::rename(&data, &moved).unwrap();
        crate::test_system::symlink(&moved, &data);
        assert!(matches!(
            lib.resolve("settings.json"),
            Err(PathError::Outside)
        ));
        assert!(lib.still_inside(&settings).is_err());
    }

    /// Where a note or a folder is, for the person's file manager: what
    /// `resolve` refuses is refused, a folder has a place too, and a link's
    /// is its own.
    #[test]
    fn the_place_of_a_note_and_of_a_folder() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("library");
        fs::create_dir_all(dir.join("two words/日")).unwrap();
        fs::create_dir_all(dir.join(".panda")).unwrap();
        fs::write(dir.join("two words/a #1.md"), "a\n").unwrap();
        fs::write(dir.join(".panda/library.toml"), "").unwrap();
        fs::write(d.path().join("out.md"), "out\n").unwrap();
        fs::create_dir(d.path().join("out")).unwrap();
        crate::test_system::symlink(dir.join("two words/a #1.md"), dir.join("link.md"));
        crate::test_system::symlink(d.path().join("out.md"), dir.join("away.md"));
        crate::test_system::symlink(d.path().join("out"), dir.join("away"));
        let v = Library::open(&dir).unwrap();
        let root = v.root().to_path_buf();
        let there = |rel: &str| v.place(rel).unwrap();
        // (each name joined, so that Windows' path has its own separators)
        assert_eq!(
            there("two words/a #1.md"),
            root.join("two words").join("a #1.md")
        );
        assert_eq!(
            there("two words/a #1.md").to_str().unwrap().contains('/'),
            cfg!(unix)
        );
        assert_eq!(there("two words/日"), root.join("two words").join("日"));
        assert_eq!(there("link.md"), root.join("link.md"));
        for out in [
            "",
            "..",
            "../out.md",
            "two words/../../out.md",
            "/etc",
            "a\\b",
            "./link.md",
        ] {
            assert!(matches!(v.place(out), Err(PathError::Outside)), "{out}");
        }
        for out in ["away.md", "away"] {
            assert!(matches!(v.place(out), Err(PathError::Outside)), "{out}");
        }
        for hidden in [".panda", ".panda/library.toml"] {
            assert!(
                matches!(v.place(hidden), Err(PathError::Hidden)),
                "{hidden}"
            );
        }
        for gone in ["gone.md", "two words/gone", "LINK.md"] {
            assert!(matches!(v.place(gone), Err(PathError::NotFound)), "{gone}");
        }
        // a file opened alone, and nothing beside it; in Drafts, the
        // person's own file where it is
        let alone = Library::open_lone(dir.join("link.md"));
        if let Ok(alone) = alone {
            assert!(alone.place("two words").is_err());
        }
        let alone = Library::open_lone(dir.join("two words/a #1.md")).unwrap();
        assert_eq!(
            alone.place("a #1.md").unwrap(),
            root.join("two words").join("a #1.md")
        );
        assert!(alone.place("日").is_err());
        let (_d, drafts, data) = with_own();
        assert_eq!(
            drafts.place("settings.json").unwrap(),
            data.join("settings.json")
        );
        assert!(drafts.place("recent.json").is_err());
    }

    #[test]
    fn a_file_of_the_root_by_an_own_name_is_not_shown() {
        let (d, lib, data) = with_own();
        let drafts = crate::paths::real(&d.path().join("drafts")).unwrap();
        fs::write(drafts.join("settings.json"), "the drafts'\n").unwrap();
        fs::write(drafts.join("keymap.json"), "the drafts'\n").unwrap();
        let names: Vec<String> = lib
            .list()
            .unwrap()
            .files
            .into_iter()
            .map(|f| f.path)
            .collect();
        assert_eq!(names, ["Untitled.md", "settings.json"]);
        // the person's, not the root's; the keymap not there: not found
        assert_eq!(
            lib.resolve("settings.json").unwrap(),
            data.join("settings.json")
        );
        assert!(lib.resolve("keymap.json").is_err());
    }

    #[test]
    fn what_is_refused_as_an_own_file() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        fs::create_dir(&root).unwrap();
        let data = d.path().join("data");
        fs::create_dir(&data).unwrap();
        let lib = || Library::open(&root).unwrap();
        for bad in [
            data.join(".settings.json"),
            data.join("settings.bin"),
            root.join("settings.json"),
            d.path().join("missing/settings.json"),
        ] {
            assert!(
                lib().with_own(std::slice::from_ref(&bad)).is_err(),
                "{}",
                bad.display()
            );
        }
        assert!(
            lib()
                .with_own(&[data.join("a.json"), data.join("sub/../a.json")])
                .is_err()
        );
        // (a library without own files: the name is the root's, as ever)
        fs::write(root.join("settings.json"), "{}").unwrap();
        assert_eq!(
            lib().resolve("settings.json").unwrap(),
            crate::paths::real(&root).unwrap().join("settings.json")
        );
        assert!(!lib().is_own("settings.json"));
        // a file opened alone shows nothing else
        let lone = Library::open_lone(root.join("settings.json")).unwrap();
        assert!(lone.with_own(&[data.join("settings.json")]).is_err());
    }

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
        let root = crate::paths::real(&dir).unwrap();
        crate::test_system::access(&dir, crate::test_system::Access::Unlisted);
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
        crate::test_system::access(&dir, crate::test_system::Access::Mine);
        assert!(!root.join("sub").exists());
        // removed: not listed, not found; back: there again
        fs::remove_file(root.join("a b.md")).unwrap();
        assert!(v.list().unwrap().files.is_empty());
        assert!(!v.has("a b.md"));
        assert!(matches!(v.resolve("a b.md"), Err(PathError::NotFound)));
        // a link put in its place is not followed, even to its folder
        {
            crate::test_system::symlink(root.join("other.md"), root.join("a b.md"));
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

    /// The listing's paths and the folders it shows.
    fn listed(lib: &Library) -> (Vec<String>, Vec<String>) {
        let l = lib.list().unwrap();
        (l.files.into_iter().map(|f| f.path).collect(), l.folders)
    }

    /// Rule 7 in the listing, checked once a folder (DESIGN, rule 7,
    /// "Listed"): the hostile cases. Each file
    /// listed is inside, whatever links are in the way; the size and time
    /// listed are the file's own, not a link's.
    #[test]
    fn a_listing_never_follows_a_link_out() {
        use crate::test_system::symlink;
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("out");
        fs::create_dir_all(out.join("deep")).unwrap();
        fs::write(out.join("secret.md"), "secret").unwrap();
        fs::write(out.join("deep/deeper.md"), "deeper").unwrap();
        let root = d.path().join("lib");
        fs::create_dir_all(root.join("sub/inner")).unwrap();
        fs::create_dir(root.join(".hidden")).unwrap();
        fs::write(root.join("a.md"), "a").unwrap();
        fs::write(root.join("sub/b.md"), "bbbbbb").unwrap();
        fs::write(root.join("sub/inner/c.md"), "c").unwrap();
        fs::write(root.join(".hidden/h.md"), "h").unwrap();
        // a link to a file outside, to a folder outside, inside to inside
        // (a file, a folder, relative), a link to a link (inside, then
        // out), into a hidden folder, and a dangling one
        symlink(out.join("secret.md"), root.join("out.md"));
        symlink(&out, root.join("outdir"));
        symlink(root.join("sub/b.md"), root.join("in.md"));
        symlink(root.join("sub"), root.join("insub"));
        symlink("../a.md", root.join("sub/rel.md"));
        symlink(root.join("in.md"), root.join("chain.md"));
        symlink(root.join("out.md"), root.join("chain-out.md"));
        symlink(root.join(".hidden/h.md"), root.join("to-hidden.md"));
        symlink(root.join("none.md"), root.join("dangling.md"));
        let lib = Library::open(&root).unwrap();
        let (files, folders) = listed(&lib);
        assert_eq!(
            files,
            [
                "a.md",
                "chain.md",
                "in.md",
                "sub/b.md",
                "sub/inner/c.md",
                "sub/rel.md"
            ]
        );
        // (a link to a folder, inside or out, is not walked)
        assert_eq!(folders, ["sub", "sub/inner"]);
        // a link's entry has its target's size, not the link's
        let l = lib.list().unwrap();
        let size = |p: &str| l.files.iter().find(|f| f.path == p).unwrap().size;
        assert_eq!(
            (size("in.md"), size("chain.md"), size("sub/b.md")),
            (6, 6, 6)
        );
        assert!(lib.list_under("outdir").files.is_empty());
        assert_eq!(lib.list_under("sub").files.len(), 3);

        // a folder replaced by a link out between two listings: neither it
        // nor anything under it, by the listing or by list_under
        fs::rename(root.join("sub"), d.path().join("sub-moved")).unwrap();
        symlink(&out, root.join("sub"));
        let (files, folders) = listed(&lib);
        assert_eq!(files, ["a.md"]);
        assert!(folders.is_empty());
        assert!(lib.list_under("sub").files.is_empty());
        assert!(lib.list_under("sub/secret.md").files.is_empty());
        // a file replaced by a link out: not listed
        fs::remove_file(root.join("a.md")).unwrap();
        symlink(out.join("secret.md"), root.join("a.md"));
        assert!(listed(&lib).0.is_empty());

        // a folder walked by a path that is no longer its real one (as when
        // it is swapped for a link after its parent was read, before it is
        // opened): nothing of it, not even its name
        let mut l = Listing::default();
        let mut found = Vec::new();
        let swapped = lib.root().join("sub");
        assert!(
            !lib.walk(&swapped, "sub/", false, &mut l, &mut found)
                .unwrap()
        );
        assert!(found.is_empty() && l.folders.is_empty());

        // the library's own folder replaced by a link: an error, nothing
        // listed (before, the folders of where it led were)
        fs::rename(&root, d.path().join("lib-moved")).unwrap();
        symlink(&out, &root);
        assert!(lib.list().is_err());
        assert!(lib.list_under("deep").files.is_empty());
    }

    /// A made-up library: `width` folders a level, `depth` levels, three
    /// notes and a file of code in each folder, an empty folder, a hidden
    /// one and a folder of dependencies.
    fn tree(width: usize, depth: usize) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let mut level = vec![d.path().to_path_buf()];
        for _ in 0..depth {
            let mut next = Vec::new();
            for dir in &level {
                for i in 0..width {
                    let sub = dir.join(format!("f{i}"));
                    fs::create_dir(&sub).unwrap();
                    for n in 0..3 {
                        fs::write(sub.join(format!("n{n}.md")), "x").unwrap();
                    }
                    fs::write(sub.join("c.py"), "x").unwrap();
                    next.push(sub);
                }
            }
            level = next;
        }
        fs::write(d.path().join("top.md"), "x").unwrap();
        fs::create_dir(d.path().join("empty")).unwrap();
        fs::create_dir_all(d.path().join(".hidden/in")).unwrap();
        fs::write(d.path().join(".hidden/in/h.md"), "x").unwrap();
        fs::create_dir_all(d.path().join("node_modules/p")).unwrap();
        fs::write(d.path().join("node_modules/p/a.js"), "x").unwrap();
        fs::write(d.path().join("node_modules/p/R.md"), "x").unwrap();
        d
    }

    /// The listing one folder after another, as `list` was before it read
    /// folders at once: the walk from the root, sorted.
    fn walked(lib: &Library) -> Listing {
        let mut l = Listing::default();
        let mut found = Vec::new();
        assert!(lib.walk(lib.root(), "", false, &mut l, &mut found).unwrap());
        l.files = lib.entries(found);
        l.files.sort_by(|a, b| a.path.cmp(&b.path));
        l.folders.sort();
        l
    }

    /// The listing in parts: whatever the
    /// count of threads, the whole is the walk's, and the parts together
    /// are the whole, each file and folder once; each folder's part comes
    /// after its parent's; one thread reads breadth first exactly (the
    /// depth of the parts' folders never falls).
    #[test]
    fn a_listing_in_parts_is_the_whole_breadth_first() {
        let d = tree(3, 3);
        let lib = Library::open(d.path()).unwrap();
        let reference = walked(&lib);
        assert_eq!(reference.files.len(), 1 + 39 * 4 + 1);
        assert!(reference.folders.contains(&"empty".to_string()));
        assert!(
            reference
                .files
                .iter()
                .any(|f| f.path == "node_modules/p/R.md")
        );
        assert!(!reference.files.iter().any(|f| f.path.ends_with(".js")));
        assert_eq!(lib.list().unwrap(), reference);
        for threads in [0, 1, 2, 8, 64] {
            let mut parts = Vec::new();
            let whole = lib.list_in_parts(threads, &mut |p| parts.push(p)).unwrap();
            assert_eq!(whole, reference, "{threads} threads");
            // the parts together: the whole, each once
            let mut files: Vec<String> = parts
                .iter()
                .flat_map(|p| p.files.iter().map(|f| f.path.clone()))
                .collect();
            let mut folders: Vec<String> = parts.iter().flat_map(|p| p.folders.clone()).collect();
            files.sort();
            folders.sort();
            assert_eq!(
                files,
                reference
                    .files
                    .iter()
                    .map(|f| f.path.clone())
                    .collect::<Vec<_>>()
            );
            assert_eq!(folders, reference.folders);
            // the root's first, with no folder; one folder a part after it;
            // a folder's after its parent's; each file in its folder's part
            assert!(parts[0].folders.is_empty());
            assert!(parts[0].files.iter().all(|f| !f.path.contains('/')));
            let mut seen = std::collections::HashSet::from([String::new()]);
            for p in &parts[1..] {
                assert_eq!(p.folders.len(), 1);
                let folder = &p.folders[0];
                let parent = folder.rsplit_once('/').map_or("", |(a, _)| a);
                assert!(seen.contains(parent), "{folder} before {parent}");
                assert!(
                    p.files
                        .iter()
                        .all(|f| f.path.rsplit_once('/').unwrap().0 == folder)
                );
                seen.insert(folder.clone());
            }
            if threads <= 1 {
                let depths: Vec<usize> = parts[1..]
                    .iter()
                    .map(|p| p.folders[0].matches('/').count())
                    .collect();
                assert!(depths.is_sorted(), "{depths:?}");
            }
        }
    }

    /// The hostile cases of `a_listing_never_follows_a_link_out` by parts,
    /// eight threads: no part has anything from outside, and the library's
    /// own folder replaced by a link is an error with no part.
    #[test]
    fn a_listing_in_parts_never_follows_a_link_out() {
        use crate::test_system::symlink;
        let d = tempfile::tempdir().unwrap();
        let out = d.path().join("out");
        fs::create_dir_all(out.join("deep")).unwrap();
        fs::write(out.join("secret.md"), "s").unwrap();
        fs::write(out.join("deep/deeper.md"), "s").unwrap();
        let root = d.path().join("lib");
        fs::create_dir_all(root.join("sub/inner")).unwrap();
        fs::write(root.join("a.md"), "a").unwrap();
        fs::write(root.join("sub/inner/c.md"), "c").unwrap();
        symlink(out.join("secret.md"), root.join("out.md"));
        symlink(&out, root.join("outdir"));
        symlink(&out, root.join("sub/inner/outdir"));
        symlink(root.join("a.md"), root.join("sub/in.md"));
        let lib = Library::open(&root).unwrap();
        let mut parts = Vec::new();
        let whole = lib.list_in_parts(8, &mut |p| parts.push(p)).unwrap();
        let paths: Vec<String> = whole.files.iter().map(|f| f.path.clone()).collect();
        assert_eq!(paths, ["a.md", "sub/in.md", "sub/inner/c.md"]);
        assert_eq!(whole.folders, ["sub", "sub/inner"]);
        for p in &parts {
            for f in &p.files {
                assert!(paths.contains(&f.path), "{}", f.path);
            }
            for f in &p.folders {
                assert!(whole.folders.contains(f), "{f}");
            }
        }
        // the folder of a part swapped for a link out: nothing of it
        fs::rename(root.join("sub"), d.path().join("sub-moved")).unwrap();
        symlink(&out, root.join("sub"));
        let mut parts = Vec::new();
        let whole = lib.list_in_parts(8, &mut |p| parts.push(p)).unwrap();
        assert_eq!(whole.files.len(), 1);
        assert!(whole.folders.is_empty());
        assert_eq!(parts.len(), 1);
        // the library's own folder: an error, no part
        fs::rename(&root, d.path().join("lib-moved")).unwrap();
        symlink(&out, &root);
        let mut parts = Vec::new();
        assert!(lib.list_in_parts(8, &mut |p| parts.push(p)).is_err());
        assert!(parts.is_empty());
    }

    /// The person's own files in a listing walked once a folder: listed
    /// by their names, from outside; a file of the root by an own name is
    /// not; an own file replaced by a link is not
    /// (`the_persons_own_file_replaced_by_a_link_or_its_folder_moved`).
    #[test]
    fn the_persons_own_files_in_a_listing() {
        let (_d, lib, data) = with_own();
        fs::write(lib.root().join("settings.json"), "the root's").unwrap();
        let l = lib.list().unwrap();
        let names: Vec<&str> = l.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(names, ["Untitled.md", "settings.json"]);
        // (the person's, by its size: 3 bytes, not the root's 10)
        assert_eq!(l.files[1].size, 3);
        assert_eq!(
            lib.resolve("settings.json").unwrap(),
            data.join("settings.json")
        );
    }
}

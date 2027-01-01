//! Panda's manual inside the program (DESIGN, "The manual"): the site in
//! `manual/`, its notes, its `parasite.toml` and its examples, put into the
//! program when it is built, so the manual is always this program's own
//! version, offline. It is had in two ways: to read, laid out in a folder
//! of the application's own ([`lay_out`], each time Help > Panda Help is
//! chosen) and served read only (`shell::start_manual`); and to try Panda
//! on, a copy that is the person's ([`copy_to_try`]).

use std::fs;
use std::io;
use std::path::Path;

/// The manual's first page.
pub const FIRST: &str = "index.md";
/// The page a copy to try opens on.
pub const TOUR: &str = "tour.md";

macro_rules! files {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../../manual/", $name)))),*]
    };
}

/// The site's files, by their paths in `manual/`: every one there but what
/// builds it (a test checks).
pub const FILES: &[(&str, &[u8])] = files![
    "index.md",
    "tour.md",
    "words.md",
    "keys.md",
    "formatting.md",
    "from-vs-code.md",
    "including.md",
    "from-markdown-editors.md",
    "from-mac.md",
    "windows-and-linux.md",
    "plugins.md",
    "references.md",
    "settings.md",
    "panda-command.md",
    "parasite.toml",
    "examples/bamboo.svg",
    "examples/rainfall.csv",
    "examples/rainfall.ipynb",
    "examples/week.taskpaper",
    "pictures/panda.png",
    "pictures/phone.png",
    "pictures/site.png",
    "pictures/table.png",
];

/// Lays the manual out in `folder` (made if it is not there): each file
/// written again when it is not what the program carries, and anything
/// else in the folder removed (a page of an older version, a file another
/// program put there, a `.panda`), so that the folder holds the manual and
/// only it. Writes nothing when it holds it already. A symbolic link in the
/// folder is removed as a link, never followed.
pub fn lay_out(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    if fs::symlink_metadata(folder)?.file_type().is_symlink() {
        return Err(io::Error::other(format!(
            "{} is a symbolic link: the manual is not laid out through it",
            folder.display()
        )));
    }
    tidy(folder, "")?;
    write(folder)
}

/// Removes what is not the manual's from its folder `within` (`""`, or a
/// path ending in `/`).
fn tidy(folder: &Path, within: &str) -> io::Result<()> {
    for entry in fs::read_dir(folder.join(within))? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let name = entry.file_name();
        let path = name.to_str().map(|n| format!("{within}{n}"));
        if let Some(path) = &path {
            let inside = format!("{path}/");
            if kind.is_file() && FILES.iter().any(|(f, _)| f == path) {
                continue;
            }
            if kind.is_dir() && FILES.iter().any(|(f, _)| f.starts_with(&inside)) {
                tidy(folder, &inside)?;
                continue;
            }
        }
        if kind.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// Writes each file of the manual that is not in `folder` as it should be.
fn write(folder: &Path) -> io::Result<()> {
    for (name, bytes) in FILES {
        let file = folder.join(name);
        if fs::read(&file).is_ok_and(|b| b == *bytes) {
            continue;
        }
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }
        panda_core::save::write_atomic(&file, bytes)?;
    }
    Ok(())
}

/// The manual as a library of the person's own, to try Panda on: made in
/// `folder` when nothing is there. A copy made before is left exactly as
/// it is, changes and all; a folder of anything else is refused.
pub fn copy_to_try(folder: &Path) -> io::Result<()> {
    match fs::read_dir(folder) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
        Ok(mut entries) => {
            if folder.join(TOUR).is_file() && folder.join("parasite.toml").is_file() {
                return Ok(());
            }
            if entries.next().is_some() {
                return Err(io::Error::other(format!(
                    "{} holds something else: name a new folder for the copy",
                    folder.display()
                )));
            }
        }
    }
    write(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The files under `f`, by their paths in it, in order.
    fn names(f: &Path) -> Vec<String> {
        fn walk(top: &Path, at: &Path, out: &mut Vec<String>) {
            for e in fs::read_dir(at).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(top, &p, out);
                } else {
                    out.push(
                        p.strip_prefix(top)
                            .unwrap()
                            .to_str()
                            .unwrap()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        let mut n = vec![];
        walk(f, f, &mut n);
        n.sort();
        n
    }

    fn carried() -> Vec<String> {
        let mut n: Vec<String> = FILES.iter().map(|(n, _)| n.to_string()).collect();
        n.sort();
        n
    }

    /// The list is `manual/`'s files, every one but what builds the site.
    #[test]
    fn the_files_of_manual() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../manual");
        let builds = |n: &String| {
            ["output", ".pixi", ".parasite", ".panda", ".git"]
                .iter()
                .any(|d| n.starts_with(d))
                || n.starts_with("pixi.")
        };
        let on_disk: Vec<String> = names(&dir).into_iter().filter(|n| !builds(n)).collect();
        assert_eq!(carried(), on_disk, "manual/'s files and manual::FILES");
        for first in [FIRST, TOUR] {
            assert!(FILES.iter().any(|(n, _)| *n == first));
        }
    }

    /// Laid out in a new folder; a note altered, one removed, files and
    /// folders added, a `.panda` made: all put back as the program has
    /// them; a folder that holds them already is not written.
    #[test]
    fn laid_out_again() {
        let top = tempfile::tempdir().unwrap();
        let folder = top.path().join("Panda Manual");
        lay_out(&folder).unwrap();
        assert_eq!(names(&folder), carried());
        fs::write(folder.join(FIRST), "changed").unwrap();
        fs::remove_file(folder.join("words.md")).unwrap();
        fs::write(folder.join("old.md"), "a page of before").unwrap();
        fs::write(folder.join("examples/old.csv"), "1").unwrap();
        fs::create_dir_all(folder.join(".panda/trash")).unwrap();
        fs::create_dir(folder.join("sub")).unwrap();
        fs::write(folder.join("sub/x.md"), "x").unwrap();
        // (a link out of it: removed as a link, what it names untouched)
        let outside = top.path().join("outside.md");
        fs::write(&outside, "kept").unwrap();
        crate::test_system::symlink(&outside, folder.join("link.md"));
        lay_out(&folder).unwrap();
        assert_eq!(names(&folder), carried());
        for (name, bytes) in FILES {
            assert_eq!(fs::read(folder.join(name)).unwrap(), *bytes);
        }
        assert!(!folder.join("sub").exists() && !folder.join(".panda").exists());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "kept");
        // nothing written when nothing differs (the time stays)
        let time = || {
            fs::metadata(folder.join(FIRST))
                .unwrap()
                .modified()
                .unwrap()
        };
        let before = time();
        std::thread::sleep(std::time::Duration::from_millis(20));
        lay_out(&folder).unwrap();
        assert_eq!(before, time());
    }

    /// A copy to try: made once, in a new folder or an empty one, then the
    /// person's; another folder of files is refused and not written in.
    #[test]
    fn a_copy_to_try() {
        let top = tempfile::tempdir().unwrap();
        let folder = top.path().join("try");
        copy_to_try(&folder).unwrap();
        assert_eq!(names(&folder), carried());
        fs::write(folder.join(TOUR), "mine now").unwrap();
        fs::remove_file(folder.join("words.md")).unwrap();
        copy_to_try(&folder).unwrap();
        assert_eq!(fs::read_to_string(folder.join(TOUR)).unwrap(), "mine now");
        assert!(!folder.join("words.md").exists());
        let empty = top.path().join("empty");
        fs::create_dir(&empty).unwrap();
        copy_to_try(&empty).unwrap();
        assert_eq!(names(&empty), carried());
        let other = top.path().join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("a.md"), "a").unwrap();
        assert!(copy_to_try(&other).is_err());
        assert_eq!(names(&other), ["a.md"]);
    }
}

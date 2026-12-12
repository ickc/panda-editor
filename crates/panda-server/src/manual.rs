//! Panda's manual inside the program (DESIGN, "The manual"):
//! the notes of `manual/` are put into the
//! program when it is built (`include_str!`), never Quarto's own files,
//! so the manual is always this program's own version, offline. The macOS
//! application lays them out in a folder of its own (never a library of
//! the person's) with [`lay_out`] each time Help > Panda Help is chosen,
//! and serves that folder read only (`shell::start_manual`).

use std::fs;
use std::io;
use std::path::Path;

/// The manual's first page.
pub const FIRST: &str = "index.md";

/// The notes, by their names in `manual/`: every `.md` there (a test
/// checks that the list is that folder's notes and nothing else).
pub const NOTES: &[(&str, &str)] = &[
    ("index.md", include_str!("../../../manual/index.md")),
    ("words.md", include_str!("../../../manual/words.md")),
    ("keys.md", include_str!("../../../manual/keys.md")),
    (
        "formatting.md",
        include_str!("../../../manual/formatting.md"),
    ),
    (
        "from-vs-code.md",
        include_str!("../../../manual/from-vs-code.md"),
    ),
    (
        "from-markdown-editors.md",
        include_str!("../../../manual/from-markdown-editors.md"),
    ),
    ("from-mac.md", include_str!("../../../manual/from-mac.md")),
    ("settings.md", include_str!("../../../manual/settings.md")),
];

/// Lays the manual out in `folder` (made if it is not there): each note
/// written again when it is not what the program carries, and anything
/// else in the folder removed (a page of an older version, a file another
/// program put there, a `.panda`), so that the folder holds the notes and
/// only them. Writes nothing when it holds them already. A symbolic link
/// in the folder is removed as a link, never followed.
pub fn lay_out(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    if fs::symlink_metadata(folder)?.file_type().is_symlink() {
        return Err(io::Error::other(format!(
            "{} is a symbolic link: the manual is not laid out through it",
            folder.display()
        )));
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let kind = entry.file_type()?;
        let ours = name
            .to_str()
            .is_some_and(|n| NOTES.iter().any(|(note, _)| *note == n));
        if ours && kind.is_file() {
            continue;
        }
        if kind.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    for (name, text) in NOTES {
        let file = folder.join(name);
        if fs::read(&file).is_ok_and(|b| b == text.as_bytes()) {
            continue;
        }
        panda_core::save::write_atomic(&file, text.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list is `manual/`'s notes, every one and only them (Quarto's
    /// files are not carried), each as it is there.
    #[test]
    fn the_notes_of_manual() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../manual");
        let mut on_disk: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.ends_with(".md"))
            .collect();
        on_disk.sort();
        let mut carried: Vec<String> = NOTES.iter().map(|(n, _)| n.to_string()).collect();
        carried.sort();
        assert_eq!(carried, on_disk, "manual/'s notes and manual::NOTES");
        for (name, text) in NOTES {
            assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), *text);
        }
        assert!(NOTES.iter().any(|(n, _)| *n == FIRST));
    }

    /// Laid out in a new folder; a note altered, one removed, a file and a
    /// folder added, a `.panda` made: all put back as the program has
    /// them; a folder that holds them already is not written.
    #[test]
    fn laid_out_again() {
        let top = tempfile::tempdir().unwrap();
        let folder = top.path().join("Panda Manual");
        lay_out(&folder).unwrap();
        let names = |f: &Path| {
            let mut n: Vec<String> = fs::read_dir(f)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect();
            n.sort();
            n
        };
        let mut want: Vec<String> = NOTES.iter().map(|(n, _)| n.to_string()).collect();
        want.sort();
        assert_eq!(names(&folder), want);
        fs::write(folder.join(FIRST), "changed").unwrap();
        fs::remove_file(folder.join("words.md")).unwrap();
        fs::write(folder.join("old.md"), "a page of before").unwrap();
        fs::create_dir_all(folder.join(".panda/trash")).unwrap();
        fs::create_dir(folder.join("sub")).unwrap();
        fs::write(folder.join("sub/x.md"), "x").unwrap();
        // (a link out of it: removed as a link, what it names untouched)
        #[cfg(unix)]
        let outside = top.path().join("outside.md");
        fs::write(&outside, "kept").unwrap();
        std::os::unix::fs::symlink(&outside, folder.join("link.md")).unwrap();
        lay_out(&folder).unwrap();
        assert_eq!(names(&folder), want);
        for (name, text) in NOTES {
            assert_eq!(fs::read_to_string(folder.join(name)).unwrap(), *text);
        }
        assert_eq!(fs::read_to_string(&outside).unwrap(), "kept");
        // nothing written when nothing differs (the time stays)
        let before = fs::metadata(folder.join(FIRST))
            .unwrap()
            .modified()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        lay_out(&folder).unwrap();
        let after = fs::metadata(folder.join(FIRST))
            .unwrap()
            .modified()
            .unwrap();
        assert_eq!(before, after);
    }
}

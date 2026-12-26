//! The rules for a name Panda gives a new note or folder (DESIGN.md, "The
//! rules for names"). A library may be synced to other systems (iCloud
//! Drive, Dropbox, Syncthing, a Windows machine), so a name must work on
//! all of them: what one system allows and another refuses, or reads as
//! the same name as another, is refused here, with a sentence that says
//! why. Only the names Panda makes are checked: an existing file keeps its
//! name until the person renames it.

use unicode_normalization::UnicodeNormalization;

/// The longest name, in bytes of UTF-8: what Linux, macOS and most file
/// systems allow (Windows counts 255 UTF-16 units, which is never fewer).
pub const MAX_BYTES: usize = 255;

/// Characters Windows refuses in a name (with `/`, `\` and the control
/// characters, refused for every system).
const WINDOWS_FORBIDS: &[char] = &['<', '>', ':', '"', '|', '?', '*'];

/// Names Windows reserves for devices, with or without an extension
/// (`nul.md` is the device too), in any case.
const WINDOWS_RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM0", "COM1", "COM2", "COM3", "COM4",
    "COM5", "COM6", "COM7", "COM8", "COM9", "COM¹", "COM²", "COM³", "LPT0", "LPT1", "LPT2", "LPT3",
    "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "LPT¹", "LPT²", "LPT³",
];

/// Whether `name` may be given to a new note or folder; if not, why (a
/// sentence for the person).
pub fn check(name: &str) -> Result<(), String> {
    let why = if name.is_empty() {
        "a name cannot be empty".to_string()
    } else if name == "." || name == ".." {
        format!("{name:?} is not a name: it means a folder itself")
    } else if name.starts_with('.') {
        format!("{name:?} begins with a full stop, which hides it: Panda would not list it")
    } else if let Some(c) = name.chars().find(|c| c.is_control()) {
        format!("{name:?} holds a control character ({:?})", c)
    } else if name.contains('/') || name.contains('\\') {
        format!("{name:?} holds a slash: a name cannot hold / or \\")
    } else if let Some(c) = name.chars().find(|c| WINDOWS_FORBIDS.contains(c)) {
        format!("{name:?} holds {c}, which Windows refuses in a name (< > : \" | ? *)")
    } else if name.ends_with(' ') || name.ends_with('.') {
        format!("{name:?} ends with a space or a full stop, which Windows drops from a name")
    } else if reserved(name) {
        format!("{name:?} is a name Windows keeps for a device (CON, NUL, COM1...)")
    } else if name.len() > MAX_BYTES {
        format!(
            "the name is {} bytes long: a name may have at most {MAX_BYTES} bytes",
            name.len()
        )
    } else {
        return Ok(());
    };
    Err(why)
}

/// Whether the rules refuse `c` anywhere in a name: a control character,
/// a slash, or one Windows refuses.
pub fn refused_char(c: char) -> bool {
    c.is_control() || c == '/' || c == '\\' || WINDOWS_FORBIDS.contains(&c)
}

/// Whether `name` is one Windows reserves: the part before the first full
/// stop, without the spaces after it, is a device's name.
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ');
    WINDOWS_RESERVED
        .iter()
        .any(|r| r.to_lowercase() == stem.to_lowercase())
}

/// Whether Windows takes `name`, one part of a path, for the entry of that
/// name in its folder and nothing else: no character it refuses or reads
/// as something else (`\`, a stream's `:`), no device, no full stop or
/// space at the end, which it drops.
pub fn plain_on_windows(name: &str) -> bool {
    let refused = |c: char| c < ' ' || c == '/' || c == '\\' || WINDOWS_FORBIDS.contains(&c);
    !name.contains(refused) && !name.ends_with(['.', ' ']) && !reserved(name)
}

/// What a name is on a file system that ignores case or Unicode
/// normalization (macOS's and Windows' by default): two names with the
/// same key are one name there, so a folder may hold only one of them.
pub fn key(name: &str) -> String {
    name.nfd()
        .collect::<String>()
        .to_lowercase()
        .nfc()
        .collect()
}

/// A new file's name: `name` with `.md` added (a note) when it has no
/// extension that says a kind (`.md`, `.py`: `kind::has_known_extension`).
/// A name the list of text files has whole (`Makefile`, `TODO`) gets it
/// too: typed for a note, it is a note.
pub fn note(name: &str) -> String {
    // (an empty name stays empty, and is refused as one)
    if name.is_empty() || crate::kind::has_known_extension(name) {
        name.to_string()
    } else {
        format!("{name}.md")
    }
}

/// The names a copy of the file `name` is given, the first free one taken,
/// as VS Code and the Finder count them: `a copy.md`, `a copy 2.md`…, and of
/// `a copy.md` itself `a copy 2.md` on. `end` follows the extension (`.txt`
/// for a file of text that only its whole name says is one). A name too
/// long for [`MAX_BYTES`] is cut before ` copy`, by whole characters.
pub fn copies<'a>(name: &'a str, end: &'a str) -> impl Iterator<Item = String> + 'a {
    let (stem, extension) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    // `a copy` and `a copy 3` count on
    let counted = |stem: &'a str| {
        let (rest, n) = stem.rsplit_once(' ')?;
        let n: u32 = n.parse().ok().filter(|n| (1..1_000_000).contains(n))?;
        Some((rest.strip_suffix(" copy")?, n + 1))
    };
    let (base, first) = counted(stem)
        .or_else(|| Some((stem.strip_suffix(" copy")?, 2)))
        .filter(|(base, _)| !base.is_empty())
        .unwrap_or((stem, 1));
    (first..).map(move |n| {
        let number = match n {
            1 => String::new(),
            n => format!(" {n}"),
        };
        let tail = format!(" copy{number}{extension}{end}");
        let mut cut = base.len().min(MAX_BYTES.saturating_sub(tail.len()));
        while !base.is_char_boundary(cut) {
            cut -= 1;
        }
        format!("{}{tail}", &base[..cut])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copys_names_count_on_and_fit() {
        let first_two = |name: &str| copies(name, "").take(2).collect::<Vec<_>>();
        assert_eq!(first_two("a.md"), ["a copy.md", "a copy 2.md"]);
        assert_eq!(first_two("a copy.md"), ["a copy 2.md", "a copy 3.md"]);
        assert_eq!(first_two("a copy 7.md"), ["a copy 8.md", "a copy 9.md"]);
        assert_eq!(first_two("a.tar.md")[0], "a.tar copy.md");
        assert_eq!(first_two("Makefile")[0], "Makefile copy");
        assert_eq!(
            copies("Makefile", ".txt").next().unwrap(),
            "Makefile copy.txt"
        );
        // not a copy's name: nothing before " copy", or no number of one
        assert_eq!(first_two("copy.md")[0], "copy copy.md");
        assert_eq!(first_two("a copy 0.md")[0], "a copy 0 copy.md");
        assert_eq!(first_two("chapter 2.md")[0], "chapter 2 copy.md");
        // at the limit: cut before " copy", never inside a character
        for name in [
            format!("{}.md", "a".repeat(MAX_BYTES - 3)),
            format!("{}.md", "é".repeat((MAX_BYTES - 3) / 2)),
            format!("{}.md", "日".repeat((MAX_BYTES - 3) / 3)),
        ] {
            for copy in copies(&name, "").take(12) {
                assert!(copy.len() <= MAX_BYTES, "{} {copy}", copy.len());
                assert!(copy.len() > MAX_BYTES - 3, "{} {copy}", copy.len());
                assert_eq!(check(&copy), Ok(()), "{copy}");
                assert!(copy.contains(" copy") && copy.ends_with(".md"), "{copy}");
            }
        }
    }

    #[test]
    fn good_names() {
        for name in [
            "a.md",
            "Notes",
            "Lemon tart.md",
            "café.md",
            "日本語のノート.md",
            "😀",
            "a.b.c",
            "x-y_z (2)",
            "CONTENTS.md",
            "nullable.md",
            "COM10",
            "con-tact.md",
            "a#b%c&d.md",
            "x .md",
            &"a".repeat(MAX_BYTES),
            &"é".repeat(MAX_BYTES / 2),
        ] {
            assert_eq!(check(name), Ok(()), "{name:?}");
        }
    }

    #[test]
    fn names_windows_takes_for_something_else() {
        for name in ["a.md", ".panda", "..a", "console", "é ü.png", "a%3Ab"] {
            assert!(plain_on_windows(name), "{name}");
        }
        for name in [
            "a\\b",
            "a:b",
            "C:",
            "a.md::$DATA",
            "con",
            "NUL.md",
            "aux .md",
            "lpt¹",
            "a.",
            "a ",
            "a?b",
            "a\nb",
        ] {
            assert!(!plain_on_windows(name), "{name:?}");
        }
    }

    #[test]
    fn bad_names() {
        for (name, why) in [
            ("", "empty"),
            (".", "means a folder"),
            ("..", "means a folder"),
            (".hidden.md", "hides it"),
            (".panda", "hides it"),
            ("a\nb.md", "control character"),
            ("a\tb.md", "control character"),
            ("a\u{7f}.md", "control character"),
            ("a\u{85}.md", "control character"),
            ("a/b", "slash"),
            ("a\\b", "slash"),
            ("a<b", "Windows refuses"),
            ("a>b", "Windows refuses"),
            ("a:b.md", "Windows refuses"),
            ("say \"hi\".md", "Windows refuses"),
            ("a|b", "Windows refuses"),
            ("what?.md", "Windows refuses"),
            ("a*.md", "Windows refuses"),
            ("ends with a space ", "ends with a space"),
            ("ends with a stop.", "ends with a space or a full stop"),
            ("CON", "device"),
            ("con.md", "device"),
            ("Nul.txt.md", "device"),
            ("aux .md", "device"),
            ("COM1.md", "device"),
            ("lpt9", "device"),
            ("COM¹.md", "device"),
            ("conin$.md", "device"),
            (&"a".repeat(MAX_BYTES + 1), "at most 255 bytes"),
            // 128 two-byte letters: 256 bytes
            (&"é".repeat(128), "at most 255 bytes"),
        ] {
            let e = check(name).expect_err(name);
            assert!(e.contains(why), "{name:?}: {e}");
        }
    }

    #[test]
    fn keys_ignore_case_and_normalization() {
        assert_eq!(key("Notes.md"), key("notes.MD"));
        // é composed (NFC) and decomposed (NFD, as macOS's HFS+ wrote it)
        assert_eq!(key("caf\u{e9}.md"), key("cafe\u{301}.md"));
        assert_eq!(key("CAF\u{c9}.md"), key("cafe\u{301}.md"));
        assert_ne!(key("a.md"), key("b.md"));
        assert_ne!(key("a.md"), key("a.markdown"));
    }

    #[test]
    fn notes_get_md() {
        assert_eq!(note("idea"), "idea.md");
        assert_eq!(note("idea.md"), "idea.md");
        assert_eq!(note("Idea.MD"), "Idea.MD");
        assert_eq!(note("idea.markdown"), "idea.markdown");
        assert_eq!(note("v1.2"), "v1.2.md");
        assert_eq!(note(""), "");
        // a name that says another kind is that kind's
        assert_eq!(note("plan.qmd"), "plan.qmd");
        assert_eq!(note("script.py"), "script.py");
        assert_eq!(note("data.CSV"), "data.CSV");
        assert_eq!(note("TODO"), "TODO.md");
        assert_eq!(note("photo.png"), "photo.png.md");
    }
}

//! A document's kind (DESIGN, "Beyond Markdown: kinds of document" and
//! "Kinds, and files of text"): decided by its file's name alone, here and
//! nowhere else. The core says it in `list` (each file) and in `open`'s
//! answer. A kind decides what is listed and how the text is shown, never
//! how it is kept: every integrity rule holds alike for every kind.
//!
//! A new kind is one more variant here and its names in [`kind_of`]; the
//! newest is `csv` (DESIGN, "CSV files in the table editor").

use std::collections::HashSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// pandoc's Markdown: styled by pandadown's spans, a preview, links,
    /// images, tables.
    #[default]
    Markdown,
    /// Code and plain text: the text alone, coloured by the page when it
    /// knows the language; no preview.
    Text,
    /// A TaskPaper outline (DESIGN, "TaskPaper"): styled by pandadown's
    /// `taskpaper` spans, the outline as its preview, an outliner's keys.
    #[serde(rename = "taskpaper")]
    TaskPaper,
    /// A Jupyter notebook (`.ipynb`; DESIGN, "Notebooks in the editor"):
    /// its text is Jupytext's Markdown, made from the file and put back
    /// into it at each save; styled and rendered cell by cell, its
    /// outputs shown, never run.
    Notebook,
    /// A CSV or TSV file (`.csv`, `.tsv`; DESIGN, "CSV files in the table
    /// editor"): its text, edited in the table editor's grid through the
    /// `table` request (`csv.rs`), or as plain text.
    Csv,
}

impl Kind {
    /// Its name in the protocol.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Markdown => "markdown",
            Kind::Text => "text",
            Kind::TaskPaper => "taskpaper",
            Kind::Notebook => "notebook",
            Kind::Csv => "csv",
        }
    }
}

/// Markdown's extensions (without the dot, in lower case): pandoc's
/// Markdown, Quarto's (`.qmd`) and R Markdown (`.Rmd`) alike.
pub const MARKDOWN_EXTENSIONS: &[&str] = &["md", "markdown", "qmd", "rmd"];

/// TaskPaper's extension.
pub const TASKPAPER_EXTENSIONS: &[&str] = &["taskpaper"];

/// A Jupyter notebook's extension. (A Markdown file with Jupytext's
/// header is a note: its kind is its name's.)
pub const NOTEBOOK_EXTENSIONS: &[&str] = &["ipynb"];

/// Comma- and tab-separated values.
pub const CSV_EXTENSIONS: &[&str] = &["csv", "tsv"];

/// Folders of what a build makes or a package manager fetches: under a
/// folder of one of these names, files of text are not listed (Markdown
/// files are). DESIGN, "Kinds, and files of text".
pub const DEPENDENCY_FOLDERS: &[&str] = &[
    "node_modules",
    "bower_components",
    "target",
    "dist",
    "build",
    "_build",
    "out",
    "__pycache__",
    "venv",
    "site-packages",
    "vendor",
    "Pods",
    "DerivedData",
];

/// The files of text (`text-files.txt`): their extensions and their
/// whole names, in lower case.
pub struct TextFiles {
    pub extensions: HashSet<String>,
    pub names: HashSet<String>,
}

/// The list of files of text, read once.
pub fn text_files() -> &'static TextFiles {
    static LIST: OnceLock<TextFiles> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut t = TextFiles {
            extensions: HashSet::new(),
            names: HashSet::new(),
        };
        for line in include_str!("text-files.txt").lines() {
            let line = line.split('#').next().unwrap_or("");
            for word in line.split_whitespace() {
                let word = word.to_ascii_lowercase();
                match word.strip_prefix('.') {
                    Some(ext) => t.extensions.insert(ext.to_string()),
                    None => t.names.insert(word),
                };
            }
        }
        t
    })
}

/// The extension of `name`, in lower case: after its last `.`, which is
/// not its first character (`.bashrc` has none).
fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then(|| ext.to_ascii_lowercase())
}

/// The kind of the file named `name` (its last part, or a whole path), or
/// `None` for a file Panda does not open (an image, a binary, an unknown
/// extension). Hidden names are not looked at here: the list skips them.
pub fn kind_of(name: &str) -> Option<Kind> {
    let name = name.rsplit('/').next().unwrap_or(name);
    match extension(name) {
        Some(ext) if MARKDOWN_EXTENSIONS.contains(&ext.as_str()) => Some(Kind::Markdown),
        Some(ext) if TASKPAPER_EXTENSIONS.contains(&ext.as_str()) => Some(Kind::TaskPaper),
        Some(ext) if NOTEBOOK_EXTENSIONS.contains(&ext.as_str()) => Some(Kind::Notebook),
        Some(ext) if CSV_EXTENSIONS.contains(&ext.as_str()) => Some(Kind::Csv),
        Some(ext) if text_files().extensions.contains(&ext) => Some(Kind::Text),
        _ if text_files().names.contains(&name.to_ascii_lowercase()) => Some(Kind::Text),
        _ => None,
    }
}

/// Whether `name` has an extension that says a kind (`.md`, `.py`), so
/// that a new file of that name is made as it is, not as a note.
pub fn has_known_extension(name: &str) -> bool {
    let name = name.rsplit('/').next().unwrap_or(name);
    extension(name).is_some_and(|ext| {
        MARKDOWN_EXTENSIONS.contains(&ext.as_str())
            || TASKPAPER_EXTENSIONS.contains(&ext.as_str())
            || NOTEBOOK_EXTENSIONS.contains(&ext.as_str())
            || CSV_EXTENSIONS.contains(&ext.as_str())
            || text_files().extensions.contains(&ext)
    })
}

/// What names a kind has, for the page (`hello`'s `kinds`): its
/// extensions and its whole names, in lower case, sorted.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindNames {
    pub kind: Kind,
    pub extensions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<String>,
}

/// Every kind's names, as `hello` sends them.
pub fn all_names() -> Vec<KindNames> {
    let sorted = |set: &HashSet<String>| {
        let mut v: Vec<String> = set.iter().cloned().collect();
        v.sort();
        v
    };
    vec![
        KindNames {
            kind: Kind::Markdown,
            extensions: MARKDOWN_EXTENSIONS
                .iter()
                .map(|e| (*e).to_string())
                .collect(),
            names: vec![],
        },
        KindNames {
            kind: Kind::Text,
            extensions: sorted(&text_files().extensions),
            names: sorted(&text_files().names),
        },
        KindNames {
            kind: Kind::TaskPaper,
            extensions: TASKPAPER_EXTENSIONS
                .iter()
                .map(|e| (*e).to_string())
                .collect(),
            names: vec![],
        },
        KindNames {
            kind: Kind::Notebook,
            extensions: NOTEBOOK_EXTENSIONS
                .iter()
                .map(|e| (*e).to_string())
                .collect(),
            names: vec![],
        },
        KindNames {
            kind: Kind::Csv,
            extensions: CSV_EXTENSIONS.iter().map(|e| (*e).to_string()).collect(),
            names: vec![],
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_name() {
        for name in [
            "a.md",
            "A.MD",
            "x.markdown",
            "r.qmd",
            "r.Rmd",
            "r.rmd",
            "d/e.md",
        ] {
            assert_eq!(kind_of(name), Some(Kind::Markdown), "{name}");
        }
        for name in [
            "a.py",
            "a.PY",
            "lib.rs",
            "x.json",
            "notes.txt",
            "a.toml",
            "paper.tex",
            "refs.bib",
            "Makefile",
            "makefile",
            "Dockerfile",
            "LICENSE",
            "d/Makefile",
            "a.c++",
            "x.R",
            "page.html",
        ] {
            assert_eq!(kind_of(name), Some(Kind::Text), "{name}");
        }
        for name in ["todo.taskpaper", "d/Plans.TaskPaper", "x.TASKPAPER"] {
            assert_eq!(kind_of(name), Some(Kind::TaskPaper), "{name}");
        }
        assert_eq!(Kind::TaskPaper.name(), "taskpaper");
        for name in ["data.csv", "d/Table.TSV", "x.Csv"] {
            assert_eq!(kind_of(name), Some(Kind::Csv), "{name}");
        }
        assert_eq!(serde_json::to_string(&Kind::Csv).unwrap(), r#""csv""#);
        assert!(has_known_extension("data.tsv"));
        for name in ["a.ipynb", "d/Run.IPYNB"] {
            assert_eq!(kind_of(name), Some(Kind::Notebook), "{name}");
        }
        assert_eq!(
            serde_json::to_string(&Kind::Notebook).unwrap(),
            r#""notebook""#
        );
        assert_eq!(
            serde_json::to_string(&Kind::TaskPaper).unwrap(),
            r#""taskpaper""#
        );
        for name in [
            "img.png",
            "a.pdf",
            "x.svg",
            "a.zip",
            "x.ipynb.bak",
            "noext",
            ".md",
            ".py",
            "a.",
            "x.mkd",
            "a.exe",
            "x.o",
            "man.1",
            "Makefile.bak",
        ] {
            assert_eq!(kind_of(name), None, "{name}");
        }
    }

    #[test]
    fn known_extensions() {
        assert!(has_known_extension("a.py"));
        assert!(has_known_extension("a.md"));
        assert!(has_known_extension("x/a.Rmd"));
        assert!(has_known_extension("todo.taskpaper"));
        assert!(has_known_extension("run.ipynb"));
        assert!(!has_known_extension("v1.2"));
        assert!(!has_known_extension("idea"));
        // a name, not an extension: a new note "Makefile" is a note
        assert!(!has_known_extension("Makefile"));
        assert!(!has_known_extension("a.png"));
    }

    #[test]
    fn the_list_is_read() {
        let t = text_files();
        assert!(t.extensions.len() > 200, "{}", t.extensions.len());
        assert!(
            t.extensions
                .iter()
                .all(|e| !e.starts_with('.') && *e == e.to_ascii_lowercase())
        );
        for e in MARKDOWN_EXTENSIONS {
            assert!(!t.extensions.contains(*e), "{e} is Markdown's");
        }
        assert!(!t.extensions.contains("ipynb"));
        assert!(!t.extensions.contains("taskpaper"));
        for e in CSV_EXTENSIONS {
            assert!(!t.extensions.contains(*e), "{e} is CSV's");
        }
    }
}

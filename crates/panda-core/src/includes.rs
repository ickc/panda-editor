//! What a note's preview shows of other files, and its CSV tables (DESIGN,
//! "Included files and CSV tables"): panclude's `include` and csv-table's
//! `csv-table`, each done on a top-level block of the note before it is
//! written, so that a block's HTML depends on no other block.
//!
//! The files are read through the library ([`Library::resolve`]), once: what
//! was read is kept until [`Includes::refresh`], so a key reads none again.

use std::io;
use std::path::{Path, PathBuf};

use panclude::{Document, Host, Includer, Main};
use pandadown::panir::{Attr, Block, Div, Inline, Meta};

use crate::library::{self, Library};
use crate::render::Extensions;

/// How many bytes of other files a preview takes in all.
pub const INCLUDED_MAX: usize = 1 << 20;

/// How many bytes what is made of them takes in all, as pandoc's JSON: many
/// times the files' own in a table of small cells, and any number of times
/// in one whose short rows are filled.
const TREES_MAX: usize = 20 << 20;

/// csv-table's class, and its key in a note's metadata.
const CSV_TABLE: &str = "csv-table";

/// A note's included files, kept from one rendering to the next.
pub struct Includes {
    includer: Includer,
    main: Main,
    extensions: Extensions,
}

impl Includes {
    /// Of the note at `file` (its path on the disk) of `library`. A file
    /// opened alone has no folder to read others from, so it includes none.
    pub fn new(library: &Library, file: &Path, extensions: Extensions) -> io::Result<Includes> {
        let roots: Vec<&Path> = match library.lone() {
            Some(_) => vec![],
            None => vec![library.root()],
        };
        let mut includer = Includer::new(&roots, NOTE)?;
        // (pandadown expands a file's tabs as it does a note's)
        includer.tab_stop = 0;
        Ok(Includes {
            includer,
            main: Main::file(library.root(), file),
            extensions,
        })
    }

    /// Whether it is this note's still (not once the note is moved).
    pub fn is_of(&self, file: &Path) -> bool {
        self.main.file.as_deref() == Some(file)
    }

    /// The next rendering reads the files again.
    pub fn refresh(&mut self) {
        self.includer.refresh();
    }

    /// Whether one of these paths is a file that was read or looked for, by
    /// the note or by a file it includes, or is a folder of one.
    pub fn reads(&self, paths: &[PathBuf]) -> bool {
        (self.includer.files()).any(|f| paths.iter().any(|p| f.starts_with(p)))
    }
}

/// The note's own format, as [`Files`] is asked for it.
const NOTE: &str = "";

/// The library as panclude's reader.
struct Files<'a> {
    library: &'a Library,
    extensions: Extensions,
}

impl Host for Files<'_> {
    fn read(&mut self, real: &Path) -> io::Result<Vec<u8>> {
        // (by the library's own rules: no hidden name, each part the disk's)
        let refused = |e: library::PathError| match e {
            library::PathError::NotFound => io::Error::from(io::ErrorKind::NotFound),
            e => io::Error::other(e.to_string()),
        };
        let rel = real
            .strip_prefix(self.library.root())
            .map_err(io::Error::other)?;
        let parts: Option<Vec<&str>> = rel.components().map(|c| c.as_os_str().to_str()).collect();
        let rel = parts.ok_or(io::ErrorKind::InvalidInput)?.join("/");
        let file = self.library.resolve(&rel).map_err(refused)?;
        match self.library.coordinated() {
            Some(c) => c.read(&file, library::read_capped),
            None => library::read_capped(&file),
        }
    }

    fn document(&mut self, text: &str, format: &str) -> Option<Document> {
        let base = format.split(['+', '-']).next().unwrap_or_default();
        let delimiter = match base {
            "csv" => Some(csv_table::Delimiter::Char(',')),
            "tsv" => Some(csv_table::Delimiter::Tab),
            _ => None,
        };
        let blocks = if let Some(delimiter) = delimiter {
            vec![csv_table::read_csv(text, delimiter).ok()?.into()]
        } else {
            let extensions = match base {
                // (pandoc's markdown as a note's own is read)
                NOTE | "markdown" => self.extensions,
                _ => Extensions::from_format(format).ok()?,
            };
            pandadown::parse(text, extensions).blocks
        };
        Some(Document {
            blocks,
            ..Default::default()
        })
    }
}

/// What a rendering does to each top-level block of a note, before the
/// block is written.
pub(crate) struct Step<'a> {
    files: Option<(&'a Library, &'a mut Includes)>,
    /// Whether the text may have an include, or a CSV table: most have
    /// neither, and their blocks are not looked at.
    includes: bool,
    tables: bool,
    /// What the metadata says for every CSV table, read once.
    defaults: csv_table::Defaults,
}

impl<'a> Step<'a> {
    pub fn new(text: &str, files: Option<(&'a Library, &'a mut Includes)>) -> Step<'a> {
        let mut files = files;
        if let Some((_, f)) = &mut files {
            f.includer.begin();
            f.includer.left = INCLUDED_MAX;
            f.includer.tree_left = TREES_MAX;
        }
        let includes = files.is_some() && text.contains("include");
        Step {
            files,
            includes,
            // (an included file may have one)
            tables: includes || text.contains(CSV_TABLE),
            defaults: csv_table::Defaults::of(&Meta::new()),
        }
    }

    pub fn meta(&mut self, meta: &Meta) {
        if self.tables {
            self.defaults = csv_table::Defaults::of(meta);
        }
    }

    pub fn block(&mut self, blocks: &mut Vec<Block>) {
        let mut said = Vec::new();
        if self.includes
            && let Some((library, f)) = &mut self.files
            && panclude::includes(blocks)
        {
            let mut host = Files {
                library,
                extensions: f.extensions,
            };
            match f.includer.blocks(&mut host, &f.main, blocks) {
                Ok(warnings) => said.extend(warnings.iter().map(in_words)),
                Err(e) => said.push(format!("No file is included: {e}.")),
            }
        }
        if self.tables && has_table(blocks) {
            // (what is wrong with the metadata is said once, at the first)
            let faults = std::mem::take(&mut self.defaults.faults);
            said.extend(faults.iter().map(|f| format!("CSV tables: {f}.")));
            let done = csv_table::csv_tables_in(blocks, &self.defaults, &mut |m| {
                // ("table 1: ...": each is counted from its own block here)
                let m = m.strip_prefix("table 1: ").unwrap_or(m);
                // (one whose file is not included has said so)
                if !m.contains("is not included: a step") {
                    said.push(format!("A CSV table: {m}."));
                }
            });
            if let Err(e) = done {
                said.push(format!("A CSV table: {e}."));
            }
        }
        if !said.is_empty() {
            blocks.push(notice(&said));
        }
    }
}

/// Why a file is not shown, as the preview says it.
fn in_words(w: &panclude::Warning) -> String {
    let reason = match w.reason.strip_prefix("pandoc cannot read it as ") {
        Some(format) => format!(
            "the preview does not read {}; the Site view and pandoc do",
            format.trim_matches('"')
        ),
        None => match w.reason.as_str() {
            "there are no roots, so no file is included" => {
                "this note is open on its own; open its folder to see it".into()
            }
            "outside the roots" => "it is outside the library".into(),
            "a symbolic link leads outside the roots" => {
                "a symbolic link leads outside the library".into()
            }
            "too much is included" => format!(
                "the preview takes {} MB of other files at most, and less where a table has many empty cells",
                INCLUDED_MAX >> 20
            ),
            "too much is included again" => "the same files are included too often".into(),
            reason => reason.into(),
        },
    };
    format!("{} is not included: {reason}.", w.include)
}

fn notice(said: &[String]) -> Block {
    let line = |s: &String| Block::Para(vec![Inline::Str(s.as_str().into())]);
    Div {
        attr: Attr::new("", &["panda-not-included"], &[]),
        content: said.iter().map(line).collect(),
    }
    .into()
}

/// Whether there is a code block or a div of csv-table's.
fn has_table(blocks: &[Block]) -> bool {
    struct Any(bool);
    impl pandadown::panir::Visit for Any {
        fn visit_block(&mut self, x: &Block) {
            self.0 |= match x {
                Block::CodeBlock(x) => x.attr.has_class(CSV_TABLE),
                Block::Div(x) => x.attr.has_class(CSV_TABLE),
                _ => false,
            };
            if !self.0 {
                pandadown::panir::walk_block_ref(self, x);
            }
        }
    }
    let mut any = Any(false);
    pandadown::panir::Visit::visit_blocks(&mut any, blocks);
    any.0
}

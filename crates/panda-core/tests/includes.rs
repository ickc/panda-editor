//! A note's included files and CSV tables in its preview (DESIGN, "Included
//! files and CSV tables").

use std::fs;
use std::path::PathBuf;

use panda_core::includes::{INCLUDED_MAX, Includes};
use panda_core::library::Library;
use panda_core::render::{Rendered, default_extensions, render_note};

struct Folder {
    _dir: tempfile::TempDir,
    library: Library,
    includes: Includes,
}

impl Folder {
    fn new(files: &[(&str, &str)]) -> Folder {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in files {
            let path = dir.path().join("lib").join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let library = Library::open(dir.path().join("lib")).unwrap();
        let note = library.root().join("notes/note.md");
        let includes = Includes::new(&library, &note, default_extensions()).unwrap();
        Folder {
            _dir: dir,
            library,
            includes,
        }
    }

    fn at(&self, name: &str) -> PathBuf {
        self.library.root().join(name)
    }

    fn render(&mut self, text: &str) -> Rendered {
        let files = Some((&self.library, &mut self.includes));
        render_note(text, default_extensions(), None, &[], files)
    }
}

#[test]
fn text_markdown_and_csv() {
    let mut f = Folder::new(&[
        ("notes/note.md", ""),
        ("src/main.rs", "fn main() {}\nfn b() {}\n"),
        (
            "parts/part.md",
            "# Part\n\nOf ![](i.png) [it](other.md).\n\n::: {include=\"t.csv\"}\n:::\n",
        ),
        ("parts/t.csv", "a,b\n1,\"2,3\"\n"),
    ]);
    let html = f
        .render("```{.rust include=\"../src/main.rs\" end-line=1}\n```\n")
        .html;
    assert!(
        html.contains("fn main() {}") && !html.contains("fn b"),
        "{html}"
    );

    let html = f
        .render("::: {include=\"../parts/part.md\" shift-heading-level-by=1}\n:::\n")
        .html;
    assert!(html.contains("<h2"), "{html}");
    assert!(html.contains("src=\"../parts/i.png\""), "{html}");
    assert!(html.contains("href=\"../parts/other.md\""), "{html}");
    assert!(html.contains("<td>2,3</td>"), "{html}");

    // csv-table's, with the file's text or the note's own
    for text in [
        "``` {.csv-table include=\"../parts/t.csv\" header-cols=1}\n```\n",
        "---\ncsv-table:\n  header-cols: 1\n---\n\n``` {.csv-table}\na,b\n1,\"2,3\"\n```\n",
    ] {
        let html = f.render(text).html;
        assert!(html.contains("<th") && html.contains("2,3</td>"), "{html}");
        assert!(!html.contains("panda-not-included"), "{html}");
        assert!(!html.contains("<pre"), "{html}");
    }
    let bad = f.render("``` {.csv-table widths=x}\na\n```\n").html;
    assert!(
        bad.contains("panda-not-included") && bad.contains("<pre"),
        "{bad}"
    );
}

#[test]
fn a_key_reads_no_file_again() {
    let mut f = Folder::new(&[
        ("notes/note.md", ""),
        (
            "notes/a.md",
            "::: {include=\"b.txt\" format=\"pfm\"}\n:::\n",
        ),
        ("notes/b.txt", "one"),
    ]);
    let note = "::: {include=\"a.md\"}\n:::\n";
    assert!(f.render(note).html.contains("one"));
    let b = f.at("notes/b.txt");
    fs::write(&b, "two").unwrap();
    assert!(f.render(&format!("{note}\nmore\n")).html.contains("one"));
    // the file inside the included one, its folder, and one it has not
    assert!(f.includes.reads(std::slice::from_ref(&b)));
    assert!(f.includes.reads(&[f.at("notes")]));
    assert!(!f.includes.reads(&[f.at("notes/c.txt"), f.at("src")]));
    f.includes.refresh();
    assert!(f.render(note).html.contains("two"));
}

#[test]
fn nothing_outside_the_library_and_nothing_hidden() {
    let mut f = Folder::new(&[
        ("notes/note.md", ""),
        (".secret/key", "S3CRET"),
        ("notes/.env", "S3CRET"),
    ]);
    fs::write(f.library.root().parent().unwrap().join("beside"), "S3CRET").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("../../beside", f.at("notes/link")).unwrap();
    for (name, why) in [
        ("../../beside", "outside the library"),
        ("../.secret/key", "cannot be read"),
        (".env", "cannot be read"),
        ("none", "not found"),
        #[cfg(unix)]
        ("link", "leads outside the library"),
    ] {
        let html = f.render(&format!("```{{include=\"{name}\"}}\n```\n")).html;
        assert!(!html.contains("S3CRET"), "{name}: {html}");
        assert!(html.contains(why), "{name}: {html}");
    }
}

#[test]
fn a_file_opened_alone_includes_none() {
    let f = Folder::new(&[("notes/note.md", ""), ("notes/a.txt", "S3CRET")]);
    let note = f.at("notes/note.md");
    let lone = Library::open_lone(&note).unwrap();
    let mut includes = Includes::new(&lone, &note, default_extensions()).unwrap();
    let text = "```{include=\"a.txt\"}\n```\n";
    let html = render_note(
        text,
        default_extensions(),
        None,
        &[],
        Some((&lone, &mut includes)),
    )
    .html;
    assert!(
        !html.contains("S3CRET") && html.contains("open its folder"),
        "{html}"
    );
}

#[test]
fn what_the_preview_does_not_show() {
    let big = "x".repeat(INCLUDED_MAX / 2 + 1);
    let mut f = Folder::new(&[
        ("notes/note.md", ""),
        ("notes/n.ipynb", "{}"),
        ("notes/big.txt", &big),
    ]);
    let html = f.render("::: {include=\"n.ipynb\"}\n:::\n").html;
    assert!(html.contains("does not read ipynb"), "{html}");
    // the limit is the whole note's, and the next rendering has its own
    let one = "```{include=\"big.txt\"}\n```\n\n";
    for _ in 0..2 {
        assert!(!f.render(one).html.contains("panda-not-included"));
        assert!(
            f.render(&one.repeat(2))
                .html
                .contains("1 MB of other files at most")
        );
    }
}

#[test]
fn pandoc_xref_is_given_what_is_included() {
    let mut f = Folder::new(&[("notes/note.md", ""), ("notes/a.md", "# In {#sec-in}\n")]);
    let r = f.render("---\nxref: true\n---\n\n::: {include=\"a.md\"}\n:::\n");
    let trees = r.filtered.unwrap().trees.concat();
    assert!(
        trees.contains("sec-in") && !trees.contains("\"include\""),
        "{trees}"
    );
}

#[test]
fn many_uneven_tables_stay_in_proportion() {
    let f = |n: usize, columns: usize, rows: usize| {
        let table = format!(
            "``` csv-table\n{}{}\n```\n\n",
            ",".repeat(columns - 1),
            "\na".repeat(rows)
        );
        let text = table.repeat(n);
        let html = render_note(&text, default_extensions(), None, &[], None).html;
        (text.len(), html)
    };
    // (large ones, each a million cells if it were filled, of 3 KB; and
    // small ones that are filled: no more than a few cells for each byte)
    for (n, columns, rows) in [(50, 1_000, 999), (2_000, 12, 8)] {
        let (text, html) = f(n, columns, rows);
        let cells = html.matches("<td").count() + html.matches("<th").count();
        assert_eq!(html.matches("<table").count(), n);
        assert!(cells < 8 * text, "{cells} of {text}");
    }
}

#[test]
fn files_that_become_much_are_bounded() {
    // (a file of 3 KB whose table is 200,000 cells once it is filled)
    let table = format!(
        "|{}\n|{}\n{}",
        "a|".repeat(450),
        "-|".repeat(450),
        "|a|\n".repeat(440)
    );
    let names: Vec<String> = (0..30).map(|n| format!("notes/{n}.md")).collect();
    let mut files: Vec<(&str, &str)> = vec![("notes/note.md", "")];
    files.extend(names.iter().map(|n| (n.as_str(), table.as_str())));
    let mut f = Folder::new(&files);
    // one file many times, and many files once: in blocks of their own, and
    // all in one
    let one: String = "::: {include=0.md}\n:::\n\n".repeat(30);
    let many: String = (0..30)
        .map(|n| format!("::: {{include={n}.md}}\n:::\n\n"))
        .collect();
    for text in [&one, &many, &format!("::::: a\n{many}:::::\n")] {
        let html = f.render(text).html;
        assert!(html.contains("<table") && html.contains("at most, and less where"));
        assert!(html.len() < 10 << 20, "{}", html.len());
    }
}

#[test]
fn what_the_metadata_has_for_csv_tables_is_read_once() {
    let tables = "``` csv-table\na,b\n```\n\n".repeat(3_000);
    let note =
        |key: &str, value: &str| format!("---\ncsv-table:\n  {key}: {value}\n---\n\n{tables}");
    let html = |text: &str| render_note(text, default_extensions(), None, &[], None).html;
    let long = html(&note("aligns", &"q".repeat(100_000)));
    assert!(
        long.contains("is not auto") && long.len() < 2 << 20,
        "{}",
        long.len()
    );
    // (said at the first table, and the tables made)
    let unknown = html(&note("wrong", "1"));
    assert_eq!(unknown.matches("has no option wrong").count(), 1);
    assert_eq!(unknown.matches("<table").count(), 3_000);
}

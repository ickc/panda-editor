//! Kinds of document (DESIGN, "Kinds, and files of text"): the core says
//! each file's kind in `list`, `files` and `open`; a file of text is kept
//! exactly as a note is (bytes, line endings, the byte order mark, not
//! UTF-8 refused, the size limit, the journal, the history, merges and
//! conflict copies, renames, removals, search), and gets nothing that only
//! Markdown has (no `styled`, no `rendered`, no table, no image). A rename
//! to a name of another kind changes the open document's kind. Text files
//! under a folder of dependencies are left out of the list.

mod common;

use std::time::Duration;

use common::*;
use serde_json::{Value, json};

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// The kinds the list gives, by path.
fn kinds(list: &Value) -> Vec<(String, String)> {
    list["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["path"].as_str().unwrap().to_string(),
                f["kind"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn pair(a: &str, b: &str) -> (String, String) {
    (a.to_string(), b.to_string())
}

/// Waits `ms` and says whether a `styled` or `rendered` event of `path`
/// came meanwhile (or was waiting already).
async fn styled_or_rendered(c: &mut Client, path: &str, ms: u64) -> bool {
    let wanted = |m: &Value| (m["t"] == "styled" || m["t"] == "rendered") && m["path"] == path;
    if c.pending.iter().any(wanted) {
        return true;
    }
    tokio::time::timeout(Duration::from_millis(ms), c.wait(wanted))
        .await
        .is_ok()
}

#[tokio::test]
async fn the_core_says_each_files_kind() {
    let s = start().await;
    std::fs::create_dir_all(s.file("code")).unwrap();
    std::fs::write(s.file("code/run.py"), "print('hi')\n").unwrap();
    std::fs::write(s.file("data.csv"), "a,b\n1,2\n").unwrap();
    std::fs::write(s.file("Makefile"), "all:\n\techo\n").unwrap();
    std::fs::write(s.file("plan.qmd"), "# Plan\n\n```{python}\n1\n```\n").unwrap();
    std::fs::write(s.file("paper.Rmd"), "# R\n").unwrap();
    std::fs::write(s.file("x.ipynb"), "{}").unwrap();
    std::fs::write(s.file("photo.png"), b"\x89PNG\r\n\x1a\n").unwrap();
    std::fs::write(s.file(".env"), "SECRET=1\n").unwrap();
    // a folder of dependencies: its Markdown listed, its text not
    std::fs::create_dir_all(s.file("node_modules/pkg/lib")).unwrap();
    std::fs::write(s.file("node_modules/pkg/README.md"), "# pkg\n").unwrap();
    std::fs::write(s.file("node_modules/pkg/lib/index.js"), "x\n").unwrap();
    std::fs::create_dir_all(s.file("crate/target/debug")).unwrap();
    std::fs::write(s.file("crate/target/debug/out.json"), "{}\n").unwrap();
    std::fs::write(s.file("crate/main.rs"), "fn main() {}\n").unwrap();
    let ws = try_connect(s.addr, Some(&format!("http://{}", s.addr)))
        .await
        .unwrap();
    let mut c = Client {
        ws,
        next: 1,
        pending: Default::default(),
    };
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "k"}))
        .await;
    // the names of each kind, for the page
    let names = hello["kinds"].as_array().unwrap();
    assert_eq!(names[0]["kind"], "markdown");
    assert_eq!(
        names[0]["extensions"],
        json!(["md", "markdown", "qmd", "rmd"])
    );
    assert_eq!(names[1]["kind"], "text", "{hello}");
    assert!(
        names[1]["extensions"]
            .as_array()
            .unwrap()
            .contains(&json!("py"))
    );
    assert!(
        names[1]["names"]
            .as_array()
            .unwrap()
            .contains(&json!("makefile"))
    );
    let list = c.request(json!({"t": "list"})).await;
    assert_eq!(
        kinds(&list),
        [
            pair("Makefile", "text"),
            pair("a.md", "markdown"),
            pair("code/run.py", "text"),
            pair("crate/main.rs", "text"),
            pair("crlf.md", "markdown"),
            pair("data.csv", "csv"),
            pair("latin1.md", "markdown"),
            pair("node_modules/pkg/README.md", "markdown"),
            pair("paper.Rmd", "markdown"),
            pair("plan.qmd", "markdown"),
            pair("sub/b.md", "markdown"),
            pair("x.ipynb", "notebook"),
        ]
    );
    // the folders are listed as before, those of dependencies too
    let folders = list["folders"].as_array().unwrap();
    assert!(folders.contains(&json!("node_modules/pkg/lib")));
    // `open` says it
    let a = c.request(json!({"t": "open", "path": "code/run.py"})).await;
    assert_eq!(
        (a["kind"].as_str(), a["text"].as_str()),
        (Some("text"), Some("print('hi')\n"))
    );
    let a = c.request(json!({"t": "open", "path": "plan.qmd"})).await;
    assert_eq!(a["kind"], "markdown");
    // a .qmd is styled as a note, its chunk's language named
    let styled = c
        .wait(|m| m["t"] == "styled" && m["path"] == "plan.qmd")
        .await;
    assert_eq!(styled["languages"], json!(["{python}"]));
    // a file under a folder of dependencies is not listed, but a link to it
    // opens it (it is a file of the library)
    let a = c
        .request(json!({"t": "open", "path": "node_modules/pkg/lib/index.js"}))
        .await;
    assert_eq!(a["kind"], "text", "{a}");
    // a notebook that is not one is refused in words (DESIGN, "Notebooks
    // in the editor")
    let a = c.request(json!({"t": "open", "path": "x.ipynb"})).await;
    assert_eq!(a["code"], "notebook", "{a}");
    assert!(
        a["message"]
            .as_str()
            .unwrap()
            .contains("not a Jupyter notebook"),
        "{a}"
    );
    // what has no kind is not opened (the code as before kinds)
    for path in ["photo.png", "img.svg"] {
        let a = c.request(json!({"t": "open", "path": path})).await;
        assert_eq!(
            (a["t"].as_str(), a["code"].as_str()),
            (Some("error"), Some("not-markdown")),
            "{path}"
        );
    }
    let a = c.request(json!({"t": "open", "path": ".env"})).await;
    assert_eq!(a["code"], "outside-library");
    // a file made on disk is heard of with its kind
    std::fs::write(s.file("later.sh"), "echo\n").unwrap();
    let f = c
        .wait(|m| {
            m["t"] == "files"
                && m["present"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|e| e["path"] == "later.sh")
        })
        .await;
    let entry = f["present"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["path"] == "later.sh")
        .unwrap()
        .clone();
    assert_eq!(entry["kind"], "text");
}

#[tokio::test]
async fn a_text_file_gets_nothing_that_only_markdown_has() {
    let s = start().await;
    std::fs::write(s.file("run.py"), "def f():\n    return 1\n").unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "run.py"})).await;
    assert_eq!(a["version"], 0);
    let text = a["text"].as_str().unwrap().to_string();
    let r = c
        .request(json!({"t": "push", "path": "run.py", "version": 0,
            "updates": [{"client": "c", "changes": [[0, "# a comment", ""], utf16_len(&text)]}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    c.saved_after(0).await;
    // no styling, no preview: not after opening, not after typing
    assert!(!styled_or_rendered(&mut c, "run.py", 300).await);
    for r in [
        json!({"t": "render", "path": "run.py"}),
        json!({"t": "style", "path": "run.py"}),
        json!({"t": "table", "path": "run.py", "version": 1, "at": 0, "op": {"do": "read"}}),
    ] {
        let a = c.request(r.clone()).await;
        assert_eq!(
            (a["t"].as_str(), a["code"].as_str()),
            (Some("error"), Some("not-markdown")),
            "{r}: {a}"
        );
    }
    // an image is kept beside a note only
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    let e = s
        .state
        .docs
        .attach("run.py", Some("x.png"), png)
        .unwrap_err();
    assert_eq!(e.0, panda_core::ErrorCode::NotMarkdown);
    assert!(!s.file("x.png").exists());
}

#[tokio::test]
async fn a_text_file_is_kept_byte_for_byte_as_a_note_is() {
    // a pause of a minute: saves only when asked (a change from outside
    // then meets unsaved typing)
    let s = start_with(Duration::from_secs(60), None).await;
    // CRLF, a byte order mark, no final line break, a tab
    let bytes = "\u{feff}a = 1\r\nif a:\r\n\tb = 2".as_bytes().to_vec();
    std::fs::write(s.file("w.py"), &bytes).unwrap();
    std::fs::write(s.file("latin1.txt"), b"caf\xe9\n").unwrap();
    let big = std::fs::File::create(s.file("big.log")).unwrap();
    big.set_len(panda_core::library::FILE_MAX + 1).unwrap();
    let mut c = Client::connect(&s).await;
    // rule 5 and the size limit, as for a note
    let a = c.request(json!({"t": "open", "path": "latin1.txt"})).await;
    assert_eq!(a["code"], "not-utf8", "{a}");
    let a = c.request(json!({"t": "open", "path": "big.log"})).await;
    assert!(
        a["message"].as_str().unwrap().contains("larger than 16 MB"),
        "{a}"
    );
    // opened: the editor's text has no byte order mark and `\n` only
    let a = c.request(json!({"t": "open", "path": "w.py"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    assert_eq!(text, "a = 1\nif a:\n\tb = 2");
    // closed with no edit: the file untouched (rule 1)
    c.request(json!({"t": "close", "path": "w.py"})).await;
    assert_eq!(std::fs::read(s.file("w.py")).unwrap(), bytes);
    let a = c.request(json!({"t": "open", "path": "w.py"})).await;
    let version = a["version"].as_u64().unwrap();
    // typed: a new line keeps the file's ending; the mark stays; no final
    // line break is added (rule 4)
    let r = c
        .request(json!({"t": "push", "path": "w.py", "version": version,
            "updates": [{"client": "c", "changes": [utf16_len(&text), [0, "", "\tc = 3"]]}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    // the journal has it before the file does (rule 3)
    assert_eq!(std::fs::read(s.file("w.py")).unwrap(), bytes);
    // another program changes the first line meanwhile: merged with the
    // typing (rule 6)
    std::fs::write(
        s.file("w.py"),
        "\u{feff}a = 10\r\nif a:\r\n\tb = 2".as_bytes(),
    )
    .unwrap();
    c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
        .await;
    c.request(json!({"t": "close", "path": "w.py"})).await;
    let want = "\u{feff}a = 10\r\nif a:\r\n\tb = 2\r\n\tc = 3".as_bytes();
    for _ in 0..100 {
        if std::fs::read(s.file("w.py")).unwrap() == want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(std::fs::read(s.file("w.py")).unwrap(), want);
    // the history has its versions, as a note's
    let v = c.request(json!({"t": "versions", "path": "w.py"})).await;
    let origins: Vec<&str> = v["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["origin"].as_str().unwrap())
        .collect();
    assert!(
        origins.contains(&"opened") && origins.contains(&"disk") && origins.contains(&"merged"),
        "{origins:?}"
    );
}

#[tokio::test]
async fn a_conflict_copy_is_of_the_files_own_kind() {
    let s = start_with(Duration::from_secs(60), None).await;
    std::fs::write(s.file("tool.py"), "x = 1\n").unwrap();
    std::fs::write(s.file("Makefile"), "all:\n").unwrap();
    let mut c = Client::connect(&s).await;
    for (path, theirs, ext) in [
        ("tool.py", "x = 3\n", ".py"),
        ("Makefile", "none:\n", ".txt"),
    ] {
        let a = c.request(json!({"t": "open", "path": path})).await;
        let text = a["text"].as_str().unwrap().to_string();
        let r = c
            .request(json!({"t": "push", "path": path, "version": 0,
                "updates": [{"client": "c", "changes": [0, [utf16_len(text.trim_end()), "mine"], 1]}]}))
            .await;
        assert_eq!(r["accepted"], true, "{r}");
        replace_from_outside(&s.file(path), theirs);
        let m = c.wait(|m| m["t"] == "conflict" && m["path"] == path).await;
        let copy = m["copy"].as_str().unwrap();
        assert!(copy.contains("(conflict ") && copy.ends_with(ext), "{copy}");
        // it is listed, and opened as the file's kind
        assert_eq!(std::fs::read_to_string(s.file(copy)).unwrap(), theirs);
        let a = c.request(json!({"t": "open", "path": copy})).await;
        assert_eq!(a["kind"], "text", "{a}");
    }
}

#[tokio::test]
async fn made_renamed_removed_and_found_by_kind() {
    let s = start().await;
    std::fs::write(s.file("script.py"), "import os\nprint(os.sep)\n").unwrap();
    std::fs::write(s.file("Makefile"), "all:\n").unwrap();
    let mut c = Client::connect(&s).await;
    // `create` adds `.md` only to a name with no extension that says a kind
    for (asked, made) in [
        ("tool.rs", "tool.rs"),
        ("data/x.CSV", "data/x.CSV"),
        ("plan.qmd", "plan.qmd"),
        ("idea", "idea.md"),
        ("v1.2", "v1.2.md"),
        ("TODO", "TODO.md"),
        ("photo.png", "photo.png.md"),
    ] {
        let a = c
            .request(json!({"t": "create", "path": asked, "text": "x\n"}))
            .await;
        assert_eq!(a["path"], made, "{asked}: {a}");
    }
    // search finds a line in a file of code
    let a = c.request(json!({"t": "search", "query": "os.sep"})).await;
    assert_eq!(a["hits"][0]["path"], "script.py", "{a}");
    assert_eq!(a["hits"][0]["line"], 2);
    // a rename keeps a file of text a file of text: its extension kept
    // when the new name says no kind (`.txt` for a name with none)
    let a = c
        .request(json!({"t": "rename", "from": "tool.rs", "to": "tools"}))
        .await;
    assert_eq!(a["path"], "tools.rs", "{a}");
    let a = c
        .request(json!({"t": "rename", "from": "Makefile", "to": "Recipes"}))
        .await;
    assert_eq!(a["path"], "Recipes.txt", "{a}");
    // a note renamed to a name of another kind: the open document follows,
    // its kind with it; no more preview
    let a = c.request(json!({"t": "open", "path": "idea.md"})).await;
    assert_eq!(a["kind"], "markdown");
    c.wait(|m| m["t"] == "rendered" && m["path"] == "idea.md")
        .await;
    let a = c
        .request(json!({"t": "rename", "from": "idea.md", "to": "idea.py"}))
        .await;
    assert_eq!(a["path"], "idea.py", "{a}");
    let m = c.event("renamed").await;
    assert_eq!(
        m,
        json!({"t": "renamed", "path": "idea.md", "to": "idea.py", "kind": "text"})
    );
    assert!(!styled_or_rendered(&mut c, "idea.py", 300).await);
    let a = c.request(json!({"t": "open", "path": "idea.py"})).await;
    assert_eq!(
        (a["kind"].as_str(), a["text"].as_str()),
        (Some("text"), Some("x\n"))
    );
    // and back: styled and rendered again
    let a = c
        .request(json!({"t": "rename", "from": "idea.py", "to": "idea.md"}))
        .await;
    assert_eq!(a["path"], "idea.md", "{a}");
    let m = c.event("renamed").await;
    assert_eq!(m["kind"], "markdown");
    c.wait(|m| m["t"] == "styled" && m["path"] == "idea.md")
        .await;
    c.wait(|m| m["t"] == "rendered" && m["path"] == "idea.md")
        .await;
    // removed: to the trash, its versions in the history, listed among
    // the removals, and made again from there
    let a = c.request(json!({"t": "remove", "path": "script.py"})).await;
    let trash = a["trash"].as_str().unwrap().to_string();
    assert_eq!(
        std::fs::read(s.file(&trash)).unwrap(),
        b"import os\nprint(os.sep)\n"
    );
    let a = c.request(json!({"t": "removals"})).await;
    let removal = a["removals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == "script.py")
        .unwrap()
        .clone();
    let a = c
        .request(json!({"t": "restore", "path": "script.py", "n": removal["n"]}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    assert_eq!(
        std::fs::read(s.file("script.py")).unwrap(),
        b"import os\nprint(os.sep)\n"
    );
}

/// A change of `text` (UTF-16 places) as a push's changes.
fn change(text: &str, from: usize, to: usize, insert: &str) -> Value {
    let mut c = vec![];
    if from > 0 {
        c.push(json!(from));
    }
    let mut ins = vec![json!(to - from)];
    ins.extend(insert.split('\n').map(|l| json!(l)));
    c.push(Value::Array(ins));
    let rest = utf16_len(text) - to;
    if rest > 0 {
        c.push(json!(rest));
    }
    Value::Array(c)
}

/// A CSV or TSV file (DESIGN, "CSV files in the table editor"): its own
/// kind, its text the document's as for every kind (bytes, line endings,
/// the byte order mark, merges with another program's change), no styling
/// or preview, and the `table` request reads and changes it as one table:
/// a cell set changes that cell's bytes and nothing else.
#[tokio::test]
async fn a_csv_file_is_one_table_of_its_text() {
    let s = start_with(Duration::from_secs(60), None).await;
    let bytes = "\u{feff}name,note\r\n\"Ann\",\"x, y\"\r\nBob,2"
        .as_bytes()
        .to_vec();
    std::fs::write(s.file("people.csv"), &bytes).unwrap();
    std::fs::write(s.file("t.tsv"), "a\tb\n\"q\"\t2\n").unwrap();
    std::fs::write(s.file("latin1.csv"), b"caf\xe9,1\n").unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "latin1.csv"})).await;
    assert_eq!(a["code"], "not-utf8", "{a}");
    let a = c.request(json!({"t": "open", "path": "people.csv"})).await;
    assert_eq!(a["kind"], "csv", "{a}");
    let text = a["text"].as_str().unwrap().to_string();
    assert_eq!(text, "name,note\n\"Ann\",\"x, y\"\nBob,2");
    let version = a["version"].as_u64().unwrap();
    // closed untouched: the file untouched
    c.request(json!({"t": "close", "path": "people.csv"})).await;
    assert_eq!(std::fs::read(s.file("people.csv")).unwrap(), bytes);
    let a = c.request(json!({"t": "open", "path": "people.csv"})).await;
    assert_eq!(a["version"].as_u64().unwrap(), version);
    assert!(!styled_or_rendered(&mut c, "people.csv", 300).await);
    for r in [
        json!({"t": "render", "path": "people.csv"}),
        json!({"t": "style", "path": "people.csv"}),
    ] {
        let a = c.request(r.clone()).await;
        assert_eq!(a["code"], "not-markdown", "{r}: {a}");
    }
    // read as a table: the first row the head, the cells' values
    let a = c
        .request(json!({"t": "table", "path": "people.csv", "version": version, "at": 0, "op": {"do": "read"}}))
        .await;
    let m = &a["table"];
    assert_eq!(m["kind"], "csv", "{a}");
    assert_eq!(m["rows"], 3);
    assert_eq!(
        m["parts"],
        json!([{"kind": "head", "rows": 1}, {"kind": "body", "rows": 2}])
    );
    assert_eq!(m["cells"][3]["text"], "x, y");
    // what a CSV has not is refused in words
    let a = c
        .request(json!({"t": "table", "path": "people.csv", "version": version, "at": 0, "cell": [0, 0], "op": {"do": "merge", "rows": 1, "cols": 2}}))
        .await;
    assert_eq!(a["code"], "table", "{a}");
    assert!(
        a["message"].as_str().unwrap().contains("no merged cells"),
        "{a}"
    );
    // a cell set: the edit is that cell's text only, quoted as it needs
    let a = c
        .request(json!({"t": "table", "path": "people.csv", "version": version, "at": 0, "cell": [2, 1], "op": {"do": "set-text", "text": "say \"3\""}, "read-after": true}))
        .await;
    let e = &a["edit"];
    assert_eq!(e["insert"], "\"say \"\"3\"\"\"", "{a}");
    let (from, to) = (
        e["from"].as_u64().unwrap() as usize,
        e["to"].as_u64().unwrap() as usize,
    );
    assert_eq!(&text[from..to], "2");
    let r = c
        .request(json!({"t": "push", "path": "people.csv", "version": version,
            "updates": [{"client": "c", "changes": change(&text, from, to, e["insert"].as_str().unwrap())}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
    // another program changes the head meanwhile: merged (rule 6), the
    // file's endings and mark kept (rule 4)
    std::fs::write(
        s.file("people.csv"),
        "\u{feff}Name,note\r\n\"Ann\",\"x, y\"\r\nBob,2".as_bytes(),
    )
    .unwrap();
    c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
        .await;
    c.request(json!({"t": "close", "path": "people.csv"})).await;
    let want = "\u{feff}Name,note\r\n\"Ann\",\"x, y\"\r\nBob,\"say \"\"3\"\"\"".as_bytes();
    for _ in 0..100 {
        if std::fs::read(s.file("people.csv")).unwrap() == want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        String::from_utf8(std::fs::read(s.file("people.csv")).unwrap()).unwrap(),
        String::from_utf8(want.to_vec()).unwrap()
    );
    // a TSV: tabs, no quoting; a tab in a cell refused in words
    let a = c.request(json!({"t": "open", "path": "t.tsv"})).await;
    assert_eq!(a["kind"], "csv");
    let v = a["version"].as_u64().unwrap();
    let a = c
        .request(
            json!({"t": "table", "path": "t.tsv", "version": v, "at": 0, "op": {"do": "read"}}),
        )
        .await;
    assert_eq!(a["table"]["cells"][2]["text"], "\"q\"", "{a}");
    let a = c
        .request(json!({"t": "table", "path": "t.tsv", "version": v, "at": 0, "cell": [1, 1], "op": {"do": "set-text", "text": "a\tb"}}))
        .await;
    assert!(
        a["message"].as_str().unwrap().contains("cannot hold a tab"),
        "{a}"
    );
    let a = c
        .request(json!({"t": "table", "path": "t.tsv", "version": v, "at": 0, "cell": [1, 1], "op": {"do": "set-text", "text": "x,y"}}))
        .await;
    assert_eq!(a["edit"]["insert"], "x,y", "{a}");
    // renamed to a name of text: a file of text then
    let a = c
        .request(json!({"t": "rename", "from": "t.tsv", "to": "t.txt"}))
        .await;
    assert_eq!(a["path"], "t.txt", "{a}");
    let m = c.event("renamed").await;
    assert_eq!(m["kind"], "text");
    let a = c
        .request(
            json!({"t": "table", "path": "t.txt", "version": v, "at": 0, "op": {"do": "read"}}),
        )
        .await;
    assert_eq!(a["code"], "not-markdown", "{a}");
    // a name with no extension keeps the CSV's
    let a = c
        .request(json!({"t": "rename", "from": "people.csv", "to": "folk"}))
        .await;
    assert_eq!(a["path"], "folk.csv", "{a}");
}

/// A CSV file replaced on disk by a wide one while its grid is shown (a
/// `git pull`): the grid's next operation, with `read-after`, answers a
/// window of the table, never the table (DESIGN, "A windowed grid";
/// the operation once built every cell and
/// aborted the server on a wider file); one past the columns' bound is
/// refused in words as `read` is; and the server goes on.
#[tokio::test]
async fn a_csv_file_grown_wide_on_disk_is_refused_in_words() {
    let s = start().await;
    // (put in place whole, as git does: a file written over can be read while
    // it is empty, which is an update of its own)
    let replace = |text: &str| {
        let new = tempfile::NamedTempFile::new_in(s.file("")).unwrap();
        std::fs::write(new.path(), text).unwrap();
        new.persist(s.file("d.csv")).unwrap();
    };
    std::fs::write(s.file("d.csv"), "a,b\n1,2\n").unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "d.csv"})).await;
    let v = a["version"].as_u64().unwrap();
    let a = c
        .request(
            json!({"t": "table", "path": "d.csv", "version": v, "at": 0, "op": {"do": "read"}}),
        )
        .await;
    assert_eq!(a["table"]["rows"], 2, "{a}");
    // (20,000 columns by 20,001 rows from 40 KB: a window of it)
    let wide = format!("{}\n{}", ",".repeat(19_999), "\n".repeat(20_000));
    replace(&wide);
    c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
        .await;
    let v = v + 1;
    for op in [
        json!({"do": "insert-row", "below": true}),
        json!({"do": "read"}),
    ] {
        let a = c
            .request(json!({"t": "table", "path": "d.csv", "version": v, "at": 0, "cell": [0, 0], "op": op, "read-after": true,
                "window": {"row": 1, "rows": 1_000_000, "columns": [0, 1_000_000]}}))
            .await;
        let cells = a["table"]["cells"].as_array().map_or(0, Vec::len);
        assert!(
            cells > 0 && cells <= panda_core::csv::MAX_ANSWER_CELLS,
            "{op}: {cells}"
        );
        // (the row inserted is in the answer, not in the document)
        assert!(a["table"]["rows"].as_u64().unwrap() >= 20_001, "{a}");
    }
    // past the columns' bound: refused in words
    let wider = format!(
        "{}\n{}",
        ",".repeat(panda_core::csv::MAX_COLUMNS),
        "\n".repeat(20_000)
    );
    replace(&wider);
    c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
        .await;
    let v = v + 1;
    for op in [
        json!({"do": "insert-row", "below": true}),
        json!({"do": "read"}),
    ] {
        let a = c
            .request(json!({"t": "table", "path": "d.csv", "version": v, "at": 0, "cell": [0, 0], "op": op, "read-after": true}))
            .await;
        assert_eq!(a["code"], "table-too-large", "{op}: {a}");
        assert!(
            a["message"]
                .as_str()
                .unwrap()
                .contains("too large for the table"),
            "{a}"
        );
    }
    let a = c.request(json!({"t": "list"})).await;
    assert!(a["files"].is_array(), "{a}");
}

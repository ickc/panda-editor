//! Notebooks in the editor (DESIGN, "Notebooks in the editor"): an
//! `.ipynb` opened as its text (Jupytext's Markdown), styled and rendered
//! cell by cell, its outputs shown and never run, its images served by
//! address; and every integrity rule for this kind: the file untouched
//! when not edited, an edit changing only its cell, the journal and a
//! restart, a kill between the journal and the save, a change from
//! outside (outputs, sources, a conflict), the history's versions the
//! file's bytes, restore, rename, removal, the Git export. Every notebook
//! here is made by the test.

mod common;

use std::path::Path;
use std::time::Duration;

use common::*;
use panda_core::notebook::Notebook;
use serde_json::{Value, json};

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// A 1×1 PNG.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// A notebook as Jupyter writes it (one space of indentation, sources as
/// lists of lines, keys sorted): a Markdown cell, a code cell with a
/// stream, an image and an HTML result, a second code cell.
fn notebook(stdout: &str) -> String {
    format!(
        r##"{{
 "cells": [
  {{
   "cell_type": "markdown",
   "id": "aa11",
   "metadata": {{}},
   "source": [
    "# Analysis\n",
    "\n",
    "Some *text*."
   ]
  }},
  {{
   "cell_type": "code",
   "execution_count": 1,
   "id": "bb22",
   "metadata": {{}},
   "outputs": [
    {{
     "name": "stdout",
     "output_type": "stream",
     "text": [
      "{stdout}\n"
     ]
    }},
    {{
     "data": {{
      "image/png": "{PNG}",
      "text/plain": [
       "<Figure size 1x1>"
      ]
     }},
     "metadata": {{}},
     "output_type": "display_data"
    }},
    {{
     "data": {{
      "text/html": [
       "<b>bold</b><script>alert(1)</script>"
      ],
      "text/plain": [
       "bold"
      ]
     }},
     "execution_count": 1,
     "metadata": {{}},
     "output_type": "execute_result"
    }}
   ],
   "source": [
    "x = 1\n",
    "print(x + 1)"
   ]
  }},
  {{
   "cell_type": "code",
   "execution_count": null,
   "id": "cc33",
   "metadata": {{}},
   "outputs": [],
   "source": [
    "y = 2"
   ]
  }}
 ],
 "metadata": {{
  "kernelspec": {{
   "display_name": "Python 3",
   "language": "python",
   "name": "python3"
  }},
  "language_info": {{
   "name": "python"
  }}
 }},
 "nbformat": 4,
 "nbformat_minor": 5
}}
"##
    )
}

/// Waits until the file holds `want` (5 s at most).
async fn file_becomes(file: &Path, want: &[u8]) {
    for _ in 0..100 {
        if std::fs::read(file).ok().as_deref() == Some(want) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let now = std::fs::read(file).unwrap_or_default();
    panic!(
        "the file never held what was wanted; it holds:\n{}",
        String::from_utf8_lossy(&now)
    );
}

/// The changes replacing `from` by `to` in `text` (the first one).
fn replace(text: &str, from: &str, to: &str) -> Value {
    let at = text.find(from).expect(from);
    let before = utf16_len(&text[..at]);
    let after = utf16_len(&text[at + from.len()..]);
    let mut inserted = vec![json!(utf16_len(from))];
    inserted.extend(to.split('\n').map(|l| json!(l)));
    json!([before, inserted, after])
}

async fn push(c: &mut Client, path: &str, version: u64, changes: Value) {
    let r = c
        .request(json!({"t": "push", "path": path, "version": version,
            "updates": [{"client": "t", "changes": changes}]}))
        .await;
    assert_eq!(r["accepted"], true, "{r}");
}

#[tokio::test]
async fn a_notebook_opens_styled_with_its_outputs() {
    let s = start().await;
    let bytes = notebook("2");
    std::fs::write(s.file("n.ipynb"), &bytes).unwrap();
    std::fs::write(s.file("m.ipynb"), &bytes).unwrap();
    let mut c = Client::connect(&s).await;
    let list = c.request(json!({"t": "list"})).await;
    let entry = list["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == "n.ipynb")
        .unwrap()
        .clone();
    assert_eq!(entry["kind"], "notebook");
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    assert_eq!(a["kind"], "notebook", "{a}");
    let nb = Notebook::read(bytes.clone().into_bytes()).unwrap();
    assert_eq!(a["text"], nb.text());
    // the outputs come before the styling that names them
    let mut outputs = None;
    let styled = loop {
        let m = c.read().await;
        match m["t"].as_str() {
            Some("outputs") => outputs = Some(m),
            Some("styled") => break m,
            _ => {}
        }
    };
    let outputs = outputs.expect("no outputs before the styling");
    let hashes: Vec<String> = nb
        .outputs(1)
        .unwrap()
        .outputs
        .iter()
        .map(|o| o.hash.clone())
        .collect();
    assert_eq!(
        styled["cells"],
        json!([{"n": 1, "count": 1, "outputs": hashes}]),
        "{styled}"
    );
    let o = outputs["outputs"].as_array().unwrap();
    assert_eq!(o.len(), 3);
    assert_eq!(o[0]["kind"], "stream");
    assert_eq!(o[0]["items"][0]["text"], "2");
    assert_eq!(o[1]["items"][0]["how"], "image");
    // an HTML output reaches the page as a kind, never as markup
    assert_eq!(
        o[2]["items"][0],
        json!({"mime": "text/html", "how": "html"})
    );
    assert!(!outputs.to_string().contains("<script>"));
    // the preview: the outputs after the cell, the HTML in an attribute
    let r = c
        .wait(|m| m["t"] == "rendered" && m["path"] == "n.ipynb")
        .await;
    let html = r["html"].as_str().unwrap();
    assert!(html.contains("<div class=\"nb-outputs\">"), "{html}");
    assert!(html.contains("data-panda-html=\"&lt;b&gt;bold"), "{html}");
    assert!(!html.contains("<script>"), "{html}");
    // the image, by its address
    let address = format!(
        "/output/n.ipynb?cell=1&output=1&type=png&hash={}",
        hashes[1]
    );
    assert!(html.contains(&format!("../{}", address[1..].replace('&', "&amp;"))));
    let (status, answer) = http_get(s.addr, &address, &[]).await;
    assert_eq!(status, 200, "{answer}");
    let lower = answer.to_ascii_lowercase();
    for header in [
        "content-type: image/png",
        "content-security-policy: sandbox",
        "x-content-type-options: nosniff",
        "cross-origin-resource-policy: same-origin",
        "cache-control: private, max-age=31536000, immutable",
    ] {
        assert!(lower.contains(header), "{header}: {answer}");
    }
    // nothing else is served: another hash, cell, output or type, a
    // notebook not open, a note, a path out of the library
    for bad in [
        format!(
            "/output/n.ipynb?cell=1&output=1&type=png&hash={}",
            hashes[0]
        ),
        format!(
            "/output/n.ipynb?cell=1&output=0&type=png&hash={}",
            hashes[0]
        ),
        format!(
            "/output/n.ipynb?cell=0&output=1&type=png&hash={}",
            hashes[1]
        ),
        format!(
            "/output/n.ipynb?cell=1&output=1&type=html&hash={}",
            hashes[1]
        ),
        format!(
            "/output/n.ipynb?cell=1&output=1&type=svg&hash={}",
            hashes[1]
        ),
        format!(
            "/output/m.ipynb?cell=1&output=1&type=png&hash={}",
            hashes[1]
        ),
        format!("/output/a.md?cell=1&output=1&type=png&hash={}", hashes[1]),
        format!(
            "/output/../n.ipynb?cell=1&output=1&type=png&hash={}",
            hashes[1]
        ),
        "/output/n.ipynb".to_string(),
    ] {
        let (status, _) = http_get(s.addr, &bad, &[]).await;
        assert!(status == 404 || status == 403, "{bad}: {status}");
    }
}

/// A notebook whose code cells hold plotly figures (`plotly_mimetype`'s
/// output: the figure as data), one beside HTML, one over the bound.
fn figures_notebook(big: usize) -> String {
    let fig = json!({"data": [{"type": "bar", "x": ["a", "b"], "y": [1, 2]}], "layout": {"title": {"text": "<script>x</script>"}}});
    // its own size (and one out of bounds, taken as plotly's own)
    let sized = json!({"data": [{"type": "bar", "y": [1]}], "layout": {"width": 500.4, "height": 300, "title": "s"}});
    let unbounded =
        json!({"data": [{"type": "bar", "y": [1]}], "layout": {"width": 1e9, "height": "300"}});
    let large = json!({"data": [{"type": "scatter", "name": "x".repeat(big)}]});
    let cell = |id: &str, outputs: Value| json!({"cell_type": "code", "execution_count": 1, "id": id, "metadata": {}, "outputs": outputs, "source": ["fig.show()"]});
    let output = |data: Value| json!({"data": data, "metadata": {}, "output_type": "display_data"});
    serde_json::to_string_pretty(&json!({
        "cells": [
            {"cell_type": "markdown", "id": "aa11", "metadata": {}, "source": ["# Figures"]},
            cell("bb22", json!([output(json!({"application/vnd.plotly.v1+json": fig}))])),
            cell("cc33", json!([output(json!({
                "application/vnd.plotly.v1+json": fig,
                "text/html": ["<div>html</div><script>run()</script>"],
                "text/plain": ["Figure()"]
            }))])),
            cell("dd44", json!([output(json!({"application/vnd.plotly.v1+json": large}))])),
            // a figure given as a string (no kernel writes it so): not shown
            cell("ee55", json!([output(json!({"application/vnd.plotly.v1+json": "{}"}))])),
            cell("ff66", json!([output(json!({"application/vnd.plotly.v1+json": sized}))])),
            cell("gg77", json!([output(json!({"application/vnd.plotly.v1+json": unbounded}))])),
        ],
        "metadata": {},
        "nbformat": 4,
        "nbformat_minor": 5
    }))
    .unwrap()
}

#[tokio::test]
async fn a_plotly_figure_is_served_as_its_json_by_address() {
    let s = start().await;
    // a figure larger than the bound (one long name: quick to read)
    let big = panda_core::notebook::FIGURE_MAX + 1000;
    let text = figures_notebook(big);
    std::fs::write(s.file("f.ipynb"), &text).unwrap();
    std::fs::write(s.file("g.ipynb"), &text).unwrap();
    let nb = Notebook::read(text.clone().into_bytes()).unwrap();
    let hash = |cell: usize| nb.outputs(cell).unwrap().outputs[0].hash.clone();
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "f.ipynb"})).await;
    let outputs = c.wait(|m| m["t"] == "outputs").await;
    let o = outputs["outputs"].as_array().unwrap();
    let item = |h: &str, mime: &str| {
        o.iter()
            .find(|x| x["hash"] == h)
            .and_then(|x| {
                x["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|i| i["mime"] == mime)
            })
            .cloned()
            .unwrap_or(Value::Null)
    };
    // a figure: its kind and size, never its data
    let one = item(&hash(1), "application/vnd.plotly.v1+json");
    assert_eq!(one["how"], "figure", "{outputs}");
    assert!(one["size"].as_u64().unwrap() > 50);
    assert_eq!(
        (one["width"].clone(), one["height"].clone()),
        (json!(700), json!(450))
    );
    let sized = item(&hash(5), "application/vnd.plotly.v1+json");
    assert_eq!(
        (sized["width"].clone(), sized["height"].clone()),
        (json!(500), json!(300))
    );
    let unbounded = item(&hash(6), "application/vnd.plotly.v1+json");
    assert_eq!(
        (unbounded["width"].clone(), unbounded["height"].clone()),
        (json!(700), json!(450))
    );
    assert!(!outputs.to_string().contains("<script>"), "{outputs}");
    assert_eq!(item(&hash(2), "text/html")["how"], "html");
    assert_eq!(
        item(&hash(3), "application/vnd.plotly.v1+json")["how"],
        "large"
    );
    assert_eq!(
        item(&hash(4), "application/vnd.plotly.v1+json")["how"],
        "none"
    );
    // the preview: a place for the picture, by address, before the HTML
    let r = c
        .wait(|m| m["t"] == "rendered" && m["path"] == "f.ipynb")
        .await;
    let html = r["html"].as_str().unwrap();
    let address = |cell: usize| {
        format!(
            "/output/f.ipynb?cell={cell}&output=0&type=plotly&hash={}",
            hash(cell)
        )
    };
    for cell in [1, 2] {
        let a = format!(
            "data-panda-figure=\"..{}\"",
            address(cell).replace('&', "&amp;")
        );
        assert!(html.contains(&a), "{a}: {html}");
    }
    assert!(!html.contains("data-panda-html"), "{html}");
    // its place held at its size
    assert!(
        html.contains("style=\"width: min(100%, 500px); aspect-ratio: 500 / 300\""),
        "{html}"
    );
    assert!(html.contains("too large to show"), "{html}");
    assert!(
        html.contains("application/vnd.plotly.v1+json: not shown"),
        "{html}"
    );
    // its JSON, as the file holds it, with an image's headers
    let (status, answer) = http_get(s.addr, &address(1), &[]).await;
    assert_eq!(status, 200, "{answer}");
    let lower = answer.to_ascii_lowercase();
    for header in [
        "content-type: application/vnd.plotly.v1+json",
        "content-security-policy: sandbox",
        "x-content-type-options: nosniff",
        "cross-origin-resource-policy: same-origin",
        "cache-control: private, max-age=31536000, immutable",
    ] {
        assert!(lower.contains(header), "{header}: {answer}");
    }
    let body = answer.split("\r\n\r\n").nth(1).unwrap();
    let served: Value = serde_json::from_str(body).unwrap();
    assert_eq!(served["data"][0]["type"], "bar");
    // nothing else: another hash, cell or output, an image's type for a
    // figure, a figure's for an image, one over the bound, one given as a
    // string, a notebook not open, a path out of the library
    for bad in [
        format!(
            "/output/f.ipynb?cell=1&output=0&type=plotly&hash={}",
            hash(2)
        ),
        format!(
            "/output/f.ipynb?cell=2&output=0&type=plotly&hash={}",
            hash(1)
        ),
        format!(
            "/output/f.ipynb?cell=1&output=1&type=plotly&hash={}",
            hash(1)
        ),
        format!("/output/f.ipynb?cell=1&output=0&type=png&hash={}", hash(1)),
        format!("/output/f.ipynb?cell=1&output=0&type=json&hash={}", hash(1)),
        format!("/output/f.ipynb?cell=1&output=0&type=html&hash={}", hash(1)),
        address(3),
        address(4),
        format!(
            "/output/g.ipynb?cell=1&output=0&type=plotly&hash={}",
            hash(1)
        ),
        format!(
            "/output/../f.ipynb?cell=1&output=0&type=plotly&hash={}",
            hash(1)
        ),
        format!(
            "/output/%2e%2e/f.ipynb?cell=1&output=0&type=plotly&hash={}",
            hash(1)
        ),
        format!(
            "/output/..%2ff.ipynb?cell=1&output=0&type=plotly&hash={}",
            hash(1)
        ),
    ] {
        let (status, _) = http_get(s.addr, &bad, &[]).await;
        assert!(
            status == 404 || status == 403 || status == 400,
            "{bad}: {status}"
        );
    }
}

#[tokio::test]
async fn a_file_that_is_not_a_notebook_is_refused_in_words_and_untouched() {
    let s = start().await;
    let cases = [
        ("broken.ipynb", "{\"cells\": [", "not valid JSON"),
        (
            "old.ipynb",
            "{\"nbformat\": 3, \"nbformat_minor\": 0, \"worksheets\": []}",
            "nbformat 3.0",
        ),
        (
            "nocells.ipynb",
            "{\"nbformat\": 4, \"nbformat_minor\": 5, \"metadata\": {}}",
            "it has no `cells`",
        ),
    ];
    let mut c = Client::connect(&s).await;
    // not UTF-8 (rule 5): JSON is UTF-8, and so nbformat writes
    std::fs::write(s.file("latin1.ipynb"), b"{\"cells\": [\"caf\xe9\"]}").unwrap();
    let a = c
        .request(json!({"t": "open", "path": "latin1.ipynb"}))
        .await;
    assert_eq!(a["code"], "notebook", "{a}");
    assert_eq!(
        std::fs::read(s.file("latin1.ipynb")).unwrap(),
        b"{\"cells\": [\"caf\xe9\"]}"
    );
    for (name, bytes, said) in cases {
        std::fs::write(s.file(name), bytes).unwrap();
        let a = c.request(json!({"t": "open", "path": name})).await;
        assert_eq!(a["code"], "notebook", "{a}");
        assert!(a["message"].as_str().unwrap().contains(said), "{a}");
        assert_eq!(std::fs::read_to_string(s.file(name)).unwrap(), bytes);
        let v = c.request(json!({"t": "versions", "path": name})).await;
        assert_eq!(v["versions"], json!([]), "{v}");
    }
}

#[tokio::test]
async fn an_edit_changes_only_its_cell_and_cells_come_and_go() {
    let s = start().await;
    let bytes = notebook("2");
    std::fs::write(s.file("n.ipynb"), &bytes).unwrap();
    let mut c = Client::connect(&s).await;
    // opened and closed with no edit: untouched (rule 1)
    c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    c.request(json!({"t": "close", "path": "n.ipynb"})).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(std::fs::read_to_string(s.file("n.ipynb")).unwrap(), bytes);
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    let v = a["version"].as_u64().unwrap();
    // one cell's source: the file differs in that value only
    push(&mut c, "n.ipynb", v, replace(&text, "x = 1", "x = 10")).await;
    let want = bytes.replace("\"x = 1\\n\"", "\"x = 10\\n\"");
    assert_ne!(want, bytes);
    file_becomes(&s.file("n.ipynb"), want.as_bytes()).await;
    // a code cell typed at the end: a new cell, the others' bytes kept
    let text = text.replace("x = 1", "x = 10");
    push(
        &mut c,
        "n.ipynb",
        v + 1,
        json!([utf16_len(&text), [0, "", "", "```python", "z = 3", "```"]]),
    )
    .await;
    c.saved_after(v + 1).await;
    let now = std::fs::read_to_string(s.file("n.ipynb")).unwrap();
    let j: Value = serde_json::from_str(&now).unwrap();
    let cells = j["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 4, "{now}");
    assert_eq!(cells[3]["source"], json!(["z = 3"]));
    assert_eq!(cells[3]["outputs"], json!([]));
    assert_eq!(cells[3]["execution_count"], Value::Null);
    assert_eq!(cells[3]["id"].as_str().unwrap().len(), 8);
    assert!(
        now.starts_with(
            &want[..want
                .find("\n  {\n   \"cell_type\": \"code\",\n   \"execution_count\": null")
                .unwrap()]
        )
    );
    // the Markdown cell removed: gone, the outputs of the others kept
    let text = format!("{text}\n\n```python\nz = 3\n```");
    let md = "# Analysis\n\nSome *text*.\n\n";
    push(&mut c, "n.ipynb", v + 2, replace(&text, md, "")).await;
    c.saved_after(v + 2).await;
    let now = std::fs::read_to_string(s.file("n.ipynb")).unwrap();
    let j: Value = serde_json::from_str(&now).unwrap();
    let cells = j["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 3, "{now}");
    assert_eq!(cells[0]["id"], "bb22");
    assert_eq!(cells[0]["outputs"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn a_fence_left_open_a_moment_loses_no_output() {
    let s = start().await;
    let bytes = notebook("2");
    std::fs::write(s.file("n.ipynb"), &bytes).unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    let v = a["version"].as_u64().unwrap();
    // a fence opened in the Markdown cell: Jupytext reads the code cell
    // after it into the Markdown cell, which would take its outputs away;
    // that save waits for a long pause (30 of the server's pauses)
    push(
        &mut c,
        "n.ipynb",
        v,
        replace(&text, "Some *text*.", "Some *text*.\n\n```text"),
    )
    .await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(std::fs::read_to_string(s.file("n.ipynb")).unwrap(), bytes);
    // the fence taken away again: nothing was lost, nothing to write
    let typed = text.replace("Some *text*.", "Some *text*.\n\n```text");
    push(&mut c, "n.ipynb", v + 1, replace(&typed, "\n\n```text", "")).await;
    c.saved_after(v + 1).await;
    assert_eq!(std::fs::read_to_string(s.file("n.ipynb")).unwrap(), bytes);
    // a code cell with outputs removed on purpose: saved after the long
    // pause, and at once when the page leaves
    let cell = "```python\nx = 1\nprint(x + 1)\n```\n\n";
    push(&mut c, "n.ipynb", v + 2, replace(&text, cell, "")).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(std::fs::read_to_string(s.file("n.ipynb")).unwrap(), bytes);
    c.saved_after(v + 2).await;
    let j: Value =
        serde_json::from_str(&std::fs::read_to_string(s.file("n.ipynb")).unwrap()).unwrap();
    assert!(
        j["cells"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["id"] != "bb22"),
        "{j}"
    );
}

/// A fence left open past the long pause runs on
/// into cells the edit did not touch: the save is refused (before, it was
/// written, the code cell and its outputs gone), and the person is told in
/// words only then, not while typing; closed, the text is saved with every
/// cell.
#[tokio::test]
async fn a_fence_left_open_past_the_long_pause_is_refused_in_words() {
    let s = start().await;
    let bytes = notebook("2");
    std::fs::write(s.file("n.ipynb"), &bytes).unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    let v = a["version"].as_u64().unwrap();
    let typed_at = std::time::Instant::now();
    push(
        &mut c,
        "n.ipynb",
        v,
        replace(&text, "Some *text*.", "Some *text*.\n\n```text"),
    )
    .await;
    let e = c
        .wait(|m| m["t"] == "error" && m["code"] == "notebook")
        .await;
    // (the long pause: 30 of the server's 50 ms pauses)
    assert!(typed_at.elapsed() >= Duration::from_millis(1400), "{e}");
    let words = e["message"].as_str().unwrap();
    assert!(
        words.starts_with("n.ipynb was not saved: Panda reads its cell 2 (")
            && words.contains("as part of another cell")
            && words.contains("Your text is kept"),
        "{words}"
    );
    assert_eq!(std::fs::read_to_string(s.file("n.ipynb")).unwrap(), bytes);
    // the fence closed: saved, the code cell and its outputs kept
    let typed = text.replace("Some *text*.", "Some *text*.\n\n```text");
    push(
        &mut c,
        "n.ipynb",
        v + 1,
        replace(&typed, "```text", "```text\nshown\n```"),
    )
    .await;
    c.saved_after(v + 1).await;
    let j: Value =
        serde_json::from_str(&std::fs::read_to_string(s.file("n.ipynb")).unwrap()).unwrap();
    let cells = j["cells"].as_array().unwrap();
    assert_eq!(cells.len(), 3, "{j}");
    assert_eq!(cells[1]["id"], "bb22");
    assert_eq!(cells[1]["outputs"].as_array().unwrap().len(), 3, "{j}");
}

#[tokio::test]
async fn a_change_from_outside_is_followed_or_merged() {
    // saves only when asked: a change from outside meets unsaved typing
    let s = start_with(Duration::from_secs(60), None).await;
    std::fs::write(s.file("n.ipynb"), notebook("2")).unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    c.wait(|m| m["t"] == "rendered").await;
    // (a) Jupyter ran the cell again: new outputs, the same sources; the
    // document follows (no update: the text is the same), the new output
    // is sent, the cells name it, the preview shows it
    std::fs::write(s.file("n.ipynb"), notebook("two")).unwrap();
    let o = c
        .wait(|m| m["t"] == "outputs" && m["outputs"][0]["items"][0]["text"] == "two")
        .await;
    assert_eq!(o["outputs"].as_array().unwrap().len(), 1, "{o}");
    assert_eq!(o["outputs"][0]["items"][0]["text"], "two");
    let st = c
        .wait(|m| m["t"] == "styled" && m["cells"][0]["outputs"][0] == o["outputs"][0]["hash"])
        .await;
    assert_eq!(st["cells"][0]["n"], 1);
    let r = c
        .wait(|m| m["t"] == "rendered" && m["html"].as_str().unwrap_or("").contains("two"))
        .await;
    assert!(r.get("keep").is_none(), "a whole rendering: {r}");
    let v = c
        .request(json!({"t": "pull", "path": "n.ipynb", "version": 0}))
        .await;
    assert_eq!(v["updates"], json!([]), "{v}");
    // (b) sources changed outside while the page typed elsewhere: merged,
    // and the save writes both into the new file
    push(&mut c, "n.ipynb", 0, replace(&text, "y = 2", "y = 20")).await;
    std::fs::write(
        s.file("n.ipynb"),
        notebook("three").replace("Some *text*.", "Other *text*."),
    )
    .unwrap();
    c.wait(|m| m["t"] == "updates" && m["updates"][0]["client"] == "disk")
        .await;
    c.request(json!({"t": "close", "path": "n.ipynb"})).await;
    let want = notebook("three")
        .replace("Some *text*.", "Other *text*.")
        .replace("\"y = 2\"", "\"y = 20\"");
    file_becomes(&s.file("n.ipynb"), want.as_bytes()).await;
}

#[tokio::test]
async fn a_conflict_keeps_the_notebook_jupyter_wrote_beside_it() {
    let s = start_with(Duration::from_secs(60), None).await;
    std::fs::write(s.file("n.ipynb"), notebook("2")).unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    push(&mut c, "n.ipynb", 0, replace(&text, "x = 1", "x = 'mine'")).await;
    let theirs = notebook("theirs").replace("x = 1", "x = 'theirs'");
    std::fs::write(s.file("n.ipynb"), &theirs).unwrap();
    let m = c.event("conflict").await;
    let copy = m["copy"].as_str().unwrap().to_string();
    assert!(
        copy.starts_with("n (conflict ") && copy.ends_with(").ipynb"),
        "{copy}"
    );
    // the copy is the notebook Jupyter wrote, byte for byte
    assert_eq!(std::fs::read_to_string(s.file(&copy)).unwrap(), theirs);
    let a = c.request(json!({"t": "open", "path": &copy})).await;
    assert_eq!(a["kind"], "notebook");
    // the document kept its line; saved into Jupyter's notebook (its
    // outputs)
    c.request(json!({"t": "close", "path": "n.ipynb"})).await;
    let want = theirs.replace("x = 'theirs'", "x = 'mine'");
    file_becomes(&s.file("n.ipynb"), want.as_bytes()).await;
}

#[tokio::test]
async fn a_pages_text_merged_with_a_conflict_is_kept_as_a_notebook() {
    let s = start_with(Duration::from_secs(60), None).await;
    std::fs::write(s.file("n.ipynb"), notebook("2")).unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    push(&mut c, "n.ipynb", 0, replace(&text, "x = 1", "x = 'here'")).await;
    // a page whose typing could not be pushed sends its text (kept typing)
    let page = text.replace("x = 1", "x = 'there'");
    let a = c
        .request(json!({"t": "merge", "path": "n.ipynb", "base": text, "text": page}))
        .await;
    assert_eq!(a["clean"], false, "{a}");
    let copy = a["copy"].as_str().unwrap().to_string();
    assert!(copy.ends_with(".ipynb"), "{copy}");
    // the page's text put into the notebook as it was: its outputs too
    let kept = std::fs::read_to_string(s.file(&copy)).unwrap();
    assert_eq!(kept, notebook("2").replace("x = 1", "x = 'there'"));
}

#[tokio::test]
async fn the_journal_a_restart_and_a_kill_between_journal_and_save() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let file = library.path().join("n.ipynb");
    let f0 = notebook("2");
    std::fs::write(&file, &f0).unwrap();
    let (mut server, addr) = spawn_server(library.path(), data.path(), 0);
    let mut c = Client::connect_to(addr).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    // typed: a source, and fences Jupytext's text would not have
    let typed = text.replace(
        "```python\nx = 1\nprint(x + 1)\n```",
        "````python\nx = 5\nprint(x + 1)\n````",
    );
    let nb0 = Notebook::read(f0.clone().into_bytes()).unwrap();
    let f1 = String::from_utf8(nb0.with_text(&typed).unwrap().notebook.into_bytes()).unwrap();
    // (Jupytext would write that file's text otherwise: what is kept is
    // the person's)
    assert_ne!(
        Notebook::read(f1.clone().into_bytes()).unwrap().text(),
        typed
    );
    let changes = serde_json::to_value(panda_core::merge::changes(&text, &typed)).unwrap();
    push(&mut c, "n.ipynb", 0, changes).await;
    // acknowledged, not yet saved (a notebook waits for a pause): killed
    server.kill();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), f0);
    let (mut server, addr) = spawn_server(library.path(), data.path(), 0);
    let mut c = Client::connect_to(addr).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    // the journal had it: the person's text, as typed (not as Jupytext
    // would write it again)
    assert_eq!(a["text"], typed.as_str());
    assert_eq!(a["version"], 1);
    c.saved_after(0).await;
    assert_eq!(std::fs::read_to_string(&file).unwrap(), f1);
    // a kill between the journal and the save: the save of the base was
    // recorded, the file still holds what it held before it
    server.kill();
    std::fs::write(&file, &f0).unwrap();
    let (_server, addr) = spawn_server(library.path(), data.path(), 0);
    let mut c = Client::connect_to(addr).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    assert_eq!(a["text"], typed.as_str());
    // the save was finished: the file holds it, nothing taken for a
    // change from outside
    assert_eq!(std::fs::read_to_string(&file).unwrap(), f1);
    let v = c.request(json!({"t": "versions", "path": "n.ipynb"})).await;
    let origins: Vec<&str> = v["versions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["origin"].as_str().unwrap())
        .collect();
    assert_eq!(origins, ["saved", "opened"], "{v}");
}

/// `notebook(stdout)` with an image of `len` base64 characters that look
/// random (as a real image's do): a notebook the history keeps in pieces
/// when `len` is above 256 KB.
fn large_notebook(stdout: &str, len: usize) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let image: String = (0..len / 4 * 4)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            char::from(A[(x % 64) as usize])
        })
        .collect();
    notebook(stdout).replace(PNG, &image)
}

/// A notebook of 1.2 MB, whose file the history keeps in pieces (DESIGN,
/// "The history database"), through the journal, a kill before the save,
/// a restart, a save, a kill between the journal and the save, a restart,
/// a restore and the Git export: every version and the journal's file
/// read back byte for byte from their pieces.
#[tokio::test]
async fn a_large_notebook_kept_in_pieces_through_kills_and_restarts() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let file = library.path().join("n.ipynb");
    let f0 = large_notebook("2", 1_200_000);
    assert!(f0.len() > panda_core::history::WHOLE_MAX * 4);
    std::fs::write(&file, &f0).unwrap();
    let (mut server, addr) = spawn_server(library.path(), data.path(), 0);
    let mut c = Client::connect_to(addr).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    push(&mut c, "n.ipynb", 0, replace(&text, "x = 1", "x = 5")).await;
    // acknowledged, not yet saved: killed
    server.kill();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), f0);
    let typed = text.replace("x = 1", "x = 5");
    let f1 = String::from_utf8(
        Notebook::read(f0.clone().into_bytes())
            .unwrap()
            .with_text(&typed)
            .unwrap()
            .notebook
            .into_bytes(),
    )
    .unwrap();
    let (mut server, addr) = spawn_server(library.path(), data.path(), 0);
    let mut c = Client::connect_to(addr).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    // the journal's text, replayed on its file (read from its pieces)
    assert_eq!(a["text"], typed.as_str());
    c.saved_after(0).await;
    assert_eq!(std::fs::read_to_string(&file).unwrap(), f1);
    // a kill between the journal and the save: the file put back as it
    // was before the save, which the restart finishes
    server.kill();
    std::fs::write(&file, &f0).unwrap();
    let (_server, addr) = spawn_server(library.path(), data.path(), 0);
    let mut c = Client::connect_to(addr).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    assert_eq!(a["text"], typed.as_str());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), f1);
    let v = c.request(json!({"t": "versions", "path": "n.ipynb"})).await;
    let versions = v["versions"].as_array().unwrap().clone();
    let origins: Vec<&str> = versions
        .iter()
        .map(|v| v["origin"].as_str().unwrap())
        .collect();
    assert_eq!(origins, ["saved", "opened"], "{v}");
    assert_eq!(versions[1]["size"], f0.len());
    let f = c
        .request(json!({"t": "fetch", "path": "n.ipynb", "n": versions[1]["n"]}))
        .await;
    assert_eq!(f["text"], text.as_str());
    // the database holds them in pieces, and gives the bytes exactly
    let db = data_history(data.path(), library.path());
    {
        let h = panda_core::history::History::open_read_only(&db).unwrap();
        let sizes = h.sizes().unwrap();
        assert!(sizes.pieces > 0, "{sizes:?}");
        assert!(sizes.text_bytes < 100_000, "{sizes:?}");
        let mut held = Vec::new();
        h.each_version(|v| -> Result<(), panda_core::history::Error> {
            held.push(v.bytes.to_vec());
            Ok(())
        })
        .unwrap();
        assert!(held == [f0.as_bytes().to_vec(), f1.as_bytes().to_vec()]);
    }
    // restored: the file is the first version's bytes exactly
    let r = c
        .request(json!({"t": "restore", "path": "n.ipynb", "n": versions[1]["n"]}))
        .await;
    assert_eq!(r["t"], "ok", "{r}");
    file_becomes(&file, f0.as_bytes()).await;
}

#[tokio::test]
async fn the_history_holds_the_files_bytes_and_restores_them() {
    let s = start().await;
    let f0 = notebook("2");
    std::fs::write(s.file("n.ipynb"), &f0).unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    push(&mut c, "n.ipynb", 0, replace(&text, "x = 1", "x = 7")).await;
    c.saved_after(0).await;
    let f1 = std::fs::read_to_string(s.file("n.ipynb")).unwrap();
    let v = c.request(json!({"t": "versions", "path": "n.ipynb"})).await;
    let versions = v["versions"].as_array().unwrap().clone();
    assert_eq!(versions.len(), 2, "{v}");
    assert_eq!(versions[0]["origin"], "saved");
    assert_eq!(versions[0]["size"], f1.len());
    assert_eq!(versions[1]["origin"], "opened");
    assert_eq!(versions[1]["size"], f0.len());
    // a version's text is the notebook's text of its bytes
    let f = c
        .request(json!({"t": "fetch", "path": "n.ipynb", "n": versions[1]["n"]}))
        .await;
    assert_eq!(f["text"], text.as_str());
    // the bytes exactly, as the database holds them and the Git export
    // writes them
    let db = data_history(s.data.path(), s.library.path());
    let h = panda_core::history::History::open_read_only(&db).unwrap();
    let mut held = Vec::new();
    h.each_version(|v| -> Result<(), panda_core::history::Error> {
        if v.path == "n.ipynb" {
            held.push(v.bytes.to_vec());
        }
        Ok(())
    })
    .unwrap();
    assert_eq!(held, [f0.as_bytes().to_vec(), f1.as_bytes().to_vec()]);
    // restored: the file becomes the version's bytes exactly
    let r = c
        .request(json!({"t": "restore", "path": "n.ipynb", "n": versions[1]["n"]}))
        .await;
    assert_eq!(r["t"], "ok", "{r}");
    file_becomes(&s.file("n.ipynb"), f0.as_bytes()).await;
    // a version that is not a notebook (another program broke the file)
    // is refused in words
    std::fs::write(s.file("n.ipynb"), "{not json").unwrap();
    c.wait(|m| m["t"] == "conflict").await;
    let v = c.request(json!({"t": "versions", "path": "n.ipynb"})).await;
    let broken = v["versions"][0]["n"].clone();
    let f = c
        .request(json!({"t": "fetch", "path": "n.ipynb", "n": broken}))
        .await;
    assert_eq!(f["code"], "notebook", "{f}");
    let r = c
        .request(json!({"t": "restore", "path": "n.ipynb", "n": broken}))
        .await;
    assert_eq!(r["code"], "notebook", "{r}");
}

fn data_history(data: &Path, library: &Path) -> std::path::PathBuf {
    let id = panda_core::settings::peek(&panda_core::paths::real(library).unwrap()).id;
    data.join(id).join("history.sqlite")
}

#[tokio::test]
async fn renamed_removed_restored_and_never_another_kind() {
    let s = start().await;
    let f0 = notebook("2");
    std::fs::write(s.file("n.ipynb"), &f0).unwrap();
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    // renamed with no extension: it keeps its own, and stays open
    let a = c
        .request(json!({"t": "rename", "from": "n.ipynb", "to": "run"}))
        .await;
    assert_eq!(a["path"], "run.ipynb", "{a}");
    let m = c.event("renamed").await;
    assert_eq!(m["kind"], "notebook");
    assert_eq!(std::fs::read_to_string(s.file("run.ipynb")).unwrap(), f0);
    // never into another kind, nor a note into a notebook
    for (from, to) in [("run.ipynb", "run.md"), ("a.md", "a.ipynb")] {
        let a = c
            .request(json!({"t": "rename", "from": from, "to": to}))
            .await;
        assert_eq!(a["code"], "bad-name", "{from} {to}: {a}");
    }
    assert!(s.file("run.ipynb").exists() && s.file("a.md").exists());
    // removed: to the trash, in the removals, made again byte for byte
    let a = c.request(json!({"t": "remove", "path": "run.ipynb"})).await;
    let trash = a["trash"].as_str().unwrap().to_string();
    assert_eq!(std::fs::read_to_string(s.file(&trash)).unwrap(), f0);
    let a = c.request(json!({"t": "removals"})).await;
    let n = a["removals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == "run.ipynb")
        .unwrap()["n"]
        .clone();
    let a = c
        .request(json!({"t": "restore", "path": "run.ipynb", "n": n}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    assert_eq!(std::fs::read_to_string(s.file("run.ipynb")).unwrap(), f0);
}

#[tokio::test]
async fn a_copy_as_a_notebook_and_a_new_one() {
    let s = start().await;
    let mut c = Client::connect(&s).await;
    let note = "# A note\n\nSome text.\n\n```python\nprint(1)\n```\n";
    let a = c
        .request(json!({"t": "create", "path": "copy.ipynb", "text": note}))
        .await;
    assert_eq!(a["path"], "copy.ipynb", "{a}");
    let bytes = std::fs::read(s.file("copy.ipynb")).unwrap();
    let j: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(j["nbformat"], 4);
    let kinds: Vec<&str> = j["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["cell_type"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["markdown", "code"], "{j}");
    let a = c.request(json!({"t": "open", "path": "copy.ipynb"})).await;
    assert_eq!(a["kind"], "notebook");
    assert!(
        a["text"]
            .as_str()
            .unwrap()
            .contains("```python\nprint(1)\n```")
    );
    // never over a file
    let a = c
        .request(json!({"t": "create", "path": "copy.ipynb", "text": note}))
        .await;
    assert_eq!(a["code"], "exists", "{a}");
    // a header that cannot be read is said
    let a = c
        .request(json!({"t": "create", "path": "bad.ipynb", "text": "---\njupyter:\n  kernelspec: [\n---\n"}))
        .await;
    assert_eq!(a["code"], "notebook", "{a}");
    assert!(!s.file("bad.ipynb").exists());
    // a new, empty notebook
    let a = c
        .request(json!({"t": "create", "path": "new.ipynb", "text": ""}))
        .await;
    assert_eq!(a["path"], "new.ipynb", "{a}");
    let a = c.request(json!({"t": "open", "path": "new.ipynb"})).await;
    assert_eq!(a["kind"], "notebook", "{a}");
}

#[tokio::test]
async fn a_header_that_cannot_be_read_is_said_once() {
    let s = start().await;
    std::fs::write(s.file("n.ipynb"), notebook("2")).unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    let broken = "display_name: [";
    push(
        &mut c,
        "n.ipynb",
        0,
        replace(&text, "display_name: Python 3", broken),
    )
    .await;
    c.saved_after(0).await;
    let n = c
        .wait(|m| m["t"] == "error" && m["code"] == "notebook")
        .await;
    assert!(
        n["message"]
            .as_str()
            .unwrap()
            .contains("header could not be read"),
        "{n}"
    );
    // typed again with the header still unreadable: not said again
    let typed = text.replace("display_name: Python 3", broken);
    push(&mut c, "n.ipynb", 1, replace(&typed, "y = 2", "y = 3")).await;
    c.saved_after(1).await;
    let again = tokio::time::timeout(
        Duration::from_millis(300),
        c.wait(|m| m["t"] == "error" && m["code"] == "notebook"),
    )
    .await;
    assert!(again.is_err(), "said twice: {again:?}");
    // the metadata is as it was, the cell is saved
    let j: Value =
        serde_json::from_str(&std::fs::read_to_string(s.file("n.ipynb")).unwrap()).unwrap();
    assert_eq!(j["metadata"]["kernelspec"]["name"], "python3");
    assert_eq!(j["cells"][2]["source"], json!(["y = 3"]));
}

#[tokio::test]
async fn search_tables_images_and_the_cap() {
    let s = start().await;
    let nb = notebook("2").replace("Some *text*.", "| a | b |\\n|---|---|\\n| 1 | 2 |");
    std::fs::write(s.file("n.ipynb"), &nb).unwrap();
    let text = Notebook::read(nb.clone().into_bytes())
        .unwrap()
        .text()
        .to_string();
    let mut c = Client::connect(&s).await;
    // found by its text: the line is the editor's
    let a = c.request(json!({"t": "search", "query": "print(x"})).await;
    let hit = &a["hits"][0];
    assert_eq!(hit["path"], "n.ipynb", "{a}");
    let line = text.lines().position(|l| l.contains("print(x")).unwrap() + 1;
    assert_eq!(hit["line"], line);
    // a table in a Markdown cell: the table's helpers work as in a note
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let at = text.find("| 1 |").unwrap();
    let t = c
        .request(json!({"t": "table", "path": "n.ipynb", "version": a["version"], "at": at, "op": {"do": "read"}}))
        .await;
    assert_eq!(t["t"], "ok", "{t}");
    // an image kept beside it, as beside a note
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    let made = s
        .state
        .docs
        .attach("n.ipynb", Some("fig.png"), png)
        .unwrap();
    assert_eq!(made, "fig.png");
    // larger than its cap: not opened, in words
    let big = std::fs::File::create(s.file("big.ipynb")).unwrap();
    big.set_len(panda_core::library::NOTEBOOK_MAX + 1).unwrap();
    let a = c.request(json!({"t": "open", "path": "big.ipynb"})).await;
    assert!(
        a["message"].as_str().unwrap().contains("larger than 64 MB"),
        "{a}"
    );
}

#[tokio::test]
async fn a_notebook_of_crlf_lines_keeps_them() {
    // the file's own formatting (rule 4's, for the JSON: the text has `\n`
    // only) is the library's to keep: every byte not in the edited value
    let s = start().await;
    let crlf = notebook("2").replace('\n', "\r\n");
    std::fs::write(s.file("w.ipynb"), &crlf).unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "w.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    assert!(!text.contains('\r'));
    push(&mut c, "w.ipynb", 0, replace(&text, "x = 1", "x = 9")).await;
    let want = crlf.replace("\"x = 1\\n\"", "\"x = 9\\n\"");
    assert_ne!(want, crlf);
    file_becomes(&s.file("w.ipynb"), want.as_bytes()).await;
}

/// A code cell holding an unclosed `'''` makes the
/// reading take the cells after it into it. An edit inside them is not
/// saved (it would drop the cells after it, and their outputs): nothing
/// is written, the person is told once, in words, and the text is kept;
/// the edit that closes the `'''` is saved, with every cell and output.
#[tokio::test]
async fn an_edit_inside_cells_read_as_one_is_refused_until_repaired() {
    let s = start().await;
    let code = |id: &str, n: u32, src: &str| {
        format!(
            r#"{{"cell_type": "code", "execution_count": {n}, "id": "{id}", "metadata": {{}}, "outputs": [{{"name": "stdout", "output_type": "stream", "text": ["{n}\n"]}}], "source": {src}}}"#
        )
    };
    let bytes = format!(
        r#"{{"cells": [{}, {}, {{"cell_type": "markdown", "id": "md", "metadata": {{}}, "source": ["between"]}}, {}], "metadata": {{"kernelspec": {{"display_name": "Python 3", "language": "python", "name": "python3"}}}}, "nbformat": 4, "nbformat_minor": 5}}
"#,
        code("c1", 1, r#"["x = 1"]"#),
        code("c2", 2, r#"["s = '''\n", "more"]"#),
        code("c4", 4, r#"["y = 2"]"#),
    );
    std::fs::write(s.file("q.ipynb"), &bytes).unwrap();
    let mut c = Client::connect(&s).await;
    let a = c.request(json!({"t": "open", "path": "q.ipynb"})).await;
    let text = a["text"].as_str().unwrap().to_string();
    let v = a["version"].as_u64().unwrap();
    // an edit inside the cells read as one: refused, said once
    push(
        &mut c,
        "q.ipynb",
        v,
        replace(&text, "between", "between, edited"),
    )
    .await;
    let e = c
        .wait(|m| m["t"] == "error" && m["code"] == "notebook")
        .await;
    let words = e["message"].as_str().unwrap();
    assert!(
        words.starts_with("q.ipynb was not saved: Panda reads its cells 2 to 4 as one cell, because cell 2 (\u{201c}s = '''\u{201d})"),
        "{words}"
    );
    assert!(
        words.contains("the notebook on disk is unchanged"),
        "{words}"
    );
    assert!(
        words.ends_with("Your text is kept, and saved at the next change that can be."),
        "{words}"
    );
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(std::fs::read_to_string(s.file("q.ipynb")).unwrap(), bytes);
    // the `'''` closed: saved, every cell and output kept, the edit too
    let typed = text.replace("between", "between, edited");
    push(
        &mut c,
        "q.ipynb",
        v + 1,
        replace(&typed, "more\n```", "more\n'''\n```"),
    )
    .await;
    c.saved_after(v + 1).await;
    let j: Value =
        serde_json::from_str(&std::fs::read_to_string(s.file("q.ipynb")).unwrap()).unwrap();
    let cells = j["cells"].as_array().unwrap();
    let ids: Vec<&str> = cells.iter().map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["c1", "c2", "md", "c4"], "{j}");
    assert_eq!(cells[1]["source"], json!(["s = '''\n", "more\n", "'''"]));
    assert_eq!(cells[2]["source"], json!(["between, edited"]));
    for k in [0, 1, 3] {
        assert_eq!(cells[k]["outputs"].as_array().unwrap().len(), 1, "{j}");
    }
}

/// A notebook of 20 MB (100 code cells, each with an image of 200 KB as
/// base64, and a Markdown cell), in Jupyter's formatting.
fn twenty_mb_notebook() -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut cells = Vec::new();
    for i in 0..100 {
        let image: String = (0..200_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                char::from(A[(x % 64) as usize])
            })
            .collect();
        cells.push(format!(
            "  {{\n   \"cell_type\": \"markdown\",\n   \"id\": \"m{i}\",\n   \"metadata\": {{}},\n   \
             \"source\": [\n    \"## Figure {i}\\n\",\n    \"\\n\",\n    \"What it shows.\"\n   ]\n  }},\n  \
             {{\n   \"cell_type\": \"code\",\n   \"execution_count\": {i},\n   \"id\": \"c{i}\",\n   \
             \"metadata\": {{}},\n   \"outputs\": [\n    {{\n     \"data\": {{\n      \"image/png\": \
             \"{image}\\n\",\n      \"text/plain\": [\n       \"<Figure size 640x480 with 1 Axes>\"\n      \
             ]\n     }},\n     \"metadata\": {{}},\n     \"output_type\": \"display_data\"\n    }}\n   ],\n   \
             \"source\": [\n    \"fig, ax = plt.subplots()\\n\",\n    \"ax.plot(x, y{i})\"\n   ]\n  }}"
        ));
    }
    format!(
        "{{\n \"cells\": [\n{}\n ],\n \"metadata\": {{\n  \"kernelspec\": {{\n   \"display_name\": \
         \"Python 3\",\n   \"language\": \"python\",\n   \"name\": \"python3\"\n  }}\n }},\n \
         \"nbformat\": 4,\n \"nbformat_minor\": 5\n}}\n",
        cells.join(",\n")
    )
}

/// The history's growth when a 20 MB notebook is saved 100 times through
/// the server, one cell's source changed each time (DESIGN, "The history
/// database"; run by hand, about three minutes: each save waits for the
/// notebook's pause):
///
///     cargo build --release -p panda-server
///     PANDA_MEASURE_BIN=$PWD/target/release/panda cargo test --release -p panda-server \
///         --test notebooks -- --ignored --nocapture saved_100_times
///
/// `PANDA_MEASURE_BIN` names the `panda` to measure (an absolute path; another build, such
/// as one of `main` before the pieces); without it, this build's.
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn a_20_mb_notebook_saved_100_times() {
    let bin = std::env::var("PANDA_MEASURE_BIN")
        .unwrap_or_else(|_| env!("CARGO_BIN_EXE_panda").to_string());
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let f0 = twenty_mb_notebook();
    std::fs::write(library.path().join("n.ipynb"), &f0).unwrap();
    let mut child = std::process::Command::new(&bin)
        .args(["serve", library.path().to_str().unwrap(), "--data"])
        .arg(data.path())
        .args(["--port", "0", "--ui", "/nonexistent"])
        .args(["--settings", "/nonexistent/settings.json"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(child.stdout.take().unwrap()),
        &mut line,
    )
    .unwrap();
    let addr: std::net::SocketAddr = line
        .rsplit("http://")
        .next()
        .unwrap()
        .trim()
        .trim_end_matches('/')
        .parse()
        .unwrap();
    let mut server = Running(child);
    let db = data_history(data.path(), library.path());
    let size = || {
        let h = panda_core::history::History::open_read_only(&db).unwrap();
        h.sizes().unwrap().file_bytes
    };
    let mut c = Client::connect_to(addr).await;
    let a = c.request(json!({"t": "open", "path": "n.ipynb"})).await;
    let mut text = a["text"].as_str().unwrap().to_string();
    let start = size();
    let t = std::time::Instant::now();
    for i in 0..100u64 {
        let (from, to) = (format!("ax.plot(x, y{i})"), format!("ax.plot(x, y{i} * 2)"));
        push(&mut c, "n.ipynb", i, replace(&text, &from, &to)).await;
        text = text.replacen(&from, &to, 1);
        c.saved_after(i).await;
    }
    let elapsed = t.elapsed();
    let end = size();
    server.kill();
    let file = std::fs::read(library.path().join("n.ipynb")).unwrap();
    println!(
        "{bin}: a notebook of {:.1} MB ({:.1} MB after), its history {:.1} MB after it was \
         opened, {:.1} MB after 100 saves: {:.1} MB more, {:.1} KB a save; {:.1} s in all",
        f0.len() as f64 / 1e6,
        file.len() as f64 / 1e6,
        start as f64 / 1e6,
        end as f64 / 1e6,
        (end - start) as f64 / 1e6,
        (end - start) as f64 / 100.0 / 1e3,
        elapsed.as_secs_f64(),
    );
}

/// A notebook of outputs that bring their own scripts (DESIGN, "Live
/// outputs"): a loader in the shape of bokeh's (JavaScript), the plotly
/// `notebook` renderer's library (HTML of scripts only), a plot (an
/// element and JavaScript), a table with a handler, a plain table, a
/// stream, an image.
fn scripts_notebook() -> String {
    let cell = |id: &str, outputs: Value| json!({"cell_type": "code", "execution_count": 1, "id": id, "metadata": {}, "outputs": outputs, "source": ["x"]});
    let output = |data: Value| json!({"data": data, "metadata": {}, "output_type": "display_data"});
    serde_json::to_string_pretty(&json!({
        "cells": [
            {"cell_type": "markdown", "id": "aa11", "metadata": {}, "source": ["# Scripts"]},
            cell("bb22", json!([
                output(json!({"text/html": ["<div>Loading ...</div>"]})),
                output(json!({"application/javascript": ["load('lib');"], "application/vnd.bokehjs_load.v0+json": ""})),
            ])),
            cell("cc33", json!([output(json!({"text/html": ["<script>\n", "window.Lib = 1;</script>\n", "<style>x{}</style>"]}))])),
            cell("dd44", json!([
                output(json!({"text/html": ["<div id=\"p\"></div>"]})),
                output(json!({"application/javascript": ["Lib.draw('p')"]})),
                {"name": "stdout", "output_type": "stream", "text": ["drawn\n"]},
                output(json!({"image/png": PNG, "text/plain": ["<Figure>"]})),
            ])),
            cell("ee55", json!([output(json!({"text/html": ["<table onclick=\"x()\"><tr><td>1</td></tr></table>"]}))])),
            cell("ff66", json!([output(json!({"text/html": ["<table><tr><td>on=1 onx</td></tr></table>"]}))])),
        ],
        "metadata": {},
        "nbformat": 4,
        "nbformat_minor": 5
    }))
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cells_own_scripts_are_served_live_only_in_a_trusted_library() {
    let s = start().await;
    let text = scripts_notebook();
    std::fs::write(s.file("s.ipynb"), &text).unwrap();
    let nb = Notebook::read(text.clone().into_bytes()).unwrap();
    let hash = |cell: usize, o: usize| nb.outputs(cell).unwrap().outputs[o].hash.clone();
    let mut c = Client::connect(&s).await;
    c.request(json!({"t": "open", "path": "s.ipynb"})).await;
    let outputs = c.wait(|m| m["t"] == "outputs").await;
    let scripts = |h: &str| {
        outputs["outputs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["hash"] == h)
            .map(|x| x["scripts"] == true)
            .unwrap()
    };
    // which outputs bring their own scripts
    assert!(!scripts(&hash(1, 0)));
    assert!(scripts(&hash(1, 1)));
    assert!(scripts(&hash(2, 0)));
    assert!(scripts(&hash(3, 1)));
    assert!(scripts(&hash(4, 0)));
    assert!(!scripts(&hash(5, 0)));
    // the preview: a cell's place to open it live, nothing of the script
    // run or said as "not shown"
    let r = c
        .wait(|m| m["t"] == "rendered" && m["path"] == "s.ipynb")
        .await;
    let html = r["html"].as_str().unwrap();
    for (cell, o) in [(1, 1), (2, 0), (3, 1), (4, 0)] {
        let place = format!(
            "data-panda-live=\"{cell}\" data-panda-hash=\"{}\"",
            hash(cell, o)
        );
        assert!(html.contains(&place), "{place}: {html}");
    }
    assert_eq!(html.matches("data-panda-live").count(), 4, "{html}");
    assert!(
        !html.contains("application/javascript: not shown"),
        "{html}"
    );
    let address = |cell: usize, h: &str| format!("/live/s.ipynb?cell={cell}&hash={h}");
    // restricted (a new library): refused, in words, before anything
    let (status, answer) = http_get(s.addr, &address(3, &hash(3, 1)), &[]).await;
    assert_eq!(status, 403, "{answer}");
    assert!(answer.contains("\"code\":\"restricted\""), "{answer}");
    assert!(!answer.contains("Lib.draw"), "{answer}");
    // trusted: the loaders of the cells before, then the cell's outputs
    c.trust().await;
    let (status, answer) = http_get(s.addr, &address(3, &hash(3, 1)), &[]).await;
    assert_eq!(status, 200, "{answer}");
    let lower = answer.to_ascii_lowercase();
    for header in [
        "content-type: application/json",
        "cache-control: no-store",
        "content-security-policy: sandbox",
        "x-content-type-options: nosniff",
    ] {
        assert!(lower.contains(header), "{header}: {answer}");
    }
    let body: Value = serde_json::from_str(answer.split("\r\n\r\n").nth(1).unwrap()).unwrap();
    assert_eq!(
        body["before"],
        json!([
            {"mime": "application/javascript", "text": "load('lib');"},
            {"mime": "text/html", "text": "<script>\nwindow.Lib = 1;</script>\n<style>x{}</style>"},
        ]),
        "{body}"
    );
    assert_eq!(
        body["outputs"],
        json!([
            {"mime": "text/html", "text": "<div id=\"p\"></div>"},
            {"mime": "application/javascript", "text": "Lib.draw('p')"},
            {"mime": "text/plain", "text": "drawn\n"},
            {"mime": "image/png", "text": PNG},
        ]),
        "{body}"
    );
    // the first cell: nothing before it
    let (status, answer) = http_get(s.addr, &address(1, &hash(1, 1)), &[]).await;
    assert_eq!(status, 200, "{answer}");
    assert!(answer.contains("\"before\":[]"), "{answer}");
    // refused: an output without scripts, another cell's hash, a cell that
    // is not code, a notebook not open, a request of another document,
    // paths out of the library
    for (path, headers, want) in [
        (address(5, &hash(5, 0)), vec![], 404),
        (address(4, &hash(3, 1)), vec![], 404),
        (address(0, &hash(3, 1)), vec![], 404),
        (address(99, &hash(3, 1)), vec![], 404),
        (
            format!("/live/missing.ipynb?cell=3&hash={}", hash(3, 1)),
            vec![],
            404,
        ),
        (
            address(3, &hash(3, 1)),
            vec![("Sec-Fetch-Site", "cross-site")],
            403,
        ),
        (
            address(3, &hash(3, 1)),
            vec![("Sec-Fetch-Site", "same-site")],
            403,
        ),
        (
            format!("/live/../x.ipynb?cell=3&hash={}", hash(3, 1)),
            vec![],
            404,
        ),
        ("/live/s.ipynb?cell=x&hash=y".to_string(), vec![], 404),
    ] {
        let (got, answer) = http_get(s.addr, &path, &headers).await;
        assert!(
            got == want || (want == 404 && got == 403),
            "{path} {headers:?}: {got} {answer}"
        );
        assert!(!answer.contains("Lib.draw"), "{path}");
    }
    // a page's own fetch says so: answered
    let (status, _) = http_get(
        s.addr,
        &address(3, &hash(3, 1)),
        &[("Sec-Fetch-Site", "same-origin")],
    )
    .await;
    assert_eq!(status, 200);
    // restricted again: refused again
    let a = c.request(json!({"t": "trust", "trusted": false})).await;
    assert_eq!(a["t"], "ok", "{a}");
    let (status, _) = http_get(s.addr, &address(3, &hash(3, 1)), &[]).await;
    assert_eq!(status, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cell_too_large_to_open_live_says_its_size() {
    let s = start().await;
    let big = "x".repeat(panda_core::notebook::LIVE_MAX + 10);
    let cell = |id: &str, outputs: Value| json!({"cell_type": "code", "execution_count": 1, "id": id, "metadata": {}, "outputs": outputs, "source": ["x"]});
    let output = |data: Value| json!({"data": data, "metadata": {}, "output_type": "display_data"});
    let text = serde_json::to_string(&json!({
        "cells": [
            cell("aa11", json!([output(json!({"application/javascript": [format!("var s = '{big}';")]}))])),
            cell("bb22", json!([output(json!({"application/javascript": ["draw()"]}))])),
        ],
        "metadata": {}, "nbformat": 4, "nbformat_minor": 5
    }))
    .unwrap();
    std::fs::write(s.file("big.ipynb"), &text).unwrap();
    let nb = Notebook::read(text.clone().into_bytes()).unwrap();
    let h = nb.outputs(1).unwrap().outputs[0].hash.clone();
    let mut c = Client::connect(&s).await;
    c.trust().await;
    c.request(json!({"t": "open", "path": "big.ipynb"})).await;
    let (status, answer) = http_get(s.addr, &format!("/live/big.ipynb?cell=1&hash={h}"), &[]).await;
    assert_eq!(status, 413, "{}", &answer[..300.min(answer.len())]);
    assert!(answer.contains("\"code\":\"large\""));
    assert!(answer.contains(&format!("\"max\":{}", panda_core::notebook::LIVE_MAX)));
}

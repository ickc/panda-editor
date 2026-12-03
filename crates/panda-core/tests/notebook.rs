//! Notebooks against Jupytext itself: the fixtures in `tests/notebook/`
//! (made by `make.py` there, with Jupytext 1.19.7; README.md has the
//! command) are made-up notebooks, Jupytext's text for each, its
//! `--update` of each notebook from edited texts, and its `--to ipynb` of
//! each text. Every disagreement is listed here with its reason; a new
//! one fails.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use panda_core::notebook::{Notebook, NotebookError, text_to_ipynb};
use serde_json::Value;

fn cases() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/notebook/cases")
}

fn names() -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(cases())
        .unwrap()
        .filter_map(|e| {
            let p = e.unwrap().path();
            (p.extension()? == "ipynb")
                .then(|| p.file_stem().unwrap().to_string_lossy().into_owned())
        })
        .collect();
    v.sort();
    v
}

fn first_difference(a: &str, b: &str) -> String {
    for (i, (x, y)) in a.lines().zip(b.lines()).enumerate() {
        if x != y {
            return format!("line {}: {x:?} != {y:?}", i + 1);
        }
    }
    format!("lengths {} != {}", a.lines().count(), b.lines().count())
}

/// Jupytext's text without the header's `jupytext_version` line.
fn without_tool_version(text: &str) -> String {
    let line = "      jupytext_version: 1.19.7\n";
    match text.find(line) {
        // (the header begins the text, in a comment when it is hidden)
        Some(at) if text.starts_with("---\n") || text.starts_with("<!--\n") => {
            let mut s = text.to_string();
            s.replace_range(at..at + line.len(), "");
            s
        }
        _ => text.to_string(),
    }
}

/// The fixtures whose text Panda writes otherwise than Jupytext, on
/// purpose (DESIGN.md, "Where Panda differs from Jupytext"): Jupytext's
/// text of them does not read back as the notebook.
const TEXT_DIFFERS: &[(&str, &str)] = &[
    (
        "blank_lines",
        "a Markdown cell beginning with a blank line is written in a region (Jupytext's reading takes the blank line for those between cells)",
    ),
    (
        "magics",
        "a magic marked `# escape` is written as it is (Jupytext comments it, and its reader never takes the comment off)",
    ),
    (
        "random_22",
        "a raw cell keeps its first line `%%bash` (Jupytext takes it for the cell's language, which `<!-- #raw -->` cannot carry, and drops it)",
    ),
];

#[test]
fn the_text_is_jupytexts() {
    let mut agree = 0;
    let mut bad = Vec::new();
    for name in names() {
        let bytes = fs::read(cases().join(format!("{name}.ipynb"))).unwrap();
        let want = fs::read_to_string(cases().join(format!("{name}.md"))).unwrap();
        let nb = Notebook::read(bytes.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        let differs = TEXT_DIFFERS.iter().any(|(n, _)| *n == name);
        // Jupytext's text but for the one line Panda does not write (its
        // tool's version: `jupytext::JUPYTEXT_VERSION`)
        if (nb.text() == without_tool_version(&want)) != differs {
            agree += 1;
        } else if differs {
            bad.push(format!(
                "{name}: the same as Jupytext's, listed as differing"
            ));
        } else {
            bad.push(format!(
                "{name}: {}",
                first_difference(nb.text(), &without_tool_version(&want))
            ));
        }
        // the unedited text, and Jupytext's own (where it is Panda's),
        // give the file back
        assert_eq!(
            nb.with_text(nb.text()).unwrap().notebook.bytes(),
            &bytes[..],
            "{name}"
        );
        if differs {
            continue;
        }
        match nb.with_text(&want) {
            Ok(back) if back.notebook.bytes() == &bytes[..] => {}
            _ => bad.push(format!("{name}: Jupytext's text put back is not the file")),
        }
    }
    eprintln!(
        "texts: {agree} as expected ({} of them differ from Jupytext's on purpose)",
        TEXT_DIFFERS.len()
    );
    assert!(
        bad.is_empty(),
        "texts that differ from Jupytext's:\n{}",
        bad.join("\n")
    );
}

/// A notebook's JSON, read for comparing: cells by their parts.
fn json(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap()
}

fn joined(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(|x| x.as_str().unwrap_or("")).collect(),
        _ => String::new(),
    }
}

/// What differs between Panda's notebook and Jupytext's, as short
/// reasons (ignoring a new cell's identifier, random in both).
fn differences(original: &Value, panda: &Value, jupytext: &Value) -> Vec<String> {
    let mut out = Vec::new();
    let ids: Vec<&str> = original["cells"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c["id"].as_str())
        .collect();
    let (p, j) = (
        panda["cells"].as_array().unwrap(),
        jupytext["cells"].as_array().unwrap(),
    );
    if p.len() != j.len() {
        out.push(format!("cells: {} != {}", p.len(), j.len()));
        return out;
    }
    for (k, (pc, jc)) in p.iter().zip(j).enumerate() {
        if pc["cell_type"] != jc["cell_type"] || joined(&pc["source"]) != joined(&jc["source"]) {
            out.push(format!("cell {k}: source"));
            continue;
        }
        let (pid, jid) = (pc["id"].as_str(), jc["id"].as_str());
        let kept = |id: Option<&str>| id.is_some_and(|i| ids.contains(&i));
        if (kept(pid) || kept(jid)) && pid != jid {
            out.push(format!("cell {k}: id {pid:?} != {jid:?}"));
        }
        if pc["outputs"] != jc["outputs"] || pc["execution_count"] != jc["execution_count"] {
            out.push(format!("cell {k}: outputs"));
        }
        let strip = |m: &Value| -> BTreeMap<String, Value> {
            m.as_object()
                .map(|o| {
                    o.iter()
                        .filter(|(k, _)| *k != "lines_to_next_cell")
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect()
                })
                .unwrap_or_default()
        };
        if strip(&pc["metadata"]) != strip(&jc["metadata"]) {
            out.push(format!(
                "cell {k}: metadata {} != {}",
                pc["metadata"], jc["metadata"]
            ));
        } else if pc["metadata"] != jc["metadata"] {
            out.push("lines_to_next_cell".into());
        }
    }
    // the keys of the `jupytext` section Jupytext's reader sets from what
    // it read, where Panda left the notebook's as they were
    let reader_keys = [
        "main_language",
        "cell_metadata_filter",
        "notebook_metadata_filter",
        "cell_metadata_json",
    ];
    let strip_nb = |m: &Value| -> Value {
        let mut m = m.clone();
        if let Some(j) = m.get_mut("jupytext").and_then(Value::as_object_mut) {
            for k in reader_keys {
                if panda["metadata"]["jupytext"][k] == original["metadata"]["jupytext"][k] {
                    j.remove(k);
                }
            }
            if j.is_empty() {
                m.as_object_mut().unwrap().remove("jupytext");
            }
        }
        m
    };
    if strip_nb(&panda["metadata"]) != strip_nb(&jupytext["metadata"]) {
        out.push(format!(
            "metadata {} != {}",
            panda["metadata"], jupytext["metadata"]
        ));
    } else if panda["metadata"] != jupytext["metadata"] {
        out.push("jupytext section".into());
    }
    out
}

/// The disagreements with `jupytext --update`, by reason: each is
/// explained in DESIGN.md ("Notebooks: the text and the file").
fn known(reason: &str) -> Option<&'static str> {
    if reason == "jupytext section" {
        return Some(
            "Jupytext's reader sets keys of the `jupytext` section from what it read (`main_language` for a notebook without a kernel's language, the filters with the keys a text shows); Panda writes only what the text changed",
        );
    }
    if reason.ends_with("metadata {\"tags\":[\"changed\"]} != {\"tags\":[]}") {
        return Some(
            "Jupytext's `--update` keeps a notebook's empty `tags` over the text's (its filter hides empty tags, then puts them back); Panda takes the text's",
        );
    }
    if reason == "lines_to_next_cell" {
        return Some(
            "Jupytext records unusual blank lines as `lines_to_next_cell`; Panda does not write Jupytext's own keys",
        );
    }
    None
}

#[test]
fn updates_agree_with_jupytext() {
    let dir = cases().join("update");
    let mut bases: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| {
            let p = e.unwrap().path();
            (p.extension()? == "md").then(|| p.file_stem().unwrap().to_string_lossy().into_owned())
        })
        .collect();
    bases.sort();
    let (mut exact, mut explained) = (0, BTreeMap::<&str, usize>::new());
    let (mut compared, mut not_comparable) = (0, Vec::new());
    let mut bytes_same = 0;
    let mut bad = Vec::new();
    let mut refused = Vec::new();
    for base in &bases {
        let name = base.rsplit_once('.').unwrap().0;
        let original = fs::read(cases().join(format!("{name}.ipynb"))).unwrap();
        let text = fs::read_to_string(dir.join(format!("{base}.md"))).unwrap();
        let theirs = fs::read(dir.join(format!("{base}.ipynb"))).unwrap();
        let nb = Notebook::read(original.clone()).unwrap();
        // Jupytext's own round trip of the notebook (`fromtext/`: its
        // `--to ipynb` of its own text): when it changes cells, `--update`
        // changes them too, and Panda by design does not
        let round = json(&fs::read(cases().join(format!("fromtext/{name}.ipynb"))).unwrap());
        let round = round["cells"].as_array().unwrap();
        let faithful = round.len() == nb.len()
            && round.iter().enumerate().all(|(i, c)| {
                nb.cell(i).is_some_and(|(k, src)| {
                    c["cell_type"].as_str() == Some(k.name()) && joined(&c["source"]) == src
                })
            });
        let ours = match nb.with_text(&text) {
            Ok(ours) => ours,
            // an edit inside cells the reading merges, which `--update`
            // merges into one: refused, and only
            // in a notebook Jupytext does not read back
            Err(e @ NotebookError::Misread { .. }) if !faithful => {
                refused.push(format!("{base} ({e})"));
                continue;
            }
            Err(e) => panic!("{base}: {e}"),
        };
        if !faithful {
            if !not_comparable.contains(&name) {
                not_comparable.push(name);
            }
            continue;
        }
        compared += 1;
        let diffs = differences(
            &json(&original),
            &json(ours.notebook.bytes()),
            &json(&theirs),
        );
        if diffs.is_empty() {
            exact += 1;
            // and byte for byte, new cells' identifiers aside (Panda's
            // splice writes as nbformat wrote these files)
            let (p, j) = (json(ours.notebook.bytes()), json(&theirs));
            let mut theirs_text = String::from_utf8(theirs.clone()).unwrap();
            for (pc, jc) in p["cells"]
                .as_array()
                .unwrap()
                .iter()
                .zip(j["cells"].as_array().unwrap())
            {
                if let (Some(pi), Some(ji)) = (pc["id"].as_str(), jc["id"].as_str())
                    && pi != ji
                {
                    theirs_text = theirs_text
                        .replace(&format!("\"id\": \"{ji}\""), &format!("\"id\": \"{pi}\""));
                }
            }
            if theirs_text.as_bytes() == ours.notebook.bytes() {
                bytes_same += 1;
            } else {
                bad.push(format!("{base}: the same cells, other bytes"));
            }
            continue;
        }
        let mut all_known = true;
        for d in &diffs {
            match known(d) {
                Some(why) => *explained.entry(why).or_default() += 1,
                None => all_known = false,
            }
        }
        if !all_known {
            bad.push(format!("{base}: {}", diffs.join("; ")));
        }
    }
    eprintln!(
        "updates: {} cases; {} of notebooks Jupytext's own round trip keeps: {compared}, {exact} agree exactly",
        bases.len(),
        bases.len() - (bases.len() - compared)
    );
    eprintln!("  byte for byte the same file (new cells' identifiers aside): {bytes_same}");
    eprintln!(
        "  not compared (Jupytext's round trip changes them): {}",
        not_comparable.join(", ")
    );
    for (why, n) in &explained {
        eprintln!("  {n} x {why}");
    }
    eprintln!("  refused: {}", refused.join(", "));
    // (29 of the 193 edits on notebooks Jupytext does not read back, each
    // inside or next to cells the reading merges; put back before, most
    // gave fewer cells than the edit meant: `quotes.edit` 4 cells for 1)
    assert_eq!(refused.len(), 29, "{refused:?}");
    assert!(
        bad.is_empty(),
        "{} updates disagree:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// The texts Panda reads otherwise than Jupytext, on purpose: a code cell
/// whose string is left open, where Jupytext takes the closing fence for
/// code.
const FROM_TEXT_DIFFERS: &[(&str, &str)] = &[
    (
        "quotes",
        "the last cell's closing fence, after an open `'''`",
    ),
    (
        "random_14",
        "the last cell's closing fence, after an open `'''`",
    ),
];

#[test]
fn texts_to_notebooks_agree_with_jupytext() {
    let dir = cases().join("fromtext");
    let mut agree = 0;
    let mut bad = Vec::new();
    for name in names() {
        let text = fs::read_to_string(dir.join(format!("{name}.md"))).unwrap();
        let theirs = json(&fs::read(dir.join(format!("{name}.ipynb"))).unwrap());
        let ours = json(&text_to_ipynb(&text).unwrap());
        let strip_ids = |v: &Value| {
            let mut v = v.clone();
            for c in v["cells"].as_array_mut().unwrap() {
                c.as_object_mut().unwrap().remove("id");
            }
            v
        };
        let differs = FROM_TEXT_DIFFERS.iter().any(|(n, _)| *n == name);
        if (strip_ids(&ours) == strip_ids(&theirs)) != differs {
            agree += 1;
        } else if differs {
            bad.push(format!(
                "{name}: the same as Jupytext's, listed as differing"
            ));
        } else {
            bad.push(format!(
                "{name}:\n ours {}\n theirs {}",
                strip_ids(&ours),
                strip_ids(&theirs)
            ));
        }
    }
    eprintln!(
        "texts to notebooks: {agree} as expected ({} of them read otherwise than `jupytext --to ipynb`, on purpose)",
        FROM_TEXT_DIFFERS.len()
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

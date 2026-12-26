//! Writes the blocks that a preview's filters changed as HTML (DESIGN,
//! "Filters in the preview"). The page's sealed frame runs it, as it runs
//! the filters, on what they gave (ui/frame/note-worker.js).
//!
//!     panda-pieces MARK < DOCUMENT > PIECES
//!     panda-pieces --notes < NOTES > HTML
//!
//! The document is pandoc's JSON. Before each piece in it is a raw block of
//! the format MARK whose text is how many footnotes come before the piece.
//! The pieces are a JSON list of `{"html": "...", "notes": ["...", ...]}`:
//! the notes' bodies, all of which, a JSON list, `--notes` makes the end of
//! the page of.

use std::io::{Read, Write};

use pandadown::panir::{self, Block};

fn main() {
    let mark = std::env::args().nth(1).unwrap_or_default();
    let mut input = String::new();
    let made = match std::io::stdin().read_to_string(&mut input) {
        Ok(_) if mark == "--notes" => notes(&input),
        Ok(_) => pieces(&input, &mark),
        Err(e) => Err(e.to_string()),
    };
    let wrote = made
        .and_then(|out| (std::io::stdout().write_all(out.as_bytes())).map_err(|e| e.to_string()));
    if let Err(e) = wrote {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn notes(input: &str) -> Result<String, String> {
    let notes: Vec<String> = serde_json::from_str(input).map_err(|e| e.to_string())?;
    Ok(pandadown::to_html_notes(&notes))
}

fn pieces(input: &str, mark: &str) -> Result<String, String> {
    let doc = panir::from_str(input).map_err(|e| e.to_string())?;
    let mut out = String::from("[");
    let mut rest = doc.blocks.as_slice();
    while let Some((first, after)) = rest.split_first() {
        let before = marked(first, mark).ok_or("no mark before the first block")?;
        let n = (after.iter())
            .position(|b| marked(b, mark).is_some())
            .unwrap_or(after.len());
        let piece = pandadown::to_html_piece(&after[..n], before);
        if out.len() > 1 {
            out.push(',');
        }
        out.push_str(&serde_json::json!({"html": piece.html, "notes": piece.notes}).to_string());
        rest = &after[n..];
    }
    out.push(']');
    Ok(out)
}

/// How many footnotes come before the piece that `b` is the mark of.
fn marked(b: &Block, mark: &str) -> Option<usize> {
    match b {
        Block::RawBlock(raw) if raw.format.as_str() == mark => raw.text.parse().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn each_piece_alone() {
        let text = "# One\n\na^[b] c^[d]\n\ne\n";
        let opts = pandadown::Options::new(pandadown::Extensions::PFM);
        let json = pandadown::panir::to_string(&pandadown::parse_with(text, &opts));
        let i = json.find("\"blocks\":[").unwrap() + 10;
        let mark = |n: usize| format!("{{\"t\":\"RawBlock\",\"c\":[\"m\",\"{n}\"]}}");
        let doc = format!("{}{},{},{}", &json[..i], mark(0), mark(3), &json[i..]);
        let out = super::pieces(&doc, "m").unwrap();
        let out: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(out[0], serde_json::json!({"html": "", "notes": []}));
        let html = out[1]["html"].as_str().unwrap();
        assert!(html.contains("<h1") && html.contains("#fn5") && !html.contains("#fn3"));
        assert_eq!(out[1]["notes"].as_array().unwrap().len(), 2);
        let end = super::notes(&out[1]["notes"].to_string()).unwrap();
        assert!(end.contains("id=\"fn2\"") && end.contains("<p>d"), "{end}");
        assert_eq!(super::notes("[]").unwrap(), "");
        assert!(super::pieces(&json, "m").is_err());
    }
}

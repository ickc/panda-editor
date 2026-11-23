//! The preview: pandadown reads the text in the vault's format (pfm,
//! pandoc's markdown on CommonMark's rules, by default; the settings file
//! can name another, with extensions) and writes pandoc's HTML.

pub use pandadown::Extensions;
use pandadown::Options;

/// The format every vault reads unless its settings say otherwise.
pub const DEFAULT_FORMAT: &str = "pfm";

/// The extensions of a format as pandadown names it (`pfm`,
/// `pfm+wikilinks_title_after_pipe`, `gfm-autolink_bare_uris`...), or why
/// pandadown refuses it.
pub fn extensions(format: &str) -> Result<Extensions, String> {
    Extensions::from_format(format).map_err(|e| e.to_string())
}

/// The extensions of the default format.
pub fn default_extensions() -> Extensions {
    // "pfm" is pandadown's own name: it cannot be refused
    Extensions::from_format(DEFAULT_FORMAT).unwrap_or(Extensions::COMMONMARK_X)
}

/// pandoc's HTML for `text` (`pandoc -f markdown -t html5`, as pandadown
/// gives it: DESIGN.md, decision 2), and where its top-level blocks came
/// from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    pub html: String,
    /// `rendered`'s `blocks` (DESIGN.md, protocol 0): for each piece of
    /// `html` in turn (a top-level block's, then the end's), its length in
    /// UTF-16 code units and its lines in the text (counted from 1, the
    /// text's own lines: it has `\n` only), as two small numbers: how far
    /// its first line is past the last line of the piece before (0 before
    /// the first), and how many lines it has after its first; `0, 0` for a
    /// piece that has no lines (the end: the footnotes).
    pub blocks: Vec<u32>,
}

pub fn render(text: &str, extensions: Extensions) -> Rendered {
    let pieces = pandadown::markdown_to_html_blocks(text, &Options::new(extensions));
    let mut out = Rendered {
        html: String::with_capacity(pieces.iter().map(|p| p.html.len()).sum()),
        blocks: Vec::with_capacity(3 * pieces.len()),
    };
    // (a document of more than 4 G lines or characters cannot be opened:
    // the protocol's numbers are those of a JavaScript string)
    let n = |x: usize| u32::try_from(x).unwrap_or(u32::MAX);
    // (pandadown's lines are in order and do not overlap: each piece's
    // first line is past the last one's)
    let mut last_line = 0;
    for p in &pieces {
        out.html.push_str(&p.html);
        let (gap, span) = match p.lines {
            Some((first, last)) => {
                let gap = first.saturating_sub(last_line);
                last_line = last;
                (gap, last - first)
            }
            None => (0, 0),
        };
        out.blocks
            .extend([n(p.html.encode_utf16().count()), n(gap), n(span)]);
    }
    out
}

/// `blocks` read back: each piece's length and its first and last line
/// (`None`: no lines), as a page reads them.
#[cfg(test)]
fn pieces(blocks: &[u32]) -> Vec<(u32, Option<(u32, u32)>)> {
    let mut last = 0;
    blocks
        .chunks(3)
        .map(|b| {
            let lines = (b[1] > 0).then(|| {
                let first = last + b[1];
                last = first + b[2];
                (first, last)
            });
            (b[0], lines)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pandoc_html() {
        let html = render(
            "# Hi there\n\n::: note\nx[^1]\n:::\n\n[^1]: n\n",
            default_extensions(),
        )
        .html;
        assert!(
            html.contains(r#"<h1 id="hi-there">Hi there</h1>"#),
            "{html}"
        );
        assert!(html.contains(r#"<div class="note">"#), "{html}");
        assert!(html.contains("footnotes"), "{html}");
    }

    #[test]
    fn formats() {
        let wiki = extensions("pfm+wikilinks_title_after_pipe").unwrap();
        let html = render("[[Some Page]]\n", wiki).html;
        assert!(html.contains(r#"class="wikilink""#), "{html}");
        assert!(extensions("nonsense").is_err());
        assert!(extensions("pfm+no_such_extension").is_err());
    }

    /// The pieces' lengths cut `html` where each block's HTML begins, and
    /// their lines are the text's own: the lines `decode` makes of a file,
    /// whatever its line endings (integrity rule 4), so the editor's lines.
    #[test]
    fn blocks_are_the_texts_lines() {
        let file = "# One\n\nTwo\nlines\n\n```\nthree\n```\n\nx[^1]\n\n[^1]: note\n";
        for ending in ["\n", "\r\n", "\r"] {
            let bytes = file.replace('\n', ending);
            let (text, _) = crate::encoding::decode(bytes.as_bytes()).unwrap();
            let r = render(&text, default_extensions());
            let lines: Vec<&str> = text.split('\n').collect();
            let html: Vec<u16> = r.html.encode_utf16().collect();
            let mut at = 0;
            let mut out = Vec::new();
            for (len, lines) in pieces(&r.blocks) {
                let piece = String::from_utf16(&html[at..at + len as usize]).unwrap();
                at += len as usize;
                out.push((piece, lines));
            }
            assert_eq!(at, html.len());
            let firsts: Vec<&str> = out
                .iter()
                .filter_map(|p| p.1)
                .map(|(first, _)| lines[first as usize - 1])
                .collect();
            assert_eq!(firsts, ["# One", "Two", "```", "x[^1]"], "{ending:?}");
            assert_eq!(out[1].1, Some((3, 4)));
            assert!(out[1].0.starts_with("\n<p>Two"), "{out:?}");
            // the end: the footnotes, with no lines
            let end = out.last().unwrap();
            assert!(end.0.contains("footnotes") && end.1.is_none());
        }
    }

    #[test]
    fn lengths_are_utf16() {
        let r = render("𝑥é\n", default_extensions());
        // `<p>`, a surrogate pair, one unit, `</p>`; then the end's line ending
        assert_eq!(r.blocks, [3 + 2 + 1 + 4, 1, 0, 1, 0, 0]);
        let r = render("# a\n\nb\nc\n\n\nd\n", default_extensions());
        let lines: Vec<_> = pieces(&r.blocks).into_iter().map(|p| p.1).collect();
        assert_eq!(lines, [Some((1, 1)), Some((3, 4)), Some((7, 7)), None]);
        assert_eq!(r.blocks[1..9], [1, 0, 11, 2, 1, 9, 3, 0]);
    }
}

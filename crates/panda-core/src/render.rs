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
/// gives it: DESIGN.md, decision 2).
pub fn render(text: &str, extensions: Extensions) -> String {
    pandadown::markdown_to_html(text, &Options::new(extensions))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pandoc_html() {
        let html = render(
            "# Hi there\n\n::: note\nx[^1]\n:::\n\n[^1]: n\n",
            default_extensions(),
        );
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
        let html = render("[[Some Page]]\n", wiki);
        assert!(html.contains(r#"class="wikilink""#), "{html}");
        assert!(extensions("nonsense").is_err());
        assert!(extensions("pfm+no_such_extension").is_err());
    }
}

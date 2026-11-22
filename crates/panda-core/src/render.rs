//! The preview: pandadown reads the text as pfm (pandoc's markdown on
//! CommonMark's rules) and writes pandoc's HTML.

use pandadown::{Extensions, Options};

/// pandoc's HTML for `text` (`pandoc -f markdown -t html5`, as pandadown
/// gives it: DESIGN.md, decision 2).
pub fn render(text: &str) -> String {
    // "pfm" is pandadown's own name: it cannot be refused
    let extensions = Extensions::from_format("pfm").unwrap_or(Extensions::COMMONMARK_X);
    pandadown::markdown_to_html(text, &Options::new(extensions))
}

#[cfg(test)]
mod tests {
    #[test]
    fn pandoc_html() {
        let html = super::render("# Hi there\n\n::: note\nx[^1]\n:::\n\n[^1]: n\n");
        assert!(
            html.contains(r#"<h1 id="hi-there">Hi there</h1>"#),
            "{html}"
        );
        assert!(html.contains(r#"<div class="note">"#), "{html}");
        assert!(html.contains("footnotes"), "{html}");
    }
}

//! The preview: pandadown reads the text in the library's format (pfm,
//! pandoc's markdown on CommonMark's rules, by default; the settings file
//! can name another, with extensions) and writes pandoc's HTML.

pub use pandadown::Extensions;
use pandadown::Options;
use pandadown::panir::{Block, Meta, MetaValue, Pandoc};

use crate::includes::{Includes, Step};
use crate::library::Library;
use crate::site::Numbers;

/// The format every library reads unless its settings say otherwise.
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
    /// `rendered`'s `inner` (DESIGN.md, protocol 0): for each piece in
    /// turn, where the blocks inside it begin that the page finds again
    /// in its HTML ([`Inner`]: a list's items, a table's rows...): how
    /// many, then one number each, `gap << 3 | kind`, `gap` being how far
    /// its line is past the one before (the first: past the piece's first
    /// line). Empty when no piece has any.
    pub inner: Vec<u32>,
    /// Where each piece's part of `inner` ends (empty with `inner`).
    inner_cuts: Vec<usize>,
    /// Where each piece ends in `html`, in bytes (for [`patch`]).
    cuts: Vec<usize>,
    /// The filters the note's preview goes through in the page, and what
    /// they are given (DESIGN, "Filters in the preview"); `None`: none.
    pub filtered: Option<Filtered>,
}

/// A note as its filters take it. `html` is the note without them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filtered {
    /// The filters' names, in their order.
    pub run: Vec<String>,
    /// The note's metadata, as pandoc's JSON has it.
    pub meta: String,
    /// Each piece's blocks as a JSON list of pandoc's, on one line; `[]`
    /// for the title's, which is none of the text's, and `null` for the
    /// footnotes at the end.
    pub trees: Vec<String>,
}

/// A block inside a piece whose first line the preview's map is told
/// (DESIGN.md, "The panes kept together"), so that a line deep in a long
/// list is placed by its item, not guessed across the list. Each is an
/// element of pandoc's HTML that the page finds by its tag, in order, in
/// the piece: a kind is used in a piece only where as many elements are
/// found as the reader read blocks (raw HTML can add one).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Inner {
    /// A list's item, `<li>`.
    Item = 0,
    /// A table's row, `<tr>`.
    Row = 1,
    /// A definition list's term, `<dt>`.
    Term = 2,
    /// A definition, `<dd>`.
    Definition = 3,
    /// A block quotation, `<blockquote>`.
    Quote = 4,
    /// A code block, `<pre>`.
    Code = 5,
}

impl Inner {
    /// The kind of an element span of pandadown's, if it is one.
    pub fn of(kind: pandadown::SpanKind) -> Option<Inner> {
        use pandadown::SpanKind as K;
        Some(match kind {
            K::ListItem => Inner::Item,
            K::TableRow => Inner::Row,
            K::DefinitionTerm => Inner::Term,
            K::Definition => Inner::Definition,
            K::BlockQuote => Inner::Quote,
            K::CodeBlock => Inner::Code,
            _ => return None,
        })
    }
}

/// What turns one rendering into the next (DESIGN.md, protocol 0:
/// `rendered` with `keep`): typing changes a block or two, and the pieces
/// before and after are the same HTML, so only the pieces between are
/// sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    /// How many pieces of the old rendering are kept at its start, and at
    /// its end.
    pub keep: [u32; 2],
    /// The first kept end piece's new distance from the piece before it
    /// (the lines between moved; the pieces after it keep theirs); 0 when
    /// no end piece is kept.
    pub gap: u32,
    /// The pieces between, as `Rendered`'s `html`, `blocks` and `inner`
    /// (empty when none of them has an inner block).
    pub html: String,
    pub blocks: Vec<u32>,
    pub inner: Vec<u32>,
    /// The pieces' trees between, as `Filtered`'s (empty: no filters).
    pub trees: Vec<String>,
}

impl Rendered {
    /// Piece `i`'s tree ("" without filters).
    fn tree(&self, i: usize) -> &str {
        self.filtered.as_ref().map_or("", |f| &f.trees[i])
    }

    fn pieces(&self) -> usize {
        self.cuts.len()
    }

    /// Piece `i`: its HTML, its distance from the piece before, its lines
    /// after the first, its part of `inner`.
    fn piece(&self, i: usize) -> (&str, u32, u32, &[u32]) {
        let start = if i == 0 { 0 } else { self.cuts[i - 1] };
        (
            &self.html[start..self.cuts[i]],
            self.blocks[3 * i + 1],
            self.blocks[3 * i + 2],
            // (its blocks, without their count: none is none however sent)
            self.inner_of(i).get(1..).unwrap_or_default(),
        )
    }

    /// Piece `i`'s part of `inner`, its count first (nothing when `inner`
    /// is empty).
    fn inner_of(&self, i: usize) -> &[u32] {
        match self.inner_cuts.get(i) {
            Some(&end) => &self.inner[if i == 0 { 0 } else { self.inner_cuts[i - 1] }..end],
            None => &[],
        }
    }
}

/// `r` with its pieces' inner blocks (`Rendered::inner`): `anchors`, the
/// text's (`style::Styling::anchors`, the same text's), each given to the
/// piece whose lines have it; those of no piece (in a note's definition)
/// are left out.
pub fn with_inner(mut r: Rendered, anchors: &[(u32, Inner)]) -> Rendered {
    r.inner.clear();
    r.inner_cuts.clear();
    if anchors.is_empty() {
        return r;
    }
    let mut next = 0;
    let mut last_line = 0;
    let mut any = false;
    for b in r.blocks.chunks(3) {
        let at = r.inner.len();
        r.inner.push(0);
        if b[1] > 0 {
            let (first, last) = (last_line + b[1], last_line + b[1] + b[2]);
            last_line = last;
            while next < anchors.len() && anchors[next].0 < first {
                next += 1;
            }
            let mut before = first;
            while next < anchors.len() && anchors[next].0 <= last {
                let (line, kind) = anchors[next];
                r.inner.push((line - before) << 3 | kind as u32);
                before = line;
                r.inner[at] += 1;
                next += 1;
            }
            any |= r.inner[at] > 0;
        }
        r.inner_cuts.push(r.inner.len());
    }
    if !any {
        r.inner.clear();
        r.inner_cuts.clear();
    }
    r
}

/// The patch from `old` to `new`, or `None` when no piece is kept (the
/// whole rendering is sent then). A page that has `old` makes `new` of it:
/// `keep[0]` pieces of `old`, the patch's pieces, the last `keep[1]` pieces
/// of `old`, the first of those with `gap` for its distance.
pub fn patch(old: &Rendered, new: &Rendered) -> Option<Patch> {
    // (every block goes through other filters, or none any more)
    let run = |r: &Rendered| r.filtered.as_ref().map(|f| f.run.clone());
    if run(old) != run(new) {
        return None;
    }
    let (a, b) = (old.pieces(), new.pieces());
    let most = a.min(b);
    let mut head = 0;
    while head < most && old.piece(head) == new.piece(head) && old.tree(head) == new.tree(head) {
        head += 1;
    }
    let mut tail = 0;
    while head + tail < most {
        let (o, n) = (old.piece(a - 1 - tail), new.piece(b - 1 - tail));
        // the same HTML over as many lines, the same blocks inside (and
        // the same tree: raw TeX is no HTML, but a filter may read it)
        let trees = (old.tree(a - 1 - tail), new.tree(b - 1 - tail));
        if o.0 != n.0 || o.2 != n.2 || o.3 != n.3 || trees.0 != trees.1 {
            break;
        }
        tail += 1;
        // Its distance changed (lines were added or taken away before
        // it): it is the first kept end piece, whose distance is sent; a
        // piece before it cannot be kept at the end as well.
        if o.1 != n.1 {
            break;
        }
    }
    if head + tail == 0 {
        return None;
    }
    let from = if head == 0 { 0 } else { new.cuts[head - 1] };
    let to = if tail == b { 0 } else { new.cuts[b - tail - 1] };
    Some(Patch {
        keep: [head as u32, tail as u32],
        gap: if tail > 0 {
            new.blocks[3 * (b - tail) + 1]
        } else {
            0
        },
        html: new.html[from..to.max(from)].to_string(),
        blocks: new.blocks[3 * head..3 * (b - tail)].to_vec(),
        trees: (new.filtered.as_ref()).map_or_else(Vec::new, |f| f.trees[head..b - tail].to_vec()),
        inner: match new.inner_cuts.is_empty() {
            true => Vec::new(),
            false => {
                let part = (head..b - tail)
                    .flat_map(|i| new.inner_of(i))
                    .copied()
                    .collect::<Vec<_>>();
                // (none of them has one: sent as nothing)
                let mut at = 0;
                let mut any = false;
                while at < part.len() {
                    any |= part[at] > 0;
                    at += 1 + part[at] as usize;
                }
                if any { part } else { Vec::new() }
            }
        },
    })
}

pub fn render(text: &str, extensions: Extensions) -> Rendered {
    of_pieces(&pandadown::markdown_to_html_blocks(
        text,
        &Options::new(extensions),
    ))
}

/// A note's preview (DESIGN, "The title block"): [`render`], with the
/// header's title block first when the header has a `title`, as pandoc's
/// own HTML template writes it (`pandoc -s -t html5`): a `header` of id
/// `title-block-header` holding the `title` (an `h1` of class `title`),
/// the `subtitle`, each `author` and the `date` (paragraphs of those
/// classes). It is a piece of its own with the header's lines, so that
/// the preview follows the text there too. Only the header is read a
/// second time (the lines before the first block): a long note costs no
/// more than before.
///
/// With an `xref` or an `amsthm` in the header, or in a `site` that numbers
/// its notes, the preview goes through pandoc-xref (DESIGN,
/// "Cross-references"), which the page runs: the HTML is the note's without
/// it, so a block's HTML never depends on the other blocks, and the blocks'
/// trees go with it.
///
/// `plugins`: the filters of the library's plugins that every note goes
/// through (DESIGN, "Plugins"), before pandoc-xref, so that it numbers what
/// they make; none in a site, whose own filters say what its pages are.
///
/// `files`: the library and what the note includes of it, whose files are
/// then in the note's HTML and trees, as its CSV tables are ([`includes`]).
///
/// [`includes`]: crate::includes
pub fn render_note(
    text: &str,
    extensions: Extensions,
    site: Option<&Numbers>,
    plugins: &[String],
    files: Option<(&Library, &mut Includes)>,
) -> Rendered {
    let mut step = Step::new(text, files);
    let mut run = plugins.to_vec();
    let opts = Options::new(extensions);
    let mut head = None;
    let mut trees = Vec::new();
    let mut pieces = pandadown::markdown_to_html_blocks_with(text, &opts, |meta| {
        for (key, value) in site.iter().flat_map(|s| &s.meta) {
            if !meta.contains_key(key) {
                meta.insert(key.clone(), value.clone());
            }
        }
        if numbered(meta, site.is_some_and(|s| s.always)) {
            run.push(XREF.into());
        }
        let asked = !run.is_empty();
        if asked {
            head = Some(meta_json(meta));
        }
        step.meta(meta);
        let trees = &mut trees;
        move |blocks: &mut Vec<Block>| {
            step.block(blocks);
            if asked {
                trees.push(tree_json(blocks));
            }
        }
    });
    let mut filtered = head.map(|meta| {
        // (the end, if it writes anything)
        trees.resize(pieces.len(), "null".into());
        Filtered { run, meta, trees }
    });
    if let Some(header) = title_block(text, &pieces, &opts) {
        // (a piece begins with the line ending that separates it from the
        // one before: the first had none)
        if let Some(first) = pieces.first_mut()
            && !first.html.starts_with('\n')
        {
            first.html.insert(0, '\n');
        }
        pieces.insert(0, header);
        if let Some(f) = &mut filtered {
            f.trees.insert(0, "[]".into());
        }
    }
    Rendered {
        filtered,
        ..of_pieces(&pieces)
    }
}

/// The filter that numbers a note (DESIGN, "Cross-references").
const XREF: &str = "pandoc-xref";

/// Whether a note goes through [`XREF`]: its header has an `xref` or an
/// `amsthm`; `always`: its site says so of every note. `xref: false` is
/// the note's own word against both.
fn numbered(meta: &Meta, always: bool) -> bool {
    match meta.get("xref") {
        Some(MetaValue::MetaBool(false)) => meta.contains_key("amsthm"),
        Some(_) => true,
        None => always || meta.contains_key("amsthm"),
    }
}

/// The version of pandoc's documents that [`tree_json`] writes, `1.24`: what
/// a filter is told, and what a library's plugins must be for.
pub fn api_version() -> String {
    let v: Vec<String> = pandadown::panir::PANDOC_API_VERSION
        .iter()
        .map(ToString::to_string)
        .collect();
    v.join(".")
}

/// Blocks as pandoc's JSON has them, a list.
fn tree_json(blocks: &mut Vec<Block>) -> String {
    let doc = Pandoc::new(std::mem::take(blocks));
    let json = pandadown::panir::to_string(&doc);
    *blocks = doc.blocks;
    let from = json.find("\"blocks\":[").map_or(0, |i| i + 9);
    json[from..json.len() - 1].to_string()
}

/// Metadata as pandoc's JSON has it, a map.
fn meta_json(meta: &mut Meta) -> String {
    let mut doc = Pandoc::new(Vec::new());
    doc.meta = std::mem::take(meta);
    let json = pandadown::panir::to_string(&doc);
    *meta = doc.meta;
    let from = json.find("\"meta\":").map_or(0, |i| i + 7);
    let to = json.rfind(",\"blocks\":").unwrap_or(json.len());
    json[from..to].to_string()
}

/// The title block of `text`'s header, as a piece of its own over the
/// header's lines; `None` when there is no `title`.
fn title_block(
    text: &str,
    pieces: &[pandadown::HtmlBlock],
    opts: &Options,
) -> Option<pandadown::HtmlBlock> {
    use pandadown::panir::MetaValue;
    // the lines before the first block's: the header, if any (a metadata
    // or title block is read only at the very start)
    let first = pieces.iter().find_map(|p| p.lines).map_or(0, |(a, _)| a);
    let head = match first {
        0 => text,
        // (`n` is 1: no line before it, no header)
        n => {
            let end = text
                .match_indices('\n')
                .nth(n.checked_sub(2)?)
                .map_or(text.len(), |(i, _)| i + 1);
            &text[..end]
        }
    };
    if head.trim().is_empty() {
        return None;
    }
    let meta = pandadown::parse_with(head, opts).meta;
    let field = |name: &str| meta.get(name).and_then(value_html);
    let title = field("title")?;
    let mut html =
        format!("<header id=\"title-block-header\">\n<h1 class=\"title\">{title}</h1>\n");
    if let Some(subtitle) = field("subtitle") {
        html.push_str(&format!("<p class=\"subtitle\">{subtitle}</p>\n"));
    }
    let authors: Vec<String> = match meta.get("author") {
        Some(MetaValue::MetaList(list)) => list.iter().filter_map(value_html).collect(),
        Some(one) => value_html(one).into_iter().collect(),
        None => Vec::new(),
    };
    for author in authors {
        html.push_str(&format!("<p class=\"author\">{author}</p>\n"));
    }
    if let Some(date) = field("date") {
        html.push_str(&format!("<p class=\"date\">{date}</p>\n"));
    }
    html.push_str("</header>");
    // its lines: from the first to the last that is not blank
    let last = head
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .last()
        .map_or(1, |(i, _)| i + 1);
    Some(pandadown::HtmlBlock {
        html,
        lines: Some((1, last)),
    })
}

/// A metadata value's HTML, as pandoc's template shows it: its text, read
/// as Markdown (a value of one paragraph as its inlines); `None` for one
/// that is empty or that a template does not show as text (a map, a list,
/// a switch).
fn value_html(v: &pandadown::panir::MetaValue) -> Option<String> {
    use pandadown::panir::{Block, Inline, MetaValue, Pandoc};
    let blocks = match v {
        MetaValue::MetaInlines(i) => vec![Block::Plain(i.clone())],
        MetaValue::MetaString(s) => vec![Block::Plain(vec![Inline::Str(s.clone())])],
        MetaValue::MetaBlocks(b) => match b.as_slice() {
            [Block::Para(i)] | [Block::Plain(i)] => vec![Block::Plain(i.clone())],
            _ => b.clone(),
        },
        MetaValue::MetaMap(_) | MetaValue::MetaList(_) | MetaValue::MetaBool(_) => return None,
    };
    let html = pandadown::to_html(&Pandoc::new(blocks));
    let html = html.trim();
    (!html.is_empty()).then(|| html.to_string())
}

/// A TaskPaper outline's preview (DESIGN, "TaskPaper"): pandadown's
/// `taskpaper::to_html_blocks`, a piece for each top-level project and
/// note (with all under it) and for each run of top-level tasks, with
/// their lines, so that the preview follows the text as a note's does.
pub fn render_taskpaper(text: &str) -> Rendered {
    of_pieces(&pandadown::taskpaper::to_html_blocks(text))
}

/// A notebook's preview (DESIGN, "Notebooks in the editor"), as `layout`
/// has its cells: the Markdown cells read as one document (pandadown's
/// fragments: references and notes defined in one cell resolve in another,
/// each cell's blocks end with it), each code cell read on its own (as its
/// styling is), their pieces with their lines in the whole text, so that
/// the preview follows the text as a note's does; a code cell's outputs
/// (`outputs`, by the notebook's cell it stands for) after its block, in
/// the same piece; a raw cell as its text, preformatted. The header is not
/// shown. The footnotes, numbered across the notebook, are the last piece,
/// with no lines (a note's are so too); what else has no lines (a code
/// cell's end) goes with the piece before it.
pub fn render_notebook(
    text: &str,
    layout: &crate::notebook::Layout,
    outputs: &mut dyn FnMut(usize) -> Option<String>,
    extensions: Extensions,
) -> Rendered {
    use crate::notebook::CellType;
    let opts = Options::new(extensions);
    let cells = readable_cells(text, layout);
    let fragments = markdown_fragments(&cells);
    let mut markdown = match fragments.is_empty() {
        true => Vec::new(),
        false => pandadown::markdown_to_html_blocks(
            text,
            &Options {
                fragments,
                ..Options::new(extensions)
            },
        ),
    }
    .into_iter()
    .peekable();
    let mut pieces: Vec<pandadown::HtmlBlock> = Vec::new();
    let mut own = Vec::new();
    for &(cell, (first, last)) in &cells {
        let r = &cell.range;
        own.clear();
        match cell.kind {
            CellType::Raw => {
                let body: Vec<&str> = text[r.clone()]
                    .lines()
                    .filter(|l| !(l.starts_with("<!-- #raw") || l.starts_with("<!-- #endraw")))
                    .collect();
                own.push(pandadown::HtmlBlock {
                    html: format!(
                        "<pre class=\"nb-raw\">{}</pre>\n",
                        crate::shown::escape(&body.join("\n"))
                    ),
                    lines: Some((first, last)),
                });
            }
            CellType::Markdown => {
                // the shared reading's pieces of this cell's lines
                while let Some(p) = markdown.next_if(|p| p.lines.is_some_and(|(a, _)| a <= last)) {
                    own.push(p);
                }
            }
            CellType::Code => {
                own.extend(
                    pandadown::markdown_to_html_blocks(&text[r.clone()], &opts)
                        .into_iter()
                        .map(|mut p| {
                            p.lines = p.lines.map(|(a, b)| (a + first - 1, b + first - 1));
                            p
                        }),
                );
                if let Some(html) = cell.notebook_cell.and_then(&mut *outputs) {
                    own.push(pandadown::HtmlBlock { html, lines: None });
                }
            }
        }
        for p in own.drain(..) {
            match (p.lines, pieces.last_mut()) {
                (None, Some(before)) => before.html.push_str(&p.html),
                (None, None) if p.html.trim().is_empty() => {}
                _ => pieces.push(p),
            }
        }
    }
    // the end of the Markdown cells' reading: the footnotes
    for p in markdown {
        if p.lines.is_none() && !p.html.trim().is_empty() {
            pieces.push(p);
        }
    }
    of_pieces(&pieces)
}

/// A notebook's cells that are read, each with its first and last line in
/// the text (from 1): those after the header, in order and apart, within
/// the text and on its characters' boundaries, not empty (the library's
/// always are; one that was not would be left out).
pub(crate) fn readable_cells<'a>(
    text: &str,
    layout: &'a crate::notebook::Layout,
) -> Vec<(&'a crate::notebook::TextCell, (usize, usize))> {
    let mut out = Vec::with_capacity(layout.cells.len());
    let mut from = 0;
    // the line at `byte`, counted from where the last count stopped
    let (mut byte, mut line) = (0, 1);
    for cell in &layout.cells {
        let r = &cell.range;
        if !(r.start >= from
            && r.start < r.end
            && r.end <= text.len()
            && text.is_char_boundary(r.start)
            && text.is_char_boundary(r.end))
        {
            continue;
        }
        from = r.end;
        line += memchr_count(&text.as_bytes()[byte..r.start]);
        let inside = memchr_count(&text.as_bytes()[r.clone()]);
        // (a cell's last line ends with it, or the text ends there)
        let last = line + inside - usize::from(text.as_bytes()[r.end - 1] == b'\n');
        out.push((cell, (line, last)));
        (byte, line) = (r.end, line + inside);
    }
    out
}

fn memchr_count(b: &[u8]) -> usize {
    b.iter().filter(|&&c| c == b'\n').count()
}

/// The Markdown cells' lines, as pandadown's fragments (none: no
/// Markdown cell; pandadown would read the whole text).
pub(crate) fn markdown_fragments(
    cells: &[(&crate::notebook::TextCell, (usize, usize))],
) -> Vec<(usize, usize)> {
    cells
        .iter()
        .filter(|(c, _)| c.kind == crate::notebook::CellType::Markdown)
        .map(|&(_, lines)| lines)
        .collect()
}

fn of_pieces(pieces: &[pandadown::HtmlBlock]) -> Rendered {
    let mut out = Rendered {
        html: String::with_capacity(pieces.iter().map(|p| p.html.len()).sum()),
        blocks: Vec::with_capacity(3 * pieces.len()),
        inner: Vec::new(),
        inner_cuts: Vec::new(),
        cuts: Vec::with_capacity(pieces.len()),
        filtered: None,
    };
    // (a document of more than 4 G lines or characters cannot be opened:
    // the protocol's numbers are those of a JavaScript string)
    let n = |x: usize| u32::try_from(x).unwrap_or(u32::MAX);
    // (pandadown's lines are in order and do not overlap: each piece's
    // first line is past the last one's)
    let mut last_line = 0;
    for p in pieces {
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
        out.cuts.push(out.html.len());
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

    /// The header's title block, as pandoc's template writes it, first, a
    /// piece over the header's lines; the body as before.
    #[test]
    fn title_block_first() {
        let text = "---\ntitle: The *words*\nsubtitle: what they mean\nauthor:\n- Ann\n- Bo & Co\ndate: 2026-12-02\n---\n\n# One\n\nText.\n";
        let r = render_note(text, default_extensions(), None, &[], None);
        assert_eq!(
            r.piece(0).0,
            "<header id=\"title-block-header\">\n<h1 class=\"title\">The <em>words</em></h1>\n<p class=\"subtitle\">what they mean</p>\n<p class=\"author\">Ann</p>\n<p class=\"author\">Bo &amp; Co</p>\n<p class=\"date\">2026-12-02</p>\n</header>"
        );
        // lines 1 to 8 (1 past none), then the heading at 10 (2 past the 8th)
        assert_eq!(
            &r.blocks[..6],
            &[r.piece(0).0.encode_utf16().count() as u32, 1, 7, 22, 2, 0]
        );
        assert_eq!(r.piece(1).0, "\n<h1 id=\"one\">One</h1>");
        let plain = render(text, default_extensions());
        assert_eq!(r.html, format!("{}\n{}", r.piece(0).0, plain.html));
        // one author, no subtitle; pfm's `%` title block too
        let r = render_note(
            "---\ntitle: T\nauthor: Ann\n---\nx\n",
            default_extensions(),
            None,
            &[],
            None,
        );
        assert!(r.html.starts_with("<header id=\"title-block-header\">\n<h1 class=\"title\">T</h1>\n<p class=\"author\">Ann</p>\n</header>\n<p>x</p>"), "{}", r.html);
        assert_eq!(
            &r.blocks[..6],
            &[r.piece(0).0.encode_utf16().count() as u32, 1, 3, 9, 1, 0]
        );
        let r = render_note("% T\n% Ann\n\nx\n", default_extensions(), None, &[], None);
        assert!(
            r.html
                .starts_with("<header id=\"title-block-header\">\n<h1 class=\"title\">T</h1>"),
            "{}",
            r.html
        );
        // a header with only its title, and nothing after it
        let r = render_note(
            "---\ntitle: T\n---\n",
            default_extensions(),
            None,
            &[],
            None,
        );
        assert!(r.html.starts_with("<header"), "{}", r.html);
    }

    /// No title, no title block: a header without one, an empty title, a
    /// note without a header, an empty note; and raw HTML in a title is
    /// the reader's, as in the body.
    #[test]
    fn no_title_no_block() {
        for text in [
            "---\nauthor: Ann\n---\n\nx\n",
            "---\ntitle: \"\"\n---\n\nx\n",
            "# x\n\ny\n",
            "",
            "\n\nx\n",
        ] {
            assert_eq!(
                render_note(text, default_extensions(), None, &[], None),
                render(text, default_extensions()),
                "{text:?}"
            );
        }
    }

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
    fn a_taskpaper_outline() {
        let text = "Home: @weekend\n\t- buy milk @done\n\t- <b>water</b>\n\nNotes:\n\tsee below\n- loose\n";
        let r = render_taskpaper(text);
        assert!(
            r.html.contains(r#"<section class="project">"#),
            "{}",
            r.html
        );
        assert!(r.html.contains(r#"class="tag""#), "{}", r.html);
        // the text is text, never HTML
        assert!(r.html.contains("&lt;b&gt;water"), "{}", r.html);
        assert!(!r.html.contains("<b>"), "{}", r.html);
        // a piece for each project and for the run of tasks, with lines
        assert_eq!(
            pieces(&r.blocks).iter().map(|p| p.1).collect::<Vec<_>>(),
            [Some((1, 3)), Some((5, 6)), Some((7, 7)), None]
        );
        assert_eq!(
            r.blocks.chunks(3).map(|b| b[0]).sum::<u32>() as usize,
            r.html.encode_utf16().count()
        );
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

    /// `inner` as each piece's blocks (a page's reading: none for each
    /// when it is empty).
    fn groups(inner: &[u32], pieces: usize) -> Vec<Vec<u32>> {
        if inner.is_empty() {
            return vec![Vec::new(); pieces];
        }
        let mut out = Vec::new();
        let mut at = 0;
        while at < inner.len() {
            let n = inner[at] as usize;
            out.push(inner[at + 1..at + 1 + n].to_vec());
            at += 1 + n;
        }
        assert_eq!(out.len(), pieces);
        out
    }

    /// A patch applied as a page applies it: in UTF-16 units, from the old
    /// rendering's `html`, `blocks` and `inner` alone.
    fn apply(old: &Rendered, p: &Patch) -> (String, Vec<u32>, Vec<Vec<u32>>) {
        let units: Vec<u16> = old.html.encode_utf16().collect();
        let n = old.blocks.len() / 3;
        let (head, tail) = (p.keep[0] as usize, p.keep[1] as usize);
        let len = |from: usize, to: usize| -> usize {
            (from..to).map(|i| old.blocks[3 * i] as usize).sum()
        };
        let head_units = len(0, head);
        let tail_start = len(0, n - tail);
        let mut html = String::from_utf16(&units[..head_units]).unwrap();
        html.push_str(&p.html);
        html.push_str(&String::from_utf16(&units[tail_start..]).unwrap());
        let mut blocks = old.blocks[..3 * head].to_vec();
        blocks.extend(&p.blocks);
        let at = blocks.len();
        blocks.extend(&old.blocks[3 * (n - tail)..]);
        if tail > 0 {
            blocks[at + 1] = p.gap;
        }
        let mut inner = groups(&old.inner, n);
        inner.splice(head..n - tail, groups(&p.inner, p.blocks.len() / 3));
        (html, blocks, inner)
    }

    /// A note's rendering with its inner blocks, as the server makes it.
    fn full(text: &str) -> Rendered {
        with_inner(
            render(text, default_extensions()),
            &crate::style::styling(text, default_extensions()).anchors,
        )
    }

    fn patched(old: &str, new: &str) -> Option<Patch> {
        let (a, b) = (full(old), full(new));
        let p = patch(&a, &b);
        if let Some(p) = &p {
            assert_eq!(
                apply(&a, p),
                (
                    b.html.clone(),
                    b.blocks.clone(),
                    groups(&b.inner, b.blocks.len() / 3)
                ),
                "{old:?} to {new:?}"
            );
            assert!(p.html.len() < b.html.len() || b.html.is_empty());
        }
        p
    }

    #[test]
    fn a_patch_is_the_pieces_between() {
        let old = "# One\n\nTwo\n\nThree\n\nFour\n";
        // a word in the third block: one piece between two and two (the
        // fourth block and the end)
        let p = patched(old, "# One\n\nTwo\n\nThree more\n\nFour\n").unwrap();
        assert_eq!(p.keep, [2, 2]);
        // (a piece begins with the line ending that sets it apart)
        assert_eq!(p.html, "\n<p>Three more</p>");
        // a line added to it: the blocks after it keep their HTML, and the
        // first of them is told its new distance
        let p = patched(old, "# One\n\nTwo\n\nThree\nmore\n\n\nFour\n").unwrap();
        assert_eq!((p.keep, p.gap), ([2, 2], 3));
        // a block taken away, and one added
        assert_eq!(
            patched(old, "# One\n\nThree\n\nFour\n").unwrap().keep,
            [1, 3]
        );
        assert_eq!(
            patched(old, "# One\n\nTwo\n\nNew\n\nThree\n\nFour\n")
                .unwrap()
                .keep,
            [2, 3]
        );
        // only blank lines between blocks changed: nothing between
        let p = patched(old, "# One\n\n\nTwo\n\nThree\n\nFour\n").unwrap();
        assert_eq!((p.keep, p.html.as_str(), p.blocks.len()), ([1, 4], "", 0));
        // the same text: everything kept
        let p = patched(old, old).unwrap();
        assert_eq!((p.keep, p.html.as_str()), ([5, 0], ""));
        // a note added renumbers nothing here but changes the end
        let p = patched(old, "# One\n\nTwo[^n]\n\nThree\n\nFour\n\n[^n]: note\n").unwrap();
        assert_eq!(p.keep[0], 1);
        // nothing in common: no patch
        assert_eq!(patched("a\n", "# b\n\n[^x]: n\n\nc[^x]\n"), None);
        // (the end's piece is the same in an empty text and in one of a
        // single block: kept)
        assert_eq!(patched("", "a\n").map(|p| p.keep), Some([0, 1]));
    }

    /// Each piece's inner blocks are the elements of their kinds in its
    /// HTML, in order, at the lines where the reader read them; those in a
    /// note's definition are in no piece.
    #[test]
    fn inner_blocks_are_the_elements_in_order() {
        let text = "# A list\n\n- one\n  - two\n\n    > three\n- four\n\n  ```\n  code\n  ```\n\nTerm\n: its definition\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nx[^n]\n\n[^n]: - in a note\n";
        let r = full(text);
        let decoded: Vec<Vec<(u32, u32)>> = {
            pieces(&r.blocks)
                .iter()
                .zip(groups(&r.inner, r.blocks.len() / 3))
                .map(|((_, lines), g)| {
                    let mut line = lines.map_or(0, |l| l.0);
                    g.iter()
                        .map(|&v| {
                            line += v >> 3;
                            (line, v & 7)
                        })
                        .collect()
                })
                .collect()
        };
        let (item, row, term, def, quote, code) = (
            Inner::Item as u32,
            Inner::Row as u32,
            Inner::Term as u32,
            Inner::Definition as u32,
            Inner::Quote as u32,
            Inner::Code as u32,
        );
        assert_eq!(
            decoded,
            [
                vec![],
                vec![(3, item), (4, item), (6, quote), (7, item), (9, code)],
                vec![(13, term), (14, def)],
                vec![(16, row), (18, row)],
                vec![],
                // the note's item is the end's, which has no lines
                vec![],
            ]
        );
        // as many elements of each kind in each piece
        for (i, g) in groups(&r.inner, r.blocks.len() / 3).iter().enumerate() {
            let html = r.piece(i).0;
            for (kind, tag) in [
                (item, "<li"),
                (row, "<tr"),
                (term, "<dt"),
                (def, "<dd"),
                (quote, "<blockquote"),
                (code, "<pre"),
            ] {
                let elements = html.matches(&format!("{tag}>")).count()
                    + html.matches(&format!("{tag} ")).count();
                let read = g.iter().filter(|&&v| v & 7 == kind).count();
                if i + 1 < r.blocks.len() / 3 {
                    assert_eq!(elements, read, "{tag} in piece {i}: {html}");
                }
            }
        }
        // a text without any: no `inner`
        assert!(full("# a\n\nb\n").inner.is_empty());
        // a word typed in an item: the list's piece is sent, its blocks too
        let p = patched(text, &text.replace("four", "four and more")).unwrap();
        assert_eq!(p.keep, [1, 4]);
        assert_eq!(groups(&p.inner, 1)[0].len(), 5);
        // a word typed in the heading: the list's blocks are kept
        let p = patched(text, &text.replace("A list", "The list")).unwrap();
        assert_eq!(p.keep, [0, 5]);
        assert!(p.inner.is_empty());
    }

    /// By hand (`cargo test --release -p panda-core inner_cost -- --ignored
    /// --nocapture`): what the inner blocks cost the core on large
    /// documents (DESIGN, "The panes kept together"): the time of
    /// `with_inner` beside the rendering's and the styling's, and the size
    /// of `inner` beside `blocks` and the HTML, whole and for a key in the
    /// middle.
    #[test]
    #[ignore]
    fn inner_cost() {
        let long = "the quick brown fox jumps over the lazy dog while the five boxing wizards jump quickly";
        let dense = |kb: usize| {
            let mut t = String::new();
            let mut i = 0;
            while t.len() < kb * 1000 {
                t.push_str(&format!(
                    "- item {i} with *emphasis*, a [link](n{i}.md) and `code`\n"
                ));
                i += 1;
            }
            t
        };
        let nested = |kb: usize| {
            let mut t = String::new();
            let mut k = 0;
            while t.len() < kb * 1000 {
                k += 1;
                match k % 7 {
                    0 => t.push_str(&format!("- Item{k} {long}, {long}, {long}.\n")),
                    2 => t.push_str(&format!("- Item{k} with a formula:\n\n  $$\n  \\sum_{{i=1}}^{{{k}}} i^2\n  $$\n")),
                    3 => t.push_str(&format!("- Item{k} with code:\n\n  ```\n  code line 1 of {k}\n  code line 2\n  ```\n")),
                    4 => {
                        t.push_str(&format!("- Item{k} with children:\n"));
                        for j in 1..=3 {
                            t.push_str(&format!("  - Sub{k}x{j} a child with *emphasis* here\n    - Deep{k}x{j} a grandchild\n"));
                        }
                    }
                    _ => t.push_str(&format!("- Item{k} short, the dog.\n")),
                }
            }
            t
        };
        let prose = |kb: usize| {
            let mut t = String::new();
            let mut i = 0;
            while t.len() < kb * 1000 {
                if i % 20 == 0 {
                    t.push_str(&format!("## Section {i}\n\n"));
                }
                t.push_str(&format!("{long} {i}. {long}. {long}. {long}.\n\n"));
                i += 1;
            }
            t
        };
        let table = |kb: usize| {
            let mut t = String::from("| a | b |\n|---|---|\n");
            let mut i = 0;
            while t.len() < kb * 1000 {
                t.push_str(&format!("| row {i} | {long} |\n"));
                i += 1;
            }
            t
        };
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..5 {
                f();
            }
            t.elapsed().as_secs_f64() * 1000.0 / 5.0
        };
        println!(
            "| document | render ms | styling ms | with_inner ms | html KB | blocks KB | inner KB | a key's inner, bytes |"
        );
        let cases: [(&str, &dyn Fn(usize) -> String); 4] = [
            ("dense list", &dense),
            ("nested list", &nested),
            ("prose", &prose),
            ("table", &table),
        ];
        for (name, make) in cases {
            for kb in [100, 500, 1500] {
                let text = make(kb);
                let ext = default_extensions();
                let r = render_note(&text, ext, None, &[], None);
                let anchors = crate::style::styling(&text, ext).anchors;
                let t_render = time(&|| {
                    render_note(&text, ext, None, &[], None);
                });
                let t_style = time(&|| {
                    crate::style::styling(&text, ext);
                });
                let t_inner = time(&|| {
                    with_inner(r.clone(), &anchors);
                });
                let full = with_inner(r.clone(), &anchors);
                let json = |v: &[u32]| serde_json::to_string(v).unwrap().len() as f64 / 1000.0;
                // a key in the middle: a letter typed after the third
                // character of the middle line
                let mid = text[..text.len() / 2].rfind('\n').unwrap() + 3;
                let mut next = text.clone();
                next.insert(mid, 'z');
                let new = with_inner(
                    render_note(&next, ext, None, &[], None),
                    &crate::style::styling(&next, ext).anchors,
                );
                let key = patch(&full, &new)
                    .map_or(0, |p| serde_json::to_string(&p.inner).unwrap().len());
                println!(
                    "| {name}, {kb} KB | {t_render:.1} | {t_style:.1} | {t_inner:.2} | {:.0} | {:.1} | {:.1} | {key} |",
                    full.html.len() as f64 / 1000.0,
                    json(&full.blocks),
                    json(&full.inner),
                );
            }
        }
    }

    /// By hand (`FILE=note.md cargo test --release -p panda-core trees_cost --
    /// --ignored --nocapture`): what the trees cost the core at a key
    /// (DESIGN, "Filters in the preview").
    #[test]
    #[ignore]
    fn trees_cost() {
        let text = std::fs::read_to_string(std::env::var("FILE").unwrap()).unwrap();
        let ext = default_extensions();
        let plain = text.replacen("xref:", "yref:", 1);
        let time = |what: &str, f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..5 {
                f();
            }
            println!("{what}: {:.0} ms", t.elapsed().as_secs_f64() * 200.0);
        };
        let r = render_note(&text, ext, None, &[], None);
        let trees = r.filtered.as_ref().unwrap().trees.iter();
        println!(
            "{} pieces, {} KB of HTML, {} KB of trees",
            r.cuts.len(),
            r.html.len() / 1000,
            trees.map(String::len).sum::<usize>() / 1000
        );
        time("rendered without", &|| {
            drop(render_note(&plain, ext, None, &[], None))
        });
        time("rendered with", &|| {
            drop(render_note(&text, ext, None, &[], None))
        });
        time("styled", &|| drop(crate::style::styling(&text, ext)));
        let other = r.clone();
        time("compared", &|| {
            assert_eq!(patch(&r, &other).unwrap().trees.len(), 0)
        });
    }

    #[test]
    fn the_filters_are_told_the_documents_version() {
        let worker = include_str!("../../../ui/frame/note-worker.js");
        let told = format!(
            "{{\"pandoc-api-version\":[{}],",
            api_version().replace('.', ",")
        );
        assert!(worker.contains(&told), "{told}");
    }

    #[test]
    fn a_librarys_plugins_come_before_the_numbers() {
        let ext = default_extensions();
        let plugins = ["ab/list-table".to_string()];
        let run = |text: &str, plugins: &[String]| {
            render_note(text, ext, None, plugins, None)
                .filtered
                .map(|f| (f.run, f.trees.len()))
        };
        assert_eq!(run("x\n", &[]), None);
        assert_eq!(run("x\n", &plugins), Some((plugins.to_vec(), 2)));
        let both = run("---\nxref: true\n---\n\nx\n", &plugins).unwrap();
        assert_eq!(both.0, ["ab/list-table", "pandoc-xref"]);
        // the HTML is the note's without them
        assert_eq!(
            render_note("x\n", ext, None, &plugins, None).html,
            render_note("x\n", ext, None, &[], None).html
        );
    }

    /// A note that asks to be numbered has its blocks' trees beside its
    /// HTML, which is the same as without; a figure added at the top changes
    /// no other piece.
    #[test]
    fn a_numbered_note_has_its_trees() {
        let ext = extensions(DEFAULT_FORMAT).unwrap();
        let rest =
            "![b](b.png){#fig:b}\n\nSee @fig:b.\n\n\\begin{center} a \\end{center}\n\nn^[x]\n";
        let of =
            |head: &str, body: &str| render_note(&format!("{head}{body}"), ext, None, &[], None);
        let head = "---\ntitle: T\nxref: {within: section}\n---\n\n";
        let before = of(head, rest);
        let f = before.filtered.clone().unwrap();
        assert_eq!(f.run, ["pandoc-xref"]);
        assert!(
            f.meta.starts_with("{\"title\":") && f.meta.contains("\"within\""),
            "{}",
            f.meta
        );
        // the title, four blocks, the end
        assert_eq!(f.trees.len(), before.cuts.len());
        assert_eq!((f.trees[0].as_str(), f.trees[5].as_str()), ("[]", "null"));
        for tree in &f.trees[1..5] {
            let tree: Vec<serde_json::Value> = serde_json::from_str(tree).unwrap();
            assert_eq!(tree.len(), 1);
        }
        let plain = of("---\ntitle: T\n---\n\n", rest);
        assert_eq!((&before.html, plain.filtered), (&plain.html, None));
        let after = of(head, &format!("![a](a.png){{#fig:a}}\n\n{rest}"));
        let p = patch(&before, &after).unwrap();
        assert_eq!((p.keep, p.trees.len()), ([1, 5], 1));
        // raw TeX, of which there is no HTML
        let after = of(head, &rest.replace("} a", "} b"));
        assert_eq!(before.html, after.html);
        let p = patch(&before, &after).unwrap();
        assert_eq!((p.keep, p.trees.len()), ([3, 2], 1));
        // numbered or not: every block is another
        assert_eq!(patch(&before, &of("", rest)), None);
        // the note's own word
        let asks = |head: &str| of(&format!("---\n{head}\n---\n"), rest).filtered.is_some();
        assert!(asks("xref: true") && asks("amsthm: {plain: [A]}"));
        assert!(asks("xref: false\namsthm: {plain: [A]}") && !asks("xref: false"));
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(1500))]
        /// Whatever the two texts, the patch (when there is one) makes
        /// the new rendering of the old.
        #[test]
        fn a_patch_makes_the_new_rendering(
            blocks in proptest::collection::vec(0usize..12, 0..12),
            edits in proptest::collection::vec((0usize..14, 0usize..12, 0usize..3), 0..4),
        ) {
            const PARTS: [&str; 12] = [
                "# Heading\n", "A paragraph.\n", "two\nlines\n", "- item\n- other\n", "> quote\n",
                "```\ncode\n```\n", "a note[^n]\n", "[^n]: the note\n", "$$x^2$$\n", "| a | b |\n|---|---|\n| 1 | 2 |\n",
                "---\n", "𝑥 é 中\n",
            ];
            let text = |parts: &[usize]| parts.iter().map(|&i| PARTS[i]).collect::<Vec<_>>().join("\n");
            let mut next = blocks.clone();
            for (at, part, kind) in edits {
                let at = at.min(next.len());
                match kind {
                    0 => next.insert(at, part),
                    1 if at < next.len() => { next.remove(at); }
                    _ if at < next.len() => next[at] = part,
                    _ => {}
                }
            }
            patched(&text(&blocks), &text(&next));
        }
    }
}

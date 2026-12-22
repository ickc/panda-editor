//! The text's styling: where its syntax is, from pandadown's source spans,
//! so that the editor styles the text with the reader that makes its
//! preview (DESIGN.md, decision 6, and "The text styled").
//!
//! pandadown's spans nest or are apart, so they travel as tokens in the
//! text's order (protocol 0, `styled`), two numbers each: how far the token
//! is past the one before (UTF-16 code units; the first, from the start of
//! the text), and what it is: 0 ends the span opened last, `n + 1` opens a
//! span of style `n` of [`STYLES`]. A distance from the token before, not a
//! place in the text: typing changes the tokens near it and the distance of
//! the first token after it, and no other, so what follows a change is sent
//! as the tokens between those that stayed ([`patch`]).
//!
//! Beside the tokens, the language of each code block (its first class, as
//! the reader reads its info string), for the page to colour its code with
//! (DESIGN.md, "Code coloured").

use std::borrow::Cow;
use std::collections::HashMap;

use pandadown::panir::{self, Block, Inline, Visit, VisitMut};
use pandadown::{Options, Span, SpanKind};
use serde::{Deserialize, Serialize};

use crate::protocol::CellShown;
use crate::render::Extensions;

/// How the editor shows a style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shape {
    /// The whole of each line the span has a part of (a heading, a code
    /// block).
    Line,
    /// The span's characters.
    Text,
    /// The span's characters, which are syntax and not content (`#`, `**`,
    /// a link's brackets): shown dimmer, and what an editor that hides
    /// markup hides.
    Marker,
}

/// A style: its name (the page's style sheet has a class for it) and how
/// it is shown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Style {
    pub name: Cow<'static, str>,
    pub shape: Shape,
}

/// The styles, and a number for each: its place in `STYLES`, the list a
/// page is given when it says hello.
macro_rules! styles {
    ($($id:ident $name:literal $shape:ident,)*) => {
        #[derive(Clone, Copy)]
        enum Id { $($id,)* }
        pub const STYLES: &[Style] = &[$(Style { name: Cow::Borrowed($name), shape: Shape::$shape },)*];
    };
}

styles! {
    Heading1 "heading-1" Line,
    Heading2 "heading-2" Line,
    Heading3 "heading-3" Line,
    Heading4 "heading-4" Line,
    Heading5 "heading-5" Line,
    Heading6 "heading-6" Line,
    CodeBlock "code-block" Line,
    RawBlock "raw-block" Line,
    HtmlBlock "html-block" Line,
    BlockQuote "block-quote" Line,
    Table "table" Line,
    GridTable "grid-table" Line,
    Metadata "metadata" Line,
    DefinitionTerm "definition-term" Line,
    ThematicBreak "thematic-break" Text,
    InfoString "info-string" Text,
    Emphasis "emphasis" Text,
    Strong "strong" Text,
    Strikeout "strikeout" Text,
    Superscript "superscript" Text,
    Subscript "subscript" Text,
    Highlight "highlight" Text,
    Code "code" Text,
    Link "link" Text,
    Image "image" Text,
    LinkText "link-text" Text,
    LinkDestination "link-destination" Text,
    LinkTitle "link-title" Text,
    LinkLabel "link-label" Text,
    Autolink "autolink" Text,
    WikiLink "wikilink" Text,
    InlineMath "inline-math" Text,
    DisplayMath "display-math" Text,
    RawHtml "raw-html" Text,
    HtmlComment "html-comment" Text,
    RawTex "raw-tex" Text,
    RawInline "raw-inline" Text,
    Span "span" Text,
    FootnoteReference "footnote-reference" Text,
    InlineNote "inline-note" Text,
    Citation "citation" Text,
    CitationKey "citation-key" Text,
    Emoji "emoji" Text,
    HeadingMarker "heading-marker" Marker,
    EmphasisMarker "emphasis-marker" Marker,
    CodeMarker "code-marker" Marker,
    LinkMarker "link-marker" Marker,
    MathMarker "math-marker" Marker,
    ListMarker "list-marker" Marker,
    TaskMarker "task-marker" Marker,
    QuoteMarker "quote-marker" Marker,
    AlertMarker "alert-marker" Marker,
    DivMarker "div-marker" Marker,
    Attributes "attributes" Marker,
    FootnoteMarker "footnote-marker" Marker,
    LinkDefinitionMarker "link-definition-marker" Marker,
    Escape "escape" Marker,
    Entity "entity" Marker,
    HardBreak "hard-break" Marker,
    TablePipe "table-pipe" Marker,
    TableBorder "table-border" Marker,
    TableDelimiterRow "table-delimiter-row" Marker,
    DefinitionMarker "definition-marker" Marker,
    LineBlockMarker "line-block-marker" Marker,
    HtmlTag "html-tag" Marker,
    // TaskPaper's (DESIGN, "TaskPaper"; added 2026-11-27): its lines, an
    // item finished (its own `@done` or `@cancelled`, or an ancestor's),
    // and their pieces
    TpProject "tp-project" Line,
    TpTask "tp-task" Line,
    TpNote "tp-note" Line,
    TpFinished "tp-finished" Line,
    TpBody "tp-body" Text,
    TpTaskMarker "tp-task-marker" Marker,
    TpTaskMarkerDone "tp-task-marker-done" Marker,
    TpColon "tp-colon" Marker,
    TpTag "tp-tag" Text,
    TpTagName "tp-tag-name" Text,
    TpTagValue "tp-tag-value" Text,
    // A notebook's cells (DESIGN, "Notebooks in the editor"; added
    // 2026-11-27): each cell's lines, around what reading it on its own
    // gave; a raw cell has nothing inside (it is not Markdown)
    CellMarkdown "cell-markdown" Line,
    CellCode "cell-code" Line,
    CellRaw "cell-raw" Line,
}

/// The style of a kind of span; `None` for the kinds that nothing is
/// shown for: what holds other blocks and has no look of its own in the
/// text (its markers have: a list item's bullet, a div's fences).
fn style(kind: SpanKind) -> Option<Id> {
    use SpanKind as K;
    Some(match kind {
        K::Heading(1) => Id::Heading1,
        K::Heading(2) => Id::Heading2,
        K::Heading(3) => Id::Heading3,
        K::Heading(4) => Id::Heading4,
        K::Heading(5) => Id::Heading5,
        K::Heading(_) => Id::Heading6,
        K::ThematicBreak => Id::ThematicBreak,
        K::CodeBlock => Id::CodeBlock,
        K::InfoString => Id::InfoString,
        K::RawBlock => Id::RawBlock,
        K::HtmlBlock => Id::HtmlBlock,
        K::BlockQuote => Id::BlockQuote,
        K::Table => Id::Table,
        K::DefinitionTerm => Id::DefinitionTerm,
        K::MetadataBlock | K::TitleBlock => Id::Metadata,
        K::ListItem
        | K::Div
        | K::FootnoteDefinition
        | K::LinkDefinition
        | K::TableHead
        | K::TableBody
        | K::TableFoot
        | K::TableRow
        | K::TableCell
        | K::Definition
        | K::LineBlock => return None,
        K::Emphasis => Id::Emphasis,
        K::Strong => Id::Strong,
        K::Strikeout => Id::Strikeout,
        K::Superscript => Id::Superscript,
        K::Subscript => Id::Subscript,
        K::Highlight => Id::Highlight,
        K::Code => Id::Code,
        K::Link => Id::Link,
        K::Image => Id::Image,
        K::LinkText => Id::LinkText,
        K::LinkDestination => Id::LinkDestination,
        K::LinkTitle => Id::LinkTitle,
        K::LinkLabel => Id::LinkLabel,
        K::Autolink => Id::Autolink,
        K::WikiLink => Id::WikiLink,
        K::InlineMath => Id::InlineMath,
        K::DisplayMath => Id::DisplayMath,
        K::RawHtml => Id::RawHtml,
        K::HtmlComment => Id::HtmlComment,
        K::RawTex => Id::RawTex,
        K::RawInline => Id::RawInline,
        K::Span => Id::Span,
        K::FootnoteReference => Id::FootnoteReference,
        K::InlineNote => Id::InlineNote,
        K::Citation => Id::Citation,
        K::CitationKey => Id::CitationKey,
        K::Emoji => Id::Emoji,
        K::HeadingMarker => Id::HeadingMarker,
        K::EmphasisMarker => Id::EmphasisMarker,
        K::CodeMarker => Id::CodeMarker,
        K::LinkMarker => Id::LinkMarker,
        K::MathMarker => Id::MathMarker,
        K::ListMarker => Id::ListMarker,
        K::TaskMarker => Id::TaskMarker,
        K::QuoteMarker => Id::QuoteMarker,
        K::AlertMarker => Id::AlertMarker,
        K::DivMarker => Id::DivMarker,
        K::Attributes => Id::Attributes,
        K::FootnoteMarker => Id::FootnoteMarker,
        K::LinkDefinitionMarker => Id::LinkDefinitionMarker,
        K::Escape => Id::Escape,
        K::Entity => Id::Entity,
        K::HardBreak => Id::HardBreak,
        K::TablePipe => Id::TablePipe,
        K::TableBorder => Id::TableBorder,
        K::TableDelimiterRow => Id::TableDelimiterRow,
        K::DefinitionMarker => Id::DefinitionMarker,
        K::LineBlockMarker => Id::LineBlockMarker,
        K::HtmlTag => Id::HtmlTag,
        _ => return None, // (a kind this build does not know: plain)
    })
}

/// Places in the text counted in UTF-16 code units (CodeMirror's, and the
/// protocol's), for places asked in the text's order.
struct Units<'a> {
    text: &'a str,
    /// How far the count has come, in bytes and in units.
    byte: usize,
    units: u32,
}

impl Units<'_> {
    fn at(&mut self, byte: usize) -> u32 {
        // (pandadown's places are in the text, in order and on character
        // boundaries; one that was not would count as the nearest before
        // it that is)
        let mut byte = byte.min(self.text.len());
        while !self.text.is_char_boundary(byte) {
            byte -= 1;
        }
        if byte > self.byte {
            let between = &self.text[self.byte..byte];
            let units = if between.is_ascii() {
                between.len()
            } else {
                between.encode_utf16().count()
            };
            // (a text of more than 4 G units cannot be opened: the
            // protocol's numbers are those of a JavaScript string)
            self.units = self
                .units
                .saturating_add(u32::try_from(units).unwrap_or(u32::MAX));
            self.byte = byte;
        }
        self.units
    }
}

/// A text's styling: its tokens, and the language of each of its code
/// blocks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Styling {
    pub tokens: Vec<u32>,
    /// For each `code-block` span of `tokens`, in order, its language: the
    /// block's first class as the reader reads its info string (`python`
    /// for ```` ```python ```` and ```` ``` {.python .numberLines} ````,
    /// `{python}` for Quarto's ```` ```{python} ````), `""` for none (an
    /// indented block, a fence with no info string). The empty ones at the
    /// end are left out, so a text without a language has none.
    pub languages: Vec<String>,
    /// A notebook's: for each `cell-code` span, in order, what is shown
    /// under it; the `None`s at the end left out.
    pub cells: Vec<Option<CellShown>>,
    /// For each heading span (`heading-1` to `heading-6`) of `tokens`, in
    /// order, its words for the contents (DESIGN, "The sides by
    /// purpose"): the reader's `stringify` of the heading (panir's, as
    /// pandoc's Lua `pandoc.utils.stringify`: no markup, a link's text, an
    /// image's description, a note left out, smart quotes as read), but a
    /// formula kept as its TeX between `$`. Empty for an outline.
    pub headings: Vec<String>,
    /// Where the blocks inside blocks begin that the preview can find
    /// again (DESIGN, "The panes kept together"): each one's line (from 1)
    /// and its kind ([`crate::render::Inner`]), in the text's order. For
    /// the preview's finer map (`render::with_inner`), not sent as such.
    pub anchors: Vec<(u32, crate::render::Inner)>,
}

/// The longest heading's words sent: a page shows one line of them.
const HEADING_MAX: usize = 512;

/// A heading's words: its `stringify`, a formula as `$TeX$`.
fn heading_words(content: &[Inline]) -> String {
    struct Dollars;
    impl VisitMut for Dollars {
        fn visit_inline(&mut self, x: &mut Inline) {
            if let Inline::Math(m) = x {
                *x = Inline::Str(format!("${}$", m.text.as_str()).as_str().into());
            } else {
                panir::walk_inline(self, x);
            }
        }
    }
    let mut content = content.to_vec();
    panir::walk_inlines(&mut Dollars, &mut content);
    let words = panir::stringify(&content);
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.char_indices().nth(HEADING_MAX) {
        Some((at, _)) => words[..at].to_string(),
        None => words,
    }
}

/// The words of every heading of a document, in its order.
fn headings_of(doc: &panir::Pandoc) -> Vec<String> {
    struct Headings(Vec<String>);
    impl Visit for Headings {
        fn visit_block(&mut self, x: &Block) {
            match x {
                Block::Header(h) => self.0.push(heading_words(&h.content)),
                _ => panir::walk_block_ref(self, x),
            }
        }
    }
    let mut h = Headings(Vec::new());
    for b in &doc.blocks {
        h.visit_block(b);
    }
    h.0
}

/// The words of the headings at `ranges` of `text`: the reader's tree of
/// the whole (`opts` as the spans were read), its headings paired with
/// the spans in order; where they do not pair (which the reader's rule,
/// a span exactly where the tree has its construct, makes rare), each
/// heading read on its own.
///
/// Reading the whole tree costs more than the spans (a note of 2,000
/// headings: 7.5 ms, against 2.8): what it gave is kept for a few texts by
/// what it depends on, the headings' own text and the definitions' (a
/// reference link's, a note's label), so that a key typed in a paragraph
/// reads no tree.
fn heading_texts(
    text: &str,
    ranges: &[std::ops::Range<usize>],
    definitions: &[std::ops::Range<usize>],
    opts: &Options,
) -> Vec<String> {
    use std::sync::Mutex;
    static KEPT: Mutex<Vec<(String, Vec<String>)>> = Mutex::new(Vec::new());
    if ranges.is_empty() {
        return Vec::new();
    }
    let mut key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        opts.extensions.hash(&mut h);
        format!("{:x}\0", h.finish())
    };
    for (i, list) in [ranges, definitions].into_iter().enumerate() {
        key.push(if i == 0 { '\u{1}' } else { '\u{2}' });
        for r in list {
            key.push_str(text.get(r.clone()).unwrap_or_default());
            key.push('\0');
        }
    }
    if let Ok(kept) = KEPT.lock()
        && let Some((_, h)) = kept.iter().find(|(k, _)| *k == key)
    {
        return h.clone();
    }
    let words = read_heading_texts(text, ranges, opts);
    if let Ok(mut kept) = KEPT.lock() {
        // (a few documents' at once: the open ones of a page or two)
        if kept.len() >= 8 {
            kept.remove(0);
        }
        kept.push((key, words.clone()));
    }
    words
}

fn read_heading_texts(
    text: &str,
    ranges: &[std::ops::Range<usize>],
    opts: &Options,
) -> Vec<String> {
    let all = headings_of(&pandadown::parse_with(text, opts));
    if all.len() == ranges.len() {
        return all;
    }
    let own = Options::new(opts.extensions);
    ranges
        .iter()
        .map(|r| {
            text.get(r.clone())
                .map(|t| {
                    headings_of(&pandadown::parse_with(t, &own))
                        .into_iter()
                        .next()
                        .unwrap_or_default()
                })
                .unwrap_or_default()
        })
        .collect()
}

/// The longest language kept: a class longer than this names no language
/// a page knows, and an untrusted text's would only make the event larger.
const LANGUAGE_MAX: usize = 64;

/// The first class of a fenced code block whose info string is `info`, as
/// the reader reads it in the library's format: the reader itself reads a
/// block of that info string, so that the editor's block and the
/// preview's (pandoc's `<pre class>`) always agree.
fn language(info: &str, opts: &Options) -> String {
    // (an info string with a backtick opened its block with tildes)
    let fence = if info.contains('`') { "~~~" } else { "```" };
    let doc = pandadown::parse_with(&format!("{fence}{info}\n{fence}\n"), opts);
    match doc.blocks.first() {
        Some(Block::CodeBlock(c)) => c
            .attr
            .classes
            .first()
            .map(|c| c.as_str())
            .filter(|c| c.len() <= LANGUAGE_MAX)
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    }
}

/// The tokens of `text`, read in the library's format.
pub fn tokens(text: &str, extensions: Extensions) -> Vec<u32> {
    styling(text, extensions).tokens
}

/// The styling of `text`, read in the library's format.
pub fn styling(text: &str, extensions: Extensions) -> Styling {
    let opts = Options::new(extensions);
    let mut b = Builder::new(text);
    b.read(0..text.len(), &opts);
    b.finish(&opts)
}

/// Where the grid tables that pandadown's table model reads begin in
/// `part` (whose spans are `spans`), which the editor's helpers act in
/// (`grid-table`, inside the table's span: not a crooked one, whose cells
/// overlap; DESIGN, "Tables in the text").
fn grids(part: &str, spans: &[Span], opts: &Options) -> Vec<usize> {
    match spans.iter().any(|s| s.kind == SpanKind::TableBorder) {
        true => pandadown::table::tables(part, opts)
            .iter()
            .filter(|t| t.kind == pandadown::table::TableKind::Grid)
            .map(|t| t.table_range.start)
            .collect(),
        false => Vec::new(),
    }
}

/// Tokens made in the text's order, with the code blocks' languages and
/// a notebook's cells.
struct Builder<'a> {
    text: &'a str,
    units: Units<'a>,
    out: Vec<u32>,
    last: u32,
    languages: Vec<String>,
    cells: Vec<Option<CellShown>>,
    /// Where each heading span is, in the text's bytes.
    headings: Vec<std::ops::Range<usize>>,
    /// Where the link reference definitions and the notes' are.
    definitions: Vec<std::ops::Range<usize>>,
    /// Where the blocks the preview's finer map uses begin, in the text's
    /// bytes, and their kinds (`Styling::anchors`).
    anchors: Vec<(usize, crate::render::Inner)>,
    /// The languages of the info strings met (a document's blocks mostly
    /// share a few).
    known: HashMap<String, String>,
}

impl<'a> Builder<'a> {
    fn new(text: &'a str) -> Builder<'a> {
        Builder {
            text,
            units: Units {
                text,
                byte: 0,
                units: 0,
            },
            out: Vec::new(),
            last: 0,
            languages: Vec::new(),
            cells: Vec::new(),
            headings: Vec::new(),
            definitions: Vec::new(),
            anchors: Vec::new(),
            known: HashMap::new(),
        }
    }

    fn token(&mut self, byte: usize, what: u32) {
        let at = self.units.at(byte);
        self.out.extend([at - self.last, what]);
        self.last = at;
    }

    /// The spans of `range` of the text, read on its own.
    fn read(&mut self, range: std::ops::Range<usize>, opts: &Options) {
        let part = &self.text[range.clone()];
        let spans = pandadown::source_spans(part, opts);
        let grids = grids(part, &spans, opts);
        self.put(&spans, &grids, range.start, part, opts);
    }

    /// Tokens for `spans`, in `part` of the text, which begins at `at`;
    /// `grids`: where its grid tables begin in `part`.
    fn put(&mut self, spans: &[Span], grids: &[usize], at: usize, part: &str, opts: &Options) {
        // where the open spans end
        let mut open: Vec<usize> = Vec::new();
        for s in spans {
            if let Some(kind) = crate::render::Inner::of(s.kind) {
                self.anchors.push((at + s.range.start, kind));
            }
            if matches!(
                s.kind,
                SpanKind::LinkDefinition | SpanKind::FootnoteDefinition
            ) {
                // (a note's label only: what its text says is no
                // heading's)
                let r = at + s.range.start..at + s.range.end;
                let label = self
                    .text
                    .get(r.clone())
                    .and_then(|t| t.find("]:"))
                    .map_or(r.end, |n| r.start + n + 2);
                self.definitions.push(r.start..label.min(r.end));
            }
            let Some(id) = style(s.kind) else { continue };
            while let Some(&end) = open.last()
                && end <= s.range.start
            {
                self.token(at + end, 0);
                open.pop();
            }
            // (spans nest or are apart; one that crossed the span it is in
            // would end with it)
            let end = open.last().map_or(s.range.end, |&e| e.min(s.range.end));
            if end <= s.range.start {
                continue;
            }
            self.token(at + s.range.start, id as u32 + 1);
            open.push(end);
            match s.kind {
                SpanKind::Heading(_) => self.headings.push(at + s.range.start..at + end),
                SpanKind::CodeBlock => self.languages.push(String::new()),
                // (inside the code block it belongs to, the last one)
                SpanKind::InfoString => {
                    if let Some(info) = part.get(s.range.clone()) {
                        let language = self
                            .known
                            .entry(info.to_string())
                            .or_insert_with(|| language(info, opts))
                            .clone();
                        if let Some(last) = self.languages.last_mut() {
                            *last = language;
                        }
                    }
                }
                _ => {}
            }
            if s.kind == SpanKind::Table && grids.binary_search(&s.range.start).is_ok() {
                self.token(at + s.range.start, Id::GridTable as u32 + 1);
                open.push(end);
            }
        }
        while let Some(end) = open.pop() {
            self.token(at + end, 0);
        }
    }

    fn finish(mut self, opts: &Options) -> Styling {
        let headings = heading_texts(self.text, &self.headings, &self.definitions, opts);
        while self.languages.last().is_some_and(String::is_empty) {
            self.languages.pop();
        }
        while self.cells.last().is_some_and(Option::is_none) {
            self.cells.pop();
        }
        // their lines, counted in one pass (a notebook's header is read
        // first: in order all the same)
        self.anchors.sort_by_key(|a| a.0);
        let (mut byte, mut line) = (0, 1u32);
        let bytes = self.text.as_bytes();
        let anchors = self
            .anchors
            .iter()
            .map(|&(at, kind)| {
                let at = at.min(bytes.len());
                line += bytes[byte..at].iter().filter(|&&c| c == b'\n').count() as u32;
                byte = at;
                (line, kind)
            })
            .collect();
        Styling {
            tokens: self.out,
            languages: self.languages,
            cells: self.cells,
            headings,
            anchors,
        }
    }
}

/// The styling of a notebook's text (DESIGN, "Notebooks in the editor"),
/// cell by cell as `layout` (`Notebook::layout`) has them: the header read
/// on its own (a metadata block), and each cell in a span of its kind
/// (`cell-markdown`, `cell-code`, `cell-raw`): the Markdown cells read as
/// one document (pandadown's fragments: a reference or a note whose
/// definition is in another cell is styled as the link or note it is; an
/// emphasis or a fence left open in one cell does not reach the next), a
/// code cell read on its own (a fenced block: its code is coloured as a
/// note's), a raw cell not read (it is not Markdown: its lines are
/// quiet). For each code cell, what `shown` says is shown under it (by
/// the notebook's cell it stands for).
pub fn notebook(
    text: &str,
    layout: &crate::notebook::Layout,
    shown: &dyn Fn(usize) -> Option<CellShown>,
    extensions: Extensions,
) -> Styling {
    use crate::notebook::CellType;
    let opts = Options::new(extensions);
    let mut b = Builder::new(text);
    let fits = |r: &std::ops::Range<usize>, from: usize| {
        r.start >= from
            && r.start <= r.end
            && r.end <= text.len()
            && text.is_char_boundary(r.start)
            && text.is_char_boundary(r.end)
    };
    // the Markdown cells' spans, read as one document, in the text's
    // offsets; each cell takes its own in turn
    let fragments = crate::render::markdown_fragments(&crate::render::readable_cells(text, layout));
    let shared_opts = Options {
        fragments,
        ..Options::new(extensions)
    };
    let (shared, shared_grids) = match shared_opts.fragments.is_empty() {
        true => (Vec::new(), Vec::new()),
        false => {
            let spans = pandadown::source_spans(text, &shared_opts);
            let grids = grids(text, &spans, &shared_opts);
            (spans, grids)
        }
    };
    let mut next = 0;
    let mut from = 0;
    if !layout.header.is_empty() && fits(&layout.header, 0) {
        b.read(layout.header.clone(), &opts);
        from = layout.header.end;
    }
    for cell in &layout.cells {
        // (the library's cells are in order and apart; one that was not
        // would be left unstyled)
        if !fits(&cell.range, from) {
            continue;
        }
        from = cell.range.end;
        let id = match cell.kind {
            CellType::Markdown => Id::CellMarkdown,
            CellType::Code => Id::CellCode,
            CellType::Raw => Id::CellRaw,
        };
        b.token(cell.range.start, id as u32 + 1);
        match cell.kind {
            CellType::Markdown => {
                let r = &cell.range;
                while next < shared.len() && shared[next].range.start < r.start {
                    next += 1;
                }
                let end = next + shared[next..].partition_point(|s| s.range.start < r.end);
                b.put(&shared[next..end], &shared_grids, 0, text, &opts);
                next = end;
            }
            CellType::Code => b.read(cell.range.clone(), &opts),
            CellType::Raw => {}
        }
        b.token(cell.range.end, 0);
        if cell.kind == CellType::Code {
            let s = cell.notebook_cell.and_then(shown);
            b.cells.push(s);
        }
    }
    // (the headings are the Markdown cells', read as one document)
    b.finish(&shared_opts)
}

/// The tokens of a TaskPaper outline (DESIGN, "TaskPaper"), from
/// pandadown's `taskpaper::spans`: each item's line (`tp-project`,
/// `tp-task`, `tp-note`), the same line again as `tp-finished` when the
/// item or an ancestor is done or cancelled, and inside it its pieces: a
/// task's `- ` (`tp-task-marker`, or `tp-task-marker-done` when the task
/// carries its own `@done` and no `@cancelled`: the box the page draws is
/// ticked), its text (`tp-body`), a project's colon, and each tag with its
/// name and its value. Indentation has no style. No languages.
pub fn taskpaper(text: &str) -> Styling {
    use pandadown::taskpaper::{SpanKind as T, State};
    let spans = pandadown::taskpaper::spans(text);
    // each line's own `@done` and `@cancelled` (the spans' state is the
    // item's with its ancestors'): its tag names, which follow its line
    let mut own_done = vec![false; spans.len()];
    let mut line = 0;
    let mut tags = (false, false);
    let close = |own_done: &mut Vec<bool>, line: usize, tags: (bool, bool)| {
        if let Some(d) = own_done.get_mut(line) {
            *d = tags.0 && !tags.1;
        }
    };
    for (i, s) in spans.iter().enumerate() {
        if s.kind.is_line() {
            close(&mut own_done, line, tags);
            line = i;
            tags = (false, false);
        } else if s.kind == T::TagName {
            match text.get(s.range.clone()) {
                Some("@done") => tags.0 = true,
                Some("@cancelled") => tags.1 = true,
                _ => {}
            }
        }
    }
    close(&mut own_done, line, tags);
    let mut out = Vec::with_capacity(4 * spans.len());
    let mut units = Units {
        text,
        byte: 0,
        units: 0,
    };
    let mut last = 0;
    let mut token = |byte: usize, what: u32| {
        let at = units.at(byte);
        out.extend([at - last, what]);
        last = at;
    };
    let mut open: Vec<usize> = Vec::new();
    let mut push = |start: usize, end: usize, id: Id, token: &mut dyn FnMut(usize, u32)| {
        while let Some(&e) = open.last()
            && e <= start
        {
            token(e, 0);
            open.pop();
        }
        let end = open.last().map_or(end, |&e| e.min(end));
        if end <= start {
            return;
        }
        token(start, id as u32 + 1);
        open.push(end);
    };
    let mut line = 0;
    for (i, s) in spans.iter().enumerate() {
        let (a, b) = (s.range.start, s.range.end);
        let id = match s.kind {
            T::Project => Id::TpProject,
            T::Task => Id::TpTask,
            T::Note => Id::TpNote,
            T::Indent => continue,
            T::TaskMarker if own_done[line] => Id::TpTaskMarkerDone,
            T::TaskMarker => Id::TpTaskMarker,
            T::Body => Id::TpBody,
            T::Colon => Id::TpColon,
            T::Tag => Id::TpTag,
            T::TagName => Id::TpTagName,
            T::TagValue => Id::TpTagValue,
            _ => continue, // (a kind this build does not know: plain)
        };
        if s.kind.is_line() {
            line = i;
        }
        push(a, b, id, &mut token);
        if s.kind.is_line() && s.state != State::Open {
            push(a, b, Id::TpFinished, &mut token);
        }
    }
    while let Some(end) = open.pop() {
        token(end, 0);
    }
    Styling {
        tokens: out,
        languages: Vec::new(),
        cells: Vec::new(),
        headings: Vec::new(),
        anchors: Vec::new(),
    }
}

/// What turns one text's tokens into the next's: the tokens between those
/// kept at the start and at the end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    /// How many of the old tokens are kept at the start, and at the end.
    pub keep: [u32; 2],
    pub tokens: Vec<u32>,
}

/// The patch from `old` to `new`, or `None` when no token is kept (all of
/// them are sent then). A page that has `old` makes `new` of it: `keep[0]`
/// tokens of `old`, the patch's, the last `keep[1]` tokens of `old`.
pub fn patch(old: &[u32], new: &[u32]) -> Option<Patch> {
    let (a, b) = (old.len() / 2, new.len() / 2);
    let most = a.min(b);
    let token = |t: &[u32], i: usize| (t[2 * i], t[2 * i + 1]);
    let mut head = 0;
    while head < most && token(old, head) == token(new, head) {
        head += 1;
    }
    let mut tail = 0;
    while head + tail < most && token(old, a - 1 - tail) == token(new, b - 1 - tail) {
        tail += 1;
    }
    if head + tail == 0 {
        return None;
    }
    Some(Patch {
        keep: [head as u32, tail as u32],
        tokens: new[2 * head..2 * (b - tail)].to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{default_extensions, extensions};

    #[test]
    fn a_headings_words_are_the_readers_stringify() {
        let text = "# A *b* **c** {#x}\n\n## [Link](http://x.org) and `code`\n\n\
                    ### ![An image](i.png) note[^1]\n\n#### Euler: $e^{i\\pi}$ \"quoted\"\n\n\
                    > # Quoted\n\nSetext\n------\n\n[^1]: The note.\n";
        let s = styling(text, default_extensions());
        assert_eq!(
            s.headings,
            [
                "A b c",
                "Link and code",
                "An image note",
                "Euler: $e^{i\\pi}$ \u{201c}quoted\u{201d}",
                "Quoted",
                "Setext",
            ]
        );
        // one for each heading span, in order
        let spans = spans(&s.tokens);
        assert_eq!(
            spans
                .iter()
                .filter(|x| x.2.starts_with("heading-") && x.2 != "heading-marker")
                .count(),
            6
        );
        assert!(
            styling("No heading.\n", default_extensions())
                .headings
                .is_empty()
        );
        assert!(taskpaper("A:\n").headings.is_empty());
    }

    /// By hand (`cargo test --release -p panda-core -- --ignored
    /// headings_cost --nocapture`): a note of 2,000 headings styled, with
    /// and without its headings' words.
    #[test]
    #[ignore]
    fn headings_cost() {
        let mut text = String::new();
        for i in 0..2000 {
            text.push_str(&format!(
                "{} Heading *number* {i}\n\nA paragraph under heading {i}, with a [link](x.md).\n\n",
                "#".repeat(i % 3 + 1)
            ));
        }
        let opts = Options::new(default_extensions());
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..20 {
                f();
            }
            t.elapsed().as_secs_f64() * 1000.0 / 20.0
        };
        let all = time(&|| {
            styling(&text, default_extensions());
        });
        let spans = time(&|| {
            pandadown::source_spans(&text, &opts);
        });
        let tree = time(&|| {
            headings_of(&pandadown::parse_with(&text, &opts));
        });
        println!(
            "{} bytes: styling {all:.1} ms, of it the spans {spans:.1} ms and the headings' words {tree:.1} ms",
            text.len()
        );
    }

    /// The tokens read back, as a page reads them: each span's start and
    /// end (UTF-16 units) and its style's name, an outer span before those
    /// in it.
    fn spans(tokens: &[u32]) -> Vec<(u32, u32, &'static str)> {
        let name = |n: u32| match &STYLES[n as usize - 1].name {
            Cow::Borrowed(name) => *name,
            Cow::Owned(_) => unreachable!(),
        };
        let mut out: Vec<(u32, u32, &'static str)> = Vec::new();
        let mut open = Vec::new();
        let mut at = 0;
        for t in tokens.chunks(2) {
            at += t[0];
            if t[1] == 0 {
                let i: usize = open.pop().expect("an end with nothing open");
                out[i].1 = at;
            } else {
                open.push(out.len());
                out.push((at, at, name(t[1])));
            }
        }
        assert!(open.is_empty(), "a span never ended");
        out
    }

    fn of(text: &str) -> Vec<(u32, u32, &'static str)> {
        spans(&tokens(text, default_extensions()))
    }

    #[test]
    fn the_numbers_are_the_lists_places() {
        assert_eq!(STYLES[Id::Heading1 as usize].name, "heading-1");
        assert_eq!(STYLES[Id::Emphasis as usize].name, "emphasis");
        assert_eq!(STYLES[Id::HtmlTag as usize].name, "html-tag");
        assert_eq!(STYLES.len(), Id::CellRaw as usize + 1);
        // a name is a class of the page's style sheet, and names one style
        for (i, s) in STYLES.iter().enumerate() {
            assert!(
                s.name
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "{}",
                s.name
            );
            assert!(STYLES[..i].iter().all(|o| o.name != s.name), "{}", s.name);
        }
        assert_eq!(
            serde_json::to_string(&STYLES[0]).unwrap(),
            r#"{"name":"heading-1","shape":"line"}"#
        );
    }

    #[test]
    fn tokens_are_the_spans_in_order() {
        let text = "# Hi *you*\n\n> [a](u \"t\")\n";
        assert_eq!(
            of(text),
            [
                (0, 10, "heading-1"),
                (0, 1, "heading-marker"),
                (5, 10, "emphasis"),
                (5, 6, "emphasis-marker"),
                (9, 10, "emphasis-marker"),
                (12, 24, "block-quote"),
                (12, 13, "quote-marker"),
                (14, 24, "link"),
                (14, 15, "link-marker"),
                (15, 16, "link-text"),
                (16, 17, "link-marker"),
                (17, 18, "link-marker"),
                (18, 19, "link-destination"),
                (20, 23, "link-title"),
                (23, 24, "link-marker"),
            ]
        );
        // the heading's: its start, its marker's, the marker's end, ...
        let t = tokens(text, default_extensions());
        let open = |id: Id| id as u32 + 1;
        let (marker, emphasis, its) = (
            open(Id::HeadingMarker),
            open(Id::Emphasis),
            open(Id::EmphasisMarker),
        );
        assert_eq!(
            t[..12],
            [
                0,
                open(Id::Heading1),
                0,
                marker,
                1,
                0,
                4,
                emphasis,
                0,
                its,
                1,
                0
            ]
        );
        assert!(tokens("", default_extensions()).is_empty());
        assert!(tokens("plain words\n", default_extensions()).is_empty());
    }

    #[test]
    fn what_holds_blocks_has_its_markers_only() {
        // a list item and a div have no style of their own
        assert_eq!(
            of("- a\n\n::: note\nb\n:::\n"),
            [
                (0, 1, "list-marker"),
                (5, 13, "div-marker"),
                (16, 19, "div-marker")
            ]
        );
    }

    #[test]
    fn places_are_utf16() {
        // 𝑥 is two units and four bytes, é one and two
        assert_eq!(
            of("𝑥é *a*\n"),
            [
                (4, 7, "emphasis"),
                (4, 5, "emphasis-marker"),
                (6, 7, "emphasis-marker")
            ]
        );
        // the text's own places, whatever the reader does to it first: a
        // tab stays one character
        assert_eq!(
            of("-\t`c`\n")[1..],
            [(2, 5, "code"), (2, 3, "code-marker"), (4, 5, "code-marker")]
        );
    }

    #[test]
    fn the_librarys_format() {
        let wiki = extensions("pfm+wikilinks_title_after_pipe").unwrap();
        let names = |e| -> Vec<&str> {
            spans(&tokens("[[Some Page]]\n", e))
                .into_iter()
                .map(|s| s.2)
                .collect()
        };
        assert_eq!(names(wiki), ["wikilink", "link-marker", "link-marker"]);
        assert!(!names(default_extensions()).contains(&"wikilink"));
        // with a `|`: the page, then the text shown, which the editor
        // leaves alone when it hides markup
        assert_eq!(
            spans(&tokens("[[Some Page|shown]]\n", wiki)),
            [
                (0, 19, "wikilink"),
                (0, 2, "link-marker"),
                (2, 11, "link-destination"),
                (11, 12, "link-marker"),
                (12, 17, "link-text"),
                (17, 19, "link-marker"),
            ]
        );
    }

    #[test]
    fn a_grid_tables_borders_are_markers() {
        let text = "+---+----+\n| a | *b* |\n+---+----+\n";
        let got = of(text);
        assert_eq!(got[0], (0, 33, "table"));
        assert_eq!(got[1], (0, 33, "grid-table"));
        assert!(got.contains(&(0, 10, "table-border")));
        assert!(got.contains(&(11, 12, "table-pipe")));
        assert!(got.contains(&(17, 20, "emphasis")));
    }

    #[test]
    fn a_grid_table_the_model_does_not_read_is_no_grid_table() {
        // (its cells overlap: found by a search, `table/tests.rs`)
        let crooked =
            "+---+---+---+\n| a | b | c 中\n+-------+---+\n| d |中e | f||\n+---+---+---+\n";
        let names: Vec<&str> = of(crooked).into_iter().map(|s| s.2).collect();
        assert!(names.contains(&"table") && !names.contains(&"grid-table"));
        // a pipe table is none either
        let names: Vec<&str> = of("| a |\n|---|\n| b |\n")
            .into_iter()
            .map(|s| s.2)
            .collect();
        assert!(names.contains(&"table") && !names.contains(&"grid-table"));
    }

    #[test]
    fn a_code_blocks_language_is_its_first_class() {
        let languages = |text: &str| styling(text, default_extensions()).languages;
        assert_eq!(languages("```python\nx = 1\n```\n"), ["python"]);
        assert_eq!(
            languages("``` {.python .numberLines}\nx\n```\n"),
            ["python"]
        );
        assert_eq!(languages("~~~ {.haskell}\nx\n~~~\n"), ["haskell"]);
        assert_eq!(languages("```rust title\nx\n```\n"), ["rust"]);
        // Quarto's form: pandoc reads the class `{python}`; the page takes
        // the name inside the braces
        assert_eq!(languages("```{python}\nx\n```\n"), ["{python}"]);
        // one for each code block, in order, none for an indented one; the
        // empty ones at the end left out
        assert_eq!(
            languages("```\na\n```\n\n    b\n\n```js\nc\n```\n\n    d\n"),
            ["", "", "js"]
        );
        assert!(languages("    indented\n").is_empty());
        assert!(languages("plain\n").is_empty());
        // in a list and in a quote
        assert_eq!(
            languages("- item\n\n  ```c\n  x\n  ```\n\n> ```lua\n> y\n> ```\n"),
            ["c", "lua"]
        );
        // a raw block is no code block
        assert!(languages("```{=html}\n<b>\n```\n").is_empty());
        // an absurd class is none
        let long = format!("```{}\nx\n```\n", "a".repeat(LANGUAGE_MAX + 1));
        assert!(languages(&long).is_empty());
    }

    #[test]
    fn the_language_is_the_previews_class() {
        // what the page colours the editor's block by is the class of the
        // preview's `<pre>`, for every info string
        for info in [
            "python",
            " python ",
            "{.python .numberLines}",
            "{python}",
            "{#id .r}",
            "python {.numberLines}",
            "{.numberLines}",
            "c++",
            "{.c++ startFrom=\"3\"}",
            "`odd`",
            "{ .a .b }",
            "{=html}x",
        ] {
            for fence in ["```", "~~~"] {
                if fence == "```" && info.contains('`') {
                    continue;
                }
                let text = format!("{fence}{info}\nx\n{fence}\n");
                let got = styling(&text, default_extensions()).languages;
                let html = pandadown::markdown_to_html(&text, &Options::new(default_extensions()));
                let tag = html.split('>').next().unwrap_or_default();
                let class = tag
                    .split_once(" class=\"")
                    .and_then(|(_, h)| h.split(['"', ' ']).next())
                    .map(|c| c.replace("&quot;", "\""))
                    .unwrap_or_default();
                assert_eq!(
                    got.first().cloned().unwrap_or_default(),
                    class,
                    "{text:?}: {html:?}"
                );
            }
        }
    }

    fn outline(text: &str) -> Vec<(u32, u32, &'static str)> {
        spans(&taskpaper(text).tokens)
    }

    #[test]
    fn a_taskpaper_outlines_tokens() {
        let text = "Home: @weekend\n\t- buy milk @done(2026-11-01)\n\t\tskimmed\n\t- 中 @due(2026-12-01)\n";
        let got = outline(text);
        let names: Vec<&str> = got.iter().map(|s| s.2).collect();
        assert_eq!(
            names,
            [
                "tp-project",
                "tp-body",
                "tp-colon",
                "tp-tag",
                "tp-tag-name",
                "tp-task",
                "tp-finished",
                "tp-task-marker-done",
                "tp-body",
                "tp-tag",
                "tp-tag-name",
                "tp-tag-value",
                "tp-note",
                "tp-finished",
                "tp-body",
                "tp-task",
                "tp-task-marker",
                "tp-body",
                "tp-tag",
                "tp-tag-name",
                "tp-tag-value",
            ]
        );
        let at = |name: &str, n: usize| got.iter().filter(|s| s.2 == name).nth(n).unwrap();
        let u = |s: &str| s.encode_utf16().count() as u32;
        let text_of = |s: &(u32, u32, &str)| {
            let v: Vec<u16> = text.encode_utf16().collect();
            String::from_utf16(&v[s.0 as usize..s.1 as usize]).unwrap()
        };
        assert_eq!(text_of(at("tp-project", 0)), "Home: @weekend");
        assert_eq!(text_of(at("tp-colon", 0)), ":");
        assert_eq!(text_of(at("tp-task-marker-done", 0)), "- ");
        assert_eq!(text_of(at("tp-tag-name", 1)), "@done");
        assert_eq!(text_of(at("tp-tag-value", 0)), "2026-11-01");
        // the note under the done task is finished too; the last task not
        assert_eq!(text_of(at("tp-finished", 1)), "\t\tskimmed");
        assert_eq!(got.iter().filter(|s| s.2 == "tp-finished").count(), 2);
        // UTF-16 places after the CJK character
        assert_eq!(text_of(at("tp-tag-value", 1)), "2026-12-01");
        assert_eq!(at("tp-task", 1).1, u(text) - 1);
        // a task under a cancelled one, and one that is done and cancelled:
        // not ticked
        let got = outline("- a @cancelled\n\t- b @done\n- c @done @cancelled\n");
        let markers: Vec<&str> = got
            .iter()
            .map(|s| s.2)
            .filter(|n| n.starts_with("tp-task-marker"))
            .collect();
        assert_eq!(
            markers,
            ["tp-task-marker", "tp-task-marker-done", "tp-task-marker"]
        );
        assert!(taskpaper("").tokens.is_empty());
        assert!(taskpaper("\n\n").tokens.is_empty());
        // a byte order mark is no text
        assert_eq!(outline("\u{feff}A:\n")[0], (1, 3, "tp-project"));
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(1000))]
        /// Every token of an outline is in the text, paired, and a patch
        /// between two outlines makes the new tokens.
        #[test]
        fn an_outlines_tokens_pair(
            lines in proptest::collection::vec((0usize..4, 0usize..10), 0..14),
            more in proptest::collection::vec((0usize..4, 0usize..10), 0..3),
        ) {
            const PARTS: [&str; 10] = [
                "- task", "Project:", "a note", "- done @done", "- x @due(2026-01-02) @a", "Re: plan: @b(c)",
                "-", "𝑥 中 @é", "- cancelled @cancelled(why)", "",
            ];
            let text = |ls: &[(usize, usize)]| ls.iter().map(|&(d, p)| format!("{}{}\n", "\t".repeat(d), PARTS[p])).collect::<String>();
            let old = text(&lines);
            let mut next = lines.clone();
            next.extend(more);
            let new = text(&next);
            for t in [&old, &new] {
                let units = t.encode_utf16().count() as u32;
                for s in outline(t) {
                    proptest::prop_assert!(s.0 < s.1 && s.1 <= units, "{s:?} in {t:?}");
                }
            }
            let (a, b) = (taskpaper(&old).tokens, taskpaper(&new).tokens);
            if let Some(p) = patch(&a, &b) {
                proptest::prop_assert_eq!(apply(&a, &p), b);
            }
        }
    }

    /// A patch applied as a page applies it.
    fn apply(old: &[u32], p: &Patch) -> Vec<u32> {
        let (head, tail) = (2 * p.keep[0] as usize, 2 * p.keep[1] as usize);
        let mut out = old[..head].to_vec();
        out.extend(&p.tokens);
        out.extend(&old[old.len() - tail..]);
        out
    }

    fn patched(old: &str, new: &str) -> Option<Patch> {
        let (a, b) = (
            tokens(old, default_extensions()),
            tokens(new, default_extensions()),
        );
        let p = patch(&a, &b);
        if let Some(p) = &p {
            assert_eq!(apply(&a, p), b, "{old:?} to {new:?}");
        }
        p
    }

    #[test]
    fn a_patch_is_the_tokens_between() {
        let old = "# One\n\n*two* and `three`\n\n> four\n";
        // a word typed in the paragraph, after its emphasis: the code
        // span's start is further from the token before it, and no other
        // token changed
        let p = patched(old, "# One\n\n*two* and then `three`\n\n> four\n").unwrap();
        assert_eq!(p.tokens.len(), 2);
        // in the emphasis: its closing marker's start
        let p = patched(old, "# One\n\n*twoo* and `three`\n\n> four\n").unwrap();
        assert_eq!(p.tokens.len(), 2);
        // at the very end, after every token: nothing
        let p = patched("*a*\n", "*a*\n\nmore\n").unwrap();
        assert_eq!((p.keep, p.tokens.len()), ([6, 0], 0));
        // a block made a heading: its tokens, and the next one's distance
        let p = patched("a\n\nb\n\n*c*\n", "a\n\n# b\n\n*c*\n").unwrap();
        assert_eq!(p.keep, [0, 5]);
        // the same text: everything kept
        let p = patched(old, old).unwrap();
        assert!(p.tokens.is_empty());
        // nothing in common: no patch
        assert_eq!(patched("*a*\n", "# b\n"), None);
        assert_eq!(patched("", "*a*\n"), None);
        assert_eq!(patched("", ""), None);
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(1500))]
        /// Whatever the two texts, their tokens pair (every span opened is
        /// ended, in the text) and the patch, when there is one, makes the
        /// new tokens of the old.
        #[test]
        fn a_patch_makes_the_new_tokens(
            blocks in proptest::collection::vec(0usize..15, 0..12),
            edits in proptest::collection::vec((0usize..15, 0usize..15, 0usize..3), 0..4),
        ) {
            const PARTS: [&str; 15] = [
                "# Heading *two*\n", "A paragraph with `code` and [a link](u).\n", "two\nlines\\\nhere\n",
                "- item\n- [ ] other *x*\n", "> quote\n> **more**\n", "```rust\ncode\n```\n", "a note[^n] and $x^2$\n",
                "[^n]: the note\n", "$$x^2$$\n", "| a | b |\n|---|---|\n| 1 | *2* |\n", "---\n", "𝑥 é 中 ~~gone~~\n",
                "::: {.note}\nin *a* div\n:::\n", "Term\n: its definition\n",
                "+---+-----+\n| a | *b* |\n+===+=====+\n| 1 c     |\n| 2 **d** |\n+---------+\n",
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
            let (old, new) = (text(&blocks), text(&next));
            for t in [&old, &new] {
                let units = t.encode_utf16().count() as u32;
                for s in of(t) {
                    proptest::prop_assert!(s.0 < s.1 && s.1 <= units, "{s:?} in {t:?}");
                }
            }
            patched(&old, &new);
        }
    }
}

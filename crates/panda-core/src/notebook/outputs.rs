//! A code cell's outputs, as data to show: never run. Text is cut to a
//! size a page can show; HTML stays a string (only a sandboxed frame will
//! ever show it); an image's bytes are decoded when asked for, never
//! copied around as base64.

use sha2::{Digest, Sha256};

use super::json::{self, Kind, Node};

/// The most of a text output shown, in bytes (cut at a character), and in
/// lines; the rest is counted, not sent.
pub const TEXT_MAX: usize = 100_000;
pub const TEXT_MAX_LINES: usize = 2_000;
/// The largest HTML (or SVG) output shown; a larger one is named, not
/// shown (cutting HTML would break it).
pub const HTML_MAX: usize = 1 << 20;
/// The largest image decoded for showing (the library's cap on a file).
pub const IMAGE_MAX: usize = 16 << 20;
/// A plotly figure as data (plotly's own MIME type: since plotly 6 the
/// only one a kernel's output holds by default), drawn by the page with
/// plotly.js in a sealed frame (DESIGN, "Plotly figures as pictures").
pub const FIGURE: &str = "application/vnd.plotly.v1+json";
/// The largest figure drawn, as its JSON's bytes in the file: beyond, it
/// is named, not drawn. Measured (DESIGN, "Plotly figures as pictures"):
/// up to 18 MB a figure is a picture within 4.5 s in the three engines
/// (WebGL's line of 400,000 points in Chromium the slowest), 36 MB took
/// up to 9.5 s.
pub const FIGURE_MAX: usize = 16 << 20;
/// A figure's picture's size when its layout gives none (plotly's own for
/// a static picture), and the sides a layout may give (the sealed frame
/// draws within the same: `ui/frame/figure.js`).
pub const FIGURE_WIDTH: u32 = 700;
pub const FIGURE_HEIGHT: u32 = 450;
pub const FIGURE_SIDE: std::ops::RangeInclusive<f64> = 10.0..=4000.0;

/// JavaScript as an output (`IPython.display.Javascript`, `%%javascript`,
/// bokeh's loader and plots): run only live, in a trusted library.
pub const JAVASCRIPT: &str = "application/javascript";
/// The most a live opening of a cell's outputs may hand its frame: the
/// cell's outputs and the earlier cells' loaders, in bytes of their text
/// (DESIGN, "Live outputs"): beyond, the cell is not opened live, and says
/// so. Measured: 15 MB ran in under 0.5 s in the three engines; a notebook
/// over 16 MB is not opened at all, so this is the file's own bound.
pub const LIVE_MAX: usize = 16 << 20;

/// A code cell's execution count and outputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outputs {
    pub execution_count: Option<i64>,
    pub outputs: Vec<Output>,
}

/// One output: its kind, a hash of its bytes in the file (for caching:
/// the same output, the same hash), and what of it can be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub kind: OutputKind,
    pub hash: String,
    pub reprs: Vec<Repr>,
    /// It brings its own scripts ([`brings_scripts`]): shown live only,
    /// in a trusted library, at the person's act (DESIGN, "Live outputs").
    pub scripts: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputKind {
    /// `stdout` or `stderr`.
    Stream {
        name: String,
    },
    /// An exception: its name and value (the traceback is a text repr).
    Error {
        ename: String,
        evalue: String,
    },
    ExecuteResult {
        execution_count: Option<i64>,
    },
    DisplayData,
    /// An output type nbformat 4 does not have.
    Other(String),
}

/// One representation of an output, by its MIME type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repr {
    pub mime: String,
    pub kind: ReprKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReprKind {
    /// Text to show as it is (`text/plain`, a stream, a traceback with its
    /// ANSI escapes removed, `text/markdown`, `text/latex`): cut to
    /// [`TEXT_MAX`] bytes and [`TEXT_MAX_LINES`] lines, `full` its length
    /// before (in bytes).
    Text { text: String, full: usize },
    /// HTML (or an SVG image's markup), whole, for a sandboxed frame only.
    Html { html: String },
    /// An image: its bytes come from [`super::Notebook::image`]; `bytes`
    /// is its size as stored (base64, or the SVG's text).
    Image { bytes: usize },
    /// A plotly figure ([`FIGURE`]): its JSON comes from
    /// [`super::Notebook::image`]; `bytes` is its size in the file, and
    /// `width` and `height` its picture's, in pixels (its layout's, where
    /// it gives them within [`FIGURE_SIDE`], else plotly's own for a
    /// picture, [`FIGURE_WIDTH`] by [`FIGURE_HEIGHT`]), so that its place
    /// is held at its size before it is drawn.
    Figure {
        bytes: usize,
        width: u32,
        height: u32,
    },
    /// Too large to show ([`HTML_MAX`], [`IMAGE_MAX`], [`FIGURE_MAX`]):
    /// its size.
    TooLarge { bytes: usize },
    /// A type Panda does not show.
    Unshown,
}

const IMAGES: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/svg+xml",
];

fn text_of(b: &[u8], n: &Node) -> Option<String> {
    match &n.kind {
        Kind::Str { .. } => Some(json::str_at(b, n).into_owned()),
        Kind::Arr(items) => {
            let mut s = String::new();
            for it in items {
                if !it.is_str() {
                    return None;
                }
                s.push_str(&json::str_at(b, it));
            }
            Some(s)
        }
        _ => None,
    }
}

/// How many bytes a value's text holds, without building it.
fn text_len(n: &Node) -> usize {
    match &n.kind {
        Kind::Str { .. } => n.end - n.start - 2,
        Kind::Arr(items) => items.iter().map(text_len).sum(),
        _ => 0,
    }
}

fn int(b: &[u8], n: Option<&Node>) -> Option<i64> {
    let n = n?;
    matches!(n.kind, Kind::Num)
        .then(|| std::str::from_utf8(&b[n.start..n.end]).ok()?.parse().ok())
        .flatten()
}

/// Text cut for showing.
fn cut(text: String) -> ReprKind {
    let full = text.len();
    let mut end = text.len().min(TEXT_MAX);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    if let Some((i, _)) = text[..end].match_indices('\n').nth(TEXT_MAX_LINES - 1) {
        end = i + 1;
    }
    let mut text = text;
    text.truncate(end);
    ReprKind::Text { text, full }
}

/// ANSI escape sequences removed (colours, cursor moves, titles).
pub fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match it.next() {
            // CSI: parameters and intermediates, then a final byte
            Some('[') => {
                for d in it.by_ref() {
                    if ('\u{40}'..='\u{7e}').contains(&d) {
                        break;
                    }
                }
            }
            // OSC: up to BEL or ESC \
            Some(']') => {
                while let Some(d) = it.next() {
                    if d == '\u{7}' {
                        break;
                    }
                    if d == '\u{1b}' && it.peek() == Some(&'\\') {
                        it.next();
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

pub fn outputs_of(b: &[u8], cell: &Node) -> Outputs {
    let execution_count = int(b, cell.get("execution_count"));
    let items = cell.get("outputs").and_then(Node::items).unwrap_or(&[]);
    let outputs = items.iter().map(|o| output_of(b, o)).collect();
    Outputs {
        execution_count,
        outputs,
    }
}

fn output_of(b: &[u8], o: &Node) -> Output {
    let hash = {
        let d = Sha256::digest(&b[o.start..o.end]);
        d.iter().map(|x| format!("{x:02x}")).collect()
    };
    let ty = o
        .get("output_type")
        .filter(|t| t.is_str())
        .map(|t| json::str_at(b, t).into_owned())
        .unwrap_or_default();
    let s = |k: &str| {
        o.get(k)
            .filter(|t| t.is_str())
            .map(|t| json::str_at(b, t).into_owned())
            .unwrap_or_default()
    };
    let mut reprs = Vec::new();
    let kind = match ty.as_str() {
        "stream" => {
            let text = o
                .get("text")
                .and_then(|t| text_of(b, t))
                .unwrap_or_default();
            reprs.push(Repr {
                mime: "text/plain".into(),
                kind: cut(strip_ansi(&text)),
            });
            OutputKind::Stream { name: s("name") }
        }
        "error" => {
            let tb: Vec<String> = o
                .get("traceback")
                .and_then(Node::items)
                .unwrap_or(&[])
                .iter()
                .filter(|t| t.is_str())
                .map(|t| json::str_at(b, t).into_owned())
                .collect();
            reprs.push(Repr {
                mime: "text/plain".into(),
                kind: cut(strip_ansi(&tb.join("\n"))),
            });
            OutputKind::Error {
                ename: s("ename"),
                evalue: strip_ansi(&s("evalue")),
            }
        }
        "execute_result" | "display_data" => {
            if let Some(data) = o.get("data").and_then(Node::members) {
                for m in data {
                    reprs.push(Repr {
                        mime: m.key.clone(),
                        kind: repr_of(b, &m.key, &m.value),
                    });
                }
            }
            if ty == "execute_result" {
                OutputKind::ExecuteResult {
                    execution_count: int(b, o.get("execution_count")),
                }
            } else {
                OutputKind::DisplayData
            }
        }
        other => OutputKind::Other(other.to_string()),
    };
    let scripts = matches!(
        kind,
        OutputKind::ExecuteResult { .. } | OutputKind::DisplayData
    ) && o.get("data").is_some_and(|d| data_brings_scripts(b, d));
    Output {
        kind,
        hash,
        reprs,
        scripts,
    }
}

/// Whether an output's `data` brings its own scripts: JavaScript, or HTML
/// that holds a script, a handler, a frame or a `javascript:` address.
fn data_brings_scripts(b: &[u8], data: &Node) -> bool {
    if data.get(JAVASCRIPT).is_some_and(|v| text_len(v) > 0) {
        return true;
    }
    data.get("text/html")
        .and_then(|v| text_of(b, v))
        .is_some_and(|html| brings_scripts(&html))
}

/// Whether HTML brings scripts of its own: a `<script>`, an element that
/// loads a page (`<iframe>`, its `srcdoc` too, `<object>`, `<embed>`), a
/// handler attribute (`onclick=`), or a `javascript:` address. A
/// classification for what to offer, not a defence: the preview runs none
/// of it whatever this says, and a live frame is sealed whatever it holds.
pub fn brings_scripts(html: &str) -> bool {
    let low = html.to_ascii_lowercase();
    if ["<script", "<iframe", "<object", "<embed", "javascript:"]
        .iter()
        .any(|w| low.contains(w))
    {
        return true;
    }
    // a handler: ` on…=` inside a tag
    let b = low.as_bytes();
    let mut in_tag = false;
    let mut quote = 0u8;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if in_tag {
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'>' {
                in_tag = false;
            } else if (c.is_ascii_whitespace() || c == b'/')
                && b.get(i + 1) == Some(&b'o')
                && b.get(i + 2) == Some(&b'n')
            {
                let mut j = i + 3;
                while j < b.len() && b[j].is_ascii_alphabetic() {
                    j += 1;
                }
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j > i + 3 && b.get(j) == Some(&b'=') {
                    return true;
                }
            }
        } else if c == b'<' && b.get(i + 1).is_some_and(u8::is_ascii_alphabetic) {
            in_tag = true;
        }
        i += 1;
    }
    false
}

/// Whether HTML is scripts only, with nothing of its own to see (only
/// `<script>`, `<style>`, `<link>`, `<meta>` and comments): a library's
/// loader, as plotly's `notebook` renderers write it.
pub fn scripts_only(html: &str) -> bool {
    let low = html.to_ascii_lowercase();
    let mut rest = low.as_str();
    let mut scripts = false;
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return scripts;
        }
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map(|i| i + 3)
        } else if rest.starts_with("<script") {
            scripts = true;
            rest.find("</script")
                .and_then(|i| rest[i..].find('>').map(|j| i + j + 1))
        } else if rest.starts_with("<style") {
            rest.find("</style")
                .and_then(|i| rest[i..].find('>').map(|j| i + j + 1))
        } else if rest.starts_with("<link") || rest.starts_with("<meta") {
            rest.find('>').map(|i| i + 1)
        } else {
            return false;
        };
        match end {
            Some(e) => rest = &rest[e..],
            None => return false,
        }
    }
}

/// One output as a live frame shows it: its richest form among those a
/// frame can show without asking anything of the server (JavaScript, HTML,
/// an image's base64 or SVG text, plain text).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct LivePart {
    pub mime: String,
    pub text: String,
}

/// What a live opening of a cell hands its frame: the earlier cells'
/// loaders (outputs that are JavaScript, or HTML of scripts only), run
/// first, unseen, in order; then the cell's outputs, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Live {
    pub before: Vec<LivePart>,
    pub outputs: Vec<LivePart>,
}

impl Live {
    /// Its size: the bytes of its parts' text.
    pub fn bytes(&self) -> usize {
        self.before
            .iter()
            .chain(&self.outputs)
            .map(|p| p.text.len())
            .sum()
    }
}

/// An output's part for a live frame, if it has one it can show.
pub fn live_part(b: &[u8], o: &Node) -> Option<LivePart> {
    let ty = o.get("output_type").filter(|t| t.is_str())?;
    let part = |mime: &str, text: String| {
        Some(LivePart {
            mime: mime.to_string(),
            text,
        })
    };
    match json::str_at(b, ty).as_ref() {
        "stream" => part("text/plain", strip_ansi(&text_of(b, o.get("text")?)?)),
        "error" => {
            let tb: Vec<String> = o
                .get("traceback")?
                .items()?
                .iter()
                .filter(|t| t.is_str())
                .map(|t| strip_ansi(&json::str_at(b, t)))
                .collect();
            part("text/plain", tb.join("\n"))
        }
        "execute_result" | "display_data" => {
            let data = o.get("data")?;
            for mime in [
                JAVASCRIPT,
                "text/html",
                "image/png",
                "image/jpeg",
                "image/gif",
                "image/webp",
                "image/svg+xml",
                "text/plain",
            ] {
                if let Some(text) = data.get(mime).and_then(|v| text_of(b, v)) {
                    let text = if mime.starts_with("image/") && mime != "image/svg+xml" {
                        text.chars().filter(|c| !c.is_ascii_whitespace()).collect()
                    } else {
                        text
                    };
                    return part(mime, text);
                }
            }
            None
        }
        _ => None,
    }
}

/// Whether an output is a loader: JavaScript, or HTML of scripts only.
pub fn is_loader(b: &[u8], o: &Node) -> bool {
    let Some(data) = o.get("data") else {
        return false;
    };
    if data.get(JAVASCRIPT).is_some_and(|v| text_len(v) > 0) {
        return true;
    }
    data.get("text/html")
        .and_then(|v| text_of(b, v))
        .is_some_and(|h| scripts_only(&h))
}

fn repr_of(b: &[u8], mime: &str, v: &Node) -> ReprKind {
    let len = text_len(v);
    match mime {
        "text/plain" | "text/markdown" | "text/latex" => match text_of(b, v) {
            Some(t) => cut(t),
            None => ReprKind::Unshown,
        },
        "text/html" => {
            if len > HTML_MAX {
                return ReprKind::TooLarge { bytes: len };
            }
            match text_of(b, v) {
                Some(html) => ReprKind::Html { html },
                None => ReprKind::Unshown,
            }
        }
        FIGURE => {
            // an object (as nbformat keeps a JSON type), never a string
            if !matches!(v.kind, Kind::Obj(_) | Kind::Deep) {
                return ReprKind::Unshown;
            }
            let bytes = v.end - v.start;
            if bytes > FIGURE_MAX {
                return ReprKind::TooLarge { bytes };
            }
            let layout = v.get("layout");
            let side = |k: &str, dflt: u32| {
                layout
                    .and_then(|l| l.get(k))
                    .filter(|n| matches!(n.kind, Kind::Num))
                    .and_then(|n| {
                        std::str::from_utf8(&b[n.start..n.end])
                            .ok()?
                            .parse::<f64>()
                            .ok()
                    })
                    .filter(|x| FIGURE_SIDE.contains(x))
                    .map_or(dflt, |x| x.round() as u32)
            };
            ReprKind::Figure {
                bytes,
                width: side("width", FIGURE_WIDTH),
                height: side("height", FIGURE_HEIGHT),
            }
        }
        m if IMAGES.contains(&m) => {
            // base64 holds three bytes in four characters
            let decoded = if m == "image/svg+xml" {
                len
            } else {
                len / 4 * 3
            };
            if decoded > IMAGE_MAX {
                ReprKind::TooLarge { bytes: len }
            } else {
                ReprKind::Image { bytes: len }
            }
        }
        _ => ReprKind::Unshown,
    }
}

/// An output's image, decoded; or its plotly figure ([`FIGURE`]), its
/// JSON's bytes as the file holds them (an object within [`FIGURE_MAX`]).
pub fn image_of(b: &[u8], cell: &Node, output: usize, mime: &str) -> Option<Vec<u8>> {
    if !IMAGES.contains(&mime) && mime != FIGURE {
        return None;
    }
    let o = cell.get("outputs")?.items()?.get(output)?;
    let v = o.get("data")?.get(mime)?;
    if mime == FIGURE {
        return (matches!(v.kind, Kind::Obj(_) | Kind::Deep) && v.end - v.start <= FIGURE_MAX)
            .then(|| b[v.start..v.end].to_vec());
    }
    if mime == "image/svg+xml" {
        let t = text_of(b, v)?;
        return (t.len() <= IMAGE_MAX).then(|| t.into_bytes());
    }
    if text_len(v) / 4 * 3 > IMAGE_MAX + 3 {
        return None;
    }
    let t = text_of(b, v)?;
    base64(&t)
}

/// Standard base64, line breaks and spaces ignored.
fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut n = 0;
    let mut pad = 0;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                pad += 1;
                continue;
            }
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        if pad > 0 {
            return None;
        }
        acc = (acc << 6) | u32::from(v);
        n += 1;
        if n == 4 {
            out.extend_from_slice(&[(acc >> 16) as u8, (acc >> 8) as u8, acc as u8]);
            acc = 0;
            n = 0;
        }
    }
    match n {
        0 => {}
        2 => out.push((acc >> 4) as u8),
        3 => out.extend_from_slice(&[(acc >> 10) as u8, (acc >> 2) as u8]),
        _ => return None,
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGVs\nbG8h").unwrap(), b"hello!");
        assert_eq!(base64("aA==").unwrap(), b"h");
        assert!(base64("a$==").is_none());
    }

    #[test]
    fn scripts_are_told() {
        for yes in [
            "<script>x()</script>",
            "<SCRIPT src=x></SCRIPT>",
            "<iframe srcdoc=\"&lt;script&gt;\"></iframe>",
            "<div onclick=\"x()\">a</div>",
            "<img src=x onerror = 'y'>",
            "<svg/onload=x>",
            "<a href=\"JavaScript:x\">a</a>",
            "<object data=x></object>",
            "<embed src=x>",
        ] {
            assert!(brings_scripts(yes), "{yes}");
        }
        for no in [
            "<table><tr><td>1</td></tr></table>",
            "<p>on=1, one=2, online</p>",
            "<div title=\"a onclick=b\">x</div>",
            "<style>#a{color:red}</style><b>x</b>",
            "a < b onclick=c",
        ] {
            assert!(!brings_scripts(no), "{no}");
        }
        assert!(scripts_only(
            "\n <script>a</script>\n<script src=x></script> <!-- c --><style>x{}</style><link rel=x>"
        ));
        assert!(scripts_only("<SCRIPT type=module>import 'x'</SCRIPT>"));
        assert!(!scripts_only("<script>a</script><div>x</div>"));
        assert!(!scripts_only("<style>x{}</style>"));
        assert!(!scripts_only("<script>a"));
        assert!(!scripts_only(""));
    }

    #[test]
    fn ansi_removed() {
        assert_eq!(
            strip_ansi("\u{1b}[0;31mValueError\u{1b}[0m: x\u{1b}]0;title\u{7}!"),
            "ValueError: x!"
        );
    }

    #[test]
    fn text_is_cut() {
        let long = "x\n".repeat(TEXT_MAX_LINES + 10);
        match cut(long.clone()) {
            ReprKind::Text { text, full } => {
                assert_eq!(full, long.len());
                assert_eq!(text.lines().count(), TEXT_MAX_LINES);
            }
            other => panic!("{other:?}"),
        }
        match cut("é".repeat(TEXT_MAX)) {
            ReprKind::Text { text, .. } => assert!(text.len() <= TEXT_MAX),
            other => panic!("{other:?}"),
        }
    }
}

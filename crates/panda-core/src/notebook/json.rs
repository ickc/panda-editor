//! A JSON scanner that keeps where every value is in the file's bytes, so
//! that a save replaces only the values that changed and copies the rest
//! (DESIGN, "Notebooks: the text and the file"). The file is untrusted:
//! any bytes give a value or an error, in one pass, nesting bounded,
//! nothing kept beyond a few nodes per value near the top (deeper values
//! are checked and kept as their place in the file, read again when asked
//! for).

use std::borrow::Cow;

use super::py::{self, Val};

/// How deep values may nest: deeper is refused (Python's own reader stops
/// near 1000; no notebook comes near this).
pub const MAX_DEPTH: usize = 128;

/// How deep the tree of nodes is built; containers deeper are kept as
/// their place in the file. (A cell is at 2, an output at 4, its data's
/// values at 6, their lines at 7.)
const BUILD_DEPTH: usize = 8;

/// A value and where it is: `start..end` are its bytes in the file.
#[derive(Clone, Debug)]
pub struct Node {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Null,
    Bool,
    Num,
    /// `escaped`: its text holds a `\` escape (else its bytes between the
    /// quotes are its text).
    Str {
        escaped: bool,
    },
    Arr(Vec<Node>),
    Obj(Vec<Member>),
    /// An array or object deeper than the tree is built.
    Deep,
}

#[derive(Clone, Debug)]
pub struct Member {
    pub key: String,
    /// The key's bytes, quotes included.
    pub key_start: usize,
    pub key_end: usize,
    pub value: Node,
}

impl Node {
    pub fn members(&self) -> Option<&[Member]> {
        match &self.kind {
            Kind::Obj(m) => Some(m),
            _ => None,
        }
    }

    pub fn items(&self) -> Option<&[Node]> {
        match &self.kind {
            Kind::Arr(a) => Some(a),
            _ => None,
        }
    }

    pub fn member(&self, key: &str) -> Option<&Member> {
        self.members()?.iter().find(|m| m.key == key)
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        self.member(key).map(|m| &m.value)
    }

    pub fn is_str(&self) -> bool {
        matches!(self.kind, Kind::Str { .. })
    }
}

/// What was wrong, and where (a byte offset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonError {
    pub at: usize,
    pub what: &'static str,
}

/// What the scan saw of the file's way of writing strings.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    /// a character beyond ASCII written as itself
    pub raw_non_ascii: bool,
    /// a character beyond ASCII written as `\u` (Python's `ensure_ascii`)
    pub escaped_non_ascii: bool,
}

/// The file's value: its tree and what the scan saw. A byte order mark
/// before it is allowed (and kept by every save, being outside it).
pub fn parse(bytes: &[u8]) -> Result<(Node, Seen), JsonError> {
    if std::str::from_utf8(bytes).is_err() {
        let at = std::str::from_utf8(bytes)
            .err()
            .map_or(0, |e| e.valid_up_to());
        return Err(JsonError {
            at,
            what: "the file is not UTF-8",
        });
    }
    let start = if bytes.starts_with("\u{feff}".as_bytes()) {
        3
    } else {
        0
    };
    let mut s = Scanner {
        b: bytes,
        pos: start,
        seen: Seen::default(),
    };
    s.ws();
    let node = s.node(0)?;
    s.ws();
    if s.pos != bytes.len() {
        return s.err("something follows the value");
    }
    Ok((node, s.seen))
}

/// The value written at `start` (a node's start), read whole.
pub fn val_at(bytes: &[u8], start: usize) -> Result<Val, JsonError> {
    let mut s = Scanner {
        b: bytes,
        pos: start,
        seen: Seen::default(),
    };
    s.val(0)
}

/// `json.loads(text)` without Python's extensions (`NaN`, `Infinity`):
/// the value, if `text` (spaces around it allowed) is one JSON value.
pub fn loads(text: &str) -> Option<Val> {
    let mut s = Scanner {
        b: text.as_bytes(),
        pos: 0,
        seen: Seen::default(),
    };
    s.ws();
    let v = s.val(0).ok()?;
    s.ws();
    (s.pos == text.len()).then_some(v)
}

/// A string node's text.
pub fn str_at<'a>(bytes: &'a [u8], node: &Node) -> Cow<'a, str> {
    let inner = &bytes[node.start + 1..node.end - 1];
    // the scan checked that the file is UTF-8 and the escapes well formed
    let raw = std::str::from_utf8(inner).unwrap_or("");
    match node.kind {
        Kind::Str { escaped: false } => Cow::Borrowed(raw),
        _ => Cow::Owned(unescape(raw)),
    }
}

fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let b = raw.as_bytes();
    let mut i = 0;
    let mut run = 0;
    while i < b.len() {
        if b[i] != b'\\' {
            i += 1;
            continue;
        }
        out.push_str(&raw[run..i]);
        let e = b[i + 1];
        i += 2;
        match e {
            b'n' => out.push('\n'),
            b't' => out.push('\t'),
            b'r' => out.push('\r'),
            b'b' => out.push('\u{8}'),
            b'f' => out.push('\u{c}'),
            b'u' => {
                let hi = hex4(&b[i..i + 4]).unwrap_or(0xfffd);
                i += 4;
                let c = if (0xd800..0xdc00).contains(&hi) {
                    let lo = hex4(&b[i + 2..i + 6]).unwrap_or(0xdc00);
                    i += 6;
                    0x10000 + ((hi - 0xd800) << 10) + (lo - 0xdc00)
                } else {
                    hi
                };
                out.push(char::from_u32(c).unwrap_or('\u{fffd}'));
            }
            other => out.push(other as char),
        }
        run = i;
    }
    out.push_str(&raw[run..]);
    out
}

fn hex4(b: &[u8]) -> Option<u32> {
    if b.len() < 4 {
        return None;
    }
    let mut v = 0;
    for &c in &b[..4] {
        v = v * 16 + (c as char).to_digit(16)?;
    }
    Some(v)
}

struct Scanner<'a> {
    b: &'a [u8],
    pos: usize,
    seen: Seen,
}

impl Scanner<'_> {
    fn err<T>(&self, what: &'static str) -> Result<T, JsonError> {
        Err(JsonError { at: self.pos, what })
    }

    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.b.get(self.pos) {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.pos).copied()
    }

    fn lit(&mut self, word: &[u8]) -> Result<(), JsonError> {
        if self.b[self.pos..].starts_with(word) {
            self.pos += word.len();
            Ok(())
        } else {
            self.err("not a JSON value")
        }
    }

    /// One value, as a node (`depth`: how many containers it is in).
    fn node(&mut self, depth: usize) -> Result<Node, JsonError> {
        if depth > MAX_DEPTH {
            return self.err("values nest too deep");
        }
        let start = self.pos;
        let kind = match self.peek() {
            Some(b'{' | b'[') if depth >= BUILD_DEPTH => {
                self.skip(depth)?;
                Kind::Deep
            }
            Some(b'{') => {
                self.pos += 1;
                self.ws();
                let mut members: Vec<Member> = Vec::new();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                } else {
                    loop {
                        if self.peek() != Some(b'"') {
                            return self.err("a key must be a string");
                        }
                        let key_start = self.pos;
                        let escaped = self.string()?;
                        let key_end = self.pos;
                        let key = str_at(
                            self.b,
                            &Node {
                                start: key_start,
                                end: key_end,
                                kind: Kind::Str { escaped },
                            },
                        )
                        .into_owned();
                        self.ws();
                        if self.peek() != Some(b':') {
                            return self.err("a key must be followed by `:`");
                        }
                        self.pos += 1;
                        self.ws();
                        let value = self.node(depth + 1)?;
                        members.push(Member {
                            key,
                            key_start,
                            key_end,
                            value,
                        });
                        self.ws();
                        match self.peek() {
                            Some(b',') => {
                                self.pos += 1;
                                self.ws();
                            }
                            Some(b'}') => {
                                self.pos += 1;
                                break;
                            }
                            _ => return self.err("expected `,` or `}`"),
                        }
                    }
                }
                if has_duplicate(&members) {
                    self.pos = start;
                    return self.err("an object has the same key twice");
                }
                Kind::Obj(members)
            }
            Some(b'[') => {
                self.pos += 1;
                self.ws();
                let mut items = Vec::new();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                } else {
                    loop {
                        items.push(self.node(depth + 1)?);
                        self.ws();
                        match self.peek() {
                            Some(b',') => {
                                self.pos += 1;
                                self.ws();
                            }
                            Some(b']') => {
                                self.pos += 1;
                                break;
                            }
                            _ => return self.err("expected `,` or `]`"),
                        }
                    }
                }
                Kind::Arr(items)
            }
            Some(b'"') => Kind::Str {
                escaped: self.string()?,
            },
            Some(b'n') => {
                self.lit(b"null")?;
                Kind::Null
            }
            Some(b't') => {
                self.lit(b"true")?;
                Kind::Bool
            }
            Some(b'f') => {
                self.lit(b"false")?;
                Kind::Bool
            }
            Some(b'-' | b'0'..=b'9') => {
                self.number()?;
                Kind::Num
            }
            _ => return self.err("not a JSON value"),
        };
        Ok(Node {
            start,
            end: self.pos,
            kind,
        })
    }

    /// Check a container and step over it, building nothing (an explicit
    /// stack of what is open: no recursion).
    fn skip(&mut self, depth: usize) -> Result<(), JsonError> {
        let mut open: Vec<u8> = Vec::new();
        loop {
            // a value
            self.ws();
            match self.peek() {
                Some(c @ (b'{' | b'[')) => {
                    if depth + open.len() > MAX_DEPTH {
                        return self.err("values nest too deep");
                    }
                    self.pos += 1;
                    open.push(c);
                    self.ws();
                    let close = if c == b'{' { b'}' } else { b']' };
                    if self.peek() == Some(close) {
                        self.pos += 1;
                        open.pop();
                    } else {
                        if c == b'{' {
                            self.key()?;
                        }
                        continue;
                    }
                }
                Some(b'"') => {
                    self.string()?;
                }
                Some(b'n') => self.lit(b"null")?,
                Some(b't') => self.lit(b"true")?,
                Some(b'f') => self.lit(b"false")?,
                Some(b'-' | b'0'..=b'9') => self.number()?,
                _ => return self.err("not a JSON value"),
            }
            // after a value: a comma or the end of what is open
            loop {
                let Some(&c) = open.last() else {
                    return Ok(());
                };
                self.ws();
                let close = if c == b'{' { b'}' } else { b']' };
                match self.peek() {
                    Some(b',') => {
                        self.pos += 1;
                        if c == b'{' {
                            self.ws();
                            self.key()?;
                        }
                        break;
                    }
                    Some(x) if x == close => {
                        self.pos += 1;
                        open.pop();
                    }
                    _ => return self.err("expected `,` or the end of an array or object"),
                }
            }
        }
    }

    /// A key and its colon (inside `skip`: duplicates in values this deep
    /// are not looked for; they are never read).
    fn key(&mut self) -> Result<(), JsonError> {
        if self.peek() != Some(b'"') {
            return self.err("a key must be a string");
        }
        self.string()?;
        self.ws();
        if self.peek() != Some(b':') {
            return self.err("a key must be followed by `:`");
        }
        self.pos += 1;
        Ok(())
    }

    /// A string (at its quote): steps over it; whether it has escapes.
    fn string(&mut self) -> Result<bool, JsonError> {
        self.pos += 1;
        let mut escaped = false;
        loop {
            let Some(&c) = self.b.get(self.pos) else {
                return self.err("a string is not closed");
            };
            match c {
                b'"' => {
                    self.pos += 1;
                    return Ok(escaped);
                }
                b'\\' => {
                    escaped = true;
                    match self.b.get(self.pos + 1) {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => {
                            self.pos += 2;
                        }
                        Some(b'u') => {
                            let Some(u) = self.b.get(self.pos + 2..).and_then(hex4) else {
                                return self.err("a `\\u` escape needs four hex digits");
                            };
                            self.pos += 6;
                            if (0xdc00..0xe000).contains(&u) {
                                return self.err("a lone surrogate in a `\\u` escape");
                            }
                            if (0xd800..0xdc00).contains(&u) {
                                let lo = (self.b.get(self.pos..self.pos + 2) == Some(b"\\u"))
                                    .then(|| self.b.get(self.pos + 2..).and_then(hex4))
                                    .flatten();
                                match lo {
                                    Some(lo) if (0xdc00..0xe000).contains(&lo) => self.pos += 6,
                                    _ => return self.err("a lone surrogate in a `\\u` escape"),
                                }
                            }
                            if u >= 0x80 {
                                self.seen.escaped_non_ascii = true;
                            }
                        }
                        _ => return self.err("an unknown escape in a string"),
                    }
                }
                0..=0x1f => return self.err("a control character in a string"),
                0x80.. => {
                    self.seen.raw_non_ascii = true;
                    self.pos += 1;
                }
                _ => self.pos += 1,
            }
        }
    }

    fn digits(&mut self) -> usize {
        let start = self.pos;
        while let Some(b'0'..=b'9') = self.peek() {
            self.pos += 1;
        }
        self.pos - start
    }

    fn number(&mut self) -> Result<(), JsonError> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return self.err("not a number"),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if self.digits() == 0 {
                return self.err("not a number");
            }
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.pos += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.pos += 1;
            }
            if self.digits() == 0 {
                return self.err("not a number");
            }
        }
        Ok(())
    }

    /// One value, built whole as a [`Val`].
    fn val(&mut self, depth: usize) -> Result<Val, JsonError> {
        if depth > MAX_DEPTH {
            return self.err("values nest too deep");
        }
        match self.peek() {
            Some(b'{') => {
                self.pos += 1;
                self.ws();
                let mut m = py::Builder::default();
                if self.peek() == Some(b'}') {
                    self.pos += 1;
                    return Ok(Val::Map(m.finish()));
                }
                loop {
                    if self.peek() != Some(b'"') {
                        return self.err("a key must be a string");
                    }
                    let k = self.string_val()?;
                    self.ws();
                    if self.peek() != Some(b':') {
                        return self.err("a key must be followed by `:`");
                    }
                    self.pos += 1;
                    self.ws();
                    let v = self.val(depth + 1)?;
                    // Python keeps the last of a key given twice
                    m.set(&k, v);
                    self.ws();
                    match self.peek() {
                        Some(b',') => {
                            self.pos += 1;
                            self.ws();
                        }
                        Some(b'}') => {
                            self.pos += 1;
                            return Ok(Val::Map(m.finish()));
                        }
                        _ => return self.err("expected `,` or `}`"),
                    }
                }
            }
            Some(b'[') => {
                self.pos += 1;
                self.ws();
                let mut l = Vec::new();
                if self.peek() == Some(b']') {
                    self.pos += 1;
                    return Ok(Val::List(l));
                }
                loop {
                    l.push(self.val(depth + 1)?);
                    self.ws();
                    match self.peek() {
                        Some(b',') => {
                            self.pos += 1;
                            self.ws();
                        }
                        Some(b']') => {
                            self.pos += 1;
                            return Ok(Val::List(l));
                        }
                        _ => return self.err("expected `,` or `]`"),
                    }
                }
            }
            Some(b'"') => Ok(Val::Str(self.string_val()?)),
            Some(b'n') => self.lit(b"null").map(|_| Val::Null),
            Some(b't') => self.lit(b"true").map(|_| Val::Bool(true)),
            Some(b'f') => self.lit(b"false").map(|_| Val::Bool(false)),
            Some(b'-' | b'0'..=b'9') => {
                let start = self.pos;
                self.number()?;
                let text = std::str::from_utf8(&self.b[start..self.pos]).unwrap_or("0");
                Ok(number_val(text))
            }
            _ => self.err("not a JSON value"),
        }
    }

    fn string_val(&mut self) -> Result<String, JsonError> {
        let start = self.pos;
        let escaped = self.string()?;
        Ok(str_at(
            self.b,
            &Node {
                start,
                end: self.pos,
                kind: Kind::Str { escaped },
            },
        )
        .into_owned())
    }
}

/// A JSON number as Python reads it: an integer if it has no fraction or
/// exponent, else a float.
fn number_val(text: &str) -> Val {
    if text.contains(['.', 'e', 'E']) {
        Val::Float(text.parse().unwrap_or(f64::NAN))
    } else if text == "-0" {
        Val::Int("0".into())
    } else {
        Val::Int(text.to_string())
    }
}

fn has_duplicate(members: &[Member]) -> bool {
    if members.len() < 2 {
        return false;
    }
    if members.len() <= 16 {
        return members
            .iter()
            .enumerate()
            .any(|(i, m)| members[..i].iter().any(|n| n.key == m.key));
    }
    let mut keys: Vec<&str> = members.iter().map(|m| m.key.as_str()).collect();
    keys.sort_unstable();
    keys.windows(2).any(|w| w[0] == w[1])
}

// ------------------------------------------------------------ writing

/// How the file writes JSON, so that what a save writes looks like the
/// rest: its line break, its indentation unit (none: all on one line), the
/// bytes between a key and its value, between two items on one line, and
/// whether characters beyond ASCII are escaped.
#[derive(Clone, Debug)]
pub struct Style {
    pub nl: &'static str,
    pub unit: Option<String>,
    pub colon: String,
    pub comma: String,
    pub ascii: bool,
}

impl Style {
    /// nbformat's: `json.dumps(nb, indent=1, sort_keys=True,
    /// ensure_ascii=False, separators=(",", ": "))`.
    pub fn nbformat() -> Style {
        Style {
            nl: "\n",
            unit: Some(" ".into()),
            colon: ": ".into(),
            comma: ",".into(),
            ascii: false,
        }
    }

    /// The style of a file whose value is `root`.
    pub fn of(bytes: &[u8], root: &Node, seen: Seen) -> Style {
        let mut st = Style::nbformat();
        st.ascii = seen.escaped_non_ascii && !seen.raw_non_ascii;
        let Some(members) = root.members() else {
            return st;
        };
        let Some(first) = members.first() else {
            return st;
        };
        let lead = &bytes[root.start + 1..first.key_start];
        st.colon = String::from_utf8_lossy(&bytes[first.key_end..first.value.start]).into_owned();
        if let Some(nl) = lead.iter().rposition(|&c| c == b'\n') {
            st.nl = if nl > 0 && lead[nl - 1] == b'\r' {
                "\r\n"
            } else {
                "\n"
            };
            st.unit = Some(String::from_utf8_lossy(&lead[nl + 1..]).into_owned());
        } else {
            st.unit = None;
            st.comma = match members.get(1) {
                Some(second) => {
                    let between = &bytes[first.value.end..second.key_start];
                    String::from_utf8_lossy(between).trim_start().to_string()
                }
                None => ",".into(),
            };
            if !st.comma.starts_with(',') {
                st.comma = ",".into();
            }
        }
        st
    }

    /// What opens a container's items (after `[` or `{`) when its line is
    /// indented by `indent`.
    pub fn open(&self, indent: &str) -> String {
        match &self.unit {
            Some(u) => format!("{}{indent}{u}", self.nl),
            None => String::new(),
        }
    }

    /// What goes between two items.
    pub fn sep(&self, indent: &str) -> String {
        match &self.unit {
            Some(u) => format!(",{}{indent}{u}", self.nl),
            None => self.comma.clone(),
        }
    }

    /// What closes a container's items (before `]` or `}`).
    pub fn close(&self, indent: &str) -> String {
        match &self.unit {
            Some(_) => format!("{}{indent}", self.nl),
            None => String::new(),
        }
    }

    /// The indentation one level in from `indent`.
    pub fn inner(&self, indent: &str) -> String {
        match &self.unit {
            Some(u) => format!("{indent}{u}"),
            None => String::new(),
        }
    }
}

/// `v` written in `st`'s style, its first line indented by `indent`.
pub fn write_val(out: &mut String, v: &Val, indent: &str, st: &Style) {
    match v {
        Val::List(l) if !l.is_empty() => {
            out.push('[');
            out.push_str(&st.open(indent));
            let inner = st.inner(indent);
            for (i, x) in l.iter().enumerate() {
                if i > 0 {
                    out.push_str(&st.sep(indent));
                }
                write_val(out, x, &inner, st);
            }
            out.push_str(&st.close(indent));
            out.push(']');
        }
        Val::Map(m) if !m.is_empty() => {
            out.push('{');
            out.push_str(&st.open(indent));
            let inner = st.inner(indent);
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push_str(&st.sep(indent));
                }
                py::json_string(out, k, st.ascii);
                out.push_str(&st.colon);
                write_val(out, x, &inner, st);
            }
            out.push_str(&st.close(indent));
            out.push('}');
        }
        other => py::dumps_into(
            out,
            other,
            py::Dumps {
                ascii: st.ascii,
                item_sep: ",",
                key_sep: &st.colon,
            },
        ),
    }
}

/// The indentation of the line `at` is on (its spaces and tabs from the
/// line's start), or none when the file is on one line.
pub fn line_indent(bytes: &[u8], at: usize) -> String {
    let line_start = bytes[..at]
        .iter()
        .rposition(|&c| c == b'\n')
        .map_or(0, |i| i + 1);
    let ws = bytes[line_start..at]
        .iter()
        .take_while(|&&c| c == b' ' || c == b'\t')
        .count();
    String::from_utf8_lossy(&bytes[line_start..line_start + ws]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_and_strings() {
        let src = br#"{"a": [1, "x\ny", {"b": null}], "c": "\u00e9\ud83d\ude00"}"#;
        let (root, seen) = parse(src).unwrap();
        assert!(seen.escaped_non_ascii && !seen.raw_non_ascii);
        let a = root.get("a").unwrap();
        assert_eq!(&src[a.start..a.end], br#"[1, "x\ny", {"b": null}]"#);
        let s = &a.items().unwrap()[1];
        assert_eq!(str_at(src, s), "x\ny");
        assert_eq!(str_at(src, root.get("c").unwrap()), "é😀");
    }

    #[test]
    fn refusals() {
        for (bad, what) in [
            (&b"{"[..], "a key must be a string"),
            (b"{\"a\":1,\"a\":2}", "an object has the same key twice"),
            (b"\"\\ud800\"", "a lone surrogate in a `\\u` escape"),
            (b"[1] x", "something follows the value"),
            (b"\"a\x01\"", "a control character in a string"),
            (b"NaN", "not a JSON value"),
            (b"01", "something follows the value"),
            (b"\xff", "the file is not UTF-8"),
        ] {
            let e = parse(bad).unwrap_err();
            assert_eq!(e.what, what, "{:?}", String::from_utf8_lossy(bad));
        }
        let deep = "[".repeat(MAX_DEPTH + 2) + &"]".repeat(MAX_DEPTH + 2);
        assert_eq!(
            parse(deep.as_bytes()).unwrap_err().what,
            "values nest too deep"
        );
        let ok = "[".repeat(MAX_DEPTH) + &"]".repeat(MAX_DEPTH);
        assert!(parse(ok.as_bytes()).is_ok());
    }

    #[test]
    fn deep_values_are_read_again() {
        let src = br#"[[[[[[[[[[{"k": [1.5, true]}]]]]]]]]]]"#;
        let (root, _) = parse(src).unwrap();
        let v = val_at(src, root.start).unwrap();
        let mut cur = &v;
        for _ in 0..10 {
            cur = &cur.as_list().unwrap()[0];
        }
        assert_eq!(
            py::get(cur.as_map().unwrap(), "k"),
            Some(&Val::List(vec![Val::Float(1.5), Val::Bool(true)]))
        );
    }

    #[test]
    fn style_of_a_file() {
        let src = b"{\r\n\t\"a\": 1,\r\n\t\"b\": [2]\r\n}";
        let (root, seen) = parse(src).unwrap();
        let st = Style::of(src, &root, seen);
        assert_eq!(
            (st.nl, st.unit.as_deref(), st.colon.as_str()),
            ("\r\n", Some("\t"), ": ")
        );
        let src = br#"{"a":1, "b":2}"#;
        let (root, seen) = parse(src).unwrap();
        let st = Style::of(src, &root, seen);
        assert_eq!(
            (st.unit.as_deref(), st.colon.as_str(), st.comma.as_str()),
            (None, ":", ", ")
        );
        let mut out = String::new();
        write_val(
            &mut out,
            &Val::Map(vec![(
                "x".into(),
                Val::List(vec![Val::Int("1".into()), Val::Null]),
            )]),
            "",
            &st,
        );
        assert_eq!(out, r#"{"x":[1, null]}"#);
        let mut out = String::new();
        write_val(
            &mut out,
            &Val::Map(vec![
                ("x".into(), Val::List(vec![Val::Int("1".into())])),
                ("y".into(), Val::Map(vec![])),
            ]),
            " ",
            &Style::nbformat(),
        );
        assert_eq!(out, "{\n  \"x\": [\n   1\n  ],\n  \"y\": {}\n }");
    }
}

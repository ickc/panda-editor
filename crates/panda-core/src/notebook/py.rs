//! Python's own semantics, where Jupytext's output depends on them: how a
//! string is split into lines, what is a space, how `json.dumps` and
//! `repr` write a value, and dictionaries that keep their keys' order and
//! compare without it. A notebook's values are held as [`Val`].

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

/// A JSON value as Python holds it after `json.loads`: a dictionary keeps
/// the order of its keys (and compares without it); an integer keeps its
/// digits (Python's are unbounded).
#[derive(Clone, Debug)]
pub enum Val {
    Null,
    Bool(bool),
    /// Canonical digits, as `str(int)` gives them.
    Int(String),
    Float(f64),
    Str(String),
    List(Vec<Val>),
    Map(Map),
}

/// A dictionary: its keys in order, each once.
pub type Map = Vec<(String, Val)>;

impl PartialEq for Val {
    /// Python's `==`: dictionaries without regard to order, `True == 1`,
    /// `1 == 1.0`.
    fn eq(&self, other: &Val) -> bool {
        use Val::*;
        match (self, other) {
            (Null, Null) => true,
            (Str(a), Str(b)) => a == b,
            (List(a), List(b)) => a == b,
            (Map(a), Map(b)) => {
                let ib = Index::new(b);
                a.len() == b.len() && a.iter().all(|(k, v)| ib.get(k) == Some(v))
            }
            (Bool(_) | Int(_) | Float(_), Bool(_) | Int(_) | Float(_)) => {
                match (self.number(), other.number()) {
                    (Some(Num::I(a)), Some(Num::I(b))) => a == b,
                    (Some(a), Some(b)) => a.float() == b.float(),
                    _ => false,
                }
            }
            _ => false,
        }
    }
}

enum Num<'a> {
    I(&'a str),
    F(f64),
}

impl Num<'_> {
    fn float(&self) -> f64 {
        match self {
            Num::I(s) => s.parse().unwrap_or(f64::NAN),
            Num::F(f) => *f,
        }
    }
}

impl Val {
    fn number(&self) -> Option<Num<'_>> {
        match self {
            Val::Bool(true) => Some(Num::I("1")),
            Val::Bool(false) => Some(Num::I("0")),
            Val::Int(s) => Some(Num::I(s)),
            Val::Float(f) => Some(Num::F(*f)),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Val::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_map(&self) -> Option<&Map> {
        match self {
            Val::Map(m) => Some(m),
            _ => None,
        }
    }

    pub fn as_list(&self) -> Option<&[Val]> {
        match self {
            Val::List(l) => Some(l),
            _ => None,
        }
    }

    /// Python's truth: empty and zero are false.
    pub fn truthy(&self) -> bool {
        match self {
            Val::Null => false,
            Val::Bool(b) => *b,
            Val::Int(s) => s != "0",
            Val::Float(f) => *f != 0.0,
            Val::Str(s) => !s.is_empty(),
            Val::List(l) => !l.is_empty(),
            Val::Map(m) => !m.is_empty(),
        }
    }
}

/// Look-ups into a dictionary in constant time when it is large (the file
/// is untrusted: a dictionary of a million keys must not make a save
/// quadratic).
pub struct Index<'a> {
    m: &'a Map,
    at: Option<HashMap<&'a str, usize>>,
}

impl<'a> Index<'a> {
    pub fn new(m: &'a Map) -> Index<'a> {
        let at = (m.len() > 16).then(|| {
            m.iter()
                .enumerate()
                .map(|(i, (k, _))| (k.as_str(), i))
                .collect()
        });
        Index { m, at }
    }

    pub fn get(&self, key: &str) -> Option<&'a Val> {
        match &self.at {
            Some(at) => at.get(key).map(|&i| &self.m[i].1),
            None => get(self.m, key),
        }
    }
}

/// A dictionary made key by key as Python makes one: a key given twice
/// keeps its first place and its last value. Linear.
#[derive(Default)]
pub struct Builder {
    m: Map,
    at: HashMap<String, usize>,
}

impl Builder {
    pub fn set(&mut self, k: &str, v: Val) {
        match self.at.get(k) {
            Some(&i) => self.m[i].1 = v,
            None => {
                self.at.insert(k.to_string(), self.m.len());
                self.m.push((k.to_string(), v));
            }
        }
    }

    pub fn set_default(&mut self, k: &str, v: Val) {
        if !self.at.contains_key(k) {
            self.set(k, v);
        }
    }

    pub fn finish(self) -> Map {
        self.m
    }
}

/// A set of strings for membership, from a list.
pub fn set_of(keys: &[String]) -> HashSet<&str> {
    keys.iter().map(String::as_str).collect()
}

pub fn get<'a>(m: &'a Map, key: &str) -> Option<&'a Val> {
    m.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

pub fn get_mut<'a>(m: &'a mut Map, key: &str) -> Option<&'a mut Val> {
    m.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// `m[key] = v`: in its place if the key is there, else at the end.
pub fn set(m: &mut Map, key: &str, v: Val) {
    match get_mut(m, key) {
        Some(slot) => *slot = v,
        None => m.push((key.to_string(), v)),
    }
}

/// `m.setdefault(key, v)`.
pub fn set_default(m: &mut Map, key: &str, v: Val) {
    if get(m, key).is_none() {
        m.push((key.to_string(), v));
    }
}

pub fn remove(m: &mut Map, key: &str) -> Option<Val> {
    let i = m.iter().position(|(k, _)| k == key)?;
    Some(m.remove(i).1)
}

/// `m.setdefault(key, {})`, as a dictionary to change (a value of another
/// kind there is replaced, where Python would fail).
pub fn map_entry<'a>(m: &'a mut Map, key: &str) -> &'a mut Map {
    let i = match m.iter().position(|(k, _)| k == key) {
        Some(i) => {
            if !matches!(m[i].1, Val::Map(_)) {
                m[i].1 = Val::Map(Vec::new());
            }
            i
        }
        None => {
            m.push((key.to_string(), Val::Map(Vec::new())));
            m.len() - 1
        }
    };
    match &mut m[i].1 {
        Val::Map(inner) => inner,
        _ => unreachable!("set just above"),
    }
}

/// The string at `m[a][b]...`, if every step is there.
pub fn path_str<'a>(m: &'a Map, path: &[&str]) -> Option<&'a str> {
    let (last, init) = path.split_last()?;
    let mut cur = m;
    for k in init {
        cur = get(cur, k)?.as_map()?;
    }
    get(cur, last)?.as_str()
}

// ------------------------------------------------------------ strings

/// `str.isspace()` for one character (what `\s`, `strip()` and
/// `splitlines()`' neighbours treat as space).
pub fn is_space(c: char) -> bool {
    c.is_whitespace() || matches!(c, '\u{1c}'..='\u{1f}')
}

pub fn strip(s: &str) -> &str {
    s.trim_matches(is_space)
}

pub fn lstrip(s: &str) -> &str {
    s.trim_start_matches(is_space)
}

pub fn rstrip(s: &str) -> &str {
    s.trim_end_matches(is_space)
}

/// `^\s*$`.
pub fn is_blank(s: &str) -> bool {
    s.chars().all(is_space)
}

/// The characters `str.splitlines()` breaks lines at (`\r\n` is one).
fn is_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\r'
            | '\u{b}'
            | '\u{c}'
            | '\u{1c}'
            | '\u{1d}'
            | '\u{1e}'
            | '\u{85}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

/// `str.splitlines(keepends=True)`: each line with its break, as byte
/// ranges of `s`.
pub fn line_ranges(s: &str) -> Vec<(usize, usize, usize)> {
    // (start, end of content, end with the break)
    let mut out = Vec::new();
    let mut start = 0;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if is_break(c) {
            let mut end = i + c.len_utf8();
            if c == '\r'
                && let Some(&(_, '\n')) = it.peek()
            {
                it.next();
                end += 1;
            }
            out.push((start, i, end));
            start = end;
        }
    }
    if start < s.len() {
        out.push((start, s.len(), s.len()));
    }
    out
}

/// `str.splitlines()`.
pub fn splitlines(s: &str) -> Vec<&str> {
    line_ranges(s)
        .into_iter()
        .map(|(a, b, _)| &s[a..b])
        .collect()
}

/// `str.splitlines(True)`.
pub fn splitlines_keepends(s: &str) -> Vec<&str> {
    line_ranges(s)
        .into_iter()
        .map(|(a, _, c)| &s[a..c])
        .collect()
}

// ------------------------------------------------------------ numbers

/// `repr(float)` (and so `json.dumps` of a finite float).
pub fn float_repr(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf" } else { "-inf" }.into();
    }
    // the shortest digits that read back, from Rust; the layout, Python's
    let sci = format!("{f:e}");
    let (mant, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let (neg, mant) = match mant.strip_prefix('-') {
        Some(m) => (true, m),
        None => (false, mant),
    };
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let mut out = String::new();
    if neg {
        out.push('-');
    }
    if (-4..16).contains(&exp) {
        if exp >= 0 {
            let int_len = exp as usize + 1;
            if digits.len() <= int_len {
                out.push_str(&digits);
                out.extend(std::iter::repeat_n('0', int_len - digits.len()));
                out.push_str(".0");
            } else {
                out.push_str(&digits[..int_len]);
                out.push('.');
                out.push_str(&digits[int_len..]);
            }
        } else {
            out.push_str("0.");
            out.extend(std::iter::repeat_n('0', (-exp - 1) as usize));
            out.push_str(&digits);
        }
    } else {
        out.push_str(&digits[..1]);
        if digits.len() > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        let _ = write!(out, "e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs());
    }
    out
}

// ------------------------------------------------------------ json.dumps

/// How `json.dumps` writes: `ensure_ascii`, and the separators.
#[derive(Clone, Copy, Debug)]
pub struct Dumps<'a> {
    pub ascii: bool,
    pub item_sep: &'a str,
    pub key_sep: &'a str,
}

/// `json.dumps(v)` with its defaults (`ensure_ascii=True`, `", "`,
/// `": "`), as Jupytext writes cell metadata.
pub fn dumps(v: &Val) -> String {
    let mut out = String::new();
    dumps_into(
        &mut out,
        v,
        Dumps {
            ascii: true,
            item_sep: ", ",
            key_sep: ": ",
        },
    );
    out
}

pub fn dumps_into(out: &mut String, v: &Val, d: Dumps) {
    match v {
        Val::Null => out.push_str("null"),
        Val::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Val::Int(s) => out.push_str(s),
        Val::Float(f) => out.push_str(&json_float(*f)),
        Val::Str(s) => json_string(out, s, d.ascii),
        Val::List(l) => {
            out.push('[');
            for (i, x) in l.iter().enumerate() {
                if i > 0 {
                    out.push_str(d.item_sep);
                }
                dumps_into(out, x, d);
            }
            out.push(']');
        }
        Val::Map(m) => {
            out.push('{');
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push_str(d.item_sep);
                }
                json_string(out, k, d.ascii);
                out.push_str(d.key_sep);
                dumps_into(out, x, d);
            }
            out.push('}');
        }
    }
}

/// A float as `json.dumps` writes it.
pub fn json_float(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else {
        float_repr(f)
    }
}

/// A string as `json.dumps` writes it, with `ensure_ascii` or without.
pub fn json_string(out: &mut String, s: &str, ascii: bool) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if ascii && (c as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "\\u{u:04x}");
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_as_python_writes_them() {
        for (f, s) in [
            (1.0, "1.0"),
            (0.1, "0.1"),
            (1e16, "1e+16"),
            (1e15, "1000000000000000.0"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (-2.5e-7, "-2.5e-07"),
            (123456789012345678.0, "1.2345678901234568e+17"),
            (1e100, "1e+100"),
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (2.5, "2.5"),
            (12345.678, "12345.678"),
        ] {
            assert_eq!(float_repr(f), s, "{f}");
        }
    }

    #[test]
    fn lines_as_python_splits_them() {
        assert_eq!(
            splitlines("a\nb\r\nc\rd\u{c}e\u{2028}f\n"),
            ["a", "b", "c", "d", "e", "f"]
        );
        assert_eq!(splitlines(""), Vec::<&str>::new());
        assert_eq!(splitlines("\n"), [""]);
        assert_eq!(splitlines_keepends("a\r\nb"), ["a\r\n", "b"]);
    }

    #[test]
    fn dumps_as_python() {
        let v = Val::Map(vec![
            (
                "a".into(),
                Val::List(vec![Val::Str("é\"\u{1}".into()), Val::Int("3".into())]),
            ),
            ("b".into(), Val::Str("😀".into())),
        ]);
        let bs = "\\";
        let want =
            format!("{{\"a\": [\"{bs}u00e9{bs}\"{bs}u0001\", 3], \"b\": \"{bs}ud83d{bs}ude00\"}}");
        assert_eq!(dumps(&v), want);
    }

    #[test]
    fn dictionaries_compare_without_order() {
        let a = Val::Map(vec![
            ("x".into(), Val::Int("1".into())),
            ("y".into(), Val::Null),
        ]);
        let b = Val::Map(vec![("y".into(), Val::Null), ("x".into(), Val::Float(1.0))]);
        assert_eq!(a, b);
    }
}

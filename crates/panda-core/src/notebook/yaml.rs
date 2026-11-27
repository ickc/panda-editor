//! The YAML of a text notebook's header, as Jupytext writes and reads it:
//! PyYAML's `safe_dump(..., default_flow_style=False)` (its emitter's
//! rules for indentation, scalar styles and folding at 80 columns, ported
//! from PyYAML 6.0.3, MIT: `LICENSE-pyyaml.txt`) and `safe_load` (YAML 1.1's
//! implicit types, read with saphyr-parser's events).

use saphyr_parser::{Event, Parser, ScalarStyle};

use super::py::{self, Val};

// ------------------------------------------------------------ safe_dump

/// `yaml.safe_dump(v, default_flow_style=False)`: keys sorted, two spaces
/// of indentation, characters beyond ASCII escaped, lines folded at 80.
pub fn safe_dump(v: &Val) -> String {
    let mut e = Emitter {
        out: String::new(),
        column: 0,
        indent: None,
        indents: Vec::new(),
        whitespace: true,
        indention: true,
        flow_level: 0,
        mapping_context: false,
        simple_key_context: false,
    };
    e.node(v, false, false);
    // the document's end
    e.write_indent();
    e.out
}

const BEST_INDENT: usize = 2;
const BEST_WIDTH: usize = 80;

struct Emitter {
    out: String,
    column: usize,
    indent: Option<usize>,
    indents: Vec<Option<usize>>,
    whitespace: bool,
    indention: bool,
    flow_level: usize,
    mapping_context: bool,
    simple_key_context: bool,
}

/// What `analyze_scalar` finds of a scalar.
struct Analysis {
    empty: bool,
    multiline: bool,
    allow_flow_plain: bool,
    allow_block_plain: bool,
    allow_single_quoted: bool,
}

fn is_yaml_break(c: char) -> bool {
    matches!(c, '\n' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

fn is_yaml_ws(c: char) -> bool {
    matches!(
        c,
        '\0' | ' ' | '\t' | '\r' | '\n' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

fn analyze(s: &str) -> Analysis {
    if s.is_empty() {
        return Analysis {
            empty: true,
            multiline: false,
            allow_flow_plain: false,
            allow_block_plain: true,
            allow_single_quoted: true,
        };
    }
    let chars: Vec<char> = s.chars().collect();
    let n = chars.len();
    let (mut block_ind, mut flow_ind, mut line_breaks, mut special) = (false, false, false, false);
    let (mut leading_space, mut leading_break, mut trailing_space, mut trailing_break) =
        (false, false, false, false);
    let (mut break_space, mut space_break) = (false, false);
    if s.starts_with("---") || s.starts_with("...") {
        block_ind = true;
        flow_ind = true;
    }
    let mut preceded_by_ws = true;
    let mut followed_by_ws = n == 1 || is_yaml_ws(chars[1]);
    let (mut prev_space, mut prev_break) = (false, false);
    for (i, &ch) in chars.iter().enumerate() {
        if i == 0 {
            if "#,[]{}&*!|>'\"%@`".contains(ch) {
                flow_ind = true;
                block_ind = true;
            }
            if ch == '?' || ch == ':' {
                flow_ind = true;
                if followed_by_ws {
                    block_ind = true;
                }
            }
            if ch == '-' && followed_by_ws {
                flow_ind = true;
                block_ind = true;
            }
        } else {
            if ",?[]{}".contains(ch) {
                flow_ind = true;
            }
            if ch == ':' {
                flow_ind = true;
                if followed_by_ws {
                    block_ind = true;
                }
            }
            if ch == '#' && preceded_by_ws {
                flow_ind = true;
                block_ind = true;
            }
        }
        if is_yaml_break(ch) {
            line_breaks = true;
        }
        if !(ch == '\n' || ('\x20'..='\x7e').contains(&ch)) {
            // allow_unicode is off: any other character is special
            special = true;
        }
        if ch == ' ' {
            if i == 0 {
                leading_space = true;
            }
            if i == n - 1 {
                trailing_space = true;
            }
            if prev_break {
                break_space = true;
            }
            prev_space = true;
            prev_break = false;
        } else if is_yaml_break(ch) {
            if i == 0 {
                leading_break = true;
            }
            if i == n - 1 {
                trailing_break = true;
            }
            if prev_space {
                space_break = true;
            }
            prev_space = false;
            prev_break = true;
        } else {
            prev_space = false;
            prev_break = false;
        }
        preceded_by_ws = is_yaml_ws(ch);
        followed_by_ws = i + 2 >= n || is_yaml_ws(chars[i + 2]);
    }
    let (mut flow_plain, mut block_plain, mut single) = (true, true, true);
    if leading_space || leading_break || trailing_space || trailing_break {
        flow_plain = false;
        block_plain = false;
    }
    if break_space {
        flow_plain = false;
        block_plain = false;
        single = false;
    }
    if space_break || special {
        flow_plain = false;
        block_plain = false;
        single = false;
    }
    if line_breaks {
        flow_plain = false;
        block_plain = false;
    }
    if flow_ind {
        flow_plain = false;
    }
    if block_ind {
        block_plain = false;
    }
    Analysis {
        empty: false,
        multiline: line_breaks,
        allow_flow_plain: flow_plain,
        allow_block_plain: block_plain,
        allow_single_quoted: single,
    }
}

impl Emitter {
    fn increase_indent(&mut self, flow: bool, indentless: bool) {
        self.indents.push(self.indent);
        self.indent = match self.indent {
            None => Some(if flow { BEST_INDENT } else { 0 }),
            Some(i) if !indentless => Some(i + BEST_INDENT),
            same => same,
        };
    }

    fn pop_indent(&mut self) {
        self.indent = self.indents.pop().flatten();
    }

    fn write(&mut self, data: &str) {
        self.column += data.chars().count();
        self.out.push_str(data);
    }

    fn write_indicator(&mut self, ind: &str, need_ws: bool, whitespace: bool, indention: bool) {
        if self.whitespace || !need_ws {
            self.write(ind);
        } else {
            self.write(&format!(" {ind}"));
        }
        self.whitespace = whitespace;
        self.indention = self.indention && indention;
    }

    fn write_indent(&mut self) {
        let indent = self.indent.unwrap_or(0);
        if !self.indention || self.column > indent || (self.column == indent && !self.whitespace) {
            self.write_line_break(None);
        }
        if self.column < indent {
            self.whitespace = true;
            let pad = " ".repeat(indent - self.column);
            self.write(&pad);
        }
    }

    fn write_line_break(&mut self, data: Option<char>) {
        self.whitespace = true;
        self.indention = true;
        self.column = 0;
        self.out.push(data.unwrap_or('\n'));
    }

    fn node(&mut self, v: &Val, mapping: bool, simple_key: bool) {
        self.mapping_context = mapping;
        self.simple_key_context = simple_key;
        match v {
            Val::List(l) if l.is_empty() => self.empty_flow("[", "]"),
            Val::Map(m) if m.is_empty() => self.empty_flow("{", "}"),
            Val::List(l) => {
                let indentless = self.mapping_context && !self.indention;
                self.increase_indent(false, indentless);
                for x in l {
                    self.write_indent();
                    self.write_indicator("-", true, false, true);
                    self.node(x, false, false);
                }
                self.pop_indent();
            }
            Val::Map(m) => {
                self.increase_indent(false, false);
                let mut sorted: Vec<&(String, Val)> = m.iter().collect();
                sorted.sort_by(|a, b| a.0.cmp(&b.0));
                for (k, x) in sorted {
                    self.write_indent();
                    let key = Val::Str(k.clone());
                    let a = analyze(k);
                    let simple = k.chars().count() < 128 && !a.empty && !a.multiline;
                    if simple {
                        self.node(&key, true, true);
                        self.write_indicator(":", false, false, false);
                        self.node(x, true, false);
                    } else {
                        self.write_indicator("?", true, false, true);
                        self.node(&key, true, false);
                        self.write_indent();
                        self.write_indicator(":", true, false, true);
                        self.node(x, true, false);
                    }
                }
                self.pop_indent();
            }
            scalar => {
                self.increase_indent(true, false);
                let (text, implicit_plain) = represent(scalar);
                self.scalar(&text, implicit_plain);
                self.pop_indent();
            }
        }
    }

    fn empty_flow(&mut self, open: &str, close: &str) {
        self.write_indicator(open, true, true, false);
        self.flow_level += 1;
        self.increase_indent(true, false);
        self.pop_indent();
        self.flow_level -= 1;
        self.write_indicator(close, false, false, false);
    }

    fn scalar(&mut self, text: &str, implicit_plain: bool) {
        let a = analyze(text);
        let style = if implicit_plain
            && !(self.simple_key_context && (a.empty || a.multiline))
            && ((self.flow_level > 0 && a.allow_flow_plain)
                || (self.flow_level == 0 && a.allow_block_plain))
        {
            ' '
        } else if a.allow_single_quoted && !(self.simple_key_context && a.multiline) {
            '\''
        } else {
            '"'
        };
        let split = !self.simple_key_context;
        match style {
            '"' => self.write_double_quoted(text, split),
            '\'' => self.write_single_quoted(text, split),
            _ => self.write_plain(text, split),
        }
    }

    fn write_plain(&mut self, text: &str, split: bool) {
        if text.is_empty() {
            return;
        }
        if !self.whitespace {
            self.write(" ");
        }
        self.whitespace = false;
        self.indention = false;
        let t: Vec<char> = text.chars().collect();
        let (mut spaces, mut breaks) = (false, false);
        let (mut start, mut end) = (0, 0);
        while end <= t.len() {
            let ch = t.get(end).copied();
            if spaces {
                if ch != Some(' ') {
                    if start + 1 == end && self.column > BEST_WIDTH && split {
                        self.write_indent();
                        self.whitespace = false;
                        self.indention = false;
                    } else {
                        let data: String = t[start..end].iter().collect();
                        self.write(&data);
                    }
                    start = end;
                }
            } else if breaks {
                if !ch.is_some_and(is_yaml_break) {
                    if t[start] == '\n' {
                        self.write_line_break(None);
                    }
                    for &br in &t[start..end] {
                        self.write_line_break(Some(br));
                    }
                    self.write_indent();
                    self.whitespace = false;
                    self.indention = false;
                    start = end;
                }
            } else if ch.is_none_or(|c| c == ' ' || is_yaml_break(c)) {
                let data: String = t[start..end].iter().collect();
                self.write(&data);
                start = end;
            }
            if let Some(c) = ch {
                spaces = c == ' ';
                breaks = is_yaml_break(c);
            }
            end += 1;
        }
    }

    fn write_single_quoted(&mut self, text: &str, split: bool) {
        self.write_indicator("'", true, false, false);
        let t: Vec<char> = text.chars().collect();
        let (mut spaces, mut breaks) = (false, false);
        let (mut start, mut end) = (0, 0);
        while end <= t.len() {
            let ch = t.get(end).copied();
            if spaces {
                if ch != Some(' ') {
                    if start + 1 == end
                        && self.column > BEST_WIDTH
                        && split
                        && start != 0
                        && end != t.len()
                    {
                        self.write_indent();
                    } else {
                        let data: String = t[start..end].iter().collect();
                        self.write(&data);
                    }
                    start = end;
                }
            } else if breaks {
                if !ch.is_some_and(is_yaml_break) {
                    if t[start] == '\n' {
                        self.write_line_break(None);
                    }
                    for &br in &t[start..end] {
                        self.write_line_break(Some(br));
                    }
                    self.write_indent();
                    start = end;
                }
            } else if ch.is_none_or(|c| c == ' ' || is_yaml_break(c) || c == '\'') && start < end {
                let data: String = t[start..end].iter().collect();
                self.write(&data);
                start = end;
            }
            if ch == Some('\'') {
                self.write("''");
                start = end + 1;
            }
            if let Some(c) = ch {
                spaces = c == ' ';
                breaks = is_yaml_break(c);
            }
            end += 1;
        }
        self.write_indicator("'", false, false, false);
    }

    fn write_double_quoted(&mut self, text: &str, split: bool) {
        self.write_indicator("\"", true, false, false);
        let t: Vec<char> = text.chars().collect();
        let (mut start, mut end) = (0, 0);
        while end <= t.len() {
            let ch = t.get(end).copied();
            let escape = match ch {
                None => true,
                Some(c) => {
                    "\"\\\u{85}\u{2028}\u{2029}\u{feff}".contains(c)
                        || !('\x20'..='\x7e').contains(&c)
                }
            };
            if escape {
                if start < end {
                    let data: String = t[start..end].iter().collect();
                    self.write(&data);
                    start = end;
                }
                if let Some(c) = ch {
                    let data = match c {
                        '\0' => "\\0".to_string(),
                        '\x07' => "\\a".into(),
                        '\x08' => "\\b".into(),
                        '\t' => "\\t".into(),
                        '\n' => "\\n".into(),
                        '\x0b' => "\\v".into(),
                        '\x0c' => "\\f".into(),
                        '\r' => "\\r".into(),
                        '\x1b' => "\\e".into(),
                        '"' => "\\\"".into(),
                        '\\' => "\\\\".into(),
                        '\u{85}' => "\\N".into(),
                        '\u{a0}' => "\\_".into(),
                        '\u{2028}' => "\\L".into(),
                        '\u{2029}' => "\\P".into(),
                        c if (c as u32) <= 0xff => format!("\\x{:02X}", c as u32),
                        c if (c as u32) <= 0xffff => format!("\\u{:04X}", c as u32),
                        c => format!("\\U{:08X}", c as u32),
                    };
                    self.write(&data);
                    start = end + 1;
                }
            }
            if 0 < end
                && end + 1 < t.len()
                && (ch == Some(' ') || start >= end)
                && self.column + (end.saturating_sub(start)) > BEST_WIDTH
                && split
            {
                let mut data: String = t[start.min(end)..end].iter().collect();
                data.push('\\');
                if start < end {
                    start = end;
                }
                self.write(&data);
                self.write_indent();
                self.whitespace = false;
                self.indention = false;
                if t.get(start) == Some(&' ') {
                    self.write("\\");
                }
            }
            end += 1;
        }
        self.write_indicator("\"", false, false, false);
    }
}

/// A scalar's text as PyYAML's safe representer gives it, and whether it
/// may be written plain (its text resolves back to its type).
fn represent(v: &Val) -> (String, bool) {
    match v {
        Val::Null => ("null".into(), true),
        Val::Bool(b) => ((if *b { "true" } else { "false" }).into(), true),
        Val::Int(s) => (s.clone(), true),
        Val::Float(f) => {
            let s = if f.is_nan() {
                ".nan".to_string()
            } else if f.is_infinite() {
                (if *f > 0.0 { ".inf" } else { "-.inf" }).to_string()
            } else {
                let r = py::float_repr(*f).to_lowercase();
                if !r.contains('.') && r.contains('e') {
                    r.replacen('e', ".0e", 1)
                } else {
                    r
                }
            };
            (s, true)
        }
        Val::Str(s) => (s.clone(), implicit_type(s).is_none()),
        Val::List(_) | Val::Map(_) => (String::new(), true),
    }
}

// ------------------------------------------------------------ resolving

/// The type YAML 1.1 (PyYAML's resolver) gives a plain scalar, if not a
/// string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Implicit {
    Bool,
    Float,
    Int,
    Merge,
    Null,
    Timestamp,
    Value,
}

pub fn implicit_type(s: &str) -> Option<Implicit> {
    // Python's `$` also matches before a final line break
    let s = s.strip_suffix('\n').unwrap_or(s);
    let first = s.chars().next();
    let b = s.as_bytes();
    match first {
        None => return Some(Implicit::Null),
        Some(c) if "yYnNtTfFoO".contains(c) && is_bool(s) => return Some(Implicit::Bool),
        _ => {}
    }
    if let Some(c) = first {
        if "-+0123456789.".contains(c) && is_float(b) {
            return Some(Implicit::Float);
        }
        if "-+0123456789".contains(c) && is_int(b) {
            return Some(Implicit::Int);
        }
        if c == '<' && s == "<<" {
            return Some(Implicit::Merge);
        }
        if "~nN".contains(c) && matches!(s, "~" | "null" | "Null" | "NULL") {
            return Some(Implicit::Null);
        }
        if c.is_ascii_digit() && is_timestamp(b) {
            return Some(Implicit::Timestamp);
        }
        if c == '=' && s == "=" {
            return Some(Implicit::Value);
        }
    }
    None
}

fn is_bool(s: &str) -> bool {
    matches!(
        s,
        "yes"
            | "Yes"
            | "YES"
            | "no"
            | "No"
            | "NO"
            | "true"
            | "True"
            | "TRUE"
            | "false"
            | "False"
            | "FALSE"
            | "on"
            | "On"
            | "ON"
            | "off"
            | "Off"
            | "OFF"
    )
}

/// `[0-9][0-9_]*` and the like: how many of `b` from `i` are in `set`.
fn run(b: &[u8], i: usize, ok: impl Fn(u8) -> bool) -> usize {
    b[i.min(b.len())..].iter().take_while(|&&c| ok(c)).count()
}

fn digit_(c: u8) -> bool {
    c.is_ascii_digit() || c == b'_'
}

fn sign(b: &[u8]) -> usize {
    usize::from(matches!(b.first(), Some(b'-' | b'+')))
}

/// `(?::[0-5]?[0-9])+` from `i`: where it ends, if it is there.
fn sexagesimal(b: &[u8], mut i: usize) -> Option<usize> {
    let mut any = false;
    while b.get(i) == Some(&b':') {
        let d = run(b, i + 1, |c| c.is_ascii_digit());
        let ok = d == 1 || (d == 2 && b[i + 1] <= b'5');
        if !ok {
            break;
        }
        i += 1 + d;
        any = true;
    }
    any.then_some(i)
}

/// `(?:[eE][-+][0-9]+)?` from `i`: where it ends.
fn exponent(b: &[u8], i: usize) -> Option<usize> {
    if matches!(b.get(i), Some(b'e' | b'E')) && matches!(b.get(i + 1), Some(b'-' | b'+')) {
        let d = run(b, i + 2, |c| c.is_ascii_digit());
        if d > 0 {
            return Some(i + 2 + d);
        }
        return None;
    }
    Some(i)
}

fn is_float(b: &[u8]) -> bool {
    let n = b.len();
    // [-+]?[0-9][0-9_]*\.[0-9_]*(exp)?
    let s = sign(b);
    if b.get(s).is_some_and(u8::is_ascii_digit) {
        let i = s + run(b, s, digit_);
        if b.get(i) == Some(&b'.') {
            let j = i + 1 + run(b, i + 1, digit_);
            if exponent(b, j) == Some(n) {
                return true;
            }
        }
        // [-+]?[0-9][0-9_]*(:[0-5]?[0-9])+\.[0-9_]*
        if let Some(k) = sexagesimal(b, i)
            && b.get(k) == Some(&b'.')
            && k + 1 + run(b, k + 1, digit_) == n
        {
            return true;
        }
    }
    // \.[0-9][0-9_]*(exp)?
    if b.first() == Some(&b'.') && b.get(1).is_some_and(u8::is_ascii_digit) {
        let j = 1 + run(b, 1, digit_);
        if exponent(b, j) == Some(n) {
            return true;
        }
    }
    let rest = &b[s..];
    matches!(rest, b".inf" | b".Inf" | b".INF") || matches!(b, b".nan" | b".NaN" | b".NAN")
}

fn is_int(b: &[u8]) -> bool {
    let n = b.len();
    let s = sign(b);
    let r = &b[s..];
    if r.starts_with(b"0b") {
        return r.len() > 2 && r[2..].iter().all(|&c| matches!(c, b'0' | b'1' | b'_'));
    }
    if r.starts_with(b"0x") {
        return r.len() > 2 && r[2..].iter().all(|&c| c.is_ascii_hexdigit() || c == b'_');
    }
    if r.first() == Some(&b'0') {
        // 0 alone, or octal
        return r.len() == 1 || r[1..].iter().all(|&c| matches!(c, b'0'..=b'7' | b'_'));
    }
    if r.first().is_some_and(|c| (b'1'..=b'9').contains(c)) {
        let i = s + 1 + run(b, s + 1, digit_);
        if i == n {
            return true;
        }
        return sexagesimal(b, i) == Some(n);
    }
    false
}

fn is_timestamp(b: &[u8]) -> bool {
    let d = |i: usize| b.get(i).is_some_and(u8::is_ascii_digit);
    // YYYY-MM-DD
    if b.len() == 10
        && (0..4).all(d)
        && b[4] == b'-'
        && d(5)
        && d(6)
        && b[7] == b'-'
        && d(8)
        && d(9)
    {
        return true;
    }
    if !(b.len() > 5 && (0..4).all(d) && b[4] == b'-') {
        return false;
    }
    let mut i = 5;
    let take12 = |i: &mut usize| -> bool {
        let n = run(b, *i, |c| c.is_ascii_digit());
        if n == 1 || n == 2 {
            *i += n;
            true
        } else {
            false
        }
    };
    if !take12(&mut i) || b.get(i) != Some(&b'-') {
        return false;
    }
    i += 1;
    if !take12(&mut i) {
        return false;
    }
    match b.get(i) {
        Some(b'T' | b't') => i += 1,
        Some(b' ' | b'\t') => i += run(b, i, |c| c == b' ' || c == b'\t'),
        _ => return false,
    }
    if !take12(&mut i) {
        return false;
    }
    for _ in 0..2 {
        if b.get(i) != Some(&b':') || !(d(i + 1) && d(i + 2)) {
            return false;
        }
        i += 3;
    }
    if b.get(i) == Some(&b'.') {
        i += 1 + run(b, i + 1, |c| c.is_ascii_digit());
    }
    if i == b.len() {
        return true;
    }
    i += run(b, i, |c| c == b' ' || c == b'\t');
    match b.get(i) {
        Some(b'Z') => i + 1 == b.len(),
        Some(b'-' | b'+') => {
            i += 1;
            if !take12(&mut i) {
                return false;
            }
            if i == b.len() {
                return true;
            }
            b.get(i) == Some(&b':') && d(i + 1) && d(i + 2) && i + 3 == b.len()
        }
        _ => i == b.len(),
    }
}

// ------------------------------------------------------------ safe_load

/// How much aliases may copy, in nodes (a few lines of aliases to aliases
/// would otherwise make billions).
const ALIAS_BUDGET: usize = 100_000;
const MAX_DEPTH: usize = 64;

/// `yaml.safe_load(text)`, for a header's YAML: the value, or why it
/// cannot be read. A date stays a string (PyYAML would make a date, which
/// a notebook's JSON cannot hold).
pub fn safe_load(text: &str) -> Result<Val, String> {
    let mut events = Vec::new();
    for ev in Parser::new_from_str(text) {
        match ev {
            Ok((ev, _)) => events.push(ev),
            Err(e) => return Err(format!("its YAML cannot be read ({e})")),
        }
    }
    let mut it = events.into_iter().peekable();
    loop {
        match it.next() {
            Some(Event::DocumentStart(_)) => break,
            Some(Event::StreamStart | Event::Nothing) => {}
            _ => return Ok(Val::Null),
        }
    }
    if matches!(it.peek(), Some(Event::DocumentEnd)) {
        return Ok(Val::Null);
    }
    let mut l = Loader {
        anchors: Vec::new(),
        budget: ALIAS_BUDGET,
    };
    l.node(&mut it, 0)
}

struct Loader {
    anchors: Vec<Option<Val>>,
    budget: usize,
}

fn weight(v: &Val) -> usize {
    match v {
        Val::List(l) => 1 + l.iter().map(weight).sum::<usize>(),
        Val::Map(m) => 1 + m.iter().map(|(_, v)| 1 + weight(v)).sum::<usize>(),
        _ => 1,
    }
}

impl Loader {
    fn anchor(&mut self, id: usize, v: &Val) {
        if id == 0 {
            return;
        }
        if self.anchors.len() <= id {
            self.anchors.resize(id + 1, None);
        }
        self.anchors[id] = Some(v.clone());
    }

    fn node<'a, I: Iterator<Item = Event<'a>>>(
        &mut self,
        it: &mut std::iter::Peekable<I>,
        depth: usize,
    ) -> Result<Val, String> {
        if depth > MAX_DEPTH {
            return Err("its YAML nests too deep".into());
        }
        match it.next() {
            Some(Event::Scalar(s, style, anchor, tag)) => {
                let tag = tag.map(|t| format!("{}{}", t.handle, t.suffix));
                let v = scalar(&s, style, tag.as_deref())?;
                self.anchor(anchor, &v);
                Ok(v)
            }
            Some(Event::Alias(id)) => {
                let v = self
                    .anchors
                    .get(id)
                    .cloned()
                    .flatten()
                    .ok_or_else(|| "its YAML names an anchor it does not have".to_string())?;
                let w = weight(&v);
                if w > self.budget {
                    return Err("its YAML's aliases copy too much".into());
                }
                self.budget -= w;
                Ok(v)
            }
            Some(Event::SequenceStart(anchor, _)) => {
                let mut l = Vec::new();
                while !matches!(it.peek(), Some(Event::SequenceEnd) | None) {
                    l.push(self.node(it, depth + 1)?);
                }
                it.next();
                let v = Val::List(l);
                self.anchor(anchor, &v);
                Ok(v)
            }
            Some(Event::MappingStart(anchor, _)) => {
                let mut m = py::Builder::default();
                while !matches!(it.peek(), Some(Event::MappingEnd) | None) {
                    let k = self.node(it, depth + 1)?;
                    let v = self.node(it, depth + 1)?;
                    let key = match k {
                        Val::Str(s) => s,
                        Val::Int(s) => s,
                        Val::Null => "null".into(),
                        Val::Bool(b) => (if b { "true" } else { "false" }).into(),
                        Val::Float(f) => py::json_float(f),
                        _ => return Err("its YAML has a key that is not a scalar".into()),
                    };
                    m.set(&key, v);
                }
                it.next();
                let v = Val::Map(m.finish());
                self.anchor(anchor, &v);
                Ok(v)
            }
            _ => Err("its YAML cannot be read".into()),
        }
    }
}

fn scalar(s: &str, style: ScalarStyle, tag: Option<&str>) -> Result<Val, String> {
    let kind = match tag {
        Some("!!str" | "tag:yaml.org,2002:str") => return Ok(Val::Str(s.into())),
        Some("!!int" | "tag:yaml.org,2002:int") => Implicit::Int,
        Some("!!float" | "tag:yaml.org,2002:float") => Implicit::Float,
        Some("!!bool" | "tag:yaml.org,2002:bool") => Implicit::Bool,
        Some("!!null" | "tag:yaml.org,2002:null") => Implicit::Null,
        Some(t) if t != "!" => return Err(format!("its YAML has a tag Panda does not read ({t})")),
        _ => {
            if style != ScalarStyle::Plain || tag == Some("!") {
                return Ok(Val::Str(s.into()));
            }
            match implicit_type(s) {
                None | Some(Implicit::Timestamp | Implicit::Merge | Implicit::Value) => {
                    return Ok(Val::Str(s.into()));
                }
                Some(k) => k,
            }
        }
    };
    let bad = || format!("its YAML has a value that is not what its tag says ({s})");
    Ok(match kind {
        Implicit::Null => Val::Null,
        Implicit::Bool => match s.to_lowercase().as_str() {
            "yes" | "true" | "on" => Val::Bool(true),
            "no" | "false" | "off" => Val::Bool(false),
            _ => return Err(bad()),
        },
        Implicit::Int => construct_int(s).ok_or_else(bad)?,
        Implicit::Float => construct_float(s).ok_or_else(bad)?,
        _ => Val::Str(s.into()),
    })
}

fn construct_int(s: &str) -> Option<Val> {
    let v: String = s.chars().filter(|&c| c != '_').collect();
    let (neg, v) = match v.as_bytes().first() {
        Some(b'-') => (true, &v[1..]),
        Some(b'+') => (false, &v[1..]),
        _ => (false, &v[..]),
    };
    let n: u128 = if v == "0" {
        0
    } else if let Some(x) = v.strip_prefix("0b") {
        u128::from_str_radix(x, 2).ok()?
    } else if let Some(x) = v.strip_prefix("0x") {
        u128::from_str_radix(x, 16).ok()?
    } else if v.starts_with('0') {
        u128::from_str_radix(v, 8).ok()?
    } else if v.contains(':') {
        let mut acc: u128 = 0;
        for part in v.split(':') {
            acc = acc.checked_mul(60)?.checked_add(part.parse().ok()?)?;
        }
        acc
    } else {
        // any number of digits: kept as they are
        let digits = v.trim_start_matches('0');
        let digits = if digits.is_empty() { "0" } else { digits };
        return Some(Val::Int(if neg && digits != "0" {
            format!("-{digits}")
        } else {
            digits.to_string()
        }));
    };
    Some(Val::Int(if neg && n != 0 {
        format!("-{n}")
    } else {
        n.to_string()
    }))
}

fn construct_float(s: &str) -> Option<Val> {
    let v: String = s
        .chars()
        .filter(|&c| c != '_')
        .collect::<String>()
        .to_lowercase();
    let (neg, v) = match v.as_bytes().first() {
        Some(b'-') => (true, &v[1..]),
        Some(b'+') => (false, &v[1..]),
        _ => (false, &v[..]),
    };
    let f = if v == ".inf" {
        f64::INFINITY
    } else if v == ".nan" {
        f64::NAN
    } else if v.contains(':') {
        let mut acc = 0.0;
        for part in v.split(':') {
            acc = acc * 60.0 + part.parse::<f64>().ok()?;
        }
        acc
    } else {
        v.parse::<f64>().ok()?
    };
    Some(Val::Float(if neg { -f } else { f }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> Val {
        Val::Str(x.into())
    }

    #[test]
    fn dumps_a_header_as_pyyaml() {
        let v = Val::Map(vec![(
            "jupyter".into(),
            Val::Map(vec![
                (
                    "kernelspec".into(),
                    Val::Map(vec![
                        ("name".into(), s("python3")),
                        ("display_name".into(), s("Python 3")),
                        ("language".into(), s("python")),
                    ]),
                ),
                (
                    "jupytext".into(),
                    Val::Map(vec![(
                        "text_representation".into(),
                        Val::Map(vec![
                            ("format_version".into(), s("1.3")),
                            ("jupytext_version".into(), s("1.19.7")),
                            ("extension".into(), s(".md")),
                        ]),
                    )]),
                ),
                (
                    "tags".into(),
                    Val::List(vec![
                        s("a"),
                        Val::Map(vec![("x".into(), Val::Int("1".into()))]),
                    ]),
                ),
                ("empty".into(), Val::List(vec![])),
                ("odd".into(), s("yes")),
                ("uni".into(), s("é")),
                ("multi".into(), s("a\nb")),
            ]),
        )]);
        assert_eq!(
            safe_dump(&v),
            "jupyter:\n  empty: []\n  jupytext:\n    text_representation:\n      extension: .md\n      format_version: '1.3'\n      jupytext_version: 1.19.7\n  kernelspec:\n    display_name: Python 3\n    language: python\n    name: python3\n  multi: 'a\n\n    b'\n  odd: 'yes'\n  tags:\n  - a\n  - x: 1\n  uni: \"\\xE9\"\n"
        );
    }

    #[test]
    fn implicit_types_as_pyyaml() {
        for (t, k) in [
            ("1.3", Some(Implicit::Float)),
            ("1.19.7", None),
            ("3", Some(Implicit::Int)),
            ("0o7", None),
            ("017", Some(Implicit::Int)),
            ("1:30", Some(Implicit::Int)),
            ("1e5", None),
            ("1.0e+5", Some(Implicit::Float)),
            (".5", Some(Implicit::Float)),
            ("-.inf", Some(Implicit::Float)),
            ("2026-11-27", Some(Implicit::Timestamp)),
            ("2026-1-2 3:04:05.5 +01:00", Some(Implicit::Timestamp)),
            ("on", Some(Implicit::Bool)),
            ("", Some(Implicit::Null)),
            ("~", Some(Implicit::Null)),
            (".md", None),
            ("python3", None),
        ] {
            assert_eq!(implicit_type(t), k, "{t}");
        }
    }

    #[test]
    fn loads_a_header() {
        let v = safe_load(
            "jupyter:\n  a: '1.3'\n  b: 1.3\n  c: yes\n  d: [1, 0x10, ~]\n  e: \"x\\ty\"\n",
        )
        .unwrap();
        let m = py::get(v.as_map().unwrap(), "jupyter")
            .unwrap()
            .as_map()
            .unwrap();
        assert_eq!(py::get(m, "a"), Some(&s("1.3")));
        assert_eq!(py::get(m, "b"), Some(&Val::Float(1.3)));
        assert_eq!(py::get(m, "c"), Some(&Val::Bool(true)));
        assert_eq!(
            py::get(m, "d"),
            Some(&Val::List(vec![
                Val::Int("1".into()),
                Val::Int("16".into()),
                Val::Null
            ]))
        );
        assert_eq!(py::get(m, "e"), Some(&s("x\ty")));
        assert!(safe_load("a: [").is_err());
    }
}

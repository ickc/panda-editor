//! Jupytext's rules for metadata (ported from Jupytext 1.19.7,
//! `metadata_filter.py`, `cell_metadata.py` and `languages.py`; MIT,
//! Copyright (c) 2018-2026 Marc Wouts: `LICENSE-jupytext.txt`): which keys
//! a text shows, how a cell's metadata is written after its language and
//! read back, and the languages Jupytext knows.

use super::json;
use super::py::{self, Map, Val};

// ------------------------------------------------------------ languages

/// `_JUPYTER_LANGUAGES`: the magics that are languages, the scripts'
/// languages, and C#'s and F#'s names.
const JUPYTER_LANGUAGES: &[&str] = &[
    "R",
    "bash",
    "sh",
    "python",
    "python2",
    "python3",
    "coconut",
    "javascript",
    "js",
    "perl",
    "html",
    "latex",
    "markdown",
    "pypy",
    "ruby",
    "script",
    "svg",
    "matlab",
    "octave",
    "idl",
    "robotframework",
    "sas",
    "spark",
    "sql",
    "cython",
    "haskell",
    "tcl",
    "gnuplot",
    "wolfram language",
    "julia",
    "c++",
    "scheme",
    "clojure",
    "powershell",
    "q",
    "typescript",
    "scala",
    "rust",
    "csharp",
    "fsharp",
    "sos",
    "java",
    "groovy",
    "sage",
    "ocaml",
    "maxima",
    "stata",
    "jenner",
    "xonsh",
    "logtalk",
    "lua",
    "go",
    "c#",
    "f#",
    "cs",
    "fs",
];

/// `_COMMENT`: each script language's comment.
const COMMENTS: &[(&str, &str)] = &[
    ("python", "#"),
    ("coconut", "#"),
    ("R", "#"),
    ("julia", "#"),
    ("c++", "//"),
    ("scheme", ";;"),
    ("clojure", ";;"),
    ("bash", "#"),
    ("powershell", "#"),
    ("q", "/"),
    ("matlab", "%"),
    ("wolfram language", "(*"),
    ("idl", ";"),
    ("javascript", "//"),
    ("typescript", "//"),
    ("scala", "//"),
    ("rust", "//"),
    ("robotframework", "#"),
    ("csharp", "//"),
    ("fsharp", "//"),
    ("sos", "#"),
    ("java", "//"),
    ("groovy", "//"),
    ("sage", "#"),
    ("ocaml", "(*"),
    ("haskell", "--"),
    ("tcl", "#"),
    ("maxima", "/*"),
    ("gnuplot", "#"),
    ("stata", "//"),
    ("sas", "/*"),
    ("jenner", "/*"),
    ("xonsh", "#"),
    ("logtalk", "%"),
    ("lua", "--"),
    ("go", "//"),
];

pub fn comment_of(language: &str) -> Option<&'static str> {
    COMMENTS
        .iter()
        .find(|(l, _)| *l == language)
        .map(|(_, c)| *c)
}

/// `language in _JUPYTER_LANGUAGES`.
pub fn is_jupyter_language_exact(language: &str) -> bool {
    JUPYTER_LANGUAGES.contains(&language)
}

/// `language in _JUPYTER_LANGUAGES_LOWER_AND_UPPER`.
pub fn is_language_lower_or_upper(language: &str) -> bool {
    JUPYTER_LANGUAGES
        .iter()
        .any(|l| *l == language || l.to_uppercase() == language)
}

/// `is_jupyter_language`: the name in any case.
pub fn is_jupyter_language(language: &str) -> bool {
    let low = language.to_lowercase();
    JUPYTER_LANGUAGES.iter().any(|l| l.to_lowercase() == low)
}

/// `usual_language_name`.
pub fn usual_language_name(language: &str) -> String {
    let l = language.to_lowercase();
    match l.as_str() {
        "r" => "R".into(),
        _ if l.starts_with("c++") => "c++".into(),
        "octave" => "matlab".into(),
        "cs" | "c#" => "csharp".into(),
        "fs" | "f#" => "fsharp".into(),
        "sas" => "SAS".into(),
        _ => l,
    }
}

/// `default_language_from_metadata_and_ext(metadata, ".md", pop)`: the
/// notebook's language, from `jupytext.main_language` or the kernel's.
pub fn default_language(metadata: &mut Map, pop_main_language: bool) -> Option<String> {
    let main = py::path_str(metadata, &["jupytext", "main_language"]).map(str::to_string);
    let kernel = py::path_str(metadata, &["kernelspec", "language"])
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let language = main.clone().filter(|s| !s.is_empty()).or(kernel.clone());
    if pop_main_language
        && main.is_some()
        && main == kernel
        && let Some(Val::Map(j)) = py::get_mut(metadata, "jupytext")
    {
        py::remove(j, "main_language");
    }
    let language = language?;
    if language == "R" || language == "sas" {
        return Some(language);
    }
    if language.starts_with("C++") {
        return Some("c++".into());
    }
    Some(language.to_lowercase().replace('#', "sharp"))
}

// ------------------------------------------------------------ filters

/// One side of a metadata filter: every key, or these.
#[derive(Clone, Debug, PartialEq)]
pub enum Keys {
    All,
    List(Vec<String>),
}

/// `metadata_filter_as_dict`'s value: what is added, what is excluded
/// (absent: nothing said).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub additional: Option<Keys>,
    pub excluded: Option<Keys>,
}

impl Filter {
    /// A filter as Jupytext writes it in metadata: a string like
    /// `"tags,-all"`, a boolean, or a dictionary.
    pub fn from_val(v: Option<&Val>) -> Filter {
        match v {
            None | Some(Val::Null) => Filter::default(),
            Some(Val::Bool(true)) => Filter {
                additional: Some(Keys::All),
                excluded: None,
            },
            Some(Val::Bool(false)) => Filter {
                additional: None,
                excluded: Some(Keys::All),
            },
            Some(Val::Str(s)) => Filter::parse(s),
            Some(Val::Map(m)) => {
                let side = |k: &str| match py::get(m, k) {
                    Some(Val::Str(s)) if s == "all" => Some(Keys::All),
                    Some(Val::List(l)) => Some(Keys::List(
                        l.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect(),
                    )),
                    _ => None,
                };
                Filter {
                    additional: side("additional"),
                    excluded: side("excluded"),
                }
            }
            Some(_) => Filter::default(),
        }
    }

    pub fn parse(s: &str) -> Filter {
        let mut additional: Option<Vec<String>> = None;
        let mut excluded: Option<Vec<String>> = None;
        for key in s.split(',') {
            let key = py::strip(key);
            if let Some(k) = key.strip_prefix('-') {
                excluded
                    .get_or_insert_default()
                    .push(py::strip(k).to_string());
            } else if let Some(k) = key.strip_prefix('+') {
                additional
                    .get_or_insert_default()
                    .push(py::strip(k).to_string());
            } else {
                additional.get_or_insert_default().push(key.to_string());
            }
        }
        let side = |v: Option<Vec<String>>| {
            v.map(|v| {
                if v.iter().any(|k| k == "all") {
                    Keys::All
                } else {
                    Keys::List(v.into_iter().filter(|k| !k.is_empty()).collect())
                }
            })
        };
        Filter {
            additional: side(additional),
            excluded: side(excluded),
        }
    }

    /// `metadata_filter_as_string`.
    pub fn to_string_form(&self) -> String {
        let mut entries: Vec<String> = match &self.additional {
            Some(Keys::All) => vec!["all".into()],
            Some(Keys::List(l)) => l
                .iter()
                .filter(|k| !JUPYTEXT_CELL_METADATA.contains(&k.as_str()))
                .cloned()
                .collect(),
            None => Vec::new(),
        };
        match &self.excluded {
            Some(Keys::All) => entries.push("-all".into()),
            Some(Keys::List(l)) => entries.extend(l.iter().map(|e| format!("-{e}"))),
            None => {}
        }
        entries.join(",")
    }
}

/// `_JUPYTEXT_CELL_METADATA`: Jupytext's own keys in a cell's metadata.
pub const JUPYTEXT_CELL_METADATA: &[&str] = &[
    "skipline",
    "noskipline",
    "cell_marker",
    "lines_to_next_cell",
    "lines_to_end_of_cell_marker",
];

/// `_IGNORE_CELL_METADATA`: what a text never shows of a cell.
pub fn ignore_cell_metadata() -> Filter {
    let mut ex: Vec<String> = [
        "autoscroll",
        "collapsed",
        "scrolled",
        "trusted",
        "execution",
        "ExecuteTime",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    ex.extend(JUPYTEXT_CELL_METADATA.iter().map(|s| s.to_string()));
    Filter {
        additional: None,
        excluded: Some(Keys::List(ex)),
    }
}

/// `_DEFAULT_NOTEBOOK_METADATA`: what a text shows of a notebook's
/// metadata.
pub const DEFAULT_NOTEBOOK_METADATA: &[&str] = &[
    "jupytext",
    "kernelspec",
    "kernel_info",
    "orphan",
    "tocdepth",
];

pub fn default_notebook_filter() -> Filter {
    Filter {
        additional: Some(Keys::List(
            DEFAULT_NOTEBOOK_METADATA
                .iter()
                .map(|s| s.to_string())
                .collect(),
        )),
        excluded: None,
    }
}

/// `^[a-zA-Z0-9_\.@/-]+$`.
pub fn is_valid_metadata_key(k: &str) -> bool {
    !k.is_empty()
        && k.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'@' | b'/' | b'-'))
}

/// `^[a-zA-Z_\.]+[a-zA-Z0-9_\.]*$`.
pub fn is_identifier(k: &str) -> bool {
    let b = k.as_bytes();
    !b.is_empty()
        && (b[0].is_ascii_alphabetic() || matches!(b[0], b'_' | b'.'))
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.'))
}

fn second_level(keys: &[String]) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    let mut at: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for k in keys {
        if let Some((l, r)) = k.split_once('.') {
            match at.get(l) {
                Some(&i) => out[i].1.push(r.to_string()),
                None => {
                    at.insert(l, out.len());
                    out.push((l.to_string(), vec![r.to_string()]));
                }
            }
        }
    }
    out
}

/// `subset_metadata`.
fn subset(metadata: &Map, keep_only: Option<&[String]>, exclude: Option<&[String]>) -> Map {
    let supported: Vec<&(String, Val)> = metadata
        .iter()
        .filter(|(k, _)| is_valid_metadata_key(k))
        .collect();
    let mut out: Map = match keep_only {
        Some(keep) => {
            let keep_set = py::set_of(keep);
            let mut out = py::Builder::default();
            for (k, v) in supported
                .iter()
                .filter(|(k, _)| keep_set.contains(k.as_str()))
            {
                out.set(k, v.clone());
            }
            let sub: std::collections::HashMap<String, Vec<String>> =
                second_level(keep).into_iter().collect();
            for (k, v) in &supported {
                if let Some(keys) = sub.get(k.as_str())
                    && let Val::Map(inner) = v
                {
                    out.set(k, Val::Map(subset(inner, Some(keys), None)));
                }
            }
            out.finish()
        }
        None => supported
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    };
    if let Some(ex) = exclude {
        let ex_set = py::set_of(ex);
        out.retain(|(k, _)| !ex_set.contains(k.as_str()));
        for (k, keys) in second_level(ex) {
            if let Some(Val::Map(inner)) = py::get(&out, &k).cloned() {
                py::set(&mut out, &k, Val::Map(subset(&inner, None, Some(&keys))));
            }
        }
    }
    out
}

fn list_of(k: &Option<Keys>) -> Vec<String> {
    match k {
        Some(Keys::List(l)) => l.clone(),
        _ => Vec::new(),
    }
}

/// `filter_metadata(metadata, user_filter, default_filter)`.
pub fn filter_metadata(metadata: &Map, user: &Filter, default: &Filter) -> Map {
    let default_include = default.additional.clone().unwrap_or(Keys::List(vec![]));
    let mut default_exclude = default.excluded.clone().unwrap_or(Keys::List(vec![]));
    if matches!(&default_include, Keys::List(l) if !l.is_empty())
        && default_exclude == Keys::List(vec![])
    {
        default_exclude = Keys::All;
    }
    let user_exclude = user.excluded.clone().unwrap_or(Keys::List(vec![]));
    let user_include = user.additional.clone().unwrap_or(Keys::List(vec![]));
    let ue = list_of(&Some(user_exclude.clone()));
    let ui = list_of(&Some(user_include.clone()));

    if default_exclude == Keys::All {
        if user_include == Keys::All {
            return subset(metadata, None, Some(&ue));
        }
        if user_exclude == Keys::All {
            return subset(metadata, Some(&ui), None);
        }
        let mut keep = ui.clone();
        for k in list_of(&Some(default_include)) {
            if !keep.contains(&k) {
                keep.push(k);
            }
        }
        return subset(metadata, Some(&keep), Some(&ue));
    }
    if user_include == Keys::All {
        return subset(metadata, None, Some(&ue));
    }
    if user_exclude == Keys::All {
        return subset(metadata, Some(&ui), None);
    }
    let mut metadata = metadata.clone();
    if let Some(Val::List(t)) = py::get(&metadata, "tags")
        && t.is_empty()
    {
        py::remove(&mut metadata, "tags");
    }
    let mut ex = ue.clone();
    for k in list_of(&Some(default_exclude)) {
        if !ui.contains(&k) && !ex.contains(&k) {
            ex.push(k);
        }
    }
    subset(&metadata, None, Some(&ex))
}

/// `update_metadata_filters`: after reading a text, the filters that keep
/// what it showed.
pub fn update_metadata_filters(metadata: &mut Map, jupyter_md: bool, cell_keys: &[String]) {
    if !jupyter_md {
        let j = py::map_entry(metadata, "jupytext");
        py::set(j, "notebook_metadata_filter", Val::Str("-all".into()));
        let f = Filter {
            additional: Some(Keys::List(cell_keys.to_vec())),
            excluded: Some(Keys::All),
        };
        py::set_default(j, "cell_metadata_filter", Val::Str(f.to_string_form()));
        return;
    }
    let existing = py::get(metadata, "jupytext")
        .and_then(Val::as_map)
        .and_then(|j| py::get(j, "cell_metadata_filter"))
        .cloned();
    if let Some(cf) = existing {
        let mut f = Filter::from_val(Some(&cf));
        let cell_set = py::set_of(cell_keys);
        if let Some(Keys::List(ex)) = &mut f.excluded {
            ex.retain(|k| !cell_set.contains(k.as_str()));
        }
        if f.additional.is_none() {
            f.additional = Some(Keys::List(vec![]));
        }
        if let Some(Keys::List(add)) = &mut f.additional {
            let mut seen: std::collections::HashSet<String> = add.iter().cloned().collect();
            for k in cell_keys {
                if seen.insert(k.clone()) {
                    add.push(k.clone());
                }
            }
        }
        py::set(
            py::map_entry(metadata, "jupytext"),
            "cell_metadata_filter",
            Val::Str(f.to_string_form()),
        );
        return;
    }
    let mut nb: Vec<String> = py::path_str(metadata, &["jupytext", "notebook_metadata_filter"])
        .unwrap_or("")
        .split(',')
        .filter(|k| !k.is_empty())
        .map(str::to_string)
        .collect();
    if nb.iter().any(|k| k == "all" || k == "-all") {
        return;
    }
    let mut seen: std::collections::HashSet<String> = nb.iter().cloned().collect();
    for (k, _) in metadata.iter() {
        if DEFAULT_NOTEBOOK_METADATA.contains(&k.as_str())
            || seen.contains(k)
            || seen.contains(&format!("-{k}"))
        {
            continue;
        }
        seen.insert(k.clone());
        nb.push(k.clone());
    }
    if !nb.is_empty() {
        py::set(
            py::map_entry(metadata, "jupytext"),
            "notebook_metadata_filter",
            Val::Str(nb.join(",")),
        );
    }
}

// ------------------------------------------------------------ cell options

/// `is_active(ext, metadata, default)`.
pub fn is_active(ext: &str, metadata: &Map, default: bool) -> bool {
    if let Some(Val::Map(rc)) = py::get(metadata, "run_control")
        && matches!(py::get(rc, "frozen"), Some(Val::Bool(true)))
    {
        return ext == ".ipynb";
    }
    let bare = ext.replace('.', "");
    if let Some(Val::List(tags)) = py::get(metadata, "tags") {
        for t in tags {
            if let Some(t) = t.as_str()
                && t.starts_with("active-")
            {
                return t.split('-').any(|p| p == bare);
            }
        }
    }
    match py::get(metadata, "active") {
        None => default,
        Some(Val::Str(a)) => a.split(['.', ',']).any(|p| p == bare),
        Some(_) => default,
    }
}

/// `is_json_metadata`.
pub fn is_json_metadata(text: &str) -> bool {
    match text.find('{') {
        None => false,
        Some(c) => match text.find('=') {
            None => true,
            Some(e) => c < e,
        },
    }
}

fn incorrectly_encoded(text: &str) -> Map {
    vec![("incorrectly_encoded_metadata".into(), Val::Str(text.into()))]
}

/// `text_to_metadata(text, allow_title)`: the language (or title), and
/// the metadata.
pub fn text_to_metadata(text: &str, allow_title: bool) -> (String, Map) {
    let text = py::strip(text);
    let first_curly = text.find('{');
    let first_equal = text.find('=');
    let kv_branch = match (first_curly, first_equal) {
        (None, _) => true,
        (Some(c), Some(e)) => e < c,
        (Some(_), None) => false,
    };
    if kv_branch {
        if !allow_title {
            if is_jupyter_language(text) {
                return (text.to_string(), Vec::new());
            }
            let Some((language, options)) = text.split_once(' ') else {
                return (String::new(), parse_key_equal_value(text));
            };
            if is_jupyter_language(language) {
                return (language.to_string(), parse_key_equal_value(options));
            }
            return (String::new(), parse_key_equal_value(text));
        }
        let mut words: Vec<&str> = match first_equal {
            Some(e) => {
                let mut w: Vec<&str> = text[..e].split(' ').collect();
                while w.last().is_some_and(|x| x.is_empty()) {
                    w.pop();
                }
                w.pop();
                w
            }
            None => text.split(' ').collect(),
        };
        while words
            .last()
            .is_some_and(|w| py::strip(w).is_empty() || w.starts_with('.'))
        {
            words.pop();
        }
        let title = words.join(" ");
        let rest = &text[title.len()..];
        return (title, parse_key_equal_value(rest));
    }
    let c = first_curly.unwrap_or(0);
    let meta = match relax_json_loads(&text[c..]) {
        Some(Val::Map(m)) => m,
        _ => incorrectly_encoded(&text[c..]),
    };
    (py::strip(&text[..c]).to_string(), meta)
}

enum Op {
    Bare(String),
    Set(String, Val),
}

/// `parse_key_equal_value`: `key1=value1 key2` (a loop where Jupytext
/// recurses: the same result, without its depth). Linear: where the last
/// space before a place is and whether a key is valid are looked up, not
/// searched for; the values tried are bounded in all to 64 times the
/// text (beyond, the rest is kept as text, as Jupytext keeps what it
/// cannot read: only a line made to be slow comes near it).
pub fn parse_key_equal_value(text: &str) -> Map {
    let text = py::strip(text);
    let b = text.as_bytes();
    // the last space before each place, and how many bytes before each
    // place cannot be in a key
    let mut space_before = Vec::with_capacity(b.len() + 1);
    let mut bad_before = Vec::with_capacity(b.len() + 1);
    let (mut sp, mut bad) = (None, 0usize);
    for &c in b {
        space_before.push(sp);
        bad_before.push(bad);
        if c == b' ' {
            sp = Some(space_before.len() - 1);
        }
        if !(c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'@' | b'/' | b'-')) {
            bad += 1;
        }
    }
    space_before.push(sp);
    bad_before.push(bad);
    let mut budget = 64 * b.len() + 1024;
    let mut ops: Vec<Op> = Vec::new();
    let mut end = text.len();
    let base: Map = loop {
        if end == 0 {
            break Vec::new();
        }
        let cur = &text[..end];
        let last_space = space_before[end];
        let tail = &cur[last_space.map_or(0, |p| p + 1)..];
        if !cur.starts_with("--") && is_identifier(tail) {
            ops.push(Op::Bare(tail.to_string()));
            match last_space {
                Some(p) if p > 0 => {
                    end = py::rstrip(&text[..p]).len();
                    continue;
                }
                _ => break Vec::new(),
            }
        }
        let mut found = None;
        let mut limit = end;
        while let Some(eq) = text[..limit].rfind('=') {
            limit = eq;
            let left_end = py::rstrip(&text[..eq]).len();
            let prev_ws = space_before[left_end];
            let key_from = prev_ws.map_or(0, |p| p + 1);
            let region = &text[key_from..eq];
            let key = py::strip(region);
            let ks = key_from + (region.len() - py::lstrip(region).len());
            if key.is_empty() || bad_before[ks + key.len()] != bad_before[ks] {
                continue;
            }
            let cost = end - eq;
            if cost > budget {
                break;
            }
            budget -= cost;
            if let Some(v) = relax_json_loads(&text[eq + 1..end]) {
                found = Some((key.to_string(), v, prev_ws));
                break;
            }
        }
        match found {
            None => break incorrectly_encoded(cur),
            Some((k, v, prev_ws)) => {
                ops.push(Op::Set(k, v));
                match prev_ws {
                    Some(p) if p > 0 => {
                        end = py::rstrip(&text[..p]).len();
                    }
                    _ => break Vec::new(),
                }
            }
        }
    };
    let mut m = py::Builder::default();
    for (k, v) in base {
        m.set(&k, v);
    }
    for op in ops.into_iter().rev() {
        match op {
            Op::Bare(k) => m.set_default(&k, Val::Null),
            Op::Set(k, v) => m.set(&k, v),
        }
    }
    m.finish()
}

/// `relax_json_loads`: JSON, else a Python literal (strings in either
/// quote, numbers, `True`, `False`, `None`, lists, tuples, dictionaries).
pub fn relax_json_loads(text: &str) -> Option<Val> {
    let t = py::strip(text);
    json::loads(t).or_else(|| literal_eval(t))
}

/// A small `ast.literal_eval`.
fn literal_eval(text: &str) -> Option<Val> {
    let mut p = Lit {
        s: text.as_bytes(),
        t: text,
        i: 0,
    };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    (p.i == p.s.len()).then_some(v)
}

struct Lit<'a> {
    s: &'a [u8],
    t: &'a str,
    i: usize,
}

impl Lit<'_> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn seq(&mut self, close: u8, depth: usize) -> Option<Vec<Val>> {
        let mut out = Vec::new();
        loop {
            if self.eat(close) {
                return Some(out);
            }
            out.push(self.value(depth + 1)?);
            if !self.eat(b',') {
                return self.eat(close).then_some(out);
            }
        }
    }

    fn value(&mut self, depth: usize) -> Option<Val> {
        if depth > 64 {
            return None;
        }
        self.ws();
        let c = *self.s.get(self.i)?;
        match c {
            b'[' => {
                self.i += 1;
                self.seq(b']', depth).map(Val::List)
            }
            b'(' => {
                self.i += 1;
                self.seq(b')', depth).map(Val::List)
            }
            b'{' => {
                self.i += 1;
                let mut m = py::Builder::default();
                loop {
                    if self.eat(b'}') {
                        return Some(Val::Map(m.finish()));
                    }
                    let k = match self.value(depth + 1)? {
                        Val::Str(s) => s,
                        _ => return None,
                    };
                    if !self.eat(b':') {
                        return None;
                    }
                    let v = self.value(depth + 1)?;
                    m.set(&k, v);
                    if !self.eat(b',') {
                        return self.eat(b'}').then(|| Val::Map(m.finish()));
                    }
                }
            }
            b'\'' | b'"' => {
                self.i += 1;
                let mut out = String::new();
                loop {
                    let rest = &self.t[self.i..];
                    let ch = rest.chars().next()?;
                    self.i += ch.len_utf8();
                    if ch as u32 == c as u32 {
                        return Some(Val::Str(out));
                    }
                    if ch == '\n' {
                        return None;
                    }
                    if ch == '\\' {
                        let e = self.t[self.i..].chars().next()?;
                        self.i += e.len_utf8();
                        match e {
                            'n' => out.push('\n'),
                            't' => out.push('\t'),
                            'r' => out.push('\r'),
                            '\\' | '\'' | '"' => out.push(e),
                            other => {
                                out.push('\\');
                                out.push(other);
                            }
                        }
                    } else {
                        out.push(ch);
                    }
                }
            }
            _ => {
                let start = self.i;
                while self.i < self.s.len()
                    && (self.s[self.i].is_ascii_alphanumeric()
                        || matches!(self.s[self.i], b'.' | b'-' | b'+' | b'_'))
                {
                    self.i += 1;
                }
                let word = &self.t[start..self.i];
                match word {
                    "True" => Some(Val::Bool(true)),
                    "False" => Some(Val::Bool(false)),
                    "None" => Some(Val::Null),
                    w => json::loads(w).filter(|v| matches!(v, Val::Int(_) | Val::Float(_))),
                }
            }
        }
    }
}

/// `metadata_to_text(language_or_title, metadata, plain_json)`.
pub fn metadata_to_text(
    language_or_title: Option<&str>,
    metadata: &Map,
    plain_json: bool,
) -> String {
    let mut metadata: Map = metadata
        .iter()
        .filter(|(k, _)| !JUPYTEXT_CELL_METADATA.contains(&k.as_str()))
        .cloned()
        .collect();
    let mut text: Vec<String> = Vec::new();
    if let Some(l) = language_or_title.filter(|l| !l.is_empty()) {
        text.push(l.to_string());
    }
    if language_or_title.is_none()
        && let Some(Val::Str(title)) = py::get(&metadata, "title")
        && !title.contains('{')
        && !title.contains('=')
    {
        let title = title.clone();
        py::remove(&mut metadata, "title");
        text.push(title);
    }
    if plain_json {
        if !metadata.is_empty() {
            text.push(py::dumps(&Val::Map(metadata)));
        }
    } else {
        for (k, v) in &metadata {
            if k == "incorrectly_encoded_metadata" {
                text.push(match v {
                    Val::Str(s) => s.clone(),
                    other => py::dumps(other),
                });
            } else if matches!(v, Val::Null) {
                text.push(k.clone());
            } else {
                text.push(format!("{k}={}", py::dumps(v)));
            }
        }
    }
    text.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_equal_value() {
        let m = parse_key_equal_value(
            r#"tags=["a", "b"] active="ipynb" slideshow={"slide_type": "slide"} hidden"#,
        );
        let keys: Vec<&str> = m.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["tags", "active", "slideshow", "hidden"]);
        assert_eq!(py::get(&m, "hidden"), Some(&Val::Null));
        let m = parse_key_equal_value("tags=['x'] flag=True");
        assert_eq!(
            py::get(&m, "tags"),
            Some(&Val::List(vec![Val::Str("x".into())]))
        );
        assert_eq!(py::get(&m, "flag"), Some(&Val::Bool(true)));
        // as Jupytext: {'incorrectly_encoded_metadata': 'this is =', 'not': None, 'json': None}
        let m = parse_key_equal_value("this is = not json");
        assert_eq!(
            m,
            vec![
                (
                    "incorrectly_encoded_metadata".to_string(),
                    Val::Str("this is =".into())
                ),
                ("not".to_string(), Val::Null),
                ("json".to_string(), Val::Null),
            ]
        );
    }

    #[test]
    fn language_and_options() {
        let (l, m) = text_to_metadata(r#" python  tags=["parameters"]"#, false);
        assert_eq!(l, "python");
        assert_eq!(
            metadata_to_text(Some(&l), &m, false),
            r#"python tags=["parameters"]"#
        );
        let (t, m) = text_to_metadata(r#" A title .class key="v""#, true);
        assert_eq!(t, "A title");
        assert_eq!(py::get(&m, "key"), Some(&Val::Str("v".into())));
    }

    #[test]
    fn cell_filter() {
        let md: Map = vec![
            ("tags".into(), Val::List(vec![])),
            ("collapsed".into(), Val::Bool(true)),
            ("bad key".into(), Val::Null),
            ("x".into(), Val::Int("1".into())),
        ];
        let f = filter_metadata(&md, &Filter::default(), &ignore_cell_metadata());
        assert_eq!(f, vec![("x".to_string(), Val::Int("1".into()))]);
        let nb: Map = vec![
            ("language_info".into(), Val::Null),
            ("kernelspec".into(), Val::Map(vec![])),
        ];
        let f = filter_metadata(&nb, &Filter::default(), &default_notebook_filter());
        assert_eq!(f.len(), 1);
        let f = filter_metadata(
            &nb,
            &Filter::parse("language_info.x"),
            &default_notebook_filter(),
        );
        assert_eq!(f.len(), 1);
    }
}

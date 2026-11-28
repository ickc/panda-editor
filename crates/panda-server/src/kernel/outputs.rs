//! A running cell's outputs, made from the kernel's messages as Jupyter's
//! own front ends make them (DESIGN, "Power mode: a Jupyter server"), and
//! bounded: a kernel that floods cannot take the server's memory.
//!
//! - `stream`: joined to the output before it when that is a stream of
//!   the same name, as JupyterLab joins them; a carriage return or a
//!   backspace overwrites the line as in a terminal (JupyterLab's
//!   `removeOverwrittenChars`), so that a progress bar keeps its last
//!   state, not every one.
//! - `display_data`, `execute_result`, `error`: an output each; a display
//!   with a `display_id` can be replaced by `update_display_data` while
//!   the cell runs.
//! - `clear_output`: the outputs go now, or (`wait`) when the next one
//!   comes.
//!
//! Every value is untrusted: what is not of the shape nbformat gives is
//! left out, never trusted (the notebook library reads what is written
//! again before it is shown).

use std::collections::HashMap;

use serde_json::{Map, Value};

/// The most a cell's outputs keep, in bytes of their text: beyond, the
/// cell's outputs are cut and say so.
pub const CELL_MAX: usize = 8 << 20;

/// The most outputs a cell keeps (a loop of `display()` calls).
pub const OUTPUTS_MAX: usize = 2000;

/// An error output larger than this is cut too (its traceback): an error
/// is kept after the cut, so that why a cell stopped is always shown.
const ERROR_MAX: usize = 256 << 10;

/// What a cut cell says, at the end of its outputs.
pub fn cut_note() -> String {
    format!(
        "[Panda: this cell's output was cut here: a cell keeps at most {} MB and {} outputs.]\n",
        CELL_MAX >> 20,
        OUTPUTS_MAX
    )
}

/// The outputs of one run of a cell.
#[derive(Debug, Default)]
pub struct CellOutputs {
    outputs: Vec<Value>,
    /// The execution count, from the reply.
    pub count: Option<i64>,
    /// `clear_output` with `wait`: clear when the next output comes.
    clear_next: bool,
    /// The bytes kept, as counted against [`CELL_MAX`].
    size: usize,
    /// Cut: nothing more is kept (but an error).
    pub cut: bool,
    /// Where each display made by this run is.
    displays: HashMap<String, Vec<usize>>,
}

/// What a message did.
#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
    /// Nothing (not an output, or not of nbformat's shape).
    Nothing,
    Changed,
    /// Changed, and the outputs were cut now (tell the person once).
    CutNow,
}

fn text_size(v: &Value) -> usize {
    match v {
        Value::String(s) => s.len(),
        Value::Array(a) => a.iter().map(text_size).sum(),
        Value::Object(m) => m.iter().map(|(k, v)| k.len() + text_size(v)).sum(),
        _ => 8,
    }
}

/// A string, or a list of strings joined (nbformat's multi-line string).
fn multiline(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Array(a) => {
            let mut s = String::new();
            for x in a {
                s.push_str(x.as_str()?);
            }
            Some(s)
        }
        _ => None,
    }
}

/// A MIME bundle (`data`) as nbformat keeps it: string values (or lists
/// of strings) joined, JSON types (`application/json`, `…+json`) kept as
/// they are; anything else left out. `None` when nothing is left.
fn bundle(v: Option<&Value>) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    for (mime, value) in v?.as_object()? {
        if mime.is_empty() || mime.len() > 255 {
            continue;
        }
        if mime == "application/json" || mime.ends_with("+json") {
            out.insert(mime.clone(), value.clone());
        } else if let Some(s) = multiline(value) {
            out.insert(mime.clone(), Value::String(s));
        }
    }
    (!out.is_empty()).then_some(out)
}

fn metadata(v: Option<&Value>) -> Value {
    match v {
        Some(Value::Object(m)) => Value::Object(m.clone()),
        _ => Value::Object(Map::new()),
    }
}

/// Overwrites as a terminal does: within a line, a backspace takes the
/// character before it away, and a carriage return goes back to the
/// line's start, what follows written over what was there (JupyterLab's
/// rule). A carriage return at the very end is kept, for the next text
/// to write over.
fn overwrite(line: &str) -> String {
    // backspaces first, as JupyterLab does
    let mut chars: Vec<char> = Vec::with_capacity(line.len());
    for c in line.chars() {
        if c == '\u{8}' && chars.last().is_some_and(|p| *p != '\r') {
            chars.pop();
            continue;
        }
        chars.push(c);
    }
    let trailing = chars.last() == Some(&'\r');
    let mut out: Vec<char> = Vec::new();
    let mut col = 0;
    for c in chars {
        if c == '\r' {
            col = 0;
            continue;
        }
        if col < out.len() {
            out[col] = c;
        } else {
            out.push(c);
        }
        col += 1;
    }
    let mut s: String = out.into_iter().collect();
    if trailing {
        s.push('\r');
    }
    s
}

/// `old` with `new` appended, its last line (the only one a carriage
/// return can still change) and `new`'s overwritten as a terminal does;
/// `\r\n` is a line break.
fn join_stream(old: &str, new: &str) -> String {
    let new = new.replace("\r\n", "\n");
    let cut = old.rfind('\n').map_or(0, |i| i + 1);
    let mut out = String::with_capacity(old.len() + new.len());
    out.push_str(&old[..cut]);
    let tail = format!("{}{new}", &old[cut..]);
    let mut lines = tail.split('\n').peekable();
    while let Some(line) = lines.next() {
        out.push_str(&overwrite(line));
        if lines.peek().is_some() {
            out.push('\n');
        }
    }
    out
}

impl CellOutputs {
    pub fn new() -> CellOutputs {
        CellOutputs::default()
    }

    pub fn outputs(&self) -> &[Value] {
        &self.outputs
    }

    /// Keeps `output`, within the bounds: `false` when it was not kept.
    fn push(&mut self, output: Value, display: Option<String>) -> Applied {
        let size = text_size(&output);
        let is_error = output["output_type"] == "error";
        if self.cut && !(is_error && size <= ERROR_MAX) {
            return Applied::Nothing;
        }
        if !is_error && (self.size + size > CELL_MAX || self.outputs.len() >= OUTPUTS_MAX) {
            return self.cut_here();
        }
        if is_error && size > ERROR_MAX {
            return self.cut_here();
        }
        self.size += size;
        if let Some(id) = display {
            self.displays
                .entry(id)
                .or_default()
                .push(self.outputs.len());
        }
        self.outputs.push(output);
        Applied::Changed
    }

    /// Cuts the outputs here: a note on stderr says so, once.
    fn cut_here(&mut self) -> Applied {
        if self.cut {
            return Applied::Nothing;
        }
        self.cut = true;
        let note = cut_note();
        self.size += note.len();
        self.outputs.push(serde_json::json!({
            "name": "stderr",
            "output_type": "stream",
            "text": note,
        }));
        Applied::CutNow
    }

    fn clear(&mut self) {
        self.outputs.clear();
        self.displays.clear();
        self.size = 0;
        self.cut = false;
    }

    /// One iopub message of this cell's run (`msg_type`, `content`).
    pub fn apply(&mut self, msg_type: &str, content: &Value) -> Applied {
        let output_types = [
            "stream",
            "display_data",
            "execute_result",
            "error",
            "update_display_data",
        ];
        if self.clear_next && output_types[..4].contains(&msg_type) {
            self.clear_next = false;
            self.clear();
        }
        match msg_type {
            "clear_output" => {
                if content["wait"].as_bool() == Some(true) {
                    self.clear_next = true;
                } else {
                    self.clear();
                }
                Applied::Changed
            }
            "stream" => {
                let (Some(name), Some(text)) =
                    (content["name"].as_str(), multiline(&content["text"]))
                else {
                    return Applied::Nothing;
                };
                if name != "stdout" && name != "stderr" {
                    return Applied::Nothing;
                }
                // joined to the stream before it, of the same name
                if !self.cut
                    && let Some(last) = self.outputs.last_mut()
                    && last["output_type"] == "stream"
                    && last["name"] == name
                {
                    let old = last["text"].as_str().unwrap_or_default().to_string();
                    if self.size + text.len() > CELL_MAX {
                        return self.cut_here();
                    }
                    let joined = join_stream(&old, &text);
                    self.size = self.size + joined.len() - old.len();
                    last["text"] = Value::String(joined);
                    return Applied::Changed;
                }
                let text = join_stream("", &text);
                self.push(
                    serde_json::json!({"name": name, "output_type": "stream", "text": text}),
                    None,
                )
            }
            "display_data" | "execute_result" => {
                let Some(data) = bundle(content.get("data")) else {
                    return Applied::Nothing;
                };
                let mut o = Map::new();
                o.insert("data".into(), Value::Object(data));
                o.insert("metadata".into(), metadata(content.get("metadata")));
                o.insert("output_type".into(), Value::String(msg_type.into()));
                if msg_type == "execute_result" {
                    let n = content["execution_count"].as_i64();
                    o.insert("execution_count".into(), n.map_or(Value::Null, Value::from));
                }
                let display = content["transient"]["display_id"]
                    .as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 255)
                    .map(str::to_string);
                self.push(Value::Object(o), display)
            }
            "update_display_data" => {
                let Some(id) = content["transient"]["display_id"].as_str() else {
                    return Applied::Nothing;
                };
                let Some(data) = bundle(content.get("data")) else {
                    return Applied::Nothing;
                };
                let Some(places) = self.displays.get(id).cloned() else {
                    // a display made by another cell's run: not followed
                    return Applied::Nothing;
                };
                let meta = metadata(content.get("metadata"));
                let mut changed = Applied::Nothing;
                for i in places {
                    let Some(o) = self.outputs.get_mut(i) else {
                        continue;
                    };
                    let before = text_size(o);
                    let mut new = o.clone();
                    new["data"] = Value::Object(data.clone());
                    new["metadata"] = meta.clone();
                    let after = text_size(&new);
                    if self.size + after > CELL_MAX + before {
                        return self.cut_here();
                    }
                    self.size = self.size + after - before;
                    *o = new;
                    changed = Applied::Changed;
                }
                changed
            }
            "error" => {
                let traceback: Vec<Value> = content["traceback"]
                    .as_array()
                    .map(|t| {
                        t.iter()
                            .filter_map(|l| l.as_str().map(|s| Value::String(s.into())))
                            .collect()
                    })
                    .unwrap_or_default();
                let ename = content["ename"].as_str().unwrap_or_default();
                let evalue = content["evalue"].as_str().unwrap_or_default();
                self.push(
                    serde_json::json!({
                        "ename": ename,
                        "evalue": evalue,
                        "output_type": "error",
                        "traceback": traceback,
                    }),
                    None,
                )
            }
            _ => Applied::Nothing,
        }
    }

    /// The outputs as nbformat writes them in a file: keys sorted, a
    /// stream's text and a bundle's text types as lists of lines (as
    /// nbformat's `split_lines`).
    pub fn to_json(&self) -> String {
        let list: Vec<Value> = self.outputs.iter().map(split_lines).collect();
        serde_json::to_string(&list).unwrap_or_else(|_| "[]".into())
    }
}

/// A string as a list of its lines, each with its line break.
fn lines_of(s: &str) -> Value {
    Value::Array(
        s.split_inclusive('\n')
            .map(|l| Value::String(l.into()))
            .collect(),
    )
}

fn split_lines(o: &Value) -> Value {
    let mut o = o.clone();
    if let Some(Value::String(t)) = o.get("text") {
        let lines = lines_of(t);
        o["text"] = lines;
    }
    if let Some(Value::Object(data)) = o.get_mut("data") {
        for (mime, v) in data.iter_mut() {
            let split = mime.starts_with("text/")
                || mime == "application/javascript"
                || mime == "image/svg+xml";
            if split && let Value::String(s) = v {
                *v = lines_of(s);
            }
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn stream(name: &str, text: &str) -> Value {
        json!({"name": name, "text": text})
    }

    #[test]
    fn streams_of_one_name_are_joined_and_overwritten_as_in_a_terminal() {
        let mut c = CellOutputs::new();
        c.apply("stream", &stream("stdout", "a\nb"));
        c.apply("stream", &stream("stdout", "c\n"));
        c.apply("stream", &stream("stderr", "e\n"));
        c.apply("stream", &stream("stdout", "10%\r"));
        c.apply("stream", &stream("stdout", "50%\r"));
        c.apply("stream", &stream("stdout", "100%\nab\u{8}c\n"));
        let o = c.outputs();
        assert_eq!(o.len(), 3);
        assert_eq!(o[0]["text"], "a\nbc\n");
        assert_eq!(o[1]["name"], "stderr");
        assert_eq!(o[2]["text"], "100%\nac\n");
        assert_eq!(join_stream("", "abcdef\rXY"), "XYcdef");
        assert_eq!(join_stream(&join_stream("", "x\r\n"), "y"), "x\ny");
        assert_eq!(
            c.to_json(),
            r#"[{"name":"stdout","output_type":"stream","text":["a\n","bc\n"]},{"name":"stderr","output_type":"stream","text":["e\n"]},{"name":"stdout","output_type":"stream","text":["100%\n","ac\n"]}]"#
        );
    }

    #[test]
    fn results_displays_updates_errors_and_clears() {
        let mut c = CellOutputs::new();
        let shown = json!({"data": {"text/plain": "1", "image/png": "iVBO"}, "metadata": {}, "transient": {"display_id": "d1"}});
        assert_eq!(c.apply("display_data", &shown), Applied::Changed);
        let update = json!({"data": {"text/plain": "2"}, "metadata": {"x": 1}, "transient": {"display_id": "d1"}});
        assert_eq!(c.apply("update_display_data", &update), Applied::Changed);
        assert_eq!(c.outputs()[0]["data"], json!({"text/plain": "2"}));
        // another run's display is not followed
        let other = json!({"data": {"text/plain": "3"}, "transient": {"display_id": "zz"}});
        assert_eq!(c.apply("update_display_data", &other), Applied::Nothing);
        c.apply(
            "execute_result",
            &json!({"data": {"text/plain": ["4", "2"]}, "execution_count": 3}),
        );
        assert_eq!(c.outputs()[1]["data"]["text/plain"], "42");
        assert_eq!(c.outputs()[1]["execution_count"], 3);
        c.apply(
            "error",
            &json!({"ename": "E", "evalue": "v", "traceback": ["t", 5]}),
        );
        assert_eq!(c.outputs()[2]["traceback"], json!(["t"]));
        c.apply("clear_output", &json!({"wait": true}));
        assert_eq!(c.outputs().len(), 3);
        c.apply("stream", &stream("stdout", "after"));
        assert_eq!(c.outputs().len(), 1);
        c.apply("clear_output", &json!({}));
        assert!(c.outputs().is_empty());
        // not of nbformat's shape: nothing
        assert_eq!(c.apply("stream", &json!({"name": 1})), Applied::Nothing);
        assert_eq!(
            c.apply("stream", &json!({"name": "stdin", "text": "x"})),
            Applied::Nothing
        );
        assert_eq!(
            c.apply("display_data", &json!({"data": 5})),
            Applied::Nothing
        );
        assert_eq!(c.apply("comm_msg", &json!({})), Applied::Nothing);
    }

    #[test]
    fn a_flood_is_cut_at_the_bound_and_says_so_once_but_an_error_is_kept() {
        let mut c = CellOutputs::new();
        let line = "x".repeat(1 << 20);
        let mut cut = 0;
        for _ in 0..20 {
            if c.apply("stream", &stream("stdout", &line)) == Applied::CutNow {
                cut += 1;
            }
            if c.apply("display_data", &json!({"data": {"text/plain": line}})) == Applied::CutNow {
                cut += 1;
            }
        }
        assert_eq!(cut, 1);
        assert!(c.size <= CELL_MAX + 1024, "{}", c.size);
        let last = c.outputs().last().unwrap();
        assert!(last["text"].as_str().unwrap().contains("was cut here"));
        c.apply(
            "error",
            &json!({"ename": "KeyboardInterrupt", "evalue": "", "traceback": []}),
        );
        assert_eq!(c.outputs().last().unwrap()["ename"], "KeyboardInterrupt");
        // many small outputs: cut at their count
        let mut c = CellOutputs::new();
        for i in 0..3000 {
            c.apply(
                "display_data",
                &json!({"data": {"text/plain": i.to_string()}}),
            );
        }
        assert_eq!(c.outputs().len(), OUTPUTS_MAX + 1);
    }
}

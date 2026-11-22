//! CodeMirror's change sets (`ChangeSet.toJSON()`), read and applied to a
//! rope. Positions and lengths are UTF-16 code units, a line break counting
//! one, as in CodeMirror (DESIGN.md, protocol 0).
//!
//! In JSON a change set is an array: a number keeps that many units; `[n]`
//! deletes `n`; `[n, "line", ...]` deletes `n` and inserts the lines joined
//! by `\n`. The kept and deleted lengths add up to the document's length.

use ropey::Rope;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Section {
    Keep(usize),
    /// Deletes `delete` units and inserts `insert` (which has no `\r`; its
    /// line breaks are `\n`).
    Replace {
        delete: usize,
        insert: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Value>", into = "Vec<Value>")]
pub struct ChangeSet {
    sections: Vec<Section>,
}

/// Why a change set was refused. The document is left as it was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeError {
    /// It was made for a document of another length.
    Length { document: usize, changes: usize },
    /// A position falls between the two halves of a surrogate pair.
    Split { at: usize },
}

impl std::fmt::Display for ChangeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ChangeError::Length { document, changes } => write!(
                f,
                "the changes are for a document of {changes} UTF-16 units, not {document}"
            ),
            ChangeError::Split { at } => {
                write!(f, "position {at} cuts a character in two")
            }
        }
    }
}

impl std::error::Error for ChangeError {}

/// UTF-16 units in `s`.
pub fn utf16_len(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

impl ChangeSet {
    pub fn new(sections: Vec<Section>) -> ChangeSet {
        ChangeSet { sections }
    }

    pub fn sections(&self) -> &[Section] {
        &self.sections
    }

    /// The length of the document it applies to.
    pub fn len(&self) -> usize {
        self.sections
            .iter()
            .map(|s| match s {
                Section::Keep(n) => *n,
                Section::Replace { delete, .. } => *delete,
            })
            .fold(0, usize::saturating_add)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Applies the changes to `text`, or refuses them and leaves it alone.
    pub fn apply(&self, text: &mut Rope) -> Result<(), ChangeError> {
        let document = text.len_utf16_cu();
        if self.len() != document {
            return Err(ChangeError::Length {
                document,
                changes: self.len(),
            });
        }
        // Each replacement's start and end in the old text, in characters;
        // all checked before anything changes.
        let mut edits = Vec::new();
        let mut at = 0;
        for s in &self.sections {
            match s {
                Section::Keep(n) => at += n,
                Section::Replace { delete, insert } => {
                    let start = char_index(text, at)?;
                    let end = char_index(text, at + delete)?;
                    edits.push((start, end, insert));
                    at += delete;
                }
            }
        }
        // from the end, so that the earlier positions stay right
        for (start, end, insert) in edits.into_iter().rev() {
            text.remove(start..end);
            text.insert(start, insert);
        }
        Ok(())
    }
}

/// The character at UTF-16 position `at` (at most the text's length), or
/// an error if `at` is inside a surrogate pair. (ropey rounds such a
/// position down; a change there would corrupt a character, so refuse.)
fn char_index(text: &Rope, at: usize) -> Result<usize, ChangeError> {
    let c = text.utf16_cu_to_char(at);
    if text.char_to_utf16_cu(c) == at {
        Ok(c)
    } else {
        Err(ChangeError::Split { at })
    }
}

impl TryFrom<Vec<Value>> for ChangeSet {
    type Error = String;

    fn try_from(parts: Vec<Value>) -> Result<Self, Self::Error> {
        let count = |v: &Value| {
            v.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| format!("{v} is not a length"))
        };
        let mut sections = Vec::with_capacity(parts.len());
        for part in &parts {
            let section = match part {
                Value::Array(a) => {
                    let delete = count(a.first().ok_or("an empty change")?)?;
                    let mut insert = String::new();
                    for (i, line) in a[1..].iter().enumerate() {
                        let line = line.as_str().ok_or("a line that is not text")?;
                        // CodeMirror's lines hold no line break; one here
                        // would put a `\r` into the text, which keeps `\n`
                        // only
                        if line.contains(['\n', '\r']) {
                            return Err("a line with a line break in it".into());
                        }
                        if i > 0 {
                            insert.push('\n');
                        }
                        insert.push_str(line);
                    }
                    Section::Replace { delete, insert }
                }
                n => Section::Keep(count(n)?),
            };
            sections.push(section);
        }
        let set = ChangeSet { sections };
        // (a sum past usize's range is no document's length)
        let total = set.sections.iter().try_fold(0usize, |t, s| match s {
            Section::Keep(n) | Section::Replace { delete: n, .. } => t.checked_add(*n),
        });
        total.ok_or("lengths too large")?;
        Ok(set)
    }
}

impl From<ChangeSet> for Vec<Value> {
    fn from(set: ChangeSet) -> Self {
        set.sections
            .into_iter()
            .map(|s| match s {
                Section::Keep(n) => Value::from(n),
                Section::Replace { delete, insert } => {
                    let mut a = vec![Value::from(delete)];
                    if !insert.is_empty() {
                        a.extend(insert.split('\n').map(Value::from));
                    }
                    Value::Array(a)
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(json: &str) -> ChangeSet {
        serde_json::from_str(json).unwrap()
    }

    fn apply(text: &str, json: &str) -> Result<String, ChangeError> {
        let mut r = Rope::from_str(text);
        set(json).apply(&mut r)?;
        Ok(r.to_string())
    }

    #[test]
    fn design_example() {
        assert_eq!(
            apply("helloworld", r#"[5,[0,"ab"],5]"#).unwrap(),
            "helloabworld"
        );
    }

    #[test]
    fn deletes_and_lines() {
        assert_eq!(apply("abc", r#"[1,[1],1]"#).unwrap(), "ac");
        assert_eq!(apply("abc", r#"[[3,"x","y"]]"#).unwrap(), "x\ny");
        assert_eq!(apply("", r#"[[0,"",""]]"#).unwrap(), "\n");
        assert_eq!(apply("", "[]").unwrap(), "");
    }

    #[test]
    fn utf16_positions() {
        // 😀 is two units, é (e and a combining acute) two characters
        let text = "a😀e\u{301}b";
        assert_eq!(apply(text, r#"[3,[0,"X"],3]"#).unwrap(), "a😀Xe\u{301}b");
        assert_eq!(apply(text, r#"[1,[2],3]"#).unwrap(), "ae\u{301}b");
    }

    #[test]
    fn refused() {
        assert_eq!(
            apply("abc", "[2]"),
            Err(ChangeError::Length {
                document: 3,
                changes: 2
            })
        );
        assert_eq!(
            apply("a😀", r#"[2,[0,"x"],1]"#),
            Err(ChangeError::Split { at: 2 })
        );
        assert_eq!(apply("a😀", r#"[1,[2],0]"#).unwrap(), "a");
        for bad in [
            r#"[-1]"#,
            r#"[1.5]"#,
            r#"["a"]"#,
            r#"[[]]"#,
            r#"[[1, 2]]"#,
            r#"[[0, "a\nb"]]"#,
            r#"[[0, "a\rb"]]"#,
            r#"[18446744073709551615, 1]"#,
            r#"{}"#,
        ] {
            assert!(serde_json::from_str::<ChangeSet>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn json_round_trip() {
        let json = r#"[5,[0,"ab","c"],[2],1]"#;
        assert_eq!(serde_json::to_string(&set(json)).unwrap(), json);
    }
}

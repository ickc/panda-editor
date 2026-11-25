//! The person's keys: `keymap.json`, beside their `settings.json` (DESIGN,
//! "Commands and keys"). A plain file they edit, read by the core; the page
//! never writes it. Strict JSON, version 0 of its schema: blocks, each a
//! map from a keystroke to a command's name, or to null for a key that is
//! to do nothing of Panda's; a block's `context` says where its keys hold
//! (`"editor"`: in the text; none: anywhere in the page). Later blocks win,
//! and all of them follow Panda's own keys.
//!
//! ```json
//! [
//!   { "bindings": { "secondary-shift-o": "note.quick_open" } },
//!   { "context": "editor", "bindings": { "alt-b": "cursor.word_left", "ctrl-t": null } }
//! ]
//! ```
//!
//! The core reads the file's shape only. What a keystroke or a command's
//! name means is the interface's (it has the keys and the commands), which
//! says what it does not know. Nothing in the file ever stops anything: bad
//! JSON keeps the last good keys, and each thing left out gets a sentence.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The file's name, in the folder of the person's settings file.
pub const FILE_NAME: &str = "keymap.json";

/// The most blocks, the most keys in one, and the longest keystroke or
/// command's name (in bytes) that are read: a keymap is small.
pub const BLOCKS_MAX: usize = 64;
pub const BINDINGS_MAX: usize = 512;
pub const NAME_MAX: usize = 64;

/// A block of the keymap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyBlock {
    /// Where the keys hold; `None`: anywhere in the page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<String>,
    /// A keystroke to a command's name; `None`: the key is bound to
    /// nothing.
    pub bindings: BTreeMap<String, Option<String>>,
}

/// What reading the file gave: the blocks in force, and a sentence for each
/// thing in it that was not used.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    pub blocks: Vec<KeyBlock>,
    pub notes: Vec<String>,
}

/// Reads the file at `path`. A file that is not there is no keys of the
/// person's, with nothing to say (it is never made); one that cannot be
/// read keeps `last`, with a sentence.
pub fn read(path: &Path, last: &[KeyBlock]) -> Loaded {
    let keep = |why: String| Loaded {
        blocks: last.to_vec(),
        notes: vec![why],
    };
    match std::fs::read(path) {
        Ok(bytes) => {
            let mut loaded = match std::str::from_utf8(&bytes) {
                Ok(text) => parse(text, last),
                Err(_) => keep("it is not UTF-8 text, so the keys stay as they were".into()),
            };
            for n in &mut loaded.notes {
                *n = format!("{}: {n}", path.display());
            }
            loaded
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Loaded::default(),
        Err(e) => {
            let mut loaded = keep(format!(
                "it cannot be read ({e}), so the keys stay as they were"
            ));
            loaded.notes[0] = format!("{}: {}", path.display(), loaded.notes[0]);
            loaded
        }
    }
}

/// Reads the file's text. Bad JSON, or JSON that is not a list, keeps
/// `last` whole; a block or a key that is refused is left out.
pub fn parse(text: &str, last: &[KeyBlock]) -> Loaded {
    let keep = |why: String| Loaded {
        blocks: last.to_vec(),
        notes: vec![why],
    };
    let list = match serde_json::from_str::<Value>(text) {
        Ok(Value::Array(list)) => list,
        Ok(_) => {
            return keep(
                "it must be a JSON list of blocks ([{\"bindings\": {\"cmd-b\": \"format.strong\"}}]), \
                 so the keys stay as they were"
                    .into(),
            );
        }
        Err(e) => {
            return keep(format!(
                "it is not valid JSON ({e}), so the keys stay as they were"
            ));
        }
    };
    let mut loaded = Loaded::default();
    for (i, value) in list.iter().enumerate() {
        let n = i + 1;
        if loaded.blocks.len() == BLOCKS_MAX {
            loaded.notes.push(format!(
                "it has more than {BLOCKS_MAX} blocks: those after are left out"
            ));
            break;
        }
        if let Some(b) = block(n, value, &mut loaded.notes) {
            loaded.blocks.push(b);
        }
    }
    loaded
}

fn block(n: usize, value: &Value, notes: &mut Vec<String>) -> Option<KeyBlock> {
    let Value::Object(m) = value else {
        notes.push(format!(
            "block {n} must be an object such as {{\"bindings\": {{...}}}}, so it was left out"
        ));
        return None;
    };
    let mut out = KeyBlock {
        context: None,
        bindings: BTreeMap::new(),
    };
    let mut found = false;
    for (key, v) in m {
        match (key.as_str(), v) {
            ("context", Value::String(s)) if fits(s) => out.context = Some(s.clone()),
            ("context", _) => {
                notes.push(format!(
                    "block {n}: \"context\" must be a short text such as \"editor\", so the block \
                     was left out"
                ));
                return None;
            }
            ("bindings", Value::Object(b)) => {
                found = true;
                for (stroke, command) in b {
                    if out.bindings.len() == BINDINGS_MAX {
                        notes.push(format!(
                            "block {n} has more than {BINDINGS_MAX} keys: the rest are left out"
                        ));
                        break;
                    }
                    let command = match command {
                        Value::Null => None,
                        Value::String(c) if fits(c) => Some(c.clone()),
                        _ => {
                            notes.push(format!(
                                "block {n}: {stroke:?} must be bound to a command's name or to \
                                 null, so it was left out"
                            ));
                            continue;
                        }
                    };
                    if !fits(stroke) {
                        notes.push(format!(
                            "block {n}: a key of {} bytes is none (1 to {NAME_MAX} of plain text), \
                             so it was left out",
                            stroke.len()
                        ));
                        continue;
                    }
                    out.bindings.insert(stroke.clone(), command);
                }
            }
            ("bindings", _) => {}
            _ => notes.push(format!(
                "block {n}: the key \"{key}\" is not known (the keys are \"context\" and \
                 \"bindings\"), so it was left out"
            )),
        }
    }
    if !found {
        notes.push(format!(
            "block {n} has no \"bindings\" object, so it was left out"
        ));
        return None;
    }
    Some(out)
}

/// Whether a keystroke, a command's name or a context is short enough, and
/// plain text (no control characters).
fn fits(s: &str) -> bool {
    !s.is_empty() && s.len() <= NAME_MAX && !s.chars().any(char::is_control)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> Vec<KeyBlock> {
        let l = parse(text, &[]);
        assert!(l.notes.is_empty(), "{:?}", l.notes);
        l.blocks
    }

    fn bound<'a>(block: &'a KeyBlock, key: &str) -> Option<Option<&'a str>> {
        block.bindings.get(key).map(|c| c.as_deref())
    }

    #[test]
    fn the_example_is_read() {
        let blocks = ok(r#"[
          { "bindings": { "secondary-shift-o": "note.quick_open" } },
          { "context": "editor", "bindings": { "alt-b": "cursor.word_left", "ctrl-t": null } }
        ]"#);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].context, None);
        assert_eq!(
            bound(&blocks[0], "secondary-shift-o"),
            Some(Some("note.quick_open"))
        );
        assert_eq!(blocks[1].context.as_deref(), Some("editor"));
        assert_eq!(bound(&blocks[1], "alt-b"), Some(Some("cursor.word_left")));
        assert_eq!(bound(&blocks[1], "ctrl-t"), Some(None));
        assert_eq!(ok("[]"), vec![]);
        // a sequence of keys, and a key that is not ASCII, are keys
        let blocks = ok(r#"[{"bindings": {"ctrl-k ctrl-s": "note.save", "é": null}}]"#);
        assert_eq!(blocks[0].bindings.len(), 2);
    }

    #[test]
    fn bad_json_keeps_the_last_keys_whole() {
        let last = ok(r#"[{"bindings": {"cmd-b": "format.strong"}}]"#);
        // strict JSON: no comments, no trailing commas; and a list
        for bad in ["[", "// c\n[]", r#"[{"bindings": {},}]"#, "{}", "", "3"] {
            let l = parse(bad, &last);
            assert_eq!(l.blocks, last, "{bad}");
            assert_eq!(l.notes.len(), 1, "{bad}");
            assert!(l.notes[0].contains("stay as they were"), "{bad}");
        }
    }

    #[test]
    fn what_is_refused_is_left_out_and_named() {
        let l = parse(
            r#"[
              3,
              {"context": "editor"},
              {"context": 7, "bindings": {"a": "x"}},
              {"bindings": {"cmd-b": 4, "cmd-i": ["format.emphasis"], "cmd-k": "format.link"}, "when": "x"},
              {"bindings": {"": "x", "cmd-e": ""}}
            ]"#,
            &[],
        );
        assert_eq!(l.blocks.len(), 2, "{:?}", l.blocks);
        assert_eq!(bound(&l.blocks[0], "cmd-k"), Some(Some("format.link")));
        assert_eq!(l.blocks[0].bindings.len(), 1);
        assert!(l.blocks[1].bindings.is_empty());
        let has = |what: &str| l.notes.iter().any(|n| n.contains(what));
        assert!(has("block 1 must be an object"), "{:?}", l.notes);
        assert!(has("block 2 has no \"bindings\""));
        assert!(has("block 3: \"context\""));
        assert!(has("block 4: \"cmd-b\" must be bound"));
        assert!(has("block 4: \"cmd-i\" must be bound"));
        assert!(has("block 4: the key \"when\" is not known"));
        assert!(has("block 5: \"cmd-e\" must be bound"));
        assert!(has("block 5: a key of 0 bytes"));
        assert_eq!(l.notes.len(), 8, "{:?}", l.notes);
    }

    #[test]
    fn a_keymap_is_small() {
        let long = "a".repeat(NAME_MAX + 1);
        let l = parse(
            &format!(r#"[{{"bindings": {{"{long}": "x", "b": "{long}", "c": "a\u0007b"}}}}]"#),
            &[],
        );
        assert!(l.blocks[0].bindings.is_empty());
        assert_eq!(l.notes.len(), 3);
        let many = (0..BINDINGS_MAX + 5)
            .map(|i| format!(r#""k{i}": "x""#))
            .collect::<Vec<_>>()
            .join(",");
        let l = parse(&format!(r#"[{{"bindings": {{{many}}}}}]"#), &[]);
        assert_eq!(l.blocks[0].bindings.len(), BINDINGS_MAX);
        assert_eq!(l.notes.len(), 1);
        let blocks = vec![r#"{"bindings": {}}"#; BLOCKS_MAX + 3].join(",");
        let l = parse(&format!("[{blocks}]"), &[]);
        assert_eq!(l.blocks.len(), BLOCKS_MAX);
        assert_eq!(l.notes.len(), 1);
    }

    #[test]
    fn the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        let last = ok(r#"[{"bindings": {"cmd-b": "format.strong"}}]"#);
        // not there: no keys of the person's, nothing said, nothing made
        assert_eq!(read(&path, &last), Loaded::default());
        assert!(!path.exists());
        std::fs::write(&path, r#"[{"bindings": {"f5": "note.save"}}]"#).unwrap();
        assert_eq!(read(&path, &last).blocks.len(), 1);
        // a sentence names the file
        std::fs::write(&path, "[").unwrap();
        let l = read(&path, &last);
        assert_eq!(l.blocks, last);
        assert!(l.notes[0].starts_with(&path.display().to_string()));
        std::fs::write(&path, b"[\"\xff\"]").unwrap();
        assert_eq!(read(&path, &last).blocks, last);
        // a folder where the file would be cannot be read
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        let l = read(&path, &last);
        assert_eq!(l.blocks, last);
        assert_eq!(l.notes.len(), 1);
        assert!(l.notes[0].starts_with(&path.display().to_string()));
    }

    #[test]
    fn written_as_the_protocol_sends_it() {
        let blocks = ok(
            r#"[{"context": "editor", "bindings": {"ctrl-t": null, "alt-b": "cursor.word_left"}}, {"bindings": {}}]"#,
        );
        assert_eq!(
            serde_json::to_string(&blocks).unwrap(),
            r#"[{"context":"editor","bindings":{"alt-b":"cursor.word_left","ctrl-t":null}},{"bindings":{}}]"#
        );
    }
}

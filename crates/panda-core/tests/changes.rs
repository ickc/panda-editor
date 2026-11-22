//! Change sets against a plain model: the text as UTF-16 code units, which
//! is what CodeMirror counts. Documents mix ASCII, line breaks, astral
//! characters (two units each) and combining marks.

use panda_core::changes::Section;
use panda_core::{ChangeError, ChangeSet, Document, Update};
use proptest::prelude::*;

/// Pieces of text: each is whole characters, so the boundaries between
/// pieces are where CodeMirror could put a cursor (and some inside).
const PIECES: &[&str] = &[
    "a",
    "b",
    " ",
    "\n",
    "é",
    "e\u{301}",
    "😀",
    "𝄞",
    "中",
    "\u{200d}",
    "👩\u{200d}🔬",
    "\t",
];

fn text(max: usize) -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(PIECES), 0..max).prop_map(|p| p.concat())
}

/// The UTF-16 offsets that are character boundaries.
fn boundaries(s: &str) -> Vec<usize> {
    let mut at = 0;
    let mut b = vec![0];
    for c in s.chars() {
        at += c.len_utf16();
        b.push(at);
    }
    b
}

/// A change set for `doc`, from seeds: cut points (taken among the
/// character boundaries), and for each stretch between them whether it is
/// kept or replaced, and by what.
fn change_set(doc: &str, cuts: &[usize], stretches: &[(bool, String)]) -> ChangeSet {
    let b = boundaries(doc);
    let mut at: Vec<usize> = cuts.iter().map(|c| b[c % b.len()]).collect();
    at.push(0);
    at.push(*b.last().unwrap());
    at.sort_unstable();
    let mut sections = Vec::new();
    for (i, w) in at.windows(2).enumerate() {
        let len = w[1] - w[0];
        let (replace, insert) = &stretches[i % stretches.len()];
        if *replace {
            sections.push(Section::Replace {
                delete: len,
                insert: insert.clone(),
            });
        } else {
            sections.push(Section::Keep(len));
        }
    }
    ChangeSet::new(sections)
}

/// The model: applies a change set to UTF-16 units.
fn apply_model(doc: &[u16], set: &ChangeSet) -> Vec<u16> {
    let mut out = Vec::new();
    let mut at = 0;
    for s in set.sections() {
        match s {
            Section::Keep(n) => {
                out.extend_from_slice(&doc[at..at + n]);
                at += n;
            }
            Section::Replace { delete, insert } => {
                out.extend(insert.encode_utf16());
                at += delete;
            }
        }
    }
    assert_eq!(at, doc.len());
    out
}

fn stretches() -> impl Strategy<Value = Vec<(bool, String)>> {
    prop::collection::vec((any::<bool>(), text(4)), 1..6)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    #[test]
    fn edits_match_the_model(
        start in text(40),
        steps in prop::collection::vec(
            (prop::collection::vec(any::<usize>(), 0..6), stretches()),
            1..8,
        ),
    ) {
        let mut doc = Document::load(start.as_bytes()).unwrap();
        let mut model: Vec<u16> = start.encode_utf16().collect();
        for (cuts, stretches) in &steps {
            let current = doc.text();
            let set = change_set(&current, cuts, stretches);
            // through the wire format, as a client sends it
            let json = serde_json::to_string(&set).unwrap();
            let set: ChangeSet = serde_json::from_str(&json).unwrap();
            model = apply_model(&model, &set);
            let version = doc.version();
            let update = Update { client: "p".into(), changes: set };
            prop_assert_eq!(doc.push(version, vec![update]), Ok(true));
            prop_assert_eq!(doc.text(), String::from_utf16(&model).unwrap());
        }
    }

    #[test]
    fn wrong_lengths_are_refused(start in text(20), extra in 1usize..5, shorter in any::<bool>()) {
        let mut doc = Document::load(start.as_bytes()).unwrap();
        let len = start.encode_utf16().count();
        let wrong = if shorter && len >= extra { len - extra } else { len + extra };
        let set = ChangeSet::new(vec![Section::Keep(wrong), Section::Replace { delete: 0, insert: "x".into() }]);
        let r = doc.push(0, vec![Update { client: "p".into(), changes: set }]);
        prop_assert_eq!(r, Err(ChangeError::Length { document: len, changes: wrong }));
        prop_assert_eq!(doc.text(), start);
        prop_assert_eq!(doc.version(), 0);
    }

    #[test]
    fn a_cut_surrogate_pair_is_refused(before in text(10), after in text(10)) {
        let start = format!("{before}😀{after}");
        let mut doc = Document::load(start.as_bytes()).unwrap();
        let at = before.encode_utf16().count() + 1; // between 😀's halves
        let len = start.encode_utf16().count();
        let set = ChangeSet::new(vec![
            Section::Keep(at),
            Section::Replace { delete: 0, insert: "x".into() },
            Section::Keep(len - at),
        ]);
        let r = doc.push(0, vec![Update { client: "p".into(), changes: set }]);
        prop_assert_eq!(r, Err(ChangeError::Split { at }));
        prop_assert_eq!(doc.text(), start);
    }
}

#[test]
fn empty_documents() {
    let mut doc = Document::load(b"").unwrap();
    assert_eq!(doc.text(), "");
    let set: ChangeSet = serde_json::from_str("[]").unwrap();
    let u = Update {
        client: "c".into(),
        changes: set,
    };
    assert_eq!(doc.push(0, vec![u]), Ok(true));
    let set: ChangeSet = serde_json::from_str(r#"[[0,"","😀"]]"#).unwrap();
    let u = Update {
        client: "c".into(),
        changes: set,
    };
    assert_eq!(doc.push(1, vec![u]), Ok(true));
    assert_eq!(doc.text(), "\n😀");
    let set: ChangeSet = serde_json::from_str("[[3]]").unwrap();
    let u = Update {
        client: "c".into(),
        changes: set,
    };
    assert_eq!(doc.push(2, vec![u]), Ok(true));
    assert_eq!(doc.text(), "");
}

#[test]
fn crlf_positions_count_one_per_line_break() {
    // CodeMirror sees "a\nb" (3 units) for a file "a\r\nb"
    let mut doc = Document::load(b"a\r\nb").unwrap();
    let set: ChangeSet = serde_json::from_str(r#"[2,[0,"x"],1]"#).unwrap();
    let u = Update {
        client: "c".into(),
        changes: set,
    };
    assert_eq!(doc.push(0, vec![u]), Ok(true));
    assert_eq!(doc.snapshot().bytes, b"a\r\nxb");
}

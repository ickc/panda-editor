//! Integrity rule 6's merge, as properties over random edits of random
//! texts: every line a side added is in the merged document, or (for the
//! file's side, in a conflict) in the second file that keeps that side
//! whole; no line appears from nowhere; equal changes on both sides merge
//! silently; one side unchanged gives the other. And the change sets that
//! turn one text into another, on any texts.

use panda_core::merge::{changes, merge3};
use proptest::prelude::*;
use ropey::Rope;

/// Lines from a small alphabet, so that random edits meet often.
fn text() -> impl Strategy<Value = String> {
    let line = prop::sample::select(&["a", "b", "c", "dé", "😀", "", "a b"][..]);
    (prop::collection::vec(line, 0..12), any::<bool>()).prop_map(|(lines, last_ended)| {
        let mut s = lines.join("\n");
        if last_ended && !lines.is_empty() {
            s.push('\n');
        }
        s
    })
}

/// An edit of `base`: some lines removed, replaced, or added.
fn edit(base: String) -> impl Strategy<Value = String> {
    let n = base.split_inclusive('\n').count();
    prop::collection::vec((0..=n, 0u8..4, "[xyz]{1,2}"), 0..5).prop_map(move |ops| {
        let mut lines: Vec<String> = base.split_inclusive('\n').map(str::to_string).collect();
        for (at, kind, word) in ops {
            let at = at.min(lines.len());
            match kind {
                0 if at < lines.len() => {
                    lines.remove(at);
                }
                1 if at < lines.len() => lines[at] = format!("{word}\n"),
                _ => lines.insert(at, format!("{word}\n")),
            }
        }
        lines.concat()
    })
}

fn three() -> impl Strategy<Value = (String, String, String)> {
    text().prop_flat_map(|base| (Just(base.clone()), edit(base.clone()), edit(base)))
}

fn lines(s: &str) -> Vec<&str> {
    s.split_inclusive('\n').collect()
}

/// The lines of `side` that `base` does not have (as many times as they
/// are added).
fn added<'a>(base: &str, side: &'a str) -> Vec<&'a str> {
    let mut have = lines(base);
    let mut out = Vec::new();
    for l in lines(side) {
        if let Some(i) = have.iter().position(|b| *b == l) {
            have.remove(i);
        } else {
            out.push(l);
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn nothing_is_lost_and_nothing_made_up((base, ours, theirs) in three()) {
        let m = merge3(&base, &ours, &theirs);
        let merged = lines(&m.text);
        // the document's own lines are always in it
        for l in added(&base, &ours) {
            prop_assert!(merged.contains(&l), "ours' {l:?} lost: {m:?}");
        }
        // the file's are in it, or kept whole beside it
        if !m.conflict {
            for l in added(&base, &theirs) {
                prop_assert!(merged.contains(&l), "theirs' {l:?} lost: {m:?}");
            }
        }
        // nothing from nowhere
        for l in &merged {
            prop_assert!(
                lines(&base).contains(l) || lines(&ours).contains(l) || lines(&theirs).contains(l),
                "{l:?} from nowhere: {m:?}"
            );
        }
    }

    #[test]
    fn equal_or_one_sided_changes_merge_silently((base, ours, theirs) in three()) {
        let same = merge3(&base, &ours, &ours);
        prop_assert_eq!(&same.text, &ours);
        prop_assert!(!same.conflict);
        let theirs_only = merge3(&base, &base, &theirs);
        prop_assert_eq!(&theirs_only.text, &theirs);
        prop_assert!(!theirs_only.conflict);
        let ours_only = merge3(&base, &ours, &base);
        prop_assert_eq!(&ours_only.text, &ours);
        prop_assert!(!ours_only.conflict);
    }

    #[test]
    fn changes_turn_one_text_into_another(a in text(), b in text()) {
        let mut r = Rope::from_str(&a);
        changes(&a, &b).apply(&mut r).unwrap();
        prop_assert_eq!(r.to_string(), b);
    }
}

#[test]
fn a_conflict_keeps_ours() {
    let m = merge3("x\ny\n", "ours\ny\n", "theirs\ny\n");
    assert!(m.conflict);
    assert_eq!(m.text, "ours\ny\n");
}

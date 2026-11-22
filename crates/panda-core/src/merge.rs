//! Differences between texts, by lines: the change set that turns one text
//! into another (an update from the disk, a restore), and the three-way
//! merge of integrity rule 6.
//!
//! Lines are compared with their line break (`split_inclusive`), so that a
//! last line with no line break differs from the same line with one.

use similar::{Algorithm, DiffOp, capture_diff_slices};

use crate::changes::{ChangeSet, Section, utf16_len};

fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// A part of the old text that the new text replaces: old lines
/// `old.0..old.1` become new lines `new.0..new.1`.
#[derive(Clone, Copy, Debug)]
struct Hunk {
    old: (usize, usize),
    new: (usize, usize),
}

/// The changed parts, in order; between two of them at least one line is
/// the same on both sides.
fn hunks(old: &[&str], new: &[&str]) -> Vec<Hunk> {
    let mut out: Vec<Hunk> = Vec::new();
    for op in capture_diff_slices(Algorithm::Myers, old, new) {
        if matches!(op, DiffOp::Equal { .. }) {
            continue;
        }
        let (o, n) = (op.old_range(), op.new_range());
        match out.last_mut() {
            // a deletion next to an insertion is one replacement
            Some(h) if h.old.1 == o.start && h.new.1 == n.start => {
                h.old.1 = o.end;
                h.new.1 = n.end;
            }
            _ => out.push(Hunk {
                old: (o.start, o.end),
                new: (n.start, n.end),
            }),
        }
    }
    out
}

fn units(lines: &[&str]) -> usize {
    lines.iter().map(|l| utf16_len(l)).sum()
}

/// The change set that turns `old` into `new` (both with `\n` only),
/// replacing whole lines: what did not change keeps its place, so that the
/// cursors and selections of the pages stay where they were.
pub fn changes(old: &str, new: &str) -> ChangeSet {
    let (a, b) = (lines(old), lines(new));
    let mut sections = Vec::new();
    let mut at = 0;
    for h in hunks(&a, &b) {
        if h.old.0 > at {
            sections.push(Section::Keep(units(&a[at..h.old.0])));
        }
        sections.push(Section::Replace {
            delete: units(&a[h.old.0..h.old.1]),
            insert: b[h.new.0..h.new.1].concat(),
        });
        at = h.old.1;
    }
    if at < a.len() {
        sections.push(Section::Keep(units(&a[at..])));
    }
    ChangeSet::new(sections)
}

/// The result of a three-way merge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    /// Some lines changed on both sides, differently: there `ours` was
    /// kept, and `theirs` must be kept elsewhere (rule 6: a second file).
    pub conflict: bool,
}

/// Merges two texts made from `base`, by lines. A part changed on one side
/// takes that side's lines; a part changed on both sides the same way is
/// taken once, silently; a part changed on both sides differently (or two
/// changes that touch) keeps `ours` and is a conflict.
pub fn merge3(base: &str, ours: &str, theirs: &str) -> Merged {
    let base_lines = lines(base);
    let ours_lines = lines(ours);
    let theirs_lines = lines(theirs);
    // every hunk of both sides, by where it starts in the base; for each,
    // which side it is
    let mut all: Vec<(Hunk, bool)> = hunks(&base_lines, &ours_lines)
        .into_iter()
        .map(|h| (h, true))
        .chain(
            hunks(&base_lines, &theirs_lines)
                .into_iter()
                .map(|h| (h, false)),
        )
        .collect();
    all.sort_by_key(|(h, _)| (h.old.0, h.old.1));

    let mut out = String::with_capacity(ours.len().max(theirs.len()));
    let mut conflict = false;
    let mut at = 0;
    let mut i = 0;
    while i < all.len() {
        // a group: hunks whose parts of the base overlap or touch
        let lo = all[i].0.old.0;
        let mut hi = all[i].0.old.1;
        let mut j = i + 1;
        while j < all.len() && all[j].0.old.0 <= hi {
            hi = hi.max(all[j].0.old.1);
            j += 1;
        }
        let group = &all[i..j];
        out.push_str(&base_lines[at..lo].concat());
        // each side's text for base lines lo..hi
        let side = |mine: bool, text: &[&str]| -> Option<String> {
            let mut s = String::new();
            let mut cur = lo;
            let mut any = false;
            for (h, _) in group.iter().filter(|(_, o)| *o == mine) {
                s.push_str(&base_lines[cur..h.old.0].concat());
                s.push_str(&text[h.new.0..h.new.1].concat());
                cur = h.old.1;
                any = true;
            }
            s.push_str(&base_lines[cur..hi].concat());
            any.then_some(s)
        };
        match (side(true, &ours_lines), side(false, &theirs_lines)) {
            (Some(o), Some(t)) => {
                if o != t {
                    conflict = true;
                }
                out.push_str(&o);
            }
            (Some(one), None) | (None, Some(one)) => out.push_str(&one),
            (None, None) => unreachable!("a group has a hunk"),
        }
        at = hi;
        i = j;
    }
    out.push_str(&base_lines[at..].concat());
    Merged {
        text: out,
        conflict,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ropey::Rope;

    fn apply(old: &str, new: &str) -> String {
        let mut r = Rope::from_str(old);
        changes(old, new).apply(&mut r).unwrap();
        r.to_string()
    }

    #[test]
    fn changes_turn_old_into_new() {
        for (a, b) in [
            ("", ""),
            ("", "x"),
            ("a\nb\nc\n", "a\nB\nc\n"),
            ("a\nb\nc", "a\nb\nc\n"),
            ("a😀\nb\n", "b\n"),
            ("one\n", "zero\none\ntwo"),
        ] {
            assert_eq!(apply(a, b), b, "{a:?} to {b:?}");
        }
        // the lines that stay are kept, not rewritten
        let set = changes("a\nb\nc\n", "a\nB\nc\n");
        assert_eq!(serde_json::to_string(&set).unwrap(), r#"[2,[2,"B",""],2]"#);
    }

    fn m(base: &str, ours: &str, theirs: &str) -> (String, bool) {
        let r = merge3(base, ours, theirs);
        (r.text, r.conflict)
    }

    #[test]
    fn merges() {
        let base = "a\nb\nc\nd\ne\n";
        // apart: both taken
        assert_eq!(
            m(base, "A\nb\nc\nd\ne\n", "a\nb\nc\nd\nE\n"),
            ("A\nb\nc\nd\nE\n".into(), false)
        );
        // the same change on both sides: once, silently
        assert_eq!(
            m(base, "a\nB\nc\nd\ne\n", "a\nB\nc\nd\ne\n"),
            ("a\nB\nc\nd\ne\n".into(), false)
        );
        // different changes to one line: ours, and a conflict
        assert_eq!(
            m(base, "a\nOURS\nc\nd\ne\n", "a\nTHEIRS\nc\nd\ne\n"),
            ("a\nOURS\nc\nd\ne\n".into(), true)
        );
        // one side only
        assert_eq!(m(base, base, "x\n"), ("x\n".into(), false));
        assert_eq!(m(base, "", base), ("".into(), false));
        // both add at the end, differently
        assert_eq!(m("a\n", "a\nb\n", "a\nc\n"), ("a\nb\n".into(), true));
    }
}

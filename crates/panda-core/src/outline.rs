//! A TaskPaper document's operations (DESIGN, "TaskPaper"): the outliner's
//! edits a page asks for (`taskpaper`, protocol 0) and its filter by
//! TaskPaper 3's queries (`taskpaper-query`). The outline is pandadown's
//! reading (`pandadown::taskpaper`), never a second one: what an item is,
//! where its subtree ends, which items a query finds.
//!
//! As a table's operations (`table.rs`), an operation is worked out on the
//! text of a version and answered as edits, which the page applies and
//! pushes as its own typing: the document is not changed by the request.
//! Places are UTF-16 code units of that text, as everywhere in the
//! protocol. The library has no clock: today's date and "now" are the
//! page's, the person's own clock and time zone.

use std::ops::Range;

use pandadown::taskpaper::{self as tp, Date, DateTime, Kind as ItemKind, Outline, Query};
use serde::{Deserialize, Serialize};

/// What is asked of the outline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Op {
    /// The items of the selected lines marked `@done(today)`, or that taken
    /// off (by the first item's: all of them done, or none).
    Done,
    /// The same for `@cancelled`.
    Cancelled,
    /// The selected tasks made notes, or the notes tasks (by the first).
    Note,
    /// The children of the item at the cursor (or of the one it is in,
    /// when it has none) in the order of their `@due` dates.
    SortDue,
    /// Every finished item moved to the `Archive:` project.
    Archive,
    /// The text formatted as TaskPaper writes it (`taskpaper::format`).
    Format,
    /// The selected items, each with everything under it, one level in
    /// (a tab more before each of their lines).
    Indent,
    /// One level out (a tab or a space less); an item at the top stays.
    Outdent,
    /// The item at the selection's start (with the siblings selected after
    /// it), with everything under it, moved before its sibling above.
    Up,
    /// After its sibling below.
    Down,
    /// No edit: the text as Markdown (`taskpaper::to_markdown`), for
    /// "Save a copy as Markdown".
    Markdown,
}

/// An operation on the text of a version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    pub op: Op,
    /// The selection: its anchor and its head.
    pub at: [u32; 2],
    /// Today's date where the person is, `YYYY-MM-DD` (`done` needs it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub today: Option<String>,
}

/// `from..to` of the text replaced by `insert`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub from: u32,
    pub to: u32,
    pub insert: String,
}

/// The edits (in the text's order, apart from each other), and where the
/// selection goes after them when it does not follow them by itself (an
/// item moved); or the text as Markdown.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub edits: Vec<Edit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selection: Option<[u32; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
}

/// An operation that cannot be done, in words for the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused(pub String);

fn refused<T>(why: &str) -> Result<T, Refused> {
    Err(Refused(why.to_string()))
}

/// The UTF-16 place `unit` of `text`, as a byte (the nearest character
/// boundary at or before it; past the end, the end).
fn byte_of(text: &str, unit: u32) -> usize {
    let mut n = 0u32;
    for (i, c) in text.char_indices() {
        if n >= unit {
            return i;
        }
        n += c.len_utf16() as u32;
        if n > unit {
            return i;
        }
    }
    text.len()
}

/// Bytes to UTF-16 units, for places asked in the text's order.
struct Units<'a> {
    text: &'a str,
    byte: usize,
    units: u32,
}

impl Units<'_> {
    fn at(&mut self, byte: usize) -> u32 {
        let byte = byte.min(self.text.len());
        if byte > self.byte {
            let between = &self.text[self.byte..byte];
            self.units += u32::try_from(between.encode_utf16().count()).unwrap_or(u32::MAX);
            self.byte = byte;
        }
        self.units
    }
}

fn units(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX)
}

/// An edit made as small as it can be: what it keeps of the text at its
/// start and its end left out (so that the cursor and others' typing
/// near it stay where they are).
fn least(text: &str, e: tp::Edit) -> tp::Edit {
    let old = &text[e.range.clone()];
    let new = e.text.as_str();
    let mut head = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(head) || !new.is_char_boundary(head) {
        head -= 1;
    }
    let (o, n) = (&old[head..], &new[head..]);
    let mut tail = o
        .bytes()
        .rev()
        .zip(n.bytes().rev())
        .take_while(|(a, b)| a == b)
        .count();
    while !o.is_char_boundary(o.len() - tail) || !n.is_char_boundary(n.len() - tail) {
        tail -= 1;
    }
    tp::Edit {
        range: e.range.start + head..e.range.end - tail,
        text: n[..n.len() - tail].to_string(),
    }
}

/// The library's edits (bytes, in order) as the protocol's, each the
/// least it can be.
fn edits_of(text: &str, edits: Vec<tp::Edit>) -> Vec<Edit> {
    let mut edits: Vec<tp::Edit> = edits.into_iter().map(|e| least(text, e)).collect();
    edits.sort_by_key(|e| e.range.start);
    let mut u = Units {
        text,
        byte: 0,
        units: 0,
    };
    edits
        .into_iter()
        .map(|e| Edit {
            from: u.at(e.range.start),
            to: u.at(e.range.end),
            insert: e.text,
        })
        .collect()
}

/// The line (from 0) a byte is on.
fn line_of(o: &Outline, byte: usize) -> usize {
    o.lines
        .partition_point(|l| l.start <= byte)
        .saturating_sub(1)
}

/// The lines the selection covers: those of its two ends (a selection
/// that ends at a line's start leaves that line out, as an editor's line
/// commands do).
fn selected_lines(o: &Outline, text: &str, at: [u32; 2]) -> Range<usize> {
    let (a, b) = (at[0].min(at[1]), at[0].max(at[1]));
    let (from, to) = (byte_of(text, a), byte_of(text, b));
    let first = line_of(o, from);
    let mut last = line_of(o, to);
    if to > from && last > first && o.lines.get(last).is_some_and(|l| l.start == to) {
        last -= 1;
    }
    first..last + 1
}

/// The items on lines `lines`.
fn items_on(o: &Outline, lines: Range<usize>) -> Vec<usize> {
    let start = o.items.partition_point(|it| it.line < lines.start);
    (start..o.items.len())
        .take_while(|&i| o.items[i].line < lines.end)
        .collect()
}

/// The lines of item `i` with everything under it, and the blank lines
/// after them when a sibling of it follows (so that a move keeps the blank
/// lines between siblings with them, and those after the last sibling, as
/// before the next project, where they are).
fn block(o: &Outline, i: usize) -> Range<usize> {
    let sub = o.subtree(i);
    let last = if sub.is_empty() { i } else { sub.end - 1 };
    let end = match o.items.get(sub.end) {
        Some(next) if next.parent == o.items[i].parent => next.line,
        _ => o.items[last].line + 1,
    };
    o.items[i].line..end
}

fn date(today: Option<&str>) -> Result<Date, Refused> {
    today
        .and_then(Date::parse_prefix)
        .filter(|_| today.is_some_and(|t| t.len() == 10))
        .ok_or_else(|| Refused("Today's date did not come with the request.".into()))
}

/// The edit an operation makes on `text`.
pub fn answer(text: &str, r: &Request) -> Result<Answer, Refused> {
    let o = Outline::parse(text);
    let lines = selected_lines(&o, text, r.at);
    let on = items_on(&o, lines.clone());
    let none = || refused("There is no item here: put the cursor on a project, a task or a note.");
    let mut answer = Answer::default();
    let edits: Vec<tp::Edit> = match r.op {
        Op::Markdown => {
            answer.markdown = Some(tp::to_markdown(text));
            Vec::new()
        }
        Op::Done | Op::Cancelled => {
            let name = if r.op == Op::Done {
                "done"
            } else {
                "cancelled"
            };
            let Some(&first) = on.first() else {
                return none();
            };
            let today = if r.op == Op::Done {
                Some(date(r.today.as_deref())?)
            } else {
                None
            };
            let on_now = o.tag(first, name).is_none();
            on.iter()
                .filter(|&&i| o.tag(i, name).is_none() == on_now)
                .map(|&i| match today {
                    Some(d) => tp::toggle_done(&o, i, d),
                    None => tp::toggle_cancelled(&o, i),
                })
                .collect()
        }
        Op::Note => {
            let movable: Vec<usize> = on
                .iter()
                .copied()
                .filter(|&i| o.items[i].kind != ItemKind::Project)
                .collect();
            let Some(&first) = movable.first() else {
                return refused(
                    "A project cannot be made a task or a note: put the cursor on a task or a note.",
                );
            };
            let kind = o.items[first].kind;
            movable
                .into_iter()
                .filter(|&i| o.items[i].kind == kind)
                .filter_map(|i| tp::toggle_note(&o, i))
                .collect()
        }
        Op::SortDue => {
            let Some(&first) = on.first() else {
                return none();
            };
            let parent = if o.children(first).next().is_some() {
                Some(first)
            } else {
                o.items[first].parent
            };
            let Some(p) = parent else {
                return refused(
                    "There is nothing to sort here: put the cursor on a project or an item with items under it.",
                );
            };
            match tp::sort_by_due(&o, p) {
                Some(e) => vec![e],
                None => {
                    return refused("These items are in the order of their @due dates already.");
                }
            }
        }
        Op::Archive => match tp::archive(&o) {
            Some(e) => vec![e],
            None => return refused("Nothing is done or cancelled: there is nothing to archive."),
        },
        Op::Format => tp::format(&o),
        Op::Indent | Op::Outdent => shift(&o, &on, r.op == Op::Indent),
        Op::Up | Op::Down => {
            let Some((edit, delta)) = moved(&o, &on, r.op == Op::Down) else {
                return Ok(answer);
            };
            let shift = |p: u32| (i64::from(p) + delta).clamp(0, i64::from(u32::MAX)) as u32;
            answer.selection = Some([shift(r.at[0]), shift(r.at[1])]);
            vec![edit]
        }
    };
    answer.edits = edits_of(text, edits);
    Ok(answer)
}

/// The items `on`, each with everything under it, a level in or out: a tab
/// added before each of their lines that is not blank, or one tab or
/// space taken off (an item at the top, and what is under it, stays).
fn shift(o: &Outline, on: &[usize], inward: bool) -> Vec<tp::Edit> {
    let mut lines = vec![false; o.lines.len()];
    for &i in on {
        if !inward && o.items[i].indent.is_empty() {
            continue;
        }
        let b = block(o, i);
        for l in b {
            lines[l] = true;
        }
    }
    let mut edits = Vec::new();
    for (l, &shifted) in lines.iter().enumerate() {
        let r = &o.lines[l];
        let line = &o.text[r.clone()];
        if !shifted || line.trim_matches([' ', '\t']).is_empty() {
            continue;
        }
        if inward {
            edits.push(tp::Edit {
                range: r.start..r.start,
                text: "\t".into(),
            });
        } else if line.starts_with(['\t', ' ']) {
            edits.push(tp::Edit {
                range: r.start..r.start + 1,
                text: String::new(),
            });
        }
    }
    edits
}

/// The siblings of item `i` (its parent's children, or the items at the
/// top), in order.
fn siblings(o: &Outline, i: usize) -> Vec<usize> {
    match o.items[i].parent {
        Some(p) => o.children(p).collect(),
        None => (0..o.items.len())
            .filter(|&j| o.items[j].parent.is_none())
            .collect(),
    }
}

/// The first item of `on` and the siblings of it `on` holds after it, with
/// everything under them, moved past the sibling above (or below): the
/// edit, and how far the moved lines went (UTF-16 units).
fn moved(o: &Outline, on: &[usize], down: bool) -> Option<(tp::Edit, i64)> {
    let &first = on.first()?;
    let sibs = siblings(o, first);
    let k = sibs.iter().position(|&s| s == first)?;
    // the run of selected siblings
    let mut last = k;
    while last + 1 < sibs.len() && on.contains(&sibs[last + 1]) {
        last += 1;
    }
    let (a, b) = if down {
        let next = *sibs.get(last + 1)?;
        (block_of_run(o, sibs[k], sibs[last]), block(o, next))
    } else {
        let prev = sibs[k.checked_sub(1)?];
        (block(o, prev), block_of_run(o, sibs[k], sibs[last]))
    };
    // `a` is above `b`, next to it: `b` then `a`
    let text = o.text;
    let start = o.lines[a.start].start;
    let end_line = b.end - 1;
    let end = o.lines[end_line].end;
    // with the line ending after the last line, when there is one
    let ends_text = end_line + 1 >= o.lines.len() && !text[end..].starts_with('\n');
    let lines_of = |r: Range<usize>| {
        let mut s = String::new();
        for l in r {
            s.push_str(&text[o.lines[l].clone()]);
            s.push('\n');
        }
        s
    };
    let (ta, tb) = (lines_of(a.clone()), lines_of(b.clone()));
    let mut new = format!("{tb}{ta}");
    let old_end = if ends_text {
        new.pop();
        end
    } else {
        end + 1
    };
    let delta = if down {
        i64::from(units(&tb))
    } else {
        -i64::from(units(&ta))
    };
    Some((
        tp::Edit {
            range: start..old_end,
            text: new,
        },
        delta,
    ))
}

/// The lines of the siblings `first` to `last` with everything under them.
fn block_of_run(o: &Outline, first: usize, last: usize) -> Range<usize> {
    block(o, first).start..block(o, last).end
}

/// What a filter shows: the lines (counted from 1, the editor's) of the
/// items a query matches, and of their ancestors that it does not match
/// (shown for context).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub matches: Vec<u32>,
    pub context: Vec<u32>,
}

/// The longest query read (a person types a line; a longer one is no
/// filter).
pub const QUERY_MAX: usize = 1000;

/// Why a query was not evaluated: `now` not a time (the page's mistake),
/// or the query's error in words, with where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QueryRefused {
    BadNow,
    Query(String),
}

/// `now` as the page sends it: `YYYY-MM-DDTHH:MM`, seconds optional.
fn now_of(now: &str) -> Option<DateTime> {
    let (d, t) = now.split_once('T')?;
    if d.len() != 10 {
        return None;
    }
    let date = Date::parse_prefix(d)?;
    let mut parts = t.split(':').map(|p| p.parse::<u32>().ok());
    let h = parts.next()??;
    let m = parts.next()??;
    let s = parts.next().unwrap_or(Some(0))?;
    DateTime::new(date, h, m, s, 0)
}

/// The rows a filter by `query` shows of `text`, at the moment `now`; the
/// items on the lines `keep` (from 1) are shown whatever the query, with
/// their ancestors, as context.
pub fn query(text: &str, query: &str, now: &str, keep: &[u32]) -> Result<Shown, QueryRefused> {
    let now = now_of(now).ok_or(QueryRefused::BadNow)?;
    if query.chars().count() > QUERY_MAX {
        return Err(QueryRefused::Query(format!(
            "The query is longer than {QUERY_MAX} characters."
        )));
    }
    let q = Query::parse(query).map_err(|e| QueryRefused::Query(e.message))?;
    let o = Outline::parse(text);
    let matches = q
        .evaluate(&o, now)
        .map_err(|e| QueryRefused::Query(e.message))?;
    let mut wanted = matches.clone();
    wanted.extend(
        keep.iter()
            .filter_map(|&l| o.item_at_line((l as usize).checked_sub(1)?)),
    );
    wanted.sort_unstable();
    wanted.dedup();
    let rows = tp::with_ancestors(&o, &wanted);
    let line = |i: usize| u32::try_from(o.items[i].line + 1).unwrap_or(u32::MAX);
    let mut shown = Shown::default();
    let mut m = matches.iter().peekable();
    for i in rows {
        if m.next_if(|&&j| j == i).is_some() {
            shown.matches.push(line(i));
        } else {
            shown.context.push(line(i));
        }
    }
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTLINE: &str = "Inbox:\n\t- call the plumber @phone\n\t- renew passport @due(2026-08-01)\n\ta note\n\nHome: @weekend\n\t- buy milk @done(2026-11-01)\n\t\tskimmed\n\t- water plants @due(2026-07-05)\n\tChores:\n\t\t- vacuum\n";

    fn at(text: &str, line: usize) -> u32 {
        let byte: usize = text.split_inclusive('\n').take(line).map(str::len).sum();
        units(&text[..byte])
    }

    fn run(text: &str, op: Op, a: u32, b: u32) -> Result<(String, Answer), Refused> {
        let r = Request {
            op,
            at: [a, b],
            today: Some("2026-11-27".into()),
        };
        let ans = answer(text, &r)?;
        Ok((apply(text, &ans.edits), ans))
    }

    /// The edits applied as a page applies them (UTF-16 places).
    fn apply(text: &str, edits: &[Edit]) -> String {
        let mut u: Vec<u16> = text.encode_utf16().collect();
        for e in edits.iter().rev() {
            u.splice(e.from as usize..e.to as usize, e.insert.encode_utf16());
        }
        String::from_utf16(&u).unwrap()
    }

    #[test]
    fn done_and_back() {
        let l = at(OUTLINE, 1) + 3;
        let (t, _) = run(OUTLINE, Op::Done, l, l).unwrap();
        assert!(
            t.contains("- call the plumber @phone @done(2026-11-27)\n"),
            "{t}"
        );
        let (back, _) = run(&t, Op::Done, l, l).unwrap();
        assert_eq!(back, OUTLINE);
        // several lines: by the first one's
        let (t, _) = run(OUTLINE, Op::Done, at(OUTLINE, 7), at(OUTLINE, 8) + 3).unwrap();
        assert!(t.contains("- buy milk @done(2026-11-01)\n"), "{t}");
        assert!(t.contains("skimmed @done(2026-11-27)"), "{t}");
        assert!(
            t.contains("plants @due(2026-07-05) @done(2026-11-27)"),
            "{t}"
        );
        // the first done: taken off those that have it
        let (t, _) = run(OUTLINE, Op::Done, at(OUTLINE, 6), at(OUTLINE, 8) + 3).unwrap();
        assert!(
            t.contains("- buy milk\n\t\tskimmed\n\t- water plants @due(2026-07-05)\n"),
            "{t}"
        );
        // no date: refused, not guessed
        let r = Request {
            op: Op::Done,
            at: [l, l],
            today: None,
        };
        assert!(answer(OUTLINE, &r).is_err());
        // a blank line has no item
        let blank = at(OUTLINE, 4);
        assert!(run(OUTLINE, Op::Done, blank, blank).is_err());
        let (t, _) = run(OUTLINE, Op::Cancelled, l, l).unwrap();
        assert!(t.contains("@phone @cancelled\n"), "{t}");
    }

    #[test]
    fn non_ascii_places_are_utf16() {
        let text = "𝑥 é:\n\t- 中 @a\n";
        let l = at(text, 1) + 2;
        let (t, a) = run(text, Op::Done, l, l).unwrap();
        assert_eq!(t, "𝑥 é:\n\t- 中 @a @done(2026-11-27)\n");
        assert!(a.edits[0].from >= units("𝑥 é:\n"));
        let (t, _) = run(text, Op::Indent, l, l).unwrap();
        assert_eq!(t, "𝑥 é:\n\t\t- 中 @a\n");
    }

    #[test]
    fn indent_and_outdent_take_the_subtree() {
        let home = at(OUTLINE, 6) + 2;
        let (t, _) = run(OUTLINE, Op::Indent, home, home).unwrap();
        assert!(
            t.contains("\n\t\t- buy milk @done(2026-11-01)\n\t\t\tskimmed\n\t- water"),
            "{t}"
        );
        let (back, _) = run(&t, Op::Outdent, home + 1, home + 1).unwrap();
        assert_eq!(back, OUTLINE);
        // at the top: stays
        let (same, a) = run(OUTLINE, Op::Outdent, 0, 0).unwrap();
        assert_eq!((same.as_str(), a.edits.len()), (OUTLINE, 0));
        // a selection of two siblings: both, each with its subtree; the
        // blank line stays blank
        let (t, _) = run(OUTLINE, Op::Indent, 0, at(OUTLINE, 5) + 2).unwrap();
        assert!(t.starts_with("\tInbox:\n\t\t- call"), "{t}");
        assert!(t.contains("\ta note\n\n\tHome:"), "{t:?}");
        assert!(t.ends_with("\t\t\t- vacuum\n"), "{t:?}");
    }

    #[test]
    fn moved_with_the_subtree_among_siblings() {
        let milk = at(OUTLINE, 6) + 4;
        let (t, a) = run(OUTLINE, Op::Down, milk, milk).unwrap();
        assert!(
            t.contains("\t- water plants @due(2026-07-05)\n\t- buy milk @done(2026-11-01)\n\t\tskimmed\n\tChores:"),
            "{t}"
        );
        // the selection went with it
        let s = a.selection.unwrap()[0];
        assert_eq!(&t[byte_of(&t, s)..byte_of(&t, s) + 7], "uy milk");
        let (back, _) = run(&t, Op::Up, s, s).unwrap();
        assert_eq!(back, OUTLINE);
        // the first one up, the last one down: nothing
        let (same, a) = run(OUTLINE, Op::Up, 0, 0).unwrap();
        assert_eq!((same.as_str(), a.edits.len()), (OUTLINE, 0));
        // top-level projects, the blank line going with the one above it;
        // a text with no final line break keeps none
        let text = "A:\n\t- a\n\nB:\n\t- b";
        let (t, _) = run(text, Op::Down, 0, 0).unwrap();
        assert_eq!(t, "B:\n\t- b\nA:\n\t- a\n");
        let b = at(text, 3);
        let (t, _) = run(text, Op::Up, b, b).unwrap();
        assert_eq!(t, "B:\n\t- b\nA:\n\t- a\n");
    }

    #[test]
    fn notes_sorting_archive_format_markdown() {
        let l = at(OUTLINE, 1) + 2;
        let (t, _) = run(OUTLINE, Op::Note, l, l).unwrap();
        assert!(t.contains("\n\tcall the plumber @phone\n"), "{t}");
        assert!(run(OUTLINE, Op::Note, 0, 0).is_err());
        // the dated first, the undated after in their order
        let (t, _) = run(OUTLINE, Op::SortDue, 0, 0).unwrap();
        assert!(
            t.starts_with("Inbox:\n\t- renew passport @due(2026-08-01)\n\t- call"),
            "{t}"
        );
        // in order already: said
        assert!(run(&t, Op::SortDue, 0, 0).is_err());
        let home = at(OUTLINE, 5);
        let (t, _) = run(OUTLINE, Op::SortDue, home, home).unwrap();
        assert!(t.contains("Home: @weekend\n\t- water plants"), "{t}");
        let (t, _) = run(OUTLINE, Op::Archive, 0, 0).unwrap();
        assert!(
            t.contains("Archive:\n\t- buy milk @done(2026-11-01) @project(Home)"),
            "{t}"
        );
        let (t, _) = run("A:  \n  - x @a   @b\n", Op::Format, 0, 0).unwrap();
        assert_eq!(t, "A:\n\t\t- x @a @b\n");
        let (_, a) = run(OUTLINE, Op::Markdown, 0, 0).unwrap();
        assert_eq!(a.markdown.unwrap(), tp::to_markdown(OUTLINE));
    }

    #[test]
    fn queries() {
        let now = "2026-11-27T09:30";
        let s = query(OUTLINE, "@due <[d] today", now, &[]).unwrap();
        assert_eq!(s.matches, [3, 9]);
        assert_eq!(s.context, [1, 6]);
        let s = query(OUTLINE, "not @done and @type = task", now, &[]).unwrap();
        assert_eq!(s.matches, [2, 3, 9, 11]);
        let s = query(OUTLINE, "project Home//*", now, &[]).unwrap();
        assert_eq!(s.matches, [7, 8, 9, 10, 11]);
        // a regular expression (linear time: look-around is refused in words)
        let s = query(OUTLINE, "@text matches \"^- (call|water)\"", now, &[]).unwrap();
        assert_eq!(s.matches, [2, 9]);
        assert!(query(OUTLINE, "@text matches \"(?=a)b\"", now, &[]).is_err());
        // a line typed in while filtered: shown, with its ancestors
        let s = query(OUTLINE, "@phone", now, &[11, 5]).unwrap();
        assert_eq!((s.matches, s.context), (vec![2], vec![1, 6, 10, 11]));
        match query(OUTLINE, "//task and @done", now, &[]) {
            Err(QueryRefused::Query(m)) => assert!(m.starts_with("at character 8"), "{m}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(query(OUTLINE, "x", "today", &[]), Err(QueryRefused::BadNow));
        assert!(matches!(
            query(OUTLINE, &"a ".repeat(QUERY_MAX), now, &[]),
            Err(QueryRefused::Query(_))
        ));
        // a hostile query on a big outline: the library's bound, in words
        let big: String = (0..20_000).map(|i| format!("- item {i}\n")).collect();
        let started = std::time::Instant::now();
        match query(&big, "//*/following::*[0:]", now, &[]) {
            Err(QueryRefused::Query(m)) => assert!(m.contains("too"), "{m}"),
            other => panic!("{:?}", other.map(|s| s.matches.len())),
        }
        assert!(started.elapsed().as_secs() < 10);
        // nesting past the library's bound
        assert!(matches!(
            query(
                OUTLINE,
                &format!("{}a{}", "(".repeat(40), ")".repeat(40)),
                now,
                &[]
            ),
            Err(QueryRefused::Query(_))
        ));
    }
}

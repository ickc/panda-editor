// What Enter and Tab do at a list item or a quote (DESIGN, "Commands and
// keys"): the next item's beginning, an empty item ended, an item moved a
// level in or out. This reads the beginning of one line of text; whether
// that line is an item at all is the reader's to say (the spans), and the
// editor asks it wherever the spans are current (commands.ts): this is no
// second grammar, only what to type for the person.
//
// Only erasable TypeScript, so that Node can run the tests on this file as
// it is.

/** The beginning of a line that makes it a quote's or a list item's. */
export interface Lead {
  /** Everything before the list marker (or, with none, before the text):
   * the quote's `>`s and the indentation, as typed. */
  before: string;
  /** How much of `before` is the quote's (its `>`s, with one space after
   * the last): a column. 0 for no quote. */
  quote: number;
  /** The list marker (`-`, `12.`, `(3)`), or "" for none, and its column. */
  marker: string;
  markerAt: number;
  /** The spaces after the marker. */
  gap: string;
  /** A task's box with the spaces after it (`[ ] `), or "". */
  task: string;
  /** The column where the item's (or the quote's) text starts. */
  end: number;
}

const QUOTE = /^(?:[ \t]{0,3}>)+ ?/;
const MARKER = /^([ \t]*)([-+*]|\d{1,9}[.)]|\(\d{1,9}\)|#\.)([ \t]+|$)(\[[ xX]\](?:[ \t]+|$))?/;
/** A line that is a rule (`* * *`, `- - -`), which begins like an item. */
const RULE = /^[ \t]*([-*_])(?:[ \t]*\1){2,}[ \t]*$/;

/** The beginning of `text` (one line), if it begins a quote's line or a
 * list item; else null. */
export function leadOf(text: string): Lead | null {
  const quote = QUOTE.exec(text)?.[0].length ?? 0;
  const rest = text.slice(quote);
  const m = RULE.test(rest) ? null : MARKER.exec(rest);
  if (m === null) {
    if (quote === 0) return null;
    const spaces = /^[ \t]*/.exec(rest)![0].length;
    return { before: text.slice(0, quote + spaces), quote, marker: "", markerAt: quote + spaces, gap: "", task: "", end: quote + spaces };
  }
  const [all, indent, marker, gap, task] = m;
  return {
    before: text.slice(0, quote + indent!.length),
    quote,
    marker: marker!,
    markerAt: quote + indent!.length,
    gap: gap!,
    task: task ?? "",
    end: quote + all.length,
  };
}

/** The marker of the item after one with `marker`: the next number, in
 * the same dress; a bullet again. */
export function nextMarker(marker: string): string {
  const m = /^(\(?)(\d{1,9})([.)])$/.exec(marker);
  if (m === null) return marker;
  return `${m[1]}${Number(m[2]) + 1}${m[3]}`;
}

/** What Enter does with the cursor at column `col` of the line `text`. */
export type Entered =
  /** nothing of a list's or a quote's: a line break as anywhere */
  | { kind: "plain" }
  /** a line break and the next item's beginning (or the quote's) */
  | { kind: "continue"; insert: string }
  /** the item (or the quote's line) is empty: its beginning goes, from
   * column `from` to the line's end */
  | { kind: "end"; from: number };

export function entered(text: string, col: number): Entered {
  const lead = leadOf(text);
  // (in the line's beginning, Enter pushes the line down as it is)
  if (lead === null || col < lead.end) return { kind: "plain" };
  if (text.slice(lead.end).trim() === "") {
    return { kind: "end", from: lead.marker === "" ? 0 : lead.markerAt };
  }
  if (lead.marker === "") return { kind: "continue", insert: `\n${lead.before}` };
  const gap = lead.gap === "" ? " " : lead.gap;
  return { kind: "continue", insert: `\n${lead.before}${nextMarker(lead.marker)}${gap}${lead.task === "" ? "" : "[ ] "}` };
}

/** A level of indentation: the person's `indent` setting (DESIGN, "The
 * person's settings file"; "Commands and keys"), a number of spaces or the
 * tab character. */
export type Indent = number | "tab";

/** Panda's own: four spaces. */
export const DEFAULT_INDENT: Indent = 4;

/** The reader's tab stop (CommonMark's): a tab goes to the next multiple
 * of 4 columns. */
export const TAB_STOP = 4;

/** Whether a line is blank, in a quote or not (`>` alone is a quote's
 * blank line). */
export function blankLine(text: string): boolean {
  return /^[ \t>]*$/.test(text);
}

/** The column at index `end` of `text` (tabs to the next stop). */
export function columnAt(text: string, end: number): number {
  let col = 0;
  for (let i = 0; i < end; i++) col = text[i] === "\t" ? col + TAB_STOP - (col % TAB_STOP) : col + 1;
  return col;
}

/** The columns of a level: a tab is a stop's. */
export function levelColumns(indent: Indent): number {
  return indent === "tab" ? TAB_STOP : indent;
}

/** An item's marker column. */
export function markerColumn(lead: Lead): number {
  return columnAt(lead.before, lead.before.length);
}

/** How far the text of an item is from its marker, as the reader counts
 * it: the marker and the spaces after it, one when there are none or five
 * and more (the text is then code that begins a column after one space). */
export function textWidth(lead: Lead): number {
  const head = lead.before + lead.marker;
  const gap = columnAt(head + lead.gap, head.length + lead.gap.length) - columnAt(head, head.length);
  return lead.marker.length + (gap === 0 || gap > 4 ? 1 : gap);
}

/** How far an item moves in (> 0) or out (< 0) with Tab, in columns,
 * among the lines above it, nearest first: in, under the item before it at
 * its own level, by a level (`indent`), kept where the reader still reads
 * a list in that item: from that item's marker and the spaces after it to
 * three columns more (a level of 4 under `100. ` is 5); out, to its
 * parent's level. 0 when there is no such item (the first item of a list
 * has nothing to go under; an item of the outermost list is out already). */
export function shift(item: Lead, above: Iterable<string>, inward: boolean, indent: Indent = DEFAULT_INDENT): number {
  const at = markerColumn(item);
  let seen = 0;
  /** The columns of the items met between it and the item before it. */
  const deeper: number[] = [];
  for (const text of above) {
    // (a list is not looked for far above, nor past a line at the margin
    // that is no item: the list began after it)
    if (++seen > 400) break;
    if (blankLine(text)) continue;
    const lead = leadOf(text);
    if (lead === null || lead.marker === "") {
      const indentation = /^[ \t]*/.exec(text.slice(lead?.quote ?? 0))![0].length;
      if (indentation === 0 && (lead?.quote ?? 0) <= item.quote) break;
      continue;
    }
    if (lead.quote !== item.quote) {
      if (lead.quote < item.quote) break;
      continue;
    }
    const col = markerColumn(lead);
    if (col === at) {
      if (inward) {
        const least = textWidth(lead);
        // a list in that item already: the item joins it, at its column
        // (a level from here could land in that list's last item's text)
        for (let k = deeper.length - 1; k >= 0; k--) if (deeper[k]! >= col + least && deeper[k]! <= col + least + 3) return deeper[k]! - at;
        return Math.max(least, Math.min(levelColumns(indent), least + 3));
      }
    } else if (col > at) {
      deeper.push(col);
    } else if (col < at) {
      if (inward) return 0;
      // the parent: an item whose text the item is in (one at a lesser
      // column whose text begins past it is another list beside it)
      if (col + textWidth(lead) <= at) return col - at;
    }
  }
  return 0;
}

/** `text` (one line) moved `delta` columns in or out, its quote's `>`s
 * kept: in, by a tab where the setting is the tab and a tab gives exactly
 * that (its indentation begins on a stop), else by spaces before its
 * marker or text; out, by taking off what a move in gave (a tab, or
 * spaces), else its indentation written again a level less. A blank line
 * is left as it is; a line is never moved out past its quote. */
export function reindent(text: string, delta: number, indent: Indent = DEFAULT_INDENT): string {
  if (delta === 0 || blankLine(text)) return text;
  const q = leadOf(text)?.quote ?? 0;
  const ws = /^[ \t]*/.exec(text.slice(q))![0];
  const head = text.slice(0, q);
  const rest = text.slice(q + ws.length);
  const start = columnAt(head, q);
  if (delta > 0) {
    if (indent === "tab" && delta === TAB_STOP && start % TAB_STOP === 0) return head + "\t" + ws + rest;
    return head + ws + " ".repeat(delta) + rest;
  }
  const end = columnAt(head + ws, q + ws.length);
  const target = Math.max(start, end + delta);
  const width = (w: string) => columnAt(head + w, q + w.length);
  // what a move in gave, from the beginning or from the end
  for (let k = 1; k <= ws.length; k++) {
    if (width(ws.slice(k)) === target) return head + ws.slice(k) + rest;
    if (width(ws.slice(0, ws.length - k)) === target) return head + ws.slice(0, ws.length - k) + rest;
  }
  // written again: tabs from stop to stop where the setting is the tab
  let col = start;
  let out = "";
  while (indent === "tab" && col % TAB_STOP === 0 && col + TAB_STOP <= target) {
    out += "\t";
    col += TAB_STOP;
  }
  return head + out + " ".repeat(target - col) + rest;
}

/** The column a line's text (or marker) begins at, past its quote. */
export function textColumn(text: string): number {
  const q = leadOf(text)?.quote ?? 0;
  return columnAt(text, q + /^[ \t]*/.exec(text.slice(q))![0].length);
}

/** After an item moved out (Shift-Tab), the rest of the list it left (the
 * lines from `from` indented at least `at` columns, its marker's old
 * column, and the blank lines among them) goes under the item, line
 * `item` now: into the list the item has in it, at that list's column, or
 * else at the column of its text (where the rest is not already within
 * three columns of it), so that the reader reads those items as the
 * moved item's, not as its neighbours or code. `lines` is changed in
 * place; returns the lines changed. */
export function underMoved(lines: string[], item: number, from: number, at: number): number[] {
  const changed: number[] = [];
  const lead = leadOf(lines[item]!);
  if (lead === null || lead.marker === "") return changed;
  const col = markerColumn(lead);
  const text = col + textWidth(lead);
  let target = at >= text && at <= text + 3 ? at : text;
  for (let j = item + 1; j < from; j++) {
    const l = leadOf(lines[j]!);
    if (l !== null && l.marker !== "" && markerColumn(l) > col) {
      target = markerColumn(l);
      break;
    }
  }
  const delta = target - at;
  if (delta === 0) return changed;
  for (let j = from; j < lines.length; j++) {
    const t = lines[j]!;
    if (blankLine(t)) continue;
    if (textColumn(t) < at) break;
    lines[j] = reindent(t, delta, Math.abs(delta));
    changed.push(j);
  }
  return changed;
}

/** A numbered item's marker: its parenthesis, number and delimiter. */
const NUMBERED = /^(\(?)(\d{1,9})([.)])$/;

/** The item before `i` in its own list (the same quote, the same column,
 * the same kind of marker), or -1 where `i` begins its list. */
function siblingBefore(lines: readonly string[], leads: readonly (Lead | null)[], i: number): number {
  const me = leads[i]!;
  const at = markerColumn(me);
  const kind = (l: Lead) => l.marker.replace(/\d+/, "1");
  for (let j = i - 1; j >= 0 && j >= i - 400; j--) {
    const text = lines[j]!;
    if (blankLine(text)) continue;
    const lead = leads[j] ?? null;
    if (lead !== null) {
      if (lead.quote !== me.quote) {
        if (lead.quote < me.quote) return -1;
        continue;
      }
      const col = markerColumn(lead);
      if (col === at) return kind(lead) === kind(me) ? j : -1;
      if (col < at) return -1;
      continue;
    }
    // a line that begins no item: in an item's text when it is indented
    // past the marker, or a line that goes on with a paragraph
    const q = leadOf(text)?.quote ?? 0;
    const col = columnAt(text, q + /^[ \t]*/.exec(text.slice(q))![0].length);
    if (col > at) continue;
    if (j > 0 && !blankLine(lines[j - 1]!)) continue;
    return -1;
  }
  return -1;
}

/** The numbered items of `after` (lines that were `before`, some moved in
 * or out; `items[i]`: whether the reader says line `i` begins an item)
 * counted again where a move changed their lists (as
 * VS Code's Markdown All in One and Obsidian do): an item that begins
 * a list now, and did not, is 1 (a numbered list can begin straight under
 * a line of text only at 1: any other number is read as more text); one
 * that follows another item than before, or an item whose number changed,
 * is the next number (the same, in a list of one number: `1. 1. 1.`). A
 * marker that grows (`9.` to `10.`) keeps its item's text under it: the
 * item's later lines move with it. */
export function renumber(before: readonly string[], after: readonly string[], items: readonly boolean[]): string[] {
  const out = [...after];
  const lead = (t: string) => {
    const l = leadOf(t);
    return l !== null && l.marker !== "" ? l : null;
  };
  const old = before.map((t, i) => (items[i] ? lead(t) : null));
  const now = out.map((t, i) => (items[i] ? lead(t) : null));
  const changed = new Set<number>();
  const number = (l: Lead) => Number(NUMBERED.exec(l.marker)?.[2] ?? NaN);
  for (let i = 0; i < out.length; i++) {
    const me = now[i];
    if (me == null || !NUMBERED.test(me.marker)) continue;
    const was = old[i] == null ? -1 : siblingBefore(before, old, i);
    const prev = siblingBefore(out, now, i);
    if (prev === was && !(prev >= 0 && changed.has(prev))) continue;
    let n: number;
    if (prev >= 0) {
      // the next number, or the same in a list of one number: as the list
      // it is in now counts, else as the one it was in did
      const p = now[prev]!;
      const pp = siblingBefore(out, now, prev);
      const same = pp >= 0 ? number(now[pp]!) === number(p) : was >= 0 && number(old[was]!) === number(old[i]!);
      n = number(p) + (same ? 0 : 1);
    } else if (was >= 0) n = 1;
    else continue;
    if (n === number(me)) continue;
    const m = NUMBERED.exec(me.marker)!;
    const marker = `${m[1]}${n}${m[3]}`;
    const oldWidth = me.marker.length + me.gap.length;
    const gap = /^ {1,4}$/.test(me.gap) ? " ".repeat(Math.max(1, oldWidth - marker.length)) : me.gap;
    const text = out[i]!;
    out[i] = text.slice(0, me.markerAt) + marker + gap + text.slice(me.markerAt + me.marker.length + me.gap.length);
    changed.add(i);
    const grown = marker.length + gap.length - oldWidth;
    if (grown > 0) {
      // the item's later lines, to the first that is not in it
      const at = markerColumn(me);
      for (let j = i + 1; j < out.length; j++) {
        const t = out[j]!;
        if (blankLine(t)) continue;
        if (textColumn(t) <= at) break;
        out[j] = reindent(t, grown, grown);
        now[j] = items[j] ? lead(out[j]!) : null;
      }
    }
    now[i] = lead(out[i]!);
  }
  return out;
}

// ---- the Markdown commands' lines (DESIGN, "Commands and keys", the
// formatting commands): what to write at the beginnings of lines the
// commands were given. Which lines are items is the reader's to say: the
// editor passes it (`items`, from the spans where they are current); these
// only write the markers.

/** What kind of list an item is: a bullet's, a number's, or a task's (a
 * bullet with a box; a numbered task counts as a number's). */
export type ListKind = "bullet" | "numbered" | "task";

export function kindOfLead(lead: Lead): ListKind {
  if (/^[\d(#]/.test(lead.marker)) return "numbered";
  return lead.task === "" ? "bullet" : "task";
}

/** The width of the spaces at the beginning of `text` from column `at`. */
function spacesAt(text: string, at: number): number {
  return /^[ \t]*/.exec(text.slice(at))![0].length;
}

/** Whether a line is blank. */
function blank(text: string): boolean {
  return text.trim() === "";
}

/** `lines` made a list of `kind`, or plain again when every item among
 * them is of that kind already (`items[i]`: whether the reader says line
 * `i` begins an item). A paragraph is one item, as the preview shows it:
 * its first line takes the marker, the lines that continue it are
 * indented under the item's text. An item of another kind changes its
 * marker and keeps its text; the lines under it (its later lines, a list
 * in it) move with its text. Numbers count from 1 in each list. Returns
 * the lines, as many. */
export function relist(lines: readonly string[], items: readonly boolean[], kind: ListKind): string[] {
  const leads = lines.map((t, i) => (items[i] ? leadOf(t) : null));
  const isItem = (l: Lead | null): l is Lead => l !== null && l.marker !== "";
  const firstText = lines.findIndex((t) => !blank(t));
  const off = firstText >= 0 && isItem(leads[firstText] ?? null) && leads.every((l) => !isItem(l) || kindOfLead(l) === kind);
  /** The items open above a line: the column of each one's marker, how
   * far its text moved, its number, whether this command made it. */
  const open: { at: number; moved: number; count: number; made: boolean }[] = [];
  const top = () => open[open.length - 1];
  const marker = (count: number, task: string): string =>
    kind === "numbered" ? `${count}. ` : kind === "task" ? `- ${task === "" ? "[ ] " : task.trimEnd() + " "}` : "- ";
  const out: string[] = [];
  /** Paragraphs made items so far (numbered on from each other). */
  let made = 0;
  for (let i = 0; i < lines.length; i++) {
    const text = lines[i]!;
    if (blank(text)) {
      out.push(text);
      continue;
    }
    const lead = leads[i] ?? null;
    if (isItem(lead)) {
      // the items it is not in are closed; one at its own column is the
      // item before it in the same list
      let before: (typeof open)[number] | undefined;
      while (open.length > 0 && top()!.at >= lead.markerAt) before = open.pop();
      const count = before !== undefined && before.at === lead.markerAt ? before.count + 1 : 1;
      const indent = Math.max(0, lead.markerAt - lead.quote + (top()?.moved ?? 0));
      const head = text.slice(0, lead.quote) + " ".repeat(indent);
      const m = off ? "" : marker(count, lead.task);
      out.push(head + m + text.slice(lead.end));
      open.push({ at: lead.markerAt, moved: head.length + m.length - lead.end, count, made: false });
      continue;
    }
    // a line that begins no item
    const quote = leadOf(text)?.quote ?? 0;
    const ind = spacesAt(text, quote);
    const continues = i > 0 && !blank(lines[i - 1]!);
    // (a line that continues a paragraph is in the item that paragraph is
    // in, however it is indented)
    if (!continues) while (open.length > 0 && top()!.at >= quote + ind) open.pop();
    const under = top();
    if (under !== undefined && (quote + ind > under.at || continues)) {
      // in an item: moved with its text, but a lazy line of an item that
      // was there, which needs no indentation
      if (quote + ind <= under.at && !under.made) out.push(text);
      else out.push(text.slice(0, quote) + " ".repeat(Math.max(0, ind + under.moved)) + text.slice(quote + ind));
      continue;
    }
    open.length = 0;
    if (off || continues) {
      out.push(text);
      continue;
    }
    // a paragraph's first line: an item now
    const m = marker(++made, "");
    out.push(text.slice(0, quote + ind) + m + text.slice(quote + ind));
    open.push({ at: quote + ind, moved: m.length, count: made, made: true });
  }
  return out;
}

/** Each task's box among `lines` ticked, or, when every one is ticked
 * already, unticked; null when none of them is a task. */
export function tickTasks(lines: readonly string[], items: readonly boolean[]): string[] | null {
  const boxes = lines.map((t, i) => {
    const lead = items[i] ? leadOf(t) : null;
    return lead === null || lead.task === "" ? null : lead.end - lead.task.length;
  });
  if (boxes.every((b) => b === null)) return null;
  const tick = boxes.some((b, i) => b !== null && lines[i]![b + 1] === " ");
  return lines.map((t, i) => {
    const b = boxes[i];
    return b == null ? t : t.slice(0, b + 1) + (tick ? "x" : " ") + t.slice(b + 2);
  });
}

/** Where a quote typed inside an item has its `>` on a line (`- > words`,
 * and `  > more` on the item's later lines): at a quote's line, its first
 * `>`; at an item's beginning, after its marker (and box); elsewhere after
 * the line's indentation. Only for taking such a quote off: the command
 * makes a quote around the item (below). */
function quoteInside(text: string, item: boolean): { at: number; quoted: boolean } {
  const lead = leadOf(text);
  if (lead !== null && lead.quote > 0) return { at: text.indexOf(">"), quoted: true };
  if (item && lead !== null && lead.marker !== "") return { at: lead.end, quoted: text[lead.end] === ">" };
  const at = spacesAt(text, 0);
  return { at, quoted: text[at] === ">" };
}

/** `text` with the `>` at column `at` taken off, and the one space after
 * it; a line left blank is made empty. */
function unquoted(text: string, at: number): string {
  const width = text[at + 1] === " " ? 2 : 1;
  const after = text.slice(0, at) + text.slice(at + width);
  return blank(after) ? "" : after;
}

/** `lines` made a block quote, or, when every line is quoted already, a
 * level of quote taken off. The `> ` goes at one column for the whole
 * run, the least indentation among its lines: before an item's marker,
 * so the quote is around the item (`> - words`),
 * and inside whatever the run itself is inside (an item in an item whose
 * beginning is not among the lines: `  > - words`). A blank line between
 * two quoted lines takes `>` at that column (one quote, not two). A quote
 * typed inside an item (`- > words`) is taken off too, when the lines are
 * not quoted around. */
export function toggleQuote(lines: readonly string[], items: readonly boolean[]): string[] {
  const first = lines.findIndex((t) => !blank(t));
  const last = lines.length - 1 - [...lines].reverse().findIndex((t) => !blank(t));
  if (first < 0) return lines.map(() => "> ");
  const shallowest = lines.filter((t) => !blank(t)).reduce((a, t) => (spacesAt(t, 0) < spacesAt(a, 0) ? t : a));
  const at = spacesAt(shallowest, 0);
  if (lines.every((t) => blank(t) || t[at] === ">")) return lines.map((t) => (blank(t) ? t : unquoted(t, at)));
  const inside = lines.map((t, i) => quoteInside(t, items[i] ?? false));
  if (lines.every((t, i) => blank(t) || inside[i]!.quoted)) return lines.map((t, i) => (blank(t) ? t : unquoted(t, inside[i]!.at)));
  const indent = shallowest.slice(0, at);
  return lines.map((t, i) => {
    if (blank(t)) return i > first && i < last ? indent + ">" : t;
    return t[at] === ">" ? t : t.slice(0, at) + "> " + t.slice(at);
  });
}

/** An ATX heading's opening `#`s at column `at` of `text`, with the
 * spaces after them. */
const ATX = /^(#{1,6})(?:[ \t]+|$)/;

/** The level of an ATX heading beginning at column `at`, or 0. */
export function headingAt(text: string, at: number): number {
  return ATX.exec(text.slice(at))?.[1]!.length ?? 0;
}

/** `text` made a heading of `level` at column `at` (after a list's or a
 * quote's beginning), or plain text (`level` 0): its `#`s, and for plain
 * text a closing run of `#`s, taken off first. */
export function setHeading(text: string, at: number, level: number): string {
  let rest = text.slice(at);
  const m = ATX.exec(rest);
  if (m !== null) rest = rest.slice(m[0].length);
  if (level === 0) return text.slice(0, at) + (m === null ? rest : rest.replace(/[ \t]+#+[ \t]*$|^#+[ \t]*$/, ""));
  return text.slice(0, at) + "#".repeat(level) + " " + rest;
}

/** The fence for a code block around `lines`: three backticks, or one
 * more than the longest run of backticks that begins a line in it. */
export function fenceFor(lines: readonly string[]): string {
  let n = 3;
  for (const t of lines) {
    const m = /^[ \t>]*(`{3,})/.exec(t);
    if (m !== null) n = Math.max(n, m[1]!.length + 1);
  }
  return "`".repeat(n);
}

/** The backticks around inline code of `text`: one more than its longest
 * run, and a space inside each where the text begins or ends with one. */
export function codeTicks(text: string): { open: string; close: string } {
  const longest = Math.max(0, ...(text.match(/`+/g) ?? []).map((r) => r.length));
  const ticks = "`".repeat(longest + 1);
  const pad = text.startsWith("`") || text.endsWith("`") ? " " : "";
  return { open: ticks + pad, close: pad + ticks };
}

/** Whether a paste of `text` over selected words makes them a link to
 * it: one address of the web (`http`, `https`) or of mail (`mailto`),
 * with nothing else (spaces around it aside). */
export function pastedAddress(text: string): string | null {
  const t = text.trim();
  return /^(?:https?:\/\/[^\s/]+\S*|mailto:[^\s@]+@\S+)$/i.test(t) ? t : null;
}

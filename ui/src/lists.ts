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

/** How far an item moves in (`delta` > 0) or out (< 0) with Tab, among
 * the lines above it, nearest first: in, under the item before it at its
 * own level, by that item's marker and the spaces after it; out, to its
 * parent's level. 0 when there is no such item (the first item of a list
 * has nothing to go under; an item of the outermost list is out already). */
export function shift(item: Lead, above: Iterable<string>, inward: boolean): number {
  let seen = 0;
  for (const text of above) {
    // (a list is not looked for far above, nor past a line at the margin
    // that is no item: the list began after it)
    if (++seen > 400) break;
    if (text.trim() === "") continue;
    const lead = leadOf(text);
    if (lead === null || lead.marker === "") {
      const indent = /^[ \t]*/.exec(text.slice(lead?.quote ?? 0))![0].length;
      if (indent === 0 && (lead?.quote ?? 0) <= item.quote) break;
      continue;
    }
    if (lead.quote !== item.quote) {
      if (lead.quote < item.quote) break;
      continue;
    }
    if (lead.markerAt === item.markerAt) {
      if (inward) return lead.marker.length + Math.min(Math.max(lead.gap.length, 1), 4);
    } else if (lead.markerAt < item.markerAt) {
      return inward ? 0 : lead.markerAt - item.markerAt;
    }
  }
  return 0;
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

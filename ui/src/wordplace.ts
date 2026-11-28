// Where a word double-clicked in the preview is in the text (DESIGN, "The
// panes kept together", "A double click on a word"): plain functions of
// text, without the DOM; follow.ts finds the block, its lines and the word
// in the preview, and calls them.
//
// - In a code block the place is exact: the code's lines are found among
//   the block's lines of the text (each after its container's indentation
//   or `>` markers), and the line and column are carried over.
// - Elsewhere the word is found: the n-th occurrence of the word in the
//   block's rendered text is taken to be the n-th in its source, once the
//   source's markup that shows no words (a link's address and title,
//   attributes, tags, entities, escapes, footnote marks, formulas, list
//   numbers, fences) is blanked out, each character for a space, so that
//   places in it are places in the source.
//
// Only erasable TypeScript, so that Node can run the tests on this file as
// it is (ui/tests/wordplace.test.mjs).

/** A character that is part of a word: a letter, a digit, a mark. */
const WORDISH = /[\p{L}\p{N}\p{M}]/u;

/** What a double click selects: a run of letters, digits and marks (an
 * underscore or an apostrophe inside it too: `snake_case`, `don't`). */
const WORD = /^[\p{L}\p{N}\p{M}](?:[\p{L}\p{N}\p{M}_]|['’](?=[\p{L}\p{N}\p{M}]))*$/u;

function wordish(c: string | undefined): boolean {
  return c !== undefined && WORDISH.test(c);
}

/** `s` with typographic apostrophes as `'` (the reader makes them from
 * `'`). Same length. */
function straight(s: string): string {
  return s.replace(/[’‘]/g, "'");
}

/** The word `s` (a selection's text, a space after it allowed: Windows
 * selects one), or null when it is not one word. */
export function oneWord(s: string): string | null {
  const w = s.replace(/\s+$/, "");
  return WORD.test(w) ? straight(w) : null;
}

/** Whether `text[from..to)` is a whole word: one word, not part of a
 * longer one. */
export function wholeWord(text: string, from: number, to: number): boolean {
  return oneWord(text.slice(from, to)) !== null && !wordish(text[from - 1]) && !wordish(text[to]);
}

/** Where `word` occurs in `text` as a whole word (not inside a longer
 * one), in order. */
export function occurrences(text: string, word: string): number[] {
  const t = straight(text);
  const out: number[] = [];
  if (word === "") return out;
  for (let i = t.indexOf(word); i >= 0; i = t.indexOf(word, i + 1)) {
    if (!wordish(t[i - 1]) && !wordish(t[i + word.length])) out.push(i);
  }
  return out;
}

const NAMED: Record<string, string> = {
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
  nbsp: " ",
  rsquo: "'",
  lsquo: "'",
  ldquo: "“",
  rdquo: "”",
  mdash: "—",
  ndash: "–",
  hellip: "…",
  copy: "©",
};

/** `s` as spaces, its line breaks kept. */
function blank(s: string): string {
  return s.replace(/[^\n]/g, " ");
}

/** The pieces of Markdown that show no words of their own, and what each
 * becomes. One pass, so that a code span (kept whole) is not taken apart
 * by the others (a fence's line first: its backticks are no span). */
const MARKUP = new RegExp(
  [
    // a fence's line (code in a list item, a div): its info string
    "(?<fence>^[ \\t>]*(?:`{3,}|~{3,}|:{3,}).*$)",
    // a code span: kept
    "(?<code>(?<ticks>`+)[^`][\\s\\S]*?\\k<ticks>(?!`))",
    // an HTML comment
    "(?<comment><!--[\\s\\S]*?-->)",
    // a link's or an image's address and title, after its text
    "(?<=\\])(?<dest>\\((?:[^()\\n]|\\([^()\\n]*\\))*\\))",
    // a reference link's label, after its text
    "(?<=\\])(?<ref>\\[[^\\]\\n]*\\])",
    // a footnote's mark, and a note written inline (shown at the end)
    "(?<note>\\[\\^[^\\]\\s]+\\]|\\^\\[[^\\]]*\\])",
    // a wikilink's target, before its title
    "(?<wiki>\\[\\[[^\\]|\\n]*\\|)",
    // attributes: `{#id .class key=value}`, `{=html}`
    "(?<attr>\\{(?=\\s*(?:[#.=]|[\\w-]+=))[^{}\\n]*\\})",
    // an HTML tag (not an autolink, `<https://…>`, whose text is shown)
    "(?<tag></?[A-Za-z][\\w-]*(?:\\s[^<>]*)?/?>)",
    // an entity
    "(?<entity>&(?:#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|[A-Za-z][A-Za-z0-9]{1,31});)",
    // a formula (pandoc's `$`: no space inside its ends, no digit after)
    "(?<math>\\$\\$[\\s\\S]*?\\$\\$|\\$(?![\\s$])(?:\\\\.|[^$\\\\\\n])*?(?<![\\s\\\\])\\$(?!\\d))",
    // an escape: the backslash
    "(?<escape>\\\\(?=[!-/:-@[-`{-~]))",
    // a list's number, and a task's box, at a line's start
    "(?<number>(?<=^[ \\t>]*)(?:\\d{1,9}[.)]|\\(\\d{1,9}\\))(?=[ \\t])|(?<=^[ \\t>]*(?:[-+*]|\\d{1,9}[.)])[ \\t]+)\\[[ xX]\\](?=[ \\t]))",
  ].join("|"),
  "gmu",
);

/** The source of a block with what shows no words blanked out (each
 * character a space, an entity spaces and its character): the same length,
 * so that a place in it is a place in the source. */
export function wordsOfSource(source: string): string {
  return source.replace(MARKUP, (m: string, ...args: unknown[]) => {
    const groups = args[args.length - 1] as Record<string, string | undefined>;
    if (groups["code"] !== undefined) return m;
    if (groups["entity"] !== undefined) {
      const name = m.slice(1, -1);
      let c: string | undefined;
      if (name[0] === "#") {
        const n = name[1] === "x" || name[1] === "X" ? parseInt(name.slice(2), 16) : parseInt(name.slice(1), 10);
        c = n > 0 && n <= 0x10ffff ? String.fromCodePoint(n) : undefined;
      } else c = NAMED[name];
      // (spaces, then its character: a word it begins is found, its
      // place within the entity; a character of the astral planes is two)
      return c === undefined ? blank(m) : (" ".repeat(m.length) + c).slice(-m.length);
    }
    return blank(m);
  });
}

/** The place in `source` (a block's text) of the word that is at `at` in
 * `rendered` (the block's text as shown): the same occurrence, counted
 * among the whole words of each. Null when the word is not in the source
 * at all (a number the reader made, a footnote's mark); past the source's
 * last occurrence, the last. */
export function findWord(source: string, rendered: string, at: number, word: string): number | null {
  const n = occurrences(rendered, word).filter((i) => i < at).length;
  const found = occurrences(wordsOfSource(source), word);
  if (found.length === 0) return null;
  return found[Math.min(n, found.length - 1)]!;
}

/** A line of code in the text: where its text begins (after its leading
 * whitespace), how much leading whitespace the code's line has, and where
 * the whitespace before `start` begins in the text. */
interface CodeLine {
  start: number;
  lead: number;
  space: number;
}

/** A code block's lines among a block's text: for each line of `code`,
 * where it begins in `source` (after the container's indentation and
 * markers) and how much leading whitespace of the code is before that
 * place. The `k`-th place where all of them follow one another (a block
 * can hold several code blocks: the k-th `<pre>` is the k-th found).
 * Null when not found. */
function codeLines(source: string, code: string, k: number): CodeLine[] | null {
  const src = source.split("\n");
  const starts: number[] = [];
  for (let i = 0, at = 0; i < src.length; at += src[i]!.length + 1, i++) starts.push(at);
  const lines = code.replace(/\n$/, "").split("\n");
  const fence = /^[ \t>]*(?:`{3,}|~{3,})/;
  let seen = 0;
  for (let s = 0; s + lines.length <= src.length; s++) {
    const found: CodeLine[] = [];
    for (let j = 0; j < lines.length; j++) {
      const line = src[s + j]!;
      const c = lines[j]!;
      const rest = c.replace(/^[ \t]+/, "");
      if (!line.endsWith(rest)) break;
      const before = line.slice(0, line.length - rest.length);
      if (!/^[ \t>]*$/.test(before)) break;
      const start = starts[s + j]! + before.length;
      found.push({ start, lead: c.length - rest.length, space: start - (before.length - before.replace(/[ \t]+$/, "").length) });
    }
    if (found.length < lines.length) continue;
    // after a fence, or indented (four columns, or a tab, before it)
    const first = src[s]!;
    const indented = /^[ \t>]*(?: {4}|\t)/.test(first.slice(0, found[0]!.start - starts[s]!));
    if (!(s > 0 && fence.test(src[s - 1]!)) && !indented) continue;
    if (seen++ === k) return found;
    s += lines.length - 1;
  }
  return null;
}

/** The places in `source` (a block's text) of `from` and `to`, places in
 * the text of the `k`-th code block of that block (`code`); null when its
 * lines are not found there. */
export function codePlace(source: string, code: string, k: number, from: number, to: number): [number, number] | null {
  const lines = codeLines(source, code, k);
  if (lines === null) return null;
  const at = (offset: number): number => {
    const before = code.slice(0, offset);
    const line = Math.min(before.split("\n").length - 1, lines.length - 1);
    const col = offset - (before.lastIndexOf("\n") + 1);
    const l = lines[line]!;
    // (in the code's leading whitespace, which a tab may have become)
    return col >= l.lead ? l.start + col - l.lead : Math.max(l.space, l.start - (l.lead - col));
  };
  return [at(from), at(to)];
}

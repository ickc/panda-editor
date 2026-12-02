// Whitespace shown in the text view (`view.whitespace`; DESIGN, "Kinds and
// views", "Whitespace shown"), and the two spaces of no width that
// CodeMirror's own `highlightSpecialChars` misses (every view).
//
// The rule is VS Code's `renderWhitespace: "boundary"` (its
// viewLineRenderer.ts): a space is drawn unless it is a single one between
// two characters that are not whitespace; the spaces that begin and end a
// line, and every tab, are drawn. Ours counts every space of Unicode's
// (`\p{Zs}`) as whitespace beside a space, where VS Code counts only space
// and tab, and draws the unusual ones too, which VS Code's whitespace
// never does: a non-breaking space (U+00A0, U+202F) a small ring, every
// other a faint box, each named on hover. Every mark is a class on the
// character itself (a mark decoration, as CodeMirror's own
// `highlightWhitespace`), never a widget in its place: no character
// changes width, and turning the switch on moves no text.

import type { Extension } from "@codemirror/state";
import { Decoration, type highlightSpecialChars, MatchDecorator, ViewPlugin } from "@codemirror/view";

/** `highlightSpecialChars`' configuration (its type is not exported). */
type SpecialCharConfig = NonNullable<Parameters<typeof highlightSpecialChars>[0]>;

/** What a whitespace character is drawn as. */
export type Kind = "space" | "tab" | "nbsp" | "other";

/** Unicode's space separators (`\p{Zs}`, Unicode 16) but the space, by
 * name: the names shown on hover. */
export const SPACE_NAMES: ReadonlyMap<number, string> = new Map([
  [0x00a0, "NO-BREAK SPACE"],
  [0x1680, "OGHAM SPACE MARK"],
  [0x2000, "EN QUAD"],
  [0x2001, "EM QUAD"],
  [0x2002, "EN SPACE"],
  [0x2003, "EM SPACE"],
  [0x2004, "THREE-PER-EM SPACE"],
  [0x2005, "FOUR-PER-EM SPACE"],
  [0x2006, "SIX-PER-EM SPACE"],
  [0x2007, "FIGURE SPACE"],
  [0x2008, "PUNCTUATION SPACE"],
  [0x2009, "THIN SPACE"],
  [0x200a, "HAIR SPACE"],
  [0x202f, "NARROW NO-BREAK SPACE"],
  [0x205f, "MEDIUM MATHEMATICAL SPACE"],
  [0x3000, "IDEOGRAPHIC SPACE"],
]);

/** The two format characters that act as spaces, have no width, and are
 * not among CodeMirror's special characters (which has U+200B and
 * U+FEFF): drawn as its dot, in every view, as those are. */
export const ZERO_WIDTH_NAMES: ReadonlyMap<number, string> = new Map([
  [0x180e, "MONGOLIAN VOWEL SEPARATOR"],
  [0x2060, "WORD JOINER"],
]);

/** A character's name as hover shows it: "U+00A0 NO-BREAK SPACE". */
export function spaceTitle(code: number): string {
  const name = SPACE_NAMES.get(code) ?? ZERO_WIDTH_NAMES.get(code) ?? "";
  return `U+${code.toString(16).toUpperCase().padStart(4, "0")} ${name}`.trimEnd();
}

/** What a whitespace character is drawn as; null if it is none. */
export function kindOf(code: number): Kind | null {
  if (code === 0x20) return "space";
  if (code === 0x09) return "tab";
  if (code === 0xa0 || code === 0x202f) return "nbsp";
  return SPACE_NAMES.has(code) ? "other" : null;
}

/** A run of whitespace: tabs and Unicode's spaces. */
const RUN = /[\t\p{Zs}]+/gu;

/** The marks of one run of whitespace (`run`, as long as it goes, so
 * that the characters around it are not whitespace): one for each of its
 * characters, null where nothing is drawn. `inside`: the run has a
 * character on each side in its line. The one thing not drawn: a single
 * space inside a line (VS Code's "boundary"). */
export function runMarks(run: string, inside: boolean): (Kind | null)[] {
  if (inside && run === " ") return [null];
  const marks: (Kind | null)[] = [];
  for (let i = 0; i < run.length; i++) marks.push(kindOf(run.charCodeAt(i)));
  return marks;
}

/** Where a line's marks are (its offsets, one character each), and what
 * each is: the rule as the editor applies it, for the tests. */
export function lineMarks(line: string): { at: number; kind: Kind }[] {
  const out: { at: number; kind: Kind }[] = [];
  for (const m of line.matchAll(RUN)) {
    const from = m.index;
    const inside = from > 0 && from + m[0].length < line.length;
    runMarks(m[0], inside).forEach((kind, i) => {
      if (kind !== null) out.push({ at: from + i, kind });
    });
  }
  return out;
}

const plain: Record<"space" | "tab", Decoration> = {
  space: Decoration.mark({ class: "cm-highlightSpace" }),
  tab: Decoration.mark({ class: "cm-highlightTab" }),
};
/** The unusual spaces' marks, by code point (each with its name). */
const named = new Map<number, Decoration>();
function namedMark(code: number, kind: "nbsp" | "other"): Decoration {
  let deco = named.get(code);
  if (deco === undefined) {
    deco = Decoration.mark({ class: kind === "nbsp" ? "pd-nbsp" : "pd-space", attributes: { title: spaceTitle(code) } });
    named.set(code, deco);
  }
  return deco;
}

const matcher = new MatchDecorator({
  regexp: RUN,
  // (a run is matched whole: what is drawn depends on its neighbours)
  boundary: /[^\t\p{Zs}]/u,
  decorate(add, from, to, match, view) {
    const { doc } = view.state;
    const before = from === 0 ? "\n" : doc.sliceString(from - 1, from);
    const after = to === doc.length ? "\n" : doc.sliceString(to, to + 1);
    const inside = before !== "\n" && after !== "\n";
    const run = match[0];
    runMarks(run, inside).forEach((kind, i) => {
      if (kind === null) return;
      const at = from + i;
      add(at, at + 1, kind === "space" || kind === "tab" ? plain[kind] : namedMark(run.charCodeAt(i), kind));
    });
  },
});

/** The marks of whitespace shown (the switch's). */
export const whitespaceMarks: Extension = ViewPlugin.define(
  (view) => ({
    decorations: matcher.createDeco(view),
    update(u) {
      this.decorations = matcher.updateDeco(u, this.decorations);
    },
  }),
  { decorations: (v) => v.decorations },
);

/** `highlightSpecialChars`' configuration: CodeMirror's characters, and
 * the two of `ZERO_WIDTH_NAMES`, each drawn as its placeholder (a dot, or
 * a control picture) with CodeMirror's description, but ours named as
 * ours (it would call them control characters). */
export const specialChars: SpecialCharConfig = {
  addSpecialChars: /[\u180e\u2060]/,
  render(code: number, description: string | null, placeholder: string) {
    const span = document.createElement("span");
    span.textContent = placeholder;
    span.title = ZERO_WIDTH_NAMES.has(code) ? spaceTitle(code) : (description ?? "");
    span.setAttribute("aria-label", span.title);
    span.className = "cm-specialChar";
    return span;
  },
};

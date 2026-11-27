// Code coloured in the editor (DESIGN, "Code coloured"): the code of a
// fenced block whose first class names a language CodeMirror knows is
// coloured by that language's parser (code.ts). Which blocks are code,
// their language and their lines are the core's reader's (the spans and
// the `languages` of `styled`: `codeBlocksIn` in spans.ts), never a second
// reading of Markdown here; the colours are of the editor's own text, so
// that what is typed in a block is coloured at once, and the spans' places
// follow typing ahead of the core as the styling's do.
//
// Only the blocks on screen are decorated, and of a long block only its
// lines on screen; a block's text is parsed again only when it or its
// language changed (code.ts keeps the trees, and parses a long block
// again from the tree of its text before the key).

import type { Extension, Range, Text } from "@codemirror/state";
import { StateEffect } from "@codemirror/state";
import { Decoration, type DecorationSet, type EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

import { languageName, onCodeArrived, parserFor, tokensOf, treeOf } from "./code";
import { type CodeBlock, codeBlocksIn, spansIn } from "./spans";
import { spansOf, syntaxOf } from "./styling";

/** A language's parser arrived: what waited for it is coloured. */
const codeReady = StateEffect.define<null>();

const marks = new Map<string, Decoration>();
function markOf(classes: string): Decoration {
  let m = marks.get(classes);
  if (m === undefined) {
    m = Decoration.mark({ class: classes });
    marks.set(classes, m);
  }
  return m;
}

/** A block's code as one text, and where each of its lines starts in it. */
interface Code {
  text: string;
  starts: number[];
}

/** The code of the blocks of a text, by their lines (scrolling a text
 * makes it again for no block). */
const codes = new WeakMap<Text, Map<string, Code>>();

function codeOf(doc: Text, b: CodeBlock): Code {
  let known = codes.get(doc);
  if (known === undefined) {
    known = new Map();
    codes.set(doc, known);
  }
  const key = `${b.lines[0]?.[0] ?? -1}:${b.lines.at(-1)?.[1] ?? -1}:${b.lines.length}`;
  let c = known.get(key);
  if (c === undefined) {
    const parts: string[] = [];
    const starts: number[] = [];
    let at = 0;
    for (const [from, to] of b.lines) {
      starts.push(at);
      parts.push(doc.sliceString(from, to));
      at += to - from + 1;
    }
    c = { text: parts.join("\n"), starts };
    known.set(key, c);
  }
  return c;
}

/** The last line of `starts` that starts at `at` or before. */
function lineOf(starts: readonly number[], at: number): number {
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid]! <= at) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

function decorate(view: EditorView): DecorationSet {
  const state = view.state;
  const syntax = syntaxOf(state);
  if (syntax === null || (syntax.table.languages?.length ?? 0) === 0) return Decoration.none;
  const doc = state.doc;
  const { from, to } = view.viewport;
  const shown = spansIn(syntax.table, syntax.back.mapPos(from, -1), syntax.back.mapPos(to, 1));
  const out: Range<Decoration>[] = [];
  try {
    for (const b of codeBlocksIn(syntax.table, syntax.names, shown, doc, syntax.startOf, syntax.endOf)) {
      if (b.lines.length === 0) continue;
      const parser = parserFor(b.language);
      // (null: no parser for it, plain; undefined: on its way, `codeReady`)
      if (parser == null) continue;
      const code = codeOf(doc, b);
      const tree = treeOf(languageName(b.language), parser, code.text);
      // the lines on screen
      const first = b.lines.findIndex(([, end]) => end >= from);
      if (first < 0) continue;
      let last = first;
      while (last + 1 < b.lines.length && b.lines[last + 1]![0] <= to) last++;
      const codeFrom = code.starts[first]!;
      const codeTo = code.starts[last]! + b.lines[last]![1] - b.lines[last]![0];
      tokensOf(tree, codeFrom, codeTo, (a, z, classes) => {
        // one mark a line: what is between the lines (a quote's `>`) is
        // not code
        const mark = markOf(classes);
        for (let k = lineOf(code.starts, a); k < b.lines.length && code.starts[k]! < z; k++) {
          const [lineFrom, lineTo] = b.lines[k]!;
          const s = lineFrom + Math.max(0, a - code.starts[k]!);
          const e = Math.min(lineTo, lineFrom + z - code.starts[k]!);
          if (e > s) out.push(mark.range(s, e));
        }
      });
    }
  } catch (e) {
    // colours must never cost the text: plain, then
    console.error("colouring code failed", e);
    return Decoration.none;
  }
  return Decoration.set(out, true);
}

/** The extension: the code of the editor's fenced blocks coloured. */
export function codeColours(): Extension {
  return ViewPlugin.fromClass(
    class {
      decorations: DecorationSet;
      private readonly stop: () => void;
      constructor(view: EditorView) {
        this.decorations = decorate(view);
        this.stop = onCodeArrived(() => view.dispatch({ effects: codeReady.of(null) }));
      }
      update(u: ViewUpdate): void {
        if (
          u.docChanged ||
          u.viewportChanged ||
          spansOf(u.startState) !== spansOf(u.state) ||
          u.transactions.some((tr) => tr.effects.some((e) => e.is(codeReady)))
        ) {
          this.decorations = decorate(u.view);
        }
      }
      destroy(): void {
        this.stop();
      }
    },
    { decorations: (p) => p.decorations },
  );
}

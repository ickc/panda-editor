// Code coloured in the preview (DESIGN, "Code coloured"): pandoc's
// `<pre class="python"><code>` blocks, coloured by this page in the
// frame's document (which runs no script), as formulas are typeset
// (typesetter.ts). The language is the block's first class, which is the
// one the core names for the editor's block (style.rs): the two agree.
//
// The preview replaces only the blocks whose HTML changed, so a block is
// coloured when it is new, and an unchanged one is left as it is; a
// coloured block whose code only changed (typing in it) is changed in
// place, only where the change reached (`patch`). A pass
// colours in order and lets the browser handle a key every few
// milliseconds; a newer pass replaces an older one. A block whose
// language's code is on its way is coloured when it arrives.

import type { Parser, Tree } from "@lezer/common";

import { languageName, onCodeArrived, parserFor, shared, tokensOf, treeOf } from "./code";

/** The longest code coloured in the preview, in characters (DESIGN,
 * "Code coloured", measured in the three engines: at 500,000 a key typed
 * in the block costs the preview up to 86 ms and the first colouring
 * stalls the page up to 0.96 s, in the slowest engine; at 1,000,000, 0.67
 * and 2.3 s; one python block of 6 MB froze the page for 15 s).
 * A longer block is shown plain there,
 * and the page is told (`onCodeTooLong`); the editor still colours it. */
export const PREVIEW_CODE_MAX = 500_000;

let tooLong: ((chars: number) => void) | null = null;

/** `f` is told the length of each block left plain for its length. */
export function onCodeTooLong(f: (chars: number) => void): void {
  tooLong = f;
}

/** How long a pass works before it lets the browser handle a key. */
const SLICE_MS = 8;

function nextTask(): Promise<void> {
  return new Promise((done) => {
    const c = new MessageChannel();
    c.port1.onmessage = () => done();
    c.port2.postMessage(null);
  });
}

/** The `<code>` of each `<pre>` with a class in `node` (a block of the
 * frame). */
function codesIn(node: ChildNode): Element[] {
  if (node.nodeType !== Node.ELEMENT_NODE) return [];
  const el = node as Element;
  return Array.from(el.querySelectorAll("pre[class] > code")).filter((c) => c.parentElement!.firstElementChild === c);
}

/** A coloured code's lines are in runs of this many, each a `<span>` of
 * its own drawn as a block (preview.css), so that typing in a long block
 * changes the runs it touched and leaves the others' elements as they
 * are: the browser then lays out only those (a block of 5,000 lines
 * coloured again whole at each key cost 150 to 900 ms a key, measured). */
const RUN_LINES = 50;

interface Run {
  el: Element;
  length: number;
  /** Its tokens, as text: a run whose tokens are the same is kept. */
  tokens: string;
}

/** What a coloured `<code>` holds: its text, language, and runs. */
interface Coloured {
  text: string;
  cls: string;
  runs: Run[];
}

const coloured = new WeakMap<Element, Coloured>();

/** `from`..`to` of `text` cut into runs of `RUN_LINES` lines (each ends
 * after its last line's break, but the last). */
function runsOf(text: string, from: number, to: number): [number, number][] {
  const out: [number, number][] = [];
  let at = from;
  while (at < to) {
    let end = at;
    for (let n = 0; n < RUN_LINES && end < to; n++) {
      const nl = text.indexOf("\n", end);
      end = nl < 0 || nl >= to ? to : nl + 1;
    }
    out.push([at, end]);
    at = end;
  }
  return out;
}

/** The tokens of `tree` in `from`..`to`, as text, relative to `from`. */
function tokensIn(tree: Tree, from: number, to: number): string {
  let out = "";
  tokensOf(tree, from, to, (a, b, classes) => (out += `${a - from},${b - from},${classes};`));
  return out;
}

/** A run's element: its text, the tokens in `<span>`s of their classes. */
function runOf(doc: Document, text: string, tree: Tree, from: number, to: number): Run {
  const el = doc.createElement("span");
  el.className = "pd-run";
  let at = from;
  let tokens = "";
  tokensOf(tree, from, to, (a, b, classes) => {
    if (a > at) el.append(doc.createTextNode(text.slice(at, a)));
    const span = doc.createElement("span");
    span.className = classes;
    span.textContent = text.slice(a, b);
    el.append(span);
    tokens += `${a - from},${b - from},${classes};`;
    at = b;
  });
  if (at < to) el.append(doc.createTextNode(text.slice(at, to)));
  return { el, length: to - from, tokens };
}

/** The parser of `pre`'s first class, as `parserFor` says. */
function parserOf(pre: Element): Parser | null | undefined {
  return parserFor(pre.classList[0] ?? "");
}

/** Colours `code` (a `<code>` of the frame) by its `<pre>`'s first class:
 * true when it is done (coloured, or not to be), false when its
 * language's code is on its way. */
export function colour(code: Element): boolean {
  const pre = code.parentElement!;
  const parser = parserOf(pre);
  if (parser === undefined) return false;
  // (only text, as pandoc writes it: anything else is left alone)
  if (parser === null || code.childElementCount > 0) return true;
  const text = code.textContent ?? "";
  if (text === "") return true;
  if (text.length > PREVIEW_CODE_MAX) {
    tooLong?.(text.length);
    return true;
  }
  const cls = pre.classList[0]!;
  const tree = treeOf(languageName(cls), parser, text);
  const runs = runsOf(text, 0, text.length).map(([a, b]) => runOf(code.ownerDocument, text, tree, a, b));
  code.replaceChildren(...runs.map((r) => r.el));
  code.classList.add("pd-runs");
  coloured.set(code, { text, cls, runs });
  return true;
}

/** A `<pre>`'s attributes and its one `<code>`, as written: the same for
 * a block whose code only changed. */
function shape(pre: Element): string | null {
  const code = pre.firstElementChild;
  if (pre.localName !== "pre" || code === null || code.localName !== "code" || pre.childNodes.length !== 1) return null;
  // (without what this page adds: the cursor's mark, the runs' class)
  const [p, c] = [pre.cloneNode(false) as Element, code.cloneNode(false) as Element];
  p.classList.remove("panda-here");
  c.classList.remove("pd-runs");
  for (const e of [p, c]) if (e.getAttribute("class") === "") e.removeAttribute("class");
  return p.outerHTML + c.outerHTML;
}

/** Puts the code of `fresh` (a block of the frame, not shown) into `old`,
 * a coloured `<pre>` shown in its place, when the two differ in their
 * code only: the runs typing touched are made again, and those whose
 * tokens changed (a string opened colours what follows it); the others
 * stay as they are. False when that cannot be done (the preview then
 * shows `fresh`). */
export function patch(old: ChildNode, fresh: ChildNode): boolean {
  if (old.nodeType !== Node.ELEMENT_NODE || fresh.nodeType !== Node.ELEMENT_NODE) return false;
  const [oldPre, freshPre] = [old as Element, fresh as Element];
  const code = oldPre.firstElementChild;
  const c = code === null ? undefined : coloured.get(code);
  if (code === null || c === undefined || c.runs.length === 0) return false;
  if (shape(oldPre) === null || shape(oldPre) !== shape(freshPre)) return false;
  const parser = parserOf(freshPre);
  if (parser == null) return false;
  const text = freshPre.textContent ?? "";
  // (grown past the bound: shown plain, as `fresh`, which says so)
  if (text.length > PREVIEW_CODE_MAX) return false;
  const tree = treeOf(languageName(c.cls), parser, text);
  // the runs the change touched, and the text they are now
  const [head, tail] = shared(c.text, text);
  const changedTo = c.text.length - tail;
  let first = 0;
  let at = 0;
  while (first < c.runs.length - 1 && at + c.runs[first]!.length <= head && at + c.runs[first]!.length < changedTo) {
    at += c.runs[first]!.length;
    first++;
  }
  let last = first;
  let end = at + c.runs[first]!.length;
  while (last < c.runs.length - 1 && end < changedTo) end += c.runs[++last]!.length;
  const delta = text.length - c.text.length;
  const doc = code.ownerDocument;
  const made = runsOf(text, at, end + delta).map(([a, b]) => runOf(doc, text, tree, a, b));
  // the runs before and after: kept, unless their tokens changed
  const keep = (r: Run, from: number): Run => {
    if (tokensIn(tree, from, from + r.length) === r.tokens) return r;
    const again = runOf(doc, text, tree, from, from + r.length);
    r.el.replaceWith(again.el);
    return again;
  };
  const before: Run[] = [];
  for (let i = 0, from = 0; i < first; from += c.runs[i]!.length, i++) before.push(keep(c.runs[i]!, from));
  const after: Run[] = [];
  for (let i = last + 1, from = end + delta; i < c.runs.length; from += c.runs[i]!.length, i++) after.push(keep(c.runs[i]!, from));
  const gone = c.runs.slice(first, last + 1);
  gone[0]!.el.before(...made.map((r) => r.el));
  for (const r of gone) r.el.remove();
  coloured.set(code, { text, cls: c.cls, runs: [...before, ...made, ...after] });
  return true;
}

export class CodeColourer {
  /** The codes to colour, in order, and those waiting for their
   * language's code. */
  private queue: Element[] = [];
  private readonly waiting = new Set<Element>();
  private working = false;
  private readonly stop: () => void;

  constructor() {
    this.stop = onCodeArrived(() => {
      this.queue.push(...this.waiting);
      this.waiting.clear();
      void this.work();
    });
  }

  /** Forgets every code not coloured yet (another document). */
  cancel(): void {
    this.queue = [];
    this.waiting.clear();
  }

  /** Puts `fresh`'s code into `old` (`patch`), unless `old` still waits
   * to be coloured. */
  patch(old: ChildNode, fresh: ChildNode): boolean {
    return patch(old, fresh);
  }

  /** Colours the code of `nodes` (the blocks of the frame that are new),
   * before what was left to colour. */
  run(nodes: readonly ChildNode[]): void {
    const codes = nodes.flatMap(codesIn);
    if (codes.length === 0) return;
    this.queue = [...codes, ...this.queue];
    void this.work();
  }

  private async work(): Promise<void> {
    if (this.working) return;
    this.working = true;
    try {
      // (the first is always coloured before the browser draws: a block
      // patched by a key does not show plain for a moment)
      let until = performance.now() + SLICE_MS;
      for (let first = true; this.queue.length > 0; first = false) {
        if (!first && performance.now() > until) {
          await nextTask();
          until = performance.now() + SLICE_MS;
          continue;
        }
        const code = this.queue.shift()!;
        if (!code.isConnected) continue;
        try {
          if (!colour(code)) this.waiting.add(code);
        } catch (e) {
          // colours must never cost the text
          console.error("colouring code failed", e);
        }
      }
    } finally {
      this.working = false;
    }
  }

  destroy(): void {
    this.stop();
  }
}

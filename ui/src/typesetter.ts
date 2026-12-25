// Typesetting the preview's formulas, block by block (a block is one of
// the frame body's top-level nodes, which the preview replaces only when
// its HTML changed).
//
// A formula's output depends on more than its TeX: on the definitions
// made above it, on the equation numbers used before it, and on the
// labels it refers to. So each block keeps what it was typeset with
// (`Context`), and is typeset again only when its HTML or that changed.
// A pass walks the document from the top: blocks that are current are
// skipped (their definitions are made again, which is cheap), the others
// are typeset. Passes yield to the browser every few milliseconds and a
// newer pass replaces an older one, so typing stays responsive in a
// document of hundreds of formulas. A second pass catches references to
// labels that were not known yet (a label further down, seen for the
// first time).

import { definesSomething, type EquationLabel, type MathRenderer, references, texOf, type Typeset } from "./math";
import { loadMath, mathFont } from "./mathload";

export interface Formula {
  /** pandoc's `<span class="math inline|display">`, in the frame. */
  span: HTMLElement;
  /** What pandoc wrote in it (`\(...\)`), shown when TeX fails. */
  source: string;
  tex: string;
  display: boolean;
  /** The equation it is, if it is numbered within a heading: its
   * `data-xref-prefix` is what comes before its number (pandoc-xref's xref.js). */
  equation: HTMLElement | null;
  /** What it was last typeset with, and what that gave (`Typesetter`):
   * a formula kept in a block typeset again (an item of a list changed)
   * is not typeset again when this is the same. */
  done?: Done;
}

interface Done {
  /** The renderer it was typeset by (another after a font's change). */
  renderer: number;
  /** The definitions made before it, its equation number's start, and
   * the tags of the labels it refers to. */
  defs: string;
  prefix: string;
  counter: number;
  refs: string;
  /** What it gave: the next equation number, the labels it defines. */
  after: number;
  labels: Map<string, EquationLabel>;
}

interface Context {
  /** The definitions made above the block (their TeX, joined). */
  defs: string;
  /** Equation numbers used before it, and after it; and what came
   * before the last. */
  prefix: string;
  counter: number;
  prefixAfter: string;
  after: number;
  /** The labels its formulas define. */
  labels: Map<string, EquationLabel>;
  /** The labels its formulas refer to, and the tag each had then. */
  refs: Map<string, string | null>;
  /** A label it refers to has changed since: typeset it again. */
  stale: boolean;
}

export interface Block {
  /** The block's HTML as the core sent it: the same key, the same block. */
  key: string;
  node: ChildNode;
  formulas: Formula[];
  /** The TeX of its formulas that (may) define something. */
  definitions: string;
  context: Context | null;
}

/** A block of the frame, made from the node pandoc's HTML gave. */
export function blockOf(key: string, node: ChildNode): Block {
  const formulas: Formula[] = [];
  // (the frame's nodes are not this page's `Element`s: no `instanceof`)
  if (node.nodeType === Node.ELEMENT_NODE) {
    const el = node as Element;
    const spans = el.matches("span.math") ? [el] : Array.from(el.querySelectorAll("span.math"));
    for (const span of spans) {
      const display = span.classList.contains("display");
      if (!display && !span.classList.contains("inline")) continue;
      const source = span.textContent ?? "";
      // until it is shown (not `:has()` in the style sheet: Chromium then
      // checks the whole of a large preview at every change)
      span.classList.add("math-pending");
      formulas.push({ span: span as HTMLElement, source, tex: texOf(source, display), display, equation: span.closest<HTMLElement>("[data-xref='equation']") });
    }
  }
  return blockWith(key, node, formulas);
}

/** A block of the frame whose formulas are known (a list of which only
 * some items were made again, preview.ts): typeset again, its kept
 * formulas only where what they are typeset with changed (`Formula.done`). */
export function blockWith(key: string, node: ChildNode, formulas: Formula[]): Block {
  const definitions = formulas
    .filter((f) => definesSomething(f.tex))
    .map((f) => f.tex)
    .join("\n");
  return { key, node, formulas, definitions, context: null };
}

/** How long a pass works before it lets the browser handle a key. */
const SLICE_MS = 8;

/** What comes before a formula's number: its own, or that of the one
 * before it. */
function prefixOf(f: Formula, before: string): string {
  return f.equation?.dataset["xrefPrefix"] ?? before;
}

function nextTask(): Promise<void> {
  // (a message comes back sooner than a timeout of 0, which browsers
  // stretch to 4 ms when nested)
  return new Promise((done) => {
    const c = new MessageChannel();
    c.port1.onmessage = () => done();
    c.port2.postMessage(null);
  });
}

export class Typesetter {
  private generation = 0;
  /** Counts the renderers made (`Done.renderer`). */
  private renderers = 0;
  private renderer: Promise<MathRenderer> | null = null;

  constructor(
    /** Called once the renderer is loaded, with its style sheet. */
    private readonly ready: (stylesheet: string) => void,
    /** Called after a formula is shown (typeset, or its source marked). */
    private readonly shown: (f: Formula, ok: boolean) => void,
    /** Called after a pass, with the labels the document defines. */
    private readonly labelled: (labels: ReadonlyMap<string, EquationLabel>) => void,
  ) {}

  /** The renderer, loaded the first time a document has a formula (it is
   * the largest part of the page's code). */
  private load(): Promise<MathRenderer> {
    // (a promise that never fails: mathload.ts tries again until the
    // code arrives, and the newest pass, waiting here, then goes on)
    if (this.renderer === null) {
      const p: Promise<MathRenderer> = loadMath().then(({ m, fontData, font }) => {
        const r = new m.MathJaxRenderer(true, fontData);
        // (a renderer of a font changed meanwhile draws nothing: `reset`)
        if (this.renderer === p && font === mathFont()) this.ready(r.stylesheet);
        return r;
      });
      this.renderer = p;
    }
    return this.renderer;
  }

  /** Another formulas' font: the pass under way stops, and the next makes a
   * renderer of the new font (preview.ts then marks every block's formulas
   * to be typeset again). */
  reset(): void {
    this.generation++;
    this.renderers++;
    this.renderer = null;
  }

  /** Stops the pass under way, if any. */
  cancel(): void {
    this.generation++;
  }

  /** Typesets what is not current in `blocks` (the frame's, in order). */
  async run(blocks: readonly Block[], doc: Document): Promise<void> {
    const generation = ++this.generation;
    if (!blocks.some((b) => b.formulas.length > 0)) return;
    const r = await this.load();
    for (let pass = 0; pass < 2; pass++) {
      if (generation !== this.generation) return;
      if (!(await this.pass(r, blocks, doc, generation))) return;
      // labels that became known only further down
      const all = new Map<string, EquationLabel>();
      for (const b of blocks) b.context?.labels.forEach((l, name) => all.has(name) || all.set(name, l));
      this.labelled(all);
      let again = false;
      for (const b of blocks) {
        const c = b.context;
        if (c !== null && [...c.refs].some(([name, tag]) => (all.get(name)?.tag ?? null) !== tag)) {
          c.stale = true;
          again = true;
        }
      }
      if (!again) return;
    }
  }

  /** One pass from the top; false when a newer pass took over. */
  private async pass(r: MathRenderer, blocks: readonly Block[], doc: Document, generation: number): Promise<boolean> {
    r.begin();
    let defs = "";
    let prefix = "";
    let counter = 0;
    // labels defined above, in this pass; and those below, as last known
    const above = new Map<string, EquationLabel>();
    const below = new Map<string, { label: EquationLabel; at: number }>();
    blocks.forEach((b, at) =>
      b.context?.labels.forEach((label, name) => below.has(name) || below.set(name, { label, at })),
    );
    const known = (i: number) => {
      const m = new Map<string, EquationLabel>();
      for (const [name, { label, at }] of below) if (at > i) m.set(name, label);
      for (const [name, label] of above) m.set(name, label);
      return m;
    };
    let until = performance.now() + SLICE_MS;
    for (let i = 0; i < blocks.length; i++) {
      const b = blocks[i]!;
      if (b.formulas.length === 0) continue;
      const c = b.context;
      let current = c !== null && !c.stale && c.defs === defs && c.prefix === prefix && c.counter === counter;
      if (current) {
        // an equation now within another section
        let p = prefix;
        current = b.formulas.every((f) => (p = prefixOf(f, p)) === f.done?.prefix);
      }
      if (current && c!.refs.size > 0) {
        const k = known(i);
        current = [...c!.refs].every(([name, tag]) => (k.get(name)?.tag ?? null) === tag);
      }
      if (current) {
        // its definitions, made again for the blocks below
        for (const f of b.formulas) {
          if (definesSomething(f.tex)) r.typeset(f.tex, f.display, doc, { prefix: "", counter: 0, labels: new Map() });
        }
      } else {
        if (performance.now() > until) {
          await nextTask();
          if (generation !== this.generation) return false;
          until = performance.now() + SLICE_MS;
        }
        b.context = this.typesetBlock(r, b, doc, defs, prefix, counter, known(i));
      }
      defs += b.definitions;
      prefix = b.context!.prefixAfter;
      counter = b.context!.after;
      b.context!.labels.forEach((label, name) => above.set(name, label));
    }
    return true;
  }

  private typesetBlock(
    r: MathRenderer,
    b: Block,
    doc: Document,
    defs: string,
    prefix: string,
    counter: number,
    known: Map<string, EquationLabel>,
  ): Context {
    const labels = new Map<string, EquationLabel>();
    const refs = new Map<string, string | null>();
    let p = prefix;
    let c = counter;
    // (the definitions made before each formula: those above the block,
    // then the block's own so far)
    let d = defs;
    for (const f of b.formulas) {
      const at = labels.size === 0 ? known : new Map([...known, ...labels]);
      const names = references(f.tex);
      for (const name of names) if (!refs.has(name)) refs.set(name, at.get(name)?.tag ?? null);
      const its = names.map((name) => `${name}\u0000${at.get(name)?.tag ?? ""}`).join("\u0000");
      const defines = definesSomething(f.tex);
      // (the first equation of a section)
      const now = prefixOf(f, p);
      if (now !== p) c = 0;
      p = now;
      const was = f.done;
      // the same TeX (the same span) with the same inputs gives the same
      // drawing: kept (a formula that defines something is typeset again
      // all the same, for the renderer to know its definitions, as a pass
      // does for a block that is current)
      if (!defines && was !== undefined && was.renderer === this.renderers && was.defs === d && was.prefix === p && was.counter === c && was.refs === its) {
        c = was.after;
        was.labels.forEach((l, name) => labels.set(name, l));
        continue;
      }
      const t = r.typeset(f.tex, f.display, doc, { prefix: p, counter: c, labels: at });
      f.done = { renderer: this.renderers, defs: d, prefix: p, counter: c, refs: its, after: t.counter, labels: t.labels };
      c = t.counter;
      t.labels.forEach((l, name) => labels.set(name, l));
      if (defines) d += `\n${f.tex}`;
      this.show(f, t);
    }
    return { defs, prefix, counter, prefixAfter: p, after: c, labels, refs, stale: false };
  }

  private show(f: Formula, t: Typeset): void {
    f.span.classList.remove("math-pending");
    if (t.ok) {
      f.span.replaceChildren(t.node);
      // (the drawing is paths: its TeX is what can be read aloud, as in
      // the editor)
      t.node.setAttribute("aria-hidden", "true");
      f.span.setAttribute("role", "img");
      f.span.setAttribute("aria-label", f.tex.trim());
      // a formula of definitions only draws nothing: no room for it
      f.span.classList.toggle("math-defs", t.node.querySelector("use, rect, text, line") === null);
      f.span.classList.remove("math-error");
      f.span.removeAttribute("title");
    } else {
      f.span.replaceChildren(f.span.ownerDocument.createTextNode(f.source));
      f.span.removeAttribute("role");
      f.span.removeAttribute("aria-label");
      f.span.classList.remove("math-defs");
      f.span.classList.add("math-error");
      f.span.title = `TeX error: ${t.message}`;
    }
    this.shown(f, t.ok);
  }
}

// Drawn in place (DESIGN's section of that name): what the editor draws
// as what it means, in the place of its markup, away from the cursor. The
// rules are `drawnOf` and `drawnIn` in spans.ts; here are the drawings
// themselves, CodeMirror's widgets, and the formulas' renderer.
//
// What guides them: the text is never changed (but by a click on a task's
// box, which is typing); a drawing takes the room of its markup wherever
// it can, so that showing the markup at the cursor moves nothing (a
// bullet, a box and a quote's `>` are as wide as what they stand for in a
// fixed-width font; an image has one height); and a formula being typed
// is drawn beside its source at every key.

import { Facet, type Range, type Text } from "@codemirror/state";
import { Decoration, type EditorView, WidgetType } from "@codemirror/view";

import { definesSomething, type MathRenderer } from "./math";
import { loadMath, mathFont as mathFontNow, onMathFont } from "./mathload";
import { type Drawn, drawnOf, type SpanTable, spansNamed } from "./spans";

/** Where the text's places are in the editor's text, which may be ahead
 * of the text the spans are of (styling.ts). */
export interface Places {
  startOf(pos: number): number;
  endOf(pos: number): number;
}

// ---- formulas

/** A formula typeset, or why not. */
export type Shown = { ok: true; node: Element } | { ok: false; message: string };

/** The editor's renderer of TeX: MathJax (mathjax.ts), loaded when a text
 * first has a formula to draw, apart from the preview's (each walks the
 * document at its own pace) and without equation numbers, which are the
 * whole document's to give. A formula is drawn with the definitions made
 * above it (`defs`), as in the preview. */
class EditorMath {
  private renderer: MathRenderer | null = null;
  private loading = false;
  /** The definitions the renderer holds now, in order; null: unknown. */
  private applied: string[] | null = null;
  private readonly cache = new Map<string, Shown>();
  private readonly waiting = new Set<() => void>();
  /** Goes up when the renderer arrives: what was drawn without it is
   * drawn again. */
  generation = 0;

  /** Calls `ready` when the renderer arrives; returns how to stop. */
  listen(ready: () => void): () => void {
    this.waiting.add(ready);
    return () => this.waiting.delete(ready);
  }

  constructor() {
    // another formulas' font (the person's `math.font`): a renderer of it,
    // and every formula drawn again with it once it has arrived
    onMathFont(() => {
      if (this.renderer === null && !this.loading) return;
      this.renderer = null;
      this.loading = false;
      this.applied = null;
      this.cache.clear();
      this.load();
    });
  }

  private load(): void {
    if (this.loading) return;
    this.loading = true;
    // (a promise that never fails: mathload.ts tries again until the
    // code arrives)
    void loadMath().then(({ m, fontData, font }) => {
      // (the font changed meanwhile: the newer load draws)
      if (font !== mathFontNow()) return;
      const r = new m.MathJaxRenderer(false, fontData);
      let style = document.getElementById("panda-editor-math");
      if (style === null) {
        style = document.createElement("style");
        style.id = "panda-editor-math";
        document.head.append(style);
      }
      style.textContent = r.stylesheet;
      this.renderer = r;
      this.generation++;
      for (const ready of this.waiting) ready();
    });
  }

  /** The formula typeset (a node of its own each time), or null while
   * the renderer loads. */
  typeset(tex: string, display: boolean, defs: readonly string[]): Shown | null {
    const r = this.renderer;
    if (r === null) {
      this.load();
      return null;
    }
    const key = `${display ? "d" : "i"}\u0000${defs.join("\u0001")}\u0000${tex}`;
    let shown = this.cache.get(key);
    if (shown === undefined) {
      const at = { counter: 0, labels: new Map() };
      // the definitions above it: those the renderer has are kept
      const have = this.applied;
      const kept = have !== null && have.length <= defs.length && have.every((d, i) => d === defs[i]);
      if (!kept) r.begin();
      for (const d of defs.slice(kept ? have.length : 0)) r.typeset(d, false, document, at);
      const t = r.typeset(tex, display, document, at);
      // (a formula that failed may have defined half of what it meant to)
      this.applied = !t.ok ? null : definesSomething(tex) ? [...defs, tex] : [...defs];
      // The drawing goes into this page, not into the preview's frame: a
      // link in it (`\href`, `\eqref`) must lead nowhere from here.
      if (t.ok) {
        for (const a of t.node.querySelectorAll("a, [href]")) {
          if (a.localName === "use") continue;
          a.removeAttribute("href");
          a.removeAttributeNS("http://www.w3.org/1999/xlink", "href");
          a.removeAttribute("target");
        }
      }
      shown = t.ok ? { ok: true, node: t.node } : { ok: false, message: t.message };
      if (this.cache.size > 2000) this.cache.clear();
      this.cache.set(key, shown);
    }
    return shown.ok ? { ok: true, node: shown.node.cloneNode(true) as Element } : shown;
  }
}

export const math = new EditorMath();

/** A formula of the text: its TeX as the editor has it, and the
 * definitions made above it. */
export interface Formula {
  from: number;
  to: number;
  display: boolean;
  /** The formula with its delimiters, as typed. */
  source: string;
  /** Its delimiters. */
  open: string;
  close: string;
  tex: string;
  defs: readonly string[];
}

const DELIMITERS = new Set(["$", "$$", "\\(", "\\)", "\\[", "\\]", "\\\\(", "\\\\)", "\\\\[", "\\\\]"]);

/** The text's formulas by where their spans start (in the spans' text),
 * each with the definitions above it. One whose delimiters are not there
 * (the spans are of an older text, for a moment) is left out. */
export function formulasOf(doc: Text, t: SpanTable, names: readonly string[], p: Places): Map<number, Formula> {
  const out = new Map<number, Formula>();
  let defs: string[] = [];
  for (const i of spansNamed(t, names, ["inline-math", "display-math"])) {
    const d = drawnOf(t, names, i);
    if (d === null || d.kind !== "math") continue;
    const from = p.startOf(d.from);
    const to = p.endOf(d.to);
    // (what is typed at an edge of the TeX is in it)
    const a = p.endOf(d.tex[0]);
    const b = p.startOf(d.tex[1]);
    if (!(from < a && a <= b && b < to)) continue;
    const [open, close] = [doc.sliceString(from, a), doc.sliceString(b, to)];
    if (!DELIMITERS.has(open) || !DELIMITERS.has(close)) continue;
    const tex = doc.sliceString(a, b);
    out.set(d.from, { from, to, display: d.display, source: doc.sliceString(from, to), open, close, tex, defs });
    if (definesSomething(tex)) defs = [...defs, tex];
  }
  return out;
}

/** Fills `dom` with a formula being typed: its drawing; or, while its TeX
 * does not stand, the last drawing that did, dimmed, and why. */
function showLive(dom: HTMLElement, f: Formula): void {
  const shown = math.typeset(f.tex, f.display, f.defs);
  const why = dom.querySelector(":scope > .pd-why") ?? dom.appendChild(document.createElement("div"));
  why.className = "pd-why";
  const drawing = dom.querySelector(":scope > .pd-drawing");
  if (shown === null) {
    why.textContent = "";
  } else if (shown.ok) {
    const box = document.createElement("div");
    box.className = "pd-drawing";
    box.append(shown.node);
    // (its source is right above it, being typed)
    box.setAttribute("aria-hidden", "true");
    if (drawing === null) dom.prepend(box);
    else drawing.replaceWith(box);
    why.textContent = "";
  } else {
    drawing?.classList.add("pd-stale");
    why.textContent = f.tex.trim() === "" ? "" : shown.message;
  }
}

/** A formula in the place of its source. One that cannot be typeset is
 * its source, marked, with why. */
class MathWidget extends WidgetType {
  constructor(
    private readonly f: Formula,
    private readonly block: boolean,
    private readonly lines: number,
    private readonly generation: number,
  ) {
    super();
  }

  override eq(other: MathWidget): boolean {
    return (
      other.f.tex === this.f.tex &&
      other.f.display === this.f.display &&
      other.f.source === this.f.source &&
      other.block === this.block &&
      other.generation === this.generation &&
      other.f.defs.length === this.f.defs.length &&
      other.f.defs.every((d, i) => d === this.f.defs[i])
    );
  }

  override toDOM(): HTMLElement {
    const dom = document.createElement(this.block ? "div" : "span");
    dom.className = this.block ? "pd-math pd-math-block" : this.f.display ? "pd-math pd-math-display" : "pd-math";
    const shown = math.typeset(this.f.tex, this.f.display, this.f.defs);
    if (shown !== null && shown.ok) {
      dom.append(shown.node);
      shown.node.setAttribute("aria-hidden", "true");
      // (the drawing is paths: its TeX is what can be read aloud)
      dom.setAttribute("role", "img");
      dom.setAttribute("aria-label", this.f.tex.trim());
    } else {
      dom.textContent = this.f.source;
      dom.classList.add("pd-math-source");
      if (shown !== null) {
        dom.classList.add("pd-math-error");
        dom.title = `TeX error: ${shown.message}`;
      }
    }
    return dom;
  }

  override get estimatedHeight(): number {
    // (as its source's lines, until it is measured)
    return this.block ? Math.max(2, this.lines) * 25 : -1;
  }

  override ignoreEvent(): boolean {
    // a click on it puts the cursor there, which shows its source
    return false;
  }
}

/** A formula being typed, drawn under its source (a display formula on
 * lines of its own). */
class LiveMathWidget extends WidgetType {
  constructor(
    private readonly f: Formula,
    private readonly generation: number,
  ) {
    super();
  }

  override eq(other: LiveMathWidget): boolean {
    return other.f.tex === this.f.tex && other.generation === this.generation && other.f.defs === this.f.defs;
  }

  override toDOM(): HTMLElement {
    const dom = document.createElement("div");
    dom.className = "pd-math pd-math-block pd-math-live";
    showLive(dom, this.f);
    return dom;
  }

  override updateDOM(dom: HTMLElement): boolean {
    // (in the same node: the drawing that stood stays while the TeX
    // does not)
    showLive(dom, this.f);
    return true;
  }

  override ignoreEvent(): boolean {
    return true;
  }
}

/** The drawing of a formula being typed, for a tooltip under it. */
export function liveMath(): { dom: HTMLElement; show(f: Formula | null): void } {
  const dom = document.createElement("div");
  dom.className = "pd-math pd-math-tip";
  return {
    dom,
    show(f) {
      if (f !== null) showLive(dom, f);
    },
  };
}

// ---- lists, rules

class BulletWidget extends WidgetType {
  constructor(private readonly blank: boolean) {
    super();
  }
  override eq(other: BulletWidget): boolean {
    return other.blank === this.blank;
  }
  override toDOM(): HTMLElement {
    const dom = document.createElement("span");
    dom.className = "pd-bullet";
    dom.textContent = this.blank ? "" : "•";
    dom.setAttribute("aria-hidden", "true");
    return dom;
  }
}

/** What a click on a TaskPaper task's box does (outline.ts gives it: the
 * core marks the task done with today's date, or takes that off). */
export const outlineBox = Facet.define<(view: EditorView, at: number) => void, ((view: EditorView, at: number) => void) | null>({
  combine: (values) => values[0] ?? null,
});

/** A task's box: a click on it changes its `[ ]` to `[x]` or back, which
 * is typing (sent and saved as any key is); a TaskPaper task's (`outline`)
 * is marked `@done(today)` or not. */
class TaskWidget extends WidgetType {
  constructor(
    private readonly checked: boolean,
    private readonly outline = false,
  ) {
    super();
  }
  override eq(other: TaskWidget): boolean {
    return other.checked === this.checked && other.outline === this.outline;
  }
  override toDOM(view: EditorView): HTMLElement {
    const dom = document.createElement("span");
    dom.className = this.outline ? "pd-task pd-outline-box" : "pd-task";
    dom.setAttribute("role", "checkbox");
    dom.setAttribute("aria-checked", String(this.checked));
    dom.setAttribute("aria-label", this.checked ? "Done: mark as to do" : "To do: mark as done");
    const toggle = (e: Event) => {
      e.preventDefault();
      const at = view.posAtDOM(dom);
      if (this.outline) {
        view.state.facet(outlineBox)?.(view, at);
        return;
      }
      const box = view.state.doc.sliceString(at, at + 3);
      if (!/^\[[ xX]\]$/.test(box)) return;
      view.dispatch({
        changes: { from: at + 1, to: at + 2, insert: box[1] === " " ? "x" : " " },
        userEvent: "input.task",
      });
    };
    // The press must not move the cursor into the box (its markup would
    // show under the finger), nor, on a phone, give the editor the focus
    // and raise the keyboard: ticking a list is not writing. A touch that
    // is refused makes no click, so its end ticks, unless it moved.
    dom.addEventListener("mousedown", (e) => e.preventDefault());
    dom.addEventListener("click", toggle);
    let pressed: { x: number; y: number } | null = null;
    dom.addEventListener(
      "touchstart",
      (e) => {
        const touch = e.touches[0];
        pressed = e.touches.length === 1 && touch !== undefined ? { x: touch.clientX, y: touch.clientY } : null;
        e.preventDefault();
      },
      { passive: false },
    );
    dom.addEventListener("touchend", (e) => {
      const touch = e.changedTouches[0];
      const still = pressed !== null && touch !== undefined && Math.hypot(touch.clientX - pressed.x, touch.clientY - pressed.y) < 10;
      pressed = null;
      if (still) toggle(e);
      else e.preventDefault();
    });
    return dom;
  }
  override ignoreEvent(): boolean {
    return true;
  }
}

class RuleWidget extends WidgetType {
  override eq(): boolean {
    return true;
  }
  override toDOM(): HTMLElement {
    const dom = document.createElement("span");
    dom.className = "pd-rule";
    dom.setAttribute("aria-hidden", "true");
    return dom;
  }
}

const quote = Decoration.mark({ class: "pd-quote" });

// ---- images

/** The address of the folder the document's images are relative to
 * (`/library/` and the document's folder), given by the editor. */
export const imageBase = Facet.define<string, string>({ combine: (values) => values[0] ?? "" });

/** The height of an image's box, in rem (style.css has the same): one
 * height for every image, known before it loads, so that nothing moves
 * when it does. */
const IMAGE_REM = 12;

/** What a destination, as typed, is the address of: a file of the library
 * (its address on this server), or why it is not loaded. */
export function imageAddress(destination: string, base: string): { src: string } | { why: string } {
  let d = destination.trim();
  if (d.startsWith("<") && d.endsWith(">")) d = d.slice(1, -1);
  if (d === "" || base === "") return { why: "An image without an address" };
  // (the library's root: `base` up to its first `/library/`, which may come
  // after a secret path)
  const at = new URL(base);
  const root = new URL(at.pathname.slice(0, at.pathname.indexOf("/library/") + "/library/".length), at);
  let url: URL;
  try {
    // (a leading `/` is the library's root, as for links)
    url = d.startsWith("/") ? new URL("." + d, root) : new URL(d, base);
  } catch {
    return { why: `Not an address: ${d}` };
  }
  if (/^[a-z][a-z0-9+.-]*:/i.test(d) || d.startsWith("//") || url.origin !== root.origin) {
    return { why: `An image from elsewhere is not loaded here: ${url.host || d}` };
  }
  if (!url.pathname.startsWith(root.pathname)) return { why: `Outside the library: ${d}` };
  return { src: url.pathname + url.search };
}

class ImageWidget extends WidgetType {
  constructor(
    private readonly destination: string,
    private readonly text: string,
    private readonly base: string,
  ) {
    super();
  }
  override eq(other: ImageWidget): boolean {
    return other.destination === this.destination && other.text === this.text && other.base === this.base;
  }
  override toDOM(): HTMLElement {
    const dom = document.createElement("div");
    dom.className = "pd-image";
    const missing = (why: string) => {
      const note = document.createElement("div");
      note.className = "pd-missing";
      note.textContent = why;
      return note;
    };
    const address = imageAddress(this.destination, this.base);
    if ("why" in address) {
      dom.append(missing(address.why));
    } else {
      const img = document.createElement("img");
      img.alt = this.text;
      img.decoding = "async";
      img.draggable = false;
      img.addEventListener("error", () => img.replaceWith(missing(`No such image: ${this.destination}`)), {
        once: true,
      });
      img.src = address.src;
      dom.append(img);
    }
    if (this.text !== "") {
      const caption = document.createElement("div");
      caption.className = "pd-caption";
      caption.textContent = this.text;
      dom.append(caption);
    }
    return dom;
  }
  override get estimatedHeight(): number {
    return IMAGE_REM * parseFloat(getComputedStyle(document.documentElement).fontSize || "16");
  }
  override ignoreEvent(): boolean {
    return false;
  }
}

// ---- where they go

/** What drawing needs of the editor. */
export interface Drawing extends Places {
  doc: Text;
  formulas: Map<number, Formula>;
  /** `imageBase`'s. */
  base: string;
  /** Where the destination of the definition of the label written at
   * `from`..`to` (of the spans) is, if the text has one. */
  definedAt(label: readonly [number, number]): readonly [number, number] | undefined;
}

/** Whether `from`..`to` is all there is on its lines (but for spaces);
 * then the lines' ends. */
export function wholeLines(doc: Text, from: number, to: number): { from: number; to: number; lines: number } | null {
  const a = doc.lineAt(from);
  const b = doc.lineAt(to);
  if (!/^\s*$/.test(doc.sliceString(a.from, from)) || !/^\s*$/.test(doc.sliceString(to, b.to))) return null;
  return { from: a.from, to: b.to, lines: b.number - a.number + 1 };
}

/** The decoration of one drawing within its line (a ViewPlugin's to
 * give); null for what takes whole lines (`drawBlock`) or cannot be
 * drawn as the text is. */
export function drawInline(d: Drawn, x: Drawing): Range<Decoration> | null {
  const from = x.startOf(d.from);
  const to = x.endOf(d.to);
  if (to <= from) return null;
  const line = x.doc.lineAt(from);
  if (to > line.to) return null;
  const text = x.doc.sliceString(from, to);
  switch (d.kind) {
    case "bullet":
      return /^[-*+]$/.test(text) ? Decoration.replace({ widget: new BulletWidget(d.blank) }).range(from, to) : null;
    case "task":
      return /^\[[ xX]\]$/.test(text)
        ? Decoration.replace({ widget: new TaskWidget(text[1] !== " ") }).range(from, to)
        : null;
    case "outline-box":
      return /^-[ \t]?$/.test(text) ? Decoration.replace({ widget: new TaskWidget(d.done, true) }).range(from, to) : null;
    case "rule":
      return Decoration.replace({ widget: new RuleWidget() }).range(from, to);
    case "quote":
      return text === ">" ? quote.range(from, to) : null;
    case "math": {
      const f = x.formulas.get(d.from);
      if (f === undefined || (f.display && wholeLines(x.doc, from, to) !== null)) return null;
      return Decoration.replace({ widget: new MathWidget(f, false, 1, math.generation) }).range(from, to);
    }
    case "image":
      return null;
  }
}

/** The decoration of a drawing that takes whole lines (a display formula
 * on lines of its own, an image alone on its line), which only the
 * editor's state may give: in the place of its lines, unless the cursor
 * is `near` them. */
export function drawBlock(
  d: Drawn,
  x: Drawing,
  near: (from: number, to: number) => boolean,
): { range: Range<Decoration>; to: number } | null {
  if (d.kind !== "math" && d.kind !== "image") return null;
  const from = x.startOf(d.from);
  const to = x.endOf(d.to);
  if (to <= from) return null;
  const lines = wholeLines(x.doc, from, to);
  if (lines === null || near(lines.from, lines.to)) return null;
  if (d.kind === "math") {
    const f = x.formulas.get(d.from);
    if (f === undefined || !f.display) return null;
    const widget = new MathWidget(f, true, lines.lines, math.generation);
    return { range: Decoration.replace({ widget, block: true }).range(lines.from, lines.to), to: lines.to };
  }
  // (`[alt]()` has no destination and refers to nothing)
  if (d.destination === null && d.text !== null) {
    const after = x.endOf(d.text[1]);
    if (x.doc.sliceString(after, after + 2) === "](") return null;
  }
  const at = d.destination ?? x.definedAt(d.label!);
  if (at === undefined) return null;
  const destination = x.doc.sliceString(x.startOf(at[0]), x.endOf(at[1]));
  const text = d.text === null ? "" : x.doc.sliceString(x.endOf(d.text[0]), x.startOf(d.text[1]));
  const widget = new ImageWidget(destination, text, x.base);
  return { range: Decoration.replace({ widget, block: true }).range(lines.from, lines.to), to: lines.to };
}

/** A formula being typed on lines of its own, drawn under them. */
export function drawLive(f: Formula, doc: Text): Range<Decoration> {
  const at = doc.lineAt(f.to).to;
  return Decoration.widget({ widget: new LiveMathWidget(f, math.generation), block: true, side: 1 }).range(at);
}

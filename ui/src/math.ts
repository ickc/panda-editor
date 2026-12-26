// What the preview needs from a renderer of TeX, and what it can tell
// from TeX's text alone. The renderer (MathJax: mathjax.ts) is the only
// module that knows its library, so that another (KaTeX) could be offered
// behind the same interface.
//
// Formulas are not independent: a definition (`\newcommand`) applies to
// the formulas after it, and equation numbers and `\label`s run across the
// document. The preview typesets block by block, so it tells the renderer
// where it is in the document (`Numbering`) and asks it to start a pass
// from the top (`begin`), and keeps what each block defined.

/** An equation's label, as `\eqref` shows it and links to it. */
export interface EquationLabel {
  /** The equation's number or tag, as shown ("3", "A.1"). */
  tag: string;
  /** The id of the element it links to, in the preview's document. */
  id: string;
}

/** Where a formula sits in the document's numbering. */
export interface Numbering {
  /** What comes before an automatic number (`2.`: pandoc-xref's xref.js). */
  prefix: string;
  /** Automatic equation numbers used before it. */
  counter: number;
  /** The labels it may refer to (`\ref`, `\eqref`): those defined
   * elsewhere in the document, as known. */
  labels: ReadonlyMap<string, EquationLabel>;
}

export type Typeset =
  | {
      ok: true;
      /** The typeset formula, made in the preview's document. */
      node: Element;
      /** The automatic numbers used up to the end of this formula. */
      counter: number;
      /** The labels this formula defines. */
      labels: Map<string, EquationLabel>;
    }
  | { ok: false; message: string; counter: number; labels: Map<string, EquationLabel> };

export interface MathRenderer {
  /** The style sheet its output needs in the preview's document. */
  readonly stylesheet: string;
  /** Starts a pass from the top of a document: forgets every definition
   * made by earlier formulas. */
  begin(): void;
  /** Typesets one formula into `doc` (never throws: a formula that fails
   * comes back as `ok: false`). Definitions it makes apply to the
   * formulas typeset after it, until `begin`. */
  typeset(tex: string, display: boolean, doc: Document, at: Numbering): Typeset;
}

// What TeX's text says without a renderer. These are approximations that
// only decide what to typeset again, never what is shown: a definition
// they miss is still made when its formula is typeset.

/** Whether a formula (may) define something later formulas use. */
export function definesSomething(tex: string): boolean {
  return /\\(?:(?:re)?new(?:command|environment)|providecommand|[gex]?def|let|global|Declare[A-Za-z]*|Newextarrow|begingroup[A-Za-z]*|endgroup)(?![A-Za-z])/.test(
    tex,
  );
}

/** The labels a formula refers to (`\ref{x}`, `\eqref{x}`). */
export function references(tex: string): string[] {
  return Array.from(tex.matchAll(/\\(?:eq)?ref\s*\{([^{}]*)\}/g), (m) => m[1]!);
}

/** The TeX inside pandoc's delimiters: `\(...\)` and `\[...\]`. */
export function texOf(text: string, display: boolean): string {
  const [open, close] = display ? ["\\[", "\\]"] : ["\\(", "\\)"];
  return text.startsWith(open) && text.endsWith(close)
    ? text.slice(open.length, text.length - close.length)
    : text;
}

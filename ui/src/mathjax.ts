// The renderer of TeX: MathJax 4 with its TeX input and its SVG output,
// drawn in the font the person's settings name (the font MathJax 3 used by
// default; DESIGN, decision 8), which this module does not carry: each font
// is a file of its own (mathfonts.ts), given to the renderer. It runs here, in the trusted
// page, never in the preview's frame (which runs no script); what it makes
// is imported into the frame's document.
//
// TeX comes from a document, so it is hostile input:
// - `safe` filters what a formula can put in the output: links only to
//   http, https and mailto (and fragments), classes and ids only with
//   MathJax's own `mjx-` prefix, a few styles of bounded size.
// - No package that loads code or other packages (`require`, `autoload`),
//   changes the options (`setoptions`) or writes HTML (`texhtml`). Every
//   package used is bundled; nothing is fetched while typesetting.
// - MathJax's own limits stop runaway macros (`maxMacros`, the buffer).
// - A result that is too large or too deep to be a formula is refused
//   (`MAX_EX`, `MAX_DEPTH`), and images in the output are removed.
// - Errors throw (`formatError`) so that the preview shows the source.
//
// The SVG output needs no font files: the glyphs are paths in the output,
// and its style sheet is put in the frame by the preview.

import { browserAdaptor } from "@mathjax/src/js/adaptors/browserAdaptor.js";
import type { MathDocument } from "@mathjax/src/js/core/MathDocument.js";
import { RegisterHTMLHandler } from "@mathjax/src/js/handlers/html.js";
import { TeX } from "@mathjax/src/js/input/tex.js";
import { mathjax } from "@mathjax/src/js/mathjax.js";
import { SVG } from "@mathjax/src/js/output/svg.js";
import { SafeHandler } from "@mathjax/src/js/ui/safe/SafeHandler.js";

// The TeX packages: each registers itself when imported. Not here, on
// purpose: require, autoload, setoptions, texhtml (above); noerrors and
// noundefined (a formula that fails shows its source instead); action
// (needs scripts in the output); bbm, bboldx, dsfont (fonts loaded on
// demand); colorv2 (color is its successor); configmacros, tagformat
// (configuration only).
import "@mathjax/src/js/input/tex/base/BaseConfiguration.js";
import "@mathjax/src/js/input/tex/ams/AmsConfiguration.js";
import "@mathjax/src/js/input/tex/amscd/AmsCdConfiguration.js";
import "@mathjax/src/js/input/tex/bbox/BboxConfiguration.js";
import "@mathjax/src/js/input/tex/begingroup/BegingroupConfiguration.js";
import "@mathjax/src/js/input/tex/boldsymbol/BoldsymbolConfiguration.js";
import "@mathjax/src/js/input/tex/braket/BraketConfiguration.js";
import "@mathjax/src/js/input/tex/bussproofs/BussproofsConfiguration.js";
import "@mathjax/src/js/input/tex/cancel/CancelConfiguration.js";
import "@mathjax/src/js/input/tex/cases/CasesConfiguration.js";
import "@mathjax/src/js/input/tex/centernot/CenternotConfiguration.js";
import "@mathjax/src/js/input/tex/color/ColorConfiguration.js";
import "@mathjax/src/js/input/tex/colortbl/ColortblConfiguration.js";
import "@mathjax/src/js/input/tex/empheq/EmpheqConfiguration.js";
import "@mathjax/src/js/input/tex/enclose/EncloseConfiguration.js";
import "@mathjax/src/js/input/tex/extpfeil/ExtpfeilConfiguration.js";
import "@mathjax/src/js/input/tex/gensymb/GensymbConfiguration.js";
import "@mathjax/src/js/input/tex/html/HtmlConfiguration.js";
import "@mathjax/src/js/input/tex/mathtools/MathtoolsConfiguration.js";
import "@mathjax/src/js/input/tex/mhchem/MhchemConfiguration.js";
import "@mathjax/src/js/input/tex/newcommand/NewcommandConfiguration.js";
import "@mathjax/src/js/input/tex/physics/PhysicsConfiguration.js";
import "@mathjax/src/js/input/tex/textcomp/TextcompConfiguration.js";
import "@mathjax/src/js/input/tex/textmacros/TextMacrosConfiguration.js";
import "@mathjax/src/js/input/tex/unicode/UnicodeConfiguration.js";
import "@mathjax/src/js/input/tex/units/UnitsConfiguration.js";
import "@mathjax/src/js/input/tex/upgreek/UpgreekConfiguration.js";
import "@mathjax/src/js/input/tex/verb/VerbConfiguration.js";

import { Configuration } from "@mathjax/src/js/input/tex/Configuration.js";
import { ConfigurationType, HandlerType } from "@mathjax/src/js/input/tex/HandlerTypes.js";
import type TexParser from "@mathjax/src/js/input/tex/TexParser.js";
import { CommandMap } from "@mathjax/src/js/input/tex/TokenMap.js";

import type { EquationLabel, MathRenderer, Numbering, Typeset } from "./math";
import type { MathFontData } from "./mathload";
import { formatAngle, formatNumber, formatQuantity, formatUnit } from "./siunitx";

// siunitx's everyday commands (siunitx.ts), which MathJax does not have: a
// package of ours. Each reads its arguments as text and hands TeX back to
// the parser in the command's place, so what a document wrote in them is
// still parsed, limited and filtered as any TeX is.
const SIUNITX = "panda-siunitx";
function expand(parser: TexParser, tex: string): void {
  parser.string = `{${tex}}` + parser.string.slice(parser.i);
  parser.i = 0;
}
function quantity(parser: TexParser, c: unknown): void {
  const name = String(c);
  parser.GetBrackets(name); // options: read and ignored
  const number = parser.GetArgument(name);
  expand(parser, formatQuantity(number, parser.GetArgument(name)));
}
function unit(parser: TexParser, c: unknown): void {
  const name = String(c);
  parser.GetBrackets(name);
  expand(parser, formatUnit(parser.GetArgument(name)).tex);
}
new CommandMap(SIUNITX, {
  SI: quantity,
  qty: quantity,
  si: unit,
  unit,
  num: (parser: TexParser, c: unknown) => {
    const name = String(c);
    parser.GetBrackets(name);
    expand(parser, formatNumber(parser.GetArgument(name)).tex);
  },
  ang: (parser: TexParser, c: unknown) => {
    const name = String(c);
    parser.GetBrackets(name);
    expand(parser, formatAngle(parser.GetArgument(name)));
  },
});
Configuration.create(SIUNITX, {
  [ConfigurationType.HANDLER]: { [HandlerType.MACRO]: [SIUNITX] },
});

const PACKAGES = [
  "base",
  "ams",
  "amscd",
  "bbox",
  "begingroup",
  "boldsymbol",
  "braket",
  "bussproofs",
  "cancel",
  "cases",
  "centernot",
  "color",
  "colortbl",
  "empheq",
  "enclose",
  "extpfeil",
  "gensymb",
  "html",
  "mathtools",
  "mhchem",
  "newcommand",
  "physics",
  "textcomp",
  "textmacros",
  "unicode",
  "units",
  "upgreek",
  "verb",
  SIUNITX,
];

/** The largest formula accepted, in ex (about 8 px each): larger is an
 * attack (`\rule{1e6em}{1em}`) or a mistake, and would stretch the
 * preview for nothing. */
const MAX_EX = 1500;

/** The deepest output accepted, in nested elements. Firefox's layout
 * crashed the tab on 800 nested square roots (thousands of levels); an
 * ordinary formula is a few dozen deep. */
const MAX_DEPTH = 200;

/** The parts of MathJax's TeX input this module reaches: the numbering
 * state that `Numbering` stands for. */
interface Tags {
  allCounter: number;
  allLabels: Record<string, EquationLabel>;
  allIds: Record<string, boolean>;
  labels: Record<string, EquationLabel>;
  formatNumber(n: number): string;
}

/** MathJax's handler of HTML documents, with `safe`: registered once,
 * for every renderer of the page. */
let adaptor: ReturnType<typeof browserAdaptor> | null = null;
function registered(): ReturnType<typeof browserAdaptor> {
  if (adaptor === null) {
    adaptor = browserAdaptor();
    SafeHandler(RegisterHTMLHandler(adaptor));
  }
  return adaptor;
}

/** Every glyph file of the font given to its instance at once, the files
 * themselves imported with the font (mathfont-NAME.ts): MathJax would
 * otherwise load one when a formula first needs it, which Panda does not
 * do (DESIGN, decision 8). */
function wholeFont(font: { CLASS: unknown }): void {
  const files = (font.CLASS as { dynamicFiles: Record<string, { setup: (f: unknown) => void; promise: Promise<void> | null }> }).dynamicFiles;
  for (const file of Object.values(files)) {
    file.setup(font);
    file.promise = Promise.resolve();
  }
}

export class MathJaxRenderer implements MathRenderer {
  readonly stylesheet: string;
  private readonly doc: MathDocument<HTMLElement, Text, Document>;
  private readonly tex: TeX<HTMLElement, Text, Document>;

  /** A renderer with its own definitions and numbering (the preview has
   * one, the editor another: each walks the document at its own pace).
   * Not `numbered`: equations get no numbers, which are the whole
   * document's to give (the editor draws a formula from its own text). */
  constructor(numbered: boolean, fontData: MathFontData) {
    const adaptor = registered();
    this.tex = new TeX({
      packages: PACKAGES,
      tags: numbered ? "ams" : "none",
      // links to equations are fragments of the preview's document
      baseURL: "",
      maxMacros: 1000,
      maxBuffer: 5 * 1024,
      formatError: (_jax: unknown, err: Error) => {
        throw err;
      },
    });
    const svg = new SVG({
      // each formula carries its glyphs: nothing shared between formulas
      // that the preview replaces one block at a time
      fontCache: "local",
      useXlink: false,
      // MathJax 4 breaks long inline formulas with the help of a font of
      // its own, written in the style sheet as a `data:` address, which
      // the preview's policy refuses (fonts from this server only); an
      // inline formula stays whole, as in MathJax 3
      linebreaks: { inline: false },
      // the font (mathfont-NAME.ts), whole
      fontData,
    });
    wholeFont(svg.font);
    this.doc = mathjax.document(document, {
      InputJax: this.tex,
      OutputJax: svg,
      safeOptions: {
        safeProtocols: { http: true, https: true, mailto: true, file: false, javascript: false, data: false },
      },
    });
    this.stylesheet = adaptor
      .textContent(svg.styleSheet(this.doc) as HTMLElement)
      .replace(/@font-face[^{]*\{[^}]*\}/g, "");
  }

  private get tags(): Tags {
    return this.tex.parseOptions.tags as unknown as Tags;
  }

  begin(): void {
    // the begingroup package's own reset: definitions made since are gone
    this.typeset("\\begingroupSandbox", false, document, { prefix: "", counter: 0, labels: new Map() });
  }

  typeset(tex: string, display: boolean, doc: Document, at: Numbering): Typeset {
    const tags = this.tags;
    tags.formatNumber = (n) => `${at.prefix}${n}`;
    tags.allCounter = at.counter;
    tags.allLabels = Object.fromEntries(at.labels);
    tags.allIds = {};
    const fail = (message: string): Typeset => ({
      ok: false,
      message,
      counter: at.counter,
      labels: new Map(),
    });
    let node: HTMLElement;
    try {
      node = this.doc.convert(tex, { display, em: 16, ex: 8 }) as HTMLElement;
    } catch (e) {
      // (MathJax's TeX errors are not `Error`s, but have a message)
      const message = (e as { message?: unknown } | null)?.message;
      return fail(typeof message === "string" ? message : String(e));
    }
    const svg = node.querySelector("svg");
    if (svg !== null && tooLarge(svg)) {
      return fail("the formula is too large to show");
    }
    if (depthOf(node) > MAX_DEPTH) {
      return fail("the formula is nested too deeply to show");
    }
    // `\mmlToken{mglyph}[src=...]` draws an image from an address: the
    // frame's policy would refuse one from elsewhere; none is shown at all
    for (const image of node.querySelectorAll("image")) image.remove();
    return {
      ok: true,
      node: doc.importNode(node, true),
      counter: tags.allCounter,
      labels: new Map(Object.entries(tags.labels)),
    };
  }
}

/** How deeply elements nest under `root` (without recursion: the point
 * is a tree too deep for it). */
function depthOf(root: Element): number {
  let deepest = 0;
  const stack: [Element, number][] = [[root, 1]];
  while (stack.length > 0) {
    const [e, depth] = stack.pop()!;
    deepest = Math.max(deepest, depth);
    for (const child of e.children) stack.push([child, depth + 1]);
  }
  return deepest;
}

/** Whether MathJax's drawing is larger than `MAX_EX` either way. Its
 * `viewBox` is in thousandths of an em (an ex is half an em). */
function tooLarge(svg: SVGElement): boolean {
  // (a full-width display, an equation with a tag, keeps its box aside)
  const box = (svg.getAttribute("viewBox") ?? svg.getAttribute("data-mjx-viewBox") ?? "")
    .trim().split(/[\s,]+/).map(Number);
  if (box.length !== 4 || box.some((n) => !Number.isFinite(n))) return true;
  const [, , width, height] = box as [number, number, number, number];
  return Math.abs(width) / 500 > MAX_EX || Math.abs(height) / 500 > MAX_EX;
}

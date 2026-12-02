// The formulas' code (MathJax, mathjax.ts: the largest part of the page's
// code), fetched once a note has a formula, for the preview and the editor
// both, and the formulas' font (the person's `math.font`: each font a file
// of its own, mathfonts.ts, fetched only when the setting names it; the
// code carries none). A phone
// whose network comes and goes (a VPN waking) can lose such a request: it
// is then tried again, a few times with growing waits, and again whenever
// the browser says it is online, the page is shown again, or the
// connection to the server comes back. Meanwhile the formulas wait (their
// source shows), and the page says so once. WebKit, Chromium and Firefox
// all fetch a module again when the same `import()` is repeated after a
// failure (tried by the tests, 2026-11-25), so no other address is needed.

import type { SvgFontData } from "@mathjax/src/js/output/svg/FontData.js";

import type * as MathJaxModule from "./mathjax";
import { MATH_FONT_MODULES } from "./mathfonts";

export type MathModule = typeof MathJaxModule;

/** A font's class, as MathJax's SVG output takes it. */
export type MathFontData = typeof SvgFontData;

/** The waits between the tries by themselves, in milliseconds. */
const WAITS = [1000, 4000, 15000];

let told: (state: "failed" | "arrived") => void = () => {};

/** Who to tell when the code failed to arrive, and when it arrives after
 * a failure (main.ts: the page's notice). */
export function onMathLoading(f: (state: "failed" | "arrived") => void): void {
  told = f;
}

/** One module fetched once, tried again until it arrives. */
class Loader<T> {
  private module: Promise<T> | null = null;
  private arrived: (m: T) => void = () => {};
  private done = false;
  private trying = false;
  private failures = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(private readonly fetch: () => Promise<T>) {}

  /** A promise that never fails, kept for the page's life. */
  load(): Promise<T> {
    if (this.module === null) {
      this.module = new Promise((resolve) => (this.arrived = resolve));
      this.attempt();
    }
    return this.module;
  }

  retry(): void {
    if (this.module !== null && !this.done && this.failures > 0) this.attempt();
  }

  private attempt(): void {
    if (this.trying || this.done) return;
    this.trying = true;
    clearTimeout(this.timer);
    this.fetch().then(
      (m) => {
        this.trying = false;
        this.done = true;
        this.arrived(m);
        if (this.failures > 0) told("arrived");
      },
      () => {
        this.trying = false;
        this.failures++;
        told("failed");
        const wait = WAITS[this.failures - 1];
        if (wait !== undefined) this.timer = setTimeout(() => this.attempt(), wait);
      },
    );
  }
}

const code = new Loader(() => import("./mathjax"));
/** The fonts, by the setting's name (the core's `user::MATH_FONTS`;
 * mathfonts.ts, made by scripts/math-fonts.mjs). */
const FONTS: Readonly<Record<string, Loader<MathFontData>>> = Object.fromEntries(
  Object.entries(MATH_FONT_MODULES).map(([name, fetch]) => [name, new Loader<MathFontData>(fetch)]),
);

let fontName = "tex";
const fontListeners = new Set<() => void>();

/** The formulas' font the person's settings name ("tex", "fira", ...); a
 * change is told to every renderer's owner (`onMathFont`), which makes its
 * renderer again and draws its formulas again. */
export function setMathFont(name: string): void {
  const known = name in FONTS ? name : "tex";
  if (known === fontName) return;
  fontName = known;
  for (const f of fontListeners) f();
}

export function onMathFont(f: () => void): () => void {
  fontListeners.add(f);
  return () => fontListeners.delete(f);
}

/** The formulas' code and the font in force now: a promise that never
 * fails; it settles once both have arrived, however many tries that took.
 * `font` is the setting's name, for the owner to tell whether it changed
 * meanwhile. */
export function loadMath(): Promise<{ m: MathModule; fontData: MathFontData; font: string }> {
  const font = fontName;
  return Promise.all([code.load(), FONTS[font]!.load()]).then(([m, fontData]) => ({ m, fontData, font }));
}

/** The font in force now. */
export function mathFont(): string {
  return fontName;
}

/** Tries again now, if a try failed (the network may be back). */
export function retryMath(): void {
  code.retry();
  for (const l of Object.values(FONTS)) l.retry();
}

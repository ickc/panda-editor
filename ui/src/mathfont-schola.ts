// The formulas' font `schola` (the person's settings file, `math.font`;
// DESIGN, "The person's settings file"): TeX Gyre Schola Math as MathJax 4
// packages it (`@mathjax/mathjax-schola-font`), in a chunk of its own that
// the page fetches only when the setting names it. The font's glyphs for
// less common characters are in files MathJax would load when a formula
// first needs one; Panda loads nothing on demand (DESIGN, decision 8), so
// every one of them is imported here, with the font, and given to each
// renderer whole (mathjax.ts, `wholeFont`).

import { MathJaxScholaFont } from "@mathjax/mathjax-schola-font/js/svg.js";

// (each registers its glyphs with the font's class when imported)
import "@mathjax/mathjax-schola-font/js/svg/dynamic/accents-b-i.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/accents.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/arrows.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/calligraphic.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/double-struck.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/fraktur.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/latin-b.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/latin-bi.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/latin-i.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/latin.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/monospace.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/PUA.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/sans-serif.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/script.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/shapes.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/stretchy.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/symbols-b-i.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/symbols.js";
import "@mathjax/mathjax-schola-font/js/svg/dynamic/variants.js";

export const fontData = MathJaxScholaFont;

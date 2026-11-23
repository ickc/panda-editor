// siunitx's everyday commands, as TeX that MathJax can typeset: `\SI`,
// `\qty`, `\num`, `\unit`, `\si` and `\ang`. MathJax has no siunitx, and of
// the formulas it could not typeset, most were these (DESIGN, decision 8).
//
// This is a small part of siunitx, written from what the package prints by
// default, not a port of it: numbers (digits grouped in threes, a decimal
// point, `e` exponents, an uncertainty), units from the SI's macros, their
// prefixes and the usual abbreviations, `\per` and powers, and angles.
// Options in square brackets are read and ignored. What it does not know
// is left as it is, for MathJax to typeset or to report: a unit macro of
// the document's own stays a macro.
//
// Everything here is a function from text to text, with no MathJax in it
// (mathjax.ts hands the result back to MathJax's parser, so a document's
// arguments are still parsed, limited and filtered as any TeX is). Only
// erasable TypeScript, so that Node can run the tests on this file as it
// is.

const THIN = "\\,";

/** The SI prefixes (and the binary ones) by siunitx's names. */
const PREFIXES: Record<string, string> = {
  quecto: "q", ronto: "r", yocto: "y", zepto: "z", atto: "a", femto: "f", pico: "p", nano: "n",
  micro: "\\mu ", milli: "m", centi: "c", deci: "d", deca: "da", deka: "da", hecto: "h", kilo: "k",
  mega: "M", giga: "G", tera: "T", peta: "P", exa: "E", zetta: "Z", yotta: "Y", ronna: "R", quetta: "Q",
  kibi: "Ki", mebi: "Mi", gibi: "Gi", tebi: "Ti", pebi: "Pi", exbi: "Ei", zebi: "Zi", yobi: "Yi",
};

/** Units by siunitx's names: the SI's, those accepted with it, and a few
 * common others. A symbol is TeX for inside `\mathrm{...}`. */
const UNITS: Record<string, string> = {
  ampere: "A", candela: "cd", kelvin: "K", kilogram: "kg", gram: "g", metre: "m", meter: "m", mole: "mol",
  second: "s", becquerel: "Bq", coulomb: "C", farad: "F", gray: "Gy", hertz: "Hz", henry: "H", joule: "J",
  lumen: "lm", katal: "kat", lux: "lx", newton: "N", ohm: "\\Omega ", pascal: "Pa", radian: "rad",
  siemens: "S", sievert: "Sv", steradian: "sr", tesla: "T", volt: "V", watt: "W", weber: "Wb",
  astronomicalunit: "au", bel: "B", dalton: "Da", day: "d", decibel: "dB", electronvolt: "eV",
  hectare: "ha", hour: "h", litre: "L", liter: "L", minute: "min", neper: "Np", tonne: "t",
  bar: "bar", barn: "b", bit: "bit", byte: "B", angstrom: "\\mathring{A}", parsec: "pc", lightyear: "ly",
  percent: "\\%", celsius: "{}^{\\circ}C", degreeCelsius: "{}^{\\circ}C",
};

/** Units written against the number, with no space before them. */
const ANGLES: Record<string, string> = {
  degree: "^{\\circ}", arcminute: "^{\\prime}", arcsecond: "^{\\prime\\prime}",
};

/** siunitx's abbreviations (`\GHz`, `\mm`, `\um`...): a prefix letter and
 * a unit's symbol. */
const ABBREVIATIONS: Record<string, string> = (() => {
  const out: Record<string, string> = {};
  const letters: Record<string, string> = {
    f: "f", p: "p", n: "n", u: "\\mu ", m: "m", c: "c", d: "d", k: "k", M: "M", G: "G", T: "T", P: "P",
  };
  const add = (unit: string, symbol: string, prefixes: string) => {
    out[unit] = symbol;
    for (const p of prefixes) out[p + unit] = (letters[p] ?? p) + symbol;
  };
  add("m", "m", "pnumcdk");
  add("g", "g", "pnumk");
  add("s", "s", "fpnum");
  add("Hz", "Hz", "mkMGT");
  add("K", "K", "num");
  add("V", "V", "pnumkM");
  add("A", "A", "pnumk");
  add("W", "W", "numkMG");
  add("J", "J", "umk");
  add("N", "N", "mkM");
  add("Pa", "Pa", "kMG");
  add("F", "F", "fpnum");
  add("eV", "eV", "mkMGTP");
  add("mol", "mol", "fpnumk");
  add("ohm", "\\Omega ", "mkMG");
  add("l", "l", "um");
  add("L", "L", "um");
  out.dB = "dB";
  out.amu = "u";
  return out;
})();

/** Digits in groups of three from the decimal point, when there are more
 * than four of them. */
function grouped(digits: string, fromLeft: boolean): string {
  if (digits.length <= 4) return digits;
  const parts: string[] = [];
  if (fromLeft) {
    for (let i = 0; i < digits.length; i += 3) parts.push(digits.slice(i, i + 3));
  } else {
    for (let i = digits.length; i > 0; i -= 3) parts.unshift(digits.slice(Math.max(0, i - 3), i));
  }
  return parts.join(THIN);
}

/** One number without uncertainty (`-12345.6789`, `1.2e-3`, `e5`), or
 * null if the text is not one. */
function plainNumber(text: string): string | null {
  const m = /^([+-]?)(\d*)(?:[.,](\d*))?(?:[eEdD]([+-]?\d+))?$/.exec(text.replace(/\s+/g, ""));
  if (m === null) return null;
  const sign = m[1] ?? "";
  const whole = m[2] ?? "";
  const fraction = m[3];
  const exponent = m[4];
  if (whole === "" && fraction === undefined && exponent === undefined) return null;
  let out = sign;
  const mantissa = whole !== "" || fraction !== undefined;
  if (mantissa) {
    out += grouped(whole === "" ? "0" : whole, false);
    if (fraction !== undefined && fraction !== "") out += "." + grouped(fraction, true);
  }
  if (exponent !== undefined) {
    const e = String(Number(exponent));
    out += mantissa ? ` \\times 10^{${e}}` : `10^{${e}}`;
  }
  return out;
}

export interface Formatted {
  tex: string;
  /** It is a sum (a value and its uncertainty): a unit after it needs
   * parentheses around it. */
  compound: boolean;
}

/** A number as siunitx's `\num` prints it. `1.2 +- 0.1` and `1.2 \pm 0.1`
 * are a value and its uncertainty; `1.23(4)` is kept in that form; several
 * numbers with `x` between them are a product. What is not a number is
 * given back as it was. */
export function formatNumber(text: string): Formatted {
  const t = text.trim();
  const factors = t.split(/\s*(?:x|\\times)\s*/);
  if (factors.length > 1 && factors.every((f) => f !== "")) {
    const parts = factors.map(formatNumber);
    return {
      tex: parts.map((p) => (p.compound ? `(${p.tex})` : p.tex)).join(" \\times "),
      compound: false,
    };
  }
  const pm = t.split(/\s*(?:\+-|\\pm)\s*/);
  if (pm.length === 2) {
    const value = plainNumber(pm[0] ?? "");
    const error = plainNumber(pm[1] ?? "");
    if (value !== null && error !== null) return { tex: `${value} \\pm ${error}`, compound: true };
    return { tex: t.replace(/\+-/g, "\\pm "), compound: true };
  }
  const digits = /^([^()]*)\((\d+)\)(.*)$/.exec(t.replace(/\s+/g, ""));
  if (digits !== null) {
    const error = digits[2] ?? "";
    const rest = digits[3] ?? "";
    const head = plainNumber(digits[1] ?? "");
    const tail = rest === "" ? "" : plainNumber("1" + rest);
    if (head !== null && tail !== null) return { tex: `${head}(${error})${tail.replace(/^1/, "")}`, compound: false };
  }
  const plain = plainNumber(t);
  return { tex: plain ?? t, compound: false };
}

interface Unit {
  /** What is printed, for inside `\mathrm{...}`, or null for a unit
   * written against the number. */
  symbol: string;
  angle: boolean;
  power: string;
}

/** The balanced group at `text[i] === "{"`: its inside, and where it ends. */
function group(text: string, i: number): [string, number] {
  let depth = 0;
  for (let j = i; j < text.length; j++) {
    const c = text[j];
    if (c === "\\") j++;
    else if (c === "{") depth++;
    else if (c === "}" && --depth === 0) return [text.slice(i + 1, j), j + 1];
  }
  return [text.slice(i + 1), text.length];
}

/** An argument at `i`: a group's inside, or one token. */
function argument(text: string, i: number): [string, number] {
  while (text[i] === " ") i++;
  if (text[i] === "{") return group(text, i);
  if (text[i] === "\\") {
    const m = /^\\([A-Za-z]+|.)/.exec(text.slice(i));
    return m === null ? ["", i] : [m[0], i + m[0].length];
  }
  return [text.slice(i, i + 1), i + 1];
}

/** The units of a unit argument, as TeX: the SI's macros translated,
 * prefixes joined to their unit, `\per` and the powers applied, units set
 * apart by a thin space. Returns the TeX and whether it starts with a unit
 * that is written against the number (a degree sign). */
export function formatUnit(text: string): { tex: string; tight: boolean } {
  const units: Unit[] = [];
  let prefix = "";
  let per = false;
  let nextPower = "";
  let literal = "";
  const push = (symbol: string, angle: boolean) => {
    let power = nextPower;
    nextPower = "";
    if (per) {
      power = power === "" ? "-1" : "-" + power;
      per = false;
    }
    units.push({ symbol: prefix + symbol, angle, power });
    prefix = "";
  };
  const flush = () => {
    if (literal.trim() !== "") push(literal.trim(), false);
    literal = "";
  };
  const raise = (power: string) => {
    const last = units[units.length - 1];
    if (last === undefined) return;
    last.power = last.power.startsWith("-") ? "-" + power : power;
  };
  let i = 0;
  while (i < text.length) {
    const c = text[i];
    if (c === "\\") {
      const m = /^\\([A-Za-z]+)/.exec(text.slice(i));
      if (m === null) {
        literal += text.slice(i, i + 2);
        i += 2;
        continue;
      }
      const name = m[1]!;
      i += m[0].length;
      if (name in PREFIXES) {
        flush();
        prefix = PREFIXES[name]!;
      } else if (name in UNITS) {
        flush();
        push(UNITS[name]!, false);
      } else if (name in ANGLES) {
        flush();
        push(ANGLES[name]!, true);
      } else if (name in ABBREVIATIONS) {
        flush();
        push(ABBREVIATIONS[name]!, false);
      } else if (name === "per") {
        flush();
        per = true;
      } else if (name === "square" || name === "cubic") {
        flush();
        nextPower = name === "square" ? "2" : "3";
      } else if (name === "squared" || name === "cubed") {
        flush();
        raise(name === "squared" ? "2" : "3");
      } else if (name === "tothe" || name === "raiseto") {
        flush();
        const [power, end] = argument(text, i);
        i = end;
        if (name === "tothe") raise(power);
        else nextPower = power;
      } else if (name === "of") {
        flush();
        const [qualifier, end] = argument(text, i);
        i = end;
        const last = units[units.length - 1];
        if (last !== undefined) last.symbol += `_{${qualifier}}`;
      } else {
        // a macro of the document's, or TeX (`\sqrt{\second}`): kept,
        // with its argument's units translated
        let kept = m[0];
        while (text[i] === "{") {
          const [inside, end] = group(text, i);
          kept += `{${formatUnit(inside).tex}}`;
          i = end;
        }
        flush();
        push(kept + " ", false);
      }
    } else if (c === "." || c === "~" || c === " ") {
      // siunitx's products between literal units
      flush();
      i++;
    } else if (c === "/") {
      flush();
      per = true;
      i++;
    } else if (c === "^") {
      flush();
      const [power, end] = argument(text, i + 1);
      i = end;
      raise(power);
    } else if (c === "{") {
      const [inside, end] = group(text, i);
      literal += inside;
      i = end;
    } else {
      literal += c;
      i++;
    }
  }
  flush();
  const tex = units
    .map((u, k) => {
      const power = u.power === "" ? "" : `^{${u.power}}`;
      // (a sign with a power of its own: in a group, or TeX sees two exponents)
      if (u.angle) return power === "" ? `{}${u.symbol}` : `{{}${u.symbol}}${power}`;
      return (k > 0 ? THIN : "") + `\\mathrm{${u.symbol.trim()}}${power}`;
    })
    .join("");
  return { tex, tight: units[0]?.angle === true };
}

/** `\SI{number}{unit}` and `\qty{number}{unit}`. */
export function formatQuantity(number: string, unit: string): string {
  const n = formatNumber(number);
  const u = formatUnit(unit);
  if (u.tex === "") return n.tex;
  const value = n.compound ? `(${n.tex})` : n.tex;
  return value + (u.tight ? "" : THIN) + u.tex;
}

/** `\ang{degrees}` or `\ang{degrees;minutes;seconds}`. */
export function formatAngle(text: string): string {
  const signs = [ANGLES.degree!, ANGLES.arcminute!, ANGLES.arcsecond!];
  const parts = text.split(";");
  if (parts.length > 3) return text;
  return parts
    .map((p, i) => (p.trim() === "" ? "" : `{${formatNumber(p).tex}}${signs[i]}`))
    .join("");
}

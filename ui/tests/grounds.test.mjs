// The two grounds' contrast (WCAG 2's ratio), read from their one place,
// ui/public/grounds.css: text on ground at least 7 (AAA), muted on ground
// and on raised at least 4.5 (AA), seal on ground at least 4.5, and the
// other ground (ground written on text: selected, pressed) at least 7.
// And code's own palette (DESIGN, "Code coloured"): each of its colours at
// least 4.5 on the raised ground code sits on; no two of them, nor one of
// them and the text or the muted colour, told apart by red and green
// alone (they stay apart as a person without red or green cones sees
// them); none near the seal's red.
// And the selection over the pieces of the editor's text that have a
// ground: the raised ground's see-through tint is
// the raised ground over the ground; with the selection under it (the
// page's `--selection`, ui/src/style.css), the text and code's colours
// stay at least 4.5, comments (muted) no lower than muted text selected
// anywhere else, and it differs from the raised ground; highlighted words
// selected (the selection over the other ground) keep the ground written
// on them at least 7.

import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const css = readFileSync(new URL("../public/grounds.css", import.meta.url), "utf8");

/** The tokens of each `[data-ground="NAME"] { ... }` block. */
function grounds() {
  const out = {};
  for (const [, name, body] of css.matchAll(/\[data-ground="(\w+)"\]\s*\{([^}]*)\}/g)) {
    out[name] = Object.fromEntries([...body.matchAll(/--([\w-]+):\s*(#[0-9a-f]{6})\s*;/gi)].map((m) => [m[1], m[2]]));
  }
  return out;
}

function luminance(hex) {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function ratio(a, b) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

const all = grounds();

const CODE = ["code-keyword", "code-literal", "code-name", "code-string", "code-type"];

/** Git's marks in the files' list (DESIGN, "Git in Panda"): VS Code's. */
const GIT = ["git-added", "git-modified", "git-untracked"];
/** Beside the text: VS Code's gutter marks. */
const GUTTER = ["git-gutter-added", "git-gutter-changed"];

test("ink and paper, each with its seven tokens, code's five colours and git's five", () => {
  assert.deepEqual(Object.keys(all).sort(), ["ink", "paper"]);
  for (const g of Object.values(all)) {
    assert.deepEqual(Object.keys(g).sort(), [...CODE, ...GIT, ...GUTTER, "edge", "ground", "line", "muted", "raised", "seal", "text"].sort());
  }
});

test("a field's edge at least 3 on both grounds", () => {
  for (const [name, g] of Object.entries(all)) {
    for (const on of ["ground", "raised"]) assert.ok(ratio(g.edge, g[on]) >= 3, `${name}, edge on ${on}: ${ratio(g.edge, g[on]).toFixed(2)}`);
  }
});

test("git's marks beside the text at least 3 on the ground", () => {
  for (const [name, g] of Object.entries(all)) {
    for (const t of GUTTER) assert.ok(ratio(g[t], g.ground) >= 3, `${name} ${t}: ${ratio(g[t], g.ground).toFixed(2)}`);
  }
});

test("git's marks at least 4.5 on the raised ground of the files", () => {
  for (const [name, g] of Object.entries(all)) {
    for (const t of GIT) assert.ok(ratio(g[t], g.raised) >= 4.5, `${name} ${t}: ${ratio(g[t], g.raised).toFixed(2)}`);
  }
});

/** Linear RGB of a colour. */
function linear(hex) {
  return [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
}

/** How a colour looks without red cones (protan) or green cones
 * (deutan): Machado, Oliveira and Fernandes 2009, severity 1. */
const SIGHT = {
  normal: [
    [1, 0, 0],
    [0, 1, 0],
    [0, 0, 1],
  ],
  protan: [
    [0.152286, 1.052583, -0.204868],
    [0.114503, 0.786281, 0.099216],
    [-0.003882, -0.048116, 1.051998],
  ],
  deutan: [
    [0.367322, 0.860646, -0.227968],
    [0.280085, 0.672501, 0.047413],
    [-0.01182, 0.04294, 0.968881],
  ],
};

/** CIELAB of linear RGB (D65). */
function lab([r, g, b]) {
  const f = (t) => (t > 216 / 24389 ? Math.cbrt(t) : (841 / 108) * t + 4 / 29);
  const x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047);
  const y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
  const z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883);
  return [116 * y - 16, 500 * (x - y), 200 * (y - z)];
}

function seen(hex, sight) {
  const v = linear(hex);
  return lab(SIGHT[sight].map((row) => Math.min(1, Math.max(0, row[0] * v[0] + row[1] * v[1] + row[2] * v[2]))));
}

/** How far apart two colours look (CIE76: about 2 is barely seen; 10 is
 * plain side by side). */
function apart(a, b, sight) {
  const [p, q] = [seen(a, sight), seen(b, sight)];
  return Math.hypot(p[0] - q[0], p[1] - q[1], p[2] - q[2]);
}

/** A colour's hue in CIELCh, in degrees. */
function hue(hex) {
  const [, a, b] = seen(hex, "normal");
  return ((Math.atan2(b, a) * 180) / Math.PI + 360) % 360;
}

for (const [name, t] of Object.entries(all)) {
  test(`${name}: code's colours`, () => {
    for (const c of CODE) {
      const r = ratio(t[c], t.raised);
      assert.ok(r >= 4.5, `${name}: ${c} on raised is ${r.toFixed(2)}, under 4.5`);
      const h = Math.abs(hue(t[c]) - hue(t.seal));
      assert.ok(Math.min(h, 360 - h) >= 30, `${name}: ${c} is within 30 degrees of the seal's hue`);
    }
    const others = [...CODE, "text", "muted"];
    for (const sight of ["normal", "protan", "deutan"]) {
      for (const [i, a] of CODE.entries()) {
        for (const b of others.slice(i + 1)) {
          const d = apart(t[a], t[b], sight);
          assert.ok(d >= 10, `${name}: ${a} and ${b} are ${d.toFixed(1)} apart in ${sight} sight, under 10`);
        }
      }
    }
  });
}

for (const [name, t] of Object.entries(all)) {
  test(`${name}: contrast`, () => {
    const check = (fg, bg, min) =>
      assert.ok(ratio(t[fg], t[bg]) >= min, `${name}: ${fg} on ${bg} is ${ratio(t[fg], t[bg]).toFixed(2)}, under ${min}`);
    check("text", "ground", 7);
    check("text", "raised", 7);
    check("muted", "ground", 4.5);
    check("muted", "raised", 4.5);
    check("seal", "ground", 4.5);
    check("ground", "text", 7);
  });
}

const page = readFileSync(new URL("../src/style.css", import.meta.url), "utf8");

/** `rgb(R G B / A)` as [[r, g, b], a]. */
function rgba(v) {
  const m = /rgb\((\d+) (\d+) (\d+) \/ ([\d.]+)\)/.exec(v);
  assert.ok(m, `not rgb(R G B / A): ${v}`);
  return [[+m[1], +m[2], +m[3]], +m[4]];
}

const hexOf = (rgb) => "#" + rgb.map((c) => Math.round(c).toString(16).padStart(2, "0")).join("");
const rgbOf = (hex) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
/** A see-through colour laid over another (opaque) one. */
const over = (base, [c, a]) => base.map((v, i) => v + (c[i] - v) * a);

const selection = rgba(/--selection:\s*([^;]+);/.exec(page)[1]);
const tints = Object.fromEntries(
  [...css.matchAll(/\[data-ground="(\w+)"\]\s*\{([^}]*)\}/g)].map(([, name, body]) => [name, rgba(/--raised-tint:\s*([^;]+);/.exec(body)[1])]),
);

for (const [name, t] of Object.entries(all)) {
  test(`${name}: the selection over code and raw pieces, and over highlighted words`, () => {
    const ground = rgbOf(t.ground);
    // unselected, the tint over the ground is the raised ground
    const unselected = over(ground, tints[name]);
    assert.equal(hexOf(unselected), t.raised, `${name}: the tint over the ground is ${hexOf(unselected)}`);
    // selected: the selection drawn on the ground, the tint over it
    const selectedGround = hexOf(over(ground, selection));
    const selected = hexOf(over(over(ground, selection), tints[name]));
    assert.notEqual(selected, t.raised);
    for (const c of [...CODE, "text"]) {
      const r = ratio(t[c], selected);
      assert.ok(r >= 4.5, `${name}: ${c} on the selected raised ground is ${r.toFixed(2)}, under 4.5`);
    }
    const muted = ratio(t.muted, selected);
    assert.ok(muted >= ratio(t.muted, selectedGround), `${name}: muted selected in code is ${muted.toFixed(2)}`);
    // highlighted words selected: the selection over the other ground
    const highlight = hexOf(over(rgbOf(t.text), selection));
    assert.notEqual(highlight, t.text);
    assert.ok(ratio(t.ground, highlight) >= 7, `${name}: ground on a selected highlight is ${ratio(t.ground, highlight).toFixed(2)}`);
  });
}

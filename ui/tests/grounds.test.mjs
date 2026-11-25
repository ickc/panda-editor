// The two grounds' contrast (WCAG 2's ratio), read from their one place,
// ui/public/grounds.css: text on ground at least 7 (AAA), muted on ground
// and on raised at least 4.5 (AA), seal on ground at least 4.5, and the
// other ground (ground written on text: selected, pressed) at least 7.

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

test("ink and paper, each with its six tokens", () => {
  assert.deepEqual(Object.keys(all).sort(), ["ink", "paper"]);
  for (const g of Object.values(all)) {
    assert.deepEqual(Object.keys(g).sort(), ["ground", "line", "muted", "raised", "seal", "text"]);
  }
});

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

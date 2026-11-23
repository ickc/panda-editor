// The TeX that siunitx.ts makes of siunitx's commands. Run by Node, which
// reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/siunitx.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { formatAngle, formatNumber, formatQuantity, formatUnit } from "../src/siunitx.ts";

const number = (s) => formatNumber(s).tex;
const unit = (s) => formatUnit(s).tex;

test("numbers", () => {
  assert.equal(number("1234"), "1234");
  assert.equal(number("12345"), "12\\,345");
  assert.equal(number("12345.6789"), "12\\,345.6789");
  assert.equal(number("0.123456"), "0.123\\,456");
  assert.equal(number(".5"), "0.5");
  assert.equal(number("3,14"), "3.14");
  assert.equal(number("-1.5E-10"), "-1.5 \\times 10^{-10}");
  assert.equal(number("1e3"), "1 \\times 10^{3}");
  assert.equal(number("e3"), "10^{3}");
  assert.equal(number("1e+03"), "1 \\times 10^{3}");
});

test("uncertainties and products", () => {
  assert.deepEqual(formatNumber("1.2 +- 0.1"), { tex: "1.2 \\pm 0.1", compound: true });
  assert.deepEqual(formatNumber("1.2 \\pm 0.1"), { tex: "1.2 \\pm 0.1", compound: true });
  assert.equal(number("1.23(4)"), "1.23(4)");
  assert.equal(number("1.23(4)e5"), "1.23(4) \\times 10^{5}");
  assert.equal(number("2 x 3"), "2 \\times 3");
  assert.equal(number("2 \\times 3e2"), "2 \\times 3 \\times 10^{2}");
});

test("what is not a number is left alone", () => {
  assert.equal(number("\\pi"), "\\pi");
  assert.equal(number("n"), "n");
  assert.equal(number(""), "");
  assert.equal(number("\\sim 5"), "\\sim 5");
});

test("units: the SI's macros, prefixes, abbreviations", () => {
  assert.equal(unit("\\kelvin"), "\\mathrm{K}");
  assert.equal(unit("\\micro\\kelvin"), "\\mathrm{\\mu K}");
  assert.equal(unit("\\giga\\hertz"), "\\mathrm{GHz}");
  assert.equal(unit("\\GHz"), "\\mathrm{GHz}");
  assert.equal(unit("\\um"), "\\mathrm{\\mu m}");
  assert.equal(unit("\\gibi\\byte"), "\\mathrm{GiB}");
  assert.equal(unit("\\percent"), "\\mathrm{\\%}");
  assert.equal(unit("\\ohm"), "\\mathrm{\\Omega}");
  assert.equal(unit("\\kelvin\\hertz"), "\\mathrm{K}\\,\\mathrm{Hz}");
});

test("units: per and powers", () => {
  assert.equal(unit("\\metre\\per\\second"), "\\mathrm{m}\\,\\mathrm{s}^{-1}");
  assert.equal(unit("\\metre\\per\\second\\squared"), "\\mathrm{m}\\,\\mathrm{s}^{-2}");
  assert.equal(unit("\\square\\metre"), "\\mathrm{m}^{2}");
  assert.equal(unit("\\per\\cubic\\centi\\metre"), "\\mathrm{cm}^{-3}");
  assert.equal(unit("\\kelvin\\tothe{4}"), "\\mathrm{K}^{4}");
});

test("units: written out, and macros it does not know", () => {
  assert.equal(unit("GHz"), "\\mathrm{GHz}");
  assert.equal(unit("m/s"), "\\mathrm{m}\\,\\mathrm{s}^{-1}");
  assert.equal(unit("K^2"), "\\mathrm{K}^{2}");
  assert.equal(unit("kg.m"), "\\mathrm{kg}\\,\\mathrm{m}");
  assert.equal(unit("\\micro\\kelvin\\sqrt{\\second}"), "\\mathrm{\\mu K}\\,\\mathrm{\\sqrt{\\mathrm{s}}}");
  assert.equal(unit("\\myunit"), "\\mathrm{\\myunit}");
});

test("angles are written against the number", () => {
  assert.deepEqual(formatUnit("\\degree"), { tex: "{}^{\\circ}", tight: true });
  assert.equal(formatQuantity("10", "\\degree"), "10{}^{\\circ}");
  assert.equal(formatQuantity("3.5", "\\arcminute"), "3.5{}^{\\prime}");
  assert.equal(formatAngle("12.5"), "{12.5}^{\\circ}");
  assert.equal(formatAngle("1e3"), "{1 \\times 10^{3}}^{\\circ}");
  assert.equal(formatAngle("1;2;3"), "{1}^{\\circ}{2}^{\\prime}{3}^{\\prime\\prime}");
  assert.equal(formatAngle(";;3"), "{3}^{\\prime\\prime}");
  assert.equal(formatUnit("\\micro\\kelvin\\per\\arcminute").tex, "\\mathrm{\\mu K}{{}^{\\prime}}^{-1}");
  assert.equal(formatUnit("\\arcminute\\squared").tex, "{{}^{\\prime}}^{2}");
});

test("quantities", () => {
  assert.equal(formatQuantity("150", "\\giga\\hertz"), "150\\,\\mathrm{GHz}");
  assert.equal(formatQuantity("1.2 \\pm 0.1", "\\kelvin"), "(1.2 \\pm 0.1)\\,\\mathrm{K}");
  assert.equal(formatQuantity("20", "\\percent"), "20\\,\\mathrm{\\%}");
  assert.equal(formatQuantity("1e-3", ""), "1 \\times 10^{-3}");
  assert.equal(formatQuantity("\\sim 5", "\\kelvin"), "\\sim 5\\,\\mathrm{K}");
});

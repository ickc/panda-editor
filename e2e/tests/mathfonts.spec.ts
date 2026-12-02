// The formulas' fonts (DESIGN, "The person's settings file", the math
// font): each a file of its own that the page fetches only when
// `math.font` names it, and each whole, every range of glyphs MathJax
// would load on demand drawn from the font itself. mathfonts.json (made by
// scripts/math-fonts.mjs from the font packages) gives, for each font, one
// glyph of each of its files: TeX that draws it and the start of its
// outline, which must be in what is drawn. A glyph MathJax does not have
// is drawn as text in a browser's font (`<text>` in the SVG): none may be.
//
// These write the person's settings file, which every page of the one
// server follows, so they run after all the others, one at a time: in
// WebKit for the eleven fonts, and in Chromium and Firefox for two of them
// (playwright.config.ts, the projects `math-fonts*`).

import * as fs from "node:fs";

import { expect, type Page } from "@playwright/test";

import { docName, hrefOf, newContext, preview, test, writeDoc } from "./helpers";

test.describe.configure({ mode: "serial" });

const file = process.env.PANDA_SETTINGS ?? "";

function settings(text: string): void {
  fs.writeFileSync(`${file}.tmp`, text);
  fs.renameSync(`${file}.tmp`, file);
}

test.afterAll(() => {
  fs.rmSync(file, { force: true });
});

interface Glyph {
  range: string;
  char: string | null;
  variant?: string;
  tex?: string;
  d?: string;
}

const glyphs = JSON.parse(fs.readFileSync(new URL("./mathfonts.json", import.meta.url), "utf8")) as Record<string, Glyph[]>;
const FONTS = Object.keys(glyphs).filter((k) => k !== "_");
/** Drawn in the three engines; the others in WebKit only. */
const EVERYWHERE = ["fira", "newcm"];

/** A note of one formula a range (and one ordinary formula first). */
function note(font: string): { text: string; ranges: Glyph[] } {
  const ranges = glyphs[font]!.filter((g) => g.char !== null);
  const text = ["# Math", "", "Ordinary: $x^2 + \\int_0^1 f(t)\\,dt = \\sum_{n} \\frac{a_n}{n!}$.", ""]
    .concat(ranges.map((g) => `${g.range} (${g.char}, ${g.variant}): $${g.tex}$\n`))
    .join("\n");
  return { text, ranges };
}

/** For each formula of the preview: the outlines it draws, and how many
 * characters it draws as text instead. */
const drawn = (page: Page) =>
  preview(page)
    .locator("mjx-container svg")
    .evaluateAll((svgs) =>
      svgs.map((svg) => ({
        paths: [...svg.querySelectorAll("path")].map((p) => p.getAttribute("d") ?? ""),
        text: svg.querySelectorAll("text").length,
      })),
    );

async function check(font: string, page: Page, fetched: string[]): Promise<void> {
  const { text, ranges } = note(font);
  const name = docName(test.info(), `math-font-${font}`);
  writeDoc(name, text);
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("mjx-container svg")).toHaveCount(1 + ranges.length, { timeout: 20_000 });
  await expect(preview(page).locator(".math-error")).toHaveCount(0);
  const formulas = await drawn(page);
  expect(formulas[0]!.text, "the ordinary formula").toBe(0);
  const missing = ranges.filter((g, i) => formulas[i + 1]!.text > 0 || !formulas[i + 1]!.paths.some((d) => d.startsWith(g.d!)));
  expect(missing.map((g) => `${g.range} (${g.char}, ${g.variant})`), `${font}: ranges not drawn from the font`).toEqual([]);
  // nothing but this font's file
  expect(fetched.filter((u) => /\/assets\/mathfont-/.test(u)).map((u) => u.replace(/^.*\/assets\/(mathfont-[a-z0-9]+)-.*$/, "$1"))).toEqual([`mathfont-${font}`]);
}

/** A page of a browser of its own (nothing cached), and what it fetches. */
async function fresh(browser: import("@playwright/test").Browser): Promise<{ page: Page; fetched: string[]; close: () => Promise<void> }> {
  const context = await newContext(browser);
  const page = await context.newPage();
  const fetched: string[] = [];
  page.on("request", (r) => fetched.push(r.url()));
  return { page, fetched, close: () => context.close() };
}

for (const font of FONTS) {
  test(`math.font "${font}": only its file is fetched, and every range drawn from it`, async ({ browser, browserName }) => {
    test.skip(browserName !== "webkit" && !EVERYWHERE.includes(font), "two fonts in Chromium and Firefox; all in WebKit");
    expect(file).not.toBe("");
    settings(JSON.stringify({ math: { font } }));
    const { page, fetched, close } = await fresh(browser);
    await check(font, page, fetched);
    await close();
  });
}

test("a font named while a page is open: drawn again in it, its file fetched then", async ({ browser, browserName }) => {
  test.skip(browserName !== "webkit", "WebKit only");
  settings("{}");
  const { page, fetched, close } = await fresh(browser);
  const name = docName(test.info(), "math-font-switch");
  writeDoc(name, "# Math\n\nA formula $x^2 + \\mathfrak{A}$ here.\n");
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("mjx-container svg")).toHaveCount(1);
  const glyph = () => preview(page).locator("mjx-container svg path").first().getAttribute("d");
  const tex = await glyph();
  settings(JSON.stringify({ math: { font: "fira" } }));
  await expect.poll(glyph).not.toBe(tex);
  const fonts = () => fetched.filter((u) => /\/assets\/mathfont-/.test(u)).map((u) => u.replace(/^.*\/assets\/(mathfont-[a-z0-9]+)-.*$/, "$1"));
  expect(fonts()).toEqual(["mathfont-tex", "mathfont-fira"]);
  settings("{}");
  await expect.poll(glyph).toBe(tex);
  // (the TeX font's file is not fetched again)
  expect(fonts()).toEqual(["mathfont-tex", "mathfont-fira"]);
  await close();
});

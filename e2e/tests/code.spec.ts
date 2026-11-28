// Code coloured (code.ts, codeblocks.ts, codepreview.ts; DESIGN, "Code
// coloured"): a fenced block whose first class names a language is
// coloured in the editor and in the preview alike, by CodeMirror's
// parsers; the language is the core's reading of the info string, so
// ```` ```python ````, the attribute form and Quarto's braces all colour;
// an unknown name and an indented block stay plain; a language changed by
// typing recolours; typing in a block keeps its colours right; hiding
// markup changes nothing of it; a language's code that failed to arrive
// is fetched again, saying nothing. And how long a key in a block of
// 5,000 lines takes to be coloured (recorded, not asserted).

import { expect, type Page } from "@playwright/test";

import { docName, editorText, fromMenu, hrefOf, openDoc, pageTest, preview, summary, test, writeDoc } from "./helpers";

const DOC = [
  "# Code",
  "",
  "```python",
  "def one(): return 'a' + 1",
  "```",
  "",
  "``` {.python .numberLines}",
  "def two(): pass",
  "```",
  "",
  "```{python}",
  "def three(): pass",
  "```",
  "",
  "~~~ {.haskell}",
  'main = putStrLn "four"',
  "~~~",
  "",
  "```nosuchlanguage",
  "def five(): pass",
  "```",
  "",
  "    def six(): pass",
  "",
  "> ```py",
  "> def seven(): pass",
  "> ```",
  "",
].join("\n");

/** The editor's line that holds `text`. */
function line(page: Page, text: string) {
  return page.locator(".cm-content .cm-line", { hasText: text });
}

/** The preview's code block that holds `text`. */
function block(page: Page, text: string) {
  return preview(page).locator("pre", { hasText: text });
}

/** The texts of the coloured tokens of a kind in a place. */
function tokens(where: ReturnType<typeof line>, kind: string): Promise<string[]> {
  return where.locator(`.tok-${kind}`).allTextContents();
}

async function expectColoured(page: Page): Promise<void> {
  for (const [name, keywords] of [
    ["def one", ["def", "return"]],
    ["def two", ["def", "pass"]],
    ["def three", ["def", "pass"]],
    ["def seven", ["def", "pass"]],
  ] as const) {
    await expect.poll(() => tokens(line(page, name), "keyword"), { message: `${name} in the editor` }).toEqual(keywords);
    await expect.poll(() => tokens(block(page, name), "keyword"), { message: `${name} in the preview` }).toEqual(keywords);
  }
  // the rest of a token's kinds, the same on both sides
  for (const where of [line(page, "def one"), block(page, "def one")]) {
    await expect.poll(() => tokens(where, "string")).toEqual(["'a'"]);
    await expect.poll(() => tokens(where, "number")).toEqual(["1"]);
    await expect.poll(() => tokens(where, "definition")).toEqual(["one"]);
  }
  // Haskell, a stream mode: a string
  await expect.poll(() => tokens(line(page, "putStrLn"), "string")).toEqual(['"four"']);
  await expect.poll(() => tokens(block(page, "putStrLn"), "string")).toEqual(['"four"']);
  // a quote's `>` is not code
  await expect(line(page, "def seven").locator("[class*='tok-']", { hasText: ">" })).toHaveCount(0);
  // an unknown name and an indented block: plain
  await expect(line(page, "def five").locator("[class*='tok-']")).toHaveCount(0);
  await expect(line(page, "def six").locator("[class*='tok-']")).toHaveCount(0);
  await expect(block(page, "def five").locator("[class*='tok-']")).toHaveCount(0);
  await expect(block(page, "def six").locator("[class*='tok-']")).toHaveCount(0);
}

/** A token's colour, and the text's around it. */
function colours(where: ReturnType<typeof line>): Promise<{ keyword: string; text: string }> {
  return where.evaluate((e) => ({
    keyword: getComputedStyle(e.querySelector(".tok-keyword")!).color,
    text: getComputedStyle(e).color,
  }));
}

test("code blocks are coloured by their language, in the editor and in the preview", async ({ page }, info) => {
  const name = docName(info, "code");
  writeDoc(name, DOC);
  await openDoc(page, name, DOC);
  await expectColoured(page);
  // a hue of code's own, not the text's
  for (const where of [line(page, "def one"), block(page, "def one")]) {
    const c = await colours(where);
    expect(c.keyword).not.toBe(c.text);
  }
  // the text is as typed (colouring changes no character)
  expect(await editorText(page)).toBe(DOC);
  expect(await block(page, "def one").textContent()).toBe("def one(): return 'a' + 1");
  await page.locator("#editor").screenshot({ path: info.outputPath("code.png") });
});

test("hiding markup changes nothing of the colours", async ({ page }, info) => {
  const name = docName(info, "code-hidden");
  writeDoc(name, DOC);
  await openDoc(page, name, DOC);
  await expectColoured(page);
  await fromMenu(page, "Hide markup");
  await expect(page.locator("body")).toHaveAttribute("data-markup", "hidden");
  await expectColoured(page);
  // the fences stay as typed
  await expect(line(page, "``` {.python .numberLines}")).toHaveCount(1);
  await fromMenu(page, "Hide markup");
  await expect(page.locator("body")).toHaveAttribute("data-markup", "shown");
  await expectColoured(page);
});

test("the language changed by typing colours the block again", async ({ page }, info) => {
  const name = docName(info, "code-retyped");
  const text = "```nosuch\ndef f(): pass\n```\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await expect(page.locator(".cm-line.ps-code-block")).toHaveCount(3);
  await expect(line(page, "def f").locator("[class*='tok-']")).toHaveCount(0);
  // `nosuch` becomes `python`
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Home");
  await page.keyboard.press("End");
  for (let i = 0; i < 6; i++) await page.keyboard.press("Backspace");
  await page.keyboard.type("python");
  await expect.poll(() => tokens(line(page, "def f"), "keyword")).toEqual(["def", "pass"]);
  await expect.poll(() => tokens(block(page, "def f"), "keyword")).toEqual(["def", "pass"]);
  // and to a name no parser knows: plain again
  for (let i = 0; i < 6; i++) await page.keyboard.press("Backspace");
  await page.keyboard.type("nothing");
  await expect(line(page, "def f").locator("[class*='tok-']")).toHaveCount(0);
  await expect(block(page, "def f").locator("[class*='tok-']")).toHaveCount(0);
});

test("typing in a block keeps its colours right", async ({ page }, info) => {
  const name = docName(info, "code-typing");
  const text = "Before.\n\n```python\nx = 1\n```\n\nAfter.\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await expect.poll(() => tokens(line(page, "x = 1"), "number")).toEqual(["1"]);
  // a line typed after `x = 1`
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Home");
  for (let i = 0; i < 3; i++) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type('if y: s = "typed"  # why');
  await expect.poll(() => tokens(line(page, "if y"), "keyword")).toEqual(["if"]);
  await expect.poll(() => tokens(line(page, "if y"), "string")).toEqual(['"typed"']);
  await expect.poll(() => tokens(line(page, "if y"), "comment")).toEqual(["# why"]);
  await expect.poll(() => tokens(block(page, "if y"), "string")).toEqual(['"typed"']);
  // an open string colours what follows it until it is closed, as the
  // parser reads it; the line above keeps its own
  await page.keyboard.press("Home");
  await page.keyboard.type('"');
  await expect.poll(() => tokens(line(page, "x = 1"), "number")).toEqual(["1"]);
  await page.keyboard.press("Backspace");
  await expect.poll(() => tokens(line(page, "if y"), "keyword")).toEqual(["if"]);
  // the paragraphs around are not code
  await expect(line(page, "Before.").locator("[class*='tok-']")).toHaveCount(0);
  await expect(line(page, "After.").locator("[class*='tok-']")).toHaveCount(0);
});

test("a long block in the preview: as tall as plain, and changed in place by typing", async ({ page }, info) => {
  const name = docName(info, "code-runs");
  const body: string[] = [];
  for (let k = 1; k <= 60; k++) body.push(`def g${k}(x):`, `    return "s" * x  # ${k}`);
  const text = ["```python", ...body, "```", "", "```nosuchlanguage", ...body, "```", ""].join("\n");
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  const f = preview(page);
  await expect(f.locator("pre.python .tok-keyword").first()).toHaveText("def");
  const heights = () =>
    page.evaluate(() =>
      Array.from((document.getElementById("preview") as HTMLIFrameElement).contentDocument!.querySelectorAll("pre"), (p) =>
        Math.round(p.getBoundingClientRect().height),
      ),
    );
  const [coloured, plain] = await heights();
  expect(coloured).toBe(plain);
  // typing in it: the same element, its code changed
  await page.evaluate(() => {
    (window as unknown as { pre: Element }).pre = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!.querySelector("pre.python")!;
  });
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Home");
  for (let i = 0; i < 60; i++) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type('y = "typed"');
  await expect.poll(() => tokens(block(page, "def g1(x)").first(), "string")).toContain('"typed"');
  expect(await page.evaluate(() => (window as unknown as { pre: Element }).pre.isConnected)).toBe(true);
  // a string opened colours what follows it, and closed, no longer
  await page.keyboard.press("Home");
  await page.keyboard.type('"""');
  await expect.poll(() => tokens(block(page, "def g1(x)").first(), "keyword").then((k) => k.length)).toBeLessThan(80);
  for (let i = 0; i < 3; i++) await page.keyboard.press("Backspace");
  await expect.poll(() => tokens(block(page, "def g1(x)").first(), "keyword").then((k) => k.length)).toBe(120);
  expect(await page.evaluate(() => (window as unknown as { pre: Element }).pre.isConnected)).toBe(true);
  // one line taller than the plain block: the line typed
  const line = await block(page, "def g1(x)")
    .first()
    .evaluate((p) => parseFloat(getComputedStyle(p).lineHeight));
  const [now] = await heights();
  expect(Math.abs(now! - plain! - line)).toBeLessThanOrEqual(1);
});

test("a block longer than 500,000 characters is plain in the preview, coloured in the editor, and said", async ({ page }, info) => {
  test.setTimeout(60_000);
  const name = docName(info, "code-preview-bound");
  const lines = (n: number) => Array.from({ length: n }, (_, k) => `x${k} = foo(1, "s")  # ${"c".repeat(10)}`).join("\n");
  const short = lines(560);
  const long = lines(17_000);
  expect(long.length).toBeGreaterThan(500_000);
  writeDoc(name, ["```python", long.replace(/^x/gm, "y"), "```", "", "```python", short, "```", ""].join("\n"));
  await page.goto(hrefOf(name));
  const f = preview(page);
  await expect(f.locator("pre.python").nth(1).locator(".tok-string").first()).toHaveText('"s"', { timeout: 20_000 });
  await expect(f.locator("pre.python").first()).toContainText("y0 = foo");
  expect(await f.locator("pre.python").first().locator("span").count()).toBe(0);
  await expect(page.locator("#notice")).toContainText("is not coloured in the preview");
  // the editor colours it
  await expect.poll(() => tokens(line(page, "y0 = foo"), "string")).toEqual(['"s"']);
});

pageTest("a language's code that failed to arrive is fetched again, saying nothing", async ({ page }, info) => {
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  let requests = 0;
  await page.route("**/assets/lang-python-*.js", async (route) => {
    requests++;
    if (requests === 1) await route.abort("internetdisconnected");
    else await route.continue();
  });
  const name = docName(info, "code-network");
  const text = "```python\ndef f(): pass\n```\n";
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(line(page, "def f")).toHaveCount(1);
  await expect.poll(() => tokens(line(page, "def f"), "keyword")).toEqual(["def", "pass"]);
  await expect.poll(() => tokens(block(page, "def f"), "keyword")).toEqual(["def", "pass"]);
  expect(requests).toBe(2);
  // nothing said: it arrived at the first try again
  await expect(page.locator("#notice")).not.toContainText("Code cannot be coloured");
});

test("a key in a block of 5,000 lines, in a long note: its colour", async ({ page }, info) => {
  test.setTimeout(90_000);
  const name = docName(info, "code-long");
  const parts: string[] = [];
  for (let k = 1; k <= 200; k++) parts.push(`## Section ${k}`, "", `Prose of section ${k} with *stress* and \`code\`.`, "");
  parts.push("```python");
  for (let k = 1; k <= 1000; k++) {
    parts.push(`def f${k}(x, y=${k}):`, `    """Return a sum."""`, `    s = "x" + str(x)  # ${k}`, `    return s * y`, "");
  }
  parts.push("```", "", "The end.", "");
  const text = parts.join("\n");
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(page.locator(".cm-line.ps-heading-2").first()).toHaveText("## Section 1");
  // into the block, at its end: a line of its own
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await expect.poll(() => tokens(line(page, "def f1000(x"), "keyword")).toEqual(["def"]);
  for (let i = 0; i < 5; i++) await page.keyboard.press("ArrowUp");
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.evaluate(() => {
    const w = window as unknown as { coloured: { key: number; times: number[]; want: string } };
    w.coloured = { key: 0, times: [], want: "" };
    document.addEventListener("keydown", (e) => (w.coloured.key = e.timeStamp), true);
    // the longest the page went without drawing a frame while typing
    // (the preview colours the block again too)
    const f = window as unknown as { frames: { last: number; gaps: number[] } };
    f.frames = { last: performance.now(), gaps: [] };
    const tick = (t: number) => {
      f.frames.gaps.push(t - f.frames.last);
      f.frames.last = t;
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
    new MutationObserver(() => {
      const s = w.coloured;
      if (s.want === "") return;
      const found = Array.from(document.querySelectorAll(".cm-content .tok-string")).some((e) => e.textContent === s.want);
      if (found) {
        s.times.push(performance.now() - s.key);
        s.want = "";
      }
    }).observe(document.querySelector(".cm-content")!, { childList: true, subtree: true, attributes: true, characterData: true });
  });
  for (let i = 0; i < 8; i++) {
    const want = `"k${i}"`;
    await page.keyboard.type(`z = "k${i}`);
    await page.evaluate((want) => {
      (window as unknown as { coloured: { want: string } }).coloured.want = want;
    }, want);
    await page.keyboard.type('"');
    await expect.poll(() => page.evaluate(() => (window as unknown as { coloured: { want: string } }).coloured.want)).toBe("");
    await page.keyboard.press("Enter");
  }
  const times = await page.evaluate(() => (window as unknown as { coloured: { times: number[] } }).coloured.times);
  info.annotations.push({ type: "a key's colour in a block of 5,000 lines (a 150 KB note), ms", description: summary(times) });
  const gaps = await page.evaluate(() => (window as unknown as { frames: { gaps: number[] } }).frames.gaps.slice(1));
  const sorted = [...gaps].sort((a, b) => a - b);
  info.annotations.push({
    type: "frames while typing in it, ms between them",
    description: JSON.stringify({ median: Math.round(sorted[Math.floor(sorted.length / 2)]!), p99: Math.round(sorted[Math.floor(sorted.length * 0.99)]!), max: Math.round(sorted.at(-1)!) }),
  });
});

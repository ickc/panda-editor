// The contents (DESIGN, "The sides by purpose"; contents.ts, spans.ts's
// `headingsIn`): a panel of the right sidebar with the open document's
// headings, nested by level, made from the editor's spans. A note's (their
// words as shown with markup hidden; the cursor's section marked and
// following it and typing; a click and Enter moving the editor's cursor,
// the preview following; the arrows), a notebook's Markdown cells', a
// TaskPaper outline's projects; a file of text has none to offer. In the
// three engines on a wide window (small.spec.ts has the phone's drawer).
//
// CONTENTS_MEASURE=1 runs the measurement by hand: a key's time in a note
// of 2,000 headings with the sidebar closed and open on Contents
// (recorded, not asserted).

import { expect, type Page } from "@playwright/test";

import { docName, editorCursor, editorDoc, editorText, fromMenu, hrefOf, menuItem, preview, summary, test, writeDoc } from "./helpers";

const WIDE = { width: 1280, height: 800 };

async function open(page: Page, name: string, text: string): Promise<void> {
  writeDoc(name, text);
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(name));
  await expect.poll(() => editorDoc(page)).toBe(text);
}

const entries = (page: Page) => page.locator("#contents-pane [role=treeitem]");
/** The entry whose words are `words` (or begin so, with `…`). */
const entry = (page: Page, words: string) => {
  const open = words.endsWith("…");
  const w = (open ? words.slice(0, -1) : words).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return page.locator("#contents-pane [role=treeitem]", { hasText: new RegExp(`^${w}${open ? "" : "$"}`) });
};
const marked = (page: Page) => page.locator("#contents-pane [role=treeitem][aria-current]");

const filler = (n: number) => Array.from({ length: n }, (_, i) => `A line of text, number ${i}.`).join("\n\n");

const NOTE = `# Alpha

Some *intro*.

## Beta **bold** {#b}

${filler(40)}

### Gamma

The third.

Setext
------

${filler(40)}

# Omega

The end.
`;

test("a note's contents: nested, marked where the cursor is, a click and Enter go there", async ({ page }, info) => {
  await open(page, docName(info, "contents-note"), NOTE);
  // a new device: the sidebar closed, its button named after Contents
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  await expect(page.locator("#right-toggle")).toHaveAccessibleName("Contents");
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Home");
  await page.locator("#right-toggle").click();
  await expect(page.locator("#contents-pane")).toBeVisible();
  await expect(page.locator('#right-head [data-panel="contents"]')).toHaveAttribute("aria-pressed", "true");
  // the four regions, left to right
  const xs = [];
  for (const id of ["#sidebar", "#editor", "#preview-pane", "#right-sidebar"]) xs.push((await page.locator(id).boundingBox())!.x);
  expect([...xs].sort((a, b) => a - b)).toEqual(xs);
  // the headings, their words as shown with markup hidden, nested
  await expect(entries(page)).toHaveText(["Alpha", "Beta bold", "Gamma", "Setext", "Omega"]);
  expect(await entries(page).evaluateAll((es) => es.map((e) => e.getAttribute("aria-level")))).toEqual(["1", "2", "3", "2", "1"]);
  // the focus stayed in the text (the button chosen with the pointer)
  expect((await editorCursor(page)).focused).toBe(true);
  await expect(marked(page)).toHaveText("Alpha");
  // the cursor moved by keys: the mark follows
  for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowDown");
  await expect(marked(page)).toHaveText("Beta bold");
  // a click on an entry: the editor's cursor at its heading, in view, the
  // preview following; the entry takes the focus (a place one works in)
  await entry(page, "Setext").click();
  await expect.poll(async () => (await editorCursor(page)).line).toBe("Setext");
  expect((await editorCursor(page)).inView).toBe(true);
  await expect(marked(page)).toHaveText("Setext");
  await expect(entry(page, "Setext")).toBeFocused();
  const inFrame = (words: string) =>
    preview(page)
      .locator("h1, h2, h3", { hasText: words })
      .evaluate((h) => {
        const r = h.getBoundingClientRect();
        return r.top >= -1 && r.bottom <= h.ownerDocument.defaultView!.innerHeight + 1;
      });
  await expect.poll(() => inFrame("Setext")).toBe(true);
  // the arrows move in it as in the files' tree; Left to the heading it is
  // under; Enter goes there with the focus in the text
  await page.keyboard.press("ArrowUp");
  await expect(entry(page, "Gamma")).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(entry(page, "Beta bold")).toBeFocused();
  await page.keyboard.press("End");
  await expect(entry(page, "Omega")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await editorCursor(page)).line).toBe("# Omega");
  expect((await editorCursor(page)).focused).toBe(true);
  await expect(marked(page)).toHaveText("Omega");
  await expect.poll(() => inFrame("Omega")).toBe(true);
  // navigation only: the text is as it was
  expect(await editorDoc(page)).toBe(NOTE);
  // a heading typed: a new entry, marked
  await page.keyboard.press("Control+End");
  await page.keyboard.type("\n## Added *here*");
  await expect(entries(page)).toHaveText(["Alpha", "Beta bold", "Gamma", "Setext", "Omega", "Added here"]);
  await expect(marked(page)).toHaveText("Added here");
  // Escape in the list gives the focus back to the text
  await entry(page, "Gamma").click();
  await page.keyboard.press("Escape");
  expect((await editorCursor(page)).focused).toBe(true);
  // with the preview hidden, the contents still work (they are the
  // editor's spans, not the preview's)
  await page.locator("#preview-toggle").click();
  await expect(page.locator("#preview-pane")).toBeHidden();
  await entry(page, "Alpha").click();
  await expect.poll(async () => (await editorCursor(page)).line).toBe("# Alpha");
  await page.locator("#preview-toggle").click();
  await expect(page.locator("#preview-pane")).toBeVisible();
});

test("the contents fold: the arrow moves nothing, collapse all and expand all, the keys", async ({ page }, info) => {
  const text = `# One\n\n## One.a\n\n### One.a.i\n\n## One.b\n\n# Two\n\n## Two.a\n\n${filler(30)}\n\n# Three\n`;
  await open(page, docName(info, "contents-fold"), text);
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Home");
  await page.locator("#right-toggle").click();
  await expect(entries(page)).toHaveText(["One", "One.a", "One.a.i", "One.b", "Two", "Two.a", "Three"]);
  // expanded at first; an arrow only where headings are under
  expect(await entries(page).evaluateAll((es) => es.map((e) => e.getAttribute("aria-expanded")))).toEqual([
    "true",
    "true",
    null,
    null,
    "true",
    null,
    null,
  ]);
  const before = await editorCursor(page);
  // the arrow folds and moves nothing: not the cursor, not the editor
  await entry(page, "Two").locator(".arrow").click();
  await expect(entry(page, "Two")).toHaveAttribute("aria-expanded", "false");
  await expect(entry(page, "Two.a")).toBeHidden();
  expect((await editorCursor(page)).line).toBe(before.line);
  await entry(page, "Two").locator(".arrow").click();
  await expect(entry(page, "Two.a")).toBeVisible();
  expect((await editorCursor(page)).line).toBe(before.line);
  // the words beside it jump
  await entry(page, "Two").locator(".words").click();
  await expect.poll(async () => (await editorCursor(page)).line).toBe("# Two");
  // collapse all, its words saying so; then expand all
  const all = page.locator("#right-head .fold-all");
  await expect(all).toHaveAccessibleName("Collapse all");
  await all.click();
  await expect(entries(page).locator("visible=true")).toHaveText(["One", "Two", "Three"]);
  await expect(all).toHaveAccessibleName("Expand all");
  // the cursor's section folded away: the nearest entry shown is marked
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Home");
  for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowDown");
  await expect(marked(page)).toHaveText("One");
  await all.click();
  await expect(entries(page)).toHaveText(["One", "One.a", "One.a.i", "One.b", "Two", "Two.a", "Three"]);
  await expect(entries(page).locator("visible=true")).toHaveCount(7);
  await expect(marked(page)).toHaveText("One.a.i");
  // the keys: Left folds, Left again to the one it is under; Right
  // unfolds, Right again to the first under it
  await entry(page, "One.a").click();
  await page.keyboard.press("ArrowLeft");
  await expect(entry(page, "One.a")).toHaveAttribute("aria-expanded", "false");
  await expect(entry(page, "One.a.i")).toBeHidden();
  await page.keyboard.press("ArrowDown");
  await expect(entry(page, "One.b")).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("ArrowRight");
  await expect(entry(page, "One.a.i")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(entry(page, "One.a.i")).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await expect(entry(page, "One.a")).toBeFocused();
  // what is folded is kept through an edit; a new heading starts unfolded
  await page.keyboard.press("ArrowLeft");
  await expect(entry(page, "One.a")).toHaveAttribute("aria-expanded", "false");
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("\n## Three.a\n\n### Three.a.i\n");
  await expect(entries(page)).toHaveText(["One", "One.a", "One.a.i", "One.b", "Two", "Two.a", "Three", "Three.a", "Three.a.i"]);
  await expect(entry(page, "One.a")).toHaveAttribute("aria-expanded", "false");
  await expect(entry(page, "Three")).toHaveAttribute("aria-expanded", "true");
  await expect(entry(page, "Three.a.i")).toBeVisible();
  // navigation only
  await expect.poll(() => editorDoc(page)).toBe(`${text}\n## Three.a\n\n### Three.a.i\n`);
});

test("the contents' folds are kept across a reload and a rename; a heading renamed forgets its own", async ({ page }, info) => {
  const dir = `t/${info.project.name}-contents-kept`;
  const text = "# One\n\n## Notes\n\n### x\n\n# Two\n\n## Notes\n\n### y\n";
  await open(page, `${dir}/a.md`, text);
  await fromMenu(page, "Contents");
  const words = ["One", "Notes", "x", "Two", "Notes", "y"];
  await expect(entries(page)).toHaveText(words);
  const nth = (i: number) => entries(page).nth(i);
  const expanded = async (one: string, two: string) => {
    await expect(nth(1)).toHaveAttribute("aria-expanded", one);
    await expect(nth(4)).toHaveAttribute("aria-expanded", two);
  };
  // two alike, under different headings: each its own
  await nth(4).locator(".arrow").click();
  await expanded("true", "false");
  await page.reload();
  await expect(entries(page)).toHaveText(words);
  await expanded("true", "false");
  // renamed in Panda: the note's folds go with it
  const row = page.locator(`#tree [role="treeitem"][data-path="${dir}/a.md"]`);
  await row.focus();
  await page.keyboard.press("F2");
  await page.keyboard.type("b");
  await page.keyboard.press("Enter");
  await expect(page.locator("#file")).toHaveText(`${dir}/b.md`);
  await page.reload();
  await expect(entries(page)).toHaveText(words);
  await expanded("true", "false");
  // a heading above it renamed: its fold is forgotten, and stays so when
  // the words come back
  await nth(1).locator(".arrow").click();
  await writeHeading(page, "# Two", "# Three");
  await expect(nth(3)).toHaveText("Three");
  await expanded("false", "true");
  await writeHeading(page, "# Three", "# Two");
  await expect(nth(3)).toHaveText("Two");
  await expanded("false", "true");
});

/** Retypes the line `from` as `to`, in the editor. */
async function writeHeading(page: Page, from: string, to: string): Promise<void> {
  await page.locator(".cm-line", { hasText: new RegExp(`^${from}$`) }).click();
  await page.keyboard.press("End");
  for (let i = 0; i < from.length; i++) await page.keyboard.press("Backspace");
  await page.keyboard.type(to);
}

test("a formula in a heading is drawn in its entry, as tall as the others; the name stays the words", async ({ page }, info) => {
  const text = "# Plain\n\n## Euler’s $e^{i\\pi} + 1 = 0$\n\n## A fraction $\\frac{a}{b}$ here\n\n## Costs $5, not \\$10\n\n## Broken $\\frac{1}$\n";
  await open(page, docName(info, "contents-math"), text);
  await fromMenu(page, "Contents");
  await expect(entries(page)).toHaveCount(5);
  const euler = entries(page).nth(1);
  await expect(euler.locator(".words mjx-container")).toHaveCount(1);
  await expect(euler).toHaveAccessibleName("Euler’s $e^{i\\pi} + 1 = 0$");
  await expect(entries(page).nth(2).locator(".words mjx-container")).toHaveCount(1);
  // no formula: text alone; one that fails: its source
  await expect(entries(page).nth(3).locator("mjx-container")).toHaveCount(0);
  await expect(entries(page).nth(4).locator("mjx-container")).toHaveCount(0);
  await expect(entries(page).nth(4)).toContainText("\\frac{1}");
  const heights = await entries(page).evaluateAll((es) => es.map((e) => Math.round(e.getBoundingClientRect().height)));
  expect(new Set(heights).size).toBe(1);
  // a heading added above: the drawing is moved, not made again
  await euler.locator("mjx-container").evaluate((m) => ((m as unknown as { mark: number }).mark = 1));
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Home");
  await page.keyboard.type("# First\n\n");
  await expect(entries(page)).toHaveCount(6);
  await expect(entries(page).nth(2).locator("mjx-container")).toHaveCount(1);
  expect(await entries(page).nth(2).locator("mjx-container").evaluate((m) => (m as unknown as { mark?: number }).mark)).toBe(1);
});

test("an entry's words are the reader's: emphasis, a link, code, an image, a note, a formula; one line", async ({ page }, info) => {
  const long = "A very long heading ".repeat(12).trim();
  const text = [
    "# *Emphasis* and **strong**",
    "## A [link](https://example.org/secret) here",
    "## Some `code()` in it",
    "## ![An image](i.png) seen",
    "## A note[^1] after",
    "## Euler's $e^{i\\pi} + 1 = 0$",
    `## ${long}`,
    "",
    "[^1]: The note's text.",
    "",
  ].join("\n\n");
  await open(page, docName(info, "contents-words"), text);
  await fromMenu(page, "Contents");
  await expect(entries(page)).toHaveText([
    "Emphasis and strong",
    "A link here",
    "Some code() in it",
    "An image seen",
    "A note after",
    /^Euler\u2019s /,
    long,
  ]);
  await expect(entries(page).nth(5)).toHaveAccessibleName("Euler\u2019s $e^{i\\pi} + 1 = 0$");
  // one line, cut with an ellipsis; the whole words its tooltip
  const last = entry(page, "A very long…");
  await expect(last).toHaveAttribute("title", long);
  const box = await last.locator(".words").evaluate((w) => ({ cut: w.scrollWidth > w.clientWidth, style: getComputedStyle(w).textOverflow }));
  expect(box).toEqual({ cut: true, style: "ellipsis" });
  expect(await last.evaluate((e) => e.getBoundingClientRect().height)).toBeLessThan(40);
});

test("a note with no heading says so in one line", async ({ page }, info) => {
  await open(page, docName(info, "contents-none"), "Just a paragraph.\n");
  await fromMenu(page, "Contents");
  await expect(page.locator("#contents-pane .summary")).toHaveText("No headings in this note.");
  await expect(entries(page)).toHaveCount(0);
  // chosen again from the menu: closed
  await fromMenu(page, "Contents");
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
});

test("a notebook's Markdown cells' headings, not its code's comments", async ({ page }, info) => {
  const cell = (type: string, id: string, source: string[]) =>
    type === "code"
      ? { cell_type: type, execution_count: null, id, metadata: {}, outputs: [], source }
      : { cell_type: type, id, metadata: {}, source };
  const nb = {
    cells: [
      cell("markdown", "a", ["# Analysis\n", "\n", "Words."]),
      cell("code", "b", ["# not a heading\n", "x = 1"]),
      cell("markdown", "c", ["## Data"]),
    ],
    metadata: {},
    nbformat: 4,
    nbformat_minor: 5,
  };
  const name = docName(info, "contents-nb").replace(/\.md$/, ".ipynb");
  writeDoc(name, JSON.stringify(nb, null, 1) + "\n");
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(name));
  await expect(page.locator(".cm-content")).toContainText("x = 1");
  await fromMenu(page, "Contents");
  await expect(entries(page)).toHaveText(["Analysis", "Data"]);
  await entry(page, "Data").click();
  await expect.poll(async () => (await editorCursor(page)).line).toBe("## Data");
});

test("a TaskPaper outline's projects, nested by their tabs", async ({ page }, info) => {
  const name = docName(info, "contents-tp").replace(/\.md$/, ".taskpaper");
  const text = "Home: @weekend\n\t- milk\n\tShop:\n\t\t- bread\nWork:\n\t- report\n";
  await open(page, name, text);
  await fromMenu(page, "Contents");
  await expect(entries(page)).toHaveText(["Home", "Shop", "Work"]);
  expect(await entries(page).evaluateAll((es) => es.map((e) => e.getAttribute("aria-level")))).toEqual(["1", "2", "1"]);
  await entry(page, "Work").click();
  await expect.poll(async () => (await editorCursor(page)).line).toBe("Work:");
  expect(await editorText(page)).toBe(text);
});

test("a file of text offers no contents; the sidebar showing them closes, History stays", async ({ page }, info) => {
  const dir = `t/${info.project.name}-contents-text`;
  await open(page, `${dir}/note.md`, "# Note\n");
  await page.locator("#right-toggle").click();
  await expect(page.locator("#contents-pane")).toBeVisible();
  writeDoc(`${dir}/tool.py`, "# a comment\nx = 1\n");
  await page.goto(hrefOf(`${dir}/tool.py`));
  await expect(page.locator(".cm-content")).toContainText("x = 1");
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  // no Contents anywhere: its switch, Panda's menu; no preview either
  await expect(page.locator("#preview-toggle")).toBeHidden();
  await page.locator("#right-toggle").click();
  await expect(page.locator("#history-pane")).toBeVisible();
  await expect(page.locator('#right-head [data-panel="contents"]')).toBeHidden();
  await page.locator("#mark").click();
  await expect(menuItem(page, "History")).toBeVisible();
  await expect(menuItem(page, "Contents")).toHaveCount(0);
  await expect(menuItem(page, "Show preview")).toHaveCount(0);
  await expect(menuItem(page, "Hide preview")).toHaveCount(0);
  await page.keyboard.press("Escape");
  // the note again: the sidebar as the page remembers it (on Contents)
  await page.goto(hrefOf(`${dir}/note.md`));
  await expect(page.locator(".cm-content")).toContainText("Note");
  await expect(page.locator("body")).toHaveAttribute("data-right", "contents");
  await expect(entries(page)).toHaveText(["Note"]);
});

test("by hand: a key's time in a note of 2,000 headings, the sidebar closed and on Contents", async ({ page }, info) => {
  test.skip(!process.env["CONTENTS_MEASURE"], "a measurement, run by hand: CONTENTS_MEASURE=1 scripts/e2e tests/contents.spec.ts");
  test.setTimeout(300_000);
  const parts: string[] = [];
  for (let i = 0; i < 2000; i++) parts.push(`${"#".repeat((i % 3) + 1)} Heading *number* ${i}\n\nA paragraph under heading ${i}, with a [link](x.md).\n`);
  const text = parts.join("\n");
  const name = docName(info, "contents-measure");
  writeDoc(name, text);
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(name));
  await expect(page.locator(".cm-content")).toContainText("Heading");
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved/);
  // the cursor in the middle of the note, at a paragraph's end
  await page.evaluate(() => {
    type View = { state: { doc: { line: (n: number) => { to: number } } }; dispatch: (t: object) => void; focus: () => void };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const view = content.cmTile!.root!.view!;
    const at = view.state.doc.line(3001).to;
    view.dispatch({ selection: { anchor: at }, scrollIntoView: true });
    view.focus();
  });
  // a frame clock: each key's time to its next frame, and the longest
  // frame in the 400 ms after it (the core's spans arriving, the list
  // made again)
  await page.evaluate(() => {
    const w = window as unknown as { clock: { frames: number[]; keys: number[] } };
    w.clock = { frames: [], keys: [] };
    document.addEventListener("keydown", (e) => w.clock.keys.push(e.timeStamp), true);
    const tick = (t: number) => {
      w.clock.frames.push(t);
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  const measure = async (label: string) => {
    await page.evaluate(() => {
      const w = window as unknown as { clock: { frames: number[]; keys: number[] } };
      w.clock.frames = [];
      w.clock.keys = [];
    });
    for (const c of "typing a few words here") {
      await page.keyboard.type(c);
      await page.waitForTimeout(400);
    }
    const { toFrame, longest } = await page.evaluate(() => {
      const { frames, keys } = (window as unknown as { clock: { frames: number[]; keys: number[] } }).clock;
      const toFrame = keys.map((k) => (frames.find((f) => f > k) ?? k) - k);
      const longest = keys.map((k) => {
        let worst = 0;
        for (let i = 1; i < frames.length; i++) if (frames[i]! > k && frames[i]! < k + 400) worst = Math.max(worst, frames[i]! - frames[i - 1]!);
        return worst;
      });
      return { toFrame, longest };
    });
    info.annotations.push({ type: `${label}: key to its frame (ms)`, description: summary(toFrame) });
    info.annotations.push({ type: `${label}: longest frame after a key (ms)`, description: summary(longest) });
  };
  await measure("sidebar closed");
  // opened on Contents: the time to make the 2,000 entries
  const made = await page.evaluate(() => {
    const t = performance.now();
    document.getElementById("right-toggle")!.click();
    return performance.now() - t;
  });
  await expect(entries(page)).toHaveCount(2000);
  info.annotations.push({ type: "Contents opened: 2,000 entries made (ms)", description: String(Math.round(made)) });
  await page.locator(".cm-content").focus();
  await measure("sidebar on Contents");
  console.log(info.project.name, JSON.stringify(info.annotations));
});

// Kinds and views (DESIGN, "Kinds and views"; editor.ts's `showAsText`,
// textmode.ts): a note or an outline shown as text, the view files of code
// have (line numbers, one fixed-width font, nothing styled, hidden or drawn
// in place), and as a document again; the same file and the same editor,
// so that typing not yet sent survives the switch; its preview, its keys
// and its contents kept; kept for the tab and across a reload, not once
// the tab is closed. And whitespace shown in the text view: a space a dot
// (but a single one between two words), a tab an arrow, a non-breaking
// space a ring, every other space of Unicode's a box, each named, the
// spaces at a line's end marked, no character's width changed; off at
// first, remembered on the device.

import { expect, type Page } from "@playwright/test";

import { editorDoc, editorText, expectOnDisk, hrefOf, preview, test, toEnd, writeDoc } from "./helpers";
import { relay } from "./relay";

/** Runs the command `name` from the command list (F1), found by its name. */
async function run(page: Page, name: string): Promise<void> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(name);
  await expect(dialog.locator(`[role=option][data-path="${name}"]`)).toBeVisible();
  await expect(dialog.locator("[role=option]")).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
}

/** Whether the command list offers `name` (F1, closed again). */
async function offered(page: Page, name: string): Promise<boolean> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(name);
  const n = await dialog.locator(`[role=option][data-path="${name}"]`).count();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  return n > 0;
}

async function open(page: Page, name: string, text: string): Promise<void> {
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page), { message: "the editor's text" }).toBe(text);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });
const gutter = (page: Page) => page.locator("#editor .cm-gutters");
const styled = (page: Page) => page.locator(".cm-content [class*='ps-']");

const NOTE = [
  "# A heading",
  "",
  "Some **strong** words and a [link](other.md).",
  "",
  "- one",
  "- two",
  "",
  "| a | b |",
  "|---|---|",
  "| 1 | 2 |",
  "",
].join("\n");

test("a note shown as text, and as a document again: the same file, its preview and keys kept", async ({ page }, info) => {
  const name = `t/${info.project.name}-views/note.md`;
  writeDoc(name, NOTE);
  await open(page, name, NOTE);
  // a document: styled, no line numbers, a proportional or the person's font
  await expect(line(page, "A heading")).toHaveClass(/ps-/);
  await expect(gutter(page)).toHaveCount(0);
  // the cursor in the table: its button
  await line(page, "| 1 | 2 |").click();
  await expect(page.locator(".cm-content .pd-table-open")).toHaveCount(1);
  expect(await offered(page, "view.show_document")).toBe(false);
  await expect(page.locator(".cm-content")).toHaveAttribute("spellcheck", "true");
  await run(page, "view.show_text");
  // nothing shown as text is checked for spelling
  await expect(page.locator(".cm-content")).toHaveAttribute("spellcheck", "false");
  // text: line numbers, one fixed-width font, nothing styled or drawn
  await expect(page.locator(".cm-lineNumbers .cm-gutterElement", { hasText: /^3$/ })).toBeVisible();
  await expect(styled(page)).toHaveCount(0);
  await expect(page.locator(".cm-content .pd-table-open")).toHaveCount(0);
  const font = await page.locator(".cm-scroller").evaluate((e) => getComputedStyle(e).fontFamily);
  const mono = await page.locator("body").evaluate((e) => getComputedStyle(e).getPropertyValue("--mono"));
  expect(font.replace(/[\s"']/g, "")).toBe(mono.replace(/[\s"']/g, ""));
  // coloured as Markdown (CodeMirror's own, the notes' palette)
  await expect.poll(() => line(page, "A heading").locator("[class*='tok-']").count()).toBeGreaterThan(0);
  // the same note: its preview stays, the kind is a note's
  await expect(page.locator("body")).toHaveAttribute("data-kind", "markdown");
  await expect(preview(page).locator("h1")).toHaveText("A heading");
  await expect(page.locator("#preview-pane")).toBeVisible();
  // the command list offers the other view, not this one
  expect(await offered(page, "view.show_text")).toBe(false);
  // a note's keys: Enter goes on with the list, typing reaches the file
  await line(page, "- two").click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("three");
  await expectOnDisk(name, NOTE.replace("- two\n", "- two\n- three\n"));
  await expect(preview(page).locator("li")).toHaveCount(3);
  // as a document again
  await run(page, "view.show_document");
  await expect(gutter(page)).toHaveCount(0);
  await expect(page.locator(".cm-content")).toHaveAttribute("spellcheck", "true");
  await expect(line(page, "A heading")).toHaveClass(/ps-/);
  await line(page, "| 1 | 2 |").click();
  await expect(page.locator(".cm-content .pd-table-open")).toHaveCount(1);
});

test("typing not yet sent survives the switch, both ways", async ({ page }, info) => {
  const name = `t/${info.project.name}-views/unsent.md`;
  writeDoc(name, "# Unsent\n");
  const net = await relay(page);
  await open(page, name, "# Unsent\n");
  await toEnd(page);
  // nothing reaches the server while it is held
  net.stall();
  await page.keyboard.type("held one");
  await run(page, "view.show_text");
  await toEnd(page);
  await page.keyboard.type(" held two");
  await run(page, "view.show_document");
  await expect.poll(() => editorText(page)).toBe("# Unsent\nheld one held two");
  net.unstall();
  await expectOnDisk(name, "# Unsent\nheld one held two");
});

test("kept for the tab and across a reload, not once the tab is closed", async ({ page }, info) => {
  const dir = `t/${info.project.name}-views-reload`;
  const name = `${dir}/kept.md`;
  writeDoc(name, "# Kept\n\nText.\n");
  await open(page, name, "# Kept\n\nText.\n");
  await run(page, "view.show_text");
  await expect(gutter(page)).toHaveCount(1);
  await page.reload();
  await expect.poll(() => editorText(page)).toBe("# Kept\n\nText.\n");
  await expect(gutter(page)).toHaveCount(1);
  await expect(styled(page)).toHaveCount(0);
  // closed and reopened: a document again (a file does not remember
  // its view)
  await page.locator(".cm-content").click();
  await run(page, "tab.close");
  await expect(page.locator(".cm-content")).toHaveCount(0);
  await run(page, "tab.reopen");
  await expect.poll(() => editorText(page)).toBe("# Kept\n\nText.\n");
  await expect(line(page, "Kept")).toHaveClass(/ps-/);
  await expect(gutter(page)).toHaveCount(0);
});

const OUTLINE = ["Inbox:", "\t- call the plumber @phone", "\t- buy milk @done(2026-11-30)", ""].join("\n");

test("an outline shown as text: no boxes, no strike, its keys kept", async ({ page }, info) => {
  const name = `t/${info.project.name}-views/list.taskpaper`;
  writeDoc(name, OUTLINE);
  await open(page, name, OUTLINE);
  await expect(line(page, "Inbox:")).toHaveClass(/ps-tp-project/);
  await run(page, "view.show_text");
  await expect(page.locator(".cm-lineNumbers .cm-gutterElement", { hasText: /^2$/ })).toBeVisible();
  await expect(styled(page)).toHaveCount(0);
  await expect(page.locator(".cm-content .pd-outline-box")).toHaveCount(0);
  // its preview stays
  await expect(preview(page).locator("section.project h1", { hasText: "Inbox" })).toBeVisible();
  // an outliner's Enter: a new task under the task
  await line(page, "call the plumber").click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("fix the tap");
  await expectOnDisk(name, OUTLINE.replace("@phone\n", "@phone\n\t- fix the tap\n"));
  await run(page, "view.show_document");
  await expect(line(page, "Inbox:")).toHaveClass(/ps-tp-project/);
});

test("whitespace shown in the text view: dots, arrows, the line's end marked; off at first, remembered", async ({ page }, info) => {
  const name = `t/${info.project.name}-views/spaces.py`;
  const code = "def f(x):\n\treturn x  \n";
  writeDoc(name, code);
  await open(page, name, code);
  await expect(page.locator(".cm-highlightSpace")).toHaveCount(0);
  await page.locator(".cm-content").click();
  await run(page, "view.whitespace");
  await expect(page.locator(".cm-content .cm-highlightTab")).toHaveCount(1);
  await expect.poll(() => page.locator(".cm-content .cm-highlightSpace").count()).toBeGreaterThan(0);
  await expect(page.locator(".cm-content .cm-trailingSpace")).toHaveCount(1);
  // the palette's muted colour, not CodeMirror's
  const tab = await page.locator(".cm-content .cm-highlightTab").evaluate((e) => getComputedStyle(e).backgroundColor);
  const muted = await page.locator(".cm-gutters").evaluate((e) => getComputedStyle(e).color);
  expect(tab).toBe(muted);
  // remembered on the device: on after a reload
  await page.reload();
  await expect.poll(() => editorText(page)).toBe(code);
  await expect(page.locator(".cm-content .cm-highlightTab")).toHaveCount(1);
  // a note shown as a document: none; shown as text: there
  const note = `t/${info.project.name}-views/spaces.md`;
  writeDoc(note, "Two  spaces\n");
  await open(page, note, "Two  spaces\n");
  await expect(page.locator(".cm-content .cm-highlightSpace")).toHaveCount(0);
  expect(await offered(page, "view.whitespace")).toBe(false);
  await run(page, "view.show_text");
  await expect.poll(() => page.locator(".cm-content .cm-highlightSpace").count()).toBeGreaterThan(0);
  // off again
  await run(page, "view.whitespace");
  await expect(page.locator(".cm-content .cm-highlightSpace")).toHaveCount(0);
});

/** Unicode's space separators but the space (whitespace.ts's
 * `SPACE_NAMES`): the two non-breaking ones, then the others. */
const NBSPS = ["\u00a0", "\u202f"];
const OTHERS = ["\u1680", ..."\u2000\u2001\u2002\u2003\u2004\u2005\u2006\u2007\u2008\u2009\u200a", "\u205f", "\u3000"];

test("whitespace shown: every kind of space, each named; a single space between words not drawn; no width changed", async ({ page }, info) => {
  const name = `t/${info.project.name}-views/kinds.txt`;
  // two spaces leading, a single one, two, a tab, a non-breaking space
  // and a narrow one, every other space between letters, two spaces of
  // no width, two spaces at the end; three times, so that it wraps
  const kinds = `  lead one  two\ttab a${NBSPS[0]}b c${NBSPS[1]}d ${OTHERS.map((c) => `e${c}`).join("")}f\u200bg\u2060h  `;
  const code = `${kinds.trimEnd()} ${kinds.trimEnd()} ${kinds}\nnext line\n`;
  writeDoc(name, code);
  // (read through CodeMirror: the spaces of no width are drawn as dots)
  await page.goto(hrefOf(name));
  await expect.poll(() => editorDoc(page)).toBe(code);
  await page.locator(".cm-content").click();
  const first = page.locator(".cm-content .cm-line").first();
  /** The first line's width and height, and its rectangles (one a row). */
  const size = () =>
    first.evaluate((el) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      const rects = [...range.getClientRects()].filter((r) => r.width > 0);
      const box = el.getBoundingClientRect();
      // (where each row of the text ends: a moved character moves one)
      const rows = [...new Set(rects.map((r) => Math.round(r.bottom)))].length;
      const ends = rects.map((r) => Math.round(r.right * 10) / 10);
      return { height: box.height, rows, right: Math.max(...ends) };
    });
  const off = await size();
  // (a fraction of a pixel is the engine's rounding of the pieces)
  const moved = async () => {
    const now = await size();
    return now.rows !== off.rows || now.height !== off.height || Math.abs(now.right - off.right) > 0.5;
  };
  expect(off.rows).toBeGreaterThan(1);
  await expect(page.locator(".cm-content .pd-space")).toHaveCount(0);
  await run(page, "view.whitespace");
  // of the 28 spaces: the two leading, the two between words and the
  // three where the copies join (each three times, the joins twice), and
  // the end's two; never the four single ones between words of each copy
  await expect(page.locator(".cm-content .cm-highlightSpace")).toHaveCount(2 + 6 + 6 + 2);
  await expect(page.locator(".cm-content .cm-highlightTab")).toHaveCount(3);
  await expect(page.locator(".cm-content .pd-nbsp")).toHaveCount(3 * NBSPS.length);
  await expect(page.locator(".cm-content .pd-space")).toHaveCount(3 * OTHERS.length);
  await expect(page.locator(".cm-content .cm-trailingSpace")).toHaveCount(1);
  // each named on hover
  await expect(page.locator(".cm-content .pd-nbsp").first()).toHaveAttribute("title", "U+00A0 NO-BREAK SPACE");
  await expect(page.locator(".cm-content .pd-nbsp").nth(1)).toHaveAttribute("title", "U+202F NARROW NO-BREAK SPACE");
  await expect(page.locator(".cm-content .pd-space").first()).toHaveAttribute("title", "U+1680 OGHAM SPACE MARK");
  await expect(page.locator(".cm-content .pd-space").nth(OTHERS.length - 1)).toHaveAttribute("title", "U+3000 IDEOGRAPHIC SPACE");
  // the spaces of no width: CodeMirror's dot, named (and so with it off)
  await expect(page.locator(".cm-content .cm-specialChar[title='U+2060 WORD JOINER']")).toHaveCount(3);
  // the palette's muted colour
  const muted = await page.locator(".cm-gutters").evaluate((e) => getComputedStyle(e).color);
  const ring = await page.locator(".cm-content .pd-nbsp").first().evaluate((e) => getComputedStyle(e).backgroundImage);
  expect(ring).toContain(muted);
  const box = await page.locator(".cm-content .pd-space").first().evaluate((e) => getComputedStyle(e).boxShadow);
  expect(box).not.toBe("none");
  // nothing moved: the same rows, the same height, the same end
  expect(await moved()).toBe(false);
  await run(page, "view.whitespace");
  await expect(page.locator(".cm-content .pd-space")).toHaveCount(0);
  expect(await moved()).toBe(false);
});

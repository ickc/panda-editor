// Kinds and views (DESIGN, "Kinds and views"; editor.ts's `showAsText`,
// textmode.ts): a note or an outline shown as text, the view files of code
// have (line numbers, one fixed-width font, nothing styled, hidden or drawn
// in place), and as a document again; the same file and the same editor,
// so that typing not yet sent survives the switch; its preview, its keys
// and its contents kept; kept for the tab and across a reload, not once
// the tab is closed. And whitespace shown in the text view: a space a dot,
// a tab an arrow, the spaces at a line's end marked; off at first,
// remembered on the device.

import { expect, type Page } from "@playwright/test";

import { editorText, expectOnDisk, hrefOf, preview, test, toEnd, writeDoc } from "./helpers";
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

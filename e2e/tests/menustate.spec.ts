// Menus that say their state (DESIGN, "Menus that say their state";
// menustate.ts): what cannot act now is greyed in
// the Mac's menus and Panda's menu, and absent from the command list; a
// switch that is on is ticked, or its words say so. The page tells the
// application around its server what its menus say, when it changes.
//
// The application is a made-up one (scripts/e2e: PANDA_MENUS/PROJECT, the
// example `switcher_host` with `--menus`, which writes each state it is
// told to `menus`, a line each: `off NAME… | on NAME…`), a server for each
// engine; the menus' own choices come as the Mac's do, by the event
// `panda-app` (appevent.ts).

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { docName, editorText, fromMenu, hrefOf, menuItem, test, writeDoc } from "./helpers";

const MENUS = process.env.PANDA_MENUS ?? "";

test.describe.configure({ mode: "serial" });

/** The engine's own server and library, and the states it was told. */
function own(project: string): { url: string; library: string; menus: string } {
  const dir = path.join(MENUS, project);
  return { url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(), library: path.join(dir, "Notes"), menus: path.join(dir, "menus") };
}

/** Each state the application was told, in order. */
function told(project: string): { off: string[]; on: string[] }[] {
  return fs
    .readFileSync(own(project).menus, "utf8")
    .split("\n")
    .filter((l) => l !== "")
    .map((l) => {
      const [off = "", on = ""] = l.split(" | ");
      const words = (s: string, head: string) => s.slice(head.length).split(" ").filter((w) => w !== "");
      return { off: words(off, "off"), on: words(on, "on") };
    });
}

/** The last state told. */
const last = (project: string) => told(project).at(-1) ?? { off: [], on: [] };

/** A menu's item chosen, as the Mac's menu bar tells the page. */
async function choose(page: Page, command: string): Promise<void> {
  await page.evaluate((command) => dispatchEvent(new CustomEvent("panda-app", { detail: { command }, cancelable: true })), command);
}

const NOTE = "# A note\n\nWords before.\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nWords after.\n";

/** The cursor put in the line that has `text`, at its end. */
async function at(page: Page, text: string): Promise<void> {
  await page.locator(".cm-content .cm-line", { hasText: text }).first().click();
  await page.keyboard.press("End");
}

test("the page tells the application what its menus say, when it changes", async ({ page }, info) => {
  const p = info.project.name;
  test.skip(!["webkit", "chromium", "firefox"].includes(p), "the three engines' servers");
  const { url, library } = own(p);
  fs.writeFileSync(path.join(library, "note.md"), NOTE);
  await page.goto(`${url}/#note.md`);
  await expect.poll(() => editorText(page)).toBe(NOTE);
  // the document view: Show Whitespace greyed, the note's commands not;
  // spelling ticked (on at first), the preview's words Hide
  // (the state told before the note is open greys both)
  await expect.poll(() => ["view.whitespace", "format.strong"].map((c) => last(p).off.includes(c))).toEqual([true, false]);
  expect(last(p).off).toContain("edit.undo");
  expect(last(p).off).toContain("edit.redo");
  expect(last(p).off).not.toContain("find.open");
  expect(last(p).on).toContain("view.spelling");
  expect(last(p).on).toContain("view.show_document");
  expect(last(p).on).not.toContain("view.whitespace");
  // the first typing keeps the temporary tab open: Keep Tab Open greyed
  expect(last(p).off).not.toContain("tab.keep");
  await at(page, "Words before.");
  await page.keyboard.type(" More");
  await expect.poll(() => last(p).off).toContain("tab.keep");
  // more typing changes nothing the menus say: nothing told
  await page.waitForTimeout(400);
  const before = told(p).length;
  await page.keyboard.type(" and more");
  await page.waitForTimeout(400);
  expect(told(p).length).toBe(before);
  // Undo greyed until there is a step to undo, Redo until one is undone
  expect(last(p).off).not.toContain("edit.undo");
  expect(last(p).off).toContain("edit.redo");
  await choose(page, "edit.undo");
  await expect.poll(() => last(p).off).not.toContain("edit.redo");
  await choose(page, "edit.redo");
  await expect.poll(() => last(p).off).toContain("edit.redo");
  // the cursor in a table: Insert Table greyed (a new table goes after
  // the block the cursor is in, never in a table); out of it, not
  await at(page, "| 1 | 2 |");
  await expect.poll(() => last(p).off).toContain("table.insert");
  await at(page, "Words after.");
  await expect.poll(() => last(p).off).not.toContain("table.insert");
  // shown as text: Show Whitespace can act, Hide Markup and spelling not;
  // Show as Text ticked
  await choose(page, "view.show_text");
  await expect.poll(() => last(p).off).not.toContain("view.whitespace");
  expect(last(p).off).toContain("view.hide_markup");
  expect(last(p).off).toContain("view.spelling");
  expect(last(p).on).toContain("view.show_text");
  expect(last(p).on).not.toContain("view.show_document");
  // Show Whitespace on: ticked
  await choose(page, "view.whitespace");
  await expect.poll(() => last(p).on).toContain("view.whitespace");
  // the preview hidden: its words Show
  await choose(page, "view.preview");
  await expect.poll(() => last(p).on).not.toContain("view.preview");
  await choose(page, "view.preview");
  await expect.poll(() => last(p).on).toContain("view.preview");
  // the document view again, whitespace off again
  await choose(page, "view.whitespace");
  await choose(page, "view.show_document");
  await expect.poll(() => last(p).off).toContain("view.whitespace");
  expect(last(p).on).not.toContain("view.whitespace");
  // no note open (every tab closed): the note's commands greyed; what
  // needs no note not
  await choose(page, "tab.close");
  await expect.poll(() => last(p).off).toContain("format.strong");
  for (const c of ["find.open", "find.next", "view.show_text", "view.whitespace", "table.insert", "table.open_editor"]) expect(last(p).off).toContain(c);
  for (const c of ["note.quick_open", "note.search", "commands.show", "view.files", "view.right"]) expect(last(p).off).not.toContain(c);
  // a tab closed whose note is there: Reopen Closed Tab can act
  expect(last(p).off).not.toContain("tab.reopen");
  // the page loaded again: told again (an application may have started
  // anew), as it is
  const n = told(p).length;
  await page.reload();
  await expect.poll(() => told(p).length).toBeGreaterThan(n);
});

test("the command list leaves out what cannot act; Panda's menu greys it", async ({ page }, info) => {
  const name = docName(info, "menus-state");
  writeDoc(name, NOTE);
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe(NOTE);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
  /** Whether the command list offers `command` now. */
  const offered = async (command: string) => {
    await page.keyboard.press("F1");
    const dialog = page.getByRole("dialog", { name: "Run a command" });
    await expect(dialog).toBeVisible();
    await dialog.getByRole("combobox").fill(command);
    const n = await dialog.locator(`[role=option][data-path="${command}"]`).count();
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();
    return n > 0;
  };
  const switchItem = async (words: string) => {
    await page.locator("#mark").click();
    await expect(page.getByRole("menu", { name: "Panda" })).toBeVisible();
    const item = menuItem(page, words);
    const disabled = (await item.getAttribute("aria-disabled")) === "true";
    await page.keyboard.press("Escape");
    return disabled;
  };
  // the document view: whitespace not offered, Hide markup and spelling
  // not greyed
  await at(page, "Words before.");
  expect(await offered("view.whitespace")).toBe(false);
  expect(await offered("table.insert")).toBe(true);
  expect(await switchItem("Hide markup")).toBe(false);
  expect(await switchItem("Check spelling")).toBe(false);
  // in a table: Insert Table not offered
  await at(page, "| 1 | 2 |");
  expect(await offered("table.insert")).toBe(false);
  expect(await offered("table.open_editor")).toBe(true);
  // the text view: whitespace offered; Hide markup and spelling greyed in
  // Panda's menu, and a greyed item chosen does nothing
  await at(page, "Words after.");
  await choose(page, "view.show_text");
  await expect(page.locator(".cm-gutters")).toBeVisible();
  expect(await offered("view.whitespace")).toBe(true);
  expect(await switchItem("Hide markup")).toBe(true);
  expect(await switchItem("Check spelling")).toBe(true);
  const markup = await page.locator("body").getAttribute("data-markup");
  await page.locator("#mark").click();
  await menuItem(page, "Hide markup").click({ force: true });
  await page.keyboard.press("Escape");
  await expect(page.locator("body")).toHaveAttribute("data-markup", markup ?? "");
  await choose(page, "view.show_document");
  // the preview's switch in its words: Hide, then Show
  await fromMenu(page, "Hide preview");
  await expect(page.locator("#preview-pane")).toBeHidden();
  await fromMenu(page, "Show preview");
  await expect(page.locator("#preview-pane")).toBeVisible();
  // every tab closed: the note's commands not offered, quick open still
  await choose(page, "tab.close");
  await expect.poll(() => offered("format.strong")).toBe(false);
  expect(await offered("find.open")).toBe(false);
  expect(await offered("note.quick_open")).toBe(true);
});

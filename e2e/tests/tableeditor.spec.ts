// The table editor (DESIGN's section of that name; ui/src/grid.ts, the
// core's table.rs): a grid of the table's cells over the editor, opened by
// a key or the button at the table's corner, every change written to the
// document at once through the core, the grid read again after each; and
// the command list. The judge of "a table with these cells" is the core
// (pandadown's table model, asked by a page of its own), not the borders'
// text.

import { expect, type Page, type TestInfo } from "@playwright/test";

import { docName, editorText, expectOnDisk, newContext, openDoc, preview, readDoc, summary, tableRead, type TableRead, test, writeDoc, hrefOf } from "./helpers";

function nameOf(info: TestInfo, stem: string): string {
  return docName(info, `${stem}${info.repeatEachIndex > 0 ? `-${info.repeatEachIndex}` : ""}`);
}

async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** Puts the cursor just after the first `needle` of the editor's text. */
async function cursorAt(page: Page, needle: string): Promise<void> {
  const text = await editorText(page);
  const at = text.indexOf(needle) + needle.length;
  expect(at, `${needle} in the text`).toBeGreaterThanOrEqual(needle.length);
  const lines = text.slice(0, at).split("\n");
  const line = lines.length - 1;
  await page.locator(".cm-content .cm-line").nth(line).click();
  await page.keyboard.press("End");
  await page.keyboard.press("Home");
  const indent = /^ */.exec(lines[line]!)![0].length;
  for (let i = 0; i < lines[line]!.length - indent; i++) await page.keyboard.press("ArrowRight");
}

/** Where the cursor is in the text: a mark typed there, the line it is
 * on read back, the mark taken away again (by undo). */
async function lineAtCursor(page: Page): Promise<string> {
  // (the table editor closed: the cursor is in its cell)
  await expect(page.locator("body")).not.toHaveAttribute("data-table-editor-closing", "");
  await page.keyboard.type("@");
  let line = "";
  await expect.poll(async () => (line = (await editorText(page)).split("\n").find((l) => l.includes("@")) ?? "")).not.toBe("");
  await page.keyboard.press(`${await secondary(page)}+z`);
  await expect.poll(async () => (await editorText(page)).includes("@")).toBe(false);
  return line;
}

/** Not on the phone's profile, which has a test of its own. */
function desktop(info: TestInfo): void {
  test.skip(info.project.name === "iphone", "the phone's own test is the last");
}

const panel = (page: Page) => page.locator("#table-editor");
const grid = (page: Page) => page.getByRole("grid", { name: "The table’s cells" });
const cell = (page: Page, r: number, c: number) => page.locator(`#table-editor [data-row="${r}"][data-col="${c}"]`);
const tool = (page: Page, name: string) => panel(page).getByRole("button", { name, exact: true });
const menu = (page: Page) => page.getByRole("menu", { name: "The table’s commands" });
/** An item of the open menu, by its words. */
const item = (page: Page, label: string) => menu(page).locator("[role^=menuitem]").filter({ has: page.locator(".label").getByText(label, { exact: true }) });

/** A command chosen in the line's "⋯" menu. */
async function fromMenu(page: Page, label: string): Promise<void> {
  await tool(page, "More of the table’s commands").click();
  await expect(menu(page)).toBeVisible();
  await item(page, label).click();
  await expect(menu(page)).toBeHidden();
}

/** The core's reading of the note's first table, polled until `check`. */
async function expectTable(page: Page, name: string, check: (t: TableRead) => void): Promise<TableRead> {
  let last = "" as TableRead | string;
  await expect
    .poll(
      async () => {
        last = await tableRead(page, name, "|");
        if (typeof last === "string") return last;
        try {
          check(last);
          return "ok";
        } catch (e) {
          return String(e);
        }
      },
      { message: "the core's reading of the table" },
    )
    .toBe("ok");
  return last as unknown as TableRead;
}

const texts = (t: TableRead) => t.cells.map((c) => c.text);
const spans = (t: TableRead) => t.cells.map((c) => `${c.row},${c.col} ${c.rows}x${c.cols}`);

/** The texts the grid shows, row by row. */
const shown = (page: Page) => panel(page).locator("[data-row]").allTextContents();

const PIPE = "Before.\n\n| a | b |\n|---|---|\n| c | d |\n| e | f |\n\nAfter.\n";
const GRID = "+---+---+\n| a | b |\n+===+===+\n| c | d |\n+---+---+\n| e | f |\n+---+---+\n";

async function openByKey(page: Page): Promise<void> {
  const s = await secondary(page);
  await page.keyboard.press(`${s}+Alt+Enter`);
  await expect(panel(page)).toBeVisible();
}

test("opens by its key and by its button, from a pipe table and from a grid table; Escape and Close put the cursor back in the cell", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-open");
  const text = `${PIPE}\n${GRID}`;
  writeDoc(name, text);
  await openDoc(page, name, text);
  // the key, in the pipe table: the cell of the cursor selected
  await cursorAt(page, "| c");
  await openByKey(page);
  await expect(cell(page, 1, 0)).toBeFocused();
  await expect(cell(page, 1, 0)).toHaveAttribute("aria-selected", "true");
  expect(await shown(page)).toEqual(["a", "b", "c", "d", "e", "f"]);
  // Escape: back in the text, the cursor at the end of the cell's text
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Escape");
  await expect(panel(page)).toBeHidden();
  await expect(page.locator(".cm-content")).toBeFocused();
  expect(await lineAtCursor(page)).toBe("| c | d@ |");
  // the button at the grid table's corner, shown while the cursor is in it
  const button = page.getByRole("button", { name: "Open the table editor" });
  await cursorAt(page, "| e");
  await expect(button).toHaveCount(1);
  await button.click();
  await expect(panel(page)).toBeVisible();
  // (the grid table's head row: column headers)
  await expect(cell(page, 0, 0)).toHaveAttribute("role", "columnheader");
  await cell(page, 0, 1).click();
  await tool(page, "Close the table editor (Escape)").click();
  await expect(panel(page)).toBeHidden();
  expect(await lineAtCursor(page)).toBe("| a | b@ |");
  // outside a table: no button
  await cursorAt(page, "Before");
  await expect(button).toHaveCount(0);
});

// (at the very end of a table's last
// line the table was not found, `spansIn` giving of the spans before a
// place only those that end after it; tables.ts's `spanAt` asks from one
// place earlier)
test("opens by its key and by its button with the cursor at the very end of a table's last line", async ({ page }, info) => {
  desktop(info);
  const button = page.getByRole("button", { name: "Open the table editor" });
  for (const [stem, text, last] of [
    ["te-end-note", "Before.\n\n| a | b |\n|---|---|\n| c | d |", 4],
    ["te-end-para", PIPE, 5],
    ["te-end-grid", `Before.\n\n${GRID}`, 8],
  ] as const) {
    const name = nameOf(info, stem);
    writeDoc(name, text);
    await openDoc(page, name, text);
    const toEnd = async () => {
      await page.locator(".cm-content .cm-line").nth(last).click();
      await page.keyboard.press("End");
    };
    // the button, shown there
    await toEnd();
    await expect(button, stem).toHaveCount(1);
    await button.click();
    await expect(panel(page)).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(panel(page)).toBeHidden();
    // the key
    await toEnd();
    await openByKey(page);
    await page.keyboard.press("Escape");
    await expect(panel(page)).toBeHidden();
  }
});

test("a cell edited is written to the document at once; a pipe table stays one, aligned; a merge makes it a grid table, said once", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-edit");
  writeDoc(name, PIPE);
  await openDoc(page, name, PIPE);
  await cursorAt(page, "| c");
  await openByKey(page);
  // Enter edits (the caret at the end), typing goes in, Enter ends and moves down
  await page.keyboard.press("Enter");
  await expect(panel(page).locator("textarea")).toBeFocused();
  await page.keyboard.type("ell");
  // written while typing, before the edit ends
  await expectOnDisk(name, "Before.\n\n| a    | b |\n|------|---|\n| cell | d |\n| e    | f |\n\nAfter.\n");
  await page.keyboard.press("Enter");
  await expect(cell(page, 2, 0)).toBeFocused();
  // typing over a cell replaces its text
  await page.keyboard.type("E!");
  await page.keyboard.press("Escape");
  await expect(cell(page, 2, 0)).toBeFocused();
  let t = await expectTable(page, name, (t) => expect(texts(t)).toEqual(["a", "b", "cell", "d", "E!", "f"]));
  expect(t.kind).toBe("pipe");
  // the preview follows
  await expect(page.frameLocator("#preview").locator("td", { hasText: "E!" })).toHaveCount(1);
  // a rectangle with Shift and the arrows, merged: a grid table now, and said
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Shift+ArrowRight");
  await expect(cell(page, 1, 1)).toHaveAttribute("aria-selected", "true");
  await tool(page, "Merge the selected cells").click();
  t = await expectTable(page, name, (t) => expect(spans(t)).toEqual(["0,0 1x1", "0,1 1x1", "1,0 1x2", "2,0 1x1", "2,1 1x1"]));
  expect(t.kind).toBe("grid");
  expect(texts(t)[2]).toBe("cell\n\nd");
  await expect(page.locator('#notice [data-kind="event"]')).toContainText("The table is a grid table now: a pipe table cannot hold merged cells.");
  await expect(cell(page, 1, 0)).toHaveAttribute("colspan", "2");
  // split again: the text in the first, the cells apart
  await tool(page, "Split the merged cell").click();
  t = await expectTable(page, name, (t) => expect(spans(t)).toEqual(["0,0 1x1", "0,1 1x1", "1,0 1x1", "1,1 1x1", "2,0 1x1", "2,1 1x1"]));
  expect(t.kind).toBe("grid");
  await expect.poll(() => readDoc(name).toString()).toContain("+===");
});

test("arrows and Tab move; Tab in the last cell makes a row; rows and columns inserted, deleted, moved; alignment; head, body and foot; the caption", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-structure");
  writeDoc(name, GRID);
  await openDoc(page, name, GRID);
  await cursorAt(page, "| a");
  await openByKey(page);
  await expect(cell(page, 0, 0)).toBeFocused();
  // Tab to the last cell, and once more: a row, its first cell selected
  for (let i = 0; i < 5; i++) await page.keyboard.press("Tab");
  await expect(cell(page, 2, 1)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(cell(page, 3, 0)).toBeFocused();
  await page.keyboard.type("g");
  await page.keyboard.press("Tab");
  await page.keyboard.type("h");
  await page.keyboard.press("Enter");
  await expectTable(page, name, (t) => expect(texts(t)).toEqual(["a", "b", "c", "d", "e", "f", "g", "h"]));
  // a row above, a column right, deleted and moved: by the "⋯" menu
  await cell(page, 1, 0).click();
  await fromMenu(page, "Insert a row above");
  await expectTable(page, name, (t) => expect(texts(t)).toEqual(["a", "b", "", "", "c", "d", "e", "f", "g", "h"]));
  await expect(cell(page, 1, 0)).toBeFocused();
  await fromMenu(page, "Delete the row");
  await expectTable(page, name, (t) => expect(t.rows).toBe(4));
  await fromMenu(page, "Insert a column right");
  await expectTable(page, name, (t) => expect(texts(t)).toEqual(["a", "", "b", "c", "", "d", "e", "", "f", "g", "", "h"]));
  await fromMenu(page, "Delete the column");
  await expectTable(page, name, (t) => expect(t.columns.length).toBe(2));
  await cell(page, 1, 0).click();
  await fromMenu(page, "Move the row down");
  await expectTable(page, name, (t) => expect(texts(t)).toEqual(["a", "b", "e", "f", "c", "d", "g", "h"]));
  await fromMenu(page, "Move the column right");
  await expectTable(page, name, (t) => expect(texts(t)).toEqual(["b", "a", "f", "e", "d", "c", "h", "g"]));
  // the keys the text has for these (a row moved up with Option or Alt and up)
  await page.keyboard.press("Alt+ArrowUp");
  await expectTable(page, name, (t) => expect(texts(t)).toEqual(["b", "a", "d", "c", "f", "e", "h", "g"]));
  // alignment: a choice of the menu, the one that holds checked
  await fromMenu(page, "Align the column right");
  await expectTable(page, name, (t) => expect(t.columns.map((c) => c.align)).toEqual(["default", "right"]));
  await expect(cell(page, 1, 1)).toHaveCSS("text-align", "right");
  // the last row a foot row (by its own menu, a right-click), then the
  // second a head row
  await cell(page, 3, 0).click({ button: "right" });
  await expect(item(page, "Make the row a body row")).toHaveAttribute("aria-checked", "true");
  await item(page, "Make the row a foot row").click();
  await expectTable(page, name, (t) => expect(t.parts).toEqual([{ kind: "head", rows: 1 }, { kind: "body", rows: 2 }, { kind: "foot", rows: 1 }]));
  await expect(panel(page).locator("tfoot [data-row='3']")).toHaveCount(2);
  await cell(page, 1, 0).click();
  await fromMenu(page, "Make the row a head row");
  await expectTable(page, name, (t) => expect(t.parts).toEqual([{ kind: "head", rows: 2 }, { kind: "body", rows: 1 }, { kind: "foot", rows: 1 }]));
  await expect(panel(page).locator("thead th")).toHaveCount(4);
  await fromMenu(page, "Make the row a body row");
  await expectTable(page, name, (t) => expect(t.parts).toEqual([{ kind: "head", rows: 1 }, { kind: "body", rows: 2 }, { kind: "foot", rows: 1 }]));
  // the caption, under the grid: "Add caption", typed in place, written
  // as typed; taken away
  const caption = panel(page).getByRole("textbox", { name: "The table’s caption" });
  await expect(caption).toHaveAttribute("placeholder", "Add caption");
  const [under, above] = [await caption.boundingBox(), await grid(page).boundingBox()];
  expect(under!.y).toBeGreaterThanOrEqual(above!.y + above!.height - 1);
  await caption.fill("Letters");
  await expectTable(page, name, (t) => expect(t.caption).toEqual({ text: "Letters", before: false }));
  await expect.poll(() => readDoc(name).toString()).toContain("\n\nTable: Letters");
  await caption.fill("");
  await expectTable(page, name, (t) => expect(t.caption).toBeUndefined());
  // what would be refused is disabled in the menu; Split is not in the
  // line on a cell that is not merged, nor Merge with one cell selected
  await cell(page, 0, 0).click();
  await tool(page, "More of the table’s commands").click();
  await expect(item(page, "Move the column left")).toHaveAttribute("aria-disabled", "true");
  await expect(item(page, "Split the merged cell")).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Escape");
  await expect(menu(page)).toBeHidden();
  await expect(panel(page)).toBeVisible();
  await expect(tool(page, "Split the merged cell")).toBeHidden();
  await expect(tool(page, "Merge the selected cells")).toBeHidden();
});

test("the menu: by a right-click, the keyboard and the line's ⋯; each item a command with its key; operated by keys; Escape closes it alone", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-menu");
  writeDoc(name, GRID);
  await openDoc(page, name, GRID);
  await cursorAt(page, "| a");
  await openByKey(page);
  const s = await secondary(page);
  // a right-click on a cell outside the selection selects it, then the menu
  await cell(page, 2, 1).click({ button: "right" });
  await expect(menu(page)).toBeVisible();
  await expect(cell(page, 2, 1)).toHaveAttribute("aria-selected", "true");
  await expect(cell(page, 0, 0)).toHaveAttribute("aria-selected", "false");
  // every item a command of the table, with its key where it has one
  await expect(item(page, "Insert a row below").locator(".keys")).toHaveText(s === "Meta" ? "Cmd-Enter" : "Ctrl-Enter");
  await expect(item(page, "Merge the selected cells")).toHaveAttribute("aria-disabled", "true");
  await expect(menu(page).locator("[role^=menuitem]")).toHaveCount(19);
  // the keys: the first item has the focus, Down, Enter runs it
  await expect(item(page, "Insert a row above")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(item(page, "Insert a row below")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(menu(page)).toBeHidden();
  await expectTable(page, name, (t) => expect(t.rows).toBe(4));
  // (the new row's cell selected, as by the line's buttons before)
  await expect(cell(page, 3, 1)).toBeFocused();
  // Shift-F10 (the key of `table.menu`): the menu of the active cell;
  // Escape closes the menu only, the focus back on the cell
  await page.keyboard.press("Shift+F10");
  await expect(menu(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu(page)).toBeHidden();
  await expect(panel(page)).toBeVisible();
  await expect(cell(page, 3, 1)).toBeFocused();
  // the line's ⋯: the same menu, said open to a screen reader
  const more = tool(page, "More of the table’s commands");
  await expect(more).toHaveAttribute("aria-haspopup", "menu");
  await more.click();
  await expect(more).toHaveAttribute("aria-expanded", "true");
  await expect(menu(page).locator("[role^=menuitem]")).toHaveCount(19);
  // a click elsewhere closes it, and a second click on ⋯ too
  await cell(page, 0, 0).click();
  await expect(menu(page)).toBeHidden();
  await expect(more).toHaveAttribute("aria-expanded", "false");
  await more.click();
  await expect(menu(page)).toBeVisible();
  await more.click();
  await expect(menu(page)).toBeHidden();
  // in the command list too, with its key
  await page.keyboard.press(`${s}+Shift+P`);
  await page.keyboard.type("menu of the selected");
  const listed = page.getByRole("dialog", { name: "Run a command" }).locator("[role=option]");
  await expect(listed).toHaveCount(1);
  await expect(listed.locator(".keys")).toHaveText("Shift-F10");
  await page.keyboard.press("Enter");
  await expect(menu(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu(page)).toBeHidden();
  // Shift-Tab from the first cell: the line's ⋯; Tab, back to the cell
  await cell(page, 0, 0).click();
  await page.keyboard.press("Shift+Tab");
  await expect(more).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(cell(page, 0, 0)).toBeFocused();
  // down from the last row: the caption; up, back
  await cell(page, 3, 0).click();
  await page.keyboard.press("ArrowDown");
  await expect(panel(page).getByRole("textbox", { name: "The table’s caption" })).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(cell(page, 3, 0)).toBeFocused();
  // Extend and Line are a phone's: not on a desktop
  await expect(tool(page, "Extend the selection: taps add cells to it")).toBeHidden();
  await expect(tool(page, "A new line in the cell being edited (Option-Enter, Alt-Enter)")).toBeHidden();
});

test("a line in a cell (Option-Enter, Alt-Enter) makes a pipe table a grid table; text typed fast is the cell's exactly", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-lines");
  writeDoc(name, PIPE);
  await openDoc(page, name, PIPE);
  await cursorAt(page, "| e");
  await openByKey(page);
  // fast, over the cell: exactly what was typed
  const sentence = "The quick brown fox jumps over the lazy dog, twice.";
  await page.keyboard.type(sentence, { delay: 0 });
  await expectTable(page, name, (t) => expect(texts(t)[4]).toBe(sentence));
  expect((await tableRead(page, name, "|") as TableRead).kind).toBe("pipe");
  await page.keyboard.press("Alt+Enter");
  await page.keyboard.type("second");
  await page.keyboard.press("Enter");
  const t = await expectTable(page, name, (t) => expect(texts(t)[4]).toBe(`${sentence}\nsecond`));
  expect(t.kind).toBe("grid");
  await expect(page.locator("#notice")).toContainText("a cell of more than one line");
  expect(await cell(page, 2, 0).textContent()).toBe(`${sentence}\nsecond`);
});

test("undo and redo walk back and forth through several operations, the grid following", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-undo");
  writeDoc(name, GRID);
  await openDoc(page, name, GRID);
  await cursorAt(page, "| c");
  await openByKey(page);
  const s = await secondary(page);
  await page.keyboard.press("Enter");
  await page.keyboard.type("1");
  await page.keyboard.press("Escape");
  await expectTable(page, name, (t) => expect(texts(t)[2]).toBe("c1"));
  await fromMenu(page, "Insert a row below");
  await expectTable(page, name, (t) => expect(t.rows).toBe(4));
  await fromMenu(page, "Insert a column left");
  await expectTable(page, name, (t) => expect(t.columns.length).toBe(3));
  // back, one operation at a time, the grid read again each time
  await cell(page, 0, 0).click();
  await page.keyboard.press(`${s}+z`);
  await expectTable(page, name, (t) => expect(t.columns.length).toBe(2));
  await expect(panel(page).locator("[data-col='2']")).toHaveCount(0);
  await page.keyboard.press(`${s}+z`);
  await expectTable(page, name, (t) => expect(t.rows).toBe(3));
  await expect.poll(() => panel(page).locator("tr").count()).toBe(3);
  await tool(page, "Undo").click();
  await expectTable(page, name, (t) => expect(texts(t)[2]).toBe("c"));
  await expect(cell(page, 1, 0)).toHaveText("c");
  // and forth
  await page.keyboard.press(s === "Meta" ? "Meta+Shift+z" : "Control+Shift+z");
  await expectTable(page, name, (t) => expect(texts(t)[2]).toBe("c1"));
  await tool(page, "Redo").click();
  await expectTable(page, name, (t) => expect(t.rows).toBe(4));
  await expect.poll(() => panel(page).locator("tr").count()).toBe(4);
});

test("the document changed from a second page while the grid is open: the grid follows; the table gone, it closes and says so", async ({ page, browser }, info) => {
  desktop(info);
  const name = nameOf(info, "te-others");
  writeDoc(name, PIPE);
  await openDoc(page, name, PIPE);
  await cursorAt(page, "| c");
  await openByKey(page);
  const other = await newContext(browser);
  const two = await other.newPage();
  try {
    await openDoc(two, name, PIPE);
    // another page types in a cell (as text: a pipe table's cell)
    await cursorAt(two, "| d");
    await two.keyboard.type("X");
    await expect(cell(page, 1, 1)).toHaveText("dX");
    // and adds a line above the table: the grid still edits the table
    await cursorAt(two, "Before.");
    await two.keyboard.type(" More.");
    await cell(page, 2, 1).click();
    await page.keyboard.press("Enter");
    await page.keyboard.type("!");
    await page.keyboard.press("Escape");
    await expectTable(page, name, (t) => expect(texts(t)).toEqual(["a", "b", "c", "dX", "e", "f!"]));
    await expect.poll(() => editorText(two)).toContain("Before. More.");
    // the table taken away by the other page: the editor closes, in words
    await cursorAt(two, "| a");
    await two.keyboard.press("Home");
    for (let i = 0; i < 5; i++) await two.keyboard.press("Shift+ArrowDown");
    await two.keyboard.press("Backspace");
    await expect.poll(() => editorText(two)).not.toContain("| a");
    await expect(panel(page)).toBeHidden();
    await expect(page.locator('#notice [data-kind="event"]')).toContainText("The table editor closed: the table is not in the note any more");
  } finally {
    await other.close();
  }
});

test("typing in a cell while another page types above the table: no key is lost, the caret stays", async ({ page, browser }, info) => {
  desktop(info);
  const name = nameOf(info, "te-typing");
  writeDoc(name, PIPE);
  await openDoc(page, name, PIPE);
  await cursorAt(page, "| c");
  await openByKey(page);
  const other = await newContext(browser);
  const two = await other.newPage();
  try {
    await openDoc(two, name, PIPE);
    await cursorAt(two, "Before.");
    await cell(page, 2, 1).click();
    await page.keyboard.press("Enter");
    const area = page.locator("#table-editor textarea.te-area");
    await expect(area).toBeFocused();
    await page.keyboard.type("<>");
    await page.keyboard.press("ArrowLeft");
    // (the text area is the same one throughout: a composition of an input
    // method in it goes on)
    await area.evaluate((a) => ((a as unknown as { mark: number }).mark = 1));
    const typed = "abcdefghijklmnopqrstuvwxyz".repeat(3);
    const more = " and more words of another page".repeat(3);
    await Promise.all([page.keyboard.type(typed, { delay: 15 }), two.keyboard.type(more, { delay: 12 })]);
    await expect(area).toBeFocused();
    await expect(area).toHaveValue(`f<${typed}>`);
    expect(await area.evaluate((a) => (a as unknown as { mark?: number }).mark)).toBe(1);
    // a row added above it by the other page's grid: drawn anew, the focus
    // kept, and what is typed goes to the cell, a row further on now
    await cursorAt(two, "| c");
    await openByKey(two);
    await two.keyboard.press(`${await secondary(two)}+Enter`);
    await expect.poll(() => grid(page).locator("tr").count()).toBe(4);
    await expect(area).toBeFocused();
    await page.keyboard.type("!");
    const cells = (own: string) => (t: TableRead) => expect(texts(t)).toEqual(["a", "b", "c", "d", "", "", "e", own]);
    await expectTable(page, name, cells(`f<${typed}!>`));
    // its row taken away: nothing is written over another cell
    await cell(two, 3, 0).click();
    await two.keyboard.press(`${await secondary(two)}+Shift+k`);
    await expect(panel(page)).toBeHidden();
    await expect(page.locator('#notice [data-kind="event"]')).toContainText("the cell you were typing in is not in the table any more");
    await expectTable(page, name, (t) => expect(texts(t)).toEqual(["a", "b", "c", "d", "", ""]));
    await expect.poll(() => editorText(two)).toContain(`Before.${more}`);
  } finally {
    await other.close();
  }
});

test("a table in a list item keeps its place in the item", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-list");
  const text = "- an item\n\n  | a | b |\n  |---|---|\n  | c | d |\n\n- another\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await cursorAt(page, "| c");
  await openByKey(page);
  await page.keyboard.type("cc");
  await page.keyboard.press("Escape");
  await expectOnDisk(name, "- an item\n\n  | a  | b |\n  |----|---|\n  | cc | d |\n\n- another\n");
  await page.keyboard.press("Shift+ArrowRight");
  await tool(page, "Merge the selected cells").click();
  await expectTable(page, name, (t) => expect(spans(t)).toEqual(["0,0 1x1", "0,1 1x1", "1,0 1x2"]));
  await expect.poll(() => readDoc(name).toString()).toMatch(/^- an item\n\n  \+----\+---\+\n[^]*\n  \+--------\+\n\n- another\n$/);
});

test("the command list: opened by its key, narrowed by words, run by Enter; a table command without a key acts in the table editor", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-commands");
  writeDoc(name, GRID);
  await openDoc(page, name, GRID);
  await cursorAt(page, "| c");
  const s = await secondary(page);
  await page.keyboard.press(`${s}+Shift+P`);
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  const list = dialog.getByRole("listbox", { name: "Commands" });
  // every command by a name for people, keys beside those that have one
  const all = await list.locator("[role=option] .name").allTextContents();
  expect(all.length).toBeGreaterThan(80);
  expect(all.filter((t) => /^[a-z_]+\.[a-z_]+$/.test(t))).toEqual([]);
  await expect(list.locator("[role=option]", { hasText: "Open a file by name" }).locator(".keys")).toHaveText(s === "Meta" ? "Cmd-P" : "Ctrl-P");
  // narrowed, and run: the table editor opens at the cursor's cell
  await page.keyboard.type("table open");
  await expect(list.locator("[role=option]")).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(cell(page, 1, 0)).toBeFocused();
  // a command without a key, from the list while the grid is open
  await page.keyboard.press(`${s}+Shift+P`);
  await page.keyboard.type("insert column right");
  await expect(list.locator("[role=option]").first()).toContainText("Table: insert a column right");
  await page.keyboard.press("Enter");
  await expectTable(page, name, (t) => expect(texts(t)).toEqual(["a", "", "b", "c", "", "d", "e", "", "f"]));
  await expect(cell(page, 1, 1)).toBeFocused();
  // one that does nothing where it is says so
  await page.keyboard.press("Escape");
  await expect(panel(page)).toBeHidden();
  await cursorAt(page, "| a");
  await page.keyboard.press(`${s}+Shift+P`);
  await page.keyboard.type("merge");
  await page.keyboard.press("Enter");
  await expect(page.locator("#notice")).toContainText("acts in the table editor");
  // nothing matches
  await page.keyboard.press(`${s}+Shift+P`);
  await page.keyboard.type("zzzz");
  await expect(dialog.locator(".summary")).toHaveText("No command’s name holds those words.");
});

test("the grid's roles and names", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-a11y");
  writeDoc(name, GRID);
  await openDoc(page, name, GRID);
  await cursorAt(page, "| c");
  await openByKey(page);
  await expect(page.getByRole("region", { name: "Table editor" })).toBeVisible();
  await expect(page.getByRole("toolbar", { name: "The table’s commands" })).toBeVisible();
  await expect(grid(page)).toHaveAttribute("aria-multiselectable", "true");
  await expect(grid(page).getByRole("row")).toHaveCount(3);
  await expect(grid(page).getByRole("columnheader")).toHaveCount(2);
  await expect(grid(page).getByRole("gridcell")).toHaveCount(4);
  await expect(grid(page).getByRole("gridcell", { name: "c" })).toHaveAttribute("aria-selected", "true");
  // one cell is reached by Tab (the active one)
  await expect(panel(page).locator("[data-row][tabindex='0']")).toHaveCount(1);
  for (const label of ["Close the table editor (Escape)", "Undo", "Redo", "More of the table’s commands"]) {
    await expect(tool(page, label)).toBeVisible();
  }
  await page.keyboard.press("F2");
  await expect(page.getByRole("textbox", { name: "The text of the cell at row 2, column 1" })).toBeFocused();
});

test("a table of 200 rows by 8 columns: opening it and a cell's edit, timed", async ({ page }, info) => {
  desktop(info);
  test.setTimeout(90_000);
  const name = nameOf(info, "te-large");
  const w = 10;
  const border = (c: string) => `+${Array(8).fill(c.repeat(w)).join("+")}+`;
  const row = (r: number) => `|${Array.from({ length: 8 }, (_, c) => ` ${`r${r} c${c}`.padEnd(w - 1)}`).join("|")}|`;
  const lines = [border("-"), row(0), border("=")];
  for (let r = 1; r <= 200; r++) lines.push(row(r), border("-"));
  const text = `${lines.join("\n")}\n`;
  writeDoc(name, text);
  // (wide enough that a row's line does not wrap: Home is its start)
  await page.setViewportSize({ width: 2000, height: 900 });
  await page.goto(hrefOf(name));
  await expect(page.locator(".cm-content")).toContainText("r1 c0");
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
  const s = await secondary(page);
  await cursorAt(page, "r0 c0");
  // the spans of the table are there (the button shows)
  await expect(page.getByRole("button", { name: "Open the table editor" })).toHaveCount(1);
  // the times measured in the page: from the key's event to the grid
  // drawn whole, and to the text of the editor holding what was typed
  await page.evaluate(() => {
    const w = window as unknown as { probe: { key: number; want: string; at: number } };
    w.probe = { key: 0, want: "", at: 0 };
    document.addEventListener("keydown", (e) => (w.probe.key = e.timeStamp), true);
    const seen = () => {
      const p = w.probe;
      if (p.want === "") return;
      const done =
        p.want === "grid"
          ? document.querySelector('#table-editor [data-row="200"][data-col="7"]') !== null
          : (document.querySelector(".cm-content")?.textContent ?? "").includes(p.want);
      if (done) {
        p.at = performance.now() - p.key;
        p.want = "";
      }
    };
    new MutationObserver(seen).observe(document.body, { childList: true, subtree: true, characterData: true });
  });
  const measured = async (want: string, act: () => Promise<void>) => {
    await page.evaluate((want) => ((window as unknown as { probe: { want: string } }).probe.want = want), want);
    await act();
    await expect.poll(() => page.evaluate(() => (window as unknown as { probe: { want: string } }).probe.want)).toBe("");
    return page.evaluate(() => (window as unknown as { probe: { at: number } }).probe.at);
  };
  const opens: number[] = [];
  for (let i = 0; i < 5; i++) {
    opens.push(await measured("grid", () => page.keyboard.press(`${s}+Alt+Enter`)));
    await expect(cell(page, 0, 0)).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(panel(page)).toBeHidden();
  }
  await page.keyboard.press(`${s}+Alt+Enter`);
  await expect(cell(page, 0, 0)).toBeFocused();
  // a key typed in a cell, until the document has it (the core's edit
  // applied in the page), each key after the one before
  await page.keyboard.press("Enter");
  const edits: number[] = [];
  let typed = "r0 c0";
  for (const ch of "abcdefghij") {
    typed += ch;
    edits.push(await measured(`| ${typed} `, () => page.keyboard.type(ch)));
  }
  await page.keyboard.press("Escape");
  info.annotations.push({ type: "open 200x8 (ms)", description: summary(opens) });
  info.annotations.push({ type: "cell key 200x8 (ms)", description: summary(edits) });
  await expect.poll(async () => (await tableRead(page, name, "|") as TableRead).cells[0]?.text).toBe(typed);
});

test("on a phone: a tap selects a cell, a second tap edits it, Line in a cell, Extend and taps select cells to merge; a long press is the cell's menu; the line fits", async ({ page }, info) => {
  test.skip(info.project.name !== "iphone", "the phone's profile");
  const name = nameOf(info, "te-phone");
  writeDoc(name, PIPE);
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe(PIPE);
  // a tap in the table: the button at its corner
  await page.locator(".cm-content .cm-line").nth(4).tap();
  const button = page.getByRole("button", { name: "Open the table editor" });
  await expect(button).toBeVisible();
  await button.tap();
  await expect(panel(page)).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
  // the line fits the phone's width, Extend in it (touch), Line not yet
  const tools = panel(page).locator(".te-tools");
  expect(await tools.evaluate((e) => e.scrollWidth - e.clientWidth)).toBe(0);
  await expect(tool(page, "Extend the selection: taps add cells to it")).toBeVisible();
  await expect(tool(page, "A new line in the cell being edited (Option-Enter, Alt-Enter)")).toBeHidden();
  await cell(page, 2, 0).tap();
  await expect(cell(page, 2, 0)).toHaveAttribute("aria-selected", "true");
  await expect(panel(page).locator("textarea")).toHaveCount(0);
  await cell(page, 2, 0).tap();
  const area = panel(page).locator("textarea");
  await expect(area).toBeFocused();
  await page.keyboard.type("x");
  // a line, by the toolbar (no Option-Enter on a phone)
  await tool(page, "A new line in the cell being edited (Option-Enter, Alt-Enter)").tap();
  await page.keyboard.type("y");
  await expectTable(page, name, (t) => expect(texts(t)[4]).toBe("ex\ny"));
  // a tap elsewhere ends the edit; Extend, a tap: a rectangle, merged
  await cell(page, 1, 0).tap();
  await tool(page, "Extend the selection: taps add cells to it").tap();
  await cell(page, 1, 1).tap();
  await expect(cell(page, 1, 1)).toHaveAttribute("aria-selected", "true");
  await tool(page, "Merge the selected cells").tap();
  await expectTable(page, name, (t) => expect(spans(t)).toContain("1,0 1x2"));
  // a long press on a cell: its menu (the finger held, as WebKit tells it)
  await tool(page, "Extend the selection: taps add cells to it").tap();
  const box = (await cell(page, 2, 1).boundingBox())!;
  const at = { pointerType: "touch", isPrimary: true, bubbles: true, clientX: box.x + 5, clientY: box.y + 5 };
  await cell(page, 2, 1).dispatchEvent("pointerdown", at);
  await expect(menu(page)).toBeVisible();
  await cell(page, 2, 1).dispatchEvent("pointerup", at);
  await expect(cell(page, 2, 1)).toHaveAttribute("aria-selected", "true");
  await item(page, "Insert a row below").tap();
  await expectTable(page, name, (t) => expect(t.rows).toBe(4));
  await tool(page, "Close the table editor (Escape)").tap();
  await expect(panel(page)).toBeHidden();
});

test("on a phone: a quick double tap on a cell edits it, whether iOS tells it as two taps or as a tap and a double click", async ({ page }, info) => {
  test.skip(info.project.name !== "iphone", "the phone's profile");
  const name = nameOf(info, "te-phone-double");
  writeDoc(name, PIPE);
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe(PIPE);
  await page.locator(".cm-content .cm-line").nth(4).tap();
  await page.getByRole("button", { name: "Open the table editor" }).tap();
  await expect(panel(page)).toBeVisible();
  // Safari's double tap to zoom is off on the grid: its two taps are taps
  // (a pinch and a pan are left to the browser)
  expect(await panel(page).getByRole("grid").evaluate((e) => getComputedStyle(e).touchAction)).toBe("manipulation");
  // two taps at once on a cell not selected: edited
  await cell(page, 2, 1).tap();
  await cell(page, 2, 1).tap();
  await expect(panel(page).locator("textarea")).toBeFocused();
  await page.keyboard.type("1");
  await expectTable(page, name, (t) => expect(texts(t)[5]).toBe("f1"));
  // a tap and a double click (iOS's double tap with the second tap taken
  // by its gesture): edited, the focus given in the event's handler
  await cell(page, 1, 0).tap();
  await expect(cell(page, 1, 0)).toHaveAttribute("aria-selected", "true");
  await expect(panel(page).locator("textarea")).toHaveCount(0);
  await cell(page, 0, 1).dispatchEvent("dblclick");
  await expect(panel(page).locator("textarea")).toBeFocused();
  await expect(cell(page, 0, 1)).toHaveAttribute("aria-selected", "true");
  await page.keyboard.type("2");
  await expectTable(page, name, (t) => expect(texts(t)[1]).toBe("b2"));
  // a double click in the cell being edited is the text area's
  await panel(page).locator("textarea").dispatchEvent("dblclick");
  await expect(panel(page).locator("textarea")).toBeFocused();
  await expect(panel(page).locator("textarea")).toHaveValue("b2");
});

test("on a phone: a CSV file of 20,000 rows in the windowed grid, scrolled within the panel both ways, a cell far down tapped twice and typed in", async ({ page }, info) => {
  test.skip(info.project.name !== "iphone", "the phone's profile");
  const name = nameOf(info, "te-phone-csv").replace(/\.md$/, ".csv");
  const lines = [Array.from({ length: 12 }, (_, c) => `column ${c}`).join(",")];
  for (let r = 1; r < 20_000; r++) lines.push(Array.from({ length: 12 }, (_, c) => `r${r} c${c}`).join(","));
  const text = `${lines.join("\n")}\n`;
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(panel(page)).toBeVisible();
  await expect(cell(page, 0, 0)).toBeFocused();
  // nothing wider than the phone: the grid scrolls inside the panel
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
  const box = panel(page).locator(".te-scroll");
  const [wide, seen] = await box.evaluate((e) => [e.scrollWidth, e.clientWidth]);
  expect(wide).toBeGreaterThan(seen);
  expect(await panel(page).locator("tbody tr").count()).toBeLessThan(200);
  // scrolled down and sideways (as a finger does), a cell there tapped
  // twice: edited; the file changes in that cell only
  await box.evaluate((e) => {
    e.scrollTop = e.scrollHeight * 0.75;
    e.scrollLeft = e.scrollWidth - e.clientWidth;
  });
  const row = async () =>
    box.evaluate((e) => {
      const b = e.getBoundingClientRect();
      const y = b.top + b.height / 2;
      const tr = [...e.querySelectorAll("tbody tr")].find((t) => t.getBoundingClientRect().top <= y && t.getBoundingClientRect().bottom >= y);
      return tr === undefined ? -1 : Number(tr.getAttribute("aria-rowindex")) - 1;
    });
  await expect.poll(row).toBeGreaterThan(10_000);
  const r = await row();
  await cell(page, r, 11).tap();
  await expect(cell(page, r, 11)).toHaveAttribute("aria-selected", "true");
  await cell(page, r, 11).tap();
  await expect(panel(page).locator("textarea")).toBeFocused();
  await page.keyboard.type("!");
  const want = text.replace(`,r${r} c11\n`, `,r${r} c11!\n`);
  await expect.poll(() => readDoc(name).toString("utf8") === want, { timeout: 20_000 }).toBe(true);
});

test("Escape closes the editor wherever the focus is: after a button, a refusal, a click on its empty space or in the preview", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-escape");
  writeDoc(name, PIPE);
  await openDoc(page, name, PIPE);
  const s = await secondary(page);
  const actions: [string, () => Promise<unknown>][] = [
    ["a row below, by the menu", () => fromMenu(page, "Insert a row below")],
    ["the menu, closed by a click elsewhere", async () => {
      await tool(page, "More of the table’s commands").click();
      await panel(page).locator(".te-scroll").click({ position: { x: 5, y: 5 } });
      await expect(menu(page)).toBeHidden();
    }],
    ["an alignment, by the menu", () => fromMenu(page, "Align the column right")],
    // (nothing of the editor's to undo or redo: refused, in words)
    ["Undo refused", () => tool(page, "Undo").click()],
    ["Redo refused", () => tool(page, "Redo").click()],
    ["the panel's empty space", () => panel(page).locator(".te-scroll").click({ position: { x: 5, y: 5 } })],
    ["the preview", () => page.locator("#preview").click({ position: { x: 40, y: 40 } })],
  ];
  for (const [what, act] of actions) {
    await cursorAt(page, "| c");
    await openByKey(page);
    await act();
    // (the table's keys still act: the focus is the grid's)
    if (what === "a row below, by the menu") {
      await expectTable(page, name, (t) => expect(t.rows).toBe(4));
      await page.keyboard.press(`${s}+z`);
      await expectTable(page, name, (t) => expect(t.rows).toBe(3));
    }
    // a click in the preview: the focus comes back from its frame, and not
    // to the text under the panel (where the click moved its cursor)
    if (what === "the preview") await expect(cell(page, 1, 0)).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(panel(page), `closed by Escape after ${what}`).toBeHidden();
  }
});

test("undo and redo in the grid stop at the table as the editor opened it, in words; the key outside a table makes one, one step of undo", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-bounded");
  const text = "A paragraph\nof two lines.\n\nAfter.\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const s = await secondary(page);
  // the key outside a table: a new table after the paragraph (not inside
  // it), the grid on its first cell
  await cursorAt(page, "A para");
  await openByKey(page);
  await expect(cell(page, 0, 0)).toBeFocused();
  await expect.poll(() => editorText(page)).toMatch(/^A paragraph\nof two lines\.\n\n\+-----\+-----\+\n/);
  await page.keyboard.type("x");
  await page.keyboard.press("Enter");
  await expectTable(page, name, (t) => expect(texts(t)[0]).toBe("x"));
  // undo: the cell's text; again: nothing more, said, the editor open
  await tool(page, "Undo").click();
  await expectTable(page, name, (t) => expect(texts(t)[0]).toBe(""));
  await tool(page, "Undo").click();
  await expect(page.locator('#notice [data-kind="answer"]')).toContainText("Nothing more to undo in the table editor");
  await page.keyboard.press(`${s}+z`);
  await expect(panel(page)).toBeVisible();
  await expectTable(page, name, (t) => expect(t.cells.length).toBe(4));
  // redo: the text back; again: nothing more
  await tool(page, "Redo").click();
  await expectTable(page, name, (t) => expect(texts(t)[0]).toBe("x"));
  await tool(page, "Redo").click();
  await expect(page.locator("#notice")).toContainText("Nothing more to redo in the table editor");
  await expect(panel(page)).toBeVisible();
  // closed, the text's undo: the cell's text, then the table, one step
  await page.keyboard.press("Escape");
  await expect(panel(page)).toBeHidden();
  await expect(page.locator("body")).not.toHaveAttribute("data-table-editor-closing", "");
  await page.keyboard.press(`${s}+z`);
  await page.keyboard.press(`${s}+z`);
  await expect.poll(() => editorText(page)).toBe(text);
});

test("the key in code refuses in words; a new table by the command list goes after the paragraph; another note opening says why the editor closed", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-new");
  const other = nameOf(info, "te-new-other");
  const text = "```\ncode\n```\n\nOne line\nand another.\n";
  writeDoc(name, text);
  writeDoc(other, "Another note.\n");
  await openDoc(page, name, text);
  const s = await secondary(page);
  await cursorAt(page, "cod");
  await page.keyboard.press(`${s}+Alt+Enter`);
  await expect(page.locator("#notice")).toContainText("A table cannot be made in code");
  await expect(panel(page)).toBeHidden();
  // the command list's "insert a new table", the cursor on the
  // paragraph's first line: after its second
  await cursorAt(page, "One");
  await page.keyboard.press(`${s}+Shift+P`);
  await page.keyboard.type("insert a new table");
  await page.keyboard.press("Enter");
  await expect.poll(() => editorText(page)).toContain("One line\nand another.\n\n+-----+-----+");
  // the grid open, another note opened (as a link in the preview would)
  await openByKey(page);
  await page.evaluate((h) => (location.hash = h.slice(1)), hrefOf(other));
  await expect.poll(() => editorText(page)).toBe("Another note.\n");
  await expect(panel(page)).toBeHidden();
  // (the note typed in is kept: the other opens in a tab of its own)
  await expect(page.locator('#notice [data-kind="event"]')).toContainText("The table editor closed: another tab shown");
});

test("the preview: the caption below the table, the foot under a double rule", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-look");
  const text = "+---+---+\n| a | b |\n+===+===+\n| c | d |\n+===+===+\n| f | g |\n+===+===+\n\nTable: The caption\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const table = preview(page).locator("table");
  await expect(table.locator("tfoot td").first()).toHaveText("f");
  const look = await table.evaluate((t) => {
    const cap = t.querySelector("caption")!;
    const foot = t.querySelector("tfoot td")!;
    return {
      side: getComputedStyle(cap).captionSide,
      below: cap.getBoundingClientRect().top >= t.querySelector("tfoot")!.getBoundingClientRect().bottom - 1,
      rule: getComputedStyle(foot).borderTopStyle,
      body: getComputedStyle(t.querySelector("tbody td")!).borderTopStyle,
    };
  });
  expect(look).toEqual({ side: "bottom", below: true, rule: "double", body: "solid" });
});

test("the chrome: one line, at most 15% of the panel at 1280 by 720, never wrapping down to a phone's width", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-chrome");
  writeDoc(name, PIPE);
  // what is not the grid (its scrolled box, the caption in it) is chrome
  const measure = () =>
    panel(page).evaluate((p) => {
      const total = p.getBoundingClientRect();
      const grid = p.querySelector(".te-scroll")!.getBoundingClientRect();
      return { width: Math.round(total.width), panel: Math.round(total.height), chrome: Math.round(total.height - grid.height) };
    });
  const seen: string[] = [];
  for (const [w, h] of [
    [1440, 900],
    [1280, 720],
    [375, 667],
  ] as const) {
    await page.setViewportSize({ width: w, height: h });
    await openDoc(page, name, PIPE);
    await cursorAt(page, "| c");
    await openByKey(page);
    const m = await measure();
    const share = m.chrome / m.panel;
    seen.push(`${w}x${h}: panel ${m.width}x${m.panel}, chrome ${m.chrome} px (${Math.round(share * 100)}%)`);
    console.log(`chrome (${info.project.name}) ${seen.at(-1)}`);
    if (w === 1280) expect(share, seen.at(-1)).toBeLessThanOrEqual(0.15);
    // one line, all of it in view, Merge shown too (two cells selected)
    await page.keyboard.press("Shift+ArrowRight");
    await expect(tool(page, "Merge the selected cells")).toBeVisible();
    const line = await panel(page)
      .locator(".te-tools")
      .evaluate((t) => ({
        rows: new Set([...t.querySelectorAll("button")].filter((b) => b.offsetParent !== null).map((b) => Math.round(b.getBoundingClientRect().top))).size,
        overflow: t.scrollWidth - t.clientWidth,
      }));
    expect(line, `${w}: the line`).toEqual({ rows: 1, overflow: 0 });
    await page.keyboard.press("Escape");
    await expect(panel(page)).toBeHidden();
  }
  info.annotations.push({ type: "chrome", description: seen.join("; ") });
});

test("a formula in a cell being edited is drawn under the cell while the caret is in it", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-math");
  const text = "+-----------+---+\n| a         | b |\n+===========+===+\n| $x^2$ and | d |\n+-----------+---+\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await cursorAt(page, "| $x");
  await openByKey(page);
  const drawn = panel(page).locator(".pd-math-tip");
  await page.keyboard.press("Enter");
  await expect(panel(page).locator("textarea")).toBeFocused();
  // the caret at the text's end, past the formula: nothing drawn
  await expect(drawn).toHaveCount(0);
  // into the formula (before its closing `$`): drawn, under the cell
  for (let i = 0; i < 5; i++) await page.keyboard.press("ArrowLeft");
  await expect(drawn.locator("svg").first()).toBeVisible();
  const [tip, td] = [await drawn.boundingBox(), await cell(page, 1, 0).boundingBox()];
  expect(tip!.y).toBeGreaterThanOrEqual(td!.y + td!.height - 1);
  // typed in: drawn again as the text has it
  await page.keyboard.type("+1");
  await expectTable(page, name, (t) => expect(texts(t)[2]).toBe("$x^2+1$ and"));
  await expect(drawn.locator("svg").first()).toBeVisible();
  // out of it: gone; and when the edit ends
  await page.keyboard.press("End");
  await expect(drawn).toHaveCount(0);
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await expect(drawn).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(drawn).toHaveCount(0);
});

test("a block of cells pasted into a pipe table grows it, as one step of undo; a merged cell under it refuses", async ({ page }, info) => {
  desktop(info);
  const name = nameOf(info, "te-block");
  const text = "| a | b |\n|---|---|\n| 1 | 2 |\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await cursorAt(page, "| 1");
  await openByKey(page);
  const mod = await secondary(page);
  const paste = (data: string) =>
    page.evaluate((data) => {
      const dt = new DataTransfer();
      dt.setData("text/plain", data);
      const e = new Event("paste", { bubbles: true, cancelable: true });
      Object.defineProperty(e, "clipboardData", { value: dt });
      document.activeElement!.dispatchEvent(e);
    }, data);
  await cell(page, 1, 1).click();
  await paste("x|y\tz\nw\tv\n");
  await expectTable(page, name, (t) => expect(t.cells.map((c) => c.text)).toEqual(["a", "b", "", "1", "x\\|y", "z", "", "w", "v"]));
  await expect(panel(page).locator('[aria-selected="true"]')).toHaveCount(4);
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, text);

  // copied by the keys: a `|` is itself again
  await page.keyboard.press(`${mod}+Shift+z`);
  await expect(cell(page, 2, 2)).toHaveText("v");
  await cell(page, 0, 0).click();
  await cell(page, 1, 1).click();
  await page.keyboard.press("Shift+ArrowRight");
  await page.keyboard.press(`${mod}+c`);
  await cell(page, 2, 0).click();
  await page.keyboard.press(`${mod}+v`);
  await expectTable(page, name, (t) => expect(t.cells.map((c) => c.text)).toEqual(["a", "b", "", "1", "x\\|y", "z", "x\\|y", "z", "v"]));

  // a merged cell where the block would go
  await cell(page, 1, 0).click();
  await page.keyboard.press("Shift+ArrowRight");
  await fromMenu(page, "Merge the selected cells");
  await expect(cell(page, 1, 0)).toHaveAttribute("colspan", "2");
  // (a merge makes it a grid table: on the disk before it is read back)
  await expect.poll(() => readDoc(name).toString()).toContain("+====");
  const before = readDoc(name).toString();
  await cell(page, 0, 0).click();
  await paste("p\nq\n");
  await expect(page.locator("#notice")).toContainText("merged cell");
  expect(readDoc(name).toString()).toBe(before);
});

/** What a copy on the focused cell puts on the clipboard (an event made
 * in the page). */
const copied = (page: Page) =>
  page.evaluate(() => {
    const dt = new DataTransfer();
    const e = new Event("copy", { bubbles: true, cancelable: true });
    Object.defineProperty(e, "clipboardData", { value: dt });
    document.activeElement!.dispatchEvent(e);
    return dt.getData("text/plain");
  });

/** A paste on the focused cell. */
const pasted = (page: Page, text: string) =>
  page.evaluate((text) => {
    const dt = new DataTransfer();
    dt.setData("text/plain", text);
    const e = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(e, "clipboardData", { value: dt });
    document.activeElement!.dispatchEvent(e);
  }, text);

const onDisk = (name: string) => readDoc(name).toString("utf8").split("\n");
/** The cells of a pipe table's line, without their padding. */
const cellsOf = (line: string | undefined) => (line ?? "").split("|").slice(1, -1).map((c) => c.trim());

test("a pipe table of 1,500 rows draws the rows in view only; the keys, a selection, a block, rows moved and undo reach all of it", async ({ page }, info) => {
  desktop(info);
  test.setTimeout(90_000);
  const name = nameOf(info, "te-window");
  const row = (a: string, b: string) => `| ${a.padEnd(8)} | ${b.padStart(8)} |`;
  const lines = [row("a", "b"), "|----------|---------:|"];
  for (let r = 1; r < 1500; r++) lines.push(row(`r${r} x`, `r${r} y`));
  const text = `${lines.join("\n")}\n\n: The caption\n`;
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
  await page.locator(".cm-content .cm-line").first().click({ position: { x: 20, y: 8 } });
  await expect(page.getByRole("button", { name: "Open the table editor" })).toHaveCount(1);
  const s = await secondary(page);
  await openByKey(page);
  await expect(cell(page, 0, 0)).toBeFocused();
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "1500");
  const drawn = () => panel(page).locator("tbody tr").count();
  expect(await drawn()).toBeLessThan(300);
  // the alignment; the caption under the last row, reached from it
  expect(await cell(page, 1, 1).evaluate((e) => getComputedStyle(e).textAlign)).toBe("right");
  await page.keyboard.press(`${s}+End`);
  await expect(cell(page, 1499, 1)).toBeFocused();
  await expect(cell(page, 1499, 1)).toBeInViewport();
  await expect(cell(page, 1, 0)).toHaveCount(0);
  await expect(cell(page, 0, 0)).toBeInViewport();
  await page.keyboard.press("ArrowDown");
  const caption = page.getByRole("textbox", { name: "The table’s caption" });
  await expect(caption).toBeFocused();
  await expect(caption).toHaveValue("The caption");
  const [last, under] = [await cell(page, 1499, 1).boundingBox(), await caption.boundingBox()];
  expect(under!.y).toBeGreaterThanOrEqual(last!.y + last!.height - 1);
  await page.keyboard.press("Escape");
  await expect(cell(page, 1499, 1)).toBeFocused();
  // typed in the last row, and Enter, Tab past the end: a new row
  await page.keyboard.type("end");
  await page.keyboard.press("Tab");
  await expect(cell(page, 1500, 0)).toBeFocused();
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "1501");
  await expect.poll(() => cellsOf(onDisk(name)[1500])).toEqual(["r1499 x", "end"]);
  await page.keyboard.press(`${s}+z`);
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "1500");
  // a selection past what is drawn, copied whole
  await page.keyboard.press(`${s}+Home`);
  await expect(cell(page, 0, 0)).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press(`${s}+Shift+End`);
  await expect(cell(page, 1499, 1)).toBeFocused();
  await expect(cell(page, 1400 + 90, 0)).toHaveAttribute("aria-selected", "true");
  const block = (await copied(page)).trimEnd().split(/\r?\n/);
  expect(block).toHaveLength(1499);
  expect(block[0]).toBe("r1 x\tr1 y");
  expect(block[1498]).toBe("r1499 x\tend");
  // scrolled by the wheel's way: the rows there drawn, the head kept
  const box = panel(page).locator(".te-scroll");
  await box.evaluate((e) => (e.scrollTop = e.scrollHeight / 2));
  await expect(cell(page, 750, 0)).toBeAttached();
  await expect(cell(page, 0, 0)).toBeInViewport();
  expect(await drawn()).toBeLessThan(300);
  // a block pasted, a row inserted, moved and deleted there
  await cell(page, 750, 0).click();
  await pasted(page, "p1\tp2\r\np3\tp4\r\n");
  await expect.poll(() => onDisk(name).slice(751, 753).map(cellsOf)).toEqual([["p1", "p2"], ["p3", "p4"]]);
  await expect(panel(page).locator('[aria-selected="true"]')).toHaveCount(4);
  await cell(page, 752, 0).click();
  await page.keyboard.press(`${s}+Enter`);
  await expect(cell(page, 753, 0)).toBeFocused();
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "1501");
  await page.keyboard.type("new");
  await page.keyboard.press("Escape");
  await expect.poll(() => cellsOf(onDisk(name)[754])).toEqual(["new", ""]);
  await fromMenu(page, "Move the row up");
  await expect.poll(() => cellsOf(onDisk(name)[753])).toEqual(["new", ""]);
  await expect(cell(page, 752, 0)).toBeFocused();
  await fromMenu(page, "Delete the row");
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "1500");
  // undone to the table as it was opened
  for (let i = 0; i < 12; i++) await page.keyboard.press(`${s}+z`);
  await expect.poll(() => onDisk(name).join("\n")).toBe(text);
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "1500");
  await page.keyboard.press("Escape");
  await expect(panel(page)).toBeHidden();
});

test("a grid table of many cells: two head rows kept at the top, a row's lines, a merge across columns, the foot; a merge across rows draws it whole", async ({ page }, info) => {
  desktop(info);
  test.setTimeout(90_000);
  const name = nameOf(info, "te-window-grid");
  const border = (c = "-") => `+${Array(4).fill(c.repeat(8)).join("+")}+`;
  const row = (words: string[]) => `|${words.map((w) => ` ${w.padEnd(7)}`).join("|")}|`;
  const at = (r: number) => Array.from({ length: 4 }, (_, c) => `${r}-${c}`);
  const lines = [border(), row(at(0)), border(), row(at(1)), border("=")];
  for (let r = 2; r < 600; r++) {
    if (r === 300) lines.push(`|${` ${r}-0`.padEnd(17)}|${[2, 3].map((c) => ` ${r}-${c}`.padEnd(8)).join("|")}|`);
    else lines.push(row(at(r)));
    if (r === 200) lines.push(row(["more", "", "", ""]));
    lines.push(border(r >= 598 ? "=" : "-"));
  }
  writeDoc(name, `${lines.join("\n")}\n`);
  await page.goto(hrefOf(name));
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
  await page.locator(".cm-content .cm-line").nth(1).click({ position: { x: 20, y: 8 } });
  await expect(page.getByRole("button", { name: "Open the table editor" })).toHaveCount(1);
  const s = await secondary(page);
  await openByKey(page);
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "600");
  const drawn = () => panel(page).locator("[role=row]").count();
  expect(await drawn()).toBeLessThan(300);
  await page.keyboard.press(`${s}+End`);
  await expect(cell(page, 599, 3)).toBeFocused();
  await expect(panel(page).locator("tfoot [data-row]")).toHaveCount(4);
  // both head rows, one under the other
  const [h0, h1] = [await cell(page, 0, 0).boundingBox(), await cell(page, 1, 0).boundingBox()];
  await expect(cell(page, 1, 0)).toBeInViewport();
  expect(Math.abs(h1!.y - (h0!.y + h0!.height))).toBeLessThan(3);
  const box = panel(page).locator(".te-scroll");
  const to = async (r: number) => {
    await box.evaluate((e, f) => (e.scrollTop = e.scrollHeight * f - e.clientHeight / 2), r / 600);
    await expect(cell(page, r, 0)).toBeInViewport();
  };
  await to(300);
  const wide = (await cell(page, 300, 0).boundingBox())!.width;
  expect(wide).toBeCloseTo((await cell(page, 301, 0).boundingBox())!.width + (await cell(page, 301, 1).boundingBox())!.width, -1);
  await to(200);
  expect((await cell(page, 200, 0).boundingBox())!.height).toBeGreaterThan((await cell(page, 201, 0).boundingBox())!.height * 1.4);
  // cells merged across rows: all of it drawn
  await cell(page, 201, 1).click();
  await page.keyboard.press("Shift+ArrowDown");
  await tool(page, "Merge the selected cells").click();
  await expect(cell(page, 201, 1)).toHaveAttribute("rowspan", "2");
  expect(await drawn()).toBe(600);
  await expect(cell(page, 201, 1)).toBeInViewport();
  await page.keyboard.press(`${s}+z`);
  await expect.poll(drawn).toBeLessThan(300);
});

// By hand (TABLE_MEASURE=1 scripts/e2e tests/tableeditor.spec.ts -g "by
// hand"): a note's pipe tables up to the limit (DESIGN, "A windowed
// grid"). TABLE_MEASURE may name the sizes, as ROWSxCOLUMNS
// separated by commas. Each time is from the key's event until the page has
// drawn what it did (the frame after it), or the document has it.
test("by hand: a note's large pipe tables, opened, typed in and moved through (recorded, not asserted)", async ({ page }, info) => {
  const asked = process.env["TABLE_MEASURE"] ?? "";
  test.skip(asked === "" || info.project.name === "iphone", "a measurement, run by hand: TABLE_MEASURE=1 scripts/e2e tests/tableeditor.spec.ts");
  test.setTimeout(1_200_000);
  await page.setViewportSize({ width: 1440, height: 900 });
  const s = await secondary(page);
  for (const size of (asked === "1" ? "200x2,1000x2,2500x2,2500x4,5000x2" : asked).split(",")) {
    const [rows, cols] = size.split("x").map(Number) as [number, number];
    const name = nameOf(info, `te-measure-${size}`);
    const row = (cells: string[]) => `| ${cells.map((c) => c.padEnd(16)).join(" | ")} |`;
    const lines = [row(Array.from({ length: cols }, (_, c) => `head ${c}`)), `|${Array(cols).fill("-".repeat(18)).join("|")}|`];
    for (let r = 1; r < rows; r++) lines.push(row(Array.from({ length: cols }, (_, c) => `r${r} c${c}`)));
    writeDoc(name, `${lines.join("\n")}\n`);
    await page.goto(hrefOf(name));
    await expect(page.locator(".cm-content")).toContainText("r1 c0");
    await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
    await page.locator(".cm-content .cm-line").first().click({ position: { x: 20, y: 8 } });
    await expect(page.getByRole("button", { name: "Open the table editor" })).toHaveCount(1);
    await page.evaluate(() => {
      const w = window as unknown as { probe: { key: number; want: string; at: number } };
      w.probe = { key: 0, want: "", at: 0 };
      document.addEventListener("keydown", (e) => (w.probe.key = e.timeStamp), true);
      const seen = () => {
        const p = w.probe;
        const [what, arg] = p.want.split("|") as [string, string];
        const active = document.activeElement;
        const done =
          what === "focus"
            ? active?.matches(arg) === true
            : what === "area"
              ? active instanceof HTMLTextAreaElement && active.value === arg
              : what === "text" && (document.querySelector(".cm-content")?.textContent ?? "").includes(arg);
        if (!done) return;
        p.want = "";
        requestAnimationFrame(() => setTimeout(() => (p.at = performance.now() - p.key), 0));
      };
      new MutationObserver(seen).observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true });
      for (const name of ["focusin", "input"]) document.addEventListener(name, seen, true);
    });
    type Probe = { probe: { want: string; at: number } };
    const measured = async (want: string, act: () => Promise<void>) => {
      await page.evaluate((want) => Object.assign((window as unknown as Probe).probe, { want, at: 0 }), want);
      await act();
      await expect.poll(() => page.evaluate(() => (window as unknown as Probe).probe.at), { message: want, timeout: 30_000 }).toBeGreaterThan(0);
      const at = await page.evaluate(() => (window as unknown as Probe).probe.at);
      // (what the key left to do, the grid drawn again or a save, is over)
      await page.waitForTimeout(300);
      return at;
    };
    const at = (r: number, c: number) => `focus|#table-editor [data-row="${r}"][data-col="${c}"]`;
    const opens: number[] = [];
    for (let i = 0; i < 5; i++) {
      if (i > 0) {
        await page.keyboard.press("Escape");
        await expect(panel(page)).toBeHidden();
        await page.waitForTimeout(300);
      }
      opens.push(await measured(at(0, 0), () => page.keyboard.press(`${s}+Alt+Enter`)));
    }
    // the next row, by the arrow
    const arrows: number[] = [];
    for (let r = 1; r <= 8; r++) arrows.push(await measured(at(r, 0), () => page.keyboard.press("ArrowDown")));
    // the same held down, 30 at a key's repeat: how far the last is behind
    const held = await measured(at(38, 0), async () => {
      for (let i = 0; i < 30; i++) {
        await page.keyboard.down("ArrowDown");
        await page.waitForTimeout(30);
      }
      await page.keyboard.up("ArrowDown");
    });
    await page.keyboard.press(`${s}+Home`);
    await expect(cell(page, 0, 0)).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    // keys in a cell that stay in its column's width, then past it: until
    // the cell shows them, and until the text has them
    let typed = "r1 c0";
    const keys: Record<string, number[]> = { shown: [], text: [], "wider, shown": [], "wider, text": [] };
    for (const [kind, letters] of [["", "abcdefg"], ["wider, ", "hijklmnopqrs"]] as const) {
      for (let i = 0; i < letters.length; i++) {
        typed += letters[i]!;
        const which = i % 2 === 0 ? "shown" : "text";
        keys[kind + which]!.push(await measured(which === "shown" ? `area|${typed}` : `text|${typed}`, () => page.keyboard.type(letters[i]!)));
      }
    }
    // Enter: the next row, what was typed written and the grid drawn again
    // behind it; the cell typed in next, until its letter is shown
    const enters: number[] = [];
    const after: number[] = [];
    for (let r = 2; r <= 6; r++) {
      enters.push(await measured(at(r, 0), () => page.keyboard.press("Enter")));
      after.push(
        await measured("area|xy", async () => {
          await page.keyboard.press("x");
          await page.keyboard.press("Enter");
          await page.keyboard.press("ArrowUp");
          await page.keyboard.press("x");
          await page.keyboard.press("y");
        }),
      );
    }
    await page.keyboard.press("Escape");
    const words = `open ${summary(opens)}; arrow ${summary(arrows)}; the last of 30 held ${Math.round(held)}; key ${Object.entries(keys).map(([k, v]) => `${k} ${summary(v)}`).join("; ")}; Enter ${summary(enters)}; x after moves ${summary(after)}`;
    console.log(`table (${info.project.name}) ${size}: ${words}`);
    info.annotations.push({ type: `table ${size} (ms)`, description: words });
  }
});

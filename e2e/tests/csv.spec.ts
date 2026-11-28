// CSV and TSV files in the table editor (DESIGN, "CSV files in the table
// editor"; the core's csv.rs, grid.ts in its CSV mode): a `.csv` opens in
// the grid; an edit changes on disk the cells it touches and nothing else
// (a cell's own quoting, the file's line endings); rows and columns
// added, removed and moved; undo; "Show as text" and back; a `.tsv`; the
// file changed from outside while the grid is open; a file over the bound
// opened as text with one quiet message; and how large files open and
// edit (recorded, not asserted). The judge is the file's bytes.

import { expect, type Page, type TestInfo } from "@playwright/test";

import { editorText, expectOnDisk, hrefOf, summary, test, writeDoc } from "./helpers";

function nameOf(info: TestInfo, stem: string, ext = "csv"): string {
  return `t/${info.project.name}-${stem}${info.repeatEachIndex > 0 ? `-${info.repeatEachIndex}` : ""}.${ext}`;
}

async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

const panel = (page: Page) => page.locator("#table-editor");
const cell = (page: Page, r: number, c: number) => page.locator(`#table-editor [data-row="${r}"][data-col="${c}"]`);
const tool = (page: Page, name: string) => panel(page).getByRole("button", { name, exact: true });
const menu = (page: Page) => page.getByRole("menu", { name: "The table's commands" });
const item = (page: Page, label: string) => menu(page).locator("[role^=menuitem]").filter({ has: page.locator(".label").getByText(label, { exact: true }) });
const shown = (page: Page) => panel(page).locator("[data-row]").allTextContents();
const answer = (page: Page) => page.locator('#notice [data-kind="answer"]');

/** A command chosen in the line's "⋯" menu, on the active cell. */
async function fromMenu(page: Page, label: string): Promise<void> {
  await tool(page, "More of the table's commands").click();
  await expect(menu(page)).toBeVisible();
  await item(page, label).click();
  await expect(menu(page)).toBeHidden();
}

/** Opens a CSV file: its grid, the first cell selected. */
async function openCsv(page: Page, name: string): Promise<void> {
  await page.goto(hrefOf(name));
  await expect(panel(page)).toBeVisible();
  await expect(cell(page, 0, 0)).toBeFocused();
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

/** Types `text` over a cell (its text replaced, as a spreadsheet's). */
async function typeOver(page: Page, r: number, c: number, text: string): Promise<void> {
  await cell(page, r, c).click();
  await expect(cell(page, r, c)).toBeFocused();
  await page.keyboard.type(text);
  await page.keyboard.press("Enter");
}

const PEOPLE = 'name,note,age\r\n"Ann","x, y",34\r\nBob,plain,27\r\n';

test("a CSV opens in the grid, the first row its head; a cell edited changes that cell on disk and nothing else; a value that needs quotes gets them", async ({ page }, info) => {
  const name = nameOf(info, "csv-edit");
  writeDoc(name, PEOPLE);
  await openCsv(page, name);
  expect(await shown(page)).toEqual(["name", "note", "age", "Ann", "x, y", "34", "Bob", "plain", "27"]);
  await expect(cell(page, 0, 0)).toHaveAttribute("role", "columnheader");
  await expect(cell(page, 1, 0)).toHaveAttribute("role", "gridcell");
  // no preview: the right side is closed, the grid is the view
  await expect(page.locator("#preview")).toBeHidden();
  // no caption, no Close: "Show as text" in its place
  await expect(panel(page).locator(".te-caption")).toBeHidden();
  await expect(tool(page, "Show as text (Escape)")).toBeVisible();
  await expect(tool(page, "Close the table editor (Escape)")).toBeHidden();
  await typeOver(page, 2, 1, "said \"hi\", twice");
  await expectOnDisk(name, 'name,note,age\r\n"Ann","x, y",34\r\nBob,"said ""hi"", twice",27\r\n');
  await expect(cell(page, 2, 1)).toHaveText('said "hi", twice');
  // a quoted cell keeps its quotes while it is not touched; one set to a
  // value that needs none loses them
  await typeOver(page, 1, 0, "Anne");
  await expectOnDisk(name, 'name,note,age\r\nAnne,"x, y",34\r\nBob,"said ""hi"", twice",27\r\n');
  // a line in a cell (Alt-Enter): quoted, the file's line ending in it
  await cell(page, 2, 2).click();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Alt+Enter");
  await page.keyboard.type("y");
  await page.keyboard.press("Enter");
  await expectOnDisk(name, 'name,note,age\r\nAnne,"x, y",34\r\nBob,"said ""hi"", twice","27\r\ny"\r\n');
});

test("rows and columns added, removed and moved change those rows' and cells' text only; what a CSV has not is not offered; undo walks back", async ({ page }, info) => {
  const name = nameOf(info, "csv-rows");
  const text = 'h1,h2,h3\n"a",b,c\nd,e\n';
  writeDoc(name, text);
  await openCsv(page, name);
  // a short row is shown with an empty cell
  expect(await shown(page)).toEqual(["h1", "h2", "h3", "a", "b", "c", "d", "e", ""]);
  // the menu: rows and columns only
  await cell(page, 1, 0).click();
  await tool(page, "More of the table's commands").click();
  await expect(menu(page)).toBeVisible();
  const labels = await menu(page).locator(".label").allTextContents();
  expect(labels).toContain("Insert a row below");
  for (const absent of ["Merge the selected cells", "Align the column left", "Make the row a head row"]) expect(labels).not.toContain(absent);
  await page.keyboard.press("Escape");
  await expect(menu(page)).toBeHidden();
  await expect(panel(page)).toBeVisible();
  await fromMenu(page, "Insert a row below");
  await expectOnDisk(name, 'h1,h2,h3\n"a",b,c\n,,\nd,e\n');
  await fromMenu(page, "Delete the row");
  await expectOnDisk(name, 'h1,h2,h3\n"a",b,c\nd,e\n');
  await cell(page, 1, 0).click();
  await fromMenu(page, "Move the row down");
  await expectOnDisk(name, 'h1,h2,h3\nd,e\n"a",b,c\n');
  // a row moves across the head (the head is the first row)
  await cell(page, 1, 0).click();
  await fromMenu(page, "Move the row up");
  await expectOnDisk(name, 'd,e\nh1,h2,h3\n"a",b,c\n');
  await expect(cell(page, 0, 0)).toHaveText("d");
  await cell(page, 0, 1).click();
  await fromMenu(page, "Insert a column left");
  await expectOnDisk(name, 'd,,e\nh1,,h2,h3\n"a",,b,c\n');
  await fromMenu(page, "Delete the column");
  await expectOnDisk(name, 'd,e\nh1,h2,h3\n"a",b,c\n');
  await cell(page, 0, 1).click();
  // (into the short row's missing cell: padded)
  await fromMenu(page, "Move the column right");
  await expectOnDisk(name, 'd,,e\nh1,h3,h2\n"a",c,b\n');
  // the text's keys for the table's commands act in the grid too
  const s = await secondary(page);
  await cell(page, 2, 0).click();
  await page.keyboard.press(`${s}+Enter`);
  await expectOnDisk(name, 'd,,e\nh1,h3,h2\n"a",c,b\n,,\n');
  // undo, one operation at a time, as far back as the file was opened
  await page.keyboard.press(`${s}+z`);
  await expectOnDisk(name, 'd,,e\nh1,h3,h2\n"a",c,b\n');
  await tool(page, "Undo").click();
  await expectOnDisk(name, 'd,e\nh1,h2,h3\n"a",b,c\n');
  for (let i = 0; i < 6; i++) await tool(page, "Undo").click();
  await expectOnDisk(name, text);
  await expect.poll(() => shown(page)).toEqual(["h1", "h2", "h3", "a", "b", "c", "d", "e", ""]);
  await tool(page, "Undo").click();
  await expect(answer(page)).toContainText("Nothing more to undo.");
  await tool(page, "Redo").click();
  await expectOnDisk(name, 'h1,h2,h3\n"a",b,c\n,,\nd,e\n');
});

test("Show as text and back: Escape and the button to the text, the cursor in the cell; the button and the key to the grid; typed text is the file's", async ({ page }, info) => {
  const name = nameOf(info, "csv-views");
  writeDoc(name, "a,b\n1,2\n");
  await openCsv(page, name);
  await cell(page, 1, 1).click();
  await tool(page, "Show as text (Escape)").click();
  await expect(panel(page)).toBeHidden();
  await expect(page.locator(".cm-content")).toBeFocused();
  // the text, uncoloured, with line numbers; the cursor at the cell's end
  await expect(page.locator(".cm-lineNumbers")).toBeVisible();
  await expect(page.locator("body")).not.toHaveAttribute("data-table-editor-closing", "");
  await page.keyboard.type("0");
  await expect.poll(() => editorText(page)).toBe("a,b\n1,20\n");
  await expectOnDisk(name, "a,b\n1,20\n");
  // back: the button after the first line, on the cursor's cell
  await page.getByRole("button", { name: "Show as table" }).click();
  await expect(panel(page)).toBeVisible();
  await expect(cell(page, 1, 1)).toBeFocused();
  await expect(cell(page, 1, 1)).toHaveText("20");
  await page.keyboard.press("Escape");
  await expect(panel(page)).toBeHidden();
  const s = await secondary(page);
  await page.keyboard.press(`${s}+Alt+Enter`);
  await expect(panel(page)).toBeVisible();
  // the command list names the other view
  await page.keyboard.press("Escape");
  await expect(panel(page)).toBeHidden();
});

test("a TSV: tabs, no quoting; a tab or a line in a cell refused in words", async ({ page }, info) => {
  const name = nameOf(info, "tsv", "tsv");
  writeDoc(name, 'a\tb\n"q"\t2\n');
  await openCsv(page, name);
  expect(await shown(page)).toEqual(["a", "b", '"q"', "2"]);
  await typeOver(page, 1, 1, 'x, "y"');
  await expectOnDisk(name, 'a\tb\n"q"\tx, "y"\n');
  await cell(page, 1, 0).click();
  await page.keyboard.press("Enter");
  await page.keyboard.press("Alt+Enter");
  await expect(answer(page)).toContainText("A cell of a TSV file cannot hold a tab or a line break");
  await page.keyboard.press("Escape");
  await expectOnDisk(name, 'a\tb\n"q"\tx, "y"\n');
});

test("the file changed by another program while the grid is open: the grid follows, typing after it merged", async ({ page }, info) => {
  const name = nameOf(info, "csv-outside");
  writeDoc(name, "a,b\n1,2\n3,4\n");
  await openCsv(page, name);
  writeDoc(name, "a,b\n1,2\n3,FOUR\n5,6\n");
  await expect(cell(page, 2, 1)).toHaveText("FOUR");
  await expect(cell(page, 3, 0)).toHaveText("5");
  await typeOver(page, 1, 0, "one");
  await expectOnDisk(name, "a,b\none,2\n3,FOUR\n5,6\n");
});

test("a file over the bound opens as text with one quiet message; Show as table refused in the same words", async ({ page }, info) => {
  const name = nameOf(info, "csv-large");
  const rows = ["n,v"];
  for (let i = 0; i < 5000; i++) rows.push(`${i},x`);
  writeDoc(name, `${rows.join("\n")}\n`);
  await page.goto(hrefOf(name));
  await expect(page.locator(".cm-content")).toContainText("0,x");
  await expect(answer(page)).toContainText("This file is too large for the table (5001 rows");
  await expect(panel(page)).toBeHidden();
  await expect(page.locator('#notice [data-kind="event"]')).toHaveCount(0);
  await page.getByRole("button", { name: "Show as table" }).click();
  await expect(answer(page)).toContainText("it is shown as text");
  await expect(panel(page)).toBeHidden();
});

test("how large files open and edit in the grid (recorded, not asserted)", async ({ page }, info) => {
  test.setTimeout(240_000);
  await page.setViewportSize({ width: 1440, height: 900 });
  const s = await secondary(page);
  // (three rows fewer than the bound: the three rows inserted below
  // stay within it, past which the grid goes to the text)
  for (const [rows, cols] of [
    [997, 10],
    [4997, 2],
    [247, 40],
  ] as const) {
    const name = nameOf(info, `csv-size-${rows}x${cols}`);
    const lines = [Array.from({ length: cols }, (_, c) => `head ${c}`).join(",")];
    for (let r = 1; r < rows; r++) lines.push(Array.from({ length: cols }, (_, c) => `r${r} c${c}`).join(","));
    writeDoc(name, `${lines.join("\n")}\n`);
    const last = `#table-editor [data-row="${rows - 1}"][data-col="${cols - 1}"]`;
    const started = Date.now();
    await page.goto(hrefOf(name));
    await expect(page.locator(last)).toHaveCount(1, { timeout: 60_000 });
    const first = Date.now() - started;
    await expect(cell(page, 0, 0)).toBeFocused();
    await page.evaluate(() => {
      const w = window as unknown as { probe: { key: number; want: string; at: number } };
      w.probe = { key: 0, want: "", at: 0 };
      document.addEventListener("keydown", (e) => (w.probe.key = e.timeStamp), true);
      const seen = () => {
        const p = w.probe;
        if (p.want === "") return;
        const [what, arg] = p.want.split("|") as [string, string];
        const done =
          what === "grid"
            ? document.querySelector(arg) !== null
            : what === "rows"
              ? document.querySelectorAll("#table-editor tr").length === Number(arg)
              : (document.querySelector(".cm-content")?.textContent ?? "").includes(arg);
        if (done) {
          p.at = performance.now() - p.key;
          p.want = "";
        }
      };
      new MutationObserver(seen).observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true });
    });
    const measured = async (want: string, act: () => Promise<void>) => {
      await page.evaluate((want) => ((window as unknown as { probe: { want: string } }).probe.want = want), want);
      await act();
      await expect.poll(() => page.evaluate(() => (window as unknown as { probe: { want: string } }).probe.want), { timeout: 30_000 }).toBe("");
      return page.evaluate(() => (window as unknown as { probe: { at: number } }).probe.at);
    };
    // the grid opened again from the text (Escape, then the key)
    const opens: number[] = [];
    for (let i = 0; i < 3; i++) {
      await page.keyboard.press("Escape");
      await expect(panel(page)).toBeHidden();
      opens.push(await measured(`grid|${last}`, () => page.keyboard.press(`${s}+Alt+Enter`)));
      await expect(cell(page, 0, 0)).toBeFocused();
    }
    // a row inserted (the grid drawn again whole)
    const ops: number[] = [];
    for (let i = 0; i < 3; i++) ops.push(await measured(`rows|${rows + i + 1}`, () => page.keyboard.press(`${s}+Enter`)));
    // a key typed in a cell, until the document has it
    await cell(page, 0, 0).click();
    await page.keyboard.press("Enter");
    const keys: number[] = [];
    let typed = "head 0";
    for (const ch of "abcdef") {
      typed += ch;
      keys.push(await measured(`text|${typed},`, () => page.keyboard.type(ch)));
    }
    await page.keyboard.press("Escape");
    const words = `${rows}x${cols}: first open ${first} ms; open ${summary(opens)}; row inserted ${summary(ops)}; cell key ${summary(keys)}`;
    console.log(`csv (${info.project.name}) ${words}`);
    info.annotations.push({ type: `csv ${rows}x${cols}`, description: words });
  }
});

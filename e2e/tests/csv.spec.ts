// CSV and TSV files in the table editor (DESIGN, "CSV files in the table
// editor"; the core's csv.rs, grid.ts in its CSV mode): a `.csv` opens in
// the grid; an edit changes on disk the cells it touches and nothing else
// (a cell's own quoting, the file's line endings); rows and columns
// added, removed and moved; undo; "Show as text" and back; a `.tsv`; the
// file changed from outside while the grid is open; a large file in the
// windowed grid (DESIGN, "A windowed grid": 200,000 rows, the end reached
// by the keys, a selection of a hundred rows, Tab and undo past what is
// drawn); a file over the bound opened as text with one quiet message;
// and, with CSV_MEASURE set, how large files open and edit (recorded, not
// asserted). The judge is the file's bytes.

import { expect, type Page, type TestInfo } from "@playwright/test";

import { editorText, expectOnDisk, hrefOf, readDoc, summary, test, writeDoc } from "./helpers";

function nameOf(info: TestInfo, stem: string, ext = "csv"): string {
  return `t/${info.project.name}-${stem}${info.repeatEachIndex > 0 ? `-${info.repeatEachIndex}` : ""}.${ext}`;
}

async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

const panel = (page: Page) => page.locator("#table-editor");
const cell = (page: Page, r: number, c: number) => page.locator(`#table-editor [data-row="${r}"][data-col="${c}"]`);
const tool = (page: Page, name: string) => panel(page).getByRole("button", { name, exact: true });
const menu = (page: Page) => page.getByRole("menu", { name: "The table’s commands" });
const item = (page: Page, label: string) => menu(page).locator("[role^=menuitem]").filter({ has: page.locator(".label").getByText(label, { exact: true }) });
const shown = (page: Page) => panel(page).locator("[data-row]").allTextContents();
const answer = (page: Page) => page.locator('#notice [data-kind="answer"]');

/** A command chosen in the line's "⋯" menu, on the active cell. */
async function fromMenu(page: Page, label: string): Promise<void> {
  await tool(page, "More of the table’s commands").click();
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
  await tool(page, "More of the table’s commands").click();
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

/** A CSV file of `rows` rows (its head the first): an id, a name and a
 * quoted note with a comma. */
function bigCsv(rows: number): string {
  const lines = ["id,name,note"];
  for (let i = 1; i < rows; i++) lines.push(`${i},name ${i},"note, ${i}"`);
  return `${lines.join("\n")}\n`;
}

/** Waits until a large file holds `want` (compared as text, not hex). */
async function expectText(name: string, want: string): Promise<void> {
  await expect.poll(() => readDoc(name).toString("utf8") === want, { message: `${name} on disk`, timeout: 20_000 }).toBe(true);
}

test("the file changed by another program while a cell is typed in: the focus and the caret stay, rows added above or below", async ({ page }, info) => {
  const name = nameOf(info, "csv-typing");
  writeDoc(name, "a,b\n1,2\n3,4\n");
  await openCsv(page, name);
  await cell(page, 2, 1).click();
  await page.keyboard.press("F2");
  const area = page.locator("#table-editor textarea.te-area");
  await expect(area).toBeFocused();
  await page.keyboard.type("<>");
  await page.keyboard.press("ArrowLeft");
  await expectOnDisk(name, "a,b\n1,2\n3,4<>\n");
  writeDoc(name, "a,b\n1,2\n3,4<>\n5,6\n");
  await expect(cell(page, 3, 0)).toHaveText("5");
  await expect(area).toBeFocused();
  await page.keyboard.type("x");
  await expectOnDisk(name, "a,b\n1,2\n3,4<x>\n5,6\n");
  writeDoc(name, "a,b\n0,0\n1,2\n3,4<x>\n5,6\n");
  await expect(cell(page, 4, 0)).toHaveText("5");
  await expect(area).toBeFocused();
  await page.keyboard.type("y");
  await expectOnDisk(name, "a,b\n0,0\n1,2\n3,4<xy>\n5,6\n");
});

test("a file of 200,000 rows opens in the grid, drawn near the screen; the end by the keys, its last row edited (that row's bytes only); a key at the top after scrolling back", async ({ page }, info) => {
  test.setTimeout(120_000);
  const name = nameOf(info, "csv-big");
  const text = bigCsv(200_000);
  writeDoc(name, text);
  await openCsv(page, name);
  await expect(cell(page, 1, 2)).toHaveText("note, 1");
  // only the rows near the screen are drawn; the scroll bar is the table's
  const drawn = await panel(page).locator("tbody tr").count();
  expect(drawn).toBeGreaterThan(5);
  expect(drawn).toBeLessThan(400);
  await expect(panel(page).getByRole("grid")).toHaveAttribute("aria-rowcount", "200000");
  const [tall, seen] = await panel(page).locator(".te-scroll").evaluate((e) => [e.scrollHeight, e.clientHeight]);
  expect(tall).toBeGreaterThan(200_000 * 20);
  expect(seen).toBeLessThan(2_000);
  // the end, by the keys (Ctrl-End; Cmd-End on a Mac's keyboard): its last
  // cell has the focus, and a few rows are drawn there
  const s = await secondary(page);
  await page.keyboard.press(`${s}+End`);
  await expect(cell(page, 199_999, 2)).toBeFocused();
  await expect(cell(page, 199_999, 2)).toBeInViewport();
  expect(await panel(page).locator("tbody tr").count()).toBeLessThan(400);
  await page.keyboard.type("last");
  await page.keyboard.press("Enter");
  const edited = `${text.slice(0, text.length - '199999,name 199999,"note, 199999"\n'.length)}199999,name 199999,last\n`;
  await expectText(name, edited);
  await expect(cell(page, 199_999, 2)).toHaveText("last");
  // back at the top by scrolling (as the wheel does): a key in a cell there
  await panel(page).locator(".te-scroll").evaluate((e) => (e.scrollTop = 0));
  await expect(cell(page, 1, 1)).toBeInViewport();
  await typeOver(page, 1, 1, "first");
  await expectText(name, edited.replace("\n1,name 1,", "\n1,first,"));
  // and in the middle, reached by the scroll bar's way (the box scrolled)
  await panel(page).locator(".te-scroll").evaluate((e) => (e.scrollTop = e.scrollHeight / 2));
  const nth = async () => Number(await panel(page).locator("tbody tr").nth(10).getAttribute("aria-rowindex")) - 1;
  await expect.poll(nth).toBeGreaterThan(90_000);
  const mid = await nth();
  expect(mid).toBeLessThan(110_000);
  await expect(cell(page, mid, 0)).toHaveText(String(mid));
});

test("a selection of a hundred rows is kept while scrolled away and deleted at once; Tab from the last row drawn; undo across rows not drawn", async ({ page }, info) => {
  test.setTimeout(90_000);
  const name = nameOf(info, "csv-window");
  const text = bigCsv(5_000);
  writeDoc(name, text);
  await openCsv(page, name);
  // Page Down: a screen of rows down
  await cell(page, 1, 0).click();
  await page.keyboard.press("PageDown");
  const paged = Number(await page.evaluate(() => (document.activeElement as HTMLElement | null)?.dataset["row"] ?? "0"));
  expect(paged).toBeGreaterThan(5);
  await page.keyboard.press("PageUp");
  await expect(cell(page, 1, 0)).toBeFocused();
  // a selection of rows 1 to 100, past what was drawn when it began
  for (let i = 0; i < 99; i++) await page.keyboard.press("Shift+ArrowDown");
  await expect(cell(page, 100, 0)).toBeFocused();
  await expect(cell(page, 100, 0)).toHaveAttribute("aria-selected", "true");
  await expect(cell(page, 101, 0)).toHaveAttribute("aria-selected", "false");
  // scrolled to the top and back: the rows drawn again are still selected
  await panel(page).locator(".te-scroll").evaluate((e) => (e.scrollTop = 0));
  await expect(cell(page, 1, 0)).toHaveAttribute("aria-selected", "true");
  await expect(cell(page, 1, 1)).toHaveAttribute("aria-selected", "false");
  // the menu deletes the hundred rows, one step
  await tool(page, "More of the table’s commands").click();
  await item(page, "Delete the 100 rows selected").click();
  const rest = text.split("\n");
  const deleted = [rest[0], ...rest.slice(101)].join("\n");
  await expectText(name, deleted);
  await expect(cell(page, 1, 0)).toHaveText("101");
  // Tab from the last cell of the last row drawn: the next row's first
  // cell, which was not drawn, has the focus
  const last = Number(await panel(page).locator("tbody tr").last().getAttribute("aria-rowindex")) - 1;
  await cell(page, last, 2).evaluate((td) => {
    td.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, pointerType: "mouse", button: 0 }));
    window.dispatchEvent(new PointerEvent("pointerup", { bubbles: true, pointerType: "mouse", button: 0 }));
    td.dispatchEvent(new MouseEvent("click", { bubbles: true }));
  });
  await expect(cell(page, last, 2)).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(cell(page, last + 1, 0)).toBeFocused();
  await page.keyboard.type("t");
  await page.keyboard.press("Enter");
  const lines = deleted.split("\n");
  lines[last + 1] = lines[last + 1]!.replace(/^\d+,/, "t,");
  await expectText(name, lines.join("\n"));
  // the end, a key there; then undo three times: the two edits and the
  // rows deleted, far above the screen, are undone
  const s = await secondary(page);
  await page.keyboard.press(`${s}+End`);
  await expect(cell(page, 4_899, 2)).toBeFocused();
  await page.keyboard.type("z");
  await page.keyboard.press("Enter");
  await expect(cell(page, 4_899, 2)).toHaveText("z");
  for (let i = 0; i < 3; i++) await tool(page, "Undo").click();
  await expectText(name, text);
  await page.keyboard.press(`${s}+Home`);
  await expect(cell(page, 0, 0)).toBeFocused();
  await expect(cell(page, 1, 0)).toHaveText("1");
  await expect(cell(page, 20, 2)).toHaveText("note, 20");
});

test("a file over the bound opens as text with one quiet message; Show as table refused in the same words", async ({ page }, info) => {
  const name = nameOf(info, "csv-large");
  // (a row of 100,001 cells: the bound is on columns, rows being drawn
  // near the screen; DESIGN, "A windowed grid")
  writeDoc(name, `${",".repeat(100_000)}\n0,x\n`);
  await page.goto(hrefOf(name));
  await expect(page.locator(".cm-content")).toContainText(",,,,,,");
  await expect(answer(page)).toContainText("This file is too large for the table (a row of more than 100000 cells");
  await expect(panel(page)).toBeHidden();
  await expect(page.locator('#notice [data-kind="event"]')).toHaveCount(0);
  await page.getByRole("button", { name: "Show as table" }).click();
  await expect(answer(page)).toContainText("it is shown as text");
  await expect(panel(page)).toBeHidden();
});

// ---- measurements (CSV_MEASURE=1 scripts/e2e tests/csv.spec.ts): recorded
// as annotations and printed, not asserted. The bounds they set are
// DESIGN's, "A windowed grid". CSV_MEASURE may name the sizes, as
// ROWSxCOLUMNS separated by commas.

const measuring = process.env.CSV_MEASURE !== undefined && process.env.CSV_MEASURE !== "";

/** A file of `rows` rows by `cols` columns of short numbers (a head of
 * names), about 7 bytes a cell. */
function numbers(rows: number, cols: number): string {
  const out: string[] = [Array.from({ length: cols }, (_, c) => `col ${c}`).join(",")];
  for (let r = 1; r < rows; r++) out.push(Array.from({ length: cols }, (_, c) => String((r * 31 + c * 7) % 1_000_000)).join(","));
  return `${out.join("\n")}\n`;
}

test("how large files open, scroll and edit in the windowed grid (recorded, not asserted)", async ({ page }, info) => {
  test.skip(!measuring, "CSV_MEASURE is not set");
  test.setTimeout(1_200_000);
  await page.setViewportSize({ width: 1440, height: 900 });
  const s = await secondary(page);
  const asked = /^\d+x\d+(,\d+x\d+)*$/.test(process.env.CSV_MEASURE ?? "") ? process.env.CSV_MEASURE! : "1000x10,10000x10,100000x10,400000x5,999990x1,1999990x1,300x1000,20001x20000,10x100000";
  for (const size of asked.split(",")) {
    const [rows, cols] = size.split("x").map(Number) as [number, number];
    const name = nameOf(info, `csv-measure-${rows}x${cols}`);
    // (the wide one: a row of commas and empty rows)
    const text = cols === 20_000 ? `${",".repeat(cols - 1)}\n${"\n".repeat(rows - 1)}` : numbers(rows, cols);
    writeDoc(name, text);
    const started = Date.now();
    await page.goto(hrefOf(name));
    await expect(cell(page, 0, 0)).toBeFocused({ timeout: 120_000 });
    const first = Date.now() - started;
    await page.evaluate(() => {
      const w = window as unknown as { probe: { key: number; want: string; at: number } };
      w.probe = { key: 0, want: "", at: 0 };
      document.addEventListener("keydown", (e) => (w.probe.key = e.timeStamp), true);
      const seen = () => {
        const p = w.probe;
        if (p.want === "") return;
        const [what, arg] = p.want.split("|") as [string, string];
        const done =
          what === "focus"
            ? document.activeElement?.matches(arg) === true
            : what === "rows"
              ? document.querySelector("#table-editor [role=grid]")?.getAttribute("aria-rowcount") === arg
              : (document.querySelector(".cm-content")?.textContent ?? "").includes(arg);
        if (done) {
          p.at = performance.now() - p.key;
          p.want = "";
        }
      };
      new MutationObserver(seen).observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true });
      document.addEventListener("focusin", seen, true);
    });
    const measured = async (want: string, act: () => Promise<void>) => {
      await page.evaluate((want) => ((window as unknown as { probe: { want: string } }).probe.want = want), want);
      await act();
      await expect.poll(() => page.evaluate(() => (window as unknown as { probe: { want: string } }).probe.want), { timeout: 120_000 }).toBe("");
      return page.evaluate(() => (window as unknown as { probe: { at: number } }).probe.at);
    };
    const at = (r: number, c: number) => `#table-editor [data-row="${r}"][data-col="${c}"]`;
    // opened again from the text (Escape, then the key)
    const opens: number[] = [];
    for (let i = 0; i < 3; i++) {
      await page.keyboard.press("Escape");
      await expect(panel(page)).toBeHidden();
      opens.push(await measured(`focus|${at(0, 0)}`, () => page.keyboard.press(`${s}+Alt+Enter`)));
    }
    // to the end and back by the keys
    const end = await measured(`focus|${at(rows - 1, cols - 1)}`, () => page.keyboard.press(`${s}+End`));
    const home = await measured(`focus|${at(0, 0)}`, () => page.keyboard.press(`${s}+Home`));
    // scrolled by the wheel through the table: how long until a screen is
    // drawn where it was not, a screen at a time
    const wheel: number[] = [];
    const box = panel(page).locator(".te-scroll");
    for (let i = 0; i < 5; i++) {
      const t0 = Date.now();
      await box.evaluate((e) => (e.scrollTop += e.clientHeight * 7));
      await expect
        .poll(() =>
          box.evaluate((e) => {
            const rows = [...e.querySelectorAll("tbody tr")].map((tr) => tr.getBoundingClientRect());
            const b = e.getBoundingClientRect();
            return rows.some((r) => r.top <= b.top + b.height / 2 && r.bottom >= b.top + b.height / 2);
          }),
        )
        .toBe(true);
      wheel.push(Date.now() - t0);
    }
    // a key typed in a cell at the start, the middle and the end, until
    // the document has it (medians of three)
    const keys: Record<string, number[]> = {};
    for (const [where, r, word] of [
      ["start", 1, "qzx"],
      ["middle", Math.floor(rows / 2), "jkw"],
      ["end", rows - 1, "vby"],
    ] as const) {
      if (r < 1) continue;
      // (the row reached through the box's scroll, a cell there clicked)
      await box.evaluate((e, frac) => (e.scrollTop = Math.max(0, e.scrollHeight * frac - e.clientHeight / 2)), r / rows);
      const middle = () =>
        box.evaluate((e) => {
          const b = e.getBoundingClientRect();
          const y = b.top + b.height / 2;
          const tr = [...e.querySelectorAll("tbody tr")].find((t) => t.getBoundingClientRect().top <= y && t.getBoundingClientRect().bottom >= y);
          return tr === undefined ? -1 : Number(tr.getAttribute("aria-rowindex")) - 1;
        });
      await expect.poll(middle).toBeGreaterThan(0);
      await cell(page, await middle(), 0).click();
      keys[where] = [];
      let typed = "";
      for (const ch of word) {
        typed += ch;
        const token = typed;
        keys[where]!.push(await measured(`text|${token}`, () => page.keyboard.type(ch)));
      }
      await page.keyboard.press("Escape");
    }
    // a row inserted at the start (the text's key for a row above)
    await page.keyboard.press(`${s}+Home`);
    await cell(page, 1, 0).click();
    const rowsNow = Number(await panel(page).getByRole("grid").getAttribute("aria-rowcount"));
    const row = await measured(`rows|${rowsNow + 1}`, () => page.keyboard.press(`${s}+Shift+Enter`));
    const cells = await panel(page).locator("td, th").count();
    const memory = await page.evaluate(() => (performance as unknown as { memory?: { usedJSHeapSize: number } }).memory?.usedJSHeapSize ?? null);
    const words = `${rows}x${cols} (${Math.round(text.length / 1024)} KB): first open ${first} ms; open ${summary(opens)}; to the end ${Math.round(end)} ms, home ${Math.round(home)} ms; a screen scrolled to ${summary(wheel)}; key at the start ${summary(keys["start"] ?? [])}, middle ${summary(keys["middle"] ?? [])}, end ${summary(keys["end"] ?? [])}; row at the start ${Math.round(row)} ms; ${cells} cells drawn; JS heap ${memory === null ? "n/a" : `${Math.round(memory / 1048576)} MB`}`;
    console.log(`csv (${info.project.name}) ${words}`);
    info.annotations.push({ type: `csv ${rows}x${cols}`, description: words });
  }
});

/** A paste on the focused cell of a clipboard that holds `data`, as a
 * spreadsheet leaves one (an event made in the page, as pastehtml.spec.ts
 * makes one). */
async function pasteOnCell(page: Page, data: Record<string, string>): Promise<void> {
  await page.evaluate((data) => {
    const dt = new DataTransfer();
    for (const [type, value] of Object.entries(data)) dt.setData(type, value);
    const e = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(e, "clipboardData", { value: dt });
    document.activeElement!.dispatchEvent(e);
  }, data);
}

test("a block of cells pasted grows the file, one undo takes it back; a block copied is pasted elsewhere by the keys", async ({ page }, info) => {
  const name = nameOf(info, "csv-block");
  const text = 'name,note\n"Ann",x\nBob,y\n';
  writeDoc(name, text);
  await openCsv(page, name);
  const mod = await secondary(page);
  await cell(page, 2, 1).click();
  await pasteOnCell(page, { "text/plain": 'p\t"two\r\nlines"\r\nq\tr, s\r\n' });
  const pasted = 'name,note,\n"Ann",x,\nBob,p,"two\nlines"\n,q,"r, s"\n';
  await expectOnDisk(name, pasted);
  await expect(panel(page).locator('[aria-selected="true"]')).toHaveCount(4);
  await expect(cell(page, 2, 1)).toBeFocused();
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, text);
  await page.keyboard.press(`${mod}+Shift+z`);
  await expectOnDisk(name, pasted);

  // copied by the keys and pasted by the keys (the engine's own clipboard)
  // (another cell first: a click on the one selected edits it)
  await cell(page, 0, 0).click();
  await cell(page, 2, 1).click();
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Shift+ArrowRight");
  await page.keyboard.press(`${mod}+c`);
  await cell(page, 0, 0).click();
  await page.keyboard.press(`${mod}+v`);
  await expectOnDisk(name, 'p,"two\nlines",\nq,"r, s",\nBob,p,"two\nlines"\n,q,"r, s"\n');

  // an HTML table, when there is no text
  await cell(page, 3, 0).click();
  await pasteOnCell(page, { "text/html": "<table><tr><td>h<br>i</td><td> <b>j</b>\n k </td></tr></table>" });
  await expectOnDisk(name, 'p,"two\nlines",\nq,"r, s",\nBob,p,"two\nlines"\n"h\ni",j k,"r, s"\n');
});

test("a block wider than the screen is copied from a large file", async ({ page }, info) => {
  const name = nameOf(info, "csv-block-far");
  const rows = Array.from({ length: 2000 }, (_, i) => `${i},v${i}`);
  writeDoc(name, ["n,v", ...rows].join("\n") + "\n");
  await openCsv(page, name);
  const mod = await secondary(page);
  await cell(page, 1, 0).click();
  await page.keyboard.press(`${mod}+Shift+End`);
  await expect(cell(page, 2000, 1)).toBeFocused();
  await page.keyboard.press(`${mod}+c`);
  // (pasted into a box of the page's own, to see what was copied)
  await page.evaluate(() => {
    const box = document.createElement("textarea");
    box.id = "paste-into";
    box.style.cssText = "position:fixed;top:0;left:0;z-index:1000";
    document.body.append(box);
    box.focus();
  });
  const box = page.locator("#paste-into");
  await expect
    .poll(async () => {
      await box.fill("");
      await box.focus();
      await page.keyboard.press(`${mod}+v`);
      return (await box.inputValue()).split("\n").length;
    })
    .toBe(2000);
  expect(await box.inputValue()).toBe(Array.from({ length: 2000 }, (_, i) => `${i}\tv${i}`).join("\n"));
});

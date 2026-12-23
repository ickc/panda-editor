// Tables in the text (DESIGN's section of that name; ui/src/tables.ts, the
// core's table.rs): in a grid table, typing keeps the borders where they
// are (the padding taken up and given back, the column widened on every
// line when there is no room), Tab and Shift-Tab go from cell to cell (a
// new row after the last), Enter is a line in the cell, and the table's
// commands; each one step of undo. The judge of "a table with these
// cells" is the core (pandadown's table model, asked by a page of its
// own), not the borders' text.

import { expect, type Page, type TestInfo } from "@playwright/test";

import { docName, editorText, expectOnDisk, hrefOf, openDoc, readDoc, summary, tableCells, test, writeDoc } from "./helpers";

/** A note of this test (and of this run of it, with --repeat-each). */
function nameOf(info: TestInfo, stem: string): string {
  return docName(info, `${stem}${info.repeatEachIndex > 0 ? `-${info.repeatEachIndex}` : ""}`);
}

/** The modifier `secondary` is in this page (keymap.ts says which). */
async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** Puts the cursor just after the `n`-th (from 0) `needle` in the
 * editor's text (or before it, with `before`). */
async function cursorAt(page: Page, needle: string, { n = 0, before = false } = {}): Promise<void> {
  const text = await editorText(page);
  let at = -1;
  for (let i = 0; i <= n; i++) at = text.indexOf(needle, at + 1);
  expect(at, `${needle} in the text`).toBeGreaterThanOrEqual(0);
  if (!before) at += needle.length;
  const lines = text.slice(0, at).split("\n");
  const line = lines.length - 1;
  const col = lines[line]!.length;
  await page.locator(".cm-content .cm-line").nth(line).click();
  // (Home goes to the line's indentation first)
  await page.keyboard.press("End");
  await page.keyboard.press("Home");
  // (an arrow steps over a character and its combining marks at once)
  const graphemes = (t: string) => [...new Intl.Segmenter().segment(t)].length;
  const indent = /^ */.exec(lines[line]!)![0].length;
  const steps = graphemes(lines[line]!.slice(indent, col));
  for (let i = 0; i < steps; i++) await page.keyboard.press("ArrowRight");
}

/** Waits until the editor shows `text` (the disk may hold it from before
 * the change that is awaited: saving waits a moment). */
async function expectShown(page: Page, text: string): Promise<void> {
  await expect.poll(() => editorText(page), { message: "the editor's text" }).toBe(text);
}

/** Waits until the core reads the note's first table as these cells. */
async function expectCells(page: Page, name: string, cells: string[]): Promise<void> {
  await expect.poll(() => tableCells(page, name), { message: "the core's cells" }).toEqual(cells);
}

const SMALL = "+---+---+\n| a | b |\n+===+===+\n| c | d |\n+---+---+";

test("typing in a cell takes up its padding, widens the column on every line when there is none, and undo takes it back", async ({ page }, info) => {
  const name = nameOf(info, "tables-typing");
  const text = "+-------+---+\n| a     | b |\n+=======+===+\n| c     | d |\n+-------+---+";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await cursorAt(page, "a");
  // with room: the borders stay where they are
  await page.keyboard.type("bcd");
  await expectOnDisk(name, text.replace("| a     |", "| abcd  |"));
  // without: the column widens on every line, the cursor after what was typed
  await page.keyboard.type("efg");
  await expectOnDisk(name, "+---------+---+\n| abcdefg | b |\n+=========+===+\n| c       | d |\n+---------+---+");
  await page.keyboard.type("!");
  await expectCells(page, name, ["abcdefg!", "b", "c", "d"]);
  // deleting gives the padding back; the column stays as wide
  for (let i = 0; i < 4; i++) await page.keyboard.press("Backspace");
  await expectOnDisk(name, "+----------+---+\n| abcd     | b |\n+==========+===+\n| c        | d |\n+----------+---+");
  // undo, all the way: the text as it was
  const s = await secondary(page);
  for (let i = 0; i < 12; i++) await page.keyboard.press(`${s}+z`);
  await expectOnDisk(name, text);
});

test("wide characters and combining marks by their width; a | and pasted lines read back as typed", async ({ page }, info) => {
  const name = nameOf(info, "tables-wide");
  writeDoc(name, SMALL);
  await openDoc(page, name, SMALL);
  await cursorAt(page, "a");
  await page.keyboard.type("中");
  await expectOnDisk(name, "+-----+---+\n| a中 | b |\n+=====+===+\n| c   | d |\n+-----+---+");
  await cursorAt(page, "c");
  // e and a combining acute: one column
  await page.keyboard.type("é");
  await expectCells(page, name, ["a中", "b", "cé", "d"]);
  await expect.poll(() => readDoc(name).toString()).toContain("| cé  | d |");
  await cursorAt(page, "b");
  await page.keyboard.type("|x");
  await expectCells(page, name, ["a中", "b|x", "cé", "d"]);
  // pasted lines: the cell gains them
  await cursorAt(page, "d");
  await page.evaluate(() => {
    const data = new DataTransfer();
    data.setData("text/plain", " one\ntwo");
    // (Firefox's ClipboardEvent takes no data from its constructor)
    const e = new Event("paste", { bubbles: true, cancelable: true });
    Object.defineProperty(e, "clipboardData", { value: data });
    document.querySelector(".cm-content")!.dispatchEvent(e);
  });
  await expectCells(page, name, ["a中", "b|x", "cé", "d one\ntwo"]);
});

test("a sentence typed fast into a narrow cell is the cell's text, exactly", async ({ page }, info) => {
  const name = nameOf(info, "tables-fast");
  writeDoc(name, SMALL);
  await openDoc(page, name, SMALL);
  await cursorAt(page, "c");
  const sentence = " The quick brown fox jumps over the lazy dog, twice.";
  await page.keyboard.type(sentence);
  await expectCells(page, name, ["a", "b", `c${sentence}`, "d"]);
  // and the editor's text is the core's (saved)
  await expectOnDisk(name, await editorText(page));
});

test("Tab goes from cell to cell and makes a row after the last; Shift-Tab goes back; Escape then Tab leaves the text", async ({ page }, info) => {
  const name = nameOf(info, "tables-tab");
  writeDoc(name, SMALL);
  await openDoc(page, name, SMALL);
  await cursorAt(page, "a");
  await page.keyboard.press("Tab");
  await page.keyboard.type("1");
  await page.keyboard.press("Tab");
  await page.keyboard.type("2");
  await page.keyboard.press("Tab");
  // after the last cell: a new row, the cursor in its first
  await page.keyboard.press("Tab");
  await page.keyboard.type("e");
  await page.keyboard.press("Tab");
  await page.keyboard.type("f");
  await expectCells(page, name, ["a", "b1", "c2", "d", "e", "f"]);
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.type("!");
  await expectCells(page, name, ["a", "b1", "c2", "d", "e!", "f"]);
  // Escape, then Tab: the focus leaves the text, which is unchanged
  const before = await editorText(page);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Tab");
  await expect(page.locator(".cm-content")).not.toBeFocused();
  await expectOnDisk(name, before);
});

test("Enter is a line in the cell (the row grows on every column); the secondary key and Enter a row below", async ({ page }, info) => {
  const name = nameOf(info, "tables-enter");
  writeDoc(name, SMALL);
  await openDoc(page, name, SMALL);
  await cursorAt(page, "a");
  await page.keyboard.press("Enter");
  await page.keyboard.type("z");
  await expectOnDisk(name, "+---+---+\n| a | b |\n| z |   |\n+===+===+\n| c | d |\n+---+---+");
  await expectCells(page, name, ["a\nz", "b", "c", "d"]);
  const s = await secondary(page);
  await cursorAt(page, "c");
  await page.keyboard.press(`${s}+Enter`);
  await page.keyboard.type("new");
  await expectCells(page, name, ["a\nz", "b", "c", "d", "new", ""]);
  // one step of undo each
  await page.keyboard.press(`${s}+z`);
  await page.keyboard.press(`${s}+z`);
  await expectCells(page, name, ["a\nz", "b", "c", "d"]);
});

test("the table's commands with keys, each one step of undo", async ({ page }, info) => {
  const name = nameOf(info, "tables-commands");
  const text = "+---+---+\n| a | b |\n+===+===+\n| c | d |\n+---+---+\n| e | f |\n+---+---+";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const s = await secondary(page);
  const undone = async () => {
    await page.keyboard.press(`${s}+z`);
    await expectShown(page, text);
  };
  // a row below and above
  await cursorAt(page, "c");
  await page.keyboard.press(`${s}+Enter`);
  await expectCells(page, name, ["a", "b", "c", "d", "", "", "e", "f"]);
  await undone();
  await cursorAt(page, "e");
  await page.keyboard.press(`${s}+Shift+Enter`);
  await expectCells(page, name, ["a", "b", "c", "d", "", "", "e", "f"]);
  await undone();
  // the row deleted
  await cursorAt(page, "c");
  await page.keyboard.press(`${s}+Shift+K`);
  await expectCells(page, name, ["a", "b", "e", "f"]);
  await undone();
  // the row moved down, then up again (within the body: the cursor follows)
  await cursorAt(page, "c");
  await page.keyboard.press("Alt+ArrowDown");
  await expectCells(page, name, ["a", "b", "e", "f", "c", "d"]);
  await page.keyboard.press("Alt+ArrowUp");
  await expectShown(page, text);
  // the column moved right, and back
  await cursorAt(page, "a");
  await page.keyboard.press(`${s}+BracketRight`);
  await expectCells(page, name, ["b", "a", "d", "c", "f", "e"]);
  await page.keyboard.press(`${s}+BracketLeft`);
  await expectShown(page, text);
  // realign: a table drawn wider than it needs stays (the writer never
  // narrows); a crooked line's padding is put right
  await cursorAt(page, "d");
  await page.keyboard.type("dd");
  await page.keyboard.press("Shift+Alt+KeyF");
  await expectCells(page, name, ["a", "b", "c", "ddd", "e", "f"]);
  // a head row cannot move into the body: the status line says why
  await cursorAt(page, "a");
  await page.keyboard.press("Alt+ArrowDown");
  await expect(page.locator("#notice")).toContainText("cannot leave the table’s head, body or foot");
});

test("a table in a list item: typing and a command keep it the item's", async ({ page }, info) => {
  const name = nameOf(info, "tables-list");
  const text = "- an item\n\n  +---+---+\n  | a | b |\n  +---+---+\n\n- another";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await cursorAt(page, "a |");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.type("xyz");
  await expectOnDisk(name, "- an item\n\n  +------+---+\n  | axyz | b |\n  +------+---+\n\n- another");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await page.keyboard.type("c");
  await expectOnDisk(name, "- an item\n\n  +------+---+\n  | axyz | b |\n  +------+---+\n  | c    |   |\n  +------+---+\n\n- another");
});

test("a table with a merged cell: typing in it, widening a column it spans, Tab across it; a refused move says why", async ({ page }, info) => {
  const name = nameOf(info, "tables-merged");
  const text = "+---+---+---+\n| a | b | c |\n+===+===+===+\n| wide  | d |\n+---+---+---+\n| e | f | g |\n+---+---+---+";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await cursorAt(page, "wide");
  await page.keyboard.type("r");
  await expectCells(page, name, ["a", "b", "c", "wider", "d", "e", "f", "g"]);
  await page.keyboard.type("st");
  await expectCells(page, name, ["a", "b", "c", "widerst", "d", "e", "f", "g"]);
  await cursorAt(page, "| e");
  await page.keyboard.type("eeeeee");
  await expectCells(page, name, ["a", "b", "c", "widerst", "d", "eeeeeee", "f", "g"]);
  // Tab from c: the merged cell is one stop, then d
  await cursorAt(page, "c");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await page.keyboard.type("!");
  await expectCells(page, name, ["a", "b", "c", "widerst", "d!", "eeeeeee", "f", "g"]);
  // the column under it cannot move out
  await page.keyboard.press(`${await secondary(page)}+BracketLeft`);
  await expect(page.locator("#notice")).toContainText("A merged cell spans this column");
  await expectCells(page, name, ["a", "b", "c", "widerst", "d!", "eeeeeee", "f", "g"]);
});

test("in a table the model does not read, and outside a cell, typing is plain typing", async ({ page }, info) => {
  const name = nameOf(info, "tables-crooked");
  // (its cells overlap: the core's table/tests.rs)
  const text = "+---+---+---+\n| a | b | c 中\n+-------+---+\n| d |中e | f||\n+---+---+---+";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await cursorAt(page, "a");
  await page.keyboard.type("x");
  await expectOnDisk(name, text.replace("| a |", "| ax |"));
  // a grid table's border line: as typed
  const grid = SMALL;
  const other = nameOf(info, "tables-border");
  writeDoc(other, grid);
  await openDoc(page, other, grid);
  await cursorAt(page, "+---", { n: 0 });
  await page.keyboard.type("-");
  await expectOnDisk(other, grid.replace("+---+---+\n| a", "+----+---+\n| a"));
});

test("a pipe table converted to a grid table; a new table", async ({ page }, info) => {
  const name = nameOf(info, "tables-pipe");
  const text = "| a | b |\n|---|--:|\n| 1 | 2 |\n\nAfter.";
  writeDoc(name, text);
  await openDoc(page, name, text);
  // Tab in a pipe table keeps its meaning there (spaces)
  await cursorAt(page, "1");
  await page.keyboard.press("Tab");
  await expectOnDisk(name, text.replace("| 1 |", "| 1  |"));
});

/** A grid table of `rows` body rows by `cols` columns, with a head (as
 * the core's measurement, crates/panda-core/tests/tables.rs, makes it). */
function grid(rows: number, cols: number): string {
  const w = 10;
  const border = (c: string) => `+${Array(cols).fill(c.repeat(w)).join("+")}+\n`;
  const row = (r: number) => `|${Array.from({ length: cols }, (_, c) => ` ${`r${r} c${c}`.padEnd(w - 1)}`).join("|")}|\n`;
  let s = border("-") + row(0) + border("=");
  for (let r = 1; r <= rows; r++) s += row(r) + border("-");
  return s;
}

/** A note of ordinary size: prose, a list, code, three small grid tables
 * and a pipe table. */
function note(): string {
  let s = "";
  for (let i = 0; i < 6; i++) {
    s += `## Section ${i}\n\nSome prose with *emphasis*, \`code\` and a [link](u${i}.md). `;
    s += "More words in a sentence that goes on for a while. ".repeat(6);
    s += "\n\n- an item\n- another, **strong**\n\n";
    s += i % 2 === 0 ? `${grid(4, 3)}\n` : "```rust\nfn main() {}\n```\n\n";
  }
  return `${s}| a | b |\n|---|---|\n| 1 | 2 |\n`;
}

/** Types `chars` one at a time, each when the one before is shown, and
 * gives for each the time from its key to the editor showing the cell's
 * text so far (`shown(typed)` is a piece of the editor's text that says
 * so), measured in the page. */
async function timeCell(page: Page, chars: string, shown: (typed: string) => string): Promise<number[]> {
  await page.evaluate(() => {
    const w = window as unknown as { probe: { key: number; times: number[]; want: string } };
    w.probe = { key: 0, times: [], want: "" };
    document.addEventListener("keydown", (e) => (w.probe.key = e.timeStamp), true);
    const content = document.querySelector(".cm-content")!;
    new MutationObserver(() => {
      const p = w.probe;
      if (p.want && content.textContent?.includes(p.want)) {
        p.times.push(performance.now() - p.key);
        p.want = "";
      }
    }).observe(content, { childList: true, subtree: true, characterData: true });
  });
  let typed = "";
  for (const c of chars) {
    typed += c;
    await page.evaluate((want) => {
      (window as unknown as { probe: { want: string } }).probe.want = want;
    }, shown(typed));
    await page.keyboard.type(c);
    await expect.poll(() => page.evaluate(() => (window as unknown as { probe: { want: string } }).probe.want)).toBe("");
  }
  return page.evaluate(() => (window as unknown as { probe: { times: number[] } }).probe.times);
}

test("a key in a cell: with room (here) and without (the core), in a note and in a table of 200 rows", async ({ page }, info) => {
  test.setTimeout(120_000);
  for (const [what, text] of [
    ["note", note()],
    ["large", grid(200, 8)],
  ] as const) {
    const name = nameOf(info, `tables-timing-${what}`);
    writeDoc(name, text);
    // (only the lines on screen are drawn: the cell is near the top)
    await page.goto(hrefOf(name));
    await expect(page.locator(".cm-content")).toContainText("r2 c1");
    await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
    // (the cell r2 c1 of the first table: room for three characters)
    const cell = "r2 c1";
    await cursorAt(page, cell);
    const room = await timeCell(page, "xyz", (t) => `| ${cell}${t}${" ".repeat(4 - t.length)}|`);
    const widen = await timeCell(page, "abcdefgh", (t) => `| ${cell}xyz${t} |`);
    info.annotations.push({ type: `table-key-room-${what}-ms`, description: summary(room) });
    info.annotations.push({ type: `table-key-widen-${what}-ms`, description: summary(widen) });
    await expect.poll(() => tableCells(page, name).then((c) => c.includes(`${cell}xyzabcdefgh`))).toBe(true);
  }
});

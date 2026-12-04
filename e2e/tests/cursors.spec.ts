// Several cursors, as VS Code has them (DESIGN, "Several cursors";
// commands.ts, cursors.ts, keymap.ts): the mouse with Option (Alt) and
// Shift-Option, VS Code's keys for cursors and lines, find with replace,
// and Panda's own commands at several cursors (each one's, or stepping
// aside), with what is on disk and what a second page shows. The pages
// have another keyboard than Apple's (Ctrl, Alt), but for the tests that
// give the page a Mac's platform (Command, Option), as keys.spec.ts does.

import { type Browser, expect, type Page } from "@playwright/test";

import { docName, editorText, expectOnDisk, fromMenu, hrefOf, newContext, openDoc, test, writeDoc } from "./helpers";

async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** The editor's selection: [anchor, head] of each range, in order, and
 * which is the main one (read through CodeMirror's view). */
function selection(page: Page): Promise<{ ranges: [number, number][]; main: number }> {
  return page.evaluate(() => {
    type View = { state: { selection: { ranges: { anchor: number; head: number }[]; mainIndex: number } } };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const sel = content.cmTile!.root!.view!.state.selection;
    return { ranges: sel.ranges.map((r) => [r.anchor, r.head] as [number, number]), main: sel.mainIndex };
  });
}

/** The cursors' places (the heads), in order. */
async function heads(page: Page): Promise<number[]> {
  return (await selection(page)).ranges.map((r) => r[1]);
}

/** Sets the selection (pairs of anchor and head; the last is the main
 * one) as a gesture would, the text keeping the focus. */
async function select(page: Page, ranges: [number, number][]): Promise<void> {
  await page.locator(".cm-content").click();
  await page.evaluate((ranges) => {
    type Sel = { ranges: unknown[] };
    type View = {
      dispatch: (spec: unknown) => void;
      focus: () => void;
      state: { selection: { constructor: { create: (r: unknown[], main: number) => Sel; range: (a: number, b: number) => unknown } } };
    };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const view = content.cmTile!.root!.view!;
    const S = view.state.selection.constructor;
    view.dispatch({ selection: S.create(ranges.map(([a, h]) => S.range(a, h)), ranges.length - 1), userEvent: "select" });
    view.focus();
  }, ranges);
  await expect.poll(() => selection(page)).toEqual({ ranges, main: ranges.length - 1 });
}

/** The editor's line that holds `text`. */
const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });

/** A point in the editor at the character `at` of the text (its left
 * edge, half a line down). */
async function pointAt(page: Page, at: number): Promise<{ x: number; y: number }> {
  return page.evaluate((at) => {
    type View = { coordsAtPos: (p: number) => { left: number; top: number; bottom: number } | null };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const c = content.cmTile!.root!.view!.coordsAtPos(at)!;
    return { x: c.left + 1, y: (c.top + c.bottom) / 2 };
  }, at);
}

/** A click at `at` with `keys` held. */
async function clickWith(page: Page, at: { x: number; y: number }, keys: string[]): Promise<void> {
  for (const k of keys) await page.keyboard.down(k);
  await page.mouse.click(at.x, at.y);
  for (const k of [...keys].reverse()) await page.keyboard.up(k);
}

test("Option-click adds a cursor and takes it away again; typing goes to each; Escape makes one", async ({ page }, info) => {
  const name = docName(info, "cursors-click");
  const text = "one\ntwo\nthree";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Home");
  // a cursor after "tw" and one after "thr", by Option-click (Alt-click)
  const a = await pointAt(page, 6);
  const b = await pointAt(page, 11);
  await clickWith(page, a, ["Alt"]);
  await clickWith(page, b, ["Alt"]);
  await expect.poll(() => heads(page)).toEqual([0, 6, 11]);
  // the newest is the main one
  expect((await selection(page)).main).toBe(2);
  // a click again on one: taken away
  await clickWith(page, a, ["Alt"]);
  await expect.poll(() => heads(page)).toEqual([0, 11]);
  await expect(page.locator(".cm-cursor")).toHaveCount(2);
  await page.keyboard.type("X");
  await expectOnDisk(name, "Xone\ntwo\nthrXee");
  // Backspace at each, then Escape: the main one alone
  await page.keyboard.press("Backspace");
  await expectOnDisk(name, text);
  await page.keyboard.press("Escape");
  await expect.poll(() => heads(page)).toEqual([11]);
  await page.keyboard.type("!");
  await expectOnDisk(name, "one\ntwo\nthr!ee");
});

test("Shift-Option with the mouse: a column from the cursor, by a click and by a drag", async ({ page }, info) => {
  const name = docName(info, "cursors-column");
  const text = "abcdef\nabcdef\nab\nabcdef";
  writeDoc(name, text);
  await openDoc(page, name, text);
  // the cursor after "a" of the first line, then Shift-Option-click after
  // "abcd" of the second: columns 1 to 4 of both
  await select(page, [[1, 1]]);
  const c = await pointAt(page, 7 + 4);
  await clickWith(page, c, ["Shift", "Alt"]);
  await expect.poll(() => selection(page)).toEqual({
    ranges: [
      [1, 4],
      [8, 11],
    ],
    main: 1,
  });
  // a drag with Shift-Option down to the last line: every line, the short
  // one as far as it goes
  const from = await pointAt(page, 8);
  const to = await pointAt(page, 17 + 3);
  await select(page, [[1, 1]]);
  await page.keyboard.down("Shift");
  await page.keyboard.down("Alt");
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, { steps: 5 });
  await page.mouse.up();
  await page.keyboard.up("Alt");
  await page.keyboard.up("Shift");
  await expect.poll(() => selection(page)).toEqual({
    ranges: [
      [1, 3],
      [8, 10],
      [15, 16],
      [18, 20],
    ],
    main: 3,
  });
  await page.keyboard.type("Z");
  await expectOnDisk(name, "aZdef\naZdef\naZ\naZdef");
});

test("VS Code's keys: a cursor above and below, the next occurrence, every occurrence, line ends, undo of a cursor", async ({ page }, info) => {
  const name = docName(info, "cursors-keys");
  const text = "cat dog\ncat dog\nconcat\ncat";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  const add = "Control+Alt";
  await select(page, [[8, 8]]);
  // Cmd-Option-Down and Up (Ctrl-Alt elsewhere)
  await page.keyboard.press(`${add}+ArrowDown`);
  await page.keyboard.press(`${add}+ArrowUp`);
  await expect.poll(() => heads(page)).toEqual([0, 8, 16]);
  // Cmd-U takes back the last cursor added
  await page.keyboard.press(`${mod}+u`);
  await expect.poll(() => heads(page)).toEqual([8, 16]);
  await page.keyboard.press("Escape");
  // Cmd-D: the word, then its next occurrence (whole words: not "concat")
  await select(page, [[1, 1]]);
  await page.keyboard.press(`${mod}+d`);
  await expect.poll(() => selection(page)).toEqual({ ranges: [[0, 3]], main: 0 });
  await page.keyboard.press(`${mod}+d`);
  await page.keyboard.press(`${mod}+d`);
  await expect.poll(async () => (await selection(page)).ranges).toEqual([
    [0, 3],
    [8, 11],
    [23, 26],
  ]);
  await page.keyboard.type("cow");
  await expectOnDisk(name, "cow dog\ncow dog\nconcat\ncow");
  // Cmd-Shift-L: every "dog" at once
  await select(page, [[5, 5]]);
  await page.keyboard.press(`${mod}+Shift+L`);
  await expect.poll(async () => (await selection(page)).ranges).toEqual([
    [4, 7],
    [12, 15],
  ]);
  await page.keyboard.type("pig");
  await expectOnDisk(name, "cow pig\ncow pig\nconcat\ncow");
  // Shift-Option-I: a cursor at the end of each selected line
  await select(page, [[0, 17]]);
  await page.keyboard.press("Shift+Alt+I");
  await expect.poll(() => heads(page)).toEqual([7, 15, 22]);
  await page.keyboard.type(".");
  await expectOnDisk(name, "cow pig.\ncow pig.\nconcat.\ncow");
});

test("the line keys: Cmd-L selects lines, Ctrl-G goes to a line, Cmd-/ comments out and in", async ({ page }, info) => {
  const name = docName(info, "cursors-lines");
  const text = "one\ntwo\nthree\nfour";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  await select(page, [[1, 1]]);
  await page.keyboard.press(`${mod}+l`);
  await expect.poll(async () => (await selection(page)).ranges).toEqual([[0, 4]]);
  await page.keyboard.press(`${mod}+l`);
  await expect.poll(async () => (await selection(page)).ranges).toEqual([[0, 8]]);
  // the selected lines commented out, in HTML's way; and in again
  await page.keyboard.press(`${mod}+/`);
  await expectOnDisk(name, "<!-- one\ntwo -->\nthree\nfour");
  await page.keyboard.press(`${mod}+/`);
  await expectOnDisk(name, text);
  // Ctrl-G: a field for the line's number, Enter goes there
  await page.keyboard.press("Control+g");
  const field = page.locator("#editor .cm-goto-line input");
  await expect(field).toBeFocused();
  await field.fill("3");
  await page.keyboard.press("Enter");
  await expect(page.locator("#editor .cm-goto-line")).toHaveCount(0);
  await expect.poll(() => heads(page)).toEqual([8]);
  await page.keyboard.type(">");
  await expectOnDisk(name, "one\ntwo\n>three\nfour");
});

test("Cmd-/ in a code block is its language's comment, and in a file of code the file's", async ({ page }, info) => {
  const name = docName(info, "cursors-comment");
  const text = "text\n\n```python\nx = 1\ny = 2\n```";
  writeDoc(name, text);
  await openDoc(page, name, text);
  // (the reader's spans say where the code block is)
  await expect(page.locator(".cm-content .ps-code-block").first()).toBeVisible();
  const mod = await secondary(page);
  await select(page, [[17, 24]]);
  await page.keyboard.press(`${mod}+/`);
  await expectOnDisk(name, "text\n\n```python\n# x = 1\n# y = 2\n```");
  await page.keyboard.press(`${mod}+/`);
  await expectOnDisk(name, text);
  // a file of code: its language's comment
  const code = name.replace(/\.md$/, ".js");
  writeDoc(code, "let a = 1;\nlet b = 2;");
  await openDoc(page, code, "let a = 1;\nlet b = 2;");
  await select(page, [[0, 0]]);
  await page.keyboard.press(`${mod}+/`);
  await expectOnDisk(code, "// let a = 1;\nlet b = 2;");
});

test("Ctrl-H (Cmd-Option-F on a Mac) opens find with the replacement field in use", async ({ page }, info) => {
  const name = docName(info, "cursors-replace");
  const text = "a cat and a cat";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+h");
  const replace = page.locator("#editor .cm-search input[name=replace]");
  await expect(replace).toBeFocused();
  await page.locator("#editor .cm-search input[name=search]").fill("cat");
  await replace.fill("dog");
  await page.locator("#editor .cm-search button[name=replaceAll]").click();
  await expectOnDisk(name, "a dog and a dog");
  // with the panel open, the key only puts the focus there
  await page.locator("#editor .cm-search input[name=search]").focus();
  await page.keyboard.press("Control+h");
  await expect(replace).toBeFocused();
});

test("Panda's commands at several cursors: Enter in lists, Tab, strong, a link, pairs, wrapping, lines", async ({ page }, info) => {
  const name = docName(info, "cursors-commands");
  const text = "- a\n- b\n\nx y\nx y";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await expect(page.locator(".cm-content .ps-list-marker").first()).toBeVisible();
  const mod = await secondary(page);
  // Enter at the end of both items: each list goes on
  await select(page, [
    [3, 3],
    [7, 7],
  ]);
  await page.keyboard.press("Enter");
  await page.keyboard.type("n");
  await expectOnDisk(name, "- a\n- n\n- b\n- n\n\nx y\nx y");
  // Tab at the two new items: each goes under the item before it
  await page.keyboard.press("Tab");
  await expectOnDisk(name, "- a\n    - n\n- b\n    - n\n\nx y\nx y");
  await page.keyboard.press("Shift+Tab");
  await expectOnDisk(name, "- a\n- n\n- b\n- n\n\nx y\nx y");
  // strong around two selections, and off again
  const t = "- a\n- n\n- b\n- n\n\n";
  const x1 = t.length;
  const x2 = x1 + 4;
  await select(page, [
    [x1, x1 + 1],
    [x2, x2 + 1],
  ]);
  await page.keyboard.press(`${mod}+b`);
  await expectOnDisk(name, t + "**x** y\n**x** y");
  await page.keyboard.press(`${mod}+b`);
  await expectOnDisk(name, t + "x y\nx y");
  // a character typed over selections wraps each
  await page.keyboard.type("_");
  await expectOnDisk(name, t + "_x_ y\n_x_ y");
  // typed over selections (no character of a pair): replaced at each
  await select(page, [
    [x1, x1 + 3],
    [x1 + 6, x1 + 9],
  ]);
  await page.keyboard.type("x");
  await expectOnDisk(name, t + "x y\nx y");
  // a link at each
  await select(page, [
    [x1 + 2, x1 + 3],
    [x2 + 2, x2 + 3],
  ]);
  await page.keyboard.press(`${mod}+k`);
  await page.keyboard.type("u");
  await expectOnDisk(name, t + "x [y](u)\nx [y](u)");
  // a bracket at two cursors closes itself at each, and is typed over
  await select(page, [
    [x1 + 1, x1 + 1],
    [x1 + 13, x1 + 13],
  ]);
  await page.keyboard.type("(q)");
  await expectOnDisk(name, t + "x(q) [y](u)\nx [y(q)](u)");
  // the lines moved up together, then deleted together
  await page.keyboard.press("Alt+ArrowUp");
  await expectOnDisk(name, "- a\n- n\n- b\n- n\nx(q) [y](u)\nx [y(q)](u)\n");
  await page.keyboard.press(`${mod}+Shift+K`);
  await expectOnDisk(name, "- a\n- n\n- b\n- n\n");
});

/** A page with an Apple keyboard (its platform a Mac's, as keys.spec.ts
 * has it): Command for `secondary`, the system's Ctrl keys. */
async function applePage(browser: Browser): Promise<{ page: Page; close: () => Promise<void> }> {
  const context = await newContext(browser);
  await context.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "MacIntel" }));
  const page = await context.newPage();
  return { page, close: () => context.close() };
}

test("an Apple keyboard: VS Code's Mac keys for cursors, lines, comments, replace and going to a line", async ({ browser }, info) => {
  const name = docName(info, "cursors-apple");
  const text = "cat dog\ncat dog\ncat";
  writeDoc(name, text);
  const { page, close } = await applePage(browser);
  await openDoc(page, name, text);
  await expect(page.locator("html")).toHaveAttribute("data-keyboard", "apple");
  // Cmd-Option-Down, Cmd-Option-Up
  await select(page, [[8, 8]]);
  await page.keyboard.press("Meta+Alt+ArrowDown");
  await page.keyboard.press("Meta+Alt+ArrowUp");
  await expect.poll(() => heads(page)).toEqual([0, 8, 16]);
  await page.keyboard.press("Meta+u");
  await expect.poll(() => heads(page)).toEqual([8, 16]);
  await page.keyboard.press("Escape");
  // Cmd-D twice, Cmd-Shift-L, Shift-Option-I (by its key: Option-Shift-I
  // types a character on a Mac)
  await select(page, [[1, 1]]);
  await page.keyboard.press("Meta+d");
  await page.keyboard.press("Meta+d");
  await expect.poll(async () => (await selection(page)).ranges).toEqual([
    [0, 3],
    [8, 11],
  ]);
  await select(page, [[5, 5]]);
  await page.keyboard.press("Meta+Shift+L");
  await expect.poll(async () => (await selection(page)).ranges).toEqual([
    [4, 7],
    [12, 15],
  ]);
  await select(page, [[0, 9]]);
  await page.keyboard.press("Shift+Alt+I");
  await expect.poll(() => heads(page)).toEqual([7, 15]);
  // Cmd-L, Cmd-/
  await select(page, [[1, 1]]);
  await page.keyboard.press("Meta+l");
  await expect.poll(async () => (await selection(page)).ranges).toEqual([[0, 8]]);
  await page.keyboard.press("Meta+/");
  await expectOnDisk(name, "<!-- cat dog -->\ncat dog\ncat");
  await page.keyboard.press("Meta+/");
  await expectOnDisk(name, text);
  // Ctrl-G (no text key of the system's), Cmd-Option-F
  await page.keyboard.press("Control+g");
  await expect(page.locator("#editor .cm-goto-line input")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(page.locator("#editor .cm-goto-line")).toHaveCount(0);
  await page.keyboard.press("Meta+Alt+f");
  await expect(page.locator("#editor .cm-search input[name=replace]")).toBeFocused();
  await close();
});

test("the Mac's kill and yank at several cursors: each one's back at its own", async ({ browser }, info) => {
  const name = docName(info, "cursors-kill");
  const text = "one two\nthree four";
  writeDoc(name, text);
  const { page, close } = await applePage(browser);
  await openDoc(page, name, text);
  await select(page, [
    [4, 4],
    [14, 14],
  ]);
  // Ctrl-K to each line's end: "two" and "four" killed
  await page.keyboard.press("Control+k");
  await expectOnDisk(name, "one \nthree ");
  // Ctrl-Y at the two cursors: each its own
  await page.keyboard.press("Control+y");
  await expectOnDisk(name, text);
  // at one cursor: both, a line each
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+y");
  await expectOnDisk(name, "one two\nthree fourtwo\nfour");
  // Ctrl-T swaps the characters around each cursor
  await select(page, [
    [1, 1],
    [9, 9],
  ]);
  await page.keyboard.press("Control+t");
  await expectOnDisk(name, "noe two\nhtree fourtwo\nfour");
  await close();
});

test("a grid table refuses typing and its keys at several cursors, and says so; one cursor works again", async ({ page }, info) => {
  const name = docName(info, "cursors-grid");
  const text = "+---+---+\n| a | b |\n+===+===+\n| c | d |\n+---+---+\n\nafter";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await expect(page.locator(".cm-content .ps-grid-table").first()).toBeVisible();
  const a = text.indexOf("a |");
  const after = text.indexOf("after");
  await select(page, [
    [a + 1, a + 1],
    [after, after],
  ]);
  await page.keyboard.type("z");
  await expect(page.locator("#notice")).toContainText("act at one cursor");
  await page.keyboard.press("Tab");
  await page.keyboard.press("Enter");
  // nothing changed in the table, nor after it (the change is refused whole)
  expect(await editorText(page)).toBe(text);
  // one cursor: the table's helpers again
  await page.keyboard.press("Escape");
  await select(page, [[a + 1, a + 1]]);
  await page.keyboard.type("bc");
  await expectOnDisk(name, text.replace("+---+---+\n| a | b |\n+===+===+\n| c | d |", "+-----+---+\n| abc | b |\n+=====+===+\n| c   | d |").replace("+---+---+\n\nafter", "+-----+---+\n\nafter"));
});

test("every cursor's line shows its markup, and a second page follows typing at several cursors", async ({ page, browser }, info) => {
  const name = docName(info, "cursors-markup");
  const text = "**a** b\n**c** d\n**e** f";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await fromMenu(page, "Hide markup");
  await expect(page.locator("body")).toHaveAttribute("data-markup", "hidden");
  await select(page, [
    [5, 5],
    [21, 21],
  ]);
  // the stars show at the two cursors, not on the line between
  const lines = page.locator(".cm-content .cm-line");
  await expect(lines.nth(0)).toHaveText("**a** b");
  await expect(lines.nth(2)).toHaveText("**e** f");
  await expect(lines.nth(1)).toHaveText("c d");
  // a second page of the same note
  const other = await newContext(browser);
  const second = await other.newPage();
  await second.goto(hrefOf(name));
  await expect.poll(() => editorText(second)).toBe(text);
  await page.keyboard.type(" and");
  await expect.poll(() => editorText(second)).toBe("**a** and b\n**c** d\n**e** and f");
  await expectOnDisk(name, "**a** and b\n**c** d\n**e** and f");
  await fromMenu(page, "Hide markup");
  await other.close();
});

test("in a TaskPaper outline Cmd-D still marks done; in a note it selects", async ({ page }, info) => {
  const name = `t/${info.project.name}-cursors/list.taskpaper`;
  const text = "Home:\n\t- milk\n\t- bread";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  await line(page, "milk").click();
  await page.keyboard.press(`${mod}+d`);
  await expect.poll(() => editorText(page)).toMatch(/\t- milk @done\(\d{4}-\d\d-\d\d\)\n/);
  expect((await selection(page)).ranges.length).toBe(1);
});

test("more cursors than the bound are refused, and said", async ({ page }, info) => {
  const name = docName(info, "cursors-bound");
  const text = Array.from({ length: 3001 }, () => "cat").join("\n");
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
  await select(page, [[1, 1]]);
  await page.keyboard.press(`${await secondary(page)}+Shift+L`);
  await expect(page.locator("#notice")).toContainText("That would be 3,001 cursors");
  expect((await selection(page)).ranges.length).toBe(1);
});

/** The time from a key's event to the frame after the editor showed what
 * it did, in the page (ms). */
async function timeKey(page: Page, key: string): Promise<number> {
  await page.evaluate(() => {
    const w = window as unknown as { cursorProbe: { key: number; time: number } };
    w.cursorProbe = { key: 0, time: -1 };
    document.addEventListener("keydown", (e) => (w.cursorProbe.key = e.timeStamp), { capture: true, once: true });
    const editor = document.querySelector(".cm-editor")!;
    const seen = new MutationObserver(() => {
      seen.disconnect();
      requestAnimationFrame(() => (w.cursorProbe.time = performance.now() - w.cursorProbe.key));
    });
    seen.observe(editor, { childList: true, subtree: true, characterData: true, attributes: true });
  });
  await page.keyboard.press(key);
  await expect
    .poll(() => page.evaluate(() => (window as unknown as { cursorProbe: { time: number } }).cursorProbe.time), { timeout: 120_000 })
    .toBeGreaterThanOrEqual(0);
  return page.evaluate(() => (window as unknown as { cursorProbe: { time: number } }).cursorProbe.time);
}

test("by hand: how many cursors stay usable (every occurrence selected, then typing)", async ({ page }, info) => {
  test.skip(!process.env["CURSORS_MEASURE"], "a measurement, run by hand: CURSORS_MEASURE=1 scripts/e2e tests/cursors.spec.ts");
  test.setTimeout(900_000);
  const mod = await secondary(page);
  const rows: string[] = [];
  for (const n of (process.env["CURSORS_MEASURE"] === "1" ? "1000,2000,3000" : process.env["CURSORS_MEASURE"]!).split(",").map(Number)) {
    const name = docName(info, `cursors-measure-${n}`);
    const text = Array.from({ length: n }, (_, i) => `cat ${i} and some words after it to make a line`).join("\n");
    writeDoc(name, text);
    await page.goto(hrefOf(name));
    await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/, { timeout: 60_000 });
    await select(page, [[1, 1]]);
    const all = await timeKey(page, `${mod}+Shift+L`);
    if (n > 3000) {
      // (more than the bound: refused, and said)
      await expect(page.locator("#notice")).toContainText("nothing was selected");
      rows.push(`${n} cursors: refused in ${Math.round(all)} ms`);
      continue;
    }
    await expect.poll(async () => (await selection(page)).ranges.length, { timeout: 120_000 }).toBe(n);
    const keys: number[] = [];
    for (const c of ["x", "y", "z"]) keys.push(await timeKey(page, c));
    const back = await timeKey(page, "Backspace");
    await expectOnDisk(name, text.replace(/^cat/gm, "xy"));
    rows.push(`${n} cursors: every occurrence ${Math.round(all)} ms; a key ${keys.map(Math.round).join(", ")} ms; Backspace ${Math.round(back)} ms`);
    console.log(`${info.project.name}: ${rows[rows.length - 1]}`);
    await page.keyboard.press("Escape");
  }
  info.annotations.push({ type: "cursors", description: rows.join("\n") });
  console.log(`${info.project.name}:\n${rows.join("\n")}`);
});

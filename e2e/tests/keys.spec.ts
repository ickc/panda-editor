// Commands and keys (DESIGN's section of that name; commands.ts,
// keymap.ts): Enter goes on with a list or a quote and ends an empty item,
// Tab moves an item in and out (and elsewhere never leaves the text),
// brackets that close themselves, strong, emphasis and a link by their keys,
// a selection wrapped by what is typed over it, finding in the note, the
// key that would save the page taken; and, on an Apple keyboard, Command
// for the commands while the system's text keys (Ctrl with a letter) keep
// their meaning.

import { expect, type Page } from "@playwright/test";

import { docName, expectOnDisk, newContext, openDoc, test, toStart, writeDoc } from "./helpers";
import { tabAtRandom } from "./listprop";

/** The modifier `secondary` is in this page (keymap.ts says which). */
async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** The selection stretched to the end of the note, line by line. */
async function toEnd(page: Page): Promise<void> {
  const lines = await page.locator(".cm-content .cm-line").count();
  for (let i = 0; i < lines; i++) await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Shift+End");
}

/** Puts the cursor at the start of line `n` (from 0) and selects its
 * first `chars` characters. */
async function selectAt(page: Page, n: number, chars: number): Promise<void> {
  await page.locator(".cm-content .cm-line").nth(n).click();
  await page.keyboard.press("Home");
  for (let i = 0; i < chars; i++) await page.keyboard.press("Shift+ArrowRight");
}

test("Enter goes on with a list, a numbered list, a task list and a quote, and an empty item ends it", async ({ page }, info) => {
  const name = docName(info, "keys-enter");
  writeDoc(name, "");
  await openDoc(page, name, "");
  await page.locator(".cm-content").click();
  // each: an item, a second one, Enter in the empty third (it ends), a
  // line break
  await page.keyboard.type("- one\ntwo\n\n\n1. a\nb\n\n\n- [x] t\nu\n\n\n> q\nr\n\n\nend");
  await expectOnDisk(name, "- one\n- two\n\n1. a\n2. b\n\n- [x] t\n- [ ] u\n\n> q\n> r\n\nend");
});

test("Enter in the middle of an item gives the rest to the next one; in code, a line break only", async ({ page }, info) => {
  const name = docName(info, "keys-enter-mid");
  const text = "- one two\n\n```\n- not an item\n```";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await selectAt(page, 0, 0);
  for (let i = 0; i < 5; i++) await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Enter");
  await expectOnDisk(name, "- one\n-  two\n\n```\n- not an item\n```");
  // the reader says the fenced line is code: no marker follows it
  await page.locator(".cm-content .cm-line").nth(4).click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("x");
  await expectOnDisk(name, "- one\n-  two\n\n```\n- not an item\nx\n```");
});

test("Tab moves an item under the one before it, Shift-Tab back out; an empty item goes out by Enter", async ({ page }, info) => {
  const name = docName(info, "keys-tab");
  const text = "- a\n- b\n- c\n\nplain";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await selectAt(page, 1, 0);
  // a level: Panda's own, 4 spaces (the settings file's `indent`)
  await page.keyboard.press("Tab");
  await expectOnDisk(name, "- a\n    - b\n- c\n\nplain");
  // (it is the first of its list now: nothing to go under)
  await page.keyboard.press("Tab");
  await page.keyboard.press("Shift+Tab");
  await expectOnDisk(name, text);
  // the first item has nothing to go under: nothing happens, and the key
  // stays the text's
  await selectAt(page, 0, 0);
  await page.keyboard.press("Tab");
  await page.keyboard.press("End");
  await page.keyboard.type("!");
  await expectOnDisk(name, "- a!\n- b\n- c\n\nplain");
  // two items at once
  await selectAt(page, 1, 0);
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Tab");
  await expectOnDisk(name, "- a!\n    - b\n    - c\n\nplain");
  // Enter after the last: a new item; in it, empty: a level out; again: the list ends
  await page.locator(".cm-content .cm-line").nth(2).click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await expectOnDisk(name, "- a!\n    - b\n    - c\n    - \n\nplain");
  await page.keyboard.press("Enter");
  await expectOnDisk(name, "- a!\n    - b\n    - c\n- \n\nplain");
  await page.keyboard.press("Enter");
  await expectOnDisk(name, "- a!\n    - b\n    - c\n\n\nplain");
});

test("Tab on a numbered item: numbered for the list it goes into, the list it left counted again; under a wide number, that number's width", async ({ page }, info) => {
  const name = docName(info, "keys-tab-numbers");
  const text = "1. a\n2. b\n3. c\n\nAnd:\n\n99. x\n100. y\n101. z";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await selectAt(page, 1, 0);
  await page.keyboard.press("Tab");
  // (`   2. b` under `1. a` would be read as more of a's text)
  await expectOnDisk(name, "1. a\n    1. b\n2. c\n\nAnd:\n\n99. x\n100. y\n101. z");
  await page.keyboard.press("Shift+Tab");
  await expectOnDisk(name, text);
  // under `100. `, 4 spaces is no list in the item: 5
  await selectAt(page, 8, 0);
  await page.keyboard.press("Tab");
  await expectOnDisk(name, "1. a\n2. b\n3. c\n\nAnd:\n\n99. x\n100. y\n     1.   z");
});

test("Tab and Shift-Tab at random items of random lists: the reader still reads every item, the one moved a level in or out", async ({ page }, info) => {
  test.setTimeout(120_000);
  const name = docName(info, "keys-tab-random");
  writeDoc(name, "");
  await openDoc(page, name, "");
  await tabAtRandom(page, Number(process.env.LIST_SEED || 185), Number(process.env.LIST_CASES || 25));
});

test("strong and emphasis by their keys, on and off, around a selection and while typing", async ({ page }, info) => {
  const name = docName(info, "keys-strong");
  const text = "one two three";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  await selectAt(page, 0, 3);
  await page.keyboard.press(`${mod}+b`);
  await expectOnDisk(name, "**one** two three");
  // the selection stayed on the word: the key again takes the markers off
  await page.keyboard.press(`${mod}+b`);
  await expectOnDisk(name, text);
  await page.keyboard.press(`${mod}+i`);
  await expectOnDisk(name, "*one* two three");
  await page.keyboard.press(`${mod}+b`);
  await expectOnDisk(name, "***one*** two three");
  await page.keyboard.press(`${mod}+i`);
  await expectOnDisk(name, "**one** two three");
  // with nothing selected: the key, the words, the key again, plain words
  await page.keyboard.press("End");
  await page.keyboard.type(" ");
  await page.keyboard.press(`${mod}+b`);
  await page.keyboard.type("four");
  await page.keyboard.press(`${mod}+b`);
  await page.keyboard.type(" five ");
  await page.keyboard.press(`${mod}+i`);
  await page.keyboard.type("six");
  await page.keyboard.press(`${mod}+i`);
  await page.keyboard.type(".");
  await expectOnDisk(name, "**one** two three **four** five *six*.");
  // the key twice with nothing between is nothing
  await page.keyboard.press(`${mod}+b`);
  await page.keyboard.press(`${mod}+b`);
  await page.keyboard.type("!");
  await expectOnDisk(name, "**one** two three **four** five *six*.!");
});

test("strong over several blocks: each block's text marked on its own, and off again", async ({ page }, info) => {
  const name = docName(info, "keys-strong-blocks");
  const text = "# Head\n\none\ntwo\n\n- item\n\n```\ncode\n```\n\n> quoted\n\nend";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  // from the heading's text to the end of the note
  await selectAt(page, 0, 0);
  await toEnd(page);
  await page.keyboard.press(`${mod}+b`);
  const marked = "# **Head**\n\n**one\ntwo**\n\n- **item**\n\n```\ncode\n```\n\n> **quoted**\n\n**end**";
  await expectOnDisk(name, marked);
  // the same selection (moved with its text): the key takes them off
  await selectAt(page, 0, 0);
  await toEnd(page);
  await page.keyboard.press(`${mod}+b`);
  await expectOnDisk(name, text);
});

test("inside strong text the key takes its markers off, once the reader has seen it", async ({ page }, info) => {
  const name = docName(info, "keys-unwrap");
  const text = "a **strong word** and _an emphasis_ here";
  writeDoc(name, text);
  await openDoc(page, name, text);
  // (styled: the reader's spans are there)
  await expect(page.locator(".cm-content .ps-strong")).toHaveCount(1);
  const mod = await secondary(page);
  await selectAt(page, 0, 0);
  for (let i = 0; i < 7; i++) await page.keyboard.press("ArrowRight");
  await page.keyboard.press(`${mod}+b`);
  await expectOnDisk(name, "a strong word and _an emphasis_ here");
  await expect(page.locator(".cm-content .ps-emphasis")).toHaveCount(1);
  for (let i = 0; i < 16; i++) await page.keyboard.press("ArrowRight");
  await page.keyboard.press(`${mod}+i`);
  await expectOnDisk(name, "a strong word and an emphasis here");
});

test("a link by its key; a selection wrapped by what is typed over it", async ({ page }, info) => {
  const name = docName(info, "keys-link");
  const text = "one two\nhttps://example.org/a\n$";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  await selectAt(page, 0, 3);
  await page.keyboard.press(`${mod}+k`);
  await page.keyboard.type("u");
  await expectOnDisk(name, "[one](u) two\nhttps://example.org/a\n$");
  // an address selected is the link's address; the cursor is where its text goes
  await selectAt(page, 1, 21);
  await page.keyboard.press(`${mod}+k`);
  await page.keyboard.type("t");
  await expectOnDisk(name, "[one](u) two\n[t](https://example.org/a)\n$");
  // nothing selected: an empty link, the cursor in its brackets
  await page.locator(".cm-content .cm-line").nth(2).click();
  await page.keyboard.press("Home");
  await page.keyboard.press(`${mod}+k`);
  await page.keyboard.type("x");
  await expectOnDisk(name, "[one](u) two\n[t](https://example.org/a)\n[x]()$");
  // typed over a selection: around it, and it stays selected
  await selectAt(page, 0, 5);
  await page.keyboard.type("`");
  await expectOnDisk(name, "`[one]`(u) two\n[t](https://example.org/a)\n[x]()$");
  await page.keyboard.type("**");
  await expectOnDisk(name, "`**[one]**`(u) two\n[t](https://example.org/a)\n[x]()$");
  // (with nothing selected `*` is only itself; a bracket closes itself)
  await page.keyboard.press("End");
  await page.keyboard.type("(*");
  await expectOnDisk(name, "`**[one]**`(u) two(*)\n[t](https://example.org/a)\n[x]()$");
  // a brace typed over a selection goes around it too, once
  await selectAt(page, 2, 3);
  await page.keyboard.type("{");
  await expectOnDisk(name, "`**[one]**`(u) two(*)\n[t](https://example.org/a)\n{[x]}()$");
  await page.keyboard.type("z");
  await expectOnDisk(name, "`**[one]**`(u) two(*)\n[t](https://example.org/a)\n{z}()$");
});

/** Whether the text has the keyboard's focus. */
const inText = (page: Page) => page.evaluate(() => document.activeElement?.classList.contains("cm-content") ?? false);

test("Tab never leaves the text: spaces to the next stop, lines a level in and out; Escape then Tab leaves it", async ({ page }, info) => {
  const name = docName(info, "keys-tab-text");
  const text = "ab\none\ntwo\n\tthree";
  writeDoc(name, text);
  await openDoc(page, name, text);
  // after two characters: two spaces to the next stop, then four
  await selectAt(page, 0, 0);
  await page.keyboard.press("End");
  await page.keyboard.press("Tab");
  await page.keyboard.type("|");
  await page.keyboard.press("Tab");
  await page.keyboard.type("|");
  await expectOnDisk(name, "ab  |   |\none\ntwo\n\tthree");
  expect(await inText(page)).toBe(true);
  // two lines selected: each a level in, and out; once more out, nothing
  await selectAt(page, 1, 0);
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Shift+End");
  await page.keyboard.press("Tab");
  await expectOnDisk(name, "ab  |   |\n    one\n    two\n\tthree");
  await page.keyboard.press("Shift+Tab");
  await expectOnDisk(name, "ab  |   |\none\ntwo\n\tthree");
  await page.keyboard.press("Shift+Tab");
  expect(await inText(page)).toBe(true);
  // a tab at the line's beginning goes by Shift-Tab
  await selectAt(page, 3, 0);
  await page.keyboard.press("Shift+Tab");
  await page.keyboard.type("x");
  await expectOnDisk(name, "ab  |   |\none\ntwo\nxthree");
  expect(await inText(page)).toBe(true);
  // Escape, then Tab: the focus leaves the text (CodeMirror's way out)
  await page.keyboard.press("Escape");
  await page.keyboard.press("Tab");
  expect(await inText(page)).toBe(false);
  await expectOnDisk(name, "ab  |   |\none\ntwo\nxthree");
});

test("Backspace in a line's leading spaces goes back to the stop before, as Tab put them", async ({ page }, info) => {
  const name = docName(info, "keys-backspace-stop");
  const text = "x";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await selectAt(page, 0, 0);
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expectOnDisk(name, "        x");
  await page.keyboard.press("Backspace");
  await expectOnDisk(name, "    x");
  // a stop part way: back to the stop before
  await page.keyboard.type("  ");
  await page.keyboard.press("Backspace");
  await expectOnDisk(name, "    x");
  await page.keyboard.press("Backspace");
  await expectOnDisk(name, "x");
  // after text, one character as always
  await page.keyboard.press("End");
  await page.keyboard.type("  ");
  await page.keyboard.press("Backspace");
  await expectOnDisk(name, "x ");
});

test("brackets close themselves and are typed over; Backspace takes an empty pair; undo", async ({ page }, info) => {
  const name = docName(info, "keys-pairs");
  writeDoc(name, "");
  await openDoc(page, name, "");
  await page.locator(".cm-content").click();
  await page.keyboard.type("- [ ] task\n");
  await expectOnDisk(name, "- [ ] task\n- [ ] ");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await page.keyboard.type("[text](url) and [[x");
  await expectOnDisk(name, "- [ ] task\n\n[text](url) and [[x]]");
  await page.keyboard.type("]]y");
  await expectOnDisk(name, "- [ ] task\n\n[text](url) and [[x]]y");
  // Backspace between an empty pair: both go
  await page.keyboard.type(" (");
  await expectOnDisk(name, "- [ ] task\n\n[text](url) and [[x]]y ()");
  await page.keyboard.press("Backspace");
  await expectOnDisk(name, "- [ ] task\n\n[text](url) and [[x]]y ");
  // not before a word: no closer
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.type("(");
  await expectOnDisk(name, "- [ ] task\n\n[text](url) and [[x]](y ");
});

test("a closer the editor did not add is typed, not skipped; undo takes an auto-closed pair at once", async ({ page }, info) => {
  const name = docName(info, "keys-pairs-own");
  const text = "(a) b";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await selectAt(page, 0, 2);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.type(")");
  await expectOnDisk(name, "(a)) b");
  await page.keyboard.press("End");
  // (a pause: the undo history groups what is typed together)
  await page.waitForTimeout(700);
  await page.keyboard.type(" {");
  await expectOnDisk(name, "(a)) b {}");
  const mod = await secondary(page);
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, "(a)) b");
});

test("finding in the note: the key opens it, Enter goes to what is found, Escape closes it", async ({ page }, info) => {
  const name = docName(info, "keys-find");
  const text = "one two three\ntwo again";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  await toStart(page);
  await page.keyboard.press(`${mod}+f`);
  await expect(page.locator("#editor .cm-search")).toBeVisible();
  await page.keyboard.type("two");
  await expect(page.locator("#editor .cm-searchMatch")).toHaveCount(2);
  await page.keyboard.press("Enter");
  await expect(page.locator("#editor .cm-searchMatch-selected")).toHaveCount(1);
  // the next one, by its key, from the panel
  await page.keyboard.press(`${mod}+g`);
  await page.keyboard.press("Escape");
  await expect(page.locator("#editor .cm-search")).toHaveCount(0);
  // the editor has the focus again, and what was found is selected
  await page.keyboard.type("2");
  await expectOnDisk(name, "one two three\n2 again");
  // from anywhere in the page, too
  await page.locator("#filter").focus();
  await page.keyboard.press(`${mod}+f`);
  await expect(page.locator("#editor .cm-search")).toBeVisible();
});

test("the key that would save the page is taken: typing is saved as it is typed", async ({ page }, info) => {
  const name = docName(info, "keys-save");
  writeDoc(name, "text");
  await openDoc(page, name, "text");
  const mod = await secondary(page);
  await page.evaluate(() => {
    window.addEventListener("keydown", (e) => {
      if (e.key === "s") (window as unknown as { taken: boolean }).taken = e.defaultPrevented;
    });
  });
  await page.locator(".cm-content").click();
  await page.keyboard.press(`${mod}+s`);
  expect(await page.evaluate(() => (window as unknown as { taken: boolean }).taken)).toBe(true);
  await page.locator("#filter").focus();
  await page.evaluate(() => ((window as unknown as { taken: boolean }).taken = false));
  await page.keyboard.press(`${mod}+s`);
  expect(await page.evaluate(() => (window as unknown as { taken: boolean }).taken)).toBe(true);
});

test("an Apple keyboard: Command for the commands, and Ctrl with a letter stays the system's text key", async ({ browser }, info) => {
  const name = docName(info, "keys-apple");
  const text = "one two\nthree four";
  writeDoc(name, text);
  const context = await newContext(browser);
  await context.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "MacIntel" }));
  const page = await context.newPage();
  await openDoc(page, name, text);
  await expect(page.locator("html")).toHaveAttribute("data-keyboard", "apple");
  await page.locator(".cm-content .cm-line").nth(1).click();
  // Ctrl-A and Ctrl-E: the line's start and end
  await page.keyboard.press("Control+a");
  await page.keyboard.type("X");
  await page.keyboard.press("Control+e");
  await page.keyboard.type("Y");
  await expectOnDisk(name, "one two\nXthree fourY");
  // Ctrl-P is a line up, not quick open; Ctrl-B a character back, not strong
  await page.keyboard.press("Control+p");
  await expect(page.locator("#quick-open")).toBeHidden();
  await page.keyboard.type("Z");
  await page.keyboard.press("Control+b");
  await page.keyboard.type("W");
  await expectOnDisk(name, "one twoWZ\nXthree fourY");
  // Ctrl-K: to the line's end
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+k");
  await page.keyboard.type("new");
  await expectOnDisk(name, "new\nXthree fourY");
  // Command: strong, and quick open. (With Shift a browser's event names
  // the letter in upper case, which CodeMirror reads the key by; Playwright
  // names it as it is written here.)
  await page.keyboard.press("Shift+Control+A");
  await page.keyboard.press("Meta+b");
  await expectOnDisk(name, "**new**\nXthree fourY");
  await page.keyboard.press("Meta+p");
  await expect(page.locator("#quick-open")).toBeVisible();
  // the notes' text: Command-Shift-F; Ctrl-Shift-F stays the system's
  // (a character selected)
  await page.keyboard.press("Escape");
  await expect(page.locator("#quick-open")).toBeHidden();
  await page.keyboard.press("Shift+Control+F");
  await expect(page.locator("#quick-open")).toBeHidden();
  await page.keyboard.press("Meta+Shift+F");
  await expect(page.getByRole("dialog", { name: "Search the notes’ text" })).toBeVisible();
  await context.close();
});

test("an Apple keyboard: what Ctrl-K and the other kills took, Ctrl-Y puts back; kills in a row make one", async ({ browser }, info) => {
  const name = docName(info, "keys-yank");
  const text = "one two\nthree four";
  writeDoc(name, text);
  const context = await newContext(browser);
  await context.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "MacIntel" }));
  const page = await context.newPage();
  await openDoc(page, name, text);
  await expect(page.locator("html")).toHaveAttribute("data-keyboard", "apple");
  await page.locator(".cm-content .cm-line").nth(0).click();
  // Ctrl-K twice from the line's start: the line and its break, one kill
  await page.keyboard.press("Control+a");
  await page.keyboard.press("Control+k");
  await page.keyboard.press("Control+k");
  await expectOnDisk(name, "three four");
  await page.keyboard.press("Control+e");
  await page.keyboard.press("Control+y");
  await expectOnDisk(name, "three fourone two\n");
  // a word back with Option, twice: one kill, in the order of the text
  await page.keyboard.press("Control+p");
  await page.keyboard.press("Control+e");
  await page.keyboard.press("Alt+Backspace");
  await page.keyboard.press("Alt+Backspace");
  await expectOnDisk(name, "three \n");
  await page.keyboard.press("Control+y");
  await expectOnDisk(name, "three fourone two\n");
  await context.close();
});

// The formatting commands (DESIGN, "The formatting commands"; commands.ts,
// lists.ts): a block quote, headings, inline code, strikeout, a code
// block, lists and a task's box, each from the command list, on a
// selection and on the cursor's block, undone in one step, at several
// cursors; a task's box clicked; an address pasted over words; the
// spelling's attributes and its switch.

import { expect, type Page } from "@playwright/test";

import { docName, editorDoc, expectOnDisk, expectState, hrefOf, openDoc, pageTest, test, writeDoc } from "./helpers";

async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** Runs a command from the command list by its name's words, the focus
 * back in the text afterwards. */
async function run(page: Page, words: string): Promise<void> {
  await page.keyboard.press("F1");
  const list = page.getByRole("dialog", { name: "Run a command" });
  await list.getByRole("combobox").fill(words);
  await expect(list.locator("[role=option]").first()).toContainText(new RegExp(words.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"), "i"));
  await page.keyboard.press("Enter");
  await expect(list).toBeHidden();
  await expect.poll(() => page.evaluate(() => document.activeElement?.classList.contains("cm-content") ?? false)).toBe(true);
}

/** Sets the selection (pairs of anchor and head; the last is the main
 * one), the text keeping the focus. */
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
}

/** The main cursor's place. */
function head(page: Page): Promise<number> {
  return page.evaluate(() => {
    type View = { state: { selection: { main: { head: number } } } };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    return content.cmTile!.root!.view!.state.selection.main.head;
  });
}

/** Waits until the reader's spans are of the text as it is (the commands
 * ask them: a list's marker drawn as one). */
async function read(page: Page, name: string, text: string): Promise<void> {
  await expectOnDisk(name, text);
  await expectState(page, "saved");
  // (a moment for the styled answer)
  await page.waitForTimeout(150);
}

test("Toggle block quote: the selected lines, the cursor's paragraph, an item's own quote; undo is one step", async ({ page }, info) => {
  const name = docName(info, "format-quote");
  const text = "one\ntwo\n\nthree\n\n- item\n  more";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  // the cursor in "two": its paragraph, both lines
  await select(page, [[5, 5]]);
  await run(page, "toggle block quote");
  await expectOnDisk(name, "> one\n> two\n\nthree\n\n- item\n  more");
  await read(page, name, "> one\n> two\n\nthree\n\n- item\n  more");
  // again: off
  await run(page, "toggle block quote");
  await expectOnDisk(name, text);
  await read(page, name, text);
  // a selection over two paragraphs: one quote, `>` between them
  await select(page, [[0, 13]]);
  await run(page, "toggle block quote");
  await expectOnDisk(name, "> one\n> two\n>\n> three\n\n- item\n  more");
  // undo: one step
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, text);
  await read(page, name, text);
  // in a list item: the quote is the item's, which stays an item
  await select(page, [[text.indexOf("item") + 1, text.indexOf("item") + 1]]);
  await run(page, "toggle block quote");
  await expectOnDisk(name, "one\ntwo\n\nthree\n\n- > item\n  > more");
});

test("headings: a level set, changed, again plain; a setext heading made ATX; at several cursors", async ({ page }, info) => {
  const name = docName(info, "format-headings");
  const text = "Title\n\nSub\n---\n\na\n\nb";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  await select(page, [[2, 2]]);
  await run(page, "heading 2");
  await expectOnDisk(name, "## Title\n\nSub\n---\n\na\n\nb");
  await read(page, name, "## Title\n\nSub\n---\n\na\n\nb");
  await run(page, "heading 3");
  await expectOnDisk(name, "### Title\n\nSub\n---\n\na\n\nb");
  await read(page, name, "### Title\n\nSub\n---\n\na\n\nb");
  // the same level again: plain text
  await run(page, "heading 3");
  await expectOnDisk(name, text);
  await read(page, name, text);
  // a setext heading (level 2, the reader says) made level 1: its
  // underline goes
  await select(page, [[8, 8]]);
  await run(page, "heading 1");
  await expectOnDisk(name, "Title\n\n# Sub\n\na\n\nb");
  await read(page, name, "Title\n\n# Sub\n\na\n\nb");
  // "plain text": no heading
  await run(page, "plain text, no heading");
  await expectOnDisk(name, "Title\n\nSub\n\na\n\nb");
  await read(page, name, "Title\n\nSub\n\na\n\nb");
  // at two cursors, each line; undo, one step
  await select(page, [
    [12, 12],
    [15, 15],
  ]);
  await run(page, "heading 4");
  await expectOnDisk(name, "Title\n\nSub\n\n#### a\n\n#### b");
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, "Title\n\nSub\n\na\n\nb");
});

test("inline code, strikeout and a code block, on and off", async ({ page }, info) => {
  const name = docName(info, "format-code");
  const text = "say a`b here\n\nline one\nline two";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  // a backtick in the selection: a longer run around it
  await select(page, [[4, 7]]);
  await run(page, "inline code");
  await expectOnDisk(name, "say ``a`b`` here\n\nline one\nline two");
  await read(page, name, "say ``a`b`` here\n\nline one\nline two");
  // in code: its backticks go
  await run(page, "inline code");
  await expectOnDisk(name, text);
  await read(page, name, text);
  // strikeout around a word, and off
  await select(page, [[0, 3]]);
  await run(page, "strikeout");
  await expectOnDisk(name, "~~say~~ a`b here\n\nline one\nline two");
  await run(page, "strikeout");
  await expectOnDisk(name, text);
  await read(page, name, text);
  // a code block around the cursor's paragraph, then its fences off
  await select(page, [[16, 16]]);
  await run(page, "a code block");
  await expectOnDisk(name, "say a`b here\n\n```\nline one\nline two\n```");
  await read(page, name, "say a`b here\n\n```\nline one\nline two\n```");
  await run(page, "a code block");
  await expectOnDisk(name, text);
  // undo: the fences back, at once
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, "say a`b here\n\n```\nline one\nline two\n```");
});

test("lists: made, changed, ticked, plain again; at several cursors; one undo each", async ({ page }, info) => {
  const name = docName(info, "format-lists");
  const text = "one\n\ntwo\nwrapped\n\nthree";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  await select(page, [[0, text.length]]);
  await run(page, "a bullet list");
  // a paragraph is one item: its second line under its text
  let now = "- one\n\n- two\n  wrapped\n\n- three";
  await expectOnDisk(name, now);
  await read(page, name, now);
  await select(page, [[0, now.length]]);
  await run(page, "a numbered list");
  now = "1. one\n\n2. two\n   wrapped\n\n3. three";
  await expectOnDisk(name, now);
  await read(page, name, now);
  await select(page, [[0, now.length]]);
  await run(page, "a task list");
  now = "- [ ] one\n\n- [ ] two\n      wrapped\n\n- [ ] three";
  await expectOnDisk(name, now);
  await read(page, name, now);
  // a task ticked at the cursor, then at two cursors (one ticked
  // already: both ticked), then both unticked
  await select(page, [[3, 3]]);
  await run(page, "tick the task");
  now = "- [x] one\n\n- [ ] two\n      wrapped\n\n- [ ] three";
  await expectOnDisk(name, now);
  await read(page, name, now);
  await select(page, [
    [3, 3],
    [now.indexOf("two"), now.indexOf("two")],
  ]);
  await run(page, "tick the task");
  now = "- [x] one\n\n- [x] two\n      wrapped\n\n- [ ] three";
  await expectOnDisk(name, now);
  await page.keyboard.press(`${mod}+z`);
  now = "- [x] one\n\n- [ ] two\n      wrapped\n\n- [ ] three";
  await expectOnDisk(name, now);
  await read(page, name, now);
  // the same kind again: plain, the wrapped line back at the margin
  await select(page, [[0, now.length]]);
  await run(page, "a task list");
  await expectOnDisk(name, text);
});

test("at several cursors: a quote, a list, inline code, strikeout and a code block at each, one undo each", async ({ page }, info) => {
  const name = docName(info, "format-several");
  const text = "aa\n\nbb\n\ncc";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  const at = (t: string, w: string) => t.indexOf(w);
  // a cursor in "aa" and one in "cc"
  await select(page, [
    [1, 1],
    [at(text, "cc") + 1, at(text, "cc") + 1],
  ]);
  await run(page, "toggle block quote");
  await expectOnDisk(name, "> aa\n\nbb\n\n> cc");
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, text);
  await run(page, "a bullet list");
  await expectOnDisk(name, "- aa\n\nbb\n\n- cc");
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, text);
  await run(page, "a code block");
  await expectOnDisk(name, "```\naa\n```\n\nbb\n\n```\ncc\n```");
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, text);
  // selections of each word: inline code, strikeout, each
  await select(page, [
    [0, 2],
    [at(text, "cc"), at(text, "cc") + 2],
  ]);
  await run(page, "inline code");
  await expectOnDisk(name, "`aa`\n\nbb\n\n`cc`");
  await run(page, "inline code");
  await expectOnDisk(name, text);
  await run(page, "strikeout");
  await expectOnDisk(name, "~~aa~~\n\nbb\n\n~~cc~~");
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, text);
});

pageTest("a click on a task's box ticks it, leaves the cursor where it was, and is undone in one step", async ({ page }, info) => {
  const name = docName(info, "format-box");
  const text = "intro\n\n- [ ] to do\n- [x] done";
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(page.locator("body")).toHaveAttribute("data-markup", "hidden");
  await expectState(page, "saved");
  const mod = await secondary(page);
  await select(page, [[2, 2]]);
  const box = page.locator(".cm-content .cm-line").nth(2).locator(".pd-task");
  await expect(box).toHaveAttribute("aria-checked", "false");
  await box.click();
  await expectOnDisk(name, text.replace("- [ ] to do", "- [x] to do"));
  await expect(box).toHaveAttribute("aria-checked", "true");
  // the cursor stayed in "intro" (no markup shown under the pointer)
  expect(await head(page)).toBe(2);
  await expect(box).toBeVisible();
  // the text still has the focus: undo takes the tick back
  await expect.poll(() => page.evaluate(() => document.activeElement?.classList.contains("cm-content") ?? false)).toBe(true);
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, text);
  await expect(box).toHaveAttribute("aria-checked", "false");
});

/** `text` pasted over the selection `ranges`, by the keys, as a person
 * would: copied from a field first (a paste event made by a script has
 * no data in Firefox). */
async function pasteOver(page: Page, ranges: [number, number][], text: string): Promise<void> {
  const mod = await secondary(page);
  await page.evaluate((text) => {
    const field = document.createElement("textarea");
    field.id = "copy-from";
    field.value = text;
    document.body.append(field);
    field.focus();
    field.select();
  }, text);
  await page.keyboard.press(`${mod}+c`);
  await page.evaluate(() => document.getElementById("copy-from")?.remove());
  await select(page, ranges);
  await page.keyboard.press(`${mod}+v`);
}

test("an address pasted over words makes a link; undo leaves it pasted plainly; not in code, nor text that is no address", async ({ page }, info) => {
  const name = docName(info, "format-paste");
  const text = "see the docs and `code` here";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const mod = await secondary(page);
  await pasteOver(page, [[8, 12]], "https://example.org/a");
  await expectOnDisk(name, "see the [docs](https://example.org/a) and `code` here");
  // undo once: the address as a plain paste would have left it
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, "see the https://example.org/a and `code` here");
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, text);
  await read(page, name, text);
  // in code: a plain paste
  await pasteOver(page, [[18, 22]], "https://example.org/b");
  await expectOnDisk(name, "see the docs and `https://example.org/b` here");
  // not an address alone: a plain paste
  await pasteOver(page, [[0, 3]], "look at https://example.org");
  await expect.poll(() => editorDoc(page)).toBe("look at https://example.org the docs and `https://example.org/b` here");
});

test("spelling: the text checked but its code, formulas and addresses; a file of code not; the switch kept across a reload", async ({ page }, info) => {
  const name = docName(info, "format-spelling");
  const text = "Some wrods with `cdoe` and $x^2$ and [a link](https://example.org).\n\n```\nnot checked\n```";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const content = page.locator(".cm-content");
  await expect(content).toHaveAttribute("spellcheck", "true");
  // nothing rewrites what is typed (CodeMirror's, kept)
  await expect(content).toHaveAttribute("autocorrect", "off");
  await expect(content).toHaveAttribute("autocapitalize", "off");
  // what is not words is left out
  await expect(page.locator(".cm-content .ps-code").first()).toHaveAttribute("spellcheck", "false");
  await expect(page.locator(".cm-content .ps-inline-math").first()).toHaveAttribute("spellcheck", "false");
  await expect(page.locator(".cm-content .ps-link-destination").first()).toHaveAttribute("spellcheck", "false");
  await expect(page.locator(".cm-content .cm-line.ps-code-block").first()).toHaveAttribute("spellcheck", "false");
  // the words themselves are checked (as the browser sees it)
  const checked = await page.locator(".cm-content .cm-line").first().evaluate((l) => (l as HTMLElement).spellcheck);
  expect(checked).toBe(true);
  // the switch: off, and still off after a reload. Off, the text's nodes
  // are drawn anew: WebKit keeps a misspelled word's mark on its node
  // after `spellcheck` is off (seen on the Mac: DESIGN, "Spelling")
  await page.locator(".cm-content").click();
  // (the words' text node taken out of the document at the switch: a
  // node taken out loses WebKit's marks, wherever CodeMirror puts it back)
  const tagged = await page.evaluate(() => {
    const w = window as unknown as { spellNode: Node | null; spellOut: boolean };
    const walker = document.createTreeWalker(document.querySelector(".cm-content .cm-line")!, NodeFilter.SHOW_TEXT);
    w.spellNode = walker.nextNode();
    w.spellOut = false;
    new MutationObserver((records) => {
      for (const r of records) for (const n of r.removedNodes) if (n === w.spellNode || n.contains(w.spellNode)) w.spellOut = true;
    }).observe(document.querySelector(".cm-content")!, { childList: true, subtree: true });
    return w.spellNode?.textContent ?? "";
  });
  expect(tagged).toContain("Some wrods");
  await run(page, "check spelling");
  await expect(content).toHaveAttribute("spellcheck", "false");
  await expect.poll(() => page.evaluate(() => (window as unknown as { spellOut: boolean }).spellOut)).toBe(true);
  await expect(page.locator(".cm-content .pd-fresh")).toHaveCount(0);
  await page.reload();
  await expect(page.locator(".cm-content")).toHaveAttribute("spellcheck", "false");
  await expect(page.locator("body")).toHaveAttribute("data-spelling", "off");
  await page.locator(".cm-content").click();
  await run(page, "check spelling");
  await expect(page.locator(".cm-content")).toHaveAttribute("spellcheck", "true");

  // a file of code: never checked, and no formatting command offered
  const code = docName(info, "format-spelling").replace(/\.md$/, ".py");
  writeDoc(code, "def f():\n    return 1\n");
  await openDoc(page, code, "def f():\n    return 1\n");
  await expect(page.locator(".cm-content")).not.toHaveAttribute("spellcheck", "true");
  await page.keyboard.press("F1");
  const list = page.getByRole("dialog", { name: "Run a command" });
  await list.getByRole("combobox").fill("toggle block quote");
  await expect(page.locator("#quick-summary")).toHaveText("No command’s name holds those words.");
  await page.keyboard.press("Escape");
});

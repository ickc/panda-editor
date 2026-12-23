// The person's settings file (DESIGN, "The person's settings file") and
// their keymap beside it (DESIGN, "Commands and keys"): the core reads and
// watches them, and every page takes the new values without a reload. They
// change the look and the keys of every page of the one server the tests
// share, so this runs in the project that comes after all the others
// (playwright.config.ts), in WebKit, one test at a time, and puts the
// files back as they were (not there) at the end.

import * as fs from "node:fs";

import { expect, type Page } from "@playwright/test";

import { docName, editorText, expectOnDisk, hrefOf, newContext, openDoc, preview, tableCells, test, writeDoc } from "./helpers";
import { tabAtRandom } from "./listprop";

test.describe.configure({ mode: "serial" });

const file = process.env.PANDA_SETTINGS ?? "";

function settings(text: string): void {
  // as an editor saves: another file renamed over it
  fs.writeFileSync(`${file}.tmp`, text);
  fs.renameSync(`${file}.tmp`, file);
}

/** The keymap, in the settings file's folder. */
const keymapFile = file.replace(/[^/]*$/, "keymap.json");

function keymap(blocks: unknown): void {
  fs.writeFileSync(`${keymapFile}.tmp`, typeof blocks === "string" ? blocks : JSON.stringify(blocks));
  fs.renameSync(`${keymapFile}.tmp`, keymapFile);
}

test.afterAll(() => {
  fs.rmSync(file, { force: true });
  fs.rmSync(keymapFile, { force: true });
});

const background = (page: Page, selector: string) =>
  page.evaluate((s) => getComputedStyle(document.querySelector(s)!).backgroundColor, selector);
const previewBody = (page: Page, property: "backgroundColor" | "fontSize" | "fontFamily") =>
  preview(page)
    .locator("body")
    .evaluate((b, p) => getComputedStyle(b)[p], property);
const editor = (page: Page, selector: string, property: "fontSize" | "fontFamily") =>
  page.evaluate(([s, p]) => getComputedStyle(document.querySelector(s!)!)[p as "fontSize"], [selector, property]);

async function openNote(page: Page, name: string): Promise<void> {
  writeDoc(name, "# Settings\n\nA paragraph.\n");
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("# Settings\n\nA paragraph.\n");
  await expect(preview(page).locator("h1")).toHaveText("Settings");
}

test("the file says where it is, and a ground it forces applies at once", async ({ page }, info) => {
  expect(file).not.toBe("");
  fs.rmSync(file, { force: true });
  await openNote(page, docName(info, "settings-ground"));
  await page.locator("#mark").click();
  await page.getByRole("menuitem", { name: /^Settings/ }).click();
  const menu = page.getByRole("menu", { name: "Settings" });
  await expect(menu).toContainText(file);
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  await expect.poll(() => background(page, "#editor")).toBe("rgb(28, 28, 28)");
  settings(JSON.stringify({ write: { ground: "paper" }, read: { ground: "ink" } }));
  await expect.poll(() => background(page, "#editor")).toBe("rgb(255, 255, 255)");
  await expect.poll(() => previewBody(page, "backgroundColor")).toBe("rgb(28, 28, 28)");
  await expect.poll(() => background(page, "#preview-pane")).toBe("rgb(28, 28, 28)");
  // a page opened now has them from the start
  const other = await page.context().newPage();
  await openNote(other, docName(info, "settings-ground"));
  await expect.poll(() => background(other, "#editor")).toBe("rgb(255, 255, 255)");
  await other.close();
});

test("the text's size and the ground chosen in the menu: at once, and in the file, the rest of it as it was", async ({ page }, info) => {
  settings('{\n  "read": { "font": "Georgia" },\n  "indent": 2\n}\n');
  await openNote(page, docName(info, "settings-menu"));
  await page.locator("#mark").click();
  await page.getByRole("menuitem", { name: /^Settings/ }).click();
  const menu = page.getByRole("menu", { name: "Settings" });
  // twice: the menu stays for another step, on the same item
  await menu.getByRole("menuitem", { name: /^Larger text/ }).click();
  await expect(menu).toContainText("Writing 17, reading 18");
  await expect(menu.getByRole("menuitem", { name: /^Larger text/ })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(menu).toContainText("Writing 18, reading 19");
  await expect.poll(() => editor(page, "#editor .cm-editor", "fontSize")).toBe("18px");
  await expect.poll(() => previewBody(page, "fontSize")).toBe("19px");
  await expect(menu.getByRole("menuitemradio", { name: "Write on dark, read on light" })).toHaveAttribute("aria-checked", "true");
  await menu.getByRole("menuitemradio", { name: "Light", exact: true }).click();
  await expect.poll(() => background(page, "#editor")).toBe("rgb(255, 255, 255)");
  expect(fs.readFileSync(file, "utf8")).toBe(
    '{\n  "write": { "ground": "paper", "size": 18 },\n  "read": { "ground": "paper", "size": 19, "font": "Georgia" },\n  "indent": 2\n}\n',
  );
});

test("a font and a size, for the editor and for the preview", async ({ page }, info) => {
  await openNote(page, docName(info, "settings-font"));
  settings(
    JSON.stringify({
      write: { font: "Georgia, serif", size: 20 },
      read: { font: "'Courier New', monospace", size: 22 },
    }),
  );
  await expect.poll(() => editor(page, "#editor .cm-editor", "fontSize")).toBe("20px");
  await expect.poll(() => editor(page, "#editor .cm-scroller", "fontFamily")).toContain("Georgia");
  await expect.poll(() => previewBody(page, "fontSize")).toBe("22px");
  await expect.poll(() => previewBody(page, "fontFamily")).toContain("Courier New");
  // the font left out: Panda's own again
  settings(JSON.stringify({ write: { size: 20 } }));
  await expect.poll(() => editor(page, "#editor .cm-scroller", "fontFamily")).toContain("monospace");
  await expect.poll(() => previewBody(page, "fontSize")).toBe("17px");
});

test("the code font: code in the preview, code spans in the editor, a file of code; the writing keeps its own", async ({ page }, info) => {
  const name = docName(info, "settings-code");
  writeDoc(name, "# Code\n\nSome `code` here.\n\n```\nblock\n```\n");
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("pre code")).toHaveText("block");
  settings(JSON.stringify({ code: { font: "'Courier New', monospace" } }));
  const inPreview = (s: string) =>
    preview(page)
      .locator(s)
      .first()
      .evaluate((e) => getComputedStyle(e).fontFamily);
  await expect.poll(() => inPreview("pre code")).toContain("Courier New");
  await expect.poll(() => inPreview("p code")).toContain("Courier New");
  await expect.poll(() => editor(page, "#editor .ps-code", "fontFamily")).toContain("Courier New");
  await expect.poll(() => editor(page, "#editor .ps-code-block", "fontFamily")).toContain("Courier New");
  // the writing's own font is Panda's list, not the code font
  expect(await editor(page, "#editor .cm-scroller", "fontFamily")).not.toContain("Courier New");
  expect(await editor(page, "#editor .cm-scroller", "fontFamily")).toContain("monospace");
  // a file of code, shown as text
  const code = name.replace(/\.md$/, ".py");
  writeDoc(code, "print(1)\n");
  await page.goto(hrefOf(code));
  await expect.poll(() => editorText(page)).toBe("print(1)\n");
  await expect.poll(() => editor(page, "#editor .pd-text .cm-scroller", "fontFamily")).toContain("Courier New");
  // left out: Panda's own again
  settings("{}");
  await expect.poll(() => editor(page, "#editor .pd-text .cm-scroller", "fontFamily")).not.toContain("Courier New");
});

/** The path of the first glyph of the preview's first formula. */
const firstGlyph = (page: Page) =>
  preview(page)
    .locator("mjx-container svg path")
    .first()
    .getAttribute("d");

test("the math font: schola draws the formulas; an unknown name is named", async ({ page }, info) => {
  settings("{}");
  const name = docName(info, "settings-math");
  // (a fraktur letter: a glyph of a file MathJax would load on demand)
  writeDoc(name, "# Math\n\nA formula $x^2 + \\mathfrak{A}$ here.\n");
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("mjx-container svg")).toHaveCount(1);
  const tex = await firstGlyph(page);
  settings(JSON.stringify({ math: { font: "schola" } }));
  await expect.poll(() => firstGlyph(page)).not.toBe(tex);
  await expect(preview(page).locator(".math-error")).toHaveCount(0);
  // a fresh page with the setting: drawn with it from the start
  await page.reload();
  await expect(preview(page).locator("mjx-container svg")).toHaveCount(1);
  const schola = await firstGlyph(page);
  expect(schola).not.toBe(tex);
  // an unknown name: said, naming the known ones; the font stays
  settings(JSON.stringify({ math: { font: "cm" } }));
  await expect(page.locator("#notice")).toContainText('"pagella", "schola", "stix2" or "termes"');
  expect(await firstGlyph(page)).toBe(schola);
  // left out: the TeX font again
  settings("{}");
  await expect.poll(() => firstGlyph(page)).toBe(tex);
});

test("by hand: the time to the first formula with each math font", async ({ browser }, info) => {
  test.skip(!process.env["MATH_FONT_MEASURE"], "a measurement, run by hand: MATH_FONT_MEASURE=1 scripts/e2e --project=settings --no-deps tests/settings.spec.ts");
  const name = docName(info, "settings-math-time");
  writeDoc(name, "# Math\n\nA formula $x^2 + \\int_0^1 f(t)\\,dt$ here.\n");
  const said: string[] = [];
  for (const font of Array.from({ length: 5 }, () => ["tex", "schola", "fira", "newcm"]).flat()) {
    settings(JSON.stringify({ math: { font } }));
    // a new browser each time: nothing of the page's code cached
    const context = await newContext(browser);
    const page = await context.newPage();
    await page.setViewportSize({ width: 1280, height: 800 });
    const at = Date.now();
    await page.goto(hrefOf(name));
    await expect(preview(page).locator("mjx-container svg")).toHaveCount(1, { timeout: 30_000 });
    said.push(`${font} ${Date.now() - at}`);
    await context.close();
  }
  settings("{}");
  console.log(said.join("\n"));
  info.annotations.push({ type: "measure", description: said.join(", ") });
});

test("a level of indentation: 2 spaces, the tab character; Tab in a list, outside it and in a file of text, Shift-Tab back", async ({ page }, info) => {
  const name = docName(info, "settings-indent");
  const text = "- a\n- b\n\n1. one\n2. two\n\nplain";
  writeDoc(name, text);
  await page.setViewportSize({ width: 1280, height: 800 });
  await openDoc(page, name, text);
  const line = (n: number) => page.locator(".cm-content .cm-line").nth(n);
  const tab = async (n: number, key = "Tab") => {
    await line(n).click();
    await page.keyboard.press("End");
    await page.keyboard.press(key);
  };
  /** Tab on b until the page has the setting (Shift-Tab puts it back
   * meanwhile): what it gave. */
  const ready = (want: string) =>
    expect
      .poll(async () => {
        await tab(1);
        const t = await editorText(page);
        await tab(1, "Shift+Tab");
        return t.split("\n")[1];
      })
      .toBe(want);
  settings(JSON.stringify({ indent: 2 }));
  await ready("  - b");
  await expectOnDisk(name, text);
  // outside a list: spaces to the next stop of 2
  await tab(6);
  await expectOnDisk(name, "- a\n- b\n\n1. one\n2. two\n\nplain ");
  await page.keyboard.press("Backspace");
  await tab(1);
  await expectOnDisk(name, "- a\n  - b\n\n1. one\n2. two\n\nplain");
  // under `1. `, 2 is no list in the item: its width, 3
  await tab(4);
  await expectOnDisk(name, "- a\n  - b\n\n1. one\n   1. two\n\nplain");
  await tab(4, "Shift+Tab");
  await tab(1, "Shift+Tab");
  await expectOnDisk(name, text);
  settings(JSON.stringify({ indent: "tab" }));
  await ready("\t- b");
  await expectOnDisk(name, text);
  await tab(4);
  await expectOnDisk(name, "- a\n- b\n\n1. one\n\t1. two\n\nplain");
  await tab(4, "Shift+Tab");
  await expectOnDisk(name, text);
  // outside a list: the tab character
  await tab(6);
  await expectOnDisk(name, "- a\n- b\n\n1. one\n2. two\n\nplain\t");
  await page.keyboard.press("Backspace");
  await expectOnDisk(name, text);
  // a file of text: its lines go in by a tab too
  const file = docName(info, "settings-indent").replace(/\.md$/, ".txt");
  writeDoc(file, "one\ntwo");
  await openDoc(page, file, "one\ntwo");
  // (a selection over both lines: from the first, a line down)
  await line(0).click();
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Tab");
  await expectOnDisk(file, "\tone\n\ttwo");
  await page.keyboard.press("Shift+Tab");
  await expectOnDisk(file, "one\ntwo");
  settings("{}");
});

test('"paste": "plain": a paste of HTML is its plain text; back to Markdown without it', async ({ page }, info) => {
  const name = docName(info, "settings-paste");
  writeDoc(name, "");
  await page.setViewportSize({ width: 1280, height: 800 });
  await openDoc(page, name, "");
  /** The note emptied, then a paste event of `<b>bold</b>` in it (as
   * pastehtml.spec.ts makes one): what the note holds a moment later
   * (the conversion's code is fetched at the first). */
  const pasted = () =>
    page.evaluate(async () => {
      type View = { dispatch: (spec: unknown) => void; focus: () => void; state: { doc: { length: number; toString: () => string } } };
      const view = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
      view.dispatch({ changes: { from: 0, to: view.state.doc.length }, selection: { anchor: 0 } });
      view.focus();
      const dt = new DataTransfer();
      dt.setData("text/html", "<b>bold</b>");
      dt.setData("text/plain", "bold");
      document.querySelector(".cm-content")!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true }));
      await new Promise((r) => setTimeout(r, 500));
      return view.state.doc.toString();
    });
  // (until the page has the setting, a paste is Markdown)
  settings(JSON.stringify({ paste: "plain" }));
  await expect.poll(pasted).toBe("bold");
  await expectOnDisk(name, "bold");
  settings("{}");
  await expect.poll(pasted).toBe("**bold**");
  await expectOnDisk(name, "**bold**");
});

for (const indent of [2, "tab"] as const) {
  test(`Tab and Shift-Tab at random items of random lists, a level of ${indent}: the reader still reads every item, the one moved a level in or out`, async ({ page }, info) => {
    test.setTimeout(180_000);
    const name = docName(info, `settings-indent-random-${indent}`);
    writeDoc(name, "- a\n- b");
    await page.setViewportSize({ width: 1280, height: 800 });
    await openDoc(page, name, "- a\n- b");
    settings(JSON.stringify({ indent }));
    // (the page has it: Tab on the second item goes in by it)
    await expect
      .poll(async () => {
        await page.locator(".cm-content .cm-line").nth(1).click();
        await page.keyboard.press("Tab");
        const t = await editorText(page);
        await page.keyboard.press("Shift+Tab");
        return t;
      })
      .toBe(`- a\n${indent === "tab" ? "\t" : "  "}- b`);
    await tabAtRandom(page, Number(process.env.LIST_SEED || 1185), Number(process.env.LIST_CASES || 25));
    settings("{}");
  });
}

test("bad JSON: a notice that says so, and the look stays", async ({ page }, info) => {
  settings(JSON.stringify({ write: { size: 20 } }));
  await openNote(page, docName(info, "settings-bad"));
  await expect.poll(() => editor(page, "#editor .cm-editor", "fontSize")).toBe("20px");
  settings('{"write": {"size": 13,}}');
  await expect(page.locator("#notice")).toContainText("not valid JSON");
  expect(await editor(page, "#editor .cm-editor", "fontSize")).toBe("20px");
  // a value out of range is named
  settings(JSON.stringify({ write: { size: 99 } }));
  await expect(page.locator("#notice")).toContainText('"write.size" is 99');
  expect(await editor(page, "#editor .cm-editor", "fontSize")).toBe("20px");
  // put right: the notice goes
  settings(JSON.stringify({ write: { size: 18 } }));
  await expect.poll(() => editor(page, "#editor .cm-editor", "fontSize")).toBe("18px");
  await expect(page.locator("#notice")).toBeHidden();
});

test("a keymap of one's own: a key bound, a key unbound, what is not understood named", async ({ page }, info) => {
  fs.rmSync(file, { force: true });
  const name = docName(info, "settings-keymap");
  writeDoc(name, "one two");
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("one two");
  const select = async () => {
    await page.locator(".cm-content .cm-line").first().click();
    await page.keyboard.press("Home");
    for (let i = 0; i < 3; i++) await page.keyboard.press("Shift+ArrowRight");
  };
  // Panda's own key first
  await select();
  await page.keyboard.press("Control+b");
  await expectOnDisk(name, "**one** two");
  await page.keyboard.press("Control+b");
  await expectOnDisk(name, "one two");
  // the person's: F6 is strong, Ctrl-B is nothing of Panda's, F7 opens a
  // file by name anywhere, and a sequence of keys is a key
  keymap([
    { context: "editor", bindings: { f6: "format.strong", "secondary-b": null, "ctrl-k ctrl-e": "format.emphasis" } },
    { bindings: { f7: "note.quick_open", f8: "no.such", "hyper-x": "note.save" } },
    { context: "tree", bindings: { f9: "note.save" } },
  ]);
  await expect(page.locator("#notice")).toContainText('binds f8 to "no.such", which is no command');
  await expect(page.locator("#notice")).toContainText('"hyper" is not a modifier');
  await expect(page.locator("#notice")).toContainText('context "tree" is not known');
  await page.keyboard.press("F6");
  await expectOnDisk(name, "**one** two");
  await page.keyboard.press("F6");
  await expectOnDisk(name, "one two");
  await page.keyboard.press("Control+b");
  await page.keyboard.press("Control+k");
  await page.keyboard.press("Control+e");
  await expectOnDisk(name, "*one* two");
  await page.keyboard.press("Control+k");
  await page.keyboard.press("Control+e");
  await expectOnDisk(name, "one two");
  // (Ctrl-K began that sequence, so by itself it is a link's key no more)
  await expect(page.locator("#notice")).toContainText("ctrl-k begins");
  await page.keyboard.press("F7");
  await expect(page.locator("#quick-open")).toBeVisible();
  await page.keyboard.press("Escape");
  // a page opened now has them from the start
  const other = await page.context().newPage();
  await other.goto(hrefOf(name));
  await expect.poll(() => editorText(other)).toBe("one two");
  await expect(other.locator("#notice")).toContainText("no.such");
  await other.locator("#filter").focus();
  await other.keyboard.press("F7");
  await expect(other.locator("#quick-open")).toBeVisible();
  await other.close();
  // bad JSON: a sentence, and the keys stay
  keymap("[{");
  await expect(page.locator("#notice")).toContainText("keymap.json: it is not valid JSON");
  await select();
  await page.keyboard.press("F6");
  await expectOnDisk(name, "**one** two");
  // put right, with nothing in it: Panda's own keys again, the notice gone
  keymap([]);
  await expect(page.locator("#notice")).toBeHidden();
  await page.keyboard.press("F6");
  await page.keyboard.press("Control+b");
  await expectOnDisk(name, "one two");
});

// The tabs' commands have no key in a browser (DESIGN, "Tabs inside one
// page": its own tabs' keys are its own); a keymap can bind them. A page's
// command that does nothing leaves its key to the browser, or to the
// application's menu (keymap.ts): the last tab's close is the window's, the
// tab keys with one tab the system's.
test("the tabs' commands in a keymap; one that does nothing leaves its key to the browser", async ({ page }, info) => {
  fs.rmSync(file, { force: true });
  const a = docName(info, "settings-tabs-a");
  const b = docName(info, "settings-tabs-b");
  writeDoc(a, "# A\n");
  writeDoc(b, "# B\n");
  await page.goto(hrefOf(a));
  await expect.poll(() => editorText(page)).toBe("# A\n");
  keymap([{ bindings: { f6: "tab.next", f7: "tab.close", f8: "tab.new" } }]);
  // whether the page took each key (its default prevented), as the browser
  // or the application's menu would see it after the page
  await page.evaluate(() => {
    const w = window as unknown as { taken: string[] };
    w.taken = [];
    window.addEventListener("keydown", (e) => w.taken.push(`${e.key} ${e.defaultPrevented ? "taken" : "left"}`));
  });
  const taken = () => page.evaluate(() => (window as unknown as { taken: string[] }).taken.splice(0));
  await page.locator(".cm-content").click();
  // (the keymap read: F8 is quick open into a new tab)
  await expect(async () => {
    await page.keyboard.press("F8");
    await expect(page.getByRole("dialog", { name: "Open a file in a new tab" })).toBeVisible({ timeout: 1000 });
  }).toPass();
  // one tab: F6 does nothing, and is left
  await page.keyboard.press("Escape");
  await taken();
  await page.keyboard.press("F6");
  expect(await taken()).toEqual(["F6 left"]);
  await expect(page).toHaveTitle(`${a} · Panda`);
  // a second tab: they act, and are taken
  await page.keyboard.press("F8");
  await page.locator("#quick-input").fill(b);
  await expect(page.locator("#quick-list [role=option]").first()).toHaveAttribute("data-path", b);
  await page.keyboard.press("Enter");
  await expect(page).toHaveTitle(`${b} · Panda`);
  await taken();
  await page.keyboard.press("F6");
  await expect(page).toHaveTitle(`${a} · Panda`);
  await page.keyboard.press("F7");
  await expect(page).toHaveTitle(`${b} · Panda`);
  expect(await taken()).toEqual(["F6 taken", "F7 taken"]);
  // the last tab: closed too (the window empty), and taken; with none,
  // F7 does nothing, and is left (in the application, to the menu's Close
  // Tab, which closes the window)
  await page.keyboard.press("F7");
  await expect(page).toHaveTitle("Panda");
  expect(await taken()).toEqual(["F7 taken"]);
  await page.keyboard.press("F7");
  await page.keyboard.press("F6");
  expect(await taken()).toEqual(["F7 left", "F6 left"]);
  keymap([]);
});

test("on an Apple keyboard a keymap's Option-letter is the key, whatever it types", async ({ browser }, info) => {
  const name = docName(info, "settings-keymap-apple");
  writeDoc(name, "one two three");
  keymap([{ context: "editor", bindings: { "alt-b": "cursor.word_left", "alt-f": "cursor.word_right" } }]);
  const context = await newContext(browser);
  await context.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "MacIntel" }));
  const page = await context.newPage();
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("one two three");
  await page.locator(".cm-content .cm-line").first().click();
  await page.keyboard.press("End");
  // (as a Mac's event is: the key is b, what it types is another character)
  const option = (key: string, code: number, types: string) =>
    page.evaluate(
      ([key, code, types]) => {
        const init = { key: types as string, code: `Key${(key as string).toUpperCase()}`, altKey: true, bubbles: true, cancelable: true };
        const event = new KeyboardEvent("keydown", init);
        Object.defineProperty(event, "keyCode", { get: () => code });
        document.querySelector(".cm-content")!.dispatchEvent(event);
      },
      [key, code, types] as const,
    );
  await option("b", 66, "∫");
  await page.keyboard.type("X");
  await expectOnDisk(name, "one two Xthree");
  await option("b", 66, "∫");
  await option("b", 66, "∫");
  await option("f", 70, "ƒ");
  await page.keyboard.type("Y");
  await expectOnDisk(name, "one twoY Xthree");
  await context.close();
  keymap([]);
});

test("a keymap gives the table's commands that have no key one", async ({ page }, info) => {
  const name = docName(info, "settings-keymap-tables");
  const text = "Words.\n\n| a | b |\n|---|--:|\n| 1 | 2 |\n";
  writeDoc(name, text);
  keymap([
    {
      context: "editor",
      bindings: {
        f6: "table.insert",
        f7: "table.to_grid",
        f8: "table.insert_column_right",
        "shift-f8": "table.insert_column_left",
        f9: "table.delete_column",
        f10: "table.align_center",
        "shift-f10": "table.align_default",
        f11: "table.next_cell",
      },
    },
  ]);
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe(text);
  const select = async (line: number, col: number) => {
    await page.locator(".cm-content .cm-line").nth(line).click();
    await page.keyboard.press("Home");
    for (let i = 0; i < col; i++) await page.keyboard.press("ArrowRight");
  };
  const s = (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
  // a new table after the words, the cursor in its first cell
  await select(0, 6);
  await page.keyboard.press("F6");
  await page.keyboard.type("x");
  await expect.poll(() => tableCells(page, name)).toEqual(["x", "", "", ""]);
  await page.keyboard.press(`${s}+z`);
  await page.keyboard.press(`${s}+z`);
  await expect.poll(() => editorText(page)).toBe(text);
  // the pipe table converted; then a column in it, out again, centred
  await select(4, 3);
  await page.keyboard.press("F7");
  await expect.poll(() => tableCells(page, name)).toEqual(["a", "b", "1", "2"]);
  await expect.poll(() => editorText(page)).toContain("+===+==:+");
  await page.keyboard.press("F8");
  await expect.poll(() => tableCells(page, name)).toEqual(["a", "", "b", "1", "", "2"]);
  await page.keyboard.press(`${s}+z`);
  await page.keyboard.press("Shift+F8");
  await expect.poll(() => tableCells(page, name)).toEqual(["", "a", "b", "", "1", "2"]);
  await page.keyboard.press("F9");
  await expect.poll(() => tableCells(page, name)).toEqual(["a", "b", "1", "2"]);
  await page.keyboard.press("F10");
  await expect.poll(() => editorText(page)).toMatch(/\+:=+:\+==:\+/);
  await page.keyboard.press("Shift+F10");
  await expect.poll(() => editorText(page)).toMatch(/\+=+\+==:\+/);
  // the next cell by F11 too
  await page.keyboard.press("F11");
  await page.keyboard.type("!");
  await expect.poll(() => tableCells(page, name)).toEqual(["a", "b", "1", "2!"]);
  keymap([]);
});

// Links where one writes (editorlinks.ts; DESIGN, "Links in the editor"):
// the link the cursor is in is followed by F12 or Alt-Enter (Option-Enter),
// by Command-click or Ctrl-click, and after a touch by a button at the
// link, by the preview's rule (a note at its fragment, a new tab cut off
// from the page, nothing and a word why); a plain click only places the
// cursor. `[[` offers the library's notes, and the one chosen, by a key or
// the pointer, is written as a Markdown link that leads back to it; Tab,
// Enter and the brackets that close themselves are as before when no list
// is open.

import { expect, type Page, type TestInfo } from "@playwright/test";

import { bareContext, editorText, expectOnDisk, hrefOf, openDoc, test, writeDoc } from "./helpers";

/** Records the page's `window.open` calls (as links.spec.ts does). */
async function recordOpens(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const w = window as unknown as { opened: string[][] };
    w.opened = [];
    const open = window.open.bind(window);
    window.open = (url?: string | URL, target?: string, features?: string) => {
      w.opened.push([String(url), target ?? "", features ?? ""]);
      return String(url).startsWith("https://example.test/") ? null : open(url, target, features);
    };
  });
}

const opened = (page: Page) => page.evaluate(() => (window as unknown as { opened: string[][] }).opened);

/** The modifier that follows a link by a click: Command on an Apple
 * keyboard, Ctrl on any other. */
async function secondary(page: Page): Promise<"Meta" | "Control"> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** The notes of a test: a folder of this browser's and this test's, with
 * a note in a subfolder that links to one in another; `p` is in the notes'
 * names, which `[[` finds among all the library's (a repeat of the test
 * has its own: an `x` each, which no other name holds after `p`). */
function notes(info: TestInfo, stem: string) {
  const p = `${info.project.name}-${stem}${"x".repeat(info.repeatEachIndex)}`;
  const dir = `t/${p}-elinks`;
  const start = `${dir}/from/start.md`;
  const target = `${dir}/to/Target ${p}.md`;
  const filler = Array.from({ length: 40 }, (_, i) => `Filler ${i}.`).join("\n\n");
  writeDoc(target, `# Target\n\n${filler}\n\n## Second part\n\nHere.\n`);
  writeDoc(`${dir}/to/Paren (${p}) #1.md`, "# Paren\n");
  writeDoc(`${dir}/Ünï ${p}.md`, "# Unicode\n");
  return { dir, start, target, p };
}

/** The link's text in the editor (the reader's span). */
const linkText = (page: Page, text: string) => page.locator(".cm-content .ps-link-text", { hasText: text });

test("a link the cursor is in is followed by its keys, as the preview would", async ({ page }, info) => {
  const { dir, start, p } = notes(info, "keys");
  const text = [
    `Go to [the target](<../to/Target ${p}.md#second-part>) now.`,
    "",
    "A [ref][r], [out](https://example.test/page), [mail](mailto:someone@example.test),",
    "[gone](nothere.md), [js](javascript:alert(1)) and <https://example.test/auto>.",
    "",
    `[r]: <../to/Target ${p}.md>`,
  ].join("\n");
  writeDoc(start, text);
  await recordOpens(page);
  await openDoc(page, start, text);

  // F12 on the link's text: the note, at its fragment
  await linkText(page, "the target").click();
  await page.keyboard.press("F12");
  await expect(page).toHaveURL(new RegExp(`#${dir}/to/Target%20${p}\\.md#second-part$`));
  await expect.poll(() => editorText(page)).toContain("# Target");
  await page.goBack();
  await expect.poll(() => editorText(page)).toContain("Go to");

  // Alt-Enter (Option-Enter) on a link by reference: its definition
  await linkText(page, "ref").click();
  await page.keyboard.press("Alt+Enter");
  await expect(page).toHaveURL(new RegExp(`#${dir}/to/Target%20${p}\\.md$`));
  // (the target is open in a tab of its own since the first link: the
  // note the link was followed from is kept, the target opened beside it;
  // so this was a switch of tabs, which adds no step of Back: the start
  // shown again by its address)
  await page.evaluate((h) => (location.hash = h), hrefOf(start).slice(1));
  await expect.poll(() => editorText(page)).toContain("Go to");

  // the web and mail: a new tab cut off from the page; an autolink too
  await linkText(page, "out").click();
  await page.keyboard.press("F12");
  await linkText(page, "mail").click();
  await page.keyboard.press("Alt+Enter");
  await page.locator(".cm-content .ps-autolink").click();
  await page.keyboard.press("F12");
  await expect
    .poll(() => opened(page))
    .toEqual([
      ["https://example.test/page", "_blank", "noopener,noreferrer"],
      ["mailto:someone@example.test", "_blank", "noopener,noreferrer"],
      ["https://example.test/auto", "_blank", "noopener,noreferrer"],
    ]);

  // nowhere: nothing, and a word why
  await linkText(page, "gone").click();
  await page.keyboard.press("F12");
  await expect(page.locator("#notice")).toContainText("no such file");
  await linkText(page, "js").click();
  await page.keyboard.press("F12");
  await expect(page.locator("#notice")).toContainText("Panda does not open javascript: links");
  expect(await opened(page)).toHaveLength(3);

  // not at a link: the keys do nothing, and the text is as it was
  await page.locator(".cm-content .cm-line").first().click({ position: { x: 5, y: 5 } });
  await page.keyboard.press("Home");
  await page.keyboard.press("F12");
  await page.keyboard.press("Alt+Enter");
  await expect(page).toHaveURL(new RegExp(`#${dir}/from/start\\.md$`));
  await expectOnDisk(start, text);
});

test("a click with Command or Ctrl follows a link; a plain click places the cursor", async ({ page }, info) => {
  const { dir, start, p } = notes(info, "click");
  const text = `Go to [the target](<../to/Target ${p}.md#second-part>) now.\n`;
  writeDoc(start, text);
  await openDoc(page, start, text);
  // a plain click: the cursor goes there, nothing is followed
  await linkText(page, "the target").click();
  await page.keyboard.type("x");
  await expect(page).toHaveURL(new RegExp(`#${dir}/from/start\\.md$`));
  await page.keyboard.press("Backspace");
  await expectOnDisk(start, text);
  // with the modifier: followed, and the text is not changed
  await linkText(page, "the target").click({ modifiers: [await secondary(page)] });
  await expect(page).toHaveURL(new RegExp(`#${dir}/to/Target%20${p}\\.md#second-part$`));
  await expect.poll(() => editorText(page)).toContain("# Target");
});

test("markup hidden: the link's text alone is shown, and a click with the modifier follows it", async ({ browser }, info) => {
  // (a new browser hides markup: helpers.ts)
  const context = await bareContext(browser);
  const page = await context.newPage();
  const { dir, start, p } = notes(info, "hidden");
  const text = `Go to [the target](<../to/Target ${p}.md>) now.\n\nOther line.\n`;
  writeDoc(start, text);
  await page.goto(`/#${start.split("/").map(encodeURIComponent).join("/")}`);
  await expect(page.locator(".cm-content .cm-line").first()).toHaveText("Go to the target now.");
  await linkText(page, "the target").click({ modifiers: [await secondary(page)] });
  await expect(page).toHaveURL(new RegExp(`#${dir}/to/Target%20${p}\\.md$`));
  await context.close();
});

test("[[ offers the notes; the one chosen by Enter is a Markdown link that leads to it", async ({ page }, info) => {
  const { dir, start, p } = notes(info, "enter");
  writeDoc(start, "# Start\n");
  await openDoc(page, start, "# Start\n");
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type(`\nSee [[target${p}`);
  // the editor closed the brackets; the list shows the note, its folder under it
  await expect.poll(() => editorText(page)).toBe(`# Start\n\nSee [[target${p}]]`);
  const list = page.locator(".cm-tooltip-autocomplete");
  await expect(list.locator('li[aria-selected="true"] .cm-completionLabel')).toHaveText(`Target ${p}`);
  await expect(list.locator('li[aria-selected="true"] .cm-completionDetail')).toHaveText(`${dir}/to`);
  // in the look's colours: the chosen note on the other ground, the list
  // on the raised one (no colour of CodeMirror's own)
  const colours = await page.evaluate(() => {
    const style = (s: string) => getComputedStyle(document.querySelector(s)!);
    return {
      text: style("#editor .cm-content").color,
      ground: style("#editor").backgroundColor,
      chosen: style('.cm-tooltip-autocomplete li[aria-selected="true"]').backgroundColor,
      chosenText: style('.cm-tooltip-autocomplete li[aria-selected="true"]').color,
      list: style(".cm-tooltip-autocomplete").backgroundColor,
      raised: getComputedStyle(document.getElementById("editor")!).getPropertyValue("--raised").trim(),
    };
  });
  expect([colours.chosen, colours.chosenText]).toEqual([colours.text, colours.ground]);
  expect(colours.list).not.toBe(colours.chosen);
  expect(colours.raised).not.toBe("");
  await page.keyboard.press("Enter");
  await expect(list).toHaveCount(0);
  // the cursor is after the link: what is typed goes there
  await page.keyboard.type(" ok");
  const written = `# Start\n\nSee [Target ${p}](<../to/Target ${p}.md>) ok`;
  await expectOnDisk(start, written);
  // and the link leads to the note, in the editor and in the preview
  await page.keyboard.press("Home");
  await page.keyboard.press("End");
  for (let i = 0; i < 4; i++) await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("F12");
  await expect(page).toHaveURL(new RegExp(`#${dir}/to/Target%20${p}\\.md$`));
  await page.goBack();
  await expect.poll(() => editorText(page)).toContain("See ");
  await page.frameLocator("#preview").getByRole("link", { name: `Target ${p}`, exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`#${dir}/to/Target%20${p}\\.md$`));
});

test("[[ chosen by Tab and by the pointer: names with spaces, parentheses, # and letters beyond ASCII", async ({ page }, info) => {
  const { dir, start, p } = notes(info, "tab");
  writeDoc(start, "");
  await openDoc(page, start, "");
  await page.locator(".cm-content").click();
  const list = page.locator(".cm-tooltip-autocomplete");
  await page.keyboard.type(`[[paren${p}`);
  await expect(list.locator('li[aria-selected="true"] .cm-completionLabel')).toHaveText(`Paren (${p}) #1`);
  await page.keyboard.press("Tab");
  await page.keyboard.type(" and ");
  await page.keyboard.type(`[[ünï${p}`);
  await list.locator("li", { hasText: `Ünï ${p}` }).click();
  await expect(list).toHaveCount(0);
  await page.keyboard.type(".");
  const written = `[Paren (${p}) #1](<../to/Paren (${p}) %231.md>) and [Ünï ${p}](<../Ünï ${p}.md>).`;
  await expectOnDisk(start, written);
  // each leads to its note (the preview's links, made by the core's reader)
  const f = page.frameLocator("#preview");
  await f.getByRole("link", { name: `Paren (${p}) #1`, exact: true }).click();
  await expect(page).toHaveURL(new RegExp(`#${dir}/to/Paren%20\\(${p}\\)%20%231\\.md$`));
  await expect.poll(() => editorText(page)).toBe("# Paren\n");
  await page.goBack();
  await expect.poll(() => editorText(page)).toBe(written);
  await f.getByRole("link", { name: `Ünï ${p}`, exact: true }).click();
  await expect.poll(() => editorText(page)).toBe("# Unicode\n");
});

test("with no list open, Tab, Enter, Escape and the brackets are as before", async ({ page }, info) => {
  const { start, p } = notes(info, "plain");
  writeDoc(start, "");
  await openDoc(page, start, "");
  await page.locator(".cm-content").click();
  const list = page.locator(".cm-tooltip-autocomplete");
  // no note matches: no list; Enter is a line break, `]` types over
  await page.keyboard.type("[[zzqqxx");
  await expect(list).toHaveCount(0);
  await page.keyboard.press("Enter");
  await page.keyboard.type("y]]");
  await expectOnDisk(start, "[[zzqqxx\ny]]");
  // Escape closes the list; Tab then puts spaces to the next stop
  await page.keyboard.press("Enter");
  const begun = `[[target${p}`;
  await page.keyboard.type(begun);
  await expect(list).toHaveCount(1);
  await page.keyboard.press("Escape");
  await expect(list).toHaveCount(0);
  await page.keyboard.press("Tab");
  await page.keyboard.type("z");
  const spaces = " ".repeat(4 - (begun.length % 4));
  await expectOnDisk(start, `[[zzqqxx\ny]]\n${begun}${spaces}z]]`);
  await expect(page.locator(".cm-content")).toBeFocused();
  // Backspace takes an empty pair, as before
  await page.keyboard.press("Control+End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("[");
  await page.keyboard.press("Backspace");
  await expectOnDisk(start, `[[zzqqxx\ny]]\n${begun}${spaces}z]]\n`);
});

test("the list stays right when the note changes on disk while it is open", async ({ page }, info) => {
  const { start, p } = notes(info, "outside");
  writeDoc(start, "first\n");
  await openDoc(page, start, "first\n");
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type(`[[target${p}`);
  const typed = `first\n[[target${p}]]`;
  await expectOnDisk(start, typed);
  const list = page.locator(".cm-tooltip-autocomplete");
  await expect(list).toHaveCount(1);
  // another program writes a line above
  writeDoc(start, `above\n${typed}`);
  await expect.poll(() => editorText(page)).toBe(`above\n${typed}`);
  await expect(list).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expectOnDisk(start, `above\nfirst\n[Target ${p}](<../to/Target ${p}.md>)`);
});

test.describe("on a touch screen", () => {
  test.use({ hasTouch: true, viewport: { width: 390, height: 844 } });

  test("a tap places the cursor; the button at the link follows it", async ({ page, browserName }, info) => {
    test.skip(browserName === "firefox", "Firefox has no touch in Playwright");
    const { dir, start, p } = notes(info, "tap");
    const text = `Go to [the target](<../to/Target ${p}.md>) now.\n`;
    writeDoc(start, text);
    await openDoc(page, start, text);
    await linkText(page, "the target").tap();
    const button = page.locator(".pd-follow button");
    await expect(button).toBeVisible();
    await expect(page.locator(".pd-follow-where")).toHaveText(`../to/Target ${p}.md`);
    // the tap only placed the cursor: the address is the same
    await expect(page).toHaveURL(new RegExp(`#${dir}/from/start\\.md$`));
    await button.tap();
    await expect(page).toHaveURL(new RegExp(`#${dir}/to/Target%20${p}\\.md$`));
    await expect.poll(() => editorText(page)).toContain("# Target");
  });

  test("the list of notes is chosen from by a tap", async ({ page, browserName }, info) => {
    test.skip(browserName === "firefox", "Firefox has no touch in Playwright");
    const { start, p } = notes(info, "taplist");
    writeDoc(start, "");
    await openDoc(page, start, "");
    await page.locator(".cm-content").tap();
    await page.keyboard.type(`[[target${p}`);
    const option = page.locator(".cm-tooltip-autocomplete li", { hasText: `Target ${p}` });
    // a finger's height, and inside the screen
    const box = await option.boundingBox();
    expect(box!.height).toBeGreaterThanOrEqual(40);
    expect(box!.x + box!.width).toBeLessThanOrEqual(390);
    await option.tap();
    await expectOnDisk(start, `[Target ${p}](<../to/Target ${p}.md>)`);
  });
});

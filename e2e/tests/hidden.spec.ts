// Markup hidden in place (styling.ts, `hiddenIn` in spans.ts; DESIGN's
// section of that name): away from the cursor, the markers that only
// delimit are not drawn; what the cursor is at is shown as typed; the
// text itself is never changed; typing works as before. It is a switch,
// on in a new browser, remembered by the browser, and working without
// storage. (Playwright's own `test`: a new browser, where the other
// specs' remembers markup shown.)

import { expect, type Page } from "@playwright/test";

import { docName, expectOnDisk, expectState, fromMenu, hrefOf, pageTest as test, readDoc, writeDoc } from "./helpers";

/** The editor's lines as drawn. */
function drawn(page: Page): Promise<string[]> {
  return page.locator(".cm-content .cm-line").allTextContents();
}

const DOC = [
  "# Title with *stress*",
  "",
  'A **strong** word, `code`, a [link](https://example.org "t") and [ref][r].',
  "",
  "<https://example.org> and \\* and H~2~O",
  "",
  "![alt](pic.png) and $x$",
  "",
  "- an item",
  "",
  "> a quote",
  "",
  "[r]: /u",
  "",
  "| a **b** | $x$ |",
  "|---------|-----|",
  "| [c](u)  | d   |",
  "",
].join("\n");

const HIDDEN = [
  "Title with stress",
  "",
  "A strong word, code, a link and ref.",
  "",
  "https://example.org and * and H2O",
  "",
  // (the formula is drawn: drawn.spec.ts; an image in a line of text is as typed)
  "![alt](pic.png) and ",
  "",
  "• an item",
  "",
  "> a quote",
  "",
  "[r]: /u",
  "",
  // a table is as typed, all of it: its pipes stay where they are
  "| a **b** | $x$ |",
  "|---------|-----|",
  "| [c](u)  | d   |",
  "",
];

/** Opens a document of `text` in a new browser, which hides markup: its
 * lines are drawn as `lines`. */
async function open(page: Page, name: string, text: string, lines: string[]): Promise<void> {
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(page.locator("body")).toHaveAttribute("data-markup", "hidden");
  await expect.poll(() => drawn(page)).toEqual(lines);
}

test("away from the cursor, markup is not drawn; the text is as typed", async ({ page }, info) => {
  const name = docName(info, "hidden");
  await open(page, name, DOC, HIDDEN);
  // what is left keeps its style
  await expect(page.locator(".cm-content .ps-strong").first()).toHaveText("strong");
  // (and in the table, as typed)
  await expect(page.locator(".cm-content .ps-strong").nth(1)).toHaveText("**b**");
  await expect(page.locator(".cm-content .ps-link-text").first()).toHaveText("link");
  await expect(page.locator(".cm-content .ps-code")).toHaveText("code");
  // (what it looks like, kept with the test's results)
  await page.locator("#editor").screenshot({ path: info.outputPath("hidden.png") });
  // the cursor at the heading's start shows its marker, not the emphasis
  // further on; at its end, the emphasis too
  await page.locator(".cm-content").focus();
  await page.keyboard.press("Control+Home");
  await expect.poll(async () => (await drawn(page))[0]).toBe("# Title with stress");
  await page.keyboard.press("End");
  await expect.poll(async () => (await drawn(page))[0]).toBe("# Title with *stress*");
  // two lines down: the paragraph's strong, when the cursor comes to it
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Home");
  await expect.poll(() => drawn(page)).toEqual(HIDDEN);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect.poll(async () => (await drawn(page))[2]).toBe("A **strong** word, code, a link and ref.");
  // a click on the link's text shows the link as typed, and nothing else
  await page.locator(".cm-content .ps-link-text").first().click();
  await expect
    .poll(async () => (await drawn(page))[2])
    .toBe('A strong word, code, a [link](https://example.org "t") and ref.');
  // everything selected: everything shown
  await page.keyboard.press("Control+a");
  await expect.poll(() => drawn(page)).toEqual(DOC.split("\n"));
  // nothing of this changed the text
  await expectState(page, "saved");
  expect(readDoc(name).toString()).toBe(DOC);
});

test("typing with markup hidden", async ({ page }, info) => {
  const name = docName(info, "hidden-typing");
  await open(page, name, "One\n\nTwo\n", ["One", "", "Two", ""]);
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  // what is being typed is at the cursor: shown
  await page.keyboard.type("a **new** [link](u) and `code`");
  await expect(page.locator(".cm-content .ps-code")).toHaveText("`code`");
  await expect.poll(async () => (await drawn(page))[3]).toBe("a new link and `code`");
  // the cursor gone elsewhere: hidden
  await page.keyboard.press("Control+Home");
  await expect.poll(async () => (await drawn(page))[3]).toBe("a new link and code");
  // back in the strong, a character typed in it; a heading made above
  await page.keyboard.press("Control+End");
  for (let i = 0; i < 23; i++) await page.keyboard.press("ArrowLeft");
  await page.keyboard.type("er");
  await expect.poll(async () => (await drawn(page))[3]).toBe("a **newer** link and code");
  await page.keyboard.press("Control+Home");
  await page.keyboard.type("# ");
  await expect(page.locator(".cm-line.ps-heading-1")).toHaveText("# One");
  await page.keyboard.press("Control+End");
  await expect.poll(() => drawn(page)).toEqual(["One", "", "Two", "a newer link and `code`"]);
  await expectOnDisk(name, "# One\n\nTwo\na **newer** [link](u) and `code`");
});

test("the switch: on at first, remembered, and without storage", async ({ page }, info) => {
  const name = docName(info, "hidden-switch");
  // (a new browser hides markup)
  await open(page, name, DOC, HIDDEN);
  const toggle = page.locator("body");
  await fromMenu(page, "Hide markup");
  await expect(toggle).toHaveAttribute("data-markup", "shown");
  await expect.poll(() => drawn(page)).toEqual(DOC.split("\n"));
  // remembered by this browser, either way
  await page.reload();
  await expect(toggle).toHaveAttribute("data-markup", "shown");
  await expect.poll(() => drawn(page)).toEqual(DOC.split("\n"));
  await fromMenu(page, "Hide markup");
  await expect(toggle).toHaveAttribute("data-markup", "hidden");
  await expect.poll(() => drawn(page)).toEqual(HIDDEN);
  await page.reload();
  await expect(toggle).toHaveAttribute("data-markup", "hidden");
  await expect.poll(() => drawn(page)).toEqual(HIDDEN);
  await fromMenu(page, "Hide markup");
  await expect.poll(() => drawn(page)).toEqual(DOC.split("\n"));

  // storage refused: as a new browser (though this one remembers markup
  // shown), and it still switches
  const other = await page.context().newPage();
  await other.addInitScript(() => {
    Object.defineProperty(window, "localStorage", {
      get() {
        throw new DOMException("refused", "SecurityError");
      },
    });
  });
  await other.goto(hrefOf(name));
  await expect(other.locator("body")).toHaveAttribute("data-markup", "hidden");
  await expect.poll(() => drawn(other)).toEqual(HIDDEN);
  await fromMenu(other, "Hide markup");
  await expect.poll(() => drawn(other)).toEqual(DOC.split("\n"));
  await fromMenu(other, "Hide markup");
  await expect.poll(() => drawn(other)).toEqual(HIDDEN);
  await other.close();
});

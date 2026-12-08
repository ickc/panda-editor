// The text styled (styling.ts, spans.ts; DESIGN, "The text styled"): the
// editor shows the text's syntax as the reader that makes the preview
// reads it. A document's constructs have their styles; markers are
// dimmer; typing is styled at once and the core's answer says what it
// made; another page's typing leaves the styles on their text; places
// are counted as the editor counts them (an emoji is two); of a long
// document, only the lines on screen are decorated, and its styling
// follows a key in the time recorded here (not asserted).

import { expect, type Page } from "@playwright/test";

import { docName, editorText, expectOnDisk, hrefOf, openDoc, preview, summary, test, toEnd, writeDoc } from "./helpers";

/** The texts of the editor's elements of a class, in order. */
function texts(page: Page, cls: string): Promise<string[]> {
  return page.locator(`.cm-content .${cls}`).allTextContents();
}

/** A property of the computed style of the first element of a class. */
function look(page: Page, cls: string, property: string): Promise<string> {
  return page
    .locator(`.cm-content .${cls}`)
    .first()
    .evaluate((e, property) => getComputedStyle(e).getPropertyValue(property), property);
}

const DOC = [
  "# Title with *stress*",
  "",
  "A paragraph with **strong**, `code`, a [link](https://example.org \"its title\")",
  "and $x^2$; a note[^n] and \\* an escape.",
  "",
  "> a quote",
  "> of two lines",
  "",
  "- an item",
  "- [ ] a task",
  "",
  "```rust",
  "let x = 1;",
  "```",
  "",
  "[^n]: The note.",
  "",
].join("\n");

test("a document's syntax has the reader's styles", async ({ page }, info) => {
  const name = docName(info, "styled");
  writeDoc(name, DOC);
  await openDoc(page, name, DOC);
  // a heading is its line; its marker and the emphasis in it
  await expect(page.locator(".cm-line.ps-heading-1")).toHaveText("# Title with *stress*");
  expect(await texts(page, "ps-heading-marker")).toEqual(["#"]);
  expect(await texts(page, "ps-emphasis")).toEqual(["*stress*"]);
  expect(await texts(page, "ps-strong")).toEqual(["**strong**"]);
  expect(await texts(page, "ps-emphasis-marker")).toEqual(["*", "*", "**", "**"]);
  expect(await texts(page, "ps-code")).toEqual(["`code`"]);
  expect(await texts(page, "ps-link-text")).toEqual(["link"]);
  expect(await texts(page, "ps-link-destination")).toEqual(["https://example.org"]);
  expect(await texts(page, "ps-link-title")).toEqual(['"its title"']);
  expect(await texts(page, "ps-inline-math")).toEqual(["$x^2$"]);
  expect(await texts(page, "ps-footnote-reference")).toEqual(["[^n]"]);
  expect(await texts(page, "ps-escape")).toEqual(["\\"]);
  // lines: the quote's two, the code block's three
  expect(await texts(page, "cm-line.ps-block-quote")).toEqual(["> a quote", "> of two lines"]);
  expect(await texts(page, "cm-line.ps-code-block")).toEqual(["```rust", "let x = 1;", "```"]);
  expect(await texts(page, "ps-info-string")).toEqual(["rust"]);
  expect(await texts(page, "ps-list-marker")).toEqual(["-", "-"]);
  expect(await texts(page, "ps-task-marker")).toEqual(["[ ]"]);
  expect(await texts(page, "ps-footnote-marker")).toEqual(["[^", "]", "[^n]:"]);
  // what it looks like: emphasis slanted, strong and headings heavy, a
  // marker dimmer than the text around it
  expect(await look(page, "ps-emphasis", "font-style")).toBe("italic");
  expect(Number(await look(page, "ps-strong", "font-weight"))).toBeGreaterThan(500);
  expect(Number(await look(page, "ps-heading-1", "font-weight"))).toBeGreaterThan(500);
  const text = await page.locator(".cm-content").evaluate((e) => getComputedStyle(e).color);
  expect(await look(page, "ps-emphasis-marker", "color")).not.toBe(text);
  expect(await look(page, "ps-strong", "color")).toBe(text);
  // every marker has the markers' class
  const markers = await page.locator(".cm-content [class*='-marker']").count();
  expect(await page.locator(".cm-content .ps-marker[class*='-marker']").count()).toBe(markers);
  // (what it looks like, kept with the test's results)
  await page.locator("#editor").screenshot({ path: info.outputPath("styled.png") });
});

test("typing is styled, and the core says what it made", async ({ page }, info) => {
  const name = docName(info, "styled-typing");
  writeDoc(name, "One *two* three\n");
  await openDoc(page, name, "One *two* three\n");
  await expect(page.locator(".cm-content .ps-emphasis")).toHaveText("*two*");
  // in the emphasis: what is typed is in it
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Home");
  for (let i = 0; i < 8; i++) await page.keyboard.press("ArrowRight");
  await page.keyboard.type("oo");
  await expect(page.locator(".cm-content .ps-emphasis")).toHaveText("*twooo*");
  expect(await texts(page, "ps-emphasis-marker")).toEqual(["*", "*"]);
  // new syntax: styled when the core has read it
  await toEnd(page);
  await page.keyboard.type("and **four** `five`");
  await expect(page.locator(".cm-content .ps-strong")).toHaveText("**four**");
  await expect(page.locator(".cm-content .ps-code")).toHaveText("`five`");
  // a paragraph made a heading, and a paragraph again
  await page.keyboard.press("Control+Home");
  await page.keyboard.type("## ");
  await expect(page.locator(".cm-line.ps-heading-2")).toHaveText("## One *twooo* three");
  await expect(page.locator(".cm-content .ps-emphasis")).toHaveText("*twooo*");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await expect(page.locator(".cm-line.ps-heading-2")).toHaveCount(0);
  await expect(page.locator(".cm-content .ps-emphasis")).toHaveText("*twooo*");
  // emphasis undone by taking its closing marker away
  for (let i = 0; i < 11; i++) await page.keyboard.press("ArrowRight");
  await page.keyboard.press("Backspace");
  await expect(page.locator(".cm-content .ps-emphasis")).toHaveCount(0);
  await expectOnDisk(name, "One *twooo three\nand **four** `five`");
});

test("a half-typed marker does not restyle the line above while the cursor is on it", async ({ page }, info) => {
  const name = docName(info, "styled-half-typed");
  writeDoc(name, "- testing");
  await openDoc(page, name, "- testing");
  await toEnd(page);
  // Enter and Tab: `    - `, which the reader takes as `testing`'s underline
  await page.keyboard.press("Enter");
  await page.keyboard.press("Tab");
  await expect.poll(() => editorText(page)).toMatch(/^- testing\n {4}- ?$/);
  const heading = page.locator(".cm-line.ps-heading-2");
  // the cursor leaves the line: drawn as the preview has it
  await page.keyboard.press("ArrowUp");
  await expect(heading).toHaveCount(2);
  await expect(preview(page).locator("h2")).toHaveText("testing");
  // back on it: not a heading while it is half-typed
  await page.keyboard.press("ArrowDown");
  await expect(heading).toHaveCount(0);
  await expect(page.locator(".cm-content .ps-heading-marker")).toHaveCount(0);
  // text follows: an item, as the reader says
  await page.keyboard.press("End");
  await page.keyboard.type("more");
  await expect(preview(page).locator("li li")).toHaveText("more");
  await expect(heading).toHaveCount(0);
});

test("an underline typed on purpose is a heading as soon as it is two characters", async ({ page }, info) => {
  const name = docName(info, "styled-underline");
  writeDoc(name, "Title");
  await openDoc(page, name, "Title");
  await toEnd(page);
  await page.keyboard.press("Enter");
  await page.keyboard.type("=");
  // one: held while the cursor is there
  await expect(preview(page).locator("h1")).toHaveText("Title");
  await expect(page.locator(".cm-line.ps-heading-1")).toHaveCount(0);
  await page.keyboard.type("==");
  await expect(page.locator(".cm-line.ps-heading-1")).toHaveCount(2);
});

test("places are the editor's: emoji, accents, a tab", async ({ page }, info) => {
  const name = docName(info, "styled-units");
  const text = "😀 é 👩‍🔬 *a* and `b`\n\n-\t**c**\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  expect(await texts(page, "ps-emphasis")).toEqual(["*a*"]);
  expect(await texts(page, "ps-code")).toEqual(["`b`"]);
  expect(await texts(page, "ps-strong")).toEqual(["**c**"]);
  // typed before them, on their line
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Home");
  await page.keyboard.type("🎉 ");
  await expect(page.locator(".cm-content .ps-emphasis")).toHaveText("*a*");
  await expect(page.locator(".cm-content .ps-code")).toHaveText("`b`");
});

test("another page's typing leaves the styles on their text", async ({ page, context }, info) => {
  const name = docName(info, "styled-two");
  const text = "First\n\nSecond with *stress* and `code`\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const other = await context.newPage();
  await openDoc(other, name, text);
  // the other page types above, and in the emphasis
  await other.locator(".cm-content").click();
  await other.keyboard.press("Control+Home");
  await other.keyboard.type("# A heading");
  await other.keyboard.press("Enter");
  await other.keyboard.press("Enter");
  for (const p of [page, other]) {
    // (until the core has read the two line breaks, the lines they made
    // of the heading's are the heading's)
    await expect.poll(() => texts(p, "cm-line.ps-heading-1")).toEqual(["# A heading"]);
    await expect(p.locator(".cm-content .ps-emphasis")).toHaveText("*stress*");
    await expect(p.locator(".cm-content .ps-code")).toHaveText("`code`");
  }
  // both type at once, each in its own line: the styles settle on the
  // same text in both
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await Promise.all([page.keyboard.type("and **more**", { delay: 5 }), other.keyboard.type("*again* ", { delay: 5 })]);
  for (const p of [page, other]) {
    await expect(p.locator(".cm-content .ps-strong")).toHaveText("**more**");
    await expect.poll(() => texts(p, "ps-emphasis")).toEqual(["*again*", "*stress*"]);
  }
  await other.close();
});

test("a long document: the lines on screen, and a key's styling", async ({ page }, info) => {
  const name = docName(info, "styled-long");
  const lines: string[] = [];
  for (let k = 1; k <= 700; k++) {
    lines.push(`## Section ${k}`, "", `Prose of section ${k} with *stress*, **weight**, \`code\` and a [link](https://example.org/${k}).`, "");
  }
  const text = lines.join("\n");
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(page.locator(".cm-line.ps-heading-2").first()).toHaveText("## Section 1");
  // 700 sections have 700 headings; those drawn are a screen's worth
  const drawn = await page.locator(".cm-line.ps-heading-2").count();
  expect(drawn).toBeGreaterThan(3);
  expect(drawn).toBeLessThan(200);
  // the end is styled when it comes on screen
  await toEnd(page);
  await expect(page.locator(".cm-line.ps-heading-2", { hasText: /^## Section 700$/ })).toHaveCount(1);
  // a key's styling: from the key that closes emphasis to its style
  await page.keyboard.press("Enter");
  await page.evaluate(() => {
    const w = window as unknown as { styled: { key: number; times: number[]; want: string } };
    w.styled = { key: 0, times: [], want: "" };
    document.addEventListener("keydown", (e) => (w.styled.key = e.timeStamp), true);
    new MutationObserver(() => {
      const s = w.styled;
      if (s.want === "") return;
      const found = Array.from(document.querySelectorAll(".cm-content .ps-emphasis")).some((e) => e.textContent === s.want);
      if (found) {
        s.times.push(performance.now() - s.key);
        s.want = "";
      }
    }).observe(document.querySelector(".cm-content")!, { childList: true, subtree: true, attributes: true, characterData: true });
  });
  for (let i = 0; i < 8; i++) {
    const want = `*key${i}*`;
    await page.keyboard.type(` *key${i}`);
    await page.evaluate((want) => {
      (window as unknown as { styled: { want: string } }).styled.want = want;
    }, want);
    await page.keyboard.type("*");
    await expect(page.locator(".cm-content .ps-emphasis", { hasText: want })).toHaveCount(1);
    await expect.poll(() => page.evaluate(() => (window as unknown as { styled: { want: string } }).styled.want)).toBe("");
  }
  const times = await page.evaluate(() => (window as unknown as { styled: { times: number[] } }).styled.times);
  info.annotations.push({ type: "a key's styling in an 80 KB document, ms", description: summary(times) });
});

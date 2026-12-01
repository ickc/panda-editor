// Links in the preview (preview.ts, paths.ts): a click never navigates the
// frame; a relative link to a Markdown file of the library opens it (and its
// fragment); a wikilink resolves to the one file of that name, or says
// what it found; a fragment scrolls the preview; http, https and mailto
// open in a new tab, from the trusted page, with noopener and noreferrer;
// every other scheme does nothing. Footnotes and their way back, and
// equation references, work. The keyboard follows links too.

import { expect, type Page } from "@playwright/test";

import { docName, editorText, preview, test, writeDoc } from "./helpers";

/** Records the page's `window.open` calls (and opens all but mailto:, which
 * would leave the browser). */
async function recordOpens(page: Page): Promise<void> {
  await page.addInitScript(() => {
    const w = window as unknown as { opened: string[][] };
    w.opened = [];
    const open = window.open.bind(window);
    window.open = (url?: string | URL, target?: string, features?: string) => {
      w.opened.push([String(url), target ?? "", features ?? ""]);
      return String(url).startsWith("mailto:") ? null : open(url, target, features);
    };
  });
}

const opened = (page: Page) => page.evaluate(() => (window as unknown as { opened: string[][] }).opened);

/** The frame's scroll position, and where an element of it sits. */
async function where(page: Page, id: string) {
  return page.evaluate((id) => {
    const frame = document.getElementById("preview") as HTMLIFrameElement;
    const d = frame.contentDocument!;
    const e = d.getElementById(id);
    return {
      height: frame.contentWindow!.innerHeight,
      scrollY: frame.contentWindow!.scrollY,
      top: e === null ? null : Math.round(e.getBoundingClientRect().top),
      path: d.location.pathname,
    };
  }, id);
}

/** The element is in the preview's view, the preview scrolled to it
 * (each test scrolls to the top first, where it is out of view). */
async function expectShown(page: Page, id: string): Promise<void> {
  await expect
    .poll(async () => {
      const w = await where(page, id);
      return w.top !== null && w.scrollY > 0 && w.top >= -40 && w.top < w.height - 20;
    })
    .toBe(true);
}

test("links open files, places and tabs, and nothing else", async ({ page, context }, info) => {
  const p = info.project.name;
  const dir = `t/${p}-links`;
  const filler = Array.from({ length: 60 }, (_, i) => `Filler paragraph ${i}, long enough to need scrolling.`).join("\n\n");
  const start = `# Start

- [relative](sub/target.md#second-part)
- <a class="wikilink" href="Wiki Target ${p}">wiki</a>
- <a class="wikilink" href="Twin ${p}">twin</a>
- <a class="wikilink" href="Nobody ${p}">nobody</a>
- [down](#far-section)
- A footnote.[^1]
- An equation: \\eqref{eq:far}
- [external](https://example.test/page?q=1)
- [mail](mailto:someone@example.test)
- [js](javascript:parent.pwned='js';top.pwned='js')
- [data](data:text/html,hi)
- [file](file:///etc/passwd)
- [outside](../../../../etc/passwd)
- [missing](nothere.md)
- [asset](pic.svg)

${filler}

## Far section {#far-section}

$$\\begin{equation} e^{i\\pi} = -1 \\label{eq:far} \\end{equation}$$

${filler}

[^1]: The note.
`;
  writeDoc(`${dir}/start.md`, start);
  writeDoc(`${dir}/sub/target.md`, `# Target\n\n${filler}\n\n## Second part\n\nHere.\n`);
  writeDoc(`${dir}/deep/a/Wiki Target ${p}.md`, "# Wiki target\n");
  writeDoc(`${dir}/one/Twin ${p}.md`, "# Twin one\n");
  writeDoc(`${dir}/two/Twin ${p}.md`, "# Twin two\n");
  writeDoc(`${dir}/pic.svg`, '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>');
  await context.route("https://example.test/**", (r) => r.fulfill({ contentType: "text/html", body: "<title>outside</title>elsewhere" }));
  await recordOpens(page);
  const dialogs: string[] = [];
  page.on("dialog", (d) => {
    dialogs.push(d.message());
    void d.dismiss();
  });

  await page.goto(`/#${dir}/start.md`);
  const f = preview(page);
  const link = (text: string) => f.getByRole("link", { name: text, exact: true });
  await expect(link("down")).toBeVisible();
  await expect(f.locator("mjx-container")).toHaveCount(2);

  // a fragment scrolls the preview
  await link("down").click();
  await expectShown(page, "far-section");

  // a footnote and the way back
  await page.evaluate(() => (document.getElementById("preview") as HTMLIFrameElement).contentWindow!.scrollTo(0, 0));
  await f.locator("a.footnote-ref summary").click();
  await expectShown(page, "fn1");
  await f.locator("a.footnote-back summary").click();
  await expect
    .poll(async () => {
      const w = await where(page, "fnref1");
      return w.top !== null && w.top >= -40 && w.top < w.height - 20;
    })
    .toBe(true);

  // an equation reference (an inline formula: it is the link)
  await page.evaluate(() => (document.getElementById("preview") as HTMLIFrameElement).contentWindow!.scrollTo(0, 0));
  await f.locator("li", { hasText: "An equation" }).locator("details.panda-link summary").click();
  await expectShown(page, "mjx-eqn:eq:far");

  // the keyboard follows links: Enter on one
  await page.evaluate(() => (document.getElementById("preview") as HTMLIFrameElement).contentWindow!.scrollTo(0, 0));
  await link("down").focus();
  await page.keyboard.press("Enter");
  await expectShown(page, "far-section");

  // http(s) and mailto: a new tab, from this page, cut off from it
  const [tab] = await Promise.all([context.waitForEvent("page"), link("external").click()]);
  await tab.waitForLoadState();
  expect(tab.url()).toBe("https://example.test/page?q=1");
  expect(await tab.evaluate(() => ({ opener: window.opener, referrer: document.referrer }))).toEqual({
    opener: null,
    referrer: "",
  });
  await tab.close();
  await link("mail").click();
  await expect.poll(() => opened(page)).toContainEqual(["mailto:someone@example.test", "_blank", "noopener,noreferrer"]);

  // every other scheme, and paths that go nowhere: nothing, and a word why
  for (const [text, why] of [
    ["js", "javascript:"],
    ["data", "data:"],
    ["file", "file:"],
    ["outside", "outside the library"],
    ["missing", "no such file"],
    ["nobody", `no file named Nobody ${p}.md`],
    ["twin", `2 files are named Twin ${p}.md: ${dir}/one/Twin ${p}.md, ${dir}/two/Twin ${p}.md`],
  ]) {
    await link(text!).click();
    await expect(page.locator("#notice")).toContainText(why!);
  }
  expect((await opened(page)).map((o) => o[0])).toEqual([
    "https://example.test/page?q=1",
    "mailto:someone@example.test",
  ]);

  // another file of the library: in a tab of its own, served sandboxed
  const [asset] = await Promise.all([context.waitForEvent("page"), link("asset").click()]);
  expect(new URL(asset.url()).pathname).toBe(`/library/${dir}/pic.svg`);
  await asset.close();

  // the frame was never navigated, nothing ran
  expect((await where(page, "far-section")).path).toBe("/preview.html");
  expect(await page.evaluate(() => (window as unknown as { pwned?: string }).pwned ?? null)).toBeNull();
  expect(dialogs).toEqual([]);

  // a relative link: the file opens, at its fragment; the address says so
  await link("relative").click();
  await expect(page).toHaveURL(new RegExp(`#${dir}/sub/target\\.md#second-part$`));
  await expect.poll(() => editorText(page)).toContain("# Target");
  await expectShown(page, "second-part");

  // back and forward
  await page.goBack();
  await expect.poll(() => editorText(page)).toContain("# Start");
  await page.goForward();
  await expect.poll(() => editorText(page)).toContain("# Target");
  await page.goBack();
  await expect.poll(() => editorText(page)).toContain("# Start");

  // a wikilink with one match opens it, wherever it is
  await link("wiki").click();
  await expect(page).toHaveURL(new RegExp(`#${dir}/deep/a/Wiki%20Target%20${p}\\.md$`));
  await expect.poll(() => editorText(page)).toBe("# Wiki target\n");
});

test("a reload opens the file and the place the address names", async ({ page }, info) => {
  const name = docName(info, "place");
  const filler = Array.from({ length: 60 }, (_, i) => `Filler ${i}.`).join("\n\n");
  writeDoc(name, `# Top\n\n${filler}\n\n## The place\n\nHere.\n`);
  await page.goto("/#" + name + "#the-place");
  await expect.poll(() => editorText(page)).toContain("# Top");
  await expectShown(page, "the-place");
  await page.reload();
  await expect.poll(() => editorText(page)).toContain("# Top");
  await expectShown(page, "the-place");
});

// (the note's rendering came before the preview's own page, held here; the
// place it asked for waited, and the page that came was filled without
// it: found from the test above, which a busy machine failed so in
// Firefox, 2026-12-01)
test("the place the address names is shown when the preview's page comes after the note", async ({ page }, info) => {
  const name = docName(info, "place-late");
  const filler = Array.from({ length: 60 }, (_, i) => `Filler ${i}.`).join("\n\n");
  writeDoc(name, `# Top\n\n${filler}\n\n## The place\n\nHere.\n`);
  await page.route("**/preview.html", async (route) => {
    await new Promise((r) => setTimeout(r, 1500));
    await route.continue();
  });
  await page.goto("/#" + name + "#the-place");
  await expect.poll(() => editorText(page)).toContain("# Top");
  await expectShown(page, "the-place");
});


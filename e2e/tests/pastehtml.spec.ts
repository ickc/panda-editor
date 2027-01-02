// HTML pasted as Markdown (DESIGN, "HTML pasted as Markdown"; commands.ts's
// `htmlPaste`, pastehtml.ts): a selection of formatted text copied and
// pasted into a note is Markdown, one undo leaves its plain text, Paste and
// Match Style pastes plain, in code a paste stays plain, and a hostile
// clipboard leaves nothing of it in the page or the preview and fetches
// nothing. The setting that turns it off is tested with the settings file
// (settings.spec.ts).
//
// Two ways of pasting: the real clipboard, filled by the keys from a
// box of formatted text in the page (as a person copies from a web page),
// and a paste event made in the page (`paste`, as images.spec.ts makes
// one: in Firefox its clipboard is the event's property, the engine's own
// event carrying none). The hostile set is pasted the second way: written
// into the page to be copied, its handlers would run in the test's page.

import { expect, type Page, type TestInfo } from "@playwright/test";

import { docName, editorDoc, expectOnDisk, openDoc, preview, test, writeDoc } from "./helpers";

async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** Copies `html` with the keys, from a box of formatted text put in the
 * page and taken away again, then puts the cursor at `at` in the text. */
async function copyHtml(page: Page, html: string, at: number): Promise<void> {
  const mod = await secondary(page);
  await page.evaluate((html) => {
    const box = document.createElement("div");
    box.id = "copy-from";
    box.contentEditable = "true";
    // (the tests' own markup: nothing in it runs)
    box.innerHTML = html;
    document.body.append(box);
    box.focus();
    const range = document.createRange();
    range.selectNodeContents(box);
    const sel = window.getSelection()!;
    sel.removeAllRanges();
    sel.addRange(range);
  }, html);
  await page.keyboard.press(`${mod}+c`);
  await page.evaluate(() => document.getElementById("copy-from")?.remove());
  await cursorAt(page, at);
}

/** The cursor at `at`, the text with the focus. */
async function cursorAt(page: Page, at: number): Promise<void> {
  await page.locator(".cm-content").click();
  await page.evaluate((at) => {
    type View = { dispatch: (spec: unknown) => void; focus: () => void };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const view = content.cmTile!.root!.view!;
    view.dispatch({ selection: { anchor: at }, userEvent: "select" });
    view.focus();
  }, at);
}

/** A paste event on the text whose clipboard holds `html` and `text`;
 * how the engine took it. */
async function paste(page: Page, info: TestInfo, html: string, text: string): Promise<void> {
  const how = await page.evaluate(
    ({ html, text }) => {
      const dt = new DataTransfer();
      dt.setData("text/html", html);
      dt.setData("text/plain", text);
      let e: Event | null = null;
      let how = "constructor";
      try {
        e = new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true });
      } catch {
        e = null;
      }
      if (e === null || (e as ClipboardEvent).clipboardData?.getData("text/html") !== html) {
        e = new Event("paste", { bubbles: true, cancelable: true });
        Object.defineProperty(e, "clipboardData", { value: dt });
        how = "defined";
      }
      document.querySelector(".cm-content")!.dispatchEvent(e);
      return how;
    },
    { html, text },
  );
  info.annotations.push({ type: "paste-event", description: how });
}

// (WebKit's copy drops a space that follows an element: none here)
const COPIED = '<h2>Notes</h2><p>Some <b>bold</b>, <i>italic</i>, and <a href="https://example.org/a">a link</a>.</p><ul><li>one</li><li>two</li></ul>';
const MARKDOWN = "## Notes\n\nSome **bold**, *italic*, and [a link](https://example.org/a).\n\n- one\n- two";

test("formatted text copied and pasted is Markdown; one undo leaves its plain text, another the note as it was", async ({ page }, info) => {
  const name = docName(info, "pastehtml-copy");
  writeDoc(name, "before\n\n");
  await openDoc(page, name, "before\n\n");
  const mod = await secondary(page);
  await copyHtml(page, COPIED, 8);
  await page.evaluate(() =>
    document.addEventListener("paste", (e) => ((window as unknown as { pasted: string }).pasted = e.clipboardData?.getData("text/html") ?? ""), { capture: true, once: true }),
  );
  await page.keyboard.press(`${mod}+v`);
  info.annotations.push({ type: "clipboard-html", description: await page.evaluate(() => (window as unknown as { pasted: string }).pasted) });
  await expectOnDisk(name, `before\n\n${MARKDOWN}`);
  // undo once: the plain text, as the engine wrote it
  await page.keyboard.press(`${mod}+z`);
  await expect.poll(() => editorDoc(page)).not.toBe(`before\n\n${MARKDOWN}`);
  const plain = await editorDoc(page);
  expect(plain).toContain("Some bold, italic, and a link.");
  expect(plain).not.toContain("**");
  info.annotations.push({ type: "plain-text", description: JSON.stringify(plain.slice(8)) });
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, "before\n\n");
});

test("a paste event with HTML and plain text: Markdown; the same as its plain text: one step", async ({ page }, info) => {
  const name = docName(info, "pastehtml-event");
  writeDoc(name, "x\n");
  await openDoc(page, name, "x\n");
  const mod = await secondary(page);
  await cursorAt(page, 2);
  await paste(page, info, '<p>a <strong>b</strong> <code>c</code></p><pre><code class="language-python">print(1)</code></pre>', "a b c\nprint(1)");
  await expectOnDisk(name, "x\na **b** `c`\n\n```python\nprint(1)\n```");
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, "x\na b c\nprint(1)");
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, "x\n");
  // HTML that is no more than its text: the text, one step
  await paste(page, info, '<span style="color: red">plain words</span>', "plain words");
  await expectOnDisk(name, "x\nplain words");
  await page.keyboard.press(`${mod}+z`);
  await expectOnDisk(name, "x\n");
});

test("in a code block, in inline code and in front matter a paste of HTML stays plain", async ({ page }, info) => {
  const name = docName(info, "pastehtml-code");
  const text = "---\ntitle: t\n---\n\n```\ncode\n```\n\nsee `abc` here";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const html = "<b>bold</b>";
  // in the code block's line
  await cursorAt(page, text.indexOf("code") + 2);
  await paste(page, info, html, "bold");
  const now = text.replace("code\n", "coboldde\n");
  await expectOnDisk(name, now);
  // inline code
  await cursorAt(page, now.indexOf("abc") + 1);
  await paste(page, info, html, "bold");
  const then = now.replace("abc", "aboldbc");
  await expectOnDisk(name, then);
  // front matter
  await cursorAt(page, then.indexOf("title: t") + 7);
  await paste(page, info, html, "bold");
  const last = then.replace("title: t", "title: boldt");
  await expectOnDisk(name, last);
  // and in the paragraph: Markdown
  await cursorAt(page, last.length);
  await paste(page, info, html, "bold");
  await expectOnDisk(name, last + "**bold**");
});

test("an address pasted over words is still a link when the clipboard has HTML too", async ({ page }, info) => {
  const name = docName(info, "pastehtml-address");
  writeDoc(name, "see the docs");
  await openDoc(page, name, "see the docs");
  await page.locator(".cm-content").click();
  await page.evaluate(() => {
    type View = { dispatch: (spec: unknown) => void; focus: () => void };
    const view = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
    view.dispatch({ selection: { anchor: 8, head: 12 } });
    view.focus();
  });
  await paste(page, info, '<a href="https://example.org/d">https://example.org/d</a>', "https://example.org/d");
  await expectOnDisk(name, "see the [docs](https://example.org/d)");
});

/** Why WebKit cannot be tested reading the clipboard: it asks the person
 * first, with its Paste button by the cursor, which no test can press
 * (the promise waits). On a Mac the key is the system's paste instead. */
const WEBKIT_READS = "WebKit's clipboard read waits for its Paste button, which a test cannot press";

test("Paste and Match Style: the key's paste is plain; what each engine does with the key", async ({ page, context, browserName }, info) => {
  const name = docName(info, "pastehtml-plain");
  writeDoc(name, "x\n");
  await openDoc(page, name, "x\n");
  const mod = await secondary(page);
  const apple = mod === "Meta";
  test.skip(browserName === "webkit" && !apple, WEBKIT_READS);
  if (browserName === "chromium") await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  // what reaches the page with the key: a paste event of the engine's own?
  await page.evaluate(() => {
    (window as unknown as { pastes: number }).pastes = 0;
    document.addEventListener("paste", () => (window as unknown as { pastes: number }).pastes++, true);
  });
  await copyHtml(page, COPIED, 2);
  const key = apple ? "Meta+Alt+Shift+v" : "Control+Alt+Shift+v";
  await page.keyboard.press(key);
  if (apple) {
    // the key is left to the system's Paste and Match Style (the Mac's
    // Edit menu), which no engine here has: it marks the paste that
    // follows as plain
    await page.waitForTimeout(100);
    const native = await page.evaluate(() => (window as unknown as { pastes: number }).pastes);
    info.annotations.push({ type: "key", description: `${key}: ${native} paste event(s) of the engine's own` });
    await page.keyboard.press("Meta+v");
  } else {
    info.annotations.push({ type: "key", description: `${key}: the clipboard read by the page (readText)` });
  }
  await expect.poll(() => editorDoc(page)).toContain("Some bold, italic, and a link.");
  const text = await editorDoc(page);
  expect(text).not.toContain("**");
  expect(text).not.toContain("](");
  // and the next paste converts again
  await cursorAt(page, text.length);
  await page.keyboard.press(`${mod}+v`);
  await expect.poll(() => editorDoc(page)).toContain(MARKDOWN);
});

test("Paste and Match Style from the command list reads the clipboard's plain text", async ({ page, context, browserName }, info) => {
  const name = docName(info, "pastehtml-list");
  test.skip(browserName === "webkit", WEBKIT_READS);
  writeDoc(name, "x\n");
  await openDoc(page, name, "x\n");
  if (browserName === "chromium") await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await copyHtml(page, COPIED, 2);
  await page.keyboard.press("F1");
  const list = page.getByRole("dialog", { name: "Run a command" });
  await list.getByRole("combobox").fill("paste and match");
  await expect(list.locator("[role=option]").first()).toContainText("Paste and Match Style");
  await page.keyboard.press("Enter");
  // (an engine that refuses says so in the status line)
  const done = await expect
    .poll(async () => ((await editorDoc(page)).includes("Some bold") ? "pasted" : ((await page.locator("#notice").textContent()) ?? "").includes("did not let Panda read") ? "refused" : ""), { timeout: 5000 })
    .not.toBe("")
    .then(
      () => true,
      () => false,
    );
  expect(done).toBe(true);
  const text = await editorDoc(page);
  info.annotations.push({ type: "command-list", description: text.includes("Some bold") ? "pasted plain" : "refused, said" });
  if (text.includes("Some bold")) expect(text).not.toContain("**");
});

test("a clipboard of HTML over the limit is pasted as its plain text, and the status line says why", async ({ page }, info) => {
  const name = docName(info, "pastehtml-large");
  writeDoc(name, "");
  await openDoc(page, name, "");
  await cursorAt(page, 0);
  // (250,000 elements: PASTE_ELEMENTS_MAX)
  const html = "<p><b>big</b></p>".repeat(130_000);
  await paste(page, info, html, "big text");
  await expectOnDisk(name, "big text");
  await expect(page.locator("#notice")).toContainText("more than the 0.25 million Panda turns into Markdown");
});

test("a small table in millions of characters of styles, as a browser copies it, is pasted as a table", async ({ page }, info) => {
  const name = docName(info, "pastehtml-styled");
  writeDoc(name, "");
  await openDoc(page, name, "");
  await cursorAt(page, 0);
  const style = ` style="${Array.from({ length: 130 }, (_, i) => `--tw-prop-${i}: 0 0 #0000`).join("; ")}"`;
  const html = `<table${style}>${`<tr${style}>${`<th${style}>cell</th>`.repeat(3)}</tr>`.repeat(360)}</table>`;
  expect(html.length).toBeGreaterThan(4_500_000);
  await paste(page, info, html, "cell");
  await expect.poll(async () => (await editorDoc(page)).split("\n").filter((l) => l.startsWith("| cell")).length).toBe(360);
});

/** The hostile clipboard: what would run, fetch or be markup if any of it
 * reached the page. */
const HOSTILE = [
  "<script>window.pwned = 1</script>",
  '<img src="https://evil.example/x.png?img" onerror="window.pwned = 2" onload="window.pwned = 3">',
  '<img src="x" onerror="window.pwned = 4">',
  "<p><b>kept</b> &lt;script&gt;window.pwned = 5&lt;/script&gt; and &lt;img src=x onerror=window.pwned=6&gt;</p>",
  '<p><a href="javascript:window.pwned=7">js</a> <a href="java&#x09;script:window.pwned=8">tab</a> <a href="https://example.org/a) [x](javascript:window.pwned=9">t</a></p>',
  '<iframe src="https://evil.example/frame"></iframe><object data="https://evil.example/o"></object><style>@import url(https://evil.example/s.css); body{background:red}</style>',
  '<link rel="stylesheet" href="https://evil.example/l.css"><svg><image href="https://evil.example/svg.png"/></svg>',
  '<p>kept image: <img src="https://evil.example/kept.png" alt="kept"></p>',
].join("");

test("a hostile clipboard: no element of it in the page or the preview, nothing run, no request made", async ({ page }, info) => {
  const name = docName(info, "pastehtml-hostile");
  writeDoc(name, "x\n");
  // every request that would leave for elsewhere is stopped here and
  // counted (one the page's policies block never reaches this)
  const requests: string[] = [];
  await page.context().route(/^https?:\/\/(?!127\.0\.0\.1|localhost)/, (route) => {
    requests.push(route.request().url());
    return route.abort();
  });
  await openDoc(page, name, "x\n");
  const before = requests.length;
  await cursorAt(page, 2);
  await paste(page, info, HOSTILE, "kept window.pwned");
  await expect.poll(() => editorDoc(page)).toContain("**kept**");
  const md = await editorDoc(page);
  expect(md).toContain("\\<script>window.pwned = 5\\</script>");
  expect(md).toContain("![kept](https://evil.example/kept.png)");
  // (a `javascript:` only inside an https address, escaped)
  expect(md).not.toMatch(/\]\((?!https:)/);
  await expectOnDisk(name, md);
  // the preview has drawn it
  await expect(preview(page).locator("strong", { hasText: "kept" })).toBeVisible();
  await page.waitForTimeout(500);
  expect(await page.evaluate(() => (window as unknown as { pwned?: number }).pwned)).toBeUndefined();
  expect(await page.locator("script:not([src]):not([type=module]), iframe:not(#preview):not([id]), object, img[src*='evil'], img[onerror]").count()).toBe(0);
  const inPreview = preview(page);
  expect(await inPreview.locator("script, iframe, object, link[href*='evil'], [onerror], [onload]").count()).toBe(0);
  expect(await inPreview.locator("a[href^='javascript']").count()).toBe(0);
  // nothing fetched from anywhere but Panda (the kept image's address is
  // in the note; the preview's policy fetches no remote image)
  expect(requests.slice(before)).toEqual([]);
});

// ---- measured by hand (PASTE_MEASURE=1): a paste of HTML's time to its
// Markdown, in each engine

test("by hand: the time from a paste of 10 KB, 200 KB and 2 MB of HTML to its Markdown in the note, and the first paste's (the conversion fetched)", async ({ page }, info) => {
  test.skip(process.env.PASTE_MEASURE !== "1", "by hand: PASTE_MEASURE=1");
  test.setTimeout(240_000);
  const row = '<p>Some <b>bold</b> and <a href="https://example.org/x">a link</a> with <code>code</code>, &lt;tags&gt; and *stars*.</p>\n';
  const sizes = [10_000, 10_000, 200_000, 1_000_000, 2_000_000, 3_000_000, 4_000_000, 5_000_000, 10_000_000];
  const said: string[] = [];
  for (const [i, size] of sizes.entries()) {
    const name = docName(info, `pastehtml-measure-${i}`);
    writeDoc(name, "");
    await openDoc(page, name, "");
    await cursorAt(page, 0);
    const html = row.repeat(Math.ceil(size / row.length));
    const ms = await page.evaluate(async (html) => {
      const dt = new DataTransfer();
      dt.setData("text/html", html);
      dt.setData("text/plain", "plain");
      let e: Event;
      try {
        e = new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true });
        if ((e as ClipboardEvent).clipboardData?.getData("text/html") !== html) throw new Error();
      } catch {
        e = new Event("paste", { bubbles: true, cancelable: true });
        Object.defineProperty(e, "clipboardData", { value: dt });
      }
      type View = { state: { doc: { length: number } } };
      const view = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
      const t = performance.now();
      document.querySelector(".cm-content")!.dispatchEvent(e);
      while (view.state.doc.length <= 5 && performance.now() - t < 120_000) await new Promise((r) => setTimeout(r, 2));
      return performance.now() - t;
    }, html);
    said.push(`${i === 0 ? "first " : ""}${(html.length / 1000).toFixed(0)} KB: ${Math.round(ms)} ms`);
  }
  info.annotations.push({ type: "measure", description: said.join(", ") });
});

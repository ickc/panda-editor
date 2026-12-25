// Format Document (DESIGN, "Formatting"): the core formats its copy of
// the note (pandablack, the library's style or the `.panblack.yaml` that
// covers the note) and answers edits, which the page applies as one
// transaction of its own: one Undo takes it back, the cursor stays on its
// word, typing meanwhile is kept, and other pages follow. A rejection and
// a profile pandablack cannot honour are said in words; such a profile
// takes the command out of the command list. Panda's own writers (the
// table editor's pipe tables, a paste's Markdown) are formatted already.
// Cmd-S with `format_on_save` is formatsave.spec.ts (it writes the
// person's settings file).

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page, type TestInfo } from "@playwright/test";

import { docName, editorDoc, expectOnDisk, library, newContext, openDoc, summary, test, writeDoc } from "./helpers";

async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

const dialog = (page: Page) => page.getByRole("dialog", { name: "Run a command" });

/** Format Document chosen in the command list. */
async function formatFromList(page: Page): Promise<void> {
  await page.keyboard.press(`${await secondary(page)}+Shift+P`);
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.type("Format Document");
  await expect(dialog(page).locator("[role=option]").first()).toContainText("Format Document");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeHidden();
}

/** The command run as the Mac's menu (or a key of the person's keymap)
 * runs it, whatever the menus say of it. */
async function formatAsMenu(page: Page): Promise<void> {
  await page.evaluate(() => window.dispatchEvent(new CustomEvent("panda-app", { detail: { command: "note.format" }, cancelable: true })));
}

const answer = (page: Page) => page.locator('#notice [data-kind="answer"]');

type View = {
  state: { doc: { toString: () => string; length: number }; selection: { main: { head: number } } };
  dispatch: (spec: unknown) => void;
  focus: () => void;
};

/** The cursor at `at`, the text with the focus (no scroll). */
async function cursorAt(page: Page, at: number): Promise<void> {
  await page.evaluate((at) => {
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const view = content.cmTile!.root!.view!;
    view.dispatch({ selection: { anchor: at }, userEvent: "select" });
    view.focus();
  }, at);
}

/** The text from the cursor to its line's end. */
function fromCursor(page: Page): Promise<string> {
  return page.evaluate(() => {
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const s = content.cmTile!.root!.view!.state;
    const doc = s.doc.toString();
    const head = s.selection.main.head;
    return doc.slice(head, doc.indexOf("\n", head) < 0 ? undefined : doc.indexOf("\n", head));
  });
}

/** A folder of this test's own, with a `.panblack.yaml`. */
function folderWith(info: TestInfo, stem: string, config: string): string {
  const dir = `t/${info.project.name}-${stem}`;
  fs.mkdirSync(path.join(library, dir), { recursive: true });
  fs.writeFileSync(path.join(library, dir, ".panblack.yaml"), config);
  return dir;
}

test("from the command list: formatted, one Undo takes it back, another page follows", async ({ page, browser }, info) => {
  const name = docName(info, "fmt-undo");
  // (characters outside the Basic Multilingual Plane: two UTF-16 units)
  const text = "😀 Title\n=====\n\nSome *text*  here, 😀😀 and  more.\n";
  const formatted = "# 😀 Title\n\nSome *text* here, 😀😀 and more.\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const other = await (await newContext(browser)).newPage();
  await openDoc(other, name, text);
  await page.locator(".cm-content").click();
  await formatFromList(page);
  await expect.poll(() => editorDoc(page)).toBe(formatted);
  await expectOnDisk(name, formatted);
  await expect.poll(() => editorDoc(other)).toBe(formatted);
  // nothing said when it formats
  await expect(answer(page)).toHaveCount(0);
  // one Undo: the note as it was, everywhere
  await page.keyboard.press(`${await secondary(page)}+z`);
  await expect.poll(() => editorDoc(page)).toBe(text);
  await expectOnDisk(name, text);
  await expect.poll(() => editorDoc(other)).toBe(text);
  // formatted already: nothing changes, nothing is said
  await formatFromList(page);
  await expect.poll(() => editorDoc(page)).toBe(formatted);
  await formatFromList(page);
  await page.waitForTimeout(300);
  expect(await editorDoc(page)).toBe(formatted);
  await expect(answer(page)).toHaveCount(0);
  await other.context().close();
});

test("a paragraph reflowed (wrap: auto): the cursor stays on its word, in view", async ({ page }, info) => {
  const dir = folderWith(info, "fmt-wrap", "- paths: [.]\n  pandoc:\n    from: pfm\n    wrap: auto\n    columns: 30\n");
  const name = `${dir}/note.md`;
  const para = "alpha beta gamma delta epsilon zeta eta theta iota kappa lambda mu nu xi omicron pi rho sigma";
  const text = `# Reflow\n\n${para}\n`;
  writeDoc(name, text);
  await openDoc(page, name, text);
  await cursorAt(page, text.indexOf("lambda"));
  await formatFromList(page);
  await expect.poll(async () => (await editorDoc(page)).split("\n").length).toBeGreaterThan(5);
  const now = await editorDoc(page);
  expect(now.split("\n").every((l) => l.length <= 30)).toBe(true);
  expect(await fromCursor(page)).toMatch(/^lambda/);
  // one Undo: the long line again, the cursor on its word still
  await page.keyboard.press(`${await secondary(page)}+z`);
  await expect.poll(() => editorDoc(page)).toBe(text);
  expect(await fromCursor(page)).toMatch(/^lambda/);
});

test("typing while it formats is kept: an edit it touches is left out", async ({ page }, info) => {
  const name = docName(info, "fmt-typing");
  const text = "a  b\n\nc  d\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await page.locator(".cm-content").click();
  // the command, and the person typing over the second run of spaces in
  // the same task, so surely before the answer comes (a timer could fire
  // after it, in WebKit: then the run of spaces is gone already)
  await page.evaluate(() => {
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const view = content.cmTile!.root!.view!;
    const at = view.state.doc.toString().indexOf("c  d") + 1;
    window.dispatchEvent(new CustomEvent("panda-app", { detail: { command: "note.format" }, cancelable: true }));
    view.dispatch({ changes: { from: at, to: at + 2, insert: "-" }, userEvent: "input.type" });
  });
  await expect.poll(() => editorDoc(page)).toBe("a b\n\nc-d\n");
  await expectOnDisk(name, "a b\n\nc-d\n");
});

test("a rejection says the line, and changes nothing", async ({ page }, info) => {
  const name = docName(info, "fmt-rejected");
  // an example list in a footnote's definition, inside another list, which
  // the writer cannot write
  const text = "x\n\n- (@) a\n\n  [^1]: (@) n\n\n- (@) b\n\nT[^1].\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await page.locator(".cm-content").click();
  await formatFromList(page);
  await expect(answer(page)).toHaveText(/Not formatted: this note would read differently after formatting \(line 3\)\./);
  expect(await editorDoc(page)).toBe(text);
});

test("a profile pandablack cannot honour: not in the command list, and said when asked", async ({ page }, info) => {
  const dir = folderWith(info, "fmt-refused", "- paths: [.]\n  pandoc:\n    from: markdown\n");
  const name = `${dir}/note.md`;
  const text = "a  b\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  await page.locator(".cm-content").click();
  await page.keyboard.press(`${await secondary(page)}+Shift+P`);
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.type("Format Document");
  await expect(dialog(page).locator("[role=option]", { hasText: "Format Document" })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();
  await formatAsMenu(page);
  await expect(answer(page)).toHaveText(/^Not formatted: .*\.panblack\.yaml, profile 1 .*Run panblack on it\.$/);
  expect(await editorDoc(page)).toBe(text);
});

test("Panda's own writers are formatted already: the table editor's table, a paste's Markdown", async ({ page }, info) => {
  const name = docName(info, "fmt-writers");
  const text = "Some  text.\n\n| a | b |\n|---|---|\n| c | d |\n\nEnd.\n\n";
  writeDoc(name, text);
  await openDoc(page, name, text);
  const s = await secondary(page);
  // the table editor: a cell's text set (the table written again)
  const lines = await page.locator(".cm-content .cm-line").all();
  await lines[4]!.click();
  await page.keyboard.press("End");
  await page.keyboard.press(`${s}+Alt+Enter`);
  await expect(page.locator("#table-editor")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(page.locator("#table-editor textarea")).toBeFocused();
  await page.keyboard.type(" longer");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  await expect(page.locator("#table-editor")).toBeHidden();
  await expect.poll(() => editorDoc(page)).toContain("longer");
  // a paste of formatted text at the end
  const html = '<h2>Notes</h2><p>Some <b>bold</b>, <i>italic</i>, and <a href="https://example.org/a">a link</a>.</p><ul><li>one</li><li>two</li></ul>';
  await page.evaluate(
    ({ html }) => {
      const content = document.querySelector(".cm-content") as unknown as HTMLElement & { cmTile?: { root?: { view?: View } } };
      const view = content.cmTile!.root!.view!;
      view.dispatch({ selection: { anchor: view.state.doc.length } });
      view.focus();
      const dt = new DataTransfer();
      dt.setData("text/html", html);
      dt.setData("text/plain", "Notes");
      let e: Event;
      try {
        e = new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true });
        if ((e as ClipboardEvent).clipboardData?.getData("text/html") !== html) throw new Error();
      } catch {
        e = new Event("paste", { bubbles: true, cancelable: true });
        Object.defineProperty(e, "clipboardData", { value: dt });
      }
      content.dispatchEvent(e);
    },
    { html },
  );
  await expect.poll(() => editorDoc(page)).toContain("[a link](https://example.org/a)");
  const before = await editorDoc(page);
  // formatted: only the paragraph Panda did not write changes
  await formatFromList(page);
  // (a final line break: the one change a paste at the end leaves)
  await expect.poll(() => editorDoc(page)).toBe(before.replace("Some  text.", "Some text.").replace(/\n*$/, "\n"));
});

test("an outline is formatted by TaskPaper's formatter", async ({ page }, info) => {
  const name = `t/${info.project.name}-fmt-outline.taskpaper`;
  const text = "Home:  \n\t- milk   @due(2026-12-01)\n";
  writeDoc(name, text);
  await page.goto(`/#${name}`);
  await expect.poll(() => editorDoc(page)).toBe(text);
  await page.locator(".cm-content").click();
  await formatFromList(page);
  await expect.poll(() => editorDoc(page)).not.toBe(text);
  const once = await editorDoc(page);
  expect(once).toContain("- milk");
  // formatted already: the same again
  await formatFromList(page);
  await page.waitForTimeout(300);
  expect(await editorDoc(page)).toBe(once);
});

// ---- by hand: Format Document's time in a long note, from the command
// to the text changed. FORMAT_MEASURE=1 scripts/e2e tests/formatdoc.spec.ts

test("by hand: Format Document's time in long notes", async ({ page }, info) => {
  test.skip(!process.env.FORMAT_MEASURE, "FORMAT_MEASURE=1 to measure");
  test.setTimeout(600_000);
  // made-up paragraphs, each with two runs of spaces the formatter takes
  // out (so every paragraph has an edit), headings, a list and code
  const block = (i: number) =>
    `## Part ${i}\n\nThe quick  brown fox ${i} jumps over the lazy dog, again and again, with *emphasis* and a [link](https://example.org/${i})  here.\n\n- one ${i}\n- two\n\n\`\`\`\ncode ${i}\n\`\`\`\n\n`;
  const out: string[] = [];
  for (const size of [100_000, 500_000, 2_000_000]) {
    let text = "";
    for (let i = 0; text.length < size; i++) text += block(i);
    const name = docName(info, `fmt-measure-${size}`);
    const times: number[] = [];
    for (let run = 0; run < 3; run++) {
      writeDoc(name, text);
      await page.goto(`/#${name}`);
      await expect.poll(() => page.evaluate(() => (document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } } | null)?.cmTile?.root?.view?.state.doc.length ?? 0), { timeout: 60_000 }).toBe(text.length);
      await page.locator(".cm-content").click();
      const ms = await page.evaluate(
        () =>
          new Promise<number>((done) => {
            const view = (document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } }).cmTile!.root!.view!;
            const before = view.state.doc.length;
            const t0 = performance.now();
            window.dispatchEvent(new CustomEvent("panda-app", { detail: { command: "note.format" }, cancelable: true }));
            const look = () => (view.state.doc.length !== before ? done(performance.now() - t0) : setTimeout(look, 1));
            look();
          }),
      );
      times.push(ms);
      // (undone, for the next run's page to find it as written)
      await page.keyboard.press(`${await secondary(page)}+z`);
      await expect.poll(() => page.evaluate(() => (document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } }).cmTile!.root!.view!.state.doc.length)).toBe(text.length);
    }
    out.push(`${info.project.name} ${(size / 1000).toFixed(0)} KB: ${summary(times)}`);
  }
  console.log(out.join("\n"));
  info.annotations.push({ type: "format-time", description: out.join("; ") });
});

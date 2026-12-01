// Kinds of document (DESIGN, "Kinds, and files of text"; textmode.ts,
// kinds.ts, main.ts): a file of code opens as text, coloured by its
// language, with line numbers and a code editor's indentation, saved byte
// for byte; no preview (the right side closed), no Markdown commands;
// switching between a note and a file of code keeps each as it is; search
// finds a line of code; a rename (to another kind too) and a removal; a
// `.qmd` is Markdown with its chunk coloured; a folder of dependencies
// leaves its code out of the list. And how a large file opens and types
// (recorded, not asserted).

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { editorText, expectOnDisk, fileAction, hrefOf, preview, readDoc, summary, test, toEnd, library, writeDoc } from "./helpers";

/** The modifier `secondary` is in this page (keymap.ts says which). */
async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** Opens `name` and waits for its text. */
async function open(page: Page, name: string, text: string): Promise<void> {
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page), { message: "the editor's text" }).toBe(text);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

/** The editor's line that holds `text`. */
const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });

function tokens(where: ReturnType<typeof line>, kind: string): Promise<string[]> {
  return where.locator(`.tok-${kind}`).allTextContents();
}

const exists = (name: string) => fs.existsSync(path.join(library, name));
const item = (page: Page, p: string) => page.locator(`#tree [role="treeitem"][data-path="${p}"]`);
const field = (page: Page) => page.locator("#tree form.edit input");

const CODE = ["import os", "", "def f(x):", "    return 'a' + str(x)", ""].join("\r\n");

test("a file of code: coloured, typed in, saved byte for byte, no preview", async ({ page }, info) => {
  const name = `t/${info.project.name}-kinds/tool.py`;
  writeDoc(name, CODE);
  await open(page, name, CODE.replaceAll("\r\n", "\n"));
  await expect(page.locator("body")).toHaveAttribute("data-kind", "text");
  // coloured by Python's parser, with the notes' palette
  await expect.poll(() => tokens(line(page, "def f"), "keyword")).toEqual(["def"]);
  await expect.poll(() => tokens(line(page, "return"), "string")).toEqual(["'a'"]);
  await expect.poll(() => tokens(line(page, "import os"), "keyword")).toEqual(["import"]);
  // line numbers, in a muted gutter
  await expect(page.locator(".cm-lineNumbers .cm-gutterElement", { hasText: /^3$/ })).toBeVisible();
  const gutter = await page.locator(".cm-gutters").evaluate((e) => getComputedStyle(e).color);
  const text = await page.locator(".cm-content").evaluate((e) => getComputedStyle(e).color);
  expect(gutter).not.toBe(text);
  // nothing of Markdown: no styled span
  await expect(page.locator(".cm-content [class*='ps-']")).toHaveCount(0);
  // no preview: its pane hidden, its button gone, no
  // Contents in the right sidebar's switch; History still opens the
  // sidebar, and closes it again
  await expect(page.locator("body")).toHaveAttribute("data-preview", "hidden");
  await expect(page.locator("#preview")).toBeHidden();
  await expect(page.locator("#preview-toggle")).toBeHidden();
  await expect(page.locator("button[data-panel=contents]")).toBeHidden();
  await page.keyboard.press("F1");
  const list = page.getByRole("dialog", { name: "Run a command" });
  await list.getByRole("combobox").fill("this note’s history");
  await expect(list.locator("[role=option]")).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(page.locator("body")).toHaveAttribute("data-right", "history");
  await page.keyboard.press("F1");
  await list.getByRole("combobox").fill("show or hide the preview");
  await expect(page.locator("#quick-summary")).toHaveText("No command’s name holds those words.");
  await page.keyboard.press("Escape");
  await page.keyboard.press("F1");
  await list.getByRole("combobox").fill("this note’s history");
  await page.keyboard.press("Enter");
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  // Enter keeps the indentation (and Python's adds a level after `:`)
  await line(page, "return").click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("y = 1");
  await line(page, "def f").click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("z = 2");
  // Tab and Shift-Tab: a level in and out, the selection's lines
  await line(page, "import os").click();
  await page.keyboard.press("Home");
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Tab");
  await expect(line(page, "import os")).toHaveText("    import os");
  await page.keyboard.press("Shift+Tab");
  await expect(line(page, "import os")).toHaveText("import os");
  // a key of a command only notes have does nothing here (Ctrl-B: strong)
  await line(page, "z = 2").click();
  await page.keyboard.press("End");
  await page.keyboard.press(`${await secondary(page)}+b`);
  // brackets close as in a note
  await page.keyboard.type(" + (1");
  await expectOnDisk(name, ["import os", "", "def f(x):", "    z = 2 + (1)", "    return 'a' + str(x)", "    y = 1", ""].join("\r\n"));
  expect(await editorText(page)).not.toContain("**");
  // the command list has no Markdown command
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  const input = dialog.getByRole("combobox");
  await input.fill("format:");
  await expect(page.locator("#quick-summary")).toHaveText("No command’s name holds those words.");
  await input.fill("table:");
  await expect(page.locator("#quick-summary")).toHaveText("No command’s name holds those words.");
  // (and the text's: finding, and replacing, in the file)
  await input.fill("find in the note");
  await expect(dialog.locator("[role=option]", { hasText: "Find in the note" })).toHaveCount(1);
  await expect(dialog.locator("[role=option]", { hasText: "Replace in the note" })).toHaveCount(1);
  await page.keyboard.press("Escape");
  await page.locator("#editor").screenshot({ path: info.outputPath("code-file.png") });
});

test("a note and a file of code, one after the other: each is as it should be", async ({ page }, info) => {
  const dir = `t/${info.project.name}-kinds-switch`;
  writeDoc(`${dir}/note.md`, "# A note\n\nSome *words*.\n");
  writeDoc(`${dir}/lib.rs`, "fn main() {\n    let s = \"x\";\n}\n");
  for (let round = 0; round < 2; round++) {
    await open(page, `${dir}/note.md`, "# A note\n\nSome *words*.\n");
    await expect(page.locator("body")).toHaveAttribute("data-kind", "markdown");
    await expect(page.locator(".cm-line.ps-heading-1")).toHaveText("# A note");
    await expect(preview(page).locator("h1")).toHaveText("A note");
    await expect(page.locator("#preview")).toBeVisible();
    await expect(page.locator(".cm-gutters")).toHaveCount(0);
    await open(page, `${dir}/lib.rs`, "fn main() {\n    let s = \"x\";\n}\n");
    await expect(page.locator("body")).toHaveAttribute("data-kind", "text");
    await expect.poll(() => tokens(line(page, "let s"), "keyword")).toEqual(["let"]);
    await expect(page.locator(".cm-content [class*='ps-']")).toHaveCount(0);
    await expect(page.locator("body")).toHaveAttribute("data-preview", "hidden");
  }
  // back to the note: its styling and its preview are back
  await page.goBack();
  await expect(page.locator(".cm-line.ps-heading-1")).toHaveText("# A note");
  await expect(page.locator("#preview")).toBeVisible();
});

test("search finds a line in a file of code, and opens it there", async ({ page }, info) => {
  const p = info.project.name;
  const dir = `t/${p}-kinds-search`;
  const word = `numbat${p}`;
  writeDoc(`${dir}/start.md`, "# Start\n");
  writeDoc(`${dir}/job.sh`, `#!/bin/sh\necho one\necho ${word}\n`);
  await open(page, `${dir}/start.md`, "# Start\n");
  await page.keyboard.press(`${await secondary(page)}+Shift+F`);
  const dialog = page.getByRole("dialog", { name: "Search the notes’ text" });
  await dialog.getByRole("combobox").pressSequentially(word);
  const hit = dialog.locator("[role=option].hit");
  await expect(hit).toHaveCount(1);
  await expect(hit).toHaveAttribute("data-path", `${dir}/job.sh`);
  await expect(hit).toHaveAttribute("data-line", "3");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page.locator("#file")).toHaveText(`${dir}/job.sh`);
  await expect(page.locator("body")).toHaveAttribute("data-kind", "text");
  await page.keyboard.type("two");
  await expectOnDisk(`${dir}/job.sh`, "#!/bin/sh\necho one\necho two\n");
});

test("the quick open makes a file of a name with a known extension", async ({ page }, info) => {
  const dir = `t/${info.project.name}-kinds-make`;
  writeDoc(`${dir}/start.md`, "# Start\n");
  await open(page, `${dir}/start.md`, "# Start\n");
  await page.keyboard.press(`${await secondary(page)}+p`);
  const dialog = page.getByRole("dialog", { name: "Open a file" });
  const input = dialog.getByRole("combobox");
  await input.fill(`${dir}/made.py`);
  await expect(dialog.locator("[role=option]")).toHaveText(`Make the file ${dir}/made.py`);
  await input.fill(`${dir}/made`);
  await expect(dialog.locator("[role=option]")).toHaveText(`Make the note ${dir}/made.md`);
  await input.fill(`${dir}/made.py`);
  await input.press("Enter");
  await expect(page.locator("#file")).toHaveText(`${dir}/made.py`);
  await expect(page.locator("body")).toHaveAttribute("data-kind", "text");
  await page.keyboard.type("x = 1");
  await expectOnDisk(`${dir}/made.py`, "x = 1");
});

test("a file of code renamed and removed; a note renamed to code opens again as code", async ({ page }, info) => {
  const dir = `t/${info.project.name}-kinds-rename`;
  writeDoc(`${dir}/a.py`, "x = 1\n");
  writeDoc(`${dir}/b.md`, "# B\n");
  writeDoc(`${dir}/c.md`, "# C\n");
  await open(page, `${dir}/a.py`, "x = 1\n");
  // its name in the tree has its extension
  await expect(item(page, `${dir}/a.py`).locator("> .row")).toHaveText("a.py");
  await item(page, `${dir}/a.py`).locator("> .row").click();
  await fileAction(page, "rename").click();
  await expect(field(page)).toHaveValue("a.py");
  // a name with no extension keeps the file's
  await field(page).fill("tool");
  await field(page).press("Enter");
  await expect(page.locator("#file")).toHaveText(`${dir}/tool.py`);
  expect(exists(`${dir}/tool.py`) && !exists(`${dir}/a.py`)).toBe(true);
  await expect.poll(() => tokens(line(page, "x = 1"), "number")).toEqual(["1"]);
  // a note renamed to a name of code: opened again, as code
  await open(page, `${dir}/b.md`, "# B\n");
  await expect(page.locator(".cm-line.ps-heading-1")).toHaveText("# B");
  await item(page, `${dir}/b.md`).locator("> .row").click();
  await fileAction(page, "rename").click();
  await expect(field(page)).toHaveValue("b");
  await field(page).fill("b.sh");
  await field(page).press("Enter");
  await expect(page.locator("#file")).toHaveText(`${dir}/b.sh`);
  await expect(page.locator("body")).toHaveAttribute("data-kind", "text");
  await expect(page.locator("body")).toHaveAttribute("data-preview", "hidden");
  await expect(page.locator(".cm-content [class*='ps-']")).toHaveCount(0);
  await expect(page.locator("#notice p")).toContainText(`${dir}/b.md was renamed to ${dir}/b.sh`);
  await toEnd(page);
  await page.keyboard.type("echo");
  await expectOnDisk(`${dir}/b.sh`, "# B\necho");
  // removed: to the trash, and the nearest file opens
  await open(page, `${dir}/tool.py`, "x = 1\n");
  await item(page, `${dir}/tool.py`).locator("> .row").click();
  page.once("dialog", (d) => void d.accept());
  await fileAction(page, "remove").click();
  await expect(page.locator("#notice p")).toContainText(`${dir}/tool.py was moved to the trash`);
  expect(exists(`${dir}/tool.py`)).toBe(false);
  expect(readDoc(`${dir}/c.md`).toString()).toBe("# C\n");
});

test("a .qmd opens as Markdown, its chunk coloured", async ({ page }, info) => {
  const name = `t/${info.project.name}-kinds/report.qmd`;
  const text = "# Report\n\n```{python}\ndef g(): pass\n```\n";
  writeDoc(name, text);
  await open(page, name, text);
  await expect(page.locator("body")).toHaveAttribute("data-kind", "markdown");
  await expect(page.locator(".cm-line.ps-heading-1")).toHaveText("# Report");
  await expect.poll(() => tokens(line(page, "def g"), "keyword")).toEqual(["def", "pass"]);
  await expect(preview(page).locator("h1")).toHaveText("Report");
  await expect.poll(() => preview(page).locator("pre .tok-keyword").allTextContents()).toEqual(["def", "pass"]);
});

test("a folder of dependencies: its code left out of the list, its notes in", async ({ page }, info) => {
  const dir = `t/${info.project.name}-kinds-deps`;
  writeDoc(`${dir}/main.py`, "print(1)\n");
  writeDoc(`${dir}/node_modules/pkg/index.js`, "module.exports = 1;\n");
  writeDoc(`${dir}/node_modules/pkg/README.md`, "# pkg\n");
  writeDoc(`${dir}/start.md`, "# Start\n");
  await open(page, `${dir}/start.md`, "# Start\n");
  await page.keyboard.press(`${await secondary(page)}+p`);
  const dialog = page.getByRole("dialog", { name: "Open a file" });
  await dialog.getByRole("combobox").fill(`${dir}/`);
  const paths = () => dialog.locator("[role=option]").evaluateAll((os) => os.map((o) => o.getAttribute("data-path")).sort());
  await expect.poll(paths).toEqual([`${dir}/main.py`, `${dir}/node_modules/pkg/README.md`, `${dir}/start.md`]);
  // the folder is in the tree, with its note
  await expect(item(page, `${dir}/node_modules`)).toBeAttached();
});

/** Opens a large file and types in it: from the address to its first line
 * drawn and coloured, then the time from each key to its character drawn,
 * and the gaps between frames while typing. */
async function measureLarge(page: Page, name: string, first: string, keyword: string): Promise<{ open: number; keys: number[]; frames: number[] }> {
  const t0 = Date.now();
  await page.goto(hrefOf(name));
  await expect(line(page, first).first()).toBeVisible({ timeout: 30_000 });
  await expect.poll(() => line(page, first).first().locator(`.tok-${keyword}`).count(), { timeout: 30_000 }).toBeGreaterThan(0);
  const open = Date.now() - t0;
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.press("PageUp");
  await page.keyboard.press("Enter");
  await page.evaluate(() => {
    const w = window as unknown as { probe: { key: number; times: number[]; want: string }; frames: { last: number; gaps: number[] } };
    w.probe = { key: 0, times: [], want: "" };
    document.addEventListener("keydown", (e) => (w.probe.key = e.timeStamp), true);
    new MutationObserver(() => {
      const p = w.probe;
      if (p.want !== "" && document.querySelector(".cm-content")!.textContent!.includes(p.want)) {
        p.times.push(performance.now() - p.key);
        p.want = "";
      }
    }).observe(document.querySelector(".cm-content")!, { childList: true, subtree: true, characterData: true });
    w.frames = { last: performance.now(), gaps: [] };
    const tick = (t: number) => {
      w.frames.gaps.push(t - w.frames.last);
      w.frames.last = t;
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  let typed = "";
  for (const c of "qwertyuiopasdfghjklz") {
    typed += c;
    await page.evaluate((want) => ((window as unknown as { probe: { want: string } }).probe.want = want), `k${typed}`);
    await page.keyboard.type(typed.length === 1 ? `k${c}` : c);
    await expect.poll(() => page.evaluate(() => (window as unknown as { probe: { want: string } }).probe.want)).toBe("");
  }
  const keys = await page.evaluate(() => (window as unknown as { probe: { times: number[] } }).probe.times);
  const frames = await page.evaluate(() => (window as unknown as { frames: { gaps: number[] } }).frames.gaps.slice(1));
  return { open, keys, frames };
}

function frameSummary(gaps: number[]): string {
  const sorted = [...gaps].sort((a, b) => a - b);
  return JSON.stringify({ median: Math.round(sorted[Math.floor(sorted.length / 2)]!), p99: Math.round(sorted[Math.floor(sorted.length * 0.99)]!), max: Math.round(sorted.at(-1)!) });
}

test("a large file opens and types smoothly: 2 MB of JSON, 20,000 lines of Python", async ({ page }, info) => {
  test.setTimeout(180_000);
  const p = info.project.name;
  const records: string[] = [];
  for (let k = 0; records.join(",\n").length < 2_000_000; k++) {
    records.push(`  {"id": ${k}, "name": "item ${k}", "tags": ["a", "b"], "price": ${k}.5, "ok": true}`);
  }
  const json = `[\n${records.join(",\n")}\n]\n`;
  writeDoc(`t/${p}-kinds-large/data.json`, json);
  const lines: string[] = [];
  for (let k = 0; lines.length < 20_000; k++) lines.push(`def f${k}(x, y=${k}):`, `    """Return a sum."""`, `    s = "x" + str(x)  # ${k}`, `    return s * y`, "");
  writeDoc(`t/${p}-kinds-large/big.py`, lines.join("\n") + "\n");
  for (const [file, first, keyword, what] of [
    ["data.json", '"id": 0', "string", `2 MB of JSON (${records.length} lines)`],
    ["big.py", "def f0(", "keyword", "20,000 lines of Python"],
  ] as const) {
    // (a page of its own for each: its probes are its own)
    const fresh = await page.context().newPage();
    const m = await measureLarge(fresh, `t/${p}-kinds-large/${file}`, first, keyword);
    await fresh.close();
    info.annotations.push({ type: `${what}: from the address to its first line coloured, ms`, description: String(m.open) });
    info.annotations.push({ type: `${what}: a key to its character drawn, ms`, description: summary(m.keys) });
    info.annotations.push({ type: `${what}: frames while typing, ms between them`, description: frameSummary(m.frames) });
  }
});

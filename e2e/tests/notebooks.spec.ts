// Notebooks in the editor (DESIGN, "Notebooks in the editor"; notebook.ts,
// preview.ts, the core's notebook module and docs.rs): an `.ipynb` opens
// as its text (Jupytext's Markdown), its cells styled and its code
// coloured; under each code cell its outputs (text, an error, an image),
// and in the preview after it; a cell edited changes only its source in
// the file; cells added (typed, and by the command) and removed; the file
// changed by another program while open (new outputs; new sources,
// merged); a file that is not a notebook refused in words; an HTML output
// that runs nothing and loads nothing from elsewhere; both copies; and a
// large notebook (300 cells, 20 MB of images) opened and typed in
// (recorded, not asserted). Every notebook here is made by the test.

import * as http from "node:http";
import type { AddressInfo } from "node:net";

import { expect, type Page } from "@playwright/test";

import { editorText, expectOnDisk, hrefOf, preview, readDoc, server, summary, test, writeDoc } from "./helpers";

/** A 1×1 PNG, red. */
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==";

/** A cell's source as Jupyter writes it: a list of lines. */
function lines(text: string): string[] {
  const out = text.split("\n").map((l) => `${l}\n`);
  out[out.length - 1] = out[out.length - 1]!.slice(0, -1);
  return out;
}

type Cell = Record<string, unknown>;

const md = (id: string, text: string): Cell => ({ cell_type: "markdown", id, metadata: {}, source: lines(text) });
const raw = (id: string, text: string): Cell => ({ cell_type: "raw", id, metadata: {}, source: lines(text) });
const code = (id: string, text: string, count: number | null, outputs: unknown[]): Cell => ({
  cell_type: "code",
  execution_count: count,
  id,
  metadata: {},
  outputs,
  source: lines(text),
});
const stream = (text: string, name = "stdout") => ({ name, output_type: "stream", text: lines(text) });
const image = (b64: string, plain = "<Figure>") => ({
  data: { "image/png": b64, "text/plain": [plain] },
  metadata: {},
  output_type: "display_data",
});

/** A notebook as Jupyter writes it (one space of indentation, keys in
 * order). */
function notebook(cells: Cell[]): string {
  const nb = {
    cells,
    metadata: {
      kernelspec: { display_name: "Python 3", language: "python", name: "python3" },
      language_info: { name: "python" },
    },
    nbformat: 4,
    nbformat_minor: 5,
  };
  return JSON.stringify(nb, null, 1) + "\n";
}

const ERROR = {
  ename: "ValueError",
  evalue: "no good",
  output_type: "error",
  traceback: ["\u001b[0;31mValueError\u001b[0m: no good"],
};

function sample(out = "hello"): string {
  return notebook([
    md("aa11", "# Analysis\n\nSome *text* here."),
    code("bb22", "import math\nprint('hello')", 1, [stream(`${out}\n`), image(PNG)]),
    code("cc33", "raise ValueError('no good')", 2, [ERROR]),
    raw("dd44", "a raw cell"),
    md("ee55", "The end."),
  ]);
}

/** The editor's line that holds `text`. */
const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });

async function open(page: Page, name: string, first: string): Promise<void> {
  await page.goto(hrefOf(name));
  await expect(line(page, first).first()).toBeVisible({ timeout: 20_000 });
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

/** Runs a command of the command list by its words. */
async function run(page: Page, words: string): Promise<void> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await dialog.getByRole("combobox").fill(words);
  await expect(dialog.locator("[role=option]")).toHaveCount(1);
  await page.keyboard.press("Enter");
}

/** Whether an image has loaded (it has a width). */
const loaded = (img: ReturnType<typeof line>) => img.evaluate((e) => (e as HTMLImageElement).complete && (e as HTMLImageElement).naturalWidth > 0);

/** The cells of the file on disk. */
function cellsOnDisk(name: string): Cell[] {
  return (JSON.parse(readDoc(name).toString()) as { cells: Cell[] }).cells;
}

test("a notebook opens styled and coloured, its outputs under its cells and in the preview", async ({ page }, info) => {
  const name = `t/${info.project.name}-nb/open.ipynb`;
  writeDoc(name, sample());
  await open(page, name, "# Analysis");
  await expect(page.locator("body")).toHaveAttribute("data-kind", "notebook");
  // the text is Jupytext's Markdown: the header, the cells, a code cell a
  // fenced block in the notebook's language, a raw cell in its markers
  const text = await editorText(page);
  expect(text.startsWith("---\njupyter:\n")).toBe(true);
  expect(text).toContain("```python\nimport math\nprint('hello')\n```");
  expect(text).toContain("<!-- #raw -->\na raw cell\n<!-- #endraw -->");
  // styled cell by cell: a heading, emphasis, the code coloured, the raw
  // cell quiet
  await expect(line(page, "# Analysis")).toHaveClass(/ps-heading-1/);
  await expect(line(page, "Some *text* here.").locator(".ps-emphasis")).toHaveCount(1);
  await expect(line(page, "import math")).toHaveClass(/ps-cell-code/);
  await expect(line(page, "import math").locator(".tok-keyword")).toHaveCount(1);
  await expect(line(page, "a raw cell")).toHaveClass(/ps-cell-raw/);
  // under each code cell, after its closing fence: the count, the text,
  // the image, the error; none of it is the text
  const outs = page.locator(".cm-content .pd-outputs");
  await expect(outs).toHaveCount(2);
  await expect(outs.nth(0).locator(".pd-out-count")).toHaveText("[1]");
  await expect(outs.nth(0).locator("pre.pd-out-text")).toHaveText("hello");
  const img = outs.nth(0).locator(".pd-out-image img");
  await expect.poll(() => loaded(img)).toBe(true);
  await expect(outs.nth(1).locator("pre.pd-out-error")).toHaveText("ValueError: no good");
  expect(await editorText(page)).toBe(text);
  // the preview: the cells, each code cell's outputs after it
  const f = preview(page);
  await expect(f.locator("h1", { hasText: "Analysis" })).toBeVisible();
  await expect(f.locator(".nb-outputs pre.nb-stream")).toHaveText("hello\n");
  await expect(f.locator(".nb-outputs pre.nb-error")).toHaveText("ValueError: no good");
  await expect.poll(() => loaded(f.locator(".nb-outputs img"))).toBe(true);
  await expect(f.locator("pre.nb-raw")).toHaveText("a raw cell");
  // the preview follows the text: the code cell's piece is marked when
  // the cursor is in it
  await line(page, "import math").click();
  await expect(f.locator(".panda-here", { hasText: "import math" }).first()).toBeVisible();
  await page.locator("#editor").screenshot({ path: info.outputPath("notebook.png") });
});

test("a cell edited is saved into its source alone; cells added and removed", async ({ page }, info) => {
  const name = `t/${info.project.name}-nb/edit.ipynb`;
  const bytes = sample();
  writeDoc(name, bytes);
  await open(page, name, "# Analysis");
  // typed in a code cell: the file differs in that cell's source only
  await line(page, "print('hello')").click();
  await page.keyboard.press("End");
  await page.keyboard.type("  # said");
  await expectOnDisk(name, bytes.replace(`"print('hello')"`, `"print('hello')  # said"`));
  // a cell by typing a fenced block at the end
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("\n\n```python\nz = 3\n```");
  await expect.poll(() => cellsOnDisk(name).length).toBe(6);
  const added = cellsOnDisk(name)[5]!;
  expect([added["cell_type"], added["source"], added["outputs"]]).toEqual(["code", ["z = 3"], []]);
  // a cell by the command, below the cell the cursor is in, the cursor in it
  await line(page, "# Analysis").click();
  await run(page, "a new code cell below");
  await page.keyboard.type("w = 4");
  await expect.poll(() => cellsOnDisk(name).length).toBe(7);
  const made = cellsOnDisk(name)[1]!;
  expect([made["cell_type"], made["source"]]).toEqual(["code", ["w = 4"]]);
  // the Markdown cell at the end removed (its lines selected and deleted)
  const end = line(page, "The end.");
  await end.click();
  await page.keyboard.press("Home");
  await page.keyboard.press("Shift+End");
  await page.keyboard.press("Backspace");
  await expect.poll(() => cellsOnDisk(name).some((c) => c["id"] === "ee55")).toBe(false);
  // the other cells' outputs are as they were
  const first = cellsOnDisk(name).find((c) => c["id"] === "bb22")!;
  expect((first["outputs"] as unknown[]).length).toBe(2);
});

test("the file changed by another program: new outputs shown, new sources merged", async ({ page }, info) => {
  const name = `t/${info.project.name}-nb/outside.ipynb`;
  writeDoc(name, sample());
  await open(page, name, "# Analysis");
  const f = preview(page);
  await expect(f.locator(".nb-outputs pre.nb-stream")).toHaveText("hello\n");
  // run again elsewhere: new outputs, the same sources
  writeDoc(name, sample("hello again"));
  await expect(page.locator(".cm-content .pd-outputs pre.pd-out-text").first()).toHaveText("hello again");
  await expect(f.locator(".nb-outputs pre.nb-stream")).toHaveText("hello again\n");
  // a source changed elsewhere while this page types in another cell:
  // both are kept
  await line(page, "The end.").click();
  await page.keyboard.press("End");
  await page.keyboard.type(" Typed here.");
  writeDoc(name, sample("hello again").replace("Some *text* here.", "Some *text* there."));
  await expect(line(page, "Some *text* there.")).toBeVisible();
  await expect(line(page, "The end. Typed here.")).toBeVisible();
  await expect
    .poll(() => {
      const c = cellsOnDisk(name);
      return [c[0]!["source"], c[4]!["source"]];
    })
    .toEqual([["# Analysis\n", "\n", "Some *text* there."], ["The end. Typed here."]]);
});

test("a file that is not a notebook is refused in words, untouched", async ({ page }, info) => {
  // (under a folder of dependencies, where it is not listed: the vault is
  // every test's, and search counts a notebook it cannot read; it opens
  // by its address all the same)
  const name = `t/${info.project.name}-nb/node_modules/broken.ipynb`;
  const bytes = '{"cells": [';
  writeDoc(name, bytes);
  await page.goto(hrefOf(name));
  await expect(page.locator("#notice")).toContainText("This file is not a Jupyter notebook: it is not valid JSON");
  expect(readDoc(name).toString()).toBe(bytes);
});

test("an HTML output runs nothing and loads nothing from elsewhere", async ({ page }, info) => {
  const hits: string[] = [];
  const canary = http.createServer((req, res) => {
    hits.push(req.url ?? "");
    res.end();
  });
  await new Promise<void>((done) => canary.listen(0, "127.0.0.1", done));
  const c = `http://127.0.0.1:${(canary.address() as AddressInfo).port}`;
  const answered: string[] = [];
  page.context().on("response", (r) => answered.push(r.url()));
  const dialogs: string[] = [];
  page.on("dialog", (d) => {
    dialogs.push(d.message());
    void d.dismiss();
  });
  const runs = (tag: string) => `parent.pwned='${tag}';top.pwned='${tag}';fetch('${c}/ran-${tag}')`;
  const html = [
    `<p id="mark">an html output</p>`,
    `<script>${runs("script")}</script>`,
    `<img id="remote" src="${c}/remote.png" onerror="${runs("onerror")}">`,
    `<form id="form" action="${c}/form" method="get"><input name="q" value="1"><button id="submit" type="submit">Send</button></form>`,
    `<a id="js" href="javascript:${runs("js-link")}">a javascript: link</a>`,
    `<meta http-equiv="refresh" content="0; url=${c}/refresh">`,
    `<iframe src="${c}/iframe"></iframe>`,
    `<link rel="stylesheet" href="${c}/style.css">`,
    `<style>@import url("${c}/import.css"); p { background: url("${c}/background.png") } body { display: none }</style>`,
    `</div></div><h1 id="escaped">outside</h1><div>`,
  ].join("\n");
  const name = `t/${info.project.name}-nb/html.ipynb`;
  writeDoc(
    name,
    notebook([
      md("aa11", "# Hostile"),
      code("bb22", "display(HTML(x))", 1, [{ data: { "text/html": lines(html) }, metadata: {}, output_type: "display_data" }]),
      md("cc33", "After the output."),
    ]),
  );
  await open(page, name, "# Hostile");
  // in the editor: a line saying where it is shown, no markup of it
  await expect(page.locator(".cm-content .pd-outputs .pd-out-note")).toHaveText("An HTML output: shown in the preview.");
  const f = preview(page);
  // in the preview, inside its own root: its markup reaches nothing else
  await expect(f.locator("#mark")).toHaveText("an html output");
  await expect(f.locator("p", { hasText: "After the output." })).toBeVisible();
  await expect(f.locator("body > h1#escaped")).toHaveCount(0);
  expect(await f.locator("body").evaluate((b) => getComputedStyle(b).display)).not.toBe("none");
  await page.waitForTimeout(1500);
  await f.locator("#submit").click();
  await f.locator("#js").click();
  await page.waitForTimeout(1500);
  const outcome = await page.evaluate(() => {
    const frame = document.getElementById("preview") as HTMLIFrameElement;
    const w = frame.contentWindow as unknown as { pwned?: string } | null;
    return {
      page: (window as unknown as { pwned?: string }).pwned ?? null,
      frame: w?.pwned ?? null,
      framePath: frame.contentDocument?.location.pathname ?? null,
    };
  });
  canary.close();
  const elsewhere = answered.filter((u) => {
    const url = new URL(u);
    return url.origin !== server.origin && url.protocol !== "data:" && url.protocol !== "about:";
  });
  expect({ outcome, dialogs, hits, elsewhere }).toEqual({
    outcome: { page: null, frame: null, framePath: "/preview.html" },
    dialogs: [],
    hits: [],
    elsewhere: [],
  });
});

test("save a copy as Markdown, and a note as a notebook", async ({ page }, info) => {
  const dir = `t/${info.project.name}-nb-copies`;
  const name = `${dir}/run.ipynb`;
  writeDoc(name, sample());
  await open(page, name, "# Analysis");
  const text = await editorText(page);
  await line(page, "# Analysis").click();
  await run(page, "notebook: save a copy as markdown");
  await expect(page).toHaveURL(/run\.md$/);
  await expectOnDisk(`${dir}/run.md`, text);
  await expect(page.locator("body")).toHaveAttribute("data-kind", "markdown");
  // the note, a copy of the text, made a notebook again: its cells
  await line(page, "# Analysis").click();
  await run(page, "save a copy as a notebook");
  await expect(page).toHaveURL(/run%202\.ipynb$/);
  await expect(page.locator("body")).toHaveAttribute("data-kind", "notebook");
  const cells = cellsOnDisk(`${dir}/run 2.ipynb`).map((c) => [c["cell_type"], c["source"]]);
  expect(cells).toEqual([
    ["markdown", ["# Analysis\n", "\n", "Some *text* here."]],
    ["code", ["import math\n", "print('hello')"]],
    ["code", ["raise ValueError('no good')"]],
    ["raw", ["a raw cell"]],
    ["markdown", ["The end."]],
  ]);
});

/** A PNG of about `size` bytes: a 1×1 image with an ancillary chunk of
 * filler, which any decoder skips. */
function bigPng(size: number, seed: number): string {
  const head = Buffer.from(PNG, "base64");
  const iend = head.length - 12;
  const data = Buffer.alloc(size);
  for (let i = 0; i < size; i++) data[i] = (i * 31 + seed * 7) & 0xff;
  const type = Buffer.from("fiLl");
  const len = Buffer.alloc(4);
  len.writeUInt32BE(size);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(Buffer.concat([type, data])));
  return Buffer.concat([head.subarray(0, iend), len, type, data, crc, head.subarray(iend)]).toString("base64");
}

function crc32(b: Buffer): number {
  let c = ~0;
  for (const x of b) {
    c ^= x;
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
  }
  return ~c >>> 0;
}

test("a large notebook opens and types smoothly: 300 cells, 20 MB of images", async ({ page }, info) => {
  test.setTimeout(180_000);
  const cells: Cell[] = [];
  for (let k = 0; k < 150; k++) {
    cells.push(md(`m${k}`, `## Section ${k}\n\nSome *text* of section ${k}, with \`code\` and a [link](x.md).`));
    const outputs = k % 3 === 0 ? [stream(`value ${k}\n`), image(bigPng(410_000, k))] : [stream(`value ${k}\n`)];
    cells.push(code(`c${k}`, `def f${k}(x):\n    return x * ${k}\n\nprint(f${k}(2))`, k + 1, outputs));
  }
  const name = `t/${info.project.name}-nb-large/big.ipynb`;
  const bytes = notebook(cells);
  writeDoc(name, bytes);
  const t0 = Date.now();
  await page.goto(hrefOf(name));
  await expect(line(page, "## Section 0")).toHaveClass(/ps-heading-2/, { timeout: 30_000 });
  const opened = Date.now() - t0;
  await expect(page.locator(".cm-content .pd-outputs").first()).toBeVisible();
  // typing in a Markdown cell near the top: each key to its character
  // drawn, and the frames meanwhile, the preview open
  await line(page, "Some *text* of section 1,").click();
  await page.keyboard.press("End");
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
  let typed = " k";
  await page.keyboard.type(" ");
  for (const c of "qwertyuiopasdfghjklz") {
    typed += c;
    await page.evaluate((want) => ((window as unknown as { probe: { want: string } }).probe.want = want), typed);
    await page.keyboard.type(typed.length === 3 ? `k${c}` : c);
    await expect.poll(() => page.evaluate(() => (window as unknown as { probe: { want: string } }).probe.want)).toBe("");
  }
  const keys = await page.evaluate(() => (window as unknown as { probe: { times: number[] } }).probe.times);
  const frames = await page.evaluate(() => (window as unknown as { frames: { gaps: number[] } }).frames.gaps.slice(1));
  // the typing reaches the file, into its cell
  await expect.poll(() => (cellsOnDisk(name)[2]!["source"] as string[]).join(""), { timeout: 20_000 }).toContain(typed);
  const sorted = [...frames].sort((a, b) => a - b);
  info.annotations.push({ type: "300 cells, 20 MB of images: the file, MB", description: (bytes.length / (1 << 20)).toFixed(1) });
  info.annotations.push({ type: "300 cells, 20 MB of images: from the address to its first line styled, ms", description: String(opened) });
  info.annotations.push({ type: "300 cells, 20 MB of images: a key to its character drawn, ms", description: summary(keys) });
  info.annotations.push({
    type: "300 cells, 20 MB of images: frames while typing, ms between them",
    description: JSON.stringify({ median: Math.round(sorted[Math.floor(sorted.length / 2)]!), max: Math.round(sorted.at(-1)!) }),
  });
});

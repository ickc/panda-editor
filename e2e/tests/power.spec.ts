// Power mode (DESIGN, "Power mode: a Jupyter server"; power.ts, notebook.ts,
// the core's kernel module): a notebook's cells run through a real
// Jupyter server that scripts/e2e starts on loopback (PANDA_JUPYTER_URL,
// PANDA_JUPYTER_TOKEN; the tests skip without one). Connected through the
// dialog (the address pasted as Jupyter prints it, its token moved out);
// a cell run with Shift-Enter and with its control, `[*]` then its count,
// its outputs under it and in the preview; a long loop interrupted; a
// second page seeing the same; typing above a running cell; disconnecting;
// a notebook opened connects nowhere; the token nowhere the page keeps
// anything. Every notebook here is made by the test; each test shuts its
// kernel down.

import { expect, type Page } from "@playwright/test";

import { fromMenu, hrefOf, newContext, preview, readDoc, test, writeDoc } from "./helpers";

const JUPYTER = process.env.PANDA_JUPYTER_URL ?? "";
const TOKEN = process.env.PANDA_JUPYTER_TOKEN ?? "";

test.skip(JUPYTER === "" || TOKEN === "", "no Jupyter server: scripts/e2e starts one with the pixi environment `jupyter`");

function lines(text: string): string[] {
  const out = text.split("\n").map((l) => `${l}\n`);
  out[out.length - 1] = out[out.length - 1]!.slice(0, -1);
  return out;
}
type Cell = Record<string, unknown>;
const md = (id: string, text: string): Cell => ({ cell_type: "markdown", id, metadata: {}, source: lines(text) });
const code = (id: string, text: string): Cell => ({ cell_type: "code", execution_count: null, id, metadata: {}, outputs: [], source: lines(text) });

function notebook(cells: Cell[], metadata: Record<string, unknown> = {}): string {
  const nb = {
    cells,
    metadata: {
      kernelspec: { display_name: "Python 3", language: "python", name: "python3" },
      language_info: { name: "python" },
      ...metadata,
    },
    nbformat: 4,
    nbformat_minor: 5,
  };
  return JSON.stringify(nb, null, 1) + "\n";
}

const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });

async function open(page: Page, name: string, first: string): Promise<void> {
  await page.goto(hrefOf(name));
  await expect(line(page, first).first()).toBeVisible({ timeout: 20_000 });
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

/** Runs a command of the command list, found by its name. */
async function run(page: Page, name: string): Promise<void> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await dialog.getByRole("combobox").fill(name);
  await dialog.locator(`[role=option][data-path="${name}"]`).click();
  await expect(dialog).toBeHidden();
}

/** Whether the command list offers a command (by its name). */
async function offered(page: Page, name: string): Promise<boolean> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await dialog.getByRole("combobox").fill(name);
  // (the list narrows as it is typed)
  await page.waitForTimeout(150);
  const n = await dialog.locator(`[role=option][data-path="${name}"]`).count();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  return n > 0;
}

/** Connects through the dialog, the address pasted as Jupyter prints it. */
async function connect(page: Page): Promise<void> {
  await line(page, "```python").first().click();
  await run(page, "notebook.connect");
  const dialog = page.getByRole("dialog", { name: "Connect to a Jupyter server" });
  await expect(dialog).toBeVisible();
  const address = dialog.getByLabel("Address");
  await address.fill(`${JUPYTER}/lab?token=${TOKEN}`);
  // the token moved to its own field, the address only the server's
  await expect(address).toHaveValue(JUPYTER);
  await expect(dialog.getByLabel("Token")).toHaveValue(TOKEN);
  await expect(dialog.getByLabel("Token")).toHaveAttribute("type", "password");
  // (loopback: nothing to say about the way there)
  await expect(dialog.locator(".warn")).toHaveText("");
  await dialog.getByRole("button", { name: "Connect" }).click();
  await expect(dialog).toBeHidden({ timeout: 30_000 });
  await expect(page.locator("#kernel")).toBeVisible();
  await expect(page.locator("#kernel")).toHaveAttribute("data-state", /idle|busy/, { timeout: 30_000 });
  await expect(page.locator("#kernel")).toContainText("Python");
}

/** Shuts the kernel down, and waits for the page's restricted look. */
async function shutDown(page: Page): Promise<void> {
  await run(page, "notebook.shutdown");
  await expect(page.locator("#kernel")).toBeHidden({ timeout: 20_000 });
}

/** The outputs' blocks under the code cells, in order. */
const outs = (page: Page) => page.locator(".cm-content .pd-outputs");

test("connect through the dialog; run with Shift-Enter and with the control; [*], then the count; outputs under the cell and in the preview", async ({ page }, info) => {
  test.setTimeout(90_000);
  const name = `t/${info.project.name}-power/run.ipynb`;
  writeDoc(name, notebook([md("a1", "# Runs"), code("b2", "import time\ntime.sleep(1.5)\nprint('ran', 6 * 7)"), code("c3", "x = 40\nx + 2"), md("d4", "The end.")]));
  await open(page, name, "# Runs");
  // no kernel: nothing of running is offered, and Shift-Enter is the
  // text's (a new line)
  await expect(page.locator(".pd-run")).toHaveCount(0);
  await expect(page.locator("#kernel")).toBeHidden();
  expect(await offered(page, "notebook.run")).toBe(false);
  await line(page, "x = 40").click();
  await page.keyboard.press("End");
  await page.keyboard.press("Shift+Enter");
  await expect(line(page, "x = 40")).toHaveCount(1);
  await page.keyboard.press("Backspace");

  await connect(page);
  expect(await offered(page, "notebook.run")).toBe(true);
  expect(await offered(page, "notebook.connect")).toBe(false);
  // Shift-Enter: the cell runs ([*]), the cursor goes to the next cell's
  // first line of code
  await line(page, "time.sleep").click();
  await page.keyboard.press("Shift+Enter");
  await expect(outs(page).first().locator(".pd-out-count")).toHaveText("[*]");
  await page.keyboard.type("#");
  await expect(line(page, "#x = 40")).toHaveCount(1);
  await page.keyboard.press("Backspace");
  await expect(outs(page).first().locator("pre.pd-out-text")).toHaveText("ran 42", { timeout: 20_000 });
  await expect(outs(page).first().locator(".pd-out-count")).toHaveText(/^\[\d+\]$/);
  await expect(preview(page).locator(".nb-outputs", { hasText: "ran 42" })).toHaveCount(1);
  // the control, with markup hidden: one at each code cell, named
  await expect(page.locator(".pd-run")).toHaveCount(0);
  await fromMenu(page, "Hide markup");
  const controls = page.getByRole("button", { name: "Run this cell" });
  await expect(controls).toHaveCount(2);
  await controls.nth(1).click();
  await expect(outs(page).nth(1).locator("pre.pd-out-text")).toHaveText("42", { timeout: 20_000 });
  await expect(preview(page).locator(".nb-outputs", { hasText: "42" })).toHaveCount(2);
  await page.locator("#editor").screenshot({ path: info.outputPath("power.png") });
  await shutDown(page);
  await expect(page.locator(".pd-run")).toHaveCount(0);
});

test("a cell that makes a plotly figure shows its picture when it has run", async ({ page }, info) => {
  test.setTimeout(90_000);
  const name = `t/${info.project.name}-power/plotly.ipynb`;
  // (plotly's default renderer in a kernel: the figure as data only)
  writeDoc(name, notebook([md("a1", "# A figure"), code("b2", "import plotly.graph_objects as go\ngo.Figure(go.Bar(x=['a', 'b', 'c'], y=[3, 1, 2]))")]));
  await open(page, name, "# A figure");
  await connect(page);
  await line(page, "go.Figure").click();
  await page.keyboard.press("Shift+Enter");
  const img = outs(page).first().locator(".pd-out-figure img");
  await expect(img).toHaveCount(1, { timeout: 30_000 });
  const shown = preview(page).locator(".nb-figure img");
  await expect(shown).toHaveCount(1, { timeout: 20_000 });
  for (const i of [img, shown]) {
    await expect.poll(() => i.evaluate((e) => (e as HTMLImageElement).complete && (e as HTMLImageElement).naturalWidth > 0)).toBe(true);
  }
  // its output is the figure's JSON (plotly's renderer), saved in the file

  await expect.poll(() => JSON.stringify(JSON.parse(readDoc(name).toString()))).toContain("application/vnd.plotly.v1+json");

  await shutDown(page);
});

test("a long loop interrupted", async ({ page }, info) => {
  test.setTimeout(90_000);
  const name = `t/${info.project.name}-power/loop.ipynb`;
  writeDoc(name, notebook([code("a1", "import time\nfor i in range(600):\n    time.sleep(0.1)"), code("b2", "print('after')")]));
  await open(page, name, "import time");
  await connect(page);
  await line(page, "for i in range").click();
  await run(page, "notebook.run_all");
  await expect(outs(page).first().locator(".pd-out-count")).toHaveText("[*]", { timeout: 20_000 });
  await expect(outs(page).nth(1).locator(".pd-out-count")).toHaveText("[ ] queued");
  await expect(page.locator("#kernel")).toHaveAttribute("data-state", "busy");
  await run(page, "notebook.interrupt");
  await expect(outs(page).first().locator("pre.pd-out-error")).toContainText("KeyboardInterrupt", { timeout: 20_000 });
  // the cell queued after it is not run
  await expect(page.locator("#kernel")).toHaveAttribute("data-state", "idle", { timeout: 20_000 });
  await expect(page.locator("pre.pd-out-text", { hasText: "after" })).toHaveCount(0);
  await shutDown(page);
  // the notebook was the temporary tab (shown at the start, nothing typed):
  // its cells run, it is kept, and a file clicked opens beside it
  const other = `t/${info.project.name}-power/other.md`;
  writeDoc(other, "# Other\n");
  await page.locator(`#tree [role="treeitem"][data-path="${other}"] > .row`).click();
  await expect(page).toHaveTitle(`${other} · Panda`);
  await expect(page.locator("#strip [role=tab]")).toHaveCount(2);
  await expect(page.locator(`#strip [role=tab][data-path="${name}"]`)).not.toHaveAttribute("data-temporary", "");
});

test("a cell that floods its outputs does not drop the page", async ({ page }, info) => {
  test.setTimeout(120_000);
  let sockets = 0;
  page.on("websocket", () => sockets++);
  const name = `t/${info.project.name}-power/flood.ipynb`;
  // 30 MB printed as fast as Python can (a cell keeps 8 MB), then images
  writeDoc(
    name,
    notebook([
      code("a1", "import sys\nfor i in range(300000):\n    print('x' * 100)\nsys.stdout.flush()"),
      code("b2", "from IPython.display import display, HTML\nfor i in range(3000):\n    display(HTML('<b>%d</b>' % i + 'y' * 2000))"),
      code("c3", "print('after')"),
    ]),
  );
  await open(page, name, "import sys");
  await connect(page);
  await line(page, "import sys").click();
  await run(page, "notebook.run_all");
  await expect(page.locator("#kernel")).toHaveAttribute("data-state", "busy", { timeout: 20_000 });
  await expect(page.locator("#kernel")).toHaveAttribute("data-state", "idle", { timeout: 90_000 });
  // the last cell ran, and its output is in the file (the cells' outputs
  // are far below, out of the editor's drawn lines)
  await expect.poll(() => readDoc(name).toString().includes('"after\\n"'), { timeout: 60_000 }).toBe(true);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
  expect(sockets).toBe(1);
  await shutDown(page);
});

test("a second page sees the same; typing above a running cell; disconnecting", async ({ page, browser }, info) => {
  test.setTimeout(120_000);
  const name = `t/${info.project.name}-power/two.ipynb`;
  writeDoc(name, notebook([md("a1", "# Two"), code("b2", "print('first')"), code("c3", "import time\ntime.sleep(3)\nprint('slow done')")]));
  await open(page, name, "# Two");
  await connect(page);
  const other = await (await newContext(browser)).newPage();
  await open(other, name, "# Two");
  // the kernel, said after `open`
  await expect(other.locator("#kernel")).toBeVisible();
  await expect(other.locator("#kernel")).toContainText("Python");
  await line(page, "time.sleep").click();
  await run(page, "notebook.run");
  await expect(other.locator(".pd-outputs .pd-out-count", { hasText: "[*]" })).toHaveCount(1);
  // typing above the running cell, while it runs: its outputs still land
  // under it
  await line(page, "# Two").click();
  await page.keyboard.press("End");
  await page.keyboard.type("\n\nA line typed while it ran.");
  for (const p of [page, other]) {
    await expect(p.locator(".pd-outputs pre.pd-out-text", { hasText: "slow done" })).toHaveCount(1, { timeout: 20_000 });
    // under the cell that printed it: the last code cell's block
    await expect(outs(p).last().locator("pre.pd-out-text")).toHaveText("slow done");
    await expect(line(p, "A line typed while it ran.")).toHaveCount(1);
  }
  // disconnecting: both pages back to the restricted look; the kernel
  // keeps running on the server
  await run(page, "notebook.disconnect");
  for (const p of [page, other]) {
    await expect(p.locator("#kernel")).toBeHidden({ timeout: 20_000 });
    await expect(p.locator(".pd-run")).toHaveCount(0);
  }
  expect(await offered(page, "notebook.run")).toBe(false);
  expect(await offered(page, "notebook.connect")).toBe(true);
  await other.context().close();
});

test("a notebook opened connects nowhere, whatever its metadata says", async ({ page }, info) => {
  const name = `t/${info.project.name}-power/meta.ipynb`;
  writeDoc(
    name,
    notebook([code("a1", "print('never')")], {
      jupytext: { formats: "ipynb,md", text_representation: { extension: ".md" } },
      kernelspec: { display_name: "Python 3", language: "python", name: "python3" },
      "panda-power": { connect: JUPYTER, token: TOKEN, autorun: true },
      widgets: { state: {} },
    }),
  );
  const sent: string[] = [];
  page.on("websocket", (ws) => ws.on("framesent", (f) => sent.push(String(f.payload))));
  await open(page, name, "print('never')");
  await page.reload();
  await expect(line(page, "print('never')")).toBeVisible({ timeout: 20_000 });
  await page.waitForTimeout(1500);
  expect(sent.length).toBeGreaterThan(0);
  expect(sent.filter((f) => f.includes('"kernel-'))).toEqual([]);
  await expect(page.locator("#kernel")).toBeHidden();
  await expect(page.locator(".pd-outputs")).toHaveCount(0);
});

test("the token is nowhere the page keeps anything", async ({ page }, info) => {
  test.setTimeout(90_000);
  const name = `t/${info.project.name}-power/token.ipynb`;
  writeDoc(name, notebook([code("a1", "print('kept?')")]));
  await open(page, name, "print('kept?')");
  await run(page, "debug.record");
  await connect(page);
  await line(page, "print('kept?')").click();
  await page.keyboard.press("Shift+Enter");
  await expect(page.locator(".pd-outputs pre.pd-out-text", { hasText: "kept?" })).toHaveCount(1, { timeout: 20_000 });
  // (hidden, then left: what the tab keeps is written)
  await page.evaluate(() => window.dispatchEvent(new Event("pagehide")));
  const stored = await page.evaluate(() => {
    const all: string[] = [];
    for (const s of [localStorage, sessionStorage]) for (let i = 0; i < s.length; i++) all.push(`${s.key(i)}=${s.getItem(s.key(i)!)}`);
    return all.join("\n");
  });
  expect(stored).not.toContain(TOKEN);
  // the address is remembered, without the token
  expect(stored).toContain(`panda:jupyter=${JUPYTER}`);
  await run(page, "debug.report");
  const report = page.locator("#report pre");
  await expect(report).toContainText("command");
  expect(await report.textContent()).not.toContain(TOKEN);
  await page.locator("#report button.close").click();
  // the dialog opened again: the address, never the token
  await shutDown(page);
  await run(page, "notebook.connect");
  const dialog = page.getByRole("dialog", { name: "Connect to a Jupyter server" });
  await expect(dialog.getByLabel("Address")).toHaveValue(JUPYTER);
  await expect(dialog.getByLabel("Token")).toHaveValue("");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  expect(await page.content()).not.toContain(TOKEN);
  await run(page, "debug.record");
});

test("run above, below and from here, by the command list and the cell's menu; an error stops them", async ({ page }, info) => {
  test.setTimeout(120_000);
  const name = `t/${info.project.name}-power/from.ipynb`;
  writeDoc(
    name,
    notebook([
      code("a1", "print('one')"),
      md("m2", "Between them."),
      code("b2", "print('two')"),
      code("c3", "raise ValueError('stop')"),
      code("d4", "print('four')"),
    ]),
  );
  await open(page, name, "Between them.");
  expect(await offered(page, "notebook.run_above")).toBe(false);
  await connect(page);
  /** What ran, as the file has it: each code cell's count, then cleared. */
  const ran = () => (JSON.parse(readDoc(name).toString()).cells as Cell[]).filter((c) => c.cell_type === "code").map((c) => c.execution_count !== null);
  const idle = () => expect(page.locator("#kernel")).toHaveAttribute("data-state", "idle", { timeout: 20_000 });

  // from a Markdown cell: above it one cell, and nothing else
  await line(page, "Between them.").click();
  await run(page, "notebook.run_above");
  await expect.poll(ran, { timeout: 20_000 }).toEqual([true, false, false, false]);
  await idle();
  // from here: down to the error, where it stops
  await line(page, "print('two')").click();
  await run(page, "notebook.run_from_here");
  await expect.poll(ran, { timeout: 20_000 }).toEqual([true, true, true, false]);
  await idle();
  await expect(page.locator("pre.pd-out-text", { hasText: "four" })).toHaveCount(0);
  // below: the cells after the cursor's, by the command and by the menu
  await line(page, "raise ValueError").click();
  await run(page, "notebook.run_below");
  await expect.poll(ran, { timeout: 20_000 }).toEqual([true, true, true, true]);
  await idle();

  await fromMenu(page, "Hide markup");
  const control = page.getByRole("button", { name: "Run this cell" }).nth(1);
  await control.click({ button: "right" });
  const menu = page.getByRole("menu", { name: "The cell’s menu" });
  await expect(menu.getByRole("menuitem")).toHaveText(["Run cell", "Run above", "Run below", "Run from here", "Run all cells"]);
  await menu.getByRole("menuitem", { name: "Run above" }).click();
  await expect(page.locator("#notice")).toContainText("1 cell is queued");
  await shutDown(page);
});

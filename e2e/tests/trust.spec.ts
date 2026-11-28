// Restricted mode (DESIGN, "Trusting a library"; trust.ts, the core's
// trust gate): a library opens restricted with no dialog, a quiet shield in
// the bar opens the choice, "Trust this library" and "Restrict this
// library" are commands, every page of the library learns of a change;
// power mode's connect is answered in words while restricted, refused by
// the core whatever the page does, and works once the library is
// trusted; a connection ends when the library is restricted again; on a
// phone's width the shield is Panda's menu's item.
//
// Each project has a server of its own (scripts/e2e: PANDA_TRUST/PROJECT,
// a restricted library), since trusting changes every page of a server;
// the tests of a project run in order.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { menuItem, newContext, test } from "./helpers";

const TRUST = process.env.PANDA_TRUST ?? "";
const JUPYTER = process.env.PANDA_JUPYTER_URL ?? "";
const TOKEN = process.env.PANDA_JUPYTER_TOKEN ?? "";

test.describe.configure({ mode: "serial" });

/** The project's own server and its library on disk. */
function own(project: string): { url: string; vault: string } {
  const dir = path.join(TRUST, project);
  return { url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(), vault: path.join(dir, "vault") };
}

function write(project: string, name: string, text: string): void {
  const file = path.join(own(project).vault, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
}

const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });

async function open(page: Page, project: string, name: string, first: string): Promise<void> {
  await page.goto(`${own(project).url}/#${name}`);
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
  await page.waitForTimeout(150);
  const n = await dialog.locator(`[role=option][data-path="${name}"]`).count();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  return n > 0;
}

const shield = (page: Page) => page.getByRole("button", { name: "Restricted library" });
const answer = (page: Page) => page.locator("#notice .answers");

/** The library restricted again, whatever an earlier test left. */
async function restricted(page: Page): Promise<void> {
  await expect(page.locator("body")).toHaveAttribute("data-library", /^(trusted|restricted)$/);
  if ((await page.locator("body").getAttribute("data-library")) === "trusted") await run(page, "library.restrict");
  await expect(page.locator("body")).toHaveAttribute("data-library", "restricted");
}

function notebook(cells: [string, string][]): string {
  const lines = (t: string) => {
    const out = t.split("\n").map((l) => `${l}\n`);
    out[out.length - 1] = out[out.length - 1]!.slice(0, -1);
    return out;
  };
  return (
    JSON.stringify(
      {
        cells: cells.map(([id, src]) => ({ cell_type: "code", execution_count: null, id, metadata: {}, outputs: [], source: lines(src) })),
        metadata: { kernelspec: { display_name: "Python 3", language: "python", name: "python3" }, language_info: { name: "python" } },
        nbformat: 4,
        nbformat_minor: 5,
      },
      null,
      1,
    ) + "\n"
  );
}

test("a library opens restricted, quietly; the shield opens the choice; trusted, the shield goes and Restrict is offered", async ({ page }, info) => {
  test.skip(info.project.name === "iphone", "the phone's test is below");
  const p = info.project.name;
  write(p, "note.md", "# A note\n");
  await open(page, p, "note.md", "# A note");
  await restricted(page);
  // no dialog when it opens: the shield only, its words its name and tooltip
  await expect(page.locator("dialog[open]")).toHaveCount(0);
  await expect(shield(page)).toBeVisible();
  await expect(shield(page)).toHaveAttribute("title", /restricted on this device/);
  await page.locator("#bar").screenshot({ path: info.outputPath("bar.png") });
  expect(await offered(page, "library.trust")).toBe(true);
  expect(await offered(page, "library.restrict")).toBe(false);
  // the choice, and "Not now": nothing changes
  await shield(page).click();
  const choice = page.getByRole("dialog", { name: "Trust this library?" });
  await expect(choice).toBeVisible();
  await expect(choice.getByRole("button", { name: "Trust this library" })).toBeFocused();
  await page.screenshot({ path: info.outputPath("choice.png") });
  await choice.getByRole("button", { name: "Not now" }).click();
  await expect(choice).toBeHidden();
  await expect(page.locator("body")).toHaveAttribute("data-library", "restricted");
  // trusted from the choice
  await shield(page).click();
  await choice.getByRole("button", { name: "Trust this library" }).click();
  await expect(page.locator("body")).toHaveAttribute("data-library", "trusted");
  await expect(shield(page)).toBeHidden();
  await expect(answer(page)).toContainText("trusted on this device");
  expect(await offered(page, "library.trust")).toBe(false);
  expect(await offered(page, "library.restrict")).toBe(true);
  // kept: the page loaded again is trusted, and the shield stays away
  await page.reload();
  await expect(line(page, "# A note").first()).toBeVisible({ timeout: 20_000 });
  await expect(page.locator("body")).toHaveAttribute("data-library", "trusted");
  await expect(shield(page)).toBeHidden();
  // restricted again by the command: the shield is back
  await run(page, "library.restrict");
  await expect(shield(page)).toBeVisible();
  await expect(answer(page)).toContainText("restricted on this device");
});

test("a second page of the library learns of each change", async ({ page, browser }, info) => {
  test.skip(info.project.name === "iphone", "the phone's test is below");
  const p = info.project.name;
  write(p, "two.md", "# Two pages\n");
  await open(page, p, "two.md", "# Two pages");
  await restricted(page);
  const other = await (await newContext(browser)).newPage();
  await open(other, p, "two.md", "# Two pages");
  await expect(shield(other)).toBeVisible();
  await run(page, "library.trust");
  await expect(shield(other)).toBeHidden();
  await expect(other.locator("body")).toHaveAttribute("data-library", "trusted");
  await run(other, "library.restrict");
  await expect(shield(page)).toBeVisible();
  await expect(page.locator("body")).toHaveAttribute("data-library", "restricted");
  await other.context().close();
});

test("power mode: refused in words while restricted, by the core too; working once trusted; ended when restricted again", async ({ page, browser }, info) => {
  test.skip(info.project.name === "iphone", "the phone's test is below");
  test.skip(JUPYTER === "" || TOKEN === "", "no Jupyter server: scripts/e2e starts one with the pixi environment `jupyter`");
  test.setTimeout(120_000);
  const p = info.project.name;
  const name = "power.ipynb";
  write(p, name, notebook([["a1", "print('ran', 6 * 7)"]]));
  await open(page, p, name, "print('ran'");
  await restricted(page);
  // "connect" answers with the way to trust, in place of its dialog
  await line(page, "print('ran'").click();
  await run(page, "notebook.connect");
  await expect(page.getByRole("dialog", { name: "Connect to a Jupyter server" })).toBeHidden();
  await expect(answer(page)).toContainText("restricted on this device");
  await expect(answer(page)).toContainText("Trust this library");
  // the core refuses whatever a page sends: a request made by hand
  const refused = await page.evaluate(
    async ({ name, address, token }) => {
      const ws = new WebSocket(`${location.origin.replace(/^http/, "ws")}/ws`);
      const answers: Record<number, { t: string; code?: string; message?: string }> = {};
      ws.onmessage = (m) => {
        const v = JSON.parse(String(m.data)) as { id?: number; t: string; code?: string; message?: string };
        if (v.id !== undefined) answers[v.id] = v;
      };
      await new Promise((r) => (ws.onopen = r));
      const ask = async (id: number, r: Record<string, unknown>) => {
        ws.send(JSON.stringify({ ...r, id }));
        for (let i = 0; i < 200 && answers[id] === undefined; i++) await new Promise((x) => setTimeout(x, 25));
        return answers[id];
      };
      await ask(1, { t: "hello", protocol: 0, client: "by-hand" });
      await ask(2, { t: "open", path: name });
      const a = await ask(3, { t: "kernel-connect", path: name, address, token });
      ws.close();
      return a;
    },
    { name, address: JUPYTER, token: TOKEN },
  );
  expect(refused?.t).toBe("error");
  expect(refused?.code).toBe("restricted");
  expect(refused?.message).toContain("Trust this library");
  await expect(page.locator("#kernel")).toBeHidden();

  // trusted: the dialog, the kernel, a cell run
  await shield(page).click();
  await page.getByRole("dialog", { name: "Trust this library?" }).getByRole("button", { name: "Trust this library" }).click();
  await expect(shield(page)).toBeHidden();
  await line(page, "print('ran'").click();
  await run(page, "notebook.connect");
  const dialog = page.getByRole("dialog", { name: "Connect to a Jupyter server" });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel("Address").fill(JUPYTER);
  await dialog.getByLabel("Token").fill(TOKEN);
  await dialog.getByRole("button", { name: "Connect" }).click();
  await expect(dialog).toBeHidden({ timeout: 30_000 });
  await expect(page.locator("#kernel")).toHaveAttribute("data-state", /idle|busy/, { timeout: 30_000 });
  await line(page, "print('ran'").click();
  await page.keyboard.press("Shift+Enter");
  await expect(page.locator(".pd-outputs pre.pd-out-text", { hasText: "ran 42" })).toHaveCount(1, { timeout: 30_000 });

  // restricted again from another page: the connection ends, said where
  // the kernel was, and the shield is back in both
  const other = await (await newContext(browser)).newPage();
  await open(other, p, name, "print('ran'");
  await expect(other.locator("#kernel")).toBeVisible();
  await run(other, "library.restrict");
  for (const q of [page, other]) {
    await expect(q.locator("#kernel")).toBeHidden({ timeout: 20_000 });
    await expect(shield(q)).toBeVisible();
    await expect(q.locator("#notice .events")).toContainText("This library was restricted");
  }
  await other.context().close();
});

test("a phone: the shield is Panda's menu's item, the bar unchanged", async ({ page }, info) => {
  test.skip(info.project.name !== "iphone" && info.project.name !== "chromium", "an iPhone, and Chromium at a phone's width");
  if (info.project.name === "chromium") await page.setViewportSize({ width: 390, height: 760 });
  const p = info.project.name;
  write(p, "phone.md", "# On a phone\n");
  await open(page, p, "phone.md", "# On a phone");
  await restricted(page);
  // no shield in the full bar, and nothing wider than the screen
  await expect(page.locator("#trust")).toBeHidden();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
  // Panda's menu carries it, first
  await page.locator("#mark").click();
  await expect(page.getByRole("menu", { name: "Panda" })).toBeVisible();
  const item = menuItem(page, "Restricted library: trust it…");
  await expect(item).toBeVisible();
  await page.screenshot({ path: info.outputPath("menu.png") });
  await item.click();
  const choice = page.getByRole("dialog", { name: "Trust this library?" });
  await expect(choice).toBeVisible();
  // the choice fits the screen
  const box = await choice.boundingBox();
  const width = await page.evaluate(() => window.innerWidth);
  expect(box !== null && box.x >= 0 && box.x + box.width <= width).toBe(true);
  await choice.getByRole("button", { name: "Trust this library" }).click();
  await expect(page.locator("body")).toHaveAttribute("data-library", "trusted");
  // trusted: the menu has no such item
  await page.locator("#mark").click();
  await expect(page.getByRole("menu", { name: "Panda" })).toBeVisible();
  await expect(menuItem(page, "Restricted library")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.screenshot({ path: info.outputPath("phone.png") });
  await run(page, "library.restrict");
});

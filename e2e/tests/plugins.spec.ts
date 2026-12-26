// The library's plugins (DESIGN, "Plugins"; plugins.ts), against a server
// whose channel is made up (scripts/e2e: `plugins_host`): one is found,
// added, runs in the preview and is removed; one that came with the library
// does not run until it is allowed on this device; what cannot run says so.
//
// Each project has a server and a library of its own, whose tests run in
// order.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { test } from "./helpers";

const PLUGINS = process.env.PANDA_PLUGINS ?? "";
// (nothing here asks for numbers)
const NOTE = "![A cat](a.png){#fig:cat}\n\nSee @fig:cat.\n";

test.describe.configure({ mode: "serial" });

const own = (project: string) => {
  const dir = path.join(PLUGINS, project);
  return { url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(), library: path.join(dir, "library"), data: path.join(dir, "data") };
};
const preview = (page: Page) => page.frameLocator("#preview").locator("body");
const dialog = (page: Page) => page.getByRole("dialog", { name: "Plugins" });
const notice = (page: Page) => page.locator('#notice [data-key="plugins"]');

async function open(page: Page, project: string): Promise<void> {
  fs.writeFileSync(path.join(own(project).library, "note.md"), NOTE);
  await page.goto(`${own(project).url}/#note.md`);
  await expect(page.locator(".cm-content")).toContainText("See @fig:cat", { timeout: 20_000 });
  await read(page, project);
}
/** A phone shows one side at a time: the preview, here. */
async function read(page: Page, project: string): Promise<void> {
  if (project === "iphone") await page.getByRole("group", { name: "Write or read" }).getByRole("button", { name: "Read" }).click();
}

/** The list, by Panda's menu (a phone has no other way to it). */
async function plugins(page: Page): Promise<void> {
  await page.locator("#mark").click();
  await page.getByRole("menu", { name: "Panda" }).getByText("Plugins…").click();
  await expect(dialog(page)).toBeVisible();
}

test("a plugin is found, added, runs at once and with typing, and is removed", async ({ page }, info) => {
  const p = info.project.name;
  await open(page, p);
  await expect(preview(page)).toContainText("See @fig:cat.");
  await plugins(page);
  const d = dialog(page);
  await expect(d.locator("ul.installed li")).toHaveCount(0);
  await d.getByRole("button", { name: "Add a plugin…" }).click();
  const offered = d.getByRole("list", { name: "Plugins to add" });
  await expect(offered.getByRole("listitem")).toHaveText([/^in-lua 0\.1/, /^numbers 1\.0Numbers everything/]);

  // one that cannot run is refused, and nothing is changed
  await d.getByRole("button", { name: "Add in-lua" }).click();
  await expect(d.getByRole("alert")).toContainText("in Lua, which Panda cannot run yet");
  expect(fs.existsSync(path.join(own(p).library, ".panda/pixi.toml"))).toBe(false);

  await d.getByRole("button", { name: "Add numbers" }).click();
  const row = d.locator("ul.installed li");
  await expect(row).toHaveText(/^numbers 1\.0/);
  await expect(row.getByRole("checkbox")).toBeChecked();
  await expect(offered.getByRole("listitem")).toHaveCount(1);
  await page.screenshot({ path: info.outputPath("plugins.png") });
  await d.getByRole("button", { name: "Close" }).click();
  await expect(preview(page)).toContainText("Figure 1");
  await expect(preview(page)).not.toContainText("@fig:cat");
  expect(fs.readFileSync(path.join(own(p).library, ".panda/pixi.toml"), "utf8")).toContain('numbers = "*"');

  // typing goes through it too, and another page's opening
  if (p !== "iphone") {
    await page.locator(".cm-content .cm-line", { hasText: "See @fig:cat" }).click();
    await page.keyboard.press("End");
    await page.keyboard.type(" And @fig:cat.");
    await expect(preview(page).locator("p").last()).toHaveText(/^See .*1\. And .*1\.$/);
  }
  await page.reload();
  await read(page, p);
  await expect(preview(page)).toContainText("Figure 1", { timeout: 20_000 });

  await plugins(page);
  await d.getByRole("button", { name: "Remove numbers from this library" }).click();
  await expect(row).toHaveCount(0);
  await expect(preview(page)).toContainText("@fig:cat");
});

test("one that came with the library runs when it is allowed here, and not before", async ({ page }, info) => {
  const p = info.project.name;
  const { library, data } = own(p);
  // added again, then this device's list taken away: another device's
  await open(page, p);
  await plugins(page);
  await dialog(page).getByRole("button", { name: "Add a plugin…" }).click();
  await dialog(page).getByRole("button", { name: "Add numbers" }).click();
  await expect(dialog(page).locator("ul.installed li")).toHaveCount(1);
  fs.rmSync(path.join(data, "plugins.json"));
  expect(fs.existsSync(path.join(library, ".panda/pixi.lock"))).toBe(true);

  await page.reload();
  await read(page, p);
  await expect(preview(page)).toContainText("See @fig:cat", { timeout: 20_000 });
  await expect(notice(page)).toContainText("The plugin numbers of this library is not allowed on this device");
  await page.screenshot({ path: info.outputPath("held.png") });
  // (the line leads to it)
  await notice(page).getByRole("button", { name: "Plugins…" }).click();
  const on = dialog(page).getByRole("checkbox", { name: /numbers/ });
  await expect(on).not.toBeChecked();
  await on.click();
  await expect(on).toBeChecked();
  await expect(preview(page)).toContainText("Figure 1");
  await expect(notice(page)).toHaveCount(0);
  // and taken back
  await on.click();
  await expect(preview(page)).toContainText("@fig:cat");
  await expect(on).not.toBeChecked();
});

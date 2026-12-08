// A library's first opening shown as it happens (DESIGN, "The first
// opening of a library, shown as it happens"): a
// listing that is slow (a library in iCloud Drive the device has never
// listed) fills the files' list as its folders come, the status line says
// "Reading folders: N so far…" while it is not whole, quick open says that
// nothing matches *so far*, and a remembered tab whose note is not listed
// yet is kept and opens when it arrives; the list whole, the status line
// says Saved again.
//
// Each engine has a server of its own with a made-up coordinator around it
// (scripts/e2e: PANDA_ARRIVING/PROJECT, `cloud_host --hold`): a page's
// listing does not read a folder named in `hold` until its line is taken
// away.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { test } from "./helpers";

const ARRIVING = process.env.PANDA_ARRIVING ?? "";

test.describe.configure({ mode: "serial" });

function own(project: string): { url: string; library: string; dir: string; hold: string } {
  const dir = path.join(ARRIVING, project);
  return {
    url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(),
    library: path.join(dir, "Slow"),
    dir,
    hold: path.join(dir, "hold"),
  };
}

function note(library: string, name: string, text: string): void {
  const file = path.join(library, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
}

/** The strip's tabs, by path. */
function strip(page: Page): Promise<string[]> {
  return page.locator("#strip [role=tab]").evaluateAll((es) => es.map((e) => (e as HTMLElement).dataset["path"] ?? ""));
}

const item = (page: Page, p: string) => page.locator(`#tree [role="treeitem"][data-path="${p}"]`);

test.beforeEach(({ browserName }, info) => {
  test.skip(ARRIVING === "", "no slow library's server (scripts/e2e starts one)");
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), `not in ${browserName}'s project ${info.project.name}`);
});

// (whatever happened, the listing let go: a server whose listing is held
// does not stop)
test.afterEach(({}, info) => {
  if (ARRIVING !== "" && ["webkit", "chromium", "firefox"].includes(info.project.name)) fs.writeFileSync(own(info.project.name).hold, "");
});

test("a slow listing fills as it comes, says so with a count, and keeps a remembered tab until its note arrives", async ({ page }, info) => {
  const o = own(info.project.name);
  fs.writeFileSync(o.hold, "");
  note(o.library, "top.md", "# Top\n\nAt the top.\n");
  note(o.library, "a/a1.md", "# A1\n");
  note(o.library, "slow/s1.md", "# S1\n\nIn the slow folder.\n");
  note(o.library, "slow/s2.md", "# S2\n");
  // two tabs, the top one shown: what a reload brings back
  await page.goto(`${o.url}/#top.md`);
  await expect(page.locator(".cm-content .cm-line", { hasText: "At the top." })).toBeVisible();
  const m = (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
  await page.keyboard.press(`${m}+p`);
  const dialog = page.locator("#quick-open");
  await dialog.getByRole("combobox").fill("slow/s1.md");
  await expect(dialog.locator("[role=option]").first()).toHaveAttribute("data-path", "slow/s1.md");
  await page.keyboard.press(`${m}+Enter`);
  await expect(page.locator(".cm-content .cm-line", { hasText: "In the slow folder." })).toBeVisible();
  await page.locator('#strip [role=tab][data-path="top.md"]').click();
  await expect(page.locator(".cm-content .cm-line", { hasText: "At the top." })).toBeVisible();
  expect(await strip(page)).toEqual(["top.md", "slow/s1.md"]);
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");

  // away: the slow folder's reading held, its note not there yet (iCloud
  // Drive has not got its folder on this device)
  await page.goto("about:blank");
  fs.writeFileSync(o.hold, "slow\n");
  fs.renameSync(path.join(o.library, "slow/s1.md"), path.join(o.dir, "s1-away.md"));
  await page.goto(`${o.url}/`);
  await expect(page.locator(".cm-content .cm-line", { hasText: "At the top." })).toBeVisible();
  // what is listed so far shows; the held folder does not yet
  await expect(item(page, "a")).toBeAttached();
  await expect(item(page, "slow")).toHaveCount(0);
  // the status line says the list is still arriving, with its count
  await expect(page.locator("#status")).toHaveAttribute("data-state", "listing");
  await expect(page.locator("#status")).toHaveText(/^Reading folders: \d+ so far…$/);
  // quick open: nothing matches *so far*
  await page.keyboard.press(`${m}+p`);
  await dialog.getByRole("combobox").fill("s2");
  await expect(page.locator("#quick-summary")).toHaveText("No file matches so far: the library’s list is still arriving.");
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  // the remembered tab is kept, not opened (one tab: no strip), not
  // dropped from the tabs remembered
  expect(await strip(page)).toEqual([]);
  expect(await page.evaluate(() => sessionStorage.getItem("panda:tabs"))).toContain("slow/s1.md");

  // the note there again and the folder read: listed, the tab opens in
  // its place, the status line says Saved again
  fs.renameSync(path.join(o.dir, "s1-away.md"), path.join(o.library, "slow/s1.md"));
  fs.writeFileSync(o.hold, "");
  await expect.poll(() => strip(page)).toEqual(["top.md", "slow/s1.md"]);
  await expect(item(page, "slow")).toBeAttached();
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  await page.keyboard.press(`${m}+p`);
  await dialog.getByRole("combobox").fill("s2");
  await expect(dialog.locator("[role=option]").first()).toHaveAttribute("data-path", "slow/s2.md");
  await page.keyboard.press("Escape");
});

// The timer's own word (main.ts, `arrivingLong`). A browser's timer may
// come before its clock says the time is up: Firefox's does by a
// millisecond, about one time in six (68 of 400 measured in the
// container; Chromium's and WebKit's 0 of 400). The clock alone then said
// "not yet" and the status line stayed on Saved until the next message
// (the test above failed so, alone, 2 times in 30). Here the timer comes
// early in every engine.
test("the list still arriving is said when its timer comes, though the clock says a moment less", async ({ page }, info) => {
  const o = own(info.project.name);
  note(o.library, "top.md", "# Top\n\nAt the top.\n");
  note(o.library, "slow/s2.md", "# S2\n");
  fs.writeFileSync(o.hold, "slow\n");
  await page.addInitScript(() => {
    const real = window.setTimeout.bind(window);
    const early = (f: TimerHandler, ms?: number, ...rest: unknown[]) => real(f, ms !== undefined && ms > 600 && ms <= 800 ? ms - 20 : ms, ...rest);
    window.setTimeout = early as typeof window.setTimeout;
  });
  await page.goto(`${o.url}/#top.md`);
  await expect(page.locator(".cm-content .cm-line", { hasText: "At the top." })).toBeVisible();
  await expect(item(page, "slow")).toHaveCount(0);
  await expect(page.locator("#status")).toHaveAttribute("data-state", "listing");
  await expect(page.locator("#status")).toHaveText(/^Reading folders: \d+ so far…$/);
  // the folder read: whole, Saved again
  fs.writeFileSync(o.hold, "");
  await expect(item(page, "slow")).toBeAttached();
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
});

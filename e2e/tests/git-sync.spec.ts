// Git in Panda (DESIGN, "Git in Panda", "Sync";
// sync.ts): Sync now, VS Code's sync beside the branch: both ways, the
// counts, each state's words ("Synced 14:02", "1 change not sent",
// "Offline", "test does not answer since 14:02"); a conflict's notice,
// which stays until dismissed and offers Compare; the gate (a server
// started without --git shows and offers no sync).
//
// Each engine has a server of its own started with --git (scripts/e2e:
// PANDA_GIT/sync-ENGINE): its library a clone of a bare repository beside
// it, another clone as "another device", and a stand-in ssh first on the
// server's PATH (a file `offline`, `silent` or `hang` beside it plays a
// failure).

import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { test } from "./helpers";

const GIT = process.env.PANDA_GIT ?? "";

test.describe.configure({ mode: "serial" });

interface Own {
  dir: string;
  url: string;
  library: string;
  other: string;
}

function own(name: string): Own {
  const dir = path.join(GIT, name);
  return {
    dir,
    url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(),
    library: path.join(dir, "library"),
    other: path.join(dir, "other"),
  };
}

function git(dir: string, ...args: string[]): string {
  return execFileSync("git", ["-C", dir, ...args], {
    env: { ...process.env, GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "/dev/null" },
    stdio: "pipe",
    encoding: "utf8",
  });
}

/** A commit of `text` to `file` in `dir`; sent to the remote when `dir`
 * is the other device. */
function commit(dir: string, file: string, text: string, push: boolean): void {
  fs.writeFileSync(path.join(dir, file), text);
  git(dir, "add", "-A");
  git(dir, "commit", "-q", "-m", `${file} changed`);
  if (push) git(dir, "push", "-q", "origin", "main");
}

const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });

async function open(page: Page, url: string, name: string, first: string): Promise<void> {
  await page.goto(`${url}/#${name}`);
  await expect(line(page, first).first()).toBeVisible({ timeout: 20_000 });
}

async function offered(page: Page, text: string, name: string): Promise<number> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(text);
  await page.waitForTimeout(200);
  const n = await dialog.locator(`[role=option][data-path="${name}"]`).count();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  return n;
}

const desktop = (name: string) => ["webkit", "chromium", "firefox"].includes(name);
const CLOCK = /\d\d:\d\d/;

test("Sync now both ways: the counts, the open note following, each state's words", async ({ page }, info) => {
  test.skip(!desktop(info.project.name), "the desktop engines'");
  const o = own(`sync-${info.project.name}`);
  await open(page, o.url, "Beta.md", "A note that does not change.");
  const bar = page.locator("#git-sync");
  await expect(bar).toBeVisible();
  await expect(bar).toHaveAttribute("role", "button");
  await expect(bar).toHaveAttribute("title", /origin\/main on test.*Click to sync now/);
  expect(await offered(page, "Git: sync", "git.sync")).toBe(1);

  // a commit here: one to send, counted
  commit(o.library, "Alpha.md", "# Alpha\n\nChanged on this device.\n", false);
  await expect(bar).toHaveText("0↓ 1↑ 1 change not sent", { timeout: 10_000 });
  // another device changes the note open here, and sends
  commit(o.other, "Beta.md", "# Beta\n\nChanged on another device.\n", true);

  // Sync now, by the status line's sync
  await bar.click();
  await expect(page.locator("#notice")).toContainText(/Synced: 1 commit brought in, \d commits sent\./);
  await expect(bar).toHaveText(new RegExp(`^Synced ${CLOCK.source}$`));
  // the open note follows what came
  await expect(line(page, "Changed on another device.")).toBeVisible({ timeout: 10_000 });
  // the other device has this one's commit
  git(o.other, "pull", "-q", "--no-rebase", "origin", "main");
  expect(fs.readFileSync(path.join(o.other, "Alpha.md"), "utf8")).toBe("# Alpha\n\nChanged on this device.\n");

  // offline: its word; ssh's own words in the answer and the tooltip
  fs.writeFileSync(path.join(o.dir, "offline"), "");
  await page.keyboard.press("F1");
  await page.getByRole("dialog", { name: "Run a command" }).getByRole("combobox").fill("Git: sync now");
  await page.keyboard.press("Enter");
  await expect(bar).toHaveText("Offline");
  await expect(bar).toHaveAttribute("title", /Could not resolve hostname test/);
  await expect(page.locator("#notice")).toContainText("Not synced: test cannot be reached");
  fs.rmSync(path.join(o.dir, "offline"));

  // a host that does not answer: since when
  fs.writeFileSync(path.join(o.dir, "silent"), "");
  await bar.click();
  await expect(bar).toHaveText(new RegExp(`^test does not answer since ${CLOCK.source}$`));
  fs.rmSync(path.join(o.dir, "silent"));

  // a host that answers nothing: the person stops the sync, by the same
  // item, at once; "Git: stop syncing" is offered only meanwhile
  expect(await offered(page, "Git: stop syncing", "git.stop")).toBe(0);
  fs.writeFileSync(path.join(o.dir, "hang"), "");
  await bar.click();
  await expect(bar).toHaveText(/Syncing…/);
  await expect(bar).toHaveAttribute("title", /Click to stop\./);
  expect(await offered(page, "Git: stop syncing", "git.stop")).toBe(1);
  await bar.click();
  await expect(page.locator("#notice")).toContainText("Sync stopped by you: nothing of what came was brought in or sent.", { timeout: 5_000 });
  await expect(bar).toHaveText("Sync stopped");
  fs.rmSync(path.join(o.dir, "hang"));

  // back: synced again
  await bar.press("Enter");
  await expect(bar).toHaveText(new RegExp(`^Synced ${CLOCK.source}$`));
});

test("a conflict: what came keeps the name, the notice stays and compares", async ({ page }, info) => {
  test.skip(!desktop(info.project.name), "the desktop engines'");
  const o = own(`sync-${info.project.name}`);
  git(o.other, "pull", "-q", "--no-rebase", "origin", "main");
  commit(o.other, "Folder/Gamma.md", "# Gamma\n\nTheirs.\n", true);
  commit(o.library, "Folder/Gamma.md", "# Gamma\n\nMine.\n", false);
  await open(page, o.url, "Beta.md", "Changed on another device.");
  const bar = page.locator("#git-sync");
  await expect(bar).toHaveText(/1↑/, { timeout: 10_000 });
  await bar.click();
  const notice = page.locator('#notice [data-key^="sync-copy:"]');
  await expect(notice).toContainText("Folder/Gamma.md: the same lines changed here and on another device.");
  const copy = (await notice.getAttribute("data-key"))!.slice("sync-copy:".length);
  expect(copy).toMatch(/^Folder\/Gamma \(conflict, .+, \d{4}-\d\d-\d\d \d\d-\d\d\)\.md$/);
  expect(fs.readFileSync(path.join(o.library, "Folder/Gamma.md"), "utf8")).toBe("# Gamma\n\nTheirs.\n");
  expect(fs.readFileSync(path.join(o.library, copy), "utf8")).toBe("# Gamma\n\nMine.\n");

  // Compare: both, side by side, the line that differs marked
  await notice.getByRole("button", { name: "Compare" }).click();
  const dialog = page.locator("#compare");
  await expect(dialog).toBeVisible();
  await expect(dialog.locator("pre.mine .changed")).toHaveText("Mine.\n");
  await expect(dialog.locator("pre.theirs .changed")).toHaveText("Theirs.\n");
  await expect(dialog.locator("h3.mine")).toContainText(copy);
  await dialog.getByRole("button", { name: "Close" }).click();
  await expect(dialog).toBeHidden();

  // it stays: a page that comes now has it too
  await page.reload();
  await expect(notice).toBeVisible({ timeout: 20_000 });
  // dismissed: gone, for every page
  await notice.getByRole("button", { name: "Dismiss the notice" }).click();
  await expect(notice).toHaveCount(0);
  await page.reload();
  await expect(line(page, "Changed on another device.")).toBeVisible({ timeout: 20_000 });
  await expect(page.locator("#git-sync")).toHaveText(new RegExp(`^Synced ${CLOCK.source}$`));
  await expect(notice).toHaveCount(0);

  // no conflict markers, ever; the other device has both
  for (const f of [path.join(o.library, "Folder/Gamma.md"), path.join(o.library, copy)]) {
    expect(fs.readFileSync(f, "utf8")).not.toMatch(/^(<<<<<<<|=======|>>>>>>>)/m);
  }
  git(o.other, "pull", "-q", "--no-rebase", "origin", "main");
  expect(fs.readFileSync(path.join(o.other, copy), "utf8")).toBe("# Gamma\n\nMine.\n");
});

test("a server started without --git shows and offers no sync", async ({ page }, info) => {
  test.skip(!desktop(info.project.name), "the desktop engines'");
  // (this engine's other server: started without --git)
  const { url } = own(info.project.name);
  await open(page, url, "Beta.md", "A note that does not change.");
  await expect(page.locator("#git")).toBeVisible();
  await expect(page.locator("#git-sync")).toBeHidden();
  expect(await offered(page, "Git: sync", "git.sync")).toBe(0);
});

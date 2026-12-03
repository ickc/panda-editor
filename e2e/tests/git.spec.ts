// Git in Panda (DESIGN, "Git in Panda", "Reading a repository";
// git.ts): a library that is a git repository shows its branch in the
// status line and its changes in the files' list, as VS Code shows them
// (the name in the mark's colour, the letter at the row's end, a dot on a
// folder that holds a change, an ignored folder dimmed); a save marks the
// note; a commit made outside (a terminal) clears the marks while the page
// is open; a restricted library's git is not read, and the status line
// says so (on a phone's width, Panda's menu does).
//
// Each engine has a server of its own (scripts/e2e: PANDA_GIT/ENGINE, a
// made-up repository from scripts/git-library, trusted), since its tests
// commit; one more, restricted, serves every engine (nothing changes it).

import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { menuItem, server, summary, test } from "./helpers";

const GIT = process.env.PANDA_GIT ?? "";

test.describe.configure({ mode: "serial" });

function own(name: string): { url: string; library: string } {
  const dir = path.join(GIT, name);
  return { url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(), library: path.join(dir, "library") };
}

/** The git command in the library, as a terminal would run it. */
function git(library: string, ...args: string[]): void {
  execFileSync(
    "git",
    ["-C", library, "-c", "user.name=Made Up", "-c", "user.email=made-up@example.invalid", "-c", "commit.gpgsign=false", ...args],
    { env: { ...process.env, GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "/dev/null" }, stdio: "pipe" },
  );
}

const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });
const row = (page: Page, p: string) => page.locator(`#tree [role="treeitem"][data-path="${p}"]`);

async function open(page: Page, url: string, name: string, first: string): Promise<void> {
  await page.goto(`${url}/#${name}`);
  await expect(line(page, first).first()).toBeVisible({ timeout: 20_000 });
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

test("the branch and the marks, a save, and a commit made outside", async ({ page }, info) => {
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines'");
  const { url, library } = own(info.project.name);
  await open(page, url, "Beta.md", "A note that does not change.");

  // the branch, with VS Code's `*`: something changed
  const bar = page.locator("#git");
  await expect(bar).toBeVisible();
  await expect(bar).toHaveText("main*");
  await expect(bar).toHaveAttribute("title", /^Git: the branch main\. 2 files changed since the last commit\./);
  await expect(bar.locator(".icon")).toHaveCount(1);

  // the marks: a new note, a folder holding a changed note, an ignored
  // folder dimmed, the unchanged notes unmarked
  await expect(row(page, "New.md")).toHaveAttribute("data-git", "U");
  await expect(row(page, "New.md").locator(":scope > .row > .git")).toHaveText("U");
  await expect(row(page, "Folder")).toHaveAttribute("data-git", "M");
  await expect(row(page, "Folder").locator(":scope > .row > .git.dot")).toHaveCount(1);
  await expect(row(page, "build")).toHaveAttribute("data-git", "I");
  await expect(row(page, "build").locator(":scope > .row > .git")).toHaveCount(0);
  await expect(row(page, "Alpha.md")).not.toHaveAttribute("data-git", /./);
  await expect(row(page, "Beta.md")).not.toHaveAttribute("data-git", /./);
  await expect(row(page, "New.md")).toHaveAttribute("aria-description", "new: not in git yet");
  // (in the mark's colour, not the text's)
  const colour = (p: string) => row(page, p).locator(":scope > .row").evaluate((e) => getComputedStyle(e).color);
  expect(await colour("New.md")).not.toBe(await colour("Beta.md"));

  // the folder opened: the note in it, its letter
  await row(page, "Folder").locator(":scope > .row").click();
  await expect(row(page, "Folder/Gamma.md")).toHaveAttribute("data-git", "M");

  // a save marks the note
  await page.locator(".cm-content").click();
  await page.keyboard.press("ControlOrMeta+End");
  await page.keyboard.type("Typed.");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved", { timeout: 10_000 });
  await expect(row(page, "Beta.md")).toHaveAttribute("data-git", "M", { timeout: 5_000 });
  await expect(bar).toHaveAttribute("title", /3 files changed/);

  // a commit made outside, while the page is open: the committed notes'
  // marks go; the new note, not added, keeps its own
  git(library, "commit", "-qam", "Outside");
  await expect(row(page, "Beta.md")).not.toHaveAttribute("data-git", /./, { timeout: 5_000 });
  await expect(row(page, "Folder")).not.toHaveAttribute("data-git", /./);
  await expect(row(page, "New.md")).toHaveAttribute("data-git", "U");
  await expect(bar).toHaveText("main*");

  // everything committed: no `*`; a branch checked out elsewhere, said
  git(library, "add", "-A");
  git(library, "commit", "-qm", "All");
  await expect(bar).toHaveText("main", { timeout: 5_000 });
  await expect(row(page, "New.md")).not.toHaveAttribute("data-git", /./);
  git(library, "switch", "-qc", "side");
  await expect(bar).toHaveText("side", { timeout: 5_000 });
  git(library, "switch", "-q", "--detach");
  await expect(bar).toHaveText(/^[0-9a-f]{8} \(detached\)$/, { timeout: 5_000 });
  await expect(bar).toHaveAttribute("title", /no branch is checked out/);
  git(library, "switch", "-q", "main");
  await expect(bar).toHaveText("main", { timeout: 5_000 });
});

test("a restricted library's git is not read, and the status line says so", async ({ page }, info) => {
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines'");
  const { url } = own("restricted");
  await open(page, url, "Beta.md", "A note that does not change.");
  const bar = page.locator("#git");
  await expect(bar).toHaveText("Git not read");
  await expect(bar).toHaveAttribute("title", /does not read git in a restricted library/);
  // no marks at all
  await expect(row(page, "New.md")).toBeVisible();
  await expect(page.locator("#tree [data-git]")).toHaveCount(0);
});

test("on a phone's width, Panda's menu says it", async ({ page }, info) => {
  test.skip(info.project.name !== "iphone", "a phone's");
  const { url } = own("restricted");
  await open(page, url, "Beta.md", "A note that does not change.");
  await expect(page.locator("#git")).toBeHidden();
  await page.locator("#mark").click();
  await expect(menuItem(page, "Git not read")).toBeVisible();
  await page.keyboard.press("Escape");
});

// By hand (DESIGN, "Git in Panda", measured): the listing's time with git
// and without, on the main library made a repository of many notes by
// scripts/e2e (`E2E_GIT=20000`, and `E2E_GIT_OFF=1` for the same files
// with no repository): from the page's start to the library's last note
// in the files' list, five times.
//
//     E2E_GIT=20000 GIT_MEASURE=1 scripts/e2e tests/git.spec.ts --project=chromium
test("by hand: the listing's time with git and without", async ({ browser }, info) => {
  test.skip(!process.env["GIT_MEASURE"], "a measurement, run by hand: E2E_GIT=20000 GIT_MEASURE=1 scripts/e2e tests/git.spec.ts");
  test.setTimeout(0);
  const times: number[] = [];
  let said = "";
  for (let i = 0; i < 5; i++) {
    const context = await browser.newContext();
    const page = await context.newPage();
    const started = Date.now();
    await page.goto(server.href);
    await expect(row(page, "Long.md")).toBeVisible({ timeout: 120_000 });
    times.push(Date.now() - started);
    await page.waitForTimeout(1500);
    said = (await page.locator("#git").isVisible()) ? ((await page.locator("#git").textContent()) ?? "") : "(no git)";
    await context.close();
  }
  info.annotations.push({ type: `the listing to Long.md (ms), git: ${said}`, description: summary(times) });
  console.log(`the listing to Long.md, git ${said}: ${summary(times)}`);
});

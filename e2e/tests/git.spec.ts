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

import { fromMenu, menuItem, server, summary, test } from "./helpers";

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

/** The left edge of a line's first character, on screen. */
async function textLeft(page: Page, text: string): Promise<number> {
  return line(page, text).evaluate((el) => {
    const n = document.createTreeWalker(el, NodeFilter.SHOW_TEXT).nextNode()!;
    const r = document.createRange();
    r.setStart(n, 0);
    r.setEnd(n, 1);
    return r.getBoundingClientRect().left;
  });
}

/** Runs the command `name` from the command list (F1), found by its name. */
async function run(page: Page, name: string): Promise<void> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(name);
  await expect(dialog.locator(`[role=option][data-path="${name}"]`)).toBeVisible();
  await expect(dialog.locator("[role=option]")).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
}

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

test("a note's changes beside its text, and its commits in History", async ({ page }, info) => {
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines'");
  const { url, library } = own(info.project.name);
  await open(page, url, "Alpha.md", "A fourth line.");
  // the marks' layer, and no gutter: a document has none (gitgutter.ts)
  const gutter = page.locator("#editor .cm-git-marks");
  await expect(gutter).toHaveCount(1);
  await expect(page.locator("#editor .cm-gutters")).toHaveCount(0);
  // committed as it is: no mark
  await expect(gutter.locator(".cm-git-added, .cm-git-changed, .cm-git-removed")).toHaveCount(0);
  const left = await textLeft(page, "The first line.");

  // a line added at the end, as it is typed (before it is saved)
  await line(page, "A fourth line.").click();
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.keyboard.type("A fifth line.");
  await expect(gutter.locator(".cm-git-added")).toHaveCount(1);
  // a line changed
  await line(page, "The first line.").click();
  await page.keyboard.press("End");
  await page.keyboard.type(" More.");
  await expect(gutter.locator(".cm-git-changed")).toHaveCount(1);
  // the marks take no room: the text has not moved, and the bar is in
  // the line's left margin, before its first character
  expect(await textLeft(page, "The first line.")).toBe(left);
  const bar = (await gutter.locator(".cm-git-changed").boundingBox())!;
  expect(bar.x + bar.width).toBeLessThan(left);
  expect(bar.x).toBeGreaterThanOrEqual((await page.locator("#editor .cm-content").boundingBox())!.x);
  // undone: the mark goes, the text is where it was
  const mod = (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
  await page.keyboard.press(`${mod}+z`);
  await expect(gutter.locator(".cm-git-changed")).toHaveCount(0);
  expect(await textLeft(page, "The first line.")).toBe(left);
  await page.keyboard.type(" More.");
  await expect(gutter.locator(".cm-git-changed")).toHaveCount(1);
  // shown as text: beside the line numbers, as VS Code's, the text after
  await run(page, "view.show_text");
  await expect(page.locator("#editor .cm-gutters")).toHaveCount(1);
  // (the marks are drawn again a frame after the numbers appear)
  await expect(async () => {
    const numbers = (await page.locator("#editor .cm-gutters").boundingBox())!;
    const asText = (await gutter.locator(".cm-git-changed").boundingBox())!;
    expect(asText.x).toBeGreaterThanOrEqual(numbers.x + numbers.width);
    expect(asText.x + asText.width).toBeLessThan(await textLeft(page, "The first line."));
  }).toPass({ timeout: 5000 });
  await run(page, "view.show_document");
  await expect(page.locator("#editor .cm-gutters")).toHaveCount(0);
  // a line removed
  await line(page, "The third line.").click();
  await page.keyboard.press("Home");
  await page.keyboard.press("Shift+End");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await expect(gutter.locator(".cm-git-removed")).toHaveCount(1);
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved", { timeout: 10_000 });

  // committed outside while the page is open: the marks go
  git(library, "commit", "-qam", "Alpha: three changes");
  await expect(gutter.locator(".cm-git-added, .cm-git-changed, .cm-git-removed")).toHaveCount(0, { timeout: 5_000 });

  // the History: the saves and the commits in one list, newest first
  await fromMenu(page, "History");
  const pane = page.locator("#history-pane");
  const commits = pane.locator("li.commit button");
  await expect(commits.first()).toContainText("Alpha: three changes", { timeout: 5_000 });
  await expect(commits).toHaveCount(4);
  await expect(commits.nth(1)).toContainText("Alpha: a fourth line");
  await expect(commits.nth(2)).toContainText("Alpha: the second line Made Up");
  await expect(commits.nth(3)).toContainText("The first notes");
  await expect(pane.locator("li:not(.commit) button").first()).toBeVisible();
  // a commit chosen: what it changed
  await commits.nth(2).click();
  await expect(pane.locator("pre .removed")).toHaveText(["− The second line.\n"]);
  await expect(pane.locator("pre .added")).toHaveText(["+ The second line, changed.\n"]);
  await expect(pane.locator("button.restore")).toBeHidden();
  await commits.nth(3).click();
  await expect(pane.locator("pre .note").first()).toContainText("added by this commit");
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

test("git that never answers: said, and a note is typed and saved, its History its saves", async ({ page }, info) => {
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines'");
  // (scripts/e2e: a .gitignore that is a link to a named pipe; the
  // budget a second)
  const { url, library } = own("stuck");
  const name = `Stuck-${info.project.name}.md`;
  await open(page, url, name, `A note of ${info.project.name}.`);
  const bar = page.locator("#git");
  await expect(bar).toHaveText("Git not answering", { timeout: 10_000 });
  await expect(bar).toHaveAttribute("title", /quit Panda and open it again/);
  await expect(page.locator("#editor .cm-git-marks")).toHaveCount(0);
  await line(page, `A note of ${info.project.name}.`).click();
  await page.keyboard.press("End");
  await page.keyboard.type(" Typed while git is stuck.");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved", { timeout: 10_000 });
  expect(fs.readFileSync(path.join(library, name), "utf8")).toContain("Typed while git is stuck.");
  await fromMenu(page, "History");
  const pane = page.locator("#history-pane");
  await expect(pane.locator("li:not(.commit) button").first()).toBeVisible();
  await expect(pane.locator("li.commit")).toHaveCount(0);
});

test("a large commit's changes are shown in part", async ({ page }, info) => {
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines'");
  const { url, library } = own(info.project.name);
  // 30,000 lines added in one commit (100,000 and 3,000,000
  // once made the page say "Maximum call stack size exceeded")
  const big = "# Big\n\n" + Array.from({ length: 30_000 }, (_, i) => `Line ${i + 1}.`).join("\n") + "\n";
  fs.writeFileSync(path.join(library, "Big.md"), big);
  git(library, "add", "Big.md");
  git(library, "commit", "-qm", "Big: thirty thousand lines");
  await open(page, url, "Big.md", "Line 1.");
  await fromMenu(page, "History");
  const pane = page.locator("#history-pane");
  const commit = pane.locator("li.commit button", { hasText: "Big: thirty thousand lines" });
  await expect(commit).toBeVisible({ timeout: 5_000 });
  const t = Date.now();
  await commit.click();
  await expect(pane.locator("pre .note").last()).toContainText("more lines of this commit's changes are not shown", { timeout: 10_000 });
  const took = Date.now() - t;
  // (the lines shown: at most 20,000, GitHub's for a file; the rest
  // counted)
  const shown = await pane.locator("pre .added, pre .removed, pre .same, pre .gap").count();
  expect(shown).toBeLessThanOrEqual(20_000);
  expect(shown).toBeGreaterThan(19_990);
  await expect(pane.locator("pre .note").last()).toContainText(/… 10,0\d\d more lines/);
  info.annotations.push({ type: "measure", description: `20,000 lines shown in ${took} ms` });
  console.log(`[${info.project.name}] a commit of 30,000 lines: 20,000 shown in ${took} ms`);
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

// Git in Panda (DESIGN, "Git in Panda", "Commit and discard";
// commit.ts): Commit… from the branch in the status line, as Zed's; the
// changed files with git's letters, a message and one button, as VS Code's
// and Zed's commit box; nothing ticked commits every change, some ticked
// those; Ctrl-Enter (Cmd-Enter) commits. A note's changes discarded, asked
// first; what was discarded is in its History and comes back from there.
// A server started without --git offers neither.
//
// Each engine has a server of its own started with --git (scripts/e2e:
// PANDA_GIT/commit-ENGINE, a made-up repository from scripts/git-library
// with a made-up identity and a home folder of its own).

import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { fromMenu, test } from "./helpers";

const GIT = process.env.PANDA_GIT ?? "";

test.describe.configure({ mode: "serial" });

function own(name: string): { url: string; library: string } {
  const dir = path.join(GIT, name);
  return { url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(), library: path.join(dir, "library") };
}

/** The git command's output in the library, as a terminal would run it. */
function git(library: string, ...args: string[]): string {
  return execFileSync("git", ["-C", library, ...args], {
    env: { ...process.env, GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "/dev/null" },
    stdio: "pipe",
    encoding: "utf8",
  });
}

const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });
const row = (page: Page, p: string) => page.locator(`#tree [role="treeitem"][data-path="${p}"]`);

async function open(page: Page, url: string, name: string, first: string): Promise<void> {
  await page.goto(`${url}/#${name}`);
  await expect(line(page, first).first()).toBeVisible({ timeout: 20_000 });
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

/** The command list (F1) filtered by `text`: whether it offers the
 * command `name`. */
async function offered(page: Page, text: string, name: string): Promise<number> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(text);
  // (the list follows the typing)
  await page.waitForTimeout(200);
  const n = await dialog.locator(`[role=option][data-path="${name}"]`).count();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  return n;
}

const desktop = (name: string) => ["webkit", "chromium", "firefox"].includes(name);

test("Commit…: the notes ticked, then every change, typing not saved yet included", async ({ page }, info) => {
  test.skip(!desktop(info.project.name), "the desktop engines'");
  const { url, library } = own(`commit-${info.project.name}`);
  await open(page, url, "Beta.md", "A note that does not change.");
  const bar = page.locator("#git");
  await expect(bar).toHaveText("main*");
  await expect(bar).toHaveAttribute("role", "button");
  await expect(bar).toHaveAttribute("title", /Click to commit/);

  // the branch opens Commit…: the changes, who commits, one button
  await bar.click();
  const dialog = page.locator("#commit");
  await expect(dialog).toBeVisible();
  await expect(dialog.locator("textarea")).toBeFocused();
  await expect(dialog.locator("textarea")).toHaveAttribute("placeholder", 'Message (commit on "main")');
  const rows = dialog.locator("li");
  await expect(rows).toHaveCount(2);
  await expect(dialog.locator('li[data-path="Folder/Gamma.md"] .letter')).toHaveText("M");
  await expect(dialog.locator('li[data-path="New.md"] .letter')).toHaveText("U");
  await expect(dialog.locator(".author")).toHaveText("Committed by Made Up <made-up@example.invalid>, as git says. No hook runs.");
  await expect(dialog.locator(".scope")).toHaveText("Commits every change: all 2 files. Tick some to commit only those.");
  // no message: said, nothing committed
  await dialog.locator("button.commit").click();
  await expect(dialog.locator(".error")).toHaveText("A commit needs a message.");

  // one ticked: only it, by Ctrl-Enter (Cmd-Enter)
  await dialog.locator('li[data-path="New.md"] input').check();
  await expect(dialog.locator(".scope")).toHaveText("Commits the file ticked.");
  await dialog.locator("textarea").fill("Add New");
  await page.keyboard.press("ControlOrMeta+Enter");
  await expect(dialog).toBeHidden();
  await expect(page.locator("#notice")).toContainText("Committed one file on main");
  expect(git(library, "log", "-1", "--format=%s %an <%ae>")).toBe("Add New Made Up <made-up@example.invalid>\n");
  expect(git(library, "show", "--name-status", "--format=", "HEAD")).toBe("A\tNew.md\n");
  await expect(row(page, "New.md")).not.toHaveAttribute("data-git", /./, { timeout: 5_000 });
  await expect(row(page, "Folder")).toHaveAttribute("data-git", "M");

  // typing, then at once Commit… from the command list, nothing ticked:
  // every change, the typing too
  await page.locator(".cm-content").click();
  await page.keyboard.press("ControlOrMeta+End");
  await page.keyboard.type("Typed.");
  await page.keyboard.press("F1");
  await page.getByRole("dialog", { name: "Run a command" }).getByRole("combobox").fill("Git: commit");
  await page.keyboard.press("Enter");
  await expect(dialog).toBeVisible();
  await expect(dialog.locator('li[data-path="Beta.md"] .letter')).toHaveText("M", { timeout: 5_000 });
  await expect(rows).toHaveCount(2);
  await dialog.locator("textarea").fill("The rest");
  await dialog.locator("button.commit").click();
  await expect(dialog).toBeHidden();
  await expect(page.locator("#notice")).toContainText("Committed 2 files on main");
  expect(git(library, "show", "HEAD:Beta.md")).toContain("Typed.");
  // (git's own word: nothing of the notes left; Panda's .panda folder,
  // hidden, is not a note)
  expect(git(library, "status", "--porcelain", "--", "Beta.md", "Folder", "New.md")).toBe("");
  await expect(bar).toHaveText("main", { timeout: 5_000 });
  // nothing to commit: said, the button off
  await bar.click();
  await expect(dialog.locator(".scope")).toHaveText("Nothing changed since the last commit.");
  await expect(dialog.locator("button.commit")).toBeDisabled();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
});

test("a note's changes discarded: asked first, and back from its History", async ({ page }, info) => {
  test.skip(!desktop(info.project.name), "the desktop engines'");
  const { url, library } = own(`commit-${info.project.name}`);
  await open(page, url, "Alpha.md", "The first line.");
  await line(page, "The first line.").click();
  await page.keyboard.press("End");
  await page.keyboard.type(" Precious.");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved", { timeout: 10_000 });
  await expect(row(page, "Alpha.md")).toHaveAttribute("data-git", "M", { timeout: 5_000 });

  // asked, and not: nothing changes
  page.once("dialog", (d) => void d.dismiss());
  await page.keyboard.press("F1");
  await page.getByRole("dialog", { name: "Run a command" }).getByRole("combobox").fill("Git: discard");
  await page.keyboard.press("Enter");
  await expect(line(page, "Precious.")).toBeVisible();

  // asked, and yes: the last commit's text, in the page and on disk
  let question = "";
  page.once("dialog", (d) => {
    question = d.message();
    void d.accept();
  });
  await page.keyboard.press("F1");
  await page.getByRole("dialog", { name: "Run a command" }).getByRole("combobox").fill("Git: discard");
  await page.keyboard.press("Enter");
  await expect(line(page, "Precious.")).toHaveCount(0, { timeout: 5_000 });
  expect(question).toContain("Are you sure you want to discard changes in 'Alpha.md'?");
  expect(question).toContain("stays in its History");
  await expect.poll(() => fs.readFileSync(path.join(library, "Alpha.md"), "utf8")).not.toContain("Precious.");
  await expect(row(page, "Alpha.md")).not.toHaveAttribute("data-git", /./, { timeout: 5_000 });

  // the History has it: restored from there
  await fromMenu(page, "History");
  const pane = page.locator("#history-pane");
  const versions = pane.locator("li:not(.commit) button");
  await expect(versions.first()).toContainText("restored", { timeout: 5_000 });
  await versions.nth(1).click();
  await expect(pane.locator("pre")).toContainText("Precious.");
  page.once("dialog", (d) => void d.accept());
  await pane.locator("button.restore").click();
  await expect(line(page, "Precious.")).toBeVisible({ timeout: 5_000 });
});

test("a new note's changes discarded from Commit…: to the trash", async ({ page }, info) => {
  test.skip(!desktop(info.project.name), "the desktop engines'");
  const { url, library } = own(`commit-${info.project.name}`);
  fs.writeFileSync(path.join(library, "Scrap.md"), "# Scrap\n");
  await open(page, url, "Beta.md", "A note that does not change.");
  await expect(row(page, "Scrap.md")).toHaveAttribute("data-git", "U", { timeout: 5_000 });
  await page.locator("#git").click();
  const dialog = page.locator("#commit");
  const scrap = dialog.locator('li[data-path="Scrap.md"]');
  await expect(scrap).toBeVisible();
  let question = "";
  page.once("dialog", (d) => {
    question = d.message();
    void d.accept();
  });
  await scrap.locator("button.discard").click();
  await expect(scrap).toHaveCount(0, { timeout: 5_000 });
  expect(question).toContain("Are you sure you want to DELETE the following untracked file: 'Scrap.md'?");
  expect(fs.existsSync(path.join(library, "Scrap.md"))).toBe(false);
  await expect(row(page, "Scrap.md")).toHaveCount(0);
});

test("Commit…: the focus kept by its row when the list follows, and a link left out", async ({ page }, info) => {
  test.skip(!desktop(info.project.name), "the desktop engines'");
  const { url, library } = own(`commit-${info.project.name}`);
  fs.writeFileSync(path.join(library, "Zeta.md"), "# Zeta\n");
  fs.symlinkSync("Beta.md", path.join(library, "Link.md"));
  await open(page, url, "Beta.md", "A note that does not change.");
  await page.locator("#git").click();
  const dialog = page.locator("#commit");
  const link = dialog.locator('li[data-path="Link.md"]');
  await expect(link).toBeVisible({ timeout: 5_000 });
  await expect(link.locator("input")).toBeDisabled();
  await expect(link.locator("button.discard")).toBeDisabled();
  await expect(dialog.locator(".scope")).toContainText("A link is left out");
  // the focus on Zeta's box; a file written before it in the list
  await dialog.locator('li[data-path="Zeta.md"] input').focus();
  const focusedRow = () => page.evaluate(() => (document.activeElement?.closest("li") as HTMLElement | null)?.dataset["path"] ?? document.activeElement?.tagName);
  await expect.poll(focusedRow).toBe("Zeta.md");
  fs.writeFileSync(path.join(library, "Aaa.md"), "# Aaa\n");
  await expect(dialog.locator('li[data-path="Aaa.md"]')).toBeVisible({ timeout: 10_000 });
  await expect.poll(focusedRow).toBe("Zeta.md");
  // every change but the link
  await dialog.locator("textarea").fill("Every change but the link");
  await dialog.locator("button.commit").click();
  await expect(dialog).toBeHidden();
  const names = git(library, "show", "--name-only", "--format=", "HEAD");
  expect(names).toContain("Zeta.md");
  expect(names).toContain("Aaa.md");
  expect(names).not.toContain("Link.md");
});

test("Commit…: a name from Panda's settings where git names none", async ({ page }, info) => {
  test.skip(!desktop(info.project.name), "the desktop engines'");
  // (the Mac application cannot read ~/.gitconfig; this
  // server's home has none, and the repository's own name is taken away)
  const { url, library } = own(`commit-${info.project.name}`);
  const settings = path.join(path.dirname(process.env.PANDA_SETTINGS ?? ""), `git-commit-${info.project.name}-settings.json`);
  fs.writeFileSync(settings, JSON.stringify({ git: { name: "Ada Lovelace", email: "ada@example.com" } }));
  git(library, "config", "--unset", "user.name");
  git(library, "config", "--unset", "user.email");
  try {
    await open(page, url, "Beta.md", "A note that does not change.");
    await page.locator("#git").click();
    const dialog = page.locator("#commit");
    await expect(dialog.locator(".author")).toHaveText("Committed by Ada Lovelace <ada@example.com>, from Panda's settings. No hook runs.", { timeout: 5_000 });
    await page.keyboard.press("Escape");
    // the address taken away: none, and the words say where to put them
    fs.writeFileSync(settings, JSON.stringify({ git: { name: "Ada Lovelace" } }));
    await expect
      .poll(
        async () => {
          await page.locator("#git").click();
          // (the dialog asks the list again as it opens: its line comes after)
          await expect(dialog.locator(".author")).not.toBeEmpty();
          const t = (await dialog.locator(".author").textContent()) ?? "";
          await page.keyboard.press("Escape");
          return t;
        },
        { timeout: 10_000 },
      )
      .toContain("Panda's settings");
  } finally {
    git(library, "config", "user.name", "Made Up");
    git(library, "config", "user.email", "made-up@example.invalid");
    fs.writeFileSync(settings, "{}");
  }
});

test("a server started without --git offers no commit", async ({ page }, info) => {
  test.skip(!desktop(info.project.name), "the desktop engines'");
  // (this engine's other server: started without --git)
  const { url } = own(info.project.name);
  await open(page, url, "Beta.md", "A note that does not change.");
  const bar = page.locator("#git");
  await expect(bar).toBeVisible();
  await expect(bar).not.toHaveAttribute("role", /./);
  await bar.click();
  await expect(page.locator("#commit")).toBeHidden();
  expect(await offered(page, "Git: commit", "git.commit")).toBe(0);
  expect(await offered(page, "Git: discard", "git.discard")).toBe(0);
});

// A coordinated library with notes not downloaded (DESIGN, "Coordinated
// reads and saves"; tree.ts, main.ts, finder.ts): a note whose content is
// not on the device is marked in the tree with a cloud; opening it says it
// is being fetched when that takes more than a moment, then shows it, and
// the mark goes; a search leaves such notes, says how many, and offers to
// search them too, which fetches them first. Typing in a coordinated
// library is saved through the coordinator, nothing made beside the note.
//
// Each engine has a server of its own with a made-up coordinator around it
// (scripts/e2e: PANDA_CLOUD/PROJECT, `cloud_host`: the notes named in
// `remote` are "not downloaded", and an opening of one waits 1.2 s; every
// call is written to `record`); the tests of a project run in order.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { test } from "./helpers";

const CLOUD = process.env.PANDA_CLOUD ?? "";

test.describe.configure({ mode: "serial" });

/** The project's own server, its library (Cloud) and its coordinator's
 * files. */
function own(project: string): { url: string; library: string; remote: string; record: string } {
  const dir = path.join(CLOUD, project);
  return {
    url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(),
    library: path.join(dir, "Cloud"),
    remote: path.join(dir, "remote"),
    record: path.join(dir, "record"),
  };
}

/** What the coordinator was asked, one line each. */
function asked(project: string): string[] {
  return fs.readFileSync(own(project).record, "utf8").split("\n").filter((l) => l !== "");
}

const item = (page: Page, p: string) => page.locator(`#tree [role="treeitem"][data-path="${p}"]`);

/** The files shown (on a narrow window behind their button). */
async function showFiles(page: Page): Promise<void> {
  if (!(await page.locator("#tree").isVisible())) await page.locator("#files-toggle").click();
  await expect(page.locator("#tree")).toBeVisible();
}

test("a note not downloaded is marked; opening it says it is fetched, then shows it, unmarked", async ({ page }, info) => {
  test.skip(CLOUD === "", "no coordinated server (scripts/e2e starts one)");
  const p = info.project.name;
  const o = own(p);
  // (named "not downloaded" before it is made: the server asks once about
  // a file it has seen, until the file changes)
  fs.writeFileSync(o.remote, "away.md\n");
  fs.writeFileSync(path.join(o.library, "here.md"), "# Here\n");
  fs.writeFileSync(path.join(o.library, "away.md"), "# Away\n\nFrom the cloud.\n");
  await page.goto(`${o.url}/`);
  await showFiles(page);
  await expect(item(page, "away.md")).toHaveAttribute("data-remote", "true");
  await expect(item(page, "away.md").locator(".icon.remote")).toBeVisible();
  await expect(item(page, "away.md").locator("a")).toHaveAttribute("title", "away.md: not downloaded on this device yet");
  await expect(item(page, "here.md")).not.toHaveAttribute("data-remote", /.*/);
  await expect(item(page, "here.md").locator(".icon.remote")).toHaveCount(0);
  // opened: the opening waits while it is fetched, and says so
  await item(page, "away.md").locator("a").click();
  await expect(page.locator("#notice")).toContainText("Fetching away.md: it is not downloaded on this device yet.");
  await expect(page.locator(".cm-content .cm-line", { hasText: "From the cloud." })).toBeVisible();
  await expect(page.locator("#notice")).not.toContainText("Fetching away.md");
  await showFiles(page);
  await expect(item(page, "away.md")).not.toHaveAttribute("data-remote", /.*/);
  await expect(item(page, "away.md").locator(".icon.remote")).toHaveCount(0);
  expect(asked(p)).toContain("read away.md");
  // a note on the device opens at once: nothing said of fetching
  await item(page, "here.md").locator("a").click();
  await expect(page.locator(".cm-content .cm-line", { hasText: "# Here" })).toBeVisible();
  await expect(page.locator("#notice")).not.toContainText("Fetching");
});

test("typing is saved through the coordinator, nothing made beside the note", async ({ page }, info) => {
  test.skip(CLOUD === "", "no coordinated server (scripts/e2e starts one)");
  const p = info.project.name;
  const o = own(p);
  fs.writeFileSync(path.join(o.library, "typed.md"), "# Typed\n");
  fs.writeFileSync(o.record, "");
  await page.goto(`${o.url}/#typed.md`);
  await expect(page.locator(".cm-content .cm-line", { hasText: "# Typed" })).toBeVisible();
  await page.locator(".cm-content").click();
  await page.keyboard.press("ControlOrMeta+End");
  await page.keyboard.type("A word.");
  await expect.poll(() => fs.readFileSync(path.join(o.library, "typed.md"), "utf8"), { timeout: 10_000 }).toBe("# Typed\nA word.");
  expect(asked(p)).toContain("write typed.md");
  // (no temporary of a save beside the note, ever)
  expect(fs.readdirSync(o.library).filter((n) => n.includes(".panda-"))).toEqual([]);
});

test("a search leaves the notes not downloaded, says how many, and searches them too when asked", async ({ page }, info) => {
  test.skip(CLOUD === "", "no coordinated server (scripts/e2e starts one)");
  const p = info.project.name;
  const o = own(p);
  const word = `quagga${p}`;
  fs.writeFileSync(o.remote, "far one.md\nfar two.md\n");
  fs.writeFileSync(path.join(o.library, "near.md"), `# Near\n\nA ${word} nearby.\n`);
  fs.writeFileSync(path.join(o.library, "far one.md"), `# Far\n\nA ${word} far away.\n`);
  fs.writeFileSync(path.join(o.library, "far two.md"), `# Far two\n\nNothing.\n`);
  await page.goto(`${o.url}/#near.md`);
  await expect(page.locator(".cm-content .cm-line", { hasText: "# Near" })).toBeVisible();
  const mac = (await page.locator("html").getAttribute("data-keyboard")) === "apple";
  await page.keyboard.press(`${mac ? "Meta" : "Control"}+Shift+F`);
  const dialog = page.getByRole("dialog", { name: "Search the notes’ text" });
  await dialog.getByRole("combobox").fill(word);
  await expect(dialog.locator("[role=option].hit")).toHaveCount(1);
  await expect(page.locator("#quick-summary")).toHaveText("No file’s name holds it; 1 line; 2 notes were not searched (not downloaded on this device).");
  const fetch = dialog.locator("[role=option].fetch");
  await expect(fetch).toHaveText(/Search the 2 notes not downloaded too/);
  await expect(fetch).toContainText("fetched first: it takes a while");
  expect(asked(p).filter((l) => l.startsWith("fetch"))).toEqual([]);
  // asked: fetched first, all at once, then searched
  await fetch.click();
  await expect(dialog.locator("[role=option].hit")).toHaveCount(2);
  await expect(page.locator("#quick-summary")).toHaveText("No file’s name holds it; 2 lines.");
  await expect(dialog.locator("[role=option].fetch")).toHaveCount(0);
  expect(asked(p)).toContain("fetch 2");
  // the dialog stays, the query too
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("combobox")).toHaveValue(word);
});

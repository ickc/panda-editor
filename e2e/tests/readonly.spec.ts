// A read-only library (DESIGN, "The manual"): Panda's manual as the Mac
// application serves it, its notes laid out from the program and nothing
// writable. Here its notes served by `panda serve --read-only`
// (scripts/e2e: PANDA_READONLY_URL, one server for every engine: nothing
// in it changes). The page: the text takes no typing, the status line
// says "Read only" where it says Saved, a command that would change the
// text changes nothing, the files' actions are refused in words; the
// first page's title block shows; nothing is written in the folder.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { editorDoc, fileAction, preview, test } from "./helpers";

const URL_ = process.env.PANDA_READONLY_URL ?? "";
const FOLDER = process.env.PANDA_READONLY ?? "";

/** Every file under the folder with its bytes. */
function snapshot(): string {
  const out: string[] = [];
  const walk = (dir: string) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true }).sort((a, b) => a.name.localeCompare(b.name))) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) walk(p);
      else out.push(`${path.relative(FOLDER, p)} ${fs.readFileSync(p).toString("base64")}`);
    }
  };
  walk(FOLDER);
  return out.join("\n");
}

async function openFirst(page: Page): Promise<string> {
  await page.goto(`${URL_}/#index.md`);
  await expect(page.locator(".cm-content .cm-line").first()).toBeVisible({ timeout: 20_000 });
  await expect(page.locator("#status")).toHaveAttribute("data-state", "readonly");
  return editorDoc(page);
}

test("the manual read only: no typing, “Read only” where Saved is said, its title shown, nothing written", async ({ page }) => {
  test.skip(URL_ === "", "no read-only server (scripts/e2e)");
  const before = snapshot();
  const text = await openFirst(page);
  await expect(page.locator("#status")).toHaveText("Read only");
  await expect(page.locator("#status")).toHaveAttribute("title", /not changed/);
  // the title block of the first page
  await expect(preview(page).locator("header#title-block-header h1.title")).toHaveText("Start here");
  // a key typed, a line deleted, a paste: nothing changes
  await page.locator(".cm-line", { hasText: "Panda is a place to write notes" }).click();
  await page.keyboard.type("typed ");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Enter");
  await page.evaluate(() => {
    const data = new DataTransfer();
    data.setData("text/plain", "pasted");
    document.querySelector(".cm-content")!.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  });
  // a command that would change the text (the command list's Strong)
  await page.keyboard.press(process.platform === "darwin" ? "Meta+b" : "Control+b");
  await page.waitForTimeout(300);
  expect(await editorDoc(page)).toBe(text);
  await expect(page.locator("#status")).toHaveText("Read only");
  // the cursor and the selection still move (Find and copying work)
  await page.keyboard.press("Control+End");
  await expect.poll(() => page.evaluate(() => document.activeElement?.closest(".cm-editor") !== null)).toBe(true);
  // a new note: refused in words
  await fileAction(page, "note").click();
  const field = page.locator("#tree form.edit input");
  await field.fill("new note");
  await field.press("Enter");
  // (said under the name, as any refusal of a name)
  await expect(page.locator("#tree form.edit")).toContainText("read only");
  await page.keyboard.press("Escape");
  // nothing written in the folder, no .panda
  await page.waitForTimeout(300);
  expect(snapshot()).toBe(before);
  expect(fs.existsSync(path.join(FOLDER, ".panda"))).toBe(false);
});

// Integrity rule 3 through a page: the server is killed (SIGKILL) while
// the page types, and started again; the page loses nothing it typed,
// acknowledged or not. A restart is, for the page, a dropped connection:
// the journal keeps the versions, so the page pulls and pushes as after
// any drop. (scripts/e2e runs a second server for this, which a loop on
// the host kills when the file `kill` appears in PANDA_CONTROL, and starts
// again on the same port.)

import * as fs from "node:fs";
import * as path from "node:path";

import { expect } from "@playwright/test";

import { editorText, expectState, hrefOf, test, toEnd } from "./helpers";

const url = process.env.PANDA_RESTART_URL ?? "";
const library = process.env.PANDA_RESTART_LIBRARY ?? "";
const control = process.env.PANDA_CONTROL ?? "";

/** Asks the loop on the host to kill the server; waits until it has. */
async function kill(): Promise<void> {
  fs.writeFileSync(path.join(control, "kill"), "");
  await expect.poll(() => fs.existsSync(path.join(control, "kill")), { timeout: 5000 }).toBe(false);
}

test("typing while the server is killed and started again loses nothing", async ({ page }, info) => {
  test.skip(url === "", "run by scripts/e2e, with its restarting server");
  const name = `${info.project.name}-restart.md`;
  fs.writeFileSync(path.join(library, name), "Before the crash\n");
  await page.goto(new URL(hrefOf(name), url).href);
  await expect.poll(() => editorText(page)).toBe("Before the crash\n");
  await toEnd(page);
  const words = Array.from({ length: 40 }, (_, i) => `w${i}é😀`);
  // typing goes on, a key every 15 ms; the server is killed twice meanwhile
  const typing = (async () => {
    for (const w of words) await page.keyboard.type(`${w} `, { delay: 15 });
  })();
  await page.waitForTimeout(400);
  await kill();
  await page.waitForTimeout(1200);
  await kill();
  await typing;
  const want = `Before the crash\n${words.map((w) => `${w} `).join("")}`;
  expect(await editorText(page)).toBe(want);
  // back, saved, and every key on disk
  await expectState(page, "saved");
  await expect
    .poll(() => fs.readFileSync(path.join(library, name), "utf8"), { timeout: 20_000 })
    .toBe(want);
  // a reload shows it: the server's text is the page's
  await page.reload();
  await expect.poll(() => editorText(page)).toBe(want);
});

// What state the page is in (status.ts): saving then saved; offline and
// reconnecting, the typing kept; the notice when a file of mixed line
// endings was written with one; and a failed save, impossible to miss,
// until the server's retry succeeds.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page, type WebSocketRoute } from "@playwright/test";

import { docName, expectOnDisk, expectState, openDoc, test, toEnd, library, writeDoc } from "./helpers";

/** Records every state the status line takes, in order. */
async function recordStates(page: Page): Promise<void> {
  await page.evaluate(() => {
    const line = document.getElementById("status")!;
    const w = window as unknown as { states: string[] };
    w.states = [line.dataset["state"] ?? ""];
    new MutationObserver(() => w.states.push(line.dataset["state"] ?? "")).observe(line, {
      attributes: true,
      attributeFilter: ["data-state"],
    });
  });
}
const states = (page: Page) => page.evaluate(() => (window as unknown as { states: string[] }).states);

test("saving, then saved", async ({ page }, info) => {
  const name = docName(info, "saving");
  writeDoc(name, "Text\n");
  await openDoc(page, name, "Text\n");
  await expectState(page, "saved");
  await recordStates(page);
  await toEnd(page);
  await page.keyboard.type("more");
  await expectOnDisk(name, "Text\nmore");
  await expectState(page, "saved");
  await expect(page.locator("#status")).toHaveText("Saved");
  const seen = await states(page);
  expect(seen[0]).toBe("saved");
  expect(seen).toContain("saving");
  expect(seen.at(-1)).toBe("saved");
});

test("offline and reconnecting: the typing is kept", async ({ page, context }, info) => {
  const name = docName(info, "offline-states");
  writeDoc(name, "Start\n");
  let cut = false;
  const live: WebSocketRoute[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    if (cut) {
      ws.close();
      return;
    }
    ws.connectToServer();
    live.push(ws);
  });
  await openDoc(page, name, "Start\n");
  // the device goes offline and the connection with it
  cut = true;
  await context.setOffline(true);
  for (const ws of live.splice(0)) await ws.close();
  await expectState(page, "offline");
  await expect(page.locator("#status")).toHaveText("Offline");
  await toEnd(page);
  await page.keyboard.type("kept");
  // back online, the server not yet reachable: reconnecting
  await context.setOffline(false);
  await expectState(page, "reconnecting");
  await expect(page.locator("#status")).toHaveAttribute("title", /kept/);
  cut = false;
  await expectOnDisk(name, "Start\nkept");
  await expectState(page, "saved");
});

test("a file of mixed line endings: the notice says what was written", async ({ page }, info) => {
  const name = docName(info, "mixed");
  writeDoc(name, "one\r\ntwo\nthree\r\n");
  await openDoc(page, name, "one\ntwo\nthree\n");
  await expect(page.locator("#notice")).toBeHidden();
  await toEnd(page);
  await page.keyboard.type("four");
  await expectOnDisk(name, "one\r\ntwo\r\nthree\r\nfour");
  const notice = page.locator("#notice");
  await expect(notice).toBeVisible();
  await expect(notice).toHaveText(new RegExp(`${name} had mixed line endings: it was saved with CRLF throughout\\.`));
  // something that happened to the data: in the log of such, until seen
  await expect(notice.locator('.events[role="log"] [data-kind="event"]')).toHaveCount(1);
  await notice.getByRole("button", { name: "Dismiss the notice" }).click();
  await expect(notice).toBeHidden();
});

test("a failed save cannot be missed, and clears when the file is saved", async ({ page }, info) => {
  const name = `t/${info.project.name}-failing/doc.md`;
  writeDoc(name, "Safe\n");
  const dir = path.join(library, path.dirname(name));
  await openDoc(page, name, "Safe\n");
  // the folder cannot be written: the server's atomic save fails
  fs.chmodSync(dir, 0o555);
  try {
    await toEnd(page);
    await page.keyboard.type("unsaved");
    const alert = page.getByRole("alert");
    await expect(alert).toBeVisible();
    await expect(alert).toContainText(`${name} was not saved`);
    await expect(alert).toContainText("keep this page open");
    await expectState(page, "failed");
    await expect(page.locator("#status")).toHaveText("Not saved");
    // it stays while the failure lasts (the server tries again)
    await page.waitForTimeout(2500);
    await expect(alert).toBeVisible();
  } finally {
    fs.chmodSync(dir, 0o755);
  }
  // the next try succeeds: the alert goes, the text is on disk
  await expectOnDisk(name, "Safe\nunsaved");
  await expect(page.getByRole("alert")).toBeHidden();
  await expectState(page, "saved");
});

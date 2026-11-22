// Two pages on one file converge with each other and with the disk; a
// reload keeps the text; typing while the connection is cut and restored
// loses nothing.

import { expect, test, type Page, type WebSocketRoute } from "@playwright/test";

import { docName, editorText, expectOnDisk, openDoc, readDoc, toEnd, toStart, writeDoc } from "./helpers";

test("two pages on one file converge", async ({ browser }, info) => {
  const name = docName(info, "two");
  writeDoc(name, "middle\n");
  const [a, b] = await Promise.all([browser.newContext(), browser.newContext()]);
  const pa = await a.newPage();
  const pb = await b.newPage();
  await openDoc(pa, name, "middle\n");
  await openDoc(pb, name, "middle\n");
  await toStart(pa);
  await toEnd(pb);
  // both type at once, a word at a time
  const type = async (p: Page, who: string) => {
    for (let i = 0; i < 8; i++) await p.keyboard.type(`${who}${i}é😀 `);
  };
  await Promise.all([type(pa, "a"), type(pb, "b")]);
  await expect
    .poll(async () => {
      const [ta, tb] = await Promise.all([editorText(pa), editorText(pb)]);
      return ta === tb;
    })
    .toBe(true);
  const text = await editorText(pa);
  for (let i = 0; i < 8; i++) {
    expect(text).toContain(`a${i}é😀 `);
    expect(text).toContain(`b${i}é😀 `);
  }
  await expectOnDisk(name, text);
  await expect(pa.locator("#status")).toHaveText("saved");
  await expect(pb.locator("#status")).toHaveText("saved");
  await Promise.all([a.close(), b.close()]);
});

test("a reload keeps the text", async ({ page }, info) => {
  const name = docName(info, "reload");
  writeDoc(name, "Before\n");
  await openDoc(page, name, "Before\n");
  await toEnd(page);
  await page.keyboard.type("after 😀");
  await expectOnDisk(name, "Before\nafter 😀");
  await page.reload();
  await expect.poll(() => editorText(page)).toBe("Before\nafter 😀");
});

test("typing while the connection is cut loses nothing", async ({ page }, info) => {
  const name = docName(info, "offline");
  writeDoc(name, "Start\n");
  // Every WebSocket goes through this route, so the test can cut it: while
  // `cut`, connections are closed as soon as they open.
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
  await toEnd(page);
  await page.keyboard.type("online ");
  await expectOnDisk(name, "Start\nonline ");

  cut = true;
  for (const ws of live.splice(0)) await ws.close();
  await expect(page.locator("#status")).toContainText("offline");
  await page.keyboard.type("typed while cut é😀");
  await page.keyboard.press("Enter");
  await page.keyboard.type("two lines");
  // nothing of it reached the disk
  expect(readDoc(name).toString()).toBe("Start\nonline ");

  cut = false;
  await expectOnDisk(name, "Start\nonline typed while cut é😀\ntwo lines");
  await expect(page.locator("#status")).toHaveText("saved");
  expect(await editorText(page)).toBe("Start\nonline typed while cut é😀\ntwo lines");
});

// Typing reaches the file on disk exactly: line endings, the byte order
// mark, non-ASCII text and emoji (integrity rules 1 and 4, through the
// whole loop).

import { expect, test } from "@playwright/test";

import { docName, editorText, expectOnDisk, openDoc, toEnd, toStart, writeDoc } from "./helpers";

test("a \\n file", async ({ page }, info) => {
  const name = docName(info, "lf");
  writeDoc(name, "First line\n");
  await openDoc(page, name, "First line\n");
  await toEnd(page);
  await page.keyboard.type("Second: héllo wörld, ñ, 中文, 😀 and 👩‍🔬.");
  await page.keyboard.press("Enter");
  await page.keyboard.type("end");
  await toStart(page);
  await page.keyboard.type("Ça 🎉 ");
  const want = "Ça 🎉 First line\nSecond: héllo wörld, ñ, 中文, 😀 and 👩‍🔬.\nend";
  await expectOnDisk(name, want);
  expect(await editorText(page)).toBe(want);
  await expect(page.locator("#status")).toHaveText("saved");
});

test("a \\r\\n file with a byte order mark", async ({ page }, info) => {
  const name = docName(info, "crlf");
  writeDoc(name, "﻿Une ligne\r\nDeux\r\n");
  // the editor sees neither the mark nor the carriage returns
  await openDoc(page, name, "Une ligne\nDeux\n");
  await toEnd(page);
  await page.keyboard.type("Trois 😀");
  await page.keyboard.press("Enter");
  await page.keyboard.type("Quatre");
  await expectOnDisk(name, "﻿Une ligne\r\nDeux\r\nTrois 😀\r\nQuatre");
});

test("deleting across an emoji and a combining mark", async ({ page }, info) => {
  const name = docName(info, "delete");
  writeDoc(name, "aé😀b\n");
  await openDoc(page, name, "aé😀b\n");
  await toEnd(page);
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("End");
  // b, then the emoji (one press: CodeMirror deletes by character)
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Backspace");
  await expectOnDisk(name, "aé\n");
});

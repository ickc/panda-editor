// Cmd-S formats the note when `format_on_save` is on (DESIGN,
// "Formatting"): off by default, so Cmd-S does nothing; on, it formats;
// the save while typing never does. The person's settings file says it,
// which every page of the one server reads, so this runs after the
// settings' project, in the three engines one after another
// (playwright.config.ts), and leaves no file behind.

import * as fs from "node:fs";

import { expect, type Page } from "@playwright/test";

import { docName, editorDoc, expectOnDisk, expectState, openDoc, test, writeDoc } from "./helpers";

test.describe.configure({ mode: "serial" });

const file = process.env.PANDA_SETTINGS ?? "";

function settings(text: string): void {
  fs.writeFileSync(`${file}.tmp`, text);
  fs.renameSync(`${file}.tmp`, file);
}

test.afterAll(() => {
  fs.rmSync(file, { force: true });
});

async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

test("off by default: Cmd-S does nothing", async ({ page }, info) => {
  expect(file).not.toBe("");
  fs.rmSync(file, { force: true });
  const name = docName(info, "fmtsave-off");
  writeDoc(name, "a  b\n");
  await openDoc(page, name, "a  b\n");
  await page.locator(".cm-content").click();
  await page.keyboard.press(`${await secondary(page)}+s`);
  await page.waitForTimeout(500);
  expect(await editorDoc(page)).toBe("a  b\n");
  await expectOnDisk(name, "a  b\n");
});

test("on: Cmd-S formats the note; the save while typing does not", async ({ page }, info) => {
  const name = docName(info, "fmtsave-on");
  writeDoc(name, "a  b\n");
  await openDoc(page, name, "a  b\n");
  settings(JSON.stringify({ format_on_save: "on" }));
  await page.locator(".cm-content").click();
  const s = await secondary(page);
  // (until the page has the setting: Cmd-S again)
  await expect
    .poll(async () => {
      await page.keyboard.press(`${s}+s`);
      return editorDoc(page);
    })
    .toBe("a b\n");
  await expectOnDisk(name, "a b\n");
  // typing is saved as it is typed, unformatted
  await page.keyboard.press(`${s}+End`);
  await page.keyboard.type("c  d");
  await expectState(page, "saved");
  await expectOnDisk(name, "a b\nc  d");
  await page.waitForTimeout(500);
  expect(await editorDoc(page)).toBe("a b\nc  d");
  // one Undo takes the formatting back (after the typing's own)
  await page.keyboard.press(`${s}+s`);
  await expect.poll(() => editorDoc(page)).toBe("a b\nc d\n");
  await page.keyboard.press(`${s}+z`);
  await expect.poll(() => editorDoc(page)).toBe("a b\nc  d");
  // and off again
  settings(JSON.stringify({ format_on_save: "off" }));
  await page.waitForTimeout(500);
  await page.keyboard.press(`${s}+s`);
  await page.waitForTimeout(500);
  expect(await editorDoc(page)).toBe("a b\nc  d");
});

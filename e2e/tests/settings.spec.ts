// The person's settings file (DESIGN, "The person's settings file"): the
// core reads it and watches it, and every page takes the new values
// without a reload. It changes the look of every page of the one server
// the tests share, so this runs in the project that comes after all the
// others (playwright.config.ts), in WebKit, one test at a time, and puts
// the file back as it was (not there) at the end.

import * as fs from "node:fs";

import { expect, type Page } from "@playwright/test";

import { docName, editorText, hrefOf, preview, test, writeDoc } from "./helpers";

test.describe.configure({ mode: "serial" });

const file = process.env.PANDA_SETTINGS ?? "";

function settings(text: string): void {
  // as an editor saves: another file renamed over it
  fs.writeFileSync(`${file}.tmp`, text);
  fs.renameSync(`${file}.tmp`, file);
}

test.afterAll(() => {
  fs.rmSync(file, { force: true });
});

const background = (page: Page, selector: string) =>
  page.evaluate((s) => getComputedStyle(document.querySelector(s)!).backgroundColor, selector);
const previewBody = (page: Page, property: "backgroundColor" | "fontSize" | "fontFamily") =>
  preview(page)
    .locator("body")
    .evaluate((b, p) => getComputedStyle(b)[p], property);
const editor = (page: Page, selector: string, property: "fontSize" | "fontFamily") =>
  page.evaluate(([s, p]) => getComputedStyle(document.querySelector(s!)!)[p as "fontSize"], [selector, property]);

async function openNote(page: Page, name: string): Promise<void> {
  writeDoc(name, "# Settings\n\nA paragraph.\n");
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("# Settings\n\nA paragraph.\n");
  await expect(preview(page).locator("h1")).toHaveText("Settings");
}

test("the file says where it is, and a ground it forces applies at once", async ({ page }, info) => {
  expect(file).not.toBe("");
  fs.rmSync(file, { force: true });
  await openNote(page, docName(info, "settings-ground"));
  await expect(page.locator("#settings-file")).toHaveText(`Settings: ${file}`);
  await expect.poll(() => background(page, "#editor")).toBe("rgb(14, 14, 14)");
  settings(JSON.stringify({ write: { ground: "paper" }, read: { ground: "ink" } }));
  await expect.poll(() => background(page, "#editor")).toBe("rgb(255, 255, 255)");
  await expect.poll(() => previewBody(page, "backgroundColor")).toBe("rgb(14, 14, 14)");
  await expect.poll(() => background(page, "#preview-pane")).toBe("rgb(14, 14, 14)");
  // a page opened now has them from the start
  const other = await page.context().newPage();
  await openNote(other, docName(info, "settings-ground"));
  await expect.poll(() => background(other, "#editor")).toBe("rgb(255, 255, 255)");
  await other.close();
});

test("a font and a size, for the editor and for the preview", async ({ page }, info) => {
  await openNote(page, docName(info, "settings-font"));
  settings(
    JSON.stringify({
      write: { font: "Georgia, serif", size: 20 },
      read: { font: "'Courier New', monospace", size: 22 },
    }),
  );
  await expect.poll(() => editor(page, "#editor .cm-editor", "fontSize")).toBe("20px");
  await expect.poll(() => editor(page, "#editor .cm-scroller", "fontFamily")).toContain("Georgia");
  await expect.poll(() => previewBody(page, "fontSize")).toBe("22px");
  await expect.poll(() => previewBody(page, "fontFamily")).toContain("Courier New");
  // the font left out: Panda's own again
  settings(JSON.stringify({ write: { size: 20 } }));
  await expect.poll(() => editor(page, "#editor .cm-scroller", "fontFamily")).toContain("monospace");
  await expect.poll(() => previewBody(page, "fontSize")).toBe("17px");
});

test("bad JSON: a notice that says so, and the look stays", async ({ page }, info) => {
  settings(JSON.stringify({ write: { size: 20 } }));
  await openNote(page, docName(info, "settings-bad"));
  await expect.poll(() => editor(page, "#editor .cm-editor", "fontSize")).toBe("20px");
  settings('{"write": {"size": 13,}}');
  await expect(page.locator("#notice")).toContainText("not valid JSON");
  expect(await editor(page, "#editor .cm-editor", "fontSize")).toBe("20px");
  // a value out of range is named
  settings(JSON.stringify({ write: { size: 99 } }));
  await expect(page.locator("#notice")).toContainText('"write.size" is 99');
  expect(await editor(page, "#editor .cm-editor", "fontSize")).toBe("20px");
  // put right: the notice goes
  settings(JSON.stringify({ write: { size: 18 } }));
  await expect.poll(() => editor(page, "#editor .cm-editor", "fontSize")).toBe("18px");
  await expect(page.locator("#notice")).toBeHidden();
});

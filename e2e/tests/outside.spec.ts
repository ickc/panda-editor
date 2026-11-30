// Integrity rule 6 through a page: a change made on disk by another
// program appears in the editor and the preview without a reload; a
// change that conflicts with unsaved typing is announced, and both texts
// exist afterwards; a file removed and made by another program reaches
// the list.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect } from "@playwright/test";

import { docName, editorText, expectOnDisk, expectState, openDoc, preview, test, toStart, library, writeDoc } from "./helpers";

test("a change on disk appears in the editor and the preview", async ({ page }, info) => {
  const name = docName(info, "disk");
  writeDoc(name, "# Heading\n\nThe first text.\n");
  await openDoc(page, name, "# Heading\n\nThe first text.\n");
  await expect(preview(page).locator("p")).toHaveText("The first text.");
  // the cursor at the start stays there
  await toStart(page);
  writeDoc(name, "# Heading\n\nThe text another program wrote.\n");
  await expect.poll(() => editorText(page)).toBe("# Heading\n\nThe text another program wrote.\n");
  await expect(preview(page).locator("p")).toHaveText("The text another program wrote.");
  await expectState(page, "saved");
  await page.keyboard.type("Typed ");
  await expectOnDisk(name, "Typed # Heading\n\nThe text another program wrote.\n");
});

test("a conflict is announced and both texts exist", async ({ page }, info) => {
  const name = docName(info, "conflict");
  writeDoc(name, "The line\nThe rest\n");
  await openDoc(page, name, "The line\nThe rest\n");
  await toStart(page);
  // typing goes on (a key every 60 ms: the server's save waits for a
  // pause of 300 ms), and meanwhile another program changes the same line
  const typing = page.keyboard.type("Mine: ", { delay: 60 });
  await page.waitForTimeout(150);
  writeDoc(name, "Their line\nThe rest\n");
  await typing;
  const notice = page.locator("#notice");
  await expect(notice).toBeVisible();
  await expect(notice).toContainText(`${name} changed on disk while you were editing it`);
  const copy = /kept whole in (.+\.md)\./.exec((await notice.textContent()) ?? "")?.[1] ?? "";
  expect(copy).toMatch(/\(conflict .+\)\.md$/);
  // ours in the editor and the file; theirs whole in the copy
  await expect.poll(() => editorText(page)).toBe("Mine: The line\nThe rest\n");
  await expectOnDisk(name, "Mine: The line\nThe rest\n");
  expect(fs.readFileSync(path.join(library, copy), "utf8")).toBe("Their line\nThe rest\n");
  // the copy is in the list
  await page.locator("#filter").fill(path.basename(copy, ".md"));
  await expect(page.locator("#matches [role='option']")).toHaveCount(1);
});

test("a file removed by another program stays open and is written again", async ({ page }, info) => {
  const name = docName(info, "removed");
  writeDoc(name, "Kept\n");
  await openDoc(page, name, "Kept\n");
  fs.rmSync(path.join(library, name));
  await expect(page.locator("#file")).toHaveText(`${name} (removed on disk)`);
  await expect(page.locator("#notice")).toContainText("was removed on disk");
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("again");
  await expectOnDisk(name, "Kept\nagain");
  await expect(page.locator("#file")).toHaveText(name);
});

test("a file made by another program reaches the list", async ({ page }, info) => {
  const name = docName(info, "anchor");
  writeDoc(name, "x\n");
  await openDoc(page, name, "x\n");
  const made = `t/${info.project.name}-made by another program.md`;
  writeDoc(made, "new\n");
  await page.locator("#filter").fill(`${info.project.name}-made by another`);
  await expect(page.locator("#matches [role='option']")).toHaveCount(1);
  fs.rmSync(path.join(library, made));
  await expect(page.locator("#matches [role='option']")).toHaveCount(0);
});

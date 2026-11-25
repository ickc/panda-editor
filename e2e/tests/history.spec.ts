// A file's history: its versions listed (time, origin, size), one shown,
// and restored after a confirmation; the restore reaches the editor, the
// preview and the disk, and can itself be undone by restoring the version
// before it.

import { expect } from "@playwright/test";

import { docName, editorText, expectOnDisk, expectState, openDoc, preview, test, toEnd, writeDoc } from "./helpers";

test("versions listed, shown and restored", async ({ page }, info) => {
  const name = docName(info, "history");
  writeDoc(name, "First\n");
  await openDoc(page, name, "First\n");
  await toEnd(page);
  await page.keyboard.type("second");
  await expectOnDisk(name, "First\nsecond");
  await expectState(page, "saved");
  await page.keyboard.type(" third");
  await expectOnDisk(name, "First\nsecond third");
  await expectState(page, "saved");

  await page.getByRole("button", { name: "History", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: `History of ${name}` });
  await expect(dialog).toBeVisible();
  const versions = dialog.getByRole("list", { name: "Versions" }).getByRole("button");
  await expect(versions).toHaveCount(3);
  await expect(versions.nth(0)).toContainText("saved, 18 bytes");
  await expect(versions.nth(2)).toContainText("as first opened, 6 bytes");
  // by keyboard: the first version is focused; down to the oldest
  await expect(versions.nth(0)).toBeFocused();
  await page.keyboard.press("Tab");
  await page.keyboard.press("Tab");
  await expect(versions.nth(2)).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog.locator("pre")).toHaveText("First\n");
  // a confirmation first; refused, nothing happens
  page.once("dialog", (d) => void d.dismiss());
  await dialog.getByRole("button", { name: /^Restore the version of/ }).click();
  await expect(dialog).toBeVisible();
  page.once("dialog", (d) => void d.accept());
  await dialog.getByRole("button", { name: /^Restore the version of/ }).click();
  await expect(dialog).toBeHidden();
  await expect.poll(() => editorText(page)).toBe("First\n");
  await expect(preview(page).locator("p")).toHaveText("First");
  await expectOnDisk(name, "First\n");
  await expect(page.locator("#notice")).toContainText("was restored");

  // the restore is a version too, and the text it replaced is kept
  await page.getByRole("button", { name: "History", exact: true }).click();
  await expect(versions).toHaveCount(4);
  await expect(versions.nth(0)).toContainText("restored, 6 bytes");
  await versions.nth(1).click();
  await expect(dialog.locator("pre")).toHaveText("First\nsecond third");
  page.once("dialog", (d) => void d.accept());
  await dialog.getByRole("button", { name: /^Restore the version of/ }).click();
  await expectOnDisk(name, "First\nsecond third");
  await expect.poll(() => editorText(page)).toBe("First\nsecond third");
  // Escape closes it
  await page.getByRole("button", { name: "History", exact: true }).click();
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
});

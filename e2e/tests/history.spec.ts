// A file's history, a panel of the right side: its versions listed (time,
// origin, size), one shown, and restored after a confirmation; the restore
// reaches the editor, the preview and the disk, and can itself be undone
// by restoring the version before it; the panel follows the note open.

import { expect } from "@playwright/test";

import { docName, editorText, expectOnDisk, expectState, fromMenu, openDoc, preview, test, toEnd, writeDoc } from "./helpers";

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

  // the right sidebar's header: History beside Contents; the preview
  // stays, a pane of its own
  await page.locator("#right-toggle").click();
  await page.locator("#right-head").getByRole("button", { name: "History", exact: true }).click();
  const dialog = page.getByRole("region", { name: `History of ${name}` });
  await expect(dialog).toBeVisible();
  await expect(page.locator("#preview-pane")).toBeVisible();
  const versions = dialog.getByRole("list", { name: "Versions" }).getByRole("button");
  await expect(versions).toHaveCount(3);
  await expect(versions.nth(0)).toContainText("Saved · 18 bytes");
  await expect(versions.nth(2)).toContainText("As first opened · 6 bytes");
  // a click on the switch leaves the focus in the text (focus.ts); asked
  // for from the menu (or a key), the first version is focused; by
  // keyboard down to the oldest (the menu's History chosen while it shows
  // closes the sidebar; from Contents it
  // shows it)
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.locator("#right-head").getByRole("button", { name: "Contents", exact: true }).click();
  await fromMenu(page, "History");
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
  await expect.poll(() => editorText(page)).toBe("First\n");
  await expect(preview(page).locator("p")).toHaveText("First");
  await expectOnDisk(name, "First\n");
  await expect(page.locator("#notice")).toContainText("was restored");

  // the restore is a version too, and the text it replaced is kept: the
  // panel stays, its list again
  await expect(versions).toHaveCount(4);
  await expect(versions.nth(0)).toContainText("Restored · 6 bytes");
  await versions.nth(1).click();
  await expect(dialog.locator("pre")).toHaveText("First\nsecond third");
  page.once("dialog", (d) => void d.accept());
  await dialog.getByRole("button", { name: /^Restore the version of/ }).click();
  await expectOnDisk(name, "First\nsecond third");
  await expect.poll(() => editorText(page)).toBe("First\nsecond third");
  // another note opened: the panel shows its versions
  const other = docName(info, "history-other");
  writeDoc(other, "Other\n");
  await openDoc(page, other, "Other\n");
  await expect(page.getByRole("region", { name: `History of ${other}` })).toBeVisible();
  await expect(page.getByRole("region", { name: `History of ${other}` }).getByRole("list", { name: "Versions" }).getByRole("button")).toHaveCount(1);
  // Contents again
  await page.locator("#right-head").getByRole("button", { name: "Contents", exact: true }).click();
  await expect(page.locator("#contents-pane")).toBeVisible();
  await expect(page.locator("#history-pane")).toBeHidden();
});

// Links kept through a rename (DESIGN, "Links kept through a rename";
// fileops.ts, history.ts): a rename whose links would change asks first,
// with the notes listed; by keyboard the links change, are left, or the
// rename is cancelled; "Removed, renamed…" undoes it; a note typed in
// while the note it links to is renamed loses nothing and ends with the
// new link; on a phone's width the dialog fits and works by tapping.

import { expect, type Page } from "@playwright/test";

import { editorText, expectOnDisk, hrefOf, newContext, readDoc, test, toEnd, writeDoc } from "./helpers";

const item = (page: Page, p: string) => page.locator(`#tree [role="treeitem"][data-path="${p}"]`);
const action = (page: Page, name: string) => page.locator(`#file-actions button[data-action="${name}"]`);
const field = (page: Page) => page.locator("#tree form.edit input");
const dialog = (page: Page) => page.locator("dialog#links");
const PHONE = { width: 390, height: 760 };

async function open(page: Page, name: string, text: string): Promise<void> {
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe(text);
}

async function focusItem(page: Page, p: string): Promise<void> {
  await item(page, p).focus();
  await expect(item(page, p)).toHaveAttribute("tabindex", "0");
}

test("a rename asks, changes the links, and is undone; by keyboard", async ({ page }, info) => {
  const dir = `t/${info.project.name}-links-keys`;
  writeDoc(`${dir}/target.md`, "# Target\n");
  writeDoc(`${dir}/links.md`, "See [t](target.md) and [again](target.md#x).\n");
  writeDoc(`${dir}/sub/deep.md`, "[up](<../target.md>)\n");
  writeDoc(`${dir}/plain.md`, "No link here.\n");
  await open(page, `${dir}/target.md`, "# Target\n");
  await focusItem(page, `${dir}/target.md`);
  await page.keyboard.press("F2");
  await page.keyboard.type("aim");
  await page.keyboard.press("Enter");
  // asked: which notes, how many links; nothing renamed yet
  await expect(dialog(page)).toBeVisible();
  await expect(dialog(page).locator("h2")).toHaveText(`Rename ${dir}/target.md to ${dir}/aim.md`);
  await expect(dialog(page).locator(".summary")).toContainText("3 links in 2 notes would break");
  await expect(dialog(page).locator("li")).toHaveText([`${dir}/links.md: 2 links`, `${dir}/sub/deep.md: 1 link`]);
  expect(readDoc(`${dir}/target.md`).toString()).toBe("# Target\n");
  // the first choice has the focus: Enter changes them
  await expect(dialog(page).getByRole("button", { name: "Rename and change the links" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeHidden();
  await expect(page.locator("#file")).toHaveText(`${dir}/aim.md`);
  await expect(item(page, `${dir}/aim.md`)).toBeFocused();
  await expectOnDisk(`${dir}/links.md`, "See [t](aim.md) and [again](aim.md#x).\n");
  await expectOnDisk(`${dir}/sub/deep.md`, "[up](<../aim.md>)\n");
  expect(readDoc(`${dir}/plain.md`).toString()).toBe("No link here.\n");
  await expect(page.locator("#notice p")).toContainText("3 links in 2 notes changed to follow it");
  // undone from the list of what was removed and renamed
  await action(page, "removed").click();
  const h = page.locator("#history");
  await expect(h.locator("h2")).toHaveText("Removed and renamed");
  page.once("dialog", (d) => void d.accept());
  await h.getByRole("button", { name: new RegExp(`^${dir}/target\\.md renamed to ${dir}/aim\\.md`) }).click();
  await expect(h).toBeHidden();
  await expect(page.locator("#file")).toHaveText(`${dir}/target.md`);
  await expectOnDisk(`${dir}/links.md`, "See [t](target.md) and [again](target.md#x).\n");
  await expectOnDisk(`${dir}/sub/deep.md`, "[up](<../target.md>)\n");
  await expect(page.locator("#notice p")).toContainText(`${dir}/aim.md is ${dir}/target.md again`);
});

test("a rename's links left, or the rename cancelled; by keyboard", async ({ page }, info) => {
  const dir = `t/${info.project.name}-links-choices`;
  writeDoc(`${dir}/target.md`, "# Target\n");
  writeDoc(`${dir}/links.md`, "See [t](target.md).\n");
  await open(page, `${dir}/links.md`, "See [t](target.md).\n");
  // Escape: nothing renamed, nothing changed, the item has the focus
  await focusItem(page, `${dir}/target.md`);
  await page.keyboard.press("F2");
  await page.keyboard.type("other");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog(page)).toBeHidden();
  await expect(item(page, `${dir}/target.md`)).toBeFocused();
  expect(readDoc(`${dir}/target.md`).toString()).toBe("# Target\n");
  // Rename only: renamed, the link left as it was
  await page.keyboard.press("F2");
  await page.keyboard.type("other");
  await page.keyboard.press("Enter");
  await expect(dialog(page)).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(dialog(page).getByRole("button", { name: "Rename only" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(item(page, `${dir}/other.md`)).toBeFocused();
  expect(readDoc(`${dir}/other.md`).toString()).toBe("# Target\n");
  await expect.poll(() => editorText(page)).toBe("See [t](target.md).\n");
  expect(readDoc(`${dir}/links.md`).toString()).toBe("See [t](target.md).\n");
});

test("typing in a note while the note it links to is renamed loses nothing", async ({ browser }, info) => {
  const dir = `t/${info.project.name}-links-race`;
  writeDoc(`${dir}/target.md`, "# Target\n");
  writeDoc(`${dir}/typed.md`, "Go to [t](target.md).\n");
  const [ca, cb] = await Promise.all([newContext(browser), newContext(browser)]);
  const [a, b] = await Promise.all([ca.newPage(), cb.newPage()]);
  await open(a, `${dir}/typed.md`, "Go to [t](target.md).\n");
  await open(b, `${dir}/target.md`, "# Target\n");
  await toEnd(a);
  const words: string[] = [];
  const typing = (async () => {
    for (let i = 0; i < 30; i++) {
      const w = `w${i}é `;
      words.push(w);
      await a.keyboard.type(w);
    }
  })();
  // meanwhile, the other page renames the note it links to, into a folder
  await a.waitForTimeout(150);
  await focusItem(b, `${dir}/target.md`);
  await action(b, "move").click();
  await field(b).fill(`${dir}/moved/aim`);
  await field(b).press("Enter");
  await expect(dialog(b)).toBeVisible();
  await expect(dialog(b).locator("li")).toHaveText([`${dir}/typed.md: 1 link`]);
  await b.keyboard.press("Enter");
  await expect(b.locator("#file")).toHaveText(`${dir}/moved/aim.md`);
  await typing;
  const want = "Go to [t](moved/aim.md).\n" + words.join("");
  await expect.poll(() => editorText(a)).toBe(want);
  await expect(a.locator("#status")).toHaveAttribute("data-state", "saved");
  await expectOnDisk(`${dir}/typed.md`, want);
  await Promise.all([ca.close(), cb.close()]);
});

test("on a phone's screen: the rename's dialog fits and works by tapping", async ({ page }, info) => {
  await page.setViewportSize(PHONE);
  const dir = `t/${info.project.name}-links-phone`;
  writeDoc(`${dir}/target.md`, "# Target\n");
  writeDoc(`${dir}/links.md`, "See [t](target.md).\n");
  await open(page, `${dir}/target.md`, "# Target\n");
  const menu = page.locator("#files-toggle");
  await menu.click();
  await expect.poll(async () => (await page.locator("#sidebar").boundingBox())?.x).toBe(0);
  await action(page, "rename").click();
  await field(page).fill("aim");
  await field(page).press("Enter");
  await expect(dialog(page)).toBeVisible();
  for (const b of await dialog(page).locator("button").all()) await expect(b).toBeInViewport();
  const box = await dialog(page).boundingBox();
  expect(box !== null && box.x >= 0 && box.x + box.width <= PHONE.width).toBe(true);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
  await dialog(page).getByRole("button", { name: "Rename and change the links" }).click();
  await expect(item(page, `${dir}/aim.md`)).toBeAttached();
  await expectOnDisk(`${dir}/links.md`, "See [t](aim.md).\n");
});

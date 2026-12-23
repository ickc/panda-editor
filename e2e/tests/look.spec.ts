// The look (DESIGN, "The look: ink and paper"; look.ts, layout.ts): which
// ground each side is on under the default setting ("auto"), the menu's
// drawer on a narrow screen, the note's name that opens quick open, the
// switch between writing and reading, no sideways scrolling at 320 px, and
// the browser's theme colour following the bar. In the three engines.

import { expect, type Page } from "@playwright/test";

import { docName, editorText, hrefOf, preview, test, writeDoc } from "./helpers";

const INK = "rgb(28, 28, 28)";
const INK_RAISED = "rgb(39, 39, 39)";
const PAPER = "rgb(255, 255, 255)";

const background = (page: Page, selector: string) =>
  page.evaluate((s) => getComputedStyle(document.querySelector(s)!).backgroundColor, selector);
const previewBackground = (page: Page) =>
  preview(page)
    .locator("body")
    .evaluate((b) => getComputedStyle(b).backgroundColor);
const themeColor = (page: Page) =>
  page.evaluate(() => document.querySelector<HTMLMetaElement>('meta[name="theme-color"]')!.content);
const noSideways = (page: Page) =>
  page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1);

async function openNote(page: Page, name: string): Promise<void> {
  writeDoc(name, "# Ink and paper\n\nWrite on ink, read on paper.\n");
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("# Ink and paper\n\nWrite on ink, read on paper.\n");
  await expect(preview(page).locator("h1")).toHaveText("Ink and paper");
}

test("side by side: writing on ink, reading on paper, whatever the system", async ({ page }, info) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  await openNote(page, docName(info, "look-wide"));
  // (the right sidebar open: on the writing side's ground, as the files)
  await page.locator("#right-toggle").click();
  for (const colorScheme of ["light", "dark"] as const) {
    await page.emulateMedia({ colorScheme });
    await expect.poll(() => background(page, "#editor")).toBe(INK);
    await expect.poll(() => background(page, "#bar")).toBe(INK);
    await expect.poll(() => background(page, "#sidebar")).toBe(INK_RAISED);
    await expect.poll(() => background(page, "#preview-pane")).toBe(PAPER);
    await expect.poll(() => background(page, "#right-sidebar")).toBe(INK_RAISED);
    await expect.poll(() => previewBackground(page)).toBe(PAPER);
    await expect.poll(() => themeColor(page)).toBe(INK);
    // the mark drawn white on ink
    expect(await page.locator("#mark img").evaluate((i) => getComputedStyle(i).filter)).toContain("invert");
  }
  // the dialogs are on the writing side's ground
  await page.locator("#file").click();
  await expect(page.locator("#quick-open")).toBeVisible();
  expect(await background(page, "#quick-open")).toBe(INK);
  await page.keyboard.press("Escape");
});

test("one pane at a time: both sides follow the system, and follow its changes", async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 760 });
  await page.emulateMedia({ colorScheme: "dark" });
  await openNote(page, docName(info, "look-narrow"));
  await expect.poll(() => background(page, "#editor")).toBe(INK);
  await expect.poll(() => themeColor(page)).toBe(INK);
  await page.getByRole("group", { name: "Write or read" }).getByRole("button", { name: "Read" }).click();
  await expect.poll(() => previewBackground(page)).toBe(INK);
  await expect.poll(() => background(page, "#bar")).toBe(INK);
  // the system turns light: no reload
  await page.emulateMedia({ colorScheme: "light" });
  await expect.poll(() => previewBackground(page)).toBe(PAPER);
  await expect.poll(() => background(page, "#bar")).toBe(PAPER);
  await expect.poll(() => themeColor(page)).toBe(PAPER);
  // the mark as it is on paper
  expect(await page.locator("#mark img").evaluate((i) => getComputedStyle(i).filter)).toBe("none");
  await page.getByRole("group", { name: "Write or read" }).getByRole("button", { name: "Write" }).click();
  await expect.poll(() => background(page, "#editor")).toBe(PAPER);
  // a wider window: side by side, so writing on ink again
  await page.setViewportSize({ width: 1100, height: 760 });
  await expect.poll(() => background(page, "#editor")).toBe(INK);
  await expect.poll(() => previewBackground(page)).toBe(PAPER);
  await expect.poll(() => themeColor(page)).toBe(INK);
});

test("the files' drawer: the Files button opens it, and Escape, the scrim or a file closes it", async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 760 });
  const other = docName(info, "look-drawer-other");
  writeDoc(other, "# The other note\n");
  await openNote(page, docName(info, "look-drawer"));
  const mark = page.getByRole("button", { name: "Files", exact: true });
  const menu = page.locator("#sidebar");
  await expect(mark).toHaveAttribute("aria-expanded", "false");
  await expect(menu).toBeHidden();
  const inert = () =>
    page.evaluate(() => ["work", "bar"].map((id) => (document.getElementById(id) as HTMLElement).inert));
  // opened: the focus in it (not in the filter, which would raise a
  // phone's keyboard), the rest of the page out of reach
  await mark.click();
  await expect(menu).toBeVisible();
  await expect(mark).toHaveAttribute("aria-expanded", "true");
  await expect.poll(() => page.evaluate(() => document.activeElement?.id)).toBe("sidebar");
  expect(await inert()).toEqual([true, true]);
  expect(await noSideways(page)).toBe(true);
  // Escape closes it, the focus back on the mark
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  await expect(mark).toBeFocused();
  expect(await inert()).toEqual([false, false]);
  // so does the scrim
  await mark.click();
  await expect(menu).toBeVisible();
  await page.mouse.click(380, 400);
  await expect(menu).toBeHidden();
  // (open, it covers the bar and the mark: the page under it is out of
  // reach)
  await mark.click();
  await expect(menu).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() => {
        const r = document.getElementById("mark")!.getBoundingClientRect();
        return document.elementFromPoint(r.x + r.width / 2, r.y + r.height / 2)?.closest("#sidebar") != null;
      }),
    )
    .toBe(true);
  await page.keyboard.press("Escape");
  await expect(menu).toBeHidden();
  // a file chosen in it: it closes, and the file opens
  await mark.click();
  await page.getByRole("combobox", { name: "Filter files by path" }).fill(`${info.project.name}-look-drawer-other`);
  await page.locator("#matches [role=option]").first().click();
  await expect.poll(() => editorText(page)).toBe("# The other note\n");
  await expect(menu).toBeHidden();
  await expect(mark).toBeFocused();
});

test("the note's name opens quick open", async ({ page }, info) => {
  const name = docName(info, "look-name");
  await openNote(page, name);
  for (const size of [
    { width: 1280, height: 800 },
    { width: 390, height: 760 },
  ]) {
    await page.setViewportSize(size);
    const button = page.locator("#file");
    await expect(button).toHaveText(name);
    // (named by the words it shows, and described by what it does)
    await expect(button).toHaveAccessibleName(new RegExp(`${name.split("/").at(-1)!.replace(/\.md$/, "")}`));
    await expect(button).toHaveAccessibleDescription(/^Open a file by name/);
    await button.click();
    await expect(page.getByRole("dialog", { name: "Open a file" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: "Open a file" })).toBeHidden();
  }
});

test("at 320 px wide nothing scrolls sideways, the menu closed or open", async ({ page }, info) => {
  await page.setViewportSize({ width: 320, height: 640 });
  await openNote(page, docName(info, "look-320-with-a-rather-long-name-indeed"));
  expect(await noSideways(page)).toBe(true);
  const box = await page.getByRole("group", { name: "Write or read" }).boundingBox();
  expect(box!.x + box!.width).toBeLessThanOrEqual(320);
  await page.locator("#files-toggle").click();
  await expect(page.locator("#sidebar")).toBeVisible();
  // (once it has slid in)
  await expect.poll(async () => (await page.locator("#sidebar").boundingBox())!.x).toBe(0);
  expect(await noSideways(page)).toBe(true);
  const menu = await page.locator("#sidebar").boundingBox();
  expect(menu!.x + menu!.width).toBeLessThanOrEqual(320);
});

// Small screens (layout.ts, style.css): under 720 px one pane at a time,
// with a switch between the files, the editor and the preview; text fields
// at 16 px (Safari zooms into smaller ones); targets a finger can hit; the
// page's height follows the visible area (`visualViewport`) so that the
// line being typed stays in view. Run in the three engines at a phone's
// width, and with Playwright's iPhone and iPad (WebKit). A real on-screen
// keyboard cannot be tested here: a smaller viewport stands in for it.

import { expect, type Page, test } from "@playwright/test";

import { editorText, hrefOf, writeDoc } from "./helpers";

const PHONE = { width: 390, height: 760 };

/** The desktop engines are made a phone's width; the devices keep their
 * own. */
async function phone(page: Page, project: string): Promise<void> {
  if (project !== "iphone" && project !== "ipad") await page.setViewportSize(PHONE);
}

async function visiblePanes(page: Page): Promise<string[]> {
  const out: string[] = [];
  for (const [id, name] of [
    ["#sidebar", "files"],
    ["#editor", "editor"],
    ["#preview-pane", "preview"],
  ] as const) {
    if (await page.locator(id).isVisible()) out.push(name);
  }
  return out;
}

const noSideways = (page: Page) =>
  page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1);

test("one pane at a time, and a clear switch", async ({ page }, info) => {
  test.skip(info.project.name === "ipad", "an iPad is wide: the next test");
  await phone(page, info.project.name);
  const dir = `t/${info.project.name}-small`;
  writeDoc(`${dir}/note.md`, "# A note\n\nOn a phone.\n");
  await page.goto("/");
  // nothing open: the files
  await expect.poll(() => visiblePanes(page)).toEqual(["files"]);
  const panes = page.getByRole("navigation", { name: "Panes" });
  await expect(panes).toBeVisible();
  await expect(panes.getByRole("button", { name: "Files" })).toHaveAttribute("aria-pressed", "true");
  expect(await noSideways(page)).toBe(true);
  // a file chosen: the editor
  await page.getByRole("combobox", { name: "Filter files by path" }).fill(`${info.project.name}-small note`);
  await page.locator("#matches [role=option]").first().click();
  await expect.poll(() => editorText(page)).toBe("# A note\n\nOn a phone.\n");
  await expect.poll(() => visiblePanes(page)).toEqual(["editor"]);
  await expect(panes.getByRole("button", { name: "Editor" })).toHaveAttribute("aria-pressed", "true");
  // the preview, and back
  await panes.getByRole("button", { name: "Preview" }).click();
  await expect.poll(() => visiblePanes(page)).toEqual(["preview"]);
  await expect(page.frameLocator("#preview").locator("h1")).toHaveText("A note");
  await panes.getByRole("button", { name: "Editor" }).click();
  await expect.poll(() => visiblePanes(page)).toEqual(["editor"]);
  expect(await noSideways(page)).toBe(true);

  // Safari does not zoom: text fields at 16 px or more
  const sizes = await page.evaluate(() =>
    ["#filter", "#quick-input", ".cm-content"].map((s) => parseFloat(getComputedStyle(document.querySelector(s)!).fontSize)),
  );
  for (const s of sizes) expect(s).toBeGreaterThanOrEqual(16);
  // a finger's targets: the switch everywhere, everything on a touch screen
  for (const b of await panes.getByRole("button").all()) {
    expect((await b.boundingBox())!.height).toBeGreaterThanOrEqual(44);
  }
  if (info.project.name === "iphone") {
    await panes.getByRole("button", { name: "Files" }).click();
    await page.locator("#filter").fill(""); // the tree again
    for (const target of [page.locator("#tree .row").first(), page.locator("#find"), page.locator("#filter")]) {
      expect((await target.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    }
  }
});

test("a smaller visible area (the keyboard) keeps the cursor in view", async ({ page }, info) => {
  await phone(page, info.project.name);
  const name = `t/${info.project.name}-keyboard.md`;
  const text = Array.from({ length: 80 }, (_, i) => `Line ${i}`).join("\n");
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toContain("Line 0");
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" typed");
  const size = page.viewportSize()!;
  // the on-screen keyboard takes the lower part of the screen
  await page.setViewportSize({ width: size.width, height: Math.round(size.height * 0.5) });
  await expect
    .poll(() => page.evaluate(() => getComputedStyle(document.documentElement).getPropertyValue("--app-height")))
    .toBe(`${Math.round(size.height * 0.5)}px`);
  await expect
    .poll(() =>
      page.evaluate(() => {
        const cursor = document.querySelector(".cm-cursor-primary, .cm-cursor");
        const line = Array.from(document.querySelectorAll(".cm-line")).find((l) => l.textContent?.endsWith("typed"));
        const r = (line ?? cursor)?.getBoundingClientRect();
        return r !== undefined && r.top >= 0 && r.bottom <= (window.visualViewport?.height ?? window.innerHeight);
      }),
    )
    .toBe(true);
  expect(await noSideways(page)).toBe(true);
});

test("a tablet: the editor and the preview side by side, the files on demand", async ({ page }, info) => {
  test.skip(info.project.name !== "ipad", "the iPad's own layout");
  const name = `t/${info.project.name}-tablet.md`;
  writeDoc(name, "# Tablet\n");
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("# Tablet\n");
  await expect(page.getByRole("navigation", { name: "Panes" })).toBeHidden();
  // narrower than three panes need: the files start hidden
  await expect.poll(() => visiblePanes(page)).toEqual(["editor", "preview"]);
  const toggle = page.locator("#files-toggle");
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await toggle.click();
  await expect.poll(() => visiblePanes(page)).toEqual(["files", "editor", "preview"]);
  await expect(toggle).toHaveAttribute("aria-expanded", "true");
  // remembered (a convenience)
  await page.reload();
  await expect.poll(() => visiblePanes(page)).toEqual(["files", "editor", "preview"]);
  // touch targets
  expect((await page.locator("#tree .row").first().boundingBox())!.height).toBeGreaterThanOrEqual(44);
  expect(await noSideways(page)).toBe(true);
});

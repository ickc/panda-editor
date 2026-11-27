// Small screens (layout.ts, style.css): under 720 px one bar, one pane at
// a time with a switch between writing and the right side's panel, and the
// files a drawer that the Files button opens; text fields at 16 px (Safari zooms into smaller
// ones); targets a finger can hit; the page's height follows the visible
// area (`visualViewport`) so that the line being typed stays in view. Run
// in the three engines at a phone's width, and with Playwright's iPhone and
// iPad (WebKit). A real on-screen keyboard cannot be tested here: a smaller
// viewport stands in for it.

import { expect, type Page } from "@playwright/test";

import { editorText, expectOnDisk, fromMenu, heightOf, hrefOf, menuItem, test, writeDoc } from "./helpers";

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

test("one pane at a time, the menu a drawer, and a clear switch", async ({ page }, info) => {
  test.skip(info.project.name === "ipad", "an iPad is wide: the next test");
  await phone(page, info.project.name);
  const dir = `t/${info.project.name}-small`;
  writeDoc(`${dir}/note.md`, "# A note\n\nOn a phone.\n");
  await page.goto("/");
  // nothing open: the menu, open
  await expect.poll(() => visiblePanes(page)).toEqual(["files", "editor"]);
  await expect(page.locator("#files-toggle")).toHaveAttribute("aria-expanded", "true");
  const panes = page.getByRole("group", { name: "Write or read" });
  await expect(panes).toBeVisible();
  expect(await noSideways(page)).toBe(true);
  // a file chosen: the drawer closes, the editor shows it
  await page.getByRole("combobox", { name: "Filter files by path" }).fill(`${info.project.name}-small note`);
  await page.locator("#matches [role=option]").first().click();
  await expect.poll(() => editorText(page)).toBe("# A note\n\nOn a phone.\n");
  await expect.poll(() => visiblePanes(page)).toEqual(["editor"]);
  await expect(page.locator("#files-toggle")).toHaveAttribute("aria-expanded", "false");
  await expect(panes.getByRole("button", { name: "Write" })).toHaveAttribute("aria-pressed", "true");
  // the note's name in the bar, without its folders
  await expect(page.locator("#file .name")).toHaveText("note");
  await expect(page.locator("#file .dir")).toBeHidden();
  // reading, and back
  await panes.getByRole("button", { name: "Read" }).click();
  await expect.poll(() => visiblePanes(page)).toEqual(["preview"]);
  await expect(panes.getByRole("button", { name: "Read" })).toHaveAttribute("aria-pressed", "true");
  await expect(page.frameLocator("#preview").locator("h1")).toHaveText("A note");
  await panes.getByRole("button", { name: "Write" }).click();
  await expect.poll(() => visiblePanes(page)).toEqual(["editor"]);
  expect(await noSideways(page)).toBe(true);

  // Safari does not zoom: text fields at 16 px or more
  const sizes = await page.evaluate(() =>
    ["#filter", "#quick-input", ".cm-content"].map((s) => parseFloat(getComputedStyle(document.querySelector(s)!).fontSize)),
  );
  for (const s of sizes) expect(s).toBeGreaterThanOrEqual(16);
  // a finger's targets: the bar's everywhere, the menu's on a touch screen
  for (const b of [...(await panes.getByRole("button").all()), page.locator("#files-toggle"), page.locator("#file")]) {
    expect(await heightOf(b)).toBeGreaterThanOrEqual(44);
  }
  if (info.project.name === "iphone") {
    await page.locator("#files-toggle").click();
    await expect.poll(async () => (await page.locator("#sidebar").boundingBox())?.x).toBe(0);
    await page.locator("#filter").fill(""); // the tree again
    for (const target of [page.locator("#tree .row").first(), page.locator("#filter"), page.locator("#file-more")]) {
      expect(await heightOf(target)).toBeGreaterThanOrEqual(44);
    }
    // Panda's menu's items too (the drawer closed first: it covers the mark)
    await page.keyboard.press("Escape");
    await expect(page.locator("#sidebar")).toBeHidden();
    await page.locator("#mark").click();
    for (const target of [menuItem(page, "Hide markup"), menuItem(page, "History")]) {
      expect(await heightOf(target)).toBeGreaterThanOrEqual(44);
    }
    await page.keyboard.press("Escape");
  }
});

test("the right side on a phone: Read shows its panel, closed is Write", async ({ page }, info) => {
  test.skip(info.project.name === "ipad", "an iPad is wide");
  await phone(page, info.project.name);
  const name = `t/${info.project.name}-small-right.md`;
  writeDoc(name, "# Right\n");
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("# Right\n");
  const panes = page.getByRole("group", { name: "Write or read" });
  // the history from Panda's menu: the second pane, named after it
  await fromMenu(page, "History");
  await expect(panes.getByRole("button", { name: "History" })).toBeVisible();
  await panes.getByRole("button", { name: "History" }).click();
  await expect(page.locator("#history-pane")).toBeVisible();
  await expect(page.locator("#editor")).toBeHidden();
  // the side closed: the editor shows; Read opens it again, with its panel
  await fromMenu(page, "Right side closed");
  await expect(page.locator("#editor")).toBeVisible();
  await expect(page.locator("#history-pane")).toBeHidden();
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  await panes.getByRole("button", { name: "History" }).click();
  await expect(page.locator("#history-pane")).toBeVisible();
  await expect(page.locator("body")).toHaveAttribute("data-right", "history");
  // back to the preview, the button "Read" again
  await fromMenu(page, "Preview");
  await expect(page.locator("#preview-pane")).toBeVisible();
  await expect(panes.getByRole("button", { name: "Read" })).toHaveAttribute("aria-pressed", "true");
  expect(await noSideways(page)).toBe(true);
});

test("a long press on a note in the tree opens its menu", async ({ page, hasTouch }, info) => {
  test.skip(!hasTouch, "a finger: the phone and the tablet");
  const name = `t/${info.project.name}-small-press.md`;
  writeDoc(name, "# Press\n");
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("# Press\n");
  if (!(await page.locator("#tree").isVisible())) await page.locator("#files-toggle").click();
  // (once the drawer has slid in, and the tree is drawn: it is drawn
  // again when another test makes a note)
  await expect.poll(async () => (await page.locator("#sidebar").boundingBox())?.x).toBe(0);
  const row = page.locator(`#tree [data-path="${name}"] > .row`);
  let box: { x: number; y: number; width: number; height: number } | null = null;
  await expect.poll(async () => (box = await row.boundingBox()) !== null).toBe(true);
  const at = { x: box!.x + 20, y: box!.y + box!.height / 2 };
  await row.dispatchEvent("pointerdown", { pointerType: "touch", clientX: at.x, clientY: at.y, isPrimary: true });
  const menu = page.getByRole("menu", { name: `Notes and folders: ${name}` });
  await expect(menu).toBeVisible();
  await row.dispatchEvent("pointerup", { pointerType: "touch", clientX: at.x, clientY: at.y, isPrimary: true });
  await expect(menu).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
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
  await expect(page.getByRole("group", { name: "Write or read" })).toBeHidden();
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
  for (const target of [page.locator("#tree .row").first(), toggle, page.locator("#file"), page.locator("#mark"), page.locator("#right-toggle")]) {
    expect(await heightOf(target)).toBeGreaterThanOrEqual(44);
  }
  expect(await noSideways(page)).toBe(true);
});

test("a task's box is ticked by a tap, which does not raise the keyboard", async ({ page, hasTouch }, info) => {
  test.skip(!hasTouch, "a finger's tap: the phone and the tablet");
  // (as a new browser: markup hidden, so the box is drawn; drawn.spec.ts)
  await page.addInitScript(() => {
    try {
      localStorage.setItem("panda:markup", "hidden");
    } catch {
      // no storage: a new browser hides markup anyway
    }
  });
  const name = `t/${info.project.name}-small/tasks.md`;
  writeDoc(name, "- [ ] to do\n- [x] done\n");
  await page.goto(hrefOf(name));
  const boxes = page.locator(".cm-content .pd-task");
  await expect(boxes).toHaveCount(2);
  await boxes.first().tap();
  await expect(boxes.first()).toHaveAttribute("aria-checked", "true");
  await expectOnDisk(name, "- [x] to do\n- [x] done\n");
  // ticking is not writing: the editor did not take the focus
  expect(await page.evaluate(() => document.activeElement?.closest(".cm-editor") ?? null)).toBeNull();
  await boxes.nth(1).tap();
  await expect(boxes.nth(1)).toHaveAttribute("aria-checked", "false");
  await expectOnDisk(name, "- [x] to do\n- [ ] done\n");
  await expect(boxes).toHaveCount(2);
});

test("on a phone, Enter goes on with a list and ends an empty item", async ({ page }, info) => {
  await phone(page, info.project.name);
  const name = `t/${info.project.name}-phone-list.md`;
  writeDoc(name, "- one");
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("- one");
  await page.locator(".cm-content").click();
  await page.keyboard.press("End");
  await page.keyboard.type("\ntwo\n\nplain");
  await expectOnDisk(name, "- one\n- two\nplain");
});

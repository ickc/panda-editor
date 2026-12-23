// Small screens (layout.ts, style.css): under 720 px one bar, one pane at
// a time with a switch between writing and reading, the files a drawer
// from the left that the Files button opens and the right sidebar one from
// the right that Panda's menu opens; text fields at 16 px (Safari zooms into smaller
// ones); targets a finger can hit; the page's height follows the visible
// area (`visualViewport`) so that the line being typed stays in view. Run
// in the three engines at a phone's width, and with Playwright's iPhone and
// iPad (WebKit). A real on-screen keyboard cannot be tested here: a smaller
// viewport stands in for it.

import { writeFileSync } from "node:fs";

import { expect, type Page } from "@playwright/test";

import { editorCursor, editorDoc, editorText, expectOnDisk, fromMenu, heightOf, hrefOf, menuItem, test, writeDoc } from "./helpers";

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
  // nothing open: the menu, open, over the start screen
  await expect.poll(() => visiblePanes(page)).toEqual(["files"]);
  await expect(page.locator("#start")).toBeVisible();
  await expect(page.locator("#files-toggle")).toHaveAttribute("aria-expanded", "true");
  const panes = page.getByRole("group", { name: "Write or read" });
  await expect(panes).toBeHidden();
  expect(await noSideways(page)).toBe(true);
  // a file chosen: the drawer closes, the editor shows it
  await page.getByRole("combobox", { name: "Filter files by path" }).fill(`${info.project.name}-small note`);
  await page.locator("#matches [role=option]").first().click();
  await expect.poll(() => editorText(page)).toBe("# A note\n\nOn a phone.\n");
  await expect.poll(() => visiblePanes(page)).toEqual(["editor"]);
  await expect(page.locator("#files-toggle")).toHaveAttribute("aria-expanded", "false");
  await expect(panes).toBeVisible();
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

test("the right sidebar on a phone: a drawer from the right; a heading chosen shows it where one is", async ({ page }, info) => {
  test.skip(info.project.name === "ipad", "an iPad is wide");
  await phone(page, info.project.name);
  const name = `t/${info.project.name}-small-right.md`;
  const filler = Array.from({ length: 60 }, (_, i) => `Line ${i}.`).join("\n\n");
  const text = `# Top\n\n${filler}\n\n## Far down\n\nThe end.\n`;
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect.poll(() => editorDoc(page)).toBe(text);
  const panes = page.getByRole("group", { name: "Write or read" });
  // Write / Read is the editor and the preview, as before
  await expect(panes.getByRole("button")).toHaveCount(2);
  await expect(panes.getByRole("button").nth(0)).toHaveAccessibleName("Write");
  await expect(panes.getByRole("button").nth(1)).toHaveAccessibleName("Read");
  // Contents from Panda's menu: a drawer from the right, over a scrim
  await fromMenu(page, "Contents");
  const aside = page.locator("#right-sidebar");
  await expect(page.locator("#contents-pane")).toBeVisible();
  await expect.poll(async () => {
    const b = await aside.boundingBox();
    return b === null ? -1 : Math.round(b.x + b.width);
  }).toBe(page.viewportSize()!.width);
  await expect(page.locator("#scrim")).toBeVisible();
  // the rest of the page out of reach meanwhile
  expect(await page.locator("#bar").evaluate((b) => (b as HTMLElement).inert)).toBe(true);
  // a heading chosen: the drawer closes, the editor at that heading
  await page.locator("#contents-pane [role=treeitem]", { hasText: "Far down" }).click();
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  await expect(page.locator("#scrim")).toBeHidden();
  await expect.poll(async () => (await editorCursor(page)).line).toBe("## Far down");
  expect((await editorCursor(page)).inView).toBe(true);
  // reading: a heading chosen shows it in the preview
  await panes.getByRole("button", { name: "Read" }).click();
  await expect(page.locator("#preview-pane")).toBeVisible();
  await fromMenu(page, "Contents");
  await page.locator("#contents-pane [role=treeitem]", { hasText: "Top" }).click();
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  await expect(page.locator("#preview-pane")).toBeVisible();
  const inFrame = (words: string) =>
    page
      .frameLocator("#preview")
      .locator("h1, h2", { hasText: words })
      .evaluate((h) => {
        const r = h.getBoundingClientRect();
        return r.top >= -1 && r.bottom <= h.ownerDocument.defaultView!.innerHeight + 1;
      });
  await expect.poll(() => inFrame("Top")).toBe(true);
  await fromMenu(page, "Contents");
  await page.locator("#contents-pane [role=treeitem]", { hasText: "Far down" }).click();
  await expect.poll(() => inFrame("Far down")).toBe(true);
  // History, a drawer too; the scrim closes it, nothing remembered of it
  await fromMenu(page, "History");
  await expect(page.locator("#history-pane")).toBeVisible();
  await page.locator("#scrim").click({ position: { x: 10, y: 300 } });
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  await fromMenu(page, "History");
  await page.keyboard.press("Escape");
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  await page.reload();
  await expect.poll(() => editorDoc(page)).toBe(text);
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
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
  for (const target of [page.locator("#tree .row").first(), toggle, page.locator("#file"), page.locator("#mark"), page.locator("#preview-toggle"), page.locator("#right-toggle")]) {
    expect(await heightOf(target)).toBeGreaterThanOrEqual(44);
  }
  expect(await noSideways(page)).toBe(true);
  // the right sidebar a column here too, narrower than on a desktop's
  // width; the files hidden, the editor and the preview keep room
  await toggle.click();
  await page.locator("#right-toggle").click();
  await expect(page.locator("#contents-pane [role=treeitem]")).toHaveText(["Tablet"]);
  expect((await page.locator("#right-sidebar").boundingBox())!.width).toBeLessThanOrEqual(15 * 16 + 1);
  expect((await page.locator("#editor").boundingBox())!.width).toBeGreaterThan(250);
  expect(await noSideways(page)).toBe(true);
  await page.locator("#right-toggle").click();
  await toggle.click();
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

// Kinds and views (DESIGN, "Kinds and views"): a note shown as text on a
// phone keeps its preview, behind the switch Write / Read.
test("on a phone, a note shown as text: line numbers, and Read still shows its preview", async ({ page }, info) => {
  test.skip(info.project.name === "ipad", "an iPad is wide");
  await phone(page, info.project.name);
  const name = `t/${info.project.name}-phone-text.md`;
  writeDoc(name, "# Phone\n\n- **one**\n");
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("# Phone\n\n- **one**\n");
  await page.keyboard.press("F1");
  await page.locator("#quick-input").fill("view.show_text");
  await page.locator(`#quick-list [role=option][data-path="view.show_text"]`).click();
  await expect(page.locator("#quick-open")).toBeHidden();
  await expect(page.locator("#editor .cm-lineNumbers .cm-gutterElement", { hasText: /^3$/ })).toBeVisible();
  await expect(page.locator(".cm-content [class*='ps-']")).toHaveCount(0);
  expect(await noSideways(page)).toBe(true);
  const panes = page.getByRole("group", { name: "Write or read" });
  await panes.getByRole("button", { name: "Read" }).click();
  await expect(page.frameLocator("#preview").locator("h1")).toHaveText("Phone");
  await panes.getByRole("button", { name: "Write" }).click();
  await expect(page.locator("#editor .cm-gutters")).toBeVisible();
});

// Tabs inside one page (DESIGN, "Tabs inside one page"): a phone has no
// strip (it is for a wide window); the open tabs come first in quick
// open (the bar's name), the tree's menu opens a note in a new tab, and
// the tab commands are in the command list.
test("on a phone: the tree's menu opens a new tab, quick open lists the open tabs first, the commands switch", async ({ page, hasTouch }, info) => {
  test.skip(info.project.name === "ipad", "an iPad is wide");
  await phone(page, info.project.name);
  const dir = `t/${info.project.name}-small-tabs`;
  const [a, b] = [`${dir}/a.md`, `${dir}/b.md`];
  writeDoc(a, "# A\n");
  writeDoc(b, "# B\n");
  await page.goto(hrefOf(a));
  await expect.poll(() => editorText(page)).toBe("# A\n");
  await page.locator("#files-toggle").click();
  await expect.poll(async () => (await page.locator("#sidebar").boundingBox())?.x).toBe(0);
  const row = page.locator(`#tree [data-path="${b}"] > .row`);
  if (hasTouch) {
    let box: { x: number; y: number; width: number; height: number } | null = null;
    await expect.poll(async () => (box = await row.boundingBox()) !== null).toBe(true);
    const at = { x: box!.x + 20, y: box!.y + box!.height / 2 };
    await row.dispatchEvent("pointerdown", { pointerType: "touch", clientX: at.x, clientY: at.y, isPrimary: true });
    await expect(page.getByRole("menu", { name: `Notes and folders: ${b}` })).toBeVisible();
    await row.dispatchEvent("pointerup", { pointerType: "touch", clientX: at.x, clientY: at.y, isPrimary: true });
  } else await row.click({ button: "right" });
  await menuItem(page, "Open in a new tab").click();
  await expect(page.locator("#file")).toHaveText(b);
  await expect(page.locator("#sidebar")).toBeHidden();
  await expect.poll(() => editorText(page)).toBe("# B\n");
  // quick open: the open tabs first, marked; one chosen shows it
  await page.locator("#file").click();
  const options = page.locator("#quick-list [role=option]");
  await expect(options.nth(0)).toHaveAttribute("data-path", a);
  await expect(options.nth(1)).toHaveAttribute("data-path", b);
  // (a, the note shown at the start, is the temporary tab)
  await expect(options.nth(0).locator(".open-mark")).toHaveText("open, temporary");
  await expect(options.nth(1).locator(".open-mark")).toHaveText("open");
  await options.nth(0).click();
  await expect(page.locator("#file")).toHaveText(a);
  await expect.poll(() => editorText(page)).toBe("# A\n");
  // the commands: the next tab, then this one closed
  for (const name of ["tab.next", "tab.close"]) {
    await page.keyboard.press("F1");
    await page.locator("#quick-input").fill(name);
    await page.locator(`#quick-list [role=option][data-path="${name}"]`).click();
    await expect(page.locator("#quick-open")).toBeHidden();
  }
  await expect(page.locator("#file")).toHaveText(a);
  await page.locator("#file").click();
  await expect(page.locator("#quick-list li.open-tab")).toHaveCount(0);
});

test("on a phone: a tap on a file reuses the temporary tab, a note typed in stays open; quick open says which is temporary; the last tab closes", async ({ page }, info) => {
  test.skip(info.project.name === "ipad", "an iPad is wide");
  await phone(page, info.project.name);
  const dir = `t/${info.project.name}-small-temporary`;
  const [a, b, c] = [`${dir}/a.md`, `${dir}/b.md`, `${dir}/c.md`];
  for (const p of [a, b, c]) writeDoc(p, `# ${p.slice(-4, -3).toUpperCase()}\n`);
  await page.goto(hrefOf(a));
  await expect.poll(() => editorText(page)).toBe("# A\n");
  // typed in: a is kept
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" typed");
  await expectOnDisk(a, "# A\n typed");
  const tap = async (p: string) => {
    await page.locator("#files-toggle").click();
    await expect.poll(async () => (await page.locator("#sidebar").boundingBox())?.x).toBe(0);
    await page.locator(`#tree [data-path="${p}"] > .row`).click();
    await expect(page.locator("#file")).toHaveText(p);
    await expect(page.locator("#sidebar")).toBeHidden();
  };
  /** Quick open's open tabs: each one's path and its mark. */
  const open = async () => {
    await page.locator("#file").click();
    await expect(page.locator("#quick-open")).toBeVisible();
    const rows = await page
      .locator("#quick-list li.open-tab")
      .evaluateAll((es) => es.map((e) => `${(e as HTMLElement).dataset["path"]}: ${e.querySelector(".open-mark")?.textContent ?? ""}`));
    await page.keyboard.press("Escape");
    await expect(page.locator("#quick-open")).toBeHidden();
    return rows;
  };
  await tap(b);
  expect(await open()).toEqual([`${a}: open`, `${b}: open, temporary`]);
  // the next tap reuses the temporary tab; the strip never shows
  await tap(c);
  expect(await open()).toEqual([`${a}: open`, `${c}: open, temporary`]);
  await expect(page.locator("#strip")).toBeHidden();
  // closed, one after the other: the window empty
  for (let i = 0; i < 2; i++) {
    await page.keyboard.press("F1");
    await page.locator("#quick-input").fill("tab.close");
    await page.locator('#quick-list [role=option][data-path="tab.close"]').click();
    await expect(page.locator("#quick-open")).toBeHidden();
  }
  await expect(page).toHaveTitle("Panda");
  await expect(page.locator("#file")).toHaveText("");
  await expect(page.locator(".cm-content")).toHaveCount(0);
});

test("no keys beside the commands where the pointer is a finger, until a keyboard is seen; then for good", async ({ page }, info) => {
  await phone(page, info.project.name);
  const name = `t/${info.project.name}-keyhints.md`;
  writeDoc(name, "# Keys\n");
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("# Keys\n");
  // a finger: the phone and the tablet; the engines at a phone's width
  // keep their mouse, and their keys
  const finger = await page.evaluate(() => matchMedia("(pointer: coarse)").matches);
  expect(finger).toBe(info.project.name === "iphone" || info.project.name === "ipad");
  const every = () => menuItem(page, "Every command…");
  const listed = (page: Page) =>
    page.getByRole("dialog", { name: "Run a command" }).locator("[role=option]", { hasText: "Open a file by name" }).locator(".keys");
  const look = async (shown: boolean) => {
    await page.locator("#mark").click();
    await expect(every()).toBeVisible();
    if (shown) {
      await expect(every().locator(".keys")).toHaveText(/^(Shift-Cmd|Ctrl-Shift)-P$/);
      await expect(every()).toHaveAttribute("aria-keyshortcuts", /P$/);
    } else {
      await expect(every().locator(".keys")).toHaveText("");
      await expect(every()).not.toHaveAttribute("aria-keyshortcuts", /./);
    }
    await every().click();
    await expect(listed(page)).toHaveCount(1);
    await expect(listed(page)).toHaveText(shown ? /^(Cmd|Ctrl)-P$/ : "");
    await page.keyboard.press("Escape");
    await expect(page.getByRole("dialog", { name: "Run a command" })).toBeHidden();
  };
  await look(!finger);
  // (nor the settings file's path, which a finger's device cannot go to)
  await page.locator("#mark").click();
  await menuItem(page, "Settings…").click();
  const settings = page.getByRole("menu", { name: "Settings" });
  await expect(settings.getByRole("menuitem", { name: "Larger text" })).toBeVisible();
  await expect(settings.getByRole("menuitem", { name: /settings file/ })).toHaveCount(finger ? 0 : 1);
  await page.keyboard.press("Escape");
  // a key with Cmd or Ctrl (an iPad's keyboard): keys from then on; a
  // screen's keyboard sends none, nor did Escape above
  await page.keyboard.press("Control");
  await look(true);
});

test("a first launch on a phone, no note named: an empty library shows New note, one of a note shows it to pick; no keyboard, nothing typed into", async ({ page }, info) => {
  test.skip(info.project.name !== "iphone", "the phone: an iPad shows the files beside the editor");
  // a library of its own (scripts/e2e), empty until this test writes in it
  const base = process.env.PANDA_FIRST_URL ?? "";
  const library = process.env.PANDA_FIRST_LIBRARY ?? "";
  test.skip(base === "" || library === "", "run by scripts/e2e");
  const drawer = page.locator("#sidebar");
  const typedInto = () => page.evaluate(() => document.activeElement?.matches("input, textarea, [contenteditable=true]") ?? false);
  await page.goto(base);
  // the drawer, open, New note at hand; the focus in the drawer, not in
  // its field (no keyboard); no editor behind it, only "Open a note…"
  await expect(drawer).toBeVisible();
  await expect(page.locator("#files-toggle")).toHaveAttribute("aria-expanded", "true");
  await expect(drawer.getByRole("button", { name: "New note" })).toBeVisible();
  await expect(page.locator("#tree .row")).toHaveCount(0);
  await expect.poll(() => page.evaluate(() => document.activeElement?.id)).toBe("sidebar");
  expect(await typedInto()).toBe(false);
  await expect(page.locator(".cm-content")).toHaveCount(0);
  // put away: nothing open, the bar says so, the focus on the Files button
  await page.keyboard.press("Escape");
  await expect(drawer).toBeHidden();
  await expect(page.locator("#file")).toHaveText("");
  expect(await page.locator("#file").evaluate((e) => getComputedStyle(e, "::before").content)).toBe('"Open a note…"');
  await expect(page.locator("#files-toggle")).toBeFocused();
  // (the start screen names no keys to a finger)
  await expect(page.locator("#start button")).not.toHaveCount(0);
  await expect(page.locator("#start .keys")).toHaveCount(0);
  // one note: the list shows it, to be picked; nothing opens by itself
  writeFileSync(`${library}/one.md`, "# One\n\nThe only note.\n");
  const again = await page.context().newPage();
  await again.goto(base);
  await expect(again.locator("#sidebar")).toBeVisible();
  await expect(again.locator("#tree .row")).toHaveCount(1);
  await expect(again.locator("#tree .row")).toHaveText("one");
  await expect(again.locator(".cm-content")).toHaveCount(0);
  await again.locator("#tree .row").click();
  await expect.poll(() => editorText(again)).toBe("# One\n\nThe only note.\n");
  await expect(again.locator("#sidebar")).toBeHidden();
});

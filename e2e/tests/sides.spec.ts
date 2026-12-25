// The sides by purpose (DESIGN, "The sides by purpose"; layout.ts,
// panels.ts, menu.ts, fileops.ts): the preview hidden and shown again by
// its button, its key and its command, the editor taking the room with a
// measure to read; the right sidebar opened and closed likewise, beside
// the editor and the preview; what a device remembered of the one right
// side of before; Panda's menu (the mark's) with the preview, the right
// sidebar's panels and the view's switches, by pointer and by keyboard; the tree's menu by a
// right click, the keyboard's menu key and "⋯", its focus given back; the
// commands of the files' menu in the command list. In the three engines, on
// a wide screen (small.spec.ts has the phone's).

import { expect, type Page } from "@playwright/test";

import { docName, editorText, fromMenu, hrefOf, menuItem, preview, test, writeDoc } from "./helpers";

const WIDE = { width: 1280, height: 800 };

async function open(page: Page, name: string, text: string): Promise<void> {
  writeDoc(name, text);
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe(text);
}

/** The editor's text's width on the screen. */
const textWidth = (page: Page) => page.locator(".cm-content").evaluate((c) => c.getBoundingClientRect().width);

/** Runs a command from the command list by its name for people. */
async function command(page: Page, title: string): Promise<void> {
  await page.keyboard.press("F1");
  await expect(page.locator("#quick-open")).toBeVisible();
  await page.keyboard.type(title);
  await page.keyboard.press("Enter");
  await expect(page.locator("#quick-open")).toBeHidden();
}

test("the preview hidden and shown: its button, its key, its command; the editor's measure", async ({ page }, info) => {
  const long = "word ".repeat(300).trim();
  await open(page, docName(info, "sides-preview"), `# Wide\n\n${long}\n`);
  const toggle = page.locator("#preview-toggle");
  await expect(toggle).toHaveAccessibleName("Preview");
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("#preview-pane")).toBeVisible();
  // a new device: the right sidebar closed
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  await expect(page.locator("#right-sidebar")).toBeHidden();
  const before = await textWidth(page);
  // hidden by its button: the editor takes the room, with a measure
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await expect(page.locator("#preview-pane")).toBeHidden();
  await expect(page.locator("body")).toHaveAttribute("data-preview", "hidden");
  const ch = await page.locator(".cm-content").evaluate((c) => {
    const probe = document.createElement("span");
    probe.textContent = "0".repeat(10);
    c.append(probe);
    const w = probe.getBoundingClientRect().width / 10;
    probe.remove();
    return w;
  });
  await expect.poll(() => textWidth(page)).toBeGreaterThan(before);
  // (80 characters and the text's margins, at most)
  expect(await textWidth(page)).toBeLessThanOrEqual(80 * ch + 1);
  // in the middle of the room
  const box = (await page.locator(".cm-content").boundingBox())!;
  const room = (await page.locator("#editor").boundingBox())!;
  expect(Math.abs(box.x - room.x - (room.x + room.width - box.x - box.width))).toBeLessThan(24);
  // its key shows it again (Ctrl-Shift-V; Command-Shift-V on a Mac), as
  // it was
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Shift+v");
  await expect(page.locator("#preview-pane")).toBeVisible();
  await expect(preview(page).locator("h1")).toHaveText("Wide");
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  // (the key pasted nothing)
  expect(await editorText(page)).toBe(`# Wide\n\n${long}\n`);
  // its command hides it
  await command(page, "show or hide the preview");
  await expect(page.locator("#preview-pane")).toBeHidden();
  // remembered (by this browser: the tests' server keeps nothing)
  await page.reload();
  await expect.poll(() => editorText(page)).toContain("# Wide");
  await expect(page.locator("body")).toHaveAttribute("data-preview", "hidden");
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await toggle.click();
  await expect(page.locator("#preview-pane")).toBeVisible();
});

test("the right sidebar opened and closed: its button, its key, its command; four regions", async ({ page }, info) => {
  await open(page, docName(info, "sides-right"), "# Right\n\n## Under\n");
  const toggle = page.locator("#right-toggle");
  await expect(toggle).toHaveAccessibleName("Contents");
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  const editorBefore = (await page.locator("#editor").boundingBox())!.width;
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("#right-sidebar")).toBeVisible();
  await expect(page.locator("#contents-pane")).toBeVisible();
  // the preview stays, beside the editor; the sidebar at the right edge,
  // its header as high as the bar
  await expect(page.locator("#preview-pane")).toBeVisible();
  const right = (await page.locator("#right-sidebar").boundingBox())!;
  expect(Math.round(right.x + right.width)).toBe(WIDE.width);
  const bar = (await page.locator("#bar").boundingBox())!;
  const head = (await page.locator("#right-head").boundingBox())!;
  expect(Math.abs(head.height - bar.height)).toBeLessThan(2);
  expect(bar.x + bar.width).toBeLessThanOrEqual(right.x + 1);
  expect((await page.locator("#editor").boundingBox())!.width).toBeLessThan(editorBefore);
  // its key closes it (Ctrl-Alt-B; Option-Command-B on a Mac), and opens
  // it again on the panel it showed
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Alt+b");
  await expect(page.locator("#right-sidebar")).toBeHidden();
  await expect(page.locator("#preview-pane")).toBeVisible();
  await page.keyboard.press("Control+Alt+b");
  await expect(page.locator("#contents-pane")).toBeVisible();
  // the header's switch: History, the button named after it
  await page.locator('#right-head [data-panel="history"]').click();
  await expect(page.locator("#history-pane")).toBeVisible();
  await expect(page.locator("#contents-pane")).toBeHidden();
  await expect(toggle).toHaveAccessibleName("History");
  // its command closes it
  await command(page, "show or close the right sidebar");
  await expect(page.locator("#right-sidebar")).toBeHidden();
  await command(page, "show or close the right sidebar");
  await expect(page.locator("#history-pane")).toBeVisible();
  // remembered across a reload
  await page.reload();
  await expect.poll(() => editorText(page)).toContain("# Right");
  await expect(page.locator("body")).toHaveAttribute("data-right", "history");
  await expect(page.locator("#history-pane")).toBeVisible();
  // the contents' command shows them; again: closed
  await command(page, "this note’s contents");
  await expect(page.locator("#contents-pane")).toBeVisible();
  await command(page, "this note’s contents");
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
});

test("what a device remembered of the one right side maps over", async ({ page }, info) => {
  const name = docName(info, "sides-old");
  await open(page, name, "# Old\n");
  // (this browser's copy: the tests' server keeps nothing)
  for (const [old, preview, right] of [
    ["history", "shown", "history"],
    ["closed", "hidden", "closed"],
    ["preview", "shown", "closed"],
  ] as const) {
    await page.evaluate((old) => {
      localStorage.clear();
      localStorage.setItem("panda:right", old);
    }, old);
    await page.reload();
    await expect.poll(() => editorText(page)).toBe("# Old\n");
    await expect(page.locator("body")).toHaveAttribute("data-preview", preview);
    await expect(page.locator("body")).toHaveAttribute("data-right", right);
  }
});

test("Panda's menu: Right sidebar opens it, and chosen again closes it", async ({ page }, info) => {
  await open(page, docName(info, "sides-closed-twice"), "# Note\n");
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  await fromMenu(page, "Right sidebar");
  await expect(page.locator("body")).toHaveAttribute("data-right", "contents");
  await fromMenu(page, "Right sidebar");
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  // the preview, a switch whose words say what it does (the Mac's View
  // menu's: DESIGN, "Menus that say their state"): hidden, and shown again
  await fromMenu(page, "Hide preview");
  await expect(page.locator("#preview-pane")).toBeHidden();
  await fromMenu(page, "Show preview");
  await expect(page.locator("#preview-pane")).toBeVisible();
});

test("Panda's menu: the preview, the right sidebar's panels and the view's switches, by keyboard", async ({ page }, info) => {
  await open(page, docName(info, "sides-menu"), "# Menu\n\n**strong**\n");
  const mark = page.locator("#mark");
  const menu = page.getByRole("menu", { name: "Panda" });
  await mark.click();
  await expect(menu).toBeVisible();
  await expect(mark).toHaveAttribute("aria-expanded", "true");
  // the focus on its first item, the preview's switch, its words saying
  // what it does (no tick: one or the other); a click on the mark again
  // closes it
  await expect(menuItem(page, "Hide preview")).toBeFocused();
  await expect(menuItem(page, "Hide preview")).toHaveAttribute("role", "menuitem");
  await expect(menuItem(page, "Right sidebar")).toHaveAttribute("aria-checked", "false");
  await expect(menuItem(page, "Hide markup")).toHaveAttribute("role", "menuitemcheckbox");
  await mark.click();
  await expect(menu).toHaveCount(0);
  await expect(mark).toHaveAttribute("aria-expanded", "false");
  // by keyboard: Enter on the mark, down, Escape gives the focus back
  await mark.focus();
  await page.keyboard.press("Enter");
  await expect(menuItem(page, "Hide preview")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(menuItem(page, "Contents")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(menuItem(page, "History")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(mark).toBeFocused();
  // History chosen by Enter: the right sidebar shows it
  await page.keyboard.press("Enter");
  await expect(menuItem(page, "Hide preview")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(menu).toHaveCount(0);
  await expect(page.locator("#history-pane")).toBeVisible();
  await expect(page.locator("#right-toggle")).toHaveAccessibleName("History");
  await expect(page.locator('#right-head [data-panel="history"]')).toHaveAttribute("aria-pressed", "true");
  // Hide markup, a switch of the menu (these tests' browsers show it)
  await expect(page.locator("body")).toHaveAttribute("data-markup", "shown");
  await fromMenu(page, "Hide markup");
  await expect(page.locator("body")).toHaveAttribute("data-markup", "hidden");
  await expect(page.locator(".cm-content")).not.toContainText("**");
  await mark.click();
  await expect(menuItem(page, "Hide markup")).toHaveAttribute("aria-checked", "true");
  // a click elsewhere closes it, changing nothing
  await page.locator("#editor").click({ position: { x: 300, y: 300 } });
  await expect(menu).toHaveCount(0);
  await expect(page.locator("body")).toHaveAttribute("data-markup", "hidden");
  // every command, from the menu
  await fromMenu(page, "Every command");
  await expect(page.locator("#quick-open")).toBeVisible();
  await page.keyboard.press("Escape");
  // History chosen again: closed
  await fromMenu(page, "History");
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
});

test("the tree's menu gives the focus back to its item when the tree was drawn again under it", async ({ page }, info) => {
  const dir = `t/${info.project.name}-sides-redrawn`;
  writeDoc(`${dir}/other.md`, "# Other\n");
  await open(page, `${dir}/note.md`, "# Note\n");
  const item = (p: string) => page.locator(`#tree [role="treeitem"][data-path="${p}"]`);
  const menu = page.getByRole("menu", { name: /^Notes and folders/ });
  await expect(item(`${dir}/other.md`)).toBeVisible();
  await item(`${dir}/other.md`).locator("> .row").click({ button: "right" });
  await expect(menu).toBeVisible();
  // a file made by another program while the menu is open: the tree is
  // drawn again, every item a new element
  writeDoc(`${dir}/made-meanwhile.md`, "# Made meanwhile\n");
  await expect(item(`${dir}/made-meanwhile.md`)).toBeVisible();
  await expect(menu).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(item(`${dir}/other.md`)).toBeFocused();
  // and the menu's commands still act on that item
  await page.keyboard.press("Shift+F10");
  await expect(page.getByRole("menu", { name: `Notes and folders: ${dir}/other.md` })).toBeVisible();
  await page.keyboard.press("Escape");
});

test("the tree's menu: a right click, the menu key, and ⋯", async ({ page }, info) => {
  const dir = `t/${info.project.name}-sides-tree`;
  writeDoc(`${dir}/other.md`, "# Other\n");
  await open(page, `${dir}/note.md`, "# Note\n");
  const item = (p: string) => page.locator(`#tree [role="treeitem"][data-path="${p}"]`);
  const menu = page.getByRole("menu", { name: /^Notes and folders/ });
  // the always-visible strip: New note and ⋯ only
  await expect(page.locator("#file-actions button")).toHaveCount(2);
  // a right click on another note: its menu, named after it
  await item(`${dir}/other.md`).locator("> .row").click({ button: "right" });
  await expect(page.getByRole("menu", { name: `Notes and folders: ${dir}/other.md` })).toBeVisible();
  await expect(menuItem(page, "New note")).toBeFocused();
  // Escape: the focus back on that item, and nothing opened
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);
  await expect(item(`${dir}/other.md`)).toBeFocused();
  await expect(page.locator("#file")).toHaveText(`${dir}/note.md`);
  // the keyboard's menu key (Shift-F10 is the same): Rename, in place
  await page.keyboard.press("Shift+F10");
  await expect(menu).toBeVisible();
  await page.keyboard.press("End");
  await expect(menuItem(page, "Removed, renamed")).toBeFocused();
  await page.keyboard.press("Home");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  // (a file's place on the computer, of which a browser has this one)
  await expect(menuItem(page, "Copy Relative Path")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(menuItem(page, "Rename")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(menu).toHaveCount(0);
  await expect(page.locator("#tree form.edit input")).toBeFocused();
  await expect(page.locator("#tree form.edit input")).toHaveValue("other");
  await page.keyboard.press("Escape");
  // ⋯ opens it for the item the tree's focus is on, never over itself
  await page.locator("#file-more").click();
  await expect(menu).toBeVisible();
  await expect(page.locator("#file-more")).toHaveAttribute("aria-expanded", "true");
  const more = (await page.locator("#file-more").boundingBox())!;
  const at = (await menu.boundingBox())!;
  expect(at.y >= more.y + more.height - 1 || at.y + at.height <= more.y + 1).toBe(true);
  // ⋯ again closes it
  await page.locator("#file-more").click();
  await expect(menu).toHaveCount(0);
  await expect(page.locator("#file-more")).toHaveAttribute("aria-expanded", "false");
});

test("the files' commands, and the view's, in the command list", async ({ page }, info) => {
  const dir = `t/${info.project.name}-sides-commands`;
  await open(page, `${dir}/note.md`, "# Note\n");
  // the files hidden; "rename" from the command list shows them, and
  // renames the note open
  await page.locator("#files-toggle").click();
  await expect(page.locator("#sidebar")).toBeHidden();
  await command(page, "Files: rename the chosen");
  await expect(page.locator("#sidebar")).toBeVisible();
  await expect(page.locator("#tree form.edit input")).toBeFocused();
  await expect(page.locator("#tree form.edit input")).toHaveValue("note");
  await page.keyboard.press("Escape");
  // the files hidden and shown again by its command
  await command(page, "show or hide the files");
  await expect(page.locator("#sidebar")).toBeHidden();
  await command(page, "show or hide the files");
  await expect(page.locator("#sidebar")).toBeVisible();
  // the history's command
  await command(page, "this note’s history");
  await expect(page.locator("#history-pane")).toBeVisible();
  await expect(page.getByRole("region", { name: `History of ${dir}/note.md` })).toBeVisible();
  await command(page, "this note’s history");
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  await expect(page.locator("#preview-pane")).toBeVisible();
});

// Notes and folders made, renamed, moved and removed from the page
// (fileops.ts, tree.ts, finder.ts, main.ts): each by keyboard and by
// pointer, on a wide screen and on a phone's; a second page sees each
// result; typing in a note while another page renames it loses nothing
// and both end on the new path; refusals are shown where the name was
// typed; a removed note can be restored from the history.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page, type WebSocketRoute } from "@playwright/test";

import { editorText, expectOnDisk, fileAction, heightOf, menuItem, hrefOf, newContext, readDoc, test, toEnd, library, writeDoc } from "./helpers";

const item = (page: Page, p: string) => page.locator(`#tree [role="treeitem"][data-path="${p}"]`);
/** An action chosen by pointer: New note, or the tree's menu's. */
const action = fileAction;
/** An action's button: New note under the tree, the others in its menu. */
const button = (page: Page, name: string) =>
  name === "note"
    ? page.locator('#file-actions button[data-action="note"]')
    : menuItem(page, { folder: "New folder", move: "Move…" }[name] ?? name);
const field = (page: Page) => page.locator("#tree form.edit input");
const PHONE = { width: 390, height: 760 };

/** Opens `name` and waits for its text. */
async function open(page: Page, name: string, text: string): Promise<void> {
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe(text);
}

/** Gives the tree's item the focus, as the keyboard leaves it. */
async function focusItem(page: Page, p: string): Promise<void> {
  await item(page, p).focus();
  await expect(item(page, p)).toHaveAttribute("tabindex", "0");
}

const exists = (name: string) => fs.existsSync(path.join(library, name));

test("an empty note opened by its address is for typing: the editor has the focus", async ({ page }, info) => {
  // (the macOS application's new draft opens so: Cmd-N, then type)
  const name = `t/${info.project.name}-empty-first.md`;
  writeDoc(name, "");
  await open(page, name, "");
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.keyboard.type("typed at once");
  await expectOnDisk(name, "typed at once");
});

test("a new note and a new folder, by keyboard alone", async ({ browser }, info) => {
  const dir = `t/${info.project.name}-new-keys`;
  writeDoc(`${dir}/first.md`, "# First\n");
  // (more than fit, so that the tree scrolls: Firefox then makes it a stop
  // of the Tab key, unless told not to)
  for (let i = 0; i < 60; i++) writeDoc(`${dir}/note ${i}.md`, "");
  const [ca, cb] = await Promise.all([newContext(browser), newContext(browser)]);
  const [a, b] = await Promise.all([ca.newPage(), cb.newPage()]);
  await open(a, `${dir}/first.md`, "# First\n");
  // (the other page has a note of that folder open, so that the folder is
  // open in its tree)
  await open(b, `${dir}/first.md`, "# First\n");
  // from the open note's item, Shift-Tab reaches the buttons over the
  // files, "⋯" and then New note; their names say where a new note goes
  await focusItem(a, `${dir}/first.md`);
  await expect(button(a, "note")).toHaveAccessibleName(`New note in ${dir}`);
  await a.keyboard.press("Shift+Tab");
  await expect(a.locator("#file-more")).toBeFocused();
  await a.keyboard.press("Shift+Tab");
  await expect(button(a, "note")).toBeFocused();
  await a.keyboard.press("Enter");
  await expect(field(a)).toBeFocused();
  await expect(field(a)).toHaveAccessibleName(`Name of the new note in ${dir}`);
  await a.keyboard.type("Fresh idea");
  await a.keyboard.press("Enter");
  // the editor is in it, with the focus
  await expect(a).toHaveURL(new RegExp(`${hrefOf(`${dir}/Fresh idea.md`).slice(1)}$`));
  await expect(a.locator("#file")).toHaveText(`${dir}/Fresh idea.md`);
  await expect(a.locator(".cm-content")).toBeFocused();
  await a.keyboard.type("typed at once");
  await expectOnDisk(`${dir}/Fresh idea.md`, "typed at once");
  // the other page sees it
  await expect(item(b, `${dir}/Fresh idea.md`)).toBeAttached();
  // a folder, from the item's menu (Shift-F10): it is shown, empty, and
  // has the focus
  await focusItem(a, `${dir}/first.md`);
  await a.keyboard.press("Shift+F10");
  await expect(a.getByRole("menu", { name: `Notes and folders: ${dir}/first.md` })).toBeVisible();
  await expect(menuItem(a, "New note")).toBeFocused();
  await a.keyboard.press("ArrowDown");
  await expect(button(a, "folder")).toBeFocused();
  await a.keyboard.press("Enter");
  await a.keyboard.type("box");
  await a.keyboard.press("Enter");
  await expect(item(a, `${dir}/box`)).toBeFocused();
  expect(fs.statSync(path.join(library, dir, "box")).isDirectory()).toBe(true);
  await expect(item(b, `${dir}/box`)).toBeAttached();
  // Escape leaves a new name untyped: nothing made
  await a.keyboard.press("Shift+Tab");
  await a.keyboard.press("Shift+Tab");
  await a.keyboard.press("Enter");
  await expect(field(a)).toBeFocused();
  await a.keyboard.type("never");
  await a.keyboard.press("Escape");
  await expect(field(a)).toHaveCount(0);
  await expect(item(a, `${dir}/box`)).toBeFocused();
  expect(exists(`${dir}/box/never.md`)).toBe(false);
  await Promise.all([ca.close(), cb.close()]);
});

test("rename in place (F2) and move (the path), by keyboard; another page follows", async ({ browser }, info) => {
  const dir = `t/${info.project.name}-rename-keys`;
  writeDoc(`${dir}/old name.md`, "# Old\n");
  writeDoc(`${dir}/folder/inside.md`, "# Inside\n");
  const [ca, cb] = await Promise.all([newContext(browser), newContext(browser)]);
  const [a, b] = await Promise.all([ca.newPage(), cb.newPage()]);
  await open(a, `${dir}/old name.md`, "# Old\n");
  await open(b, `${dir}/old name.md`, "# Old\n");
  await focusItem(a, `${dir}/old name.md`);
  await a.keyboard.press("F2");
  // the name without `.md`, chosen
  await expect(field(a)).toHaveValue("old name");
  await expect(field(a)).toHaveAccessibleName(`New name of ${dir}/old name.md`);
  await a.keyboard.type("new name");
  await a.keyboard.press("Enter");
  const renamed = `${dir}/new name.md`;
  await expect(item(a, renamed)).toBeFocused();
  for (const p of [a, b]) {
    await expect(p.locator("#file")).toHaveText(renamed);
    await expect(p).toHaveURL(new RegExp(`${hrefOf(renamed).slice(1)}$`));
    await expect(p.locator("#notice p")).toHaveText(`${dir}/old name.md was renamed to ${renamed}.`);
  }
  expect(readDoc(renamed).toString()).toBe("# Old\n");
  expect(exists(`${dir}/old name.md`)).toBe(false);
  // still the same document in the other page: typing goes on
  await toEnd(b);
  await b.keyboard.type("more");
  await expectOnDisk(renamed, "# Old\nmore");
  await expect.poll(() => editorText(a)).toBe("# Old\nmore");
  // a folder moved by its path: the note open in it follows
  await open(a, `${dir}/folder/inside.md`, "# Inside\n");
  await focusItem(a, `${dir}/folder`);
  await a.keyboard.press("Shift+F10");
  // (New note, New folder, Copy Relative Path, Rename…, Move…)
  for (let i = 0; i < 4; i++) await a.keyboard.press("ArrowDown");
  await expect(button(a, "move")).toBeFocused();
  await expect(a.getByRole("menu", { name: `Notes and folders: ${dir}/folder` })).toBeVisible();
  await a.keyboard.press("Enter");
  await expect(field(a)).toHaveValue(`${dir}/folder`);
  await a.keyboard.press("End");
  await a.keyboard.type("-moved/deeper");
  await a.keyboard.press("Enter");
  const moved = `${dir}/folder-moved/deeper/inside.md`;
  await expect(a.locator("#file")).toHaveText(moved);
  await expect(item(b, `${dir}/folder-moved`)).toBeAttached();
  await expect(item(b, `${dir}/folder`)).toHaveCount(0);
  expect(readDoc(moved).toString()).toBe("# Inside\n");
  await Promise.all([ca.close(), cb.close()]);
});

test("Duplicate: a copy beside the file, what was just typed in it, opened", async ({ page }, info) => {
  const dir = `t/${info.project.name}-duplicate`;
  writeDoc(`${dir}/a.md`, "# A\r\n");
  writeDoc(`${dir}/box/in.md`, "");
  await open(page, `${dir}/a.md`, "# A\n");
  await toEnd(page);
  await page.keyboard.type("typed");
  // at once, the save not waited for
  await item(page, `${dir}/a.md`).locator("> .row").click({ button: "right" });
  await menuItem(page, "Duplicate").click();
  await expect(page.locator("#file")).toHaveText(`${dir}/a copy.md`);
  await expect.poll(() => editorText(page)).toBe("# A\ntyped");
  await expect(page.locator(".cm-content")).toBeFocused();
  await expect(item(page, `${dir}/a copy.md`)).toBeAttached();
  expect(readDoc(`${dir}/a copy.md`).toString()).toBe("# A\r\ntyped");
  expect(readDoc(`${dir}/a.md`).toString()).toBe("# A\r\ntyped");
  // the copy is a note of its own
  await page.keyboard.press("Control+End");
  await toEnd(page);
  await page.keyboard.type(" more");
  await expectOnDisk(`${dir}/a copy.md`, "# A\r\ntyped more");
  expect(readDoc(`${dir}/a.md`).toString()).toBe("# A\r\ntyped");
  // by "⋯", and of a copy: the number counts on
  await item(page, `${dir}/a copy.md`).locator("> .row").click();
  await action(page, "duplicate").click();
  await expect(page.locator("#file")).toHaveText(`${dir}/a copy 2.md`);
  expect(exists(`${dir}/a copy 2.md`)).toBe(true);
  // a folder is not copied
  await focusItem(page, `${dir}/box`);
  await page.keyboard.press("Shift+F10");
  await expect(menuItem(page, "Duplicate")).toHaveAttribute("aria-disabled", "true");
  await page.keyboard.press("Escape");
});

test("by pointer: new note, new folder, rename, move, remove", async ({ page }, info) => {
  const dir = `t/${info.project.name}-pointer`;
  writeDoc(`${dir}/a.md`, "# A\n");
  writeDoc(`${dir}/b.md`, "# B\n");
  await open(page, `${dir}/a.md`, "# A\n");
  await action(page, "note").click();
  await field(page).fill("c");
  await field(page).press("Enter");
  await expect(page.locator("#file")).toHaveText(`${dir}/c.md`);
  await item(page, `${dir}/c.md`).locator("> .row").click();
  await action(page, "rename").click();
  await field(page).fill("see");
  await field(page).press("Enter");
  await expect(page.locator("#file")).toHaveText(`${dir}/see.md`);
  expect(exists(`${dir}/see.md`) && !exists(`${dir}/c.md`)).toBe(true);
  // a folder, then the note moved into it by its path
  await action(page, "folder").click();
  await field(page).fill("box");
  await field(page).press("Enter");
  await expect(item(page, `${dir}/box`)).toBeFocused();
  await item(page, `${dir}/a.md`).locator("> .row").click();
  await action(page, "move").click();
  await expect(field(page)).toHaveValue(`${dir}/a`);
  await field(page).fill(`${dir}/box/a`);
  await field(page).press("Enter");
  await expect(page.locator("#file")).toHaveText(`${dir}/box/a.md`);
  expect(readDoc(`${dir}/box/a.md`).toString()).toBe("# A\n");
  // (the watcher's echo of the move can redraw the tree under the click)
  await expect(async () => {
    await item(page, `${dir}/see.md`).locator("> .row").click();
    await expect(page.locator("#file")).toHaveText(`${dir}/see.md`, { timeout: 1000 });
  }).toPass();
  // remove, refused at the confirmation: nothing happens
  page.once("dialog", (d) => void d.dismiss());
  await action(page, "remove").click();
  await expect(page.locator("#file")).toHaveText(`${dir}/see.md`);
  expect(exists(`${dir}/see.md`)).toBe(true);
  // accepted: it says it goes to the trash
  let said = "";
  page.once("dialog", (d) => {
    said = d.message();
    void d.accept();
  });
  await action(page, "remove").click();
  // its tab closes, the one beside it shows (a, moved: the note shown at
  // the start, while the new note c opened in a tab of its own), and the
  // page says what happened
  await expect(page.locator("#file")).toHaveText(`${dir}/box/a.md`);
  expect(said).toContain("trash");
  await expect(page.locator("#notice p")).toContainText(`${dir}/see.md was moved to the trash (.panda/trash/`);
  expect(exists(`${dir}/see.md`)).toBe(false);
});

test("typing while another page renames the note loses nothing", async ({ browser }, info) => {
  const dir = `t/${info.project.name}-race`;
  writeDoc(`${dir}/typed.md`, "Start\n");
  const [ca, cb] = await Promise.all([newContext(browser), newContext(browser)]);
  const [a, b] = await Promise.all([ca.newPage(), cb.newPage()]);
  await open(a, `${dir}/typed.md`, "Start\n");
  await open(b, `${dir}/typed.md`, "Start\n");
  await toEnd(a);
  const words: string[] = [];
  const typing = (async () => {
    for (let i = 0; i < 30; i++) {
      const w = `w${i}é `;
      words.push(w);
      await a.keyboard.type(w);
    }
  })();
  // meanwhile, the other page renames it, twice
  await a.waitForTimeout(150);
  await focusItem(b, `${dir}/typed.md`);
  await b.keyboard.press("F2");
  await b.keyboard.type("renamed once");
  await b.keyboard.press("Enter");
  await expect(item(b, `${dir}/renamed once.md`)).toBeFocused();
  await b.keyboard.press("F2");
  await b.keyboard.type("renamed twice");
  await b.keyboard.press("Enter");
  await typing;
  const final = `${dir}/renamed twice.md`;
  const want = "Start\n" + words.join("");
  for (const p of [a, b]) {
    await expect(p.locator("#file")).toHaveText(final);
    await expect.poll(() => editorText(p)).toBe(want);
    await expect(p.locator("#status")).toHaveAttribute("data-state", "saved");
  }
  await expectOnDisk(final, want);
  expect(exists(`${dir}/typed.md`) || exists(`${dir}/renamed once.md`)).toBe(false);
  await Promise.all([ca.close(), cb.close()]);
});

test("refusals are shown under the name typed", async ({ page }, info) => {
  const dir = `t/${info.project.name}-refusals`;
  writeDoc(`${dir}/one.md`, "# One\n");
  writeDoc(`${dir}/two.md`, "# Two\n");
  await open(page, `${dir}/one.md`, "# One\n");
  await focusItem(page, `${dir}/one.md`);
  for (const [typed, says] of [
    ["a: b", "Windows refuses"],
    ["two", "already there"],
    ["TWO", "only by case"],
    ["con", "device"],
    [".hidden", "hides it"],
  ] as const) {
    await page.keyboard.press("F2");
    await field(page).fill(typed);
    await field(page).press("Enter");
    const error = page.locator("#tree form.edit .error");
    await expect(error).toContainText(says);
    await expect(error).toHaveAttribute("role", "alert");
    await expect(field(page)).toHaveAttribute("aria-invalid", "true");
    await expect(field(page)).toBeFocused();
    await page.keyboard.press("Escape");
    await expect(field(page)).toHaveCount(0);
    await expect(item(page, `${dir}/one.md`)).toBeFocused();
  }
  expect(exists(`${dir}/one.md`)).toBe(true);
  // the page that was open is untouched
  await expect(page.locator("#file")).toHaveText(`${dir}/one.md`);
});

test("the quick-open makes a note when nothing matches", async ({ browser }, info) => {
  const dir = `t/${info.project.name}-quick-make`;
  writeDoc(`${dir}/there.md`, "# There\n");
  const [ca, cb] = await Promise.all([newContext(browser), newContext(browser)]);
  const [page, other] = await Promise.all([ca.newPage(), cb.newPage()]);
  await page.goto("/");
  await open(other, `${dir}/there.md`, "# There\n");
  await expect(page.locator("#tree [role=treeitem]").first()).toBeVisible();
  await page.keyboard.press("Control+p");
  const input = page.locator("#quick-input");
  const name = `${dir}/zzq brand new`;
  await input.fill(name);
  const offer = page.locator("#quick-list [role=option]");
  await expect(offer).toHaveCount(1);
  await expect(offer).toHaveText(`Make the note ${name}.md`);
  await expect(offer).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("#quick-summary")).toHaveText("No file matches.");
  await input.press("Enter");
  await expect(page.locator("#quick-open")).toBeHidden();
  await expect(page.locator("#file")).toHaveText(`${name}.md`);
  await expect(page.locator(".cm-content")).toBeFocused();
  await expect(item(other, `${name}.md`)).toBeAttached();
  // a refusal is said in the dialog
  await page.keyboard.press("Control+p");
  await input.fill(`${dir}/zzq bad?`);
  await page.locator("#quick-list [role=option]").click();
  await expect(page.locator("#quick-summary")).toContainText("Not made:");
  await expect(page.locator("#quick-summary")).toContainText("Windows refuses");
  await expect(page.locator("#quick-open")).toBeVisible();
  await Promise.all([ca.close(), cb.close()]);
});

test("a removed note goes to the trash, the other page is told, and it is restored from the history", async ({ browser }, info) => {
  const dir = `t/${info.project.name}-trash`;
  writeDoc(`${dir}/keep.md`, "# Keep\n");
  writeDoc(`${dir}/gone.md`, "# Gone\n");
  const [ca, cb] = await Promise.all([newContext(browser), newContext(browser)]);
  const [a, b] = await Promise.all([ca.newPage(), cb.newPage()]);
  await open(a, `${dir}/gone.md`, "# Gone\n");
  await open(b, `${dir}/gone.md`, "# Gone\n");
  await toEnd(b);
  await b.keyboard.type("last words");
  await expectOnDisk(`${dir}/gone.md`, "# Gone\nlast words");
  await focusItem(a, `${dir}/gone.md`);
  a.once("dialog", (d) => void d.accept());
  await a.keyboard.press("Delete");
  for (const p of [a, b]) {
    await expect(p.locator("#notice p")).toContainText(`${dir}/gone.md was moved to the trash`);
    // the nearest note
    await expect(p.locator("#file")).toHaveText(`${dir}/keep.md`);
  }
  expect(exists(`${dir}/gone.md`)).toBe(false);
  const trashed = fs
    .readdirSync(path.join(library, ".panda/trash"))
    .map((t) => path.join(library, ".panda/trash", t, dir, "gone.md"))
    .filter((f) => fs.existsSync(f));
  expect(trashed.length).toBe(1);
  expect(fs.readFileSync(trashed[0]!, "utf8")).toBe("# Gone\nlast words");
  // the removed notes, its versions, restored
  await fileAction(a, "removed").click();
  const dialog = a.locator("#history");
  await expect(dialog.locator("h2")).toHaveText("Removed and renamed");
  await dialog.getByRole("button", { name: new RegExp(`^${dir}/gone\\.md removed `) }).click();
  await expect(dialog.locator("h2")).toHaveText(`History of ${dir}/gone.md`);
  await dialog.locator("ul button").first().click();
  await expect(dialog.locator("pre")).toHaveText("# Gone\nlast words");
  a.once("dialog", (d) => void d.accept());
  await dialog.locator("button.restore").click();
  await expect(a.locator("#file")).toHaveText(`${dir}/gone.md`);
  await expect.poll(() => editorText(a)).toBe("# Gone\nlast words");
  await expect(item(b, `${dir}/gone.md`)).toBeAttached();
  await Promise.all([ca.close(), cb.close()]);
});

test("on a phone's screen: the actions are there, and work", async ({ page }, info) => {
  await page.setViewportSize(PHONE);
  const dir = `t/${info.project.name}-phone`;
  writeDoc(`${dir}/note.md`, "# Note\n");
  await page.goto("/");
  // the menu is the mark's: a drawer
  const menu = page.locator("#files-toggle");
  // a file chosen in the drawer closes it (once the tree has handled the
  // click)
  const closed = () => expect(menu).toHaveAttribute("aria-expanded", "false");
  // reveal the folder through the filter's way round: the address
  await page.goto(hrefOf(`${dir}/note.md`));
  await expect.poll(() => editorText(page)).toBe("# Note\n");
  await menu.click();
  // (once it has slid in)
  await expect.poll(async () => (await page.locator("#sidebar").boundingBox())?.x).toBe(0);
  await expect(page.locator("#file-actions")).toBeVisible();
  for (const b of await page.locator("#file-actions button").all()) {
    await expect(b).toBeInViewport();
    expect(await heightOf(b)).toBeGreaterThanOrEqual(36);
  }
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
  // a new note: the editor pane shows it
  await item(page, `${dir}/note.md`).locator("> .row").click();
  await closed();
  await menu.click();
  await action(page, "note").click();
  await field(page).fill("from the phone");
  await field(page).press("Enter");
  await expect(page.locator("#editor")).toBeVisible();
  await expect(page.locator("#sidebar")).toBeHidden();
  await expect(page).toHaveURL(new RegExp(`${hrefOf(`${dir}/from the phone.md`).slice(1)}$`));
  // renamed by tapping
  await menu.click();
  await item(page, `${dir}/from the phone.md`).locator("> .row").click();
  await closed();
  await menu.click();
  await action(page, "rename").click();
  await field(page).fill("phoned");
  await field(page).press("Enter");
  await expect(item(page, `${dir}/phoned.md`)).toBeAttached();
  expect(exists(`${dir}/phoned.md`)).toBe(true);
  // moved by its path, into a new folder
  await action(page, "move").click();
  await field(page).fill(`${dir}/sub/phoned`);
  await field(page).press("Enter");
  await expect(item(page, `${dir}/sub/phoned.md`)).toBeAttached();
  expect(exists(`${dir}/sub/phoned.md`)).toBe(true);
  // removed: the editor shows the nearest note
  await item(page, `${dir}/sub/phoned.md`).locator("> .row").click();
  await closed();
  await menu.click();
  page.once("dialog", (d) => void d.accept());
  await action(page, "remove").click();
  await expect.poll(() => editorText(page)).toBe("# Note\n");
  await expect(page.locator("#notice p")).toContainText("was moved to the trash");
});

test("typing that never reached the server when the note was removed is kept in a new note", async ({ browser }, info) => {
  const dir = `t/${info.project.name}-unsent`;
  writeDoc(`${dir}/note.md`, "# Note\n");
  const [ca, cb] = await Promise.all([newContext(browser), newContext(browser)]);
  const [a, b] = await Promise.all([ca.newPage(), cb.newPage()]);
  // the second page's messages to the server are held while `hold`
  let hold = false;
  const held: (string | Buffer)[] = [];
  const link: { send?: (m: string | Buffer) => void } = {};
  await b.routeWebSocket(/\/ws$/, (ws: WebSocketRoute) => {
    const server = ws.connectToServer();
    link.send = (m) => server.send(m);
    ws.onMessage((m) => (hold ? held.push(m) : server.send(m)));
    // (the other way is forwarded as it is)
    server.onMessage((m) => ws.send(m));
  });
  await open(a, `${dir}/note.md`, "# Note\n");
  await open(b, `${dir}/note.md`, "# Note\n");
  hold = true;
  await toEnd(b);
  await b.keyboard.type("never sent");
  await focusItem(a, `${dir}/note.md`);
  a.once("dialog", (d) => void d.accept());
  await a.keyboard.press("Delete");
  await expect(b.locator("#notice p")).toContainText(`${dir}/note.md was moved to the trash`);
  hold = false;
  for (const m of held.splice(0)) link.send?.(m);
  const copy = `${dir}/note (typed after its removal).md`;
  await expect(b.locator("#file")).toHaveText(copy);
  await expect(b.locator("#notice p")).toContainText(`your text is kept in ${copy}`);
  await expectOnDisk(copy, "# Note\nnever sent");
  await Promise.all([ca.close(), cb.close()]);
});

test("a library listed in parts: the files' actions take nothing until the open note is listed, then the open note, never the first row", async ({ page }, info) => {
  const dir = `t/${info.project.name}-listed-late`;
  writeDoc(`${dir}/note.md`, "# Note\n");
  // the list's answer has none of `dir`'s files yet (a big library's first
  // part); they come in a `listing` sent when the test says
  let listId = -1;
  const late: unknown[] = [];
  const link: { send?: (m: string) => void } = {};
  await page.routeWebSocket(/\/ws$/, (ws: WebSocketRoute) => {
    const server = ws.connectToServer();
    link.send = (m) => ws.send(m);
    ws.onMessage((m) => {
      const r = JSON.parse(m.toString()) as { t?: string; id?: number };
      if (r.t === "list" && r.id !== undefined) listId = r.id;
      server.send(m);
    });
    server.onMessage((m) => {
      const a = JSON.parse(m.toString()) as { id?: number; files?: { path: string }[]; arriving?: boolean };
      if (a.id === listId && a.files !== undefined) {
        late.push(...a.files.filter((f) => f.path.startsWith(`${dir}/`)));
        a.files = a.files.filter((f) => !f.path.startsWith(`${dir}/`));
        a.arriving = true;
        ws.send(JSON.stringify(a));
        return;
      }
      ws.send(m);
    });
  });
  await open(page, `${dir}/note.md`, "# Note\n");
  await expect(page.locator('#tree [role="treeitem"]').first()).toBeAttached();
  expect(late.length).toBeGreaterThan(0);
  // nothing chosen: the open note is not in the tree, and the first row,
  // there only for Tab, is no choice
  await expect(page.locator("#file-more")).toHaveAttribute("aria-label", "More actions in the library");
  // the rest of the list: the open note shown, and it is what actions take
  link.send?.(JSON.stringify({ t: "listing", files: late, whole: true }));
  await expect(item(page, `${dir}/note.md`)).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("#file-more")).toHaveAttribute("aria-label", `More actions on ${dir}/note.md`);
  await action(page, "rename").click();
  await field(page).fill("renamed");
  await field(page).press("Enter");
  await expect(item(page, `${dir}/renamed.md`)).toBeAttached();
  expect(exists(`${dir}/renamed.md`)).toBe(true);
  expect(exists("t")).toBe(true);
});

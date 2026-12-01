// Tabs inside one page (DESIGN, "Tabs inside one page"; main.ts, tabs.ts,
// tab.ts, groupview.ts): several notes open at once in one page, reached
// without the strip by the commands, quick open's list of open tabs
// and modified clicks. The opening rules (decision 3): a click opens in
// the current tab, as before; Command-click (Ctrl-click elsewhere), a
// middle click, the tree's menu, Command-Enter (Ctrl-Enter) in quick open,
// a link with Shift added, and `tab.new` open a new tab; a note open
// already shows its tab (decision 5). What a tab keeps while hidden (its
// editor out of the page, its scroll place moved through the changes made
// meanwhile), what a hidden tab still follows, closing, moving, the
// address and Back, and a reload.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { editorCursor, editorDoc, editorText, expectOnDisk, hrefOf, library, newContext, preview, readDoc, test, toEnd, writeDoc } from "./helpers";
import { relay } from "./relay";

const WIDE = { width: 1280, height: 800 };

async function mod(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** The note shown: its tab's, as the window's title says it. */
async function shows(page: Page, name: string): Promise<void> {
  await expect(page).toHaveTitle(`${name} · Panda`);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

/** Opens a note by its address in a fresh page, and waits for it. */
async function openFirst(page: Page, name: string): Promise<void> {
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(name));
  await shows(page, name);
  await expect(page.locator(".cm-content")).toBeVisible();
}

/** Runs a command of the command list by its name. */
async function run(page: Page, name: string): Promise<void> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(name);
  await expect(dialog.locator(`[role=option][data-path="${name}"]`)).toBeVisible();
  await expect(dialog.locator("[role=option]")).toHaveCount(1);
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
}

/** Opens `name` in a new tab from quick open (Command-Enter, Ctrl-Enter). */
async function inNewTab(page: Page, name: string): Promise<void> {
  const m = await mod(page);
  await page.keyboard.press(`${m}+p`);
  const dialog = page.locator("#quick-open");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(name);
  await expect(dialog.locator("[role=option]").first()).toHaveAttribute("data-path", name);
  await page.keyboard.press(`${m}+Enter`);
  await expect(dialog).toBeHidden();
  await shows(page, name);
}

/** The open tabs, in their order, as quick open lists them first (with
 * two or more; none with one). */
async function tabsOf(page: Page): Promise<string[]> {
  // (the bar's name: quick open, wherever the focus is, the preview's
  // frame too)
  await page.locator("#file").click();
  const dialog = page.locator("#quick-open");
  await expect(dialog).toBeVisible();
  const open = await dialog.locator("li.open-tab").evaluateAll((es) => es.map((e) => (e as HTMLElement).dataset["path"] ?? ""));
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  return open;
}

/** Where the editor is scrolled to: the part whose words are at its top
 * (the number of the first "part N" at or after the first line in view,
 * read through CodeMirror's view; a hair's difference in pixels moves no
 * part). */
function topLine(page: Page): Promise<string> {
  return page.evaluate(() => {
    type View = {
      scrollDOM: HTMLElement;
      documentTop: number;
      lineBlockAtHeight: (h: number) => { from: number };
      state: { doc: { lineAt: (p: number) => { text: string } } };
    };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const view = content.cmTile!.root!.view!;
    const top = view.scrollDOM.getBoundingClientRect().top - view.documentTop;
    const doc = view.state.doc as unknown as { sliceString: (a: number, b?: number) => string };
    const from = view.lineBlockAtHeight(top + 1).from;
    return /[Pp]art (\d+)/.exec(doc.sliceString(from, from + 200))?.[1] ?? "";
  });
}

const row = (page: Page, p: string) => page.locator(`#tree [role="treeitem"][data-path="${p}"] > .row`);

function notes(dir: string, names: string[]): string[] {
  return names.map((n) => {
    const p = `${dir}/${n}.md`;
    writeDoc(p, `# ${n}\n\nThe note ${n}.\n`);
    return p;
  });
}

test("a click opens in the current tab; a modified click, a middle click, the tree's menu and Command-Enter open new tabs; a note open shows its tab", async ({ page }, info) => {
  const dir = `t/${info.project.name}-tabs-open`;
  const [a, b, c, d, e, f] = notes(dir, ["a", "b", "c", "d", "e", "f"]);
  await openFirst(page, a!);
  const m = await mod(page);
  // a click: in the current tab, as before
  await row(page, b!).click();
  await shows(page, b!);
  expect(await tabsOf(page)).toEqual([]);
  await expect(page.locator(".cm-content")).toHaveCount(1);
  // Command-click (Ctrl-click): a new tab, after the current one
  await row(page, c!).click({ modifiers: [m as "Meta" | "Control"] });
  await shows(page, c!);
  expect(await tabsOf(page)).toEqual([b, c]);
  // a middle click
  await row(page, d!).click({ button: "middle" });
  await shows(page, d!);
  expect(await tabsOf(page)).toEqual([b, c, d]);
  // the tree's menu
  await row(page, e!).click({ button: "right" });
  await page.locator('.pd-menu [role^="menuitem"]', { hasText: /^Open in a new tab/ }).click();
  await shows(page, e!);
  // quick open's Command-Enter
  await inNewTab(page, f!);
  expect(await tabsOf(page)).toEqual([b, c, d, e, f]);
  // one editor and one preview in the page, whatever is open
  await expect(page.locator(".cm-content")).toHaveCount(1);
  await expect(page.locator("#preview")).toHaveCount(1);
  await expect(page.locator(".cm-content")).toContainText(`The note f.`);
  // a note open already: its tab shows, by a click or quick open, and no
  // tab is added
  await row(page, c!).click();
  await shows(page, c!);
  await expect(page.locator(".cm-content")).toContainText("The note c.");
  await inNewTab(page, b!);
  expect(await tabsOf(page)).toEqual([b, c, d, e, f]);
  // quick open lists the open tabs first, marked, and choosing one shows it
  await page.keyboard.press(`${m}+p`);
  const list = page.locator("#quick-open [role=option]");
  await expect(list.nth(0)).toHaveAttribute("data-path", b!);
  await expect(list.nth(0).locator(".open-mark")).toHaveText("open");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await shows(page, d!);
  // `tab.new`: quick open for a new tab; Escape opens nothing (an empty
  // tab never exists)
  await run(page, "tab.new");
  await expect(page.getByRole("dialog", { name: "Open a file in a new tab" })).toBeVisible();
  await page.keyboard.press("Escape");
  await shows(page, d!);
  expect(await tabsOf(page)).toEqual([b, c, d, e, f]);
  // chosen, in a new tab
  writeDoc(`${dir}/g.md`, "# g\n");
  await run(page, "tab.new");
  await page.locator("#quick-open").getByRole("combobox").fill(`${dir}/g.md`);
  await expect(page.locator("#quick-open [role=option]").first()).toHaveAttribute("data-path", `${dir}/g.md`);
  await page.keyboard.press("Enter");
  await shows(page, `${dir}/g.md`);
  expect(await tabsOf(page)).toEqual([b, c, d, `${dir}/g.md`, e, f]);
});

test("a link of the text in a new tab (Command-Shift-click, its command); the preview's in the current tab", async ({ page }, info) => {
  const dir = `t/${info.project.name}-tabs-links`;
  writeDoc(`${dir}/from.md`, "# From\n\nSee [the target](target.md) and [the other](other.md).\n");
  writeDoc(`${dir}/target.md`, "# Target\n");
  writeDoc(`${dir}/other.md`, "# Other\n");
  await openFirst(page, `${dir}/from.md`);
  const m = await mod(page);
  const link = page.locator(".cm-content .cm-line", { hasText: "See" }).getByText("the target");
  await expect(link).toBeVisible();
  await link.click({ modifiers: [m as "Meta" | "Control", "Shift"] });
  await shows(page, `${dir}/target.md`);
  expect(await tabsOf(page)).toEqual([`${dir}/from.md`, `${dir}/target.md`]);
  await run(page, "tab.previous");
  await shows(page, `${dir}/from.md`);
  // the command, with the cursor in the link
  await page.locator(".cm-content .cm-line", { hasText: "See" }).getByText("the other").click();
  await run(page, "link.follow_new_tab");
  await shows(page, `${dir}/other.md`);
  expect(await tabsOf(page)).toEqual([`${dir}/from.md`, `${dir}/other.md`, `${dir}/target.md`]);
  // a link of the preview: in the current tab (here, the one shown)
  await run(page, "tab.previous");
  await shows(page, `${dir}/from.md`);
  await preview(page).getByRole("link", { name: "the target" }).click();
  await shows(page, `${dir}/target.md`);
  // (a note open already: its tab, none added)
  expect(await tabsOf(page)).toEqual([`${dir}/from.md`, `${dir}/other.md`, `${dir}/target.md`]);
});

test("a tab keeps its undo, cursor, scroll, find panel and folds; the preview's place with following off", async ({ page }, info) => {
  const dir = `t/${info.project.name}-tabs-keeps`;
  const parts = Array.from({ length: 60 }, (_, i) => `## Part ${i + 1}\n\nSome words of part ${i + 1}${i + 1 === 40 ? " needle" : ""}.\n`).join("\n");
  const long = `${dir}/long.md`;
  writeDoc(long, `# Long\n\n${parts}`);
  writeDoc(`${dir}/short.md`, "# Short\n\nShort.\n");
  await openFirst(page, long);
  const m = await mod(page);
  // the find panel, open, finding the needle; then the text, typed in
  await page.locator(".cm-content").click();
  await page.keyboard.press(`${m}+f`);
  const field = page.locator(".cm-search input[name=search]");
  await expect(field).toBeFocused();
  await page.keyboard.type("needle");
  await page.keyboard.press("Enter");
  await expect.poll(async () => (await editorCursor(page)).line).toContain("needle");
  await page.locator(".cm-content").focus();
  await page.keyboard.press("End");
  await page.keyboard.type(" OURS");
  await expectOnDisk(long, `# Long\n\n${parts.replace("needle.", "needle. OURS")}`);
  // Contents: a heading folded
  await page.locator("#right-toggle").click();
  const part3 = page.locator("#contents-pane [role=treeitem]", { hasText: /^Part 3$/ });
  const long1 = page.locator("#contents-pane [role=treeitem]", { hasText: /^Long$/ });
  await long1.locator(".arrow").click();
  await expect(long1).toHaveAttribute("aria-expanded", "false");
  await expect(part3).toBeHidden();
  await page.locator(".cm-content").focus();
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowRight");
  await expect.poll(async () => (await editorCursor(page)).inView).toBe(true);
  const scrolled = await topLine(page);
  expect(Number(scrolled)).toBeGreaterThan(20);
  // another tab, then back
  await inNewTab(page, `${dir}/short.md`);
  await expect(page.locator(".cm-search")).toHaveCount(0);
  await expect(long1).toHaveCount(0);
  await run(page, "tab.previous");
  await shows(page, long);
  const after = await editorCursor(page);
  expect(after.line).toBe("Some words of part 40 needle. OURS");
  expect(after.inView).toBe(true);
  expect(after.focused).toBe(true);
  expect(await topLine(page)).toBe(scrolled);
  await expect(page.locator(".cm-search input[name=search]")).toHaveValue("needle");
  await expect(long1).toHaveAttribute("aria-expanded", "false");
  await expect(part3).toBeHidden();
  // its undo: the word typed before the switch
  await page.keyboard.press(`${m}+z`);
  await expect.poll(async () => (await editorCursor(page)).line).toBe("Some words of part 40 needle.");
  // following off: the preview's place, kept by the tab
  await page.locator("#mark").click();
  await page.locator('.pd-menu [role^="menuitem"]', { hasText: /^Reading follows writing/ }).click();
  // (the number of the first part heading in the preview's view)
  const top = () =>
    page.locator("#preview").evaluate((e) => {
      const doc = (e as HTMLIFrameElement).contentDocument!;
      const h = [...doc.querySelectorAll("h2")].find((h) => h.getBoundingClientRect().bottom > 0);
      return Number(/\d+/.exec(h?.textContent ?? "")?.[0] ?? "0");
    });
  await page.locator("#preview").evaluate((e) => {
    const doc = (e as HTMLIFrameElement).contentDocument!;
    doc.querySelectorAll("h2")[19]!.scrollIntoView({ block: "start" });
  });
  await expect.poll(top).toBeGreaterThan(18);
  const was = await top();
  expect(was).toBeLessThan(22);
  await run(page, "tab.next");
  await shows(page, `${dir}/short.md`);
  await run(page, "tab.next");
  await shows(page, long);
  // (where it was, within a heading: the place is a line of the text, and
  // the formulas' heights of a preview filled again may differ by a hair)
  await expect.poll(async () => Math.abs((await top()) - was)).toBeLessThanOrEqual(1);
});

test("closing: the one on the right shows (else the left), unconfirmed typing reaches disk, the last tab stays", async ({ page }, info) => {
  test.setTimeout(60_000);
  const net = await relay(page);
  const dir = `t/${info.project.name}-tabs-close`;
  const [a, b, c] = notes(dir, ["a", "b", "c"]);
  await openFirst(page, a!);
  await inNewTab(page, b!);
  await inNewTab(page, c!);
  await run(page, "tab.previous");
  await shows(page, b!);
  // typing not yet confirmed, then the tab closed: it reaches disk
  net.state.block = true;
  await net.kill();
  await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
  await toEnd(page);
  await page.keyboard.type("typed offline");
  await run(page, "tab.close");
  await expect(page).toHaveTitle(`${c} · Panda`);
  net.state.block = false;
  await expectOnDisk(b!, "# b\n\nThe note b.\ntyped offline");
  await shows(page, c!);
  expect(await tabsOf(page)).toEqual([a, c]);
  // the last of the order closed: the one on its left
  await run(page, "tab.close");
  await shows(page, a!);
  expect(await tabsOf(page)).toEqual([]);
  // the last tab stays, and the command list says so
  await run(page, "tab.close");
  await shows(page, a!);
  await expect(page.locator('#notice [data-kind="answer"]')).toContainText("The last tab stays open");
  await expect(page.locator(".cm-content")).toContainText("The note a.");
});

test("next and previous wrap; a tab moved left and right", async ({ page }, info) => {
  const dir = `t/${info.project.name}-tabs-move`;
  const [a, b, c] = notes(dir, ["a", "b", "c"]);
  await openFirst(page, a!);
  // with one tab, nothing, and said
  await run(page, "tab.next");
  await shows(page, a!);
  await expect(page.locator('#notice [data-kind="answer"]')).toContainText("There is one tab");
  await inNewTab(page, b!);
  await inNewTab(page, c!);
  await run(page, "tab.next");
  await shows(page, a!);
  await run(page, "tab.previous");
  await shows(page, c!);
  await run(page, "tab.move_left");
  expect(await tabsOf(page)).toEqual([a, c, b]);
  await run(page, "tab.move_left");
  expect(await tabsOf(page)).toEqual([c, a, b]);
  await run(page, "tab.move_left");
  await expect(page.locator('#notice [data-kind="answer"]')).toContainText("first already");
  await run(page, "tab.move_right");
  expect(await tabsOf(page)).toEqual([a, c, b]);
  await shows(page, c!);
  await run(page, "tab.next");
  await shows(page, b!);
});

test("the address: an opening adds a step, a switch none; Back goes to the note before, in its own tab if it is open", async ({ page }, info) => {
  const dir = `t/${info.project.name}-tabs-address`;
  const [a, b, c] = notes(dir, ["a", "b", "c"]);
  await openFirst(page, a!);
  const m = await mod(page);
  const steps = () => page.evaluate(() => history.length);
  const start = await steps();
  await row(page, b!).click({ modifiers: [m as "Meta" | "Control"] });
  await shows(page, b!);
  await expect(page).toHaveURL(new RegExp(`${hrefOf(b!).slice(1)}$`));
  expect(await steps()).toBe(start + 1);
  // a switch: the address follows, no step
  await run(page, "tab.previous");
  await shows(page, a!);
  await expect(page).toHaveURL(new RegExp(`${hrefOf(a!).slice(1)}$`));
  expect(await steps()).toBe(start + 1);
  await run(page, "tab.next");
  await shows(page, b!);
  // Back: the note before, a, in its own tab (still two tabs)
  await page.goBack();
  await shows(page, a!);
  expect(await tabsOf(page)).toEqual([a, b]);
  await page.goForward();
  await shows(page, b!);
  // an opening in the current tab (b replaced by c), then Back: b is not
  // open any more, so it opens in the current tab
  await row(page, c!).click();
  await shows(page, c!);
  expect(await tabsOf(page)).toEqual([a, c]);
  await page.goBack();
  await shows(page, b!);
  expect(await tabsOf(page)).toEqual([a, b]);
});

test("a reload brings back the tabs, their order, the one shown, and a hidden tab's unsent typing", async ({ page }, info) => {
  test.setTimeout(60_000);
  const net = await relay(page);
  const dir = `t/${info.project.name}-tabs-reload`;
  const [a, b, c] = notes(dir, ["a", "b", "c"]);
  await openFirst(page, a!);
  await inNewTab(page, b!);
  await inNewTab(page, c!);
  await run(page, "tab.move_left");
  expect(await tabsOf(page)).toEqual([a, c, b]);
  // typed in c offline, then b shown: c holds it, hidden
  net.state.block = true;
  await net.kill();
  await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
  await toEnd(page);
  await page.keyboard.type("typed in c offline");
  await run(page, "tab.next");
  await expect(page).toHaveTitle(`${b} · Panda`);
  await page.reload();
  net.state.block = false;
  await shows(page, b!);
  await expect.poll(() => tabsOf(page)).toEqual([a, c, b]);
  await expectOnDisk(c!, "# c\n\nThe note c.\ntyped in c offline");
  await run(page, "tab.previous");
  await shows(page, c!);
  await expect.poll(() => editorText(page)).toBe("# c\n\nThe note c.\ntyped in c offline");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
});

test("a hidden tab follows its note: another page's typing, another program's change, its scroll place moved through them", async ({ page, browser }, info) => {
  const dir = `t/${info.project.name}-tabs-follow`;
  const parts = Array.from({ length: 60 }, (_, i) => `## Part ${i + 1}\n\nSome words of part ${i + 1}.\n`).join("\n");
  const long = `${dir}/long.md`;
  writeDoc(long, `# Long\n\n${parts}`);
  writeDoc(`${dir}/other.md`, "# Other\n");
  await openFirst(page, long);
  const m = await mod(page);
  // the cursor on part 30, in view, the text scrolled there
  await page.locator(".cm-content").click();
  await page.keyboard.press(`${m}+f`);
  await expect(page.locator(".cm-search input[name=search]")).toBeFocused();
  await page.keyboard.type("of part 30.");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Escape");
  await expect.poll(async () => (await editorCursor(page)).line).toBe("Some words of part 30.");
  expect((await editorCursor(page)).inView).toBe(true);
  const scrolled = await topLine(page);
  expect(Number(scrolled)).toBeGreaterThan(20);
  await inNewTab(page, `${dir}/other.md`);
  // another page types at its end; another program puts lines at its top
  const cb = await newContext(browser);
  const other = await cb.newPage();
  await other.goto(hrefOf(long));
  await expect.poll(() => editorDoc(other)).toContain("Part 60");
  await other.locator(".cm-content").click();
  await other.keyboard.press("Control+End");
  await other.keyboard.type("Typed elsewhere.");
  await expect.poll(() => readDoc(long).toString()).toContain("Typed elsewhere.");
  const now = readDoc(long).toString();
  const added = "Inserted one.\n\nInserted two.\n\nInserted three.\n\n" + "A line.\n\n".repeat(20);
  fs.writeFileSync(path.join(library, `${long}.tmp`), now.replace("# Long\n\n", `# Long\n\n${added}`));
  fs.renameSync(path.join(library, `${long}.tmp`), path.join(library, long));
  await expect.poll(() => editorDoc(other)).toContain("Inserted three.");
  // still saved: the hidden tab holds nothing unsent
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  await run(page, "tab.previous");
  await shows(page, long);
  await expect.poll(() => editorDoc(page)).toContain("Inserted three.");
  const back = await editorCursor(page);
  expect(back.line).toBe("Some words of part 30.");
  expect(back.inView).toBe(true);
  // (where an editor left shown would be: the same line at its top, the
  // lines put above it pushing nothing out of view)
  expect(await topLine(page)).toBe(scrolled);
  await page.keyboard.press("Control+End");
  await expect.poll(async () => (await editorCursor(page)).line).toBe("Typed elsewhere.");
  await cb.close();
});

function lines(text: string): string[] {
  const out = text.split("\n").map((l) => `${l}\n`);
  out[out.length - 1] = out[out.length - 1]!.slice(0, -1);
  return out;
}

function notebook(out: string): string {
  const cells = [
    { cell_type: "markdown", id: "aa11", metadata: {}, source: lines("# Notebook\n\nText.") },
    { cell_type: "code", execution_count: 1, id: "bb22", metadata: {}, outputs: [{ name: "stdout", output_type: "stream", text: lines(`${out}\n`) }], source: lines("print('x')") },
  ];
  const nb = { cells, metadata: { kernelspec: { display_name: "Python 3", language: "python", name: "python3" }, language_info: { name: "python" } }, nbformat: 4, nbformat_minor: 5 };
  return JSON.stringify(nb, null, 1) + "\n";
}

test("a hidden notebook's outputs arrive in its tab", async ({ page }, info) => {
  const dir = `t/${info.project.name}-tabs-notebook`;
  const nb = `${dir}/run.ipynb`;
  writeDoc(nb, notebook("first output"));
  writeDoc(`${dir}/note.md`, "# Note\n");
  await openFirst(page, nb);
  await expect(page.locator(".cm-content .pd-outputs pre.pd-out-text").first()).toHaveText("first output");
  await inNewTab(page, `${dir}/note.md`);
  // run elsewhere while hidden: new outputs
  writeDoc(nb, notebook("second output"));
  // (the core has it: another page would see it; this one is hidden)
  await page.waitForTimeout(1500);
  await run(page, "tab.previous");
  await shows(page, nb);
  await expect(page.locator(".cm-content .pd-outputs pre.pd-out-text").first()).toHaveText("second output");
  await expect(preview(page).locator(".nb-outputs pre.nb-stream")).toHaveText("second output\n");
});

test("a hidden tab's note removed, renamed, renamed to another kind: the tab shown undisturbed", async ({ page, browser }, info) => {
  test.setTimeout(60_000);
  const net = await relay(page);
  const dir = `t/${info.project.name}-tabs-gone`;
  const [shown, gone, moved, kind] = notes(dir, ["shown", "gone", "moved", "kind"]);
  await openFirst(page, gone!);
  await inNewTab(page, moved!);
  await inNewTab(page, kind!);
  await inNewTab(page, shown!);
  // typing in `kind` not yet confirmed when it is renamed to code (the
  // page's messages lost from then on, until the connection is closed)
  await run(page, "tab.previous");
  await shows(page, kind!);
  await toEnd(page);
  net.deafen("up");
  await page.keyboard.type("print(1)");
  await run(page, "tab.next");
  await expect(page).toHaveTitle(`${shown} · Panda`);
  // Saving…, naming the hidden tab that holds it
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saving");
  await expect(page.locator("#status")).toHaveAttribute("title", `What was typed in ${kind} is on its way to disk`);
  await toEnd(page);
  // another page: removes `gone`, renames `moved`, renames `kind` to .py
  const cb = await newContext(browser);
  const other = await cb.newPage();
  await other.setViewportSize(WIDE);
  await other.goto(hrefOf(gone!));
  await expect(other.locator(".cm-content")).toContainText("The note gone.");
  const item = (p: string) => other.locator(`#tree [role="treeitem"][data-path="${p}"]`);
  other.on("dialog", (d) => void d.accept());
  await item(gone!).focus();
  await other.keyboard.press("Delete");
  await expect(item(gone!)).toHaveCount(0);
  await expect(page.locator("#notice")).toContainText(`${gone} was moved to the trash`);
  await item(moved!).focus();
  await other.keyboard.press("F2");
  await other.keyboard.type("moved on");
  await other.keyboard.press("Enter");
  await expect(item(`${dir}/moved on.md`)).toBeAttached();
  await item(kind!).focus();
  await other.keyboard.press("F2");
  await other.keyboard.type("kind.py");
  await other.keyboard.press("Enter");
  await expect(item(`${dir}/kind.py`)).toBeAttached();
  // the tab shown is as it was, its typing goes on
  await expect(page).toHaveTitle(`${shown} · Panda`);
  await page.keyboard.type("still here");
  // (the typing kept for `kind` goes out with the connection's next words)
  net.deafen("none");
  await net.kill();
  await expectOnDisk(shown!, "# shown\n\nThe note shown.\nstill here");
  expect(await tabsOf(page)).toEqual([`${dir}/moved on.md`, `${dir}/kind.py`, shown]);
  // the renamed one under its new name; the other kind's as code, with
  // what was typed in it
  await run(page, "tab.previous");
  await shows(page, `${dir}/kind.py`);
  await expect(page.locator("body")).toHaveAttribute("data-kind", "text");
  await expectOnDisk(`${dir}/kind.py`, "# kind\n\nThe note kind.\nprint(1)");
  await run(page, "tab.previous");
  await shows(page, `${dir}/moved on.md`);
  await expect(page.locator(".cm-content")).toContainText("The note moved.");
  await cb.close();
});

test("at a switch the table editor closes, what was done in the note, and the live panel closes; a CSV tab shows its grid again", async ({ page }, info) => {
  const dir = `t/${info.project.name}-tabs-panels`;
  const table = `${dir}/table.md`;
  writeDoc(table, "# Table\n\n| a | b |\n|---|---|\n| 1 | 2 |\n");
  writeDoc(`${dir}/data.csv`, "x,y\n1,2\n3,4\n");
  await openFirst(page, table);
  const m = await mod(page);
  await page.locator(".cm-content .cm-line", { hasText: "| 1 | 2 |" }).click();
  await page.keyboard.press(`${m}+Alt+Enter`);
  const editor = page.locator("#table-editor");
  await expect(editor).toBeVisible();
  await inNewTab(page, `${dir}/data.csv`);
  await expect(editor).toBeVisible();
  await expect(page.locator("#notice")).toContainText("The table editor closed: another tab shown");
  // the CSV file's grid is its view: back with it
  await run(page, "tab.previous");
  await shows(page, table);
  await expect(editor).toBeHidden();
  await run(page, "tab.next");
  await shows(page, `${dir}/data.csv`);
  await expect(editor).toBeVisible();
  await expect(page.locator("body")).toHaveAttribute("data-table-editor", /.*/);
  // its text view chosen: kept as its view while it is open
  await run(page, "csv.show_text");
  await expect(editor).toBeHidden();
  await run(page, "tab.previous");
  await run(page, "tab.next");
  await shows(page, `${dir}/data.csv`);
  await expect(editor).toBeHidden();
  // the live panel: a figure opened live, then a switch closes it
  const nb = `${dir}/figure.ipynb`;
  const fig = { data: [{ type: "scatter", x: [1, 2, 3], y: [1, 4, 9], mode: "markers" }], layout: {} };
  const cells = [
    { cell_type: "markdown", id: "aa11", metadata: {}, source: ["# Figure"] },
    { cell_type: "code", execution_count: 1, id: "bb22", metadata: {}, outputs: [{ data: { "application/vnd.plotly.v1+json": fig }, metadata: {}, output_type: "display_data" }], source: ["fig"] },
  ];
  writeDoc(nb, JSON.stringify({ cells, metadata: { kernelspec: { display_name: "Python 3", language: "python", name: "python3" }, language_info: { name: "python" } }, nbformat: 4, nbformat_minor: 5 }, null, 1) + "\n");
  await inNewTab(page, nb);
  await page.locator(".cm-content .pd-out-figure img").click({ timeout: 20_000 });
  await expect(page.locator("#live")).toBeVisible();
  await run(page, "tab.previous");
  await expect(page.locator("#live")).toHaveCount(0);
});

test("a reconnection resumes every tab: typing in two tabs while offline reaches disk", async ({ page }, info) => {
  test.setTimeout(60_000);
  const net = await relay(page);
  const dir = `t/${info.project.name}-tabs-resume`;
  const [a, b, c] = notes(dir, ["a", "b", "c"]);
  await openFirst(page, a!);
  await inNewTab(page, b!);
  await inNewTab(page, c!);
  net.state.block = true;
  await net.kill();
  await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
  await toEnd(page);
  await page.keyboard.type("typed in c");
  await run(page, "tab.next");
  await expect(page).toHaveTitle(`${a} · Panda`);
  await toEnd(page);
  await page.keyboard.type("typed in a");
  await run(page, "tab.next");
  await expect(page).toHaveTitle(`${b} · Panda`);
  net.state.block = false;
  await expectOnDisk(a!, "# a\n\nThe note a.\ntyped in a");
  await expectOnDisk(c!, "# c\n\nThe note c.\ntyped in c");
  await shows(page, b!);
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  expect(readDoc(b!).toString()).toBe("# b\n\nThe note b.\n");
});

test("another folder served at the address while a hidden tab holds typing: it is named, kept, and saved when the first is back", async ({ page }, info) => {
  test.setTimeout(90_000);
  const net = await relay(page);
  const dir = `t/${info.project.name}-tabs-other-library`;
  const [a, b] = notes(dir, ["a", "b"]);
  await openFirst(page, a!);
  await inNewTab(page, b!);
  await run(page, "tab.previous");
  await shows(page, a!);
  net.state.block = true;
  await net.kill();
  await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
  await toEnd(page);
  await page.keyboard.type("unsent words");
  await run(page, "tab.next");
  await expect(page).toHaveTitle(`${b} · Panda`);
  net.state.otherLibrary = true;
  net.state.block = false;
  const alert = page.locator("#alert");
  await expect(alert).toContainText("now serves another folder", { timeout: 20_000 });
  await expect(alert).toContainText(a!);
  expect(readDoc(a!).toString()).toBe("# a\n\nThe note a.\n");
  // the first folder served here again
  net.state.otherLibrary = false;
  await expect.poll(() => readDoc(a!).toString(), { timeout: 20_000 }).toBe("# a\n\nThe note a.\nunsent words");
  await expect(alert).toBeHidden();
  await expect(page).toHaveTitle(`${b} · Panda`);
});

// Found by the soak (seed 111): a note left with typing not confirmed
// hands it over as kept typing; sent on a connection that carries
// nothing, then the page loaded again before the send failed, it was
// neither kept nor in a tab. A tab closed hands over the same way.
test("a tab closed while its typing is not confirmed, then the page loaded again at once: the typing reaches disk", async ({ page }, info) => {
  test.setTimeout(60_000);
  const net = await relay(page);
  const dir = `t/${info.project.name}-tabs-handover`;
  const [a, b] = notes(dir, ["a", "b"]);
  await openFirst(page, a!);
  await inNewTab(page, b!);
  // the page's messages lost, the socket open: the hand-over waits
  net.deafen("up");
  await toEnd(page);
  await page.keyboard.type("handed over");
  await run(page, "tab.close");
  await expect(page).toHaveTitle(`${a} · Panda`);
  await page.reload();
  net.deafen("none");
  await shows(page, a!);
  await expectOnDisk(b!, "# b\n\nThe note b.\nhanded over");
});

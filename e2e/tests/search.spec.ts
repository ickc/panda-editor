// Search in the notes' text (finder.ts, main.ts; the core's search.rs):
// Ctrl-Shift-F (Cmd-Shift-F on a Mac) opens the quick open searching the
// text; the files whose path holds the phrase come first, then the lines
// found; a line chosen opens its note with the match selected. An open
// note is searched by its text in the core, before it is saved; a newer
// query's answer is not replaced by an older one that comes late; on a
// phone's width the Text switch and a tap do it all.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { editorText, expectOnDisk, hrefOf, openDoc, readDoc, test, toEnd, library, writeDoc } from "./helpers";

/** The modifier `secondary` is in this page (keymap.ts says which). */
async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

const dialogOf = (page: Page) => page.getByRole("dialog", { name: "Search the notes’ text" });

test("type words, see the lines, choose one: the note opens at it", async ({ page }, info) => {
  const p = info.project.name;
  const dir = `t/${p}-search`;
  const word = `wombat${p}`;
  writeDoc(`${dir}/start.md`, "# Start\n");
  writeDoc(`${dir}/a.md`, `# A\n\nNothing here.\nA line about the Wombat${p} burrow.\n`);
  writeDoc(`${dir}/b/${word} notes.md`, `# B\n\n${word} again\n`);
  await openDoc(page, `${dir}/start.md`, "# Start\n");
  await page.keyboard.press(`${await secondary(page)}+Shift+F`);
  const dialog = dialogOf(page);
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Text" })).toHaveAttribute("aria-pressed", "true");
  const input = dialog.getByRole("combobox");
  await expect(input).toBeFocused();
  // one character: not searched
  await input.pressSequentially("w");
  await expect(page.locator("#quick-summary")).toHaveText("Type one more character.");
  await input.pressSequentially(word.slice(1).toUpperCase());
  // the file whose path holds it, then the lines, case ignored
  const hits = dialog.locator("[role=option].hit");
  await expect(hits).toHaveCount(2);
  const options = dialog.locator("[role=option]");
  await expect(options).toHaveCount(3);
  await expect(options.first()).toHaveAttribute("data-path", `${dir}/b/${word} notes.md`);
  await expect(options.first()).toHaveAttribute("aria-selected", "true");
  await expect(page.locator("#quick-summary")).toHaveText("1 file by name; 2 lines.");
  await expect(hits.nth(0)).toHaveAttribute("data-path", `${dir}/a.md`);
  await expect(hits.nth(0)).toHaveAttribute("data-line", "4");
  await expect(hits.nth(0).locator("mark")).toHaveText(`Wombat${p}`);
  await expect(hits.nth(0)).toContainText(`${dir}/a.md, line 4`);
  // the combobox: the arrows move the active option, Enter chooses it
  await input.press("ArrowDown");
  await expect(hits.nth(0)).toHaveAttribute("aria-selected", "true");
  await expect(input).toHaveAttribute("aria-activedescendant", (await hits.nth(0).getAttribute("id")) ?? "");
  await input.press("Enter");
  await expect(dialog).toBeHidden();
  await expect(page.locator("#file")).toHaveText(`${dir}/a.md`);
  // the match is selected, and the editor has the focus: typing replaces it
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.keyboard.type("X");
  await expectOnDisk(`${dir}/a.md`, "# A\n\nNothing here.\nA line about the X burrow.\n");
  // Ctrl-P in the dialog goes back to the files' names, the query kept
  await page.keyboard.press(`${await secondary(page)}+Shift+F`);
  await expect(dialog).toBeVisible();
  await page.keyboard.press(`${await secondary(page)}+p`);
  await expect(page.getByRole("dialog", { name: "Open a file" })).toBeVisible();
  await expect(page.locator("#quick-text")).toHaveAttribute("aria-pressed", "false");
});

test("an open note is searched by its text, before it is saved", async ({ page }, info) => {
  const p = info.project.name;
  const name = `t/${p}-search-open/doc.md`;
  const word = `kangaroo${p}`;
  writeDoc(name, "Before\n");
  const dir = path.join(library, path.dirname(name));
  await openDoc(page, name, "Before\n");
  // the folder cannot be written: the typing stays in the core, not saved
  fs.chmodSync(dir, 0o555);
  try {
    await toEnd(page);
    await page.keyboard.type(`Typed ${word} here`);
    await expect(page.locator("#status")).toHaveAttribute("data-state", "failed");
    await page.keyboard.press(`${await secondary(page)}+Shift+F`);
    await dialogOf(page).getByRole("combobox").fill(word);
    const hit = dialogOf(page).locator("[role=option].hit");
    await expect(hit).toHaveCount(1);
    await expect(hit).toHaveAttribute("data-path", name);
    await expect(hit).toHaveAttribute("data-line", "2");
    expect(readDoc(name).toString()).not.toContain(word);
  } finally {
    fs.chmodSync(dir, 0o755);
  }
  await expectOnDisk(name, `Before\nTyped ${word} here`);
});

test("a newer query's lines are not replaced by an older answer that comes late", async ({ page }, info) => {
  const p = info.project.name;
  const dir = `t/${p}-search-late`;
  writeDoc(`${dir}/slow.md`, `slowquery${p} line\n`);
  writeDoc(`${dir}/fast.md`, `fastquery${p} line\n`);
  // the answer to the search of "slowquery…" is held back 1.5 s
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const held = new Set<number>();
    ws.onMessage((m) => {
      if (typeof m === "string" && m.includes('"t":"search"') && m.includes("slowquery")) held.add(JSON.parse(m).id);
      server.send(m);
    });
    server.onMessage((m) => {
      const id = typeof m === "string" ? (JSON.parse(m) as { id?: number }).id : undefined;
      if (id !== undefined && held.has(id)) setTimeout(() => ws.send(m), 1500);
      else ws.send(m);
    });
  });
  await page.goto(hrefOf(`${dir}/fast.md`));
  await expect.poll(() => editorText(page)).toBe(`fastquery${p} line\n`);
  await page.keyboard.press(`${await secondary(page)}+Shift+F`);
  const input = dialogOf(page).getByRole("combobox");
  await input.fill(`slowquery${p}`);
  // (the slow search is asked, then the query changes)
  await page.waitForTimeout(400);
  await input.fill(`fastquery${p}`);
  const hits = dialogOf(page).locator("[role=option].hit");
  await expect(hits).toHaveCount(1);
  await expect(hits).toHaveAttribute("data-path", `${dir}/fast.md`);
  // the older answer arrives meanwhile and is dropped
  await page.waitForTimeout(1800);
  await expect(hits).toHaveCount(1);
  await expect(hits).toHaveAttribute("data-path", `${dir}/fast.md`);
});

test("on a phone's width: the Text switch, a tap on a line, the note at that line", async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 760 });
  const p = info.project.name;
  const dir = `t/${p}-search-phone`;
  const word = `platypus${p}`;
  const lines = Array.from({ length: 200 }, (_, i) => (i === 150 ? `The ${word} is here.` : `Line ${i}.`));
  writeDoc(`${dir}/long.md`, `${lines.join("\n")}\n`);
  writeDoc(`${dir}/start.md`, "# Start\n");
  await openDoc(page, `${dir}/start.md`, "# Start\n");
  // reading: the editor's pane is not shown
  await page.getByRole("group", { name: "Write or read" }).getByRole("button", { name: "Read" }).click();
  await expect(page.locator("#editor")).toBeHidden();
  // the note's name opens the quick open; its switch searches the text
  await page.locator("#file").click();
  const files = page.getByRole("dialog", { name: "Open a file" });
  await expect(files).toBeVisible();
  await files.getByRole("button", { name: "Text" }).click();
  const dialog = dialogOf(page);
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole("combobox")).toBeFocused();
  await dialog.getByRole("combobox").fill(word);
  const hit = dialog.locator("[role=option].hit");
  await expect(hit).toHaveCount(1);
  await expect(hit).toBeInViewport();
  const box = await hit.boundingBox();
  expect(box?.height ?? 0).toBeGreaterThanOrEqual(36);
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1)).toBe(true);
  await hit.click();
  await expect(dialog).toBeHidden();
  await expect(page.locator("#file .name")).toHaveText("long");
  // the editor is shown, at the line
  await expect(page.locator("#editor")).toBeVisible();
  await expect(page.locator(".cm-line", { hasText: word })).toBeInViewport();
});

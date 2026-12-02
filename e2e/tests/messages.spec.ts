// The three kinds of message (status.ts; DESIGN, "Messages"): an answer
// to a command goes by itself, or at the next command, and stays while
// the pointer rests on it; a state shows until the code that knows it
// ended clears it, and cannot be dismissed unless something else on the
// page still says it (a note removed on disk: its name in the bar),
// and then for its tab until it ends and comes again; an event about the person's
// data stays until it is acknowledged, and nothing overwrites or clears
// it, opening another note included. And the event record (record.ts):
// off until turned on; its report names commands, never a note's text
// or path.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { docName, expectOnDisk, hrefOf, newContext, openDoc, test, toEnd, library, writeDoc } from "./helpers";

async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** Runs a command from the command list by words of its name. */
async function runCommand(page: Page, words: string): Promise<void> {
  await page.keyboard.press(`${await secondary(page)}+Shift+P`);
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  await page.keyboard.type(words);
  await expect(dialog.locator("[role=option]").first()).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
}

const answer = (page: Page) => page.locator('#notice [data-kind="answer"]');
const events = (page: Page) => page.locator('#notice [data-kind="event"]');

test("an event about the data is not overwritten by an answer, nor taken with it", async ({ page }, info) => {
  const name = docName(info, "msg-endings");
  writeDoc(name, "one\r\ntwo\nthree\r\n");
  await openDoc(page, name, "one\ntwo\nthree\n");
  await toEnd(page);
  await page.keyboard.type("four");
  await expectOnDisk(name, "one\r\ntwo\r\nthree\r\nfour");
  await expect(events(page)).toHaveCount(1);
  await expect(events(page)).toContainText(`${name} had mixed line endings`);
  // a refusal (a command that does nothing here): an answer beside it
  await runCommand(page, "follow the link");
  await expect(answer(page)).toContainText("does nothing");
  await expect(events(page)).toHaveCount(1);
  await expect(events(page)).toContainText(`${name} had mixed line endings`);
  // the answer goes; the event does not
  await expect(answer(page)).toHaveCount(0, { timeout: 15_000 });
  await expect(events(page)).toHaveCount(1);
});

test("the event stays across another note opened in the page, until it is acknowledged", async ({ page }, info) => {
  const name = docName(info, "msg-stays");
  const other = docName(info, "msg-stays-other");
  writeDoc(name, "a\r\nb\nc\r\n");
  writeDoc(other, "Other\n");
  await openDoc(page, name, "a\nb\nc\n");
  await toEnd(page);
  await page.keyboard.type("d");
  await expect(events(page)).toHaveCount(1);
  // the address changed within the page: the note opens, the event stays
  await page.evaluate((h) => (location.hash = h), hrefOf(other).slice(hrefOf(other).indexOf("#")));
  await expect(page.locator("#file")).toContainText("msg-stays-other");
  await expect(events(page)).toHaveCount(1);
  await expect(events(page)).toContainText(`${name} had mixed line endings`);
  // acknowledged: gone
  await events(page).getByRole("button", { name: "Dismiss the notice" }).click();
  await expect(events(page)).toHaveCount(0);
  await expect(page.locator("#notice")).toBeHidden();
});

test("a note removed from this window: its notice is an answer that fades; removed from another page: it stays", async ({ browser }, info) => {
  const dir = `t/${info.project.name}-msg-removed`;
  writeDoc(`${dir}/keep.md`, "# Keep\n");
  writeDoc(`${dir}/gone.md`, "# Gone\n");
  const [ca, cb] = await Promise.all([newContext(browser), newContext(browser)]);
  const [a, b] = await Promise.all([ca.newPage(), cb.newPage()]);
  await openDoc(a, `${dir}/gone.md`, "# Gone\n");
  await openDoc(b, `${dir}/gone.md`, "# Gone\n");
  const item = a.locator(`#tree [role="treeitem"][data-path="${dir}/gone.md"]`);
  await item.focus();
  await expect(item).toHaveAttribute("tabindex", "0");
  a.once("dialog", (d) => void d.accept());
  await a.keyboard.press("Delete");
  // here: the answer to the command, which goes by itself
  await expect(answer(a)).toContainText(`${dir}/gone.md was moved to the trash`);
  await expect(events(a)).toHaveCount(0);
  // the other page did not ask: news about its note, which stays
  await expect(events(b)).toContainText(`${dir}/gone.md was moved to the trash`);
  await expect(answer(b)).toHaveCount(0);
  await expect(answer(a)).toHaveCount(0, { timeout: 16_000 });
  await expect(events(b)).toHaveCount(1);
  await Promise.all([ca.close(), cb.close()]);
});

test("Escape dismisses the newest notice that stays, after the find panel and the cursors: the removal on disk, then the events", async ({ page }, info) => {
  const first = docName(info, "msg-esc-1");
  const second = docName(info, "msg-esc-2");
  writeDoc(first, "a\r\nb\nc\r\n");
  writeDoc(second, "x\r\ny\nz\r\n");
  await openDoc(page, first, "a\nb\nc\n");
  await toEnd(page);
  await page.keyboard.type("d");
  await expect(events(page)).toHaveCount(1);
  // (within the page: the notices stay)
  await page.evaluate((h) => (location.hash = h), hrefOf(second).slice(hrefOf(second).indexOf("#")));
  await expect.poll(() => page.locator(".cm-content .cm-line").allTextContents()).toEqual(["x", "y", "z", ""]);
  await toEnd(page);
  await page.keyboard.type("w");
  await expect(events(page)).toHaveCount(2);
  await expectOnDisk(second, "x\r\ny\r\nz\r\nw");
  // a state: the note removed on disk (written again at the next edit)
  fs.rmSync(path.join(library, second));
  const state = page.locator('#notice [data-kind="state"]');
  await expect(state).toContainText("was removed on disk");
  const mod = await secondary(page);
  // the find panel first
  await page.keyboard.press(`${mod}+f`);
  await expect(page.locator(".cm-search")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator(".cm-search")).toHaveCount(0);
  await expect(events(page)).toHaveCount(2);
  // then one cursor
  await page.keyboard.press("Control+Home");
  await page.keyboard.press(mod === "Meta" ? "Meta+Alt+ArrowDown" : "Control+Alt+ArrowDown");
  await expect(page.locator(".cm-cursorLayer .cm-cursor")).toHaveCount(2);
  await page.keyboard.press("Escape");
  await expect(page.locator(".cm-cursorLayer .cm-cursor")).toHaveCount(1);
  await expect(events(page)).toHaveCount(2);
  await expect(state).toHaveCount(1);
  // then the newest notice, the removal (the bar still says it), and the
  // next, the events, newest first
  await page.keyboard.press("Escape");
  await expect(state).toHaveCount(0);
  await expect(page.locator("#file")).toHaveText(`${second} (removed on disk)`);
  await expect(events(page)).toHaveCount(2);
  await page.keyboard.press("Escape");
  await expect(events(page)).toHaveCount(1);
  await expect(events(page)).toContainText(`${first} had mixed line endings`);
  await expect(page.locator(".cm-content")).toBeFocused();
  // with the focus elsewhere (the tree), the same
  const item = page.locator(`#tree [role="treeitem"][data-path="${first}"]`);
  await item.focus();
  await expect(item).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(events(page)).toHaveCount(0);
  await expect(state).toHaveCount(0);
  await expect(page.locator("#notice")).toBeHidden();
});

test("an answer goes by itself, stays while the pointer rests on it, and goes at the next command", async ({ page }, info) => {
  const name = docName(info, "msg-answer");
  writeDoc(name, "Text\n");
  await openDoc(page, name, "Text\n");
  await page.locator(".cm-content").click();
  await runCommand(page, "follow the link");
  await expect(answer(page)).toContainText("does nothing");
  // held while the pointer is on it
  await answer(page).hover();
  await page.waitForTimeout(7_000);
  await expect(answer(page)).toBeVisible();
  // the pointer away: gone within a few seconds
  await page.mouse.move(0, 0);
  await expect(answer(page)).toHaveCount(0, { timeout: 5_000 });
  // at the next command
  await runCommand(page, "follow the link");
  await expect(answer(page)).toHaveCount(1);
  await page.keyboard.press(`${await secondary(page)}+Shift+P`);
  await expect(answer(page)).toHaveCount(0);
  await page.keyboard.press("Escape");
  // and by itself
  await runCommand(page, "follow the link");
  await expect(answer(page)).toHaveCount(1);
  await expect(answer(page)).toHaveCount(0, { timeout: 12_000 });
  // its region is a polite live region, there with nothing in it
  await expect(page.locator("#notice .answers")).toHaveAttribute("role", "status");
  await expect(page.locator("#notice .events")).toHaveAttribute("role", "log");
});

test("a state shows until it ends; the removal on disk is dismissed for its tab, until it is removed again", async ({ page }, info) => {
  const name = docName(info, "msg-state");
  const other = docName(info, "msg-state-other");
  writeDoc(name, "Kept\n");
  writeDoc(other, "Other\n");
  await openDoc(page, name, "Kept\n");
  fs.rmSync(path.join(library, name));
  const state = page.locator('#notice [data-kind="state"]');
  await expect(state).toContainText("was removed on disk");
  // a command's answer does not take it away
  await runCommand(page, "follow the link");
  await expect(answer(page)).toHaveCount(1);
  await expect(state).toContainText("was removed on disk");
  // written again by the next edit: it ended
  await toEnd(page);
  await page.keyboard.type("!");
  await expectOnDisk(name, "Kept\n!");
  await expect(state).toHaveCount(0);
  // removed again: its × (the bar's name still says it)
  fs.rmSync(path.join(library, name));
  await expect(state).toContainText("was removed on disk");
  await state.getByRole("button", { name: "Dismiss the notice" }).click();
  await expect(state).toHaveCount(0);
  await expect(page.locator("#file")).toHaveText(`${name} (removed on disk)`);
  // the tab's: another note in a tab of its own, and back, it stays away
  await page.evaluate((p) => window.dispatchEvent(new CustomEvent("panda-app", { detail: { open: p }, cancelable: true })), other);
  await expect(page).toHaveTitle(`${other} · Panda`);
  await page.locator(`#strip [role=tab][data-path="${name}"]`).click();
  await expect(page).toHaveTitle(`${name} · Panda`);
  await expect(page.locator("#file")).toHaveText(`${name} (removed on disk)`);
  await expect(state).toHaveCount(0);
  // written again, then removed again: it comes back, and goes at Escape
  await toEnd(page);
  await page.keyboard.type("?");
  await expectOnDisk(name, "Kept\n!?");
  await expect(page.locator("#file")).toHaveText(name);
  fs.rmSync(path.join(library, name));
  await expect(state).toContainText("was removed on disk");
  await page.keyboard.press("Escape");
  await expect(state).toHaveCount(0);
  await expect(page.locator("#file")).toHaveText(`${name} (removed on disk)`);
});

test("on a phone's width the messages are above the text, never over it", async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 664 });
  const name = docName(info, "msg-narrow");
  writeDoc(name, "x\r\ny\n");
  await openDoc(page, name, "x\ny\n");
  await toEnd(page);
  await page.keyboard.type("z");
  await expect(events(page)).toHaveCount(1);
  const notice = await page.locator("#notice").boundingBox();
  const editor = await page.locator("#editor").boundingBox();
  expect(notice).not.toBeNull();
  expect(editor).not.toBeNull();
  expect(notice!.y + notice!.height).toBeLessThanOrEqual(editor!.y + 1);
  // the line being typed is under them
  const typed = await page.locator(".cm-content .cm-line").last().boundingBox();
  expect(typed!.y).toBeGreaterThanOrEqual(notice!.y + notice!.height - 1);
});

test("the event record: off at first, turned on by a command, a report of names without the notes' text or paths", async ({ page }, info) => {
  const name = docName(info, "msg-record-secret");
  writeDoc(name, "A private sentence\n");
  await openDoc(page, name, "A private sentence\n");
  await page.locator(".cm-content").click();
  const report = page.getByRole("dialog", { name: "A report for an issue" });
  // off: the report says how to turn it on
  await runCommand(page, "save a report");
  await expect(report).toBeVisible();
  await expect(report.locator("pre")).toContainText("record: off");
  await report.getByRole("button", { name: "Close" }).click();
  await runCommand(page, "event record on or off");
  await expect(answer(page)).toContainText("The event record is on");
  await runCommand(page, "follow the link");
  await runCommand(page, "save a report");
  const text = (await report.locator("pre").textContent()) ?? "";
  expect(text).toContain("command name=link.follow done=false");
  expect(text).toContain("message kind=answer");
  expect(text).toContain("opened mode=quick-open");
  expect(text).not.toContain("private");
  expect(text).not.toContain("msg-record");
  // saved as a file, as it was shown (a download: the browser's)
  const download = page.waitForEvent("download");
  await report.getByRole("button", { name: "Save as a file" }).click();
  const d = await download;
  expect(d.suggestedFilename()).toMatch(/^panda-report-\d{4}-\d\d-\d\dT\d\d-\d\d-\d\d\.txt$/);
  // a note opened is "note 1", and the record stays on across a reload
  await page.reload();
  await expect(page.locator("#file")).toContainText("msg-record");
  await page.locator(".cm-content").click();
  await runCommand(page, "save a report");
  const again = (await report.locator("pre").textContent()) ?? "";
  expect(again).toContain("note opened=note 1");
  expect(again).not.toContain("msg-record");
  await report.getByRole("button", { name: "Close" }).click();
  // off again: forgotten
  await runCommand(page, "event record on or off");
  await expect(answer(page)).toContainText("is off");
});

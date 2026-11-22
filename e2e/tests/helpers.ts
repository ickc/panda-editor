// What the tests share: the vault on disk, opening a document, the
// editor's text.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page, type TestInfo } from "@playwright/test";

export const vault = process.env.PANDA_VAULT ?? "";
export const server = new URL(process.env.PANDA_URL ?? "http://invalid");

/** A file name of this test and this browser, so that the tests, which run
 * at once in three browsers against one vault, never share a file. */
export function docName(info: TestInfo, stem: string): string {
  return `t/${info.project.name}-${stem}.md`;
}

export function writeDoc(name: string, content: string | Uint8Array): void {
  const file = path.join(vault, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
}

export function readDoc(name: string): Buffer {
  return fs.readFileSync(path.join(vault, name));
}

/** Waits until the file holds exactly `expected`. */
export async function expectOnDisk(name: string, expected: string | Uint8Array): Promise<void> {
  const want = Buffer.from(expected);
  await expect
    .poll(() => readDoc(name).toString("hex"), { message: `${name} on disk` })
    .toBe(want.toString("hex"));
}

/** The editor's text: its lines (all drawn, for the tests' short
 * documents), joined by line breaks. */
export async function editorText(page: Page): Promise<string> {
  const lines = await page.locator(".cm-content .cm-line").allTextContents();
  return lines.join("\n");
}

/** Opens a document by its address and waits for its text. */
export async function openDoc(page: Page, name: string, text: string): Promise<void> {
  await page.goto("/#" + name.split("/").map(encodeURIComponent).join("/"));
  await expect.poll(() => editorText(page), { message: "the editor's text" }).toBe(text);
  await expect(page.locator("#status")).toContainText(/saved|editing/);
}

/** Puts the cursor at the end of the document. */
export async function toEnd(page: Page): Promise<void> {
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
}

export async function toStart(page: Page): Promise<void> {
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+Home");
}

export const preview = (page: Page) => page.frameLocator("#preview");

// What the tests share: the library on disk, opening a document, the
// editor's text.

import * as fs from "node:fs";
import * as path from "node:path";

import { test as base, type Browser, type BrowserContext, type BrowserContextOptions, expect, type Locator, type Page, type TestInfo } from "@playwright/test";

import { type FocusRule, withFocusRule } from "./focusrule";

/** A new browser hides markup (main.ts), and these tests read the editor's
 * lines as typed: their browsers remember the switch as "shown", as a
 * person's does who turned it off. (hidden.spec.ts, whose subject the
 * switch is, uses Playwright's own `test`.) */
function remembersMarkupShown(): void {
  try {
    if (localStorage.getItem("panda:markup") === null) localStorage.setItem("panda:markup", "shown");
  } catch {
    // a page without storage (about:blank, or a test that refuses it)
  }
}

/** Playwright's `test`, its browsers moving the focus on a click as the
 * project's platform does (`focusRule`, focusrule.ts: macOS's rule in the
 * WebKit projects). For the tests whose subject is the markup switch
 * (hidden.spec.ts) and those that need no switch (drawn, the soak, the
 * screenshots); the others use `test`. */
export const pageTest = base.extend<{ focusRule: FocusRule }>({
  focusRule: ["native", { option: true }],
  context: async ({ context, focusRule }, use) => {
    await withFocusRule(context, focusRule);
    await use(context);
  },
});

/** `pageTest`, in a browser that shows markup. */
export const test = pageTest.extend({
  context: async ({ context }, use) => {
    await context.addInitScript(remembersMarkupShown);
    await use(context);
  },
});

/** A browser of the project's platform (`pageTest`), made inside a test:
 * the focus rule of the project the test runs in. */
export async function bareContext(browser: Browser, options: BrowserContextOptions = {}): Promise<BrowserContext> {
  const context = await browser.newContext(options);
  const rule = (pageTest.info().project.use as { focusRule?: FocusRule }).focusRule ?? "native";
  await withFocusRule(context, rule);
  return context;
}

/** One more browser for a test (another person's), showing markup too. */
export async function newContext(browser: Browser, options: BrowserContextOptions = {}): Promise<BrowserContext> {
  const context = await bareContext(browser, options);
  await context.addInitScript(remembersMarkupShown);
  return context;
}

export const library = process.env.PANDA_LIBRARY ?? "";
export const server = new URL(process.env.PANDA_URL ?? "http://invalid");

/** A file name of this test and this browser, so that the tests, which run
 * at once in three browsers against one library, never share a file. */
export function docName(info: TestInfo, stem: string): string {
  return `t/${info.project.name}-${stem}.md`;
}

export function writeDoc(name: string, content: string | Uint8Array): void {
  const file = path.join(library, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content);
}

export function readDoc(name: string): Buffer {
  return fs.readFileSync(path.join(library, name));
}

/** Waits until the file holds exactly `expected` (it may not exist yet:
 * a poll whose function throws is not tried again). */
export async function expectOnDisk(name: string, expected: string | Uint8Array): Promise<void> {
  const want = Buffer.from(expected);
  await expect
    .poll(() => (fs.existsSync(path.join(library, name)) ? readDoc(name).toString("hex") : "missing"), {
      message: `${name} on disk`,
    })
    .toBe(want.toString("hex"));
}

/** The editor's text: its lines (all drawn, for the tests' short
 * documents), joined by line breaks. */
export async function editorText(page: Page): Promise<string> {
  const lines = await page.locator(".cm-content .cm-line").allTextContents();
  return lines.join("\n");
}

/** The address of a document. */
export function hrefOf(name: string): string {
  return "/#" + name.split("/").map(encodeURIComponent).join("/");
}

/** Opens a document by its address and waits for its text. */
export async function openDoc(page: Page, name: string, text: string): Promise<void> {
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page), { message: "the editor's text" }).toBe(text);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

/** Waits for the status line's state (status.ts). */
export async function expectState(page: Page, state: string): Promise<void> {
  await expect(page.locator("#status")).toHaveAttribute("data-state", state);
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

/** The editor's whole text, drawn or not (read through CodeMirror's
 * view). */
export function editorDoc(page: Page): Promise<string> {
  return page.evaluate(() => {
    type View = { state: { doc: { toString: () => string } } };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    return content?.cmTile?.root?.view?.state.doc.toString() ?? "";
  });
}

/** The editor's cursor: its line's text, whether that line is in the
 * editor's visible area, and whether the editor has the focus (read
 * through CodeMirror's view). */
export function editorCursor(page: Page): Promise<{ line: string; inView: boolean; focused: boolean }> {
  return page.evaluate(() => {
    type View = {
      state: { selection: { main: { head: number } }; doc: { lineAt: (p: number) => { text: string } } };
      hasFocus: boolean;
      coordsAtPos: (p: number) => { top: number; bottom: number } | null;
      scrollDOM: HTMLElement;
    };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const view = content.cmTile!.root!.view!;
    const head = view.state.selection.main.head;
    const at = view.coordsAtPos(head);
    const box = view.scrollDOM.getBoundingClientRect();
    return {
      line: view.state.doc.lineAt(head).text,
      inView: at !== null && at.top >= box.top - 1 && at.bottom <= box.bottom + 1,
      focused: view.hasFocus,
    };
  });
}

/** A menu's item (menu.ts) by the beginning of its words. */
export function menuItem(page: Page, words: string): Locator {
  const start = words.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return page.locator('.pd-menu [role^="menuitem"]', { hasText: new RegExp(`^${start}`) });
}

/** Chooses `words` in Panda's menu, which the mark opens: the preview
 * ("Hide preview", "Show preview"), the right sidebar's panels ("Contents", "History", "Right
 * sidebar"), the view's switches
 * ("Hide markup", "Reading follows writing"), "Every command…". */
export async function fromMenu(page: Page, words: string): Promise<void> {
  await page.locator("#mark").click();
  await expect(page.getByRole("menu", { name: "Panda" })).toBeVisible();
  await menuItem(page, words).click();
  await expect(page.locator(".pd-menu")).toHaveCount(0);
}

/** The tree's menu's words for each action (fileops.ts). */
const ACTIONS: Record<string, string> = {
  note: "New note",
  folder: "New folder",
  rename: "Rename…",
  move: "Move…",
  duplicate: "Duplicate",
  remove: "Remove…",
  removed: "Removed, renamed…",
};

/** An action on notes and folders (fileops.ts): "note" under the tree,
 * the others in the tree's menu, which "⋯" opens. */
export function fileAction(page: Page, name: string): { click: () => Promise<void> } {
  return {
    click: async () => {
      if (name === "note") return page.locator('#file-actions button[data-action="note"]').click();
      await page.locator("#file-more").click();
      await expect(page.getByRole("menu", { name: /^Notes and folders/ })).toBeVisible();
      await menuItem(page, ACTIONS[name]!).click();
    },
  };
}

/** A target's height once it is drawn, to the pixel: an engine may give a
 * hair under the whole number while a drawer settles, and the tree is
 * drawn again whenever another test makes a note (no box for a moment). */
export async function heightOf(target: Locator): Promise<number> {
  let height = 0;
  await expect
    .poll(async () => {
      height = Math.round((await target.boundingBox())?.height ?? 0);
      return height;
    })
    .toBeGreaterThan(0);
  return height;
}

/** Types `chars` one at a time after `before` (the paragraph's text so
 * far, cursor already at its end) and returns, for each key, the time
 * from the key's event to the moment the preview shows it, typeset (no
 * formula left untypeset), measured in the page. */
export async function timeKeys(page: Page, before: string, chars: string): Promise<number[]> {
  await page.evaluate(() => {
    const w = window as unknown as { probe: { key: number; times: number[]; want: string } };
    w.probe = { key: 0, times: [], want: "" };
    document.addEventListener("keydown", (e) => (w.probe.key = e.timeStamp), true);
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    new MutationObserver(() => {
      const p = w.probe;
      if (
        p.want &&
        d.body.textContent?.includes(p.want) &&
        d.querySelector("span.math.math-pending") === null
      ) {
        p.times.push(performance.now() - p.key);
        p.want = "";
      }
    }).observe(d.body, { childList: true, subtree: true, characterData: true });
  });
  const f = preview(page);
  let typed = before;
  for (const c of chars) {
    typed += c;
    await page.evaluate((want) => {
      (window as unknown as { probe: { want: string } }).probe.want = want;
    }, typed);
    await page.keyboard.type(c);
    await expect(f.locator("p", { hasText: typed })).toHaveCount(1);
    await expect
      .poll(() => page.evaluate(() => (window as unknown as { probe: { want: string } }).probe.want))
      .toBe("");
  }
  return page.evaluate(() => (window as unknown as { probe: { times: number[] } }).probe.times);
}

/** The median and the largest of some times, rounded, for an annotation. */
export function summary(times: number[]): string {
  const sorted = [...times].sort((a, b) => a - b);
  return JSON.stringify({
    median: Math.round(sorted[Math.floor(sorted.length / 2)]!),
    max: Math.round(sorted[sorted.length - 1]!),
    all: times.map(Math.round),
  });
}

/** A table as the core reads it (the protocol's `read`). */
export interface TableRead {
  kind: "grid" | "pipe";
  columns: { align: string }[];
  parts: { kind: string; rows: number }[];
  rows: number;
  cells: { row: number; col: number; rows: number; cols: number; text: string }[];
  caption?: { text: string; before: boolean };
}

/** The core's reading of a table of a note (the first, or the one at the
 * first `near` of its text): pandadown's table model, asked by a page of
 * its own over the protocol (the tables' tests' judge of "a table with
 * these cells"); a string when there is none, with the note's text. */
export async function tableRead(page: Page, name: string, near = "+"): Promise<TableRead | string> {
  const probe = await page.context().newPage();
  try {
    await probe.goto("/healthz");
    return await probe.evaluate(async ([path, near]) => {
      const ws = new WebSocket(`ws://${location.host}/ws`);
      const answers = new Map<number, (m: Record<string, unknown>) => void>();
      ws.onmessage = (m) => {
        const msg = JSON.parse(String(m.data)) as Record<string, unknown>;
        if (typeof msg.id === "number") answers.get(msg.id)?.(msg);
      };
      await new Promise((r) => (ws.onopen = r));
      let id = 0;
      const ask = (r: Record<string, unknown>) =>
        new Promise<Record<string, unknown>>((resolve) => {
          answers.set(++id, resolve);
          ws.send(JSON.stringify({ ...r, id }));
        });
      await ask({ t: "hello", protocol: 0, client: "judge" });
      const opened = (await ask({ t: "open", path })) as { version: number; text: string };
      const at = opened.text.indexOf(near);
      const read = (await ask({ t: "table", path, version: opened.version, at, op: { do: "read" } })) as {
        table?: TableRead;
        message?: string;
      };
      ws.close();
      if (read.table === undefined) return `no table: ${read.message ?? ""}\n${opened.text}`;
      return read.table;
    }, [name, near] as const);
  } finally {
    await probe.close();
  }
}

/** The cells' texts of a table as the core reads it, in reading order
 * (`tableRead`). */
export async function tableCells(page: Page, name: string, near = "+"): Promise<string[]> {
  const t = await tableRead(page, name, near);
  if (typeof t === "string") return t.split("\n", 2);
  return t.cells.map((c) => c.text);
}

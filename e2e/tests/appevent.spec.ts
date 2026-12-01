// What the macOS application tells the page (DESIGN, "Tabs inside one
// page"; ui/src/appevent.ts): the one line it evaluates in the page,
// as `panda_server::shell::to_page` makes it (its Rust test holds the
// same text), and the line's value, which is all the application reads:
// whether the page left what was asked (true: Close Tab with no tab open,
// so the window closes) or did it (false: the last tab closes too, the
// window staying, empty). A path is a JSON string,
// whatever its name holds.
//
// APP_MEASURE=1 runs the measurement by hand behind the Drafts rule's idle
// time (`shell::DRAFT_IDLE`): how long the server goes without a page
// following its notes when the page is loaded again and when its
// connection is made again (recorded, not asserted).

import { expect, type Page, type WebSocketRoute } from "@playwright/test";

import { editorCursor, hrefOf, summary, test, writeDoc } from "./helpers";

const WIDE = { width: 1280, height: 800 };

/** The application's line for `detail` (shell.rs's `to_page`). */
function told(detail: object): string {
  const json = JSON.stringify(detail).replace(/\u2028/g, "\\u2028").replace(/\u2029/g, "\\u2029");
  return `!!window.dispatchEvent(new CustomEvent("panda-app", { detail: ${json}, cancelable: true }))`;
}

/** Evaluates the line in the page, as the application does: its value. */
function tell(page: Page, detail: object): Promise<boolean> {
  return page.evaluate(told(detail)) as Promise<boolean>;
}

/** The note shown: its tab's, as the window's title says it. */
async function shows(page: Page, name: string): Promise<void> {
  await expect(page).toHaveTitle(`${name} · Panda`);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

function notes(dir: string, names: string[]): string[] {
  return names.map((n) => {
    const p = `${dir}/${n}.md`;
    writeDoc(p, `# ${n}\n\nThe note ${n}.\n`);
    return p;
  });
}

test("the application's line: a note opened in a new tab with the cursor in it, New Tab, Close Tab, the last tab closed, then left, nothing else done", async ({ page }, info) => {
  const dir = `t/${info.project.name}-app-event`;
  const [a, b] = notes(dir, ["a", "b"]);
  // a name that would end a string if it were spliced as code (a
  // backslash and a line separator, which the core refuses in a path or
  // the title changes, are shell.rs's test's)
  const odd = `${dir}/it's "odd"); alert(1); \`\${x}\`.md`;
  writeDoc(odd, "# odd\n");
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(a!));
  await shows(page, a!);
  // done: the line's value is false
  expect(await tell(page, { open: b })).toBe(false);
  await shows(page, b!);
  await expect.poll(async () => (await editorCursor(page)).focused).toBe(true);
  expect(await tell(page, { open: odd })).toBe(false);
  await shows(page, odd);
  // a note open already: its tab shows
  expect(await tell(page, { open: a })).toBe(false);
  await shows(page, a!);
  // Close Tab: the tab shown closes, the one on its right shows (a, b, odd)
  expect(await tell(page, { command: "tab.close" })).toBe(false);
  await shows(page, b!);
  expect(await tell(page, { command: "tab.close" })).toBe(false);
  await shows(page, odd);
  // the last tab: closed too, the window empty
  expect(await tell(page, { command: "tab.close" })).toBe(false);
  await expect(page).toHaveTitle("Panda");
  await expect(page.locator(".cm-content")).toHaveCount(0);
  // no tab: left (the application then closes the window)
  expect(await tell(page, { command: "tab.close" })).toBe(true);
  await expect(page).toHaveTitle("Panda");
  // New Tab: quick open, its choice in a new tab
  expect(await tell(page, { command: "tab.new" })).toBe(false);
  const dialog = page.getByRole("dialog", { name: "Open a file in a new tab" });
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  // anything outside the vocabulary: left, and nothing done
  for (const d of [{ command: "note.remove" }, { command: "tab.next" }, { command: "tab.close", open: a }, { open: "" }, { open: "a\nb.md" }, { path: a }, {}]) {
    expect(await tell(page, d), JSON.stringify(d)).toBe(true);
  }
  await expect(page).toHaveTitle("Panda");
  await expect(dialog).toBeHidden();
  // a note asked for from outside, with no tab: its tab, the cursor in it
  expect(await tell(page, { open: a })).toBe(false);
  await shows(page, a!);
  await expect.poll(async () => (await editorCursor(page)).focused).toBe(true);
  // the value is a boolean whatever a script of the page put in
  // dispatchEvent's place (the web view's answer is read as JSON)
  await page.evaluate(() => {
    window.dispatchEvent = (() => new Date()) as unknown as typeof window.dispatchEvent;
  });
  expect(await page.evaluate(told({ command: "tab.close" }))).toBe(true);
});

test("by hand: how long the server goes without a page following its notes, at a reload and at a reconnection", async ({ page }, info) => {
  test.skip(!process.env["APP_MEASURE"], "a measurement, run by hand: APP_MEASURE=1 scripts/e2e --project webkit tests/appevent.spec.ts");
  test.setTimeout(300_000);
  const TABS = 10;
  const names = notes(
    `t/${info.project.name}-app-measure`,
    Array.from({ length: TABS }, (_, i) => `n${i}`),
  );
  // the page's WebSocket passed through: when the page's connection closed
  // (as the server sees it), when each `open` went out
  let closed = 0;
  const opens: number[] = [];
  const live: WebSocketRoute[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      if (typeof m === "string" && m.includes('"t":"open"')) opens.push(Date.now());
      server.send(m);
    });
    server.onMessage((m) => ws.send(m));
    ws.onClose(() => {
      closed = Date.now();
      void server.close();
    });
    live.push(ws);
  });
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(names[0]!));
  await shows(page, names[0]!);
  for (const n of names.slice(1)) {
    expect(await tell(page, { open: n })).toBe(false);
    await shows(page, n);
  }
  const first: number[] = [];
  const all: number[] = [];
  const firstAgain: number[] = [];
  const allAgain: number[] = [];
  for (let i = 0; i < 5; i++) {
    opens.length = 0;
    closed = 0;
    await page.reload();
    await expect.poll(() => opens.length, { timeout: 20_000 }).toBeGreaterThanOrEqual(TABS);
    expect(closed).toBeGreaterThan(0);
    first.push(opens[0]! - closed);
    all.push(opens[TABS - 1]! - closed);
    await shows(page, names[TABS - 1]!);
  }
  for (let i = 0; i < 5; i++) {
    opens.length = 0;
    const at = Date.now();
    for (const ws of live.splice(0)) await ws.close();
    await expect.poll(() => opens.length, { timeout: 20_000 }).toBeGreaterThanOrEqual(TABS);
    firstAgain.push(opens[0]! - at);
    allAgain.push(opens[TABS - 1]! - at);
    await expect(page.locator("#status")).toHaveAttribute("data-state", /saved/);
  }
  const said = [
    `${info.project.name}, ${TABS} tabs`,
    `reload, the closed connection to the first open: ${summary(first)}`,
    `reload, to the last open: ${summary(all)}`,
    `reconnection, the closed connection to the first open: ${summary(firstAgain)}`,
    `reconnection, to the last open: ${summary(allAgain)}`,
  ].join("\n");
  console.log(said);
  info.annotations.push({ type: "measure", description: said });
});

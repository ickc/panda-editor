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

import fs from "node:fs";

import { expect, type Page, type WebSocketRoute } from "@playwright/test";

import { editorCursor, editorDoc, hrefOf, newContext, openDoc, summary, test, toEnd, writeDoc } from "./helpers";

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
  for (const d of [{ command: "note.remove" }, { command: "tab.move_left" }, { command: "tab.close", open: a }, { open: "" }, { open: "a\nb.md" }, { path: a }, {}]) {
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

/** An item of the menu bar's table (ui/src/menus.json). */
interface MenuItem {
  command?: string;
  title?: string;
  key?: string;
  items?: (MenuItem | string)[];
}

/** The page's commands of the menu bar's table, with their keys. */
function menuCommands(): { command: string; title: string; key?: string }[] {
  const table = JSON.parse(fs.readFileSync(new URL("../../ui/src/menus.json", import.meta.url), "utf8")) as { menus: { items: (MenuItem | string)[] }[] };
  const walk = (items: (MenuItem | string)[]): { command: string; title: string; key?: string }[] =>
    items.flatMap((i) => (typeof i === "string" ? [] : [...(i.command === undefined ? [] : [{ command: i.command, title: i.title!, ...(i.key === undefined ? {} : { key: i.key }) }]), ...walk(i.items ?? [])]));
  return table.menus.flatMap((m) => walk(m.items));
}

/** A key of keymap.json (`secondary-shift-p`) as the command list shows
 * it on an Apple keyboard (keys.ts's `shownKeys`: `Shift-Cmd-P`). */
function shownOnAMac(key: string): string {
  const parts = key.split("-");
  const name = parts.pop()!;
  const has = (m: string) => parts.includes(m);
  const cmd = has("secondary") || has("cmd");
  const mods = [has("ctrl") ? "Ctrl" : "", has("alt") ? "Option" : "", has("shift") ? "Shift" : "", cmd ? "Cmd" : ""].filter((m) => m !== "");
  return [...mods, name.length === 1 ? name.toUpperCase() : name[0]!.toUpperCase() + name.slice(1)].join("-");
}

test("the menus' commands: each one the page has, taken when the application asks for it, its key the one a Mac has by default, a tab key left with one tab", async ({ browser }, info) => {
  const dir = `t/${info.project.name}-app-menus`;
  const name = `${dir}/m.md`;
  writeDoc(name, "# m\n\nsome words\n");
  const context = await newContext(browser);
  await context.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "MacIntel" }));
  const page = await context.newPage();
  await page.setViewportSize(WIDE);
  await openDoc(page, name, "# m\n\nsome words\n");
  await expect(page.locator("html")).toHaveAttribute("data-keyboard", "apple");
  const items = menuCommands();
  expect(items.length).toBeGreaterThan(30);
  // the command list's keys, by command (each row's `data-path` is its name)
  const commandList = async (): Promise<Map<string, string>> => {
    expect(await tell(page, { command: "commands.show" })).toBe(false);
    const list = page.getByRole("dialog", { name: "Run a command" });
    await expect(list).toBeVisible();
    const rows = await list.locator("li[data-path]").evaluateAll((lis) => lis.map((li) => [(li as HTMLElement).dataset["path"]!, li.querySelector(".keys")?.textContent ?? ""] as [string, string]));
    await page.keyboard.press("Escape");
    await expect(list).toBeHidden();
    return new Map<string, string>(rows);
  };
  const listed = await commandList();
  // (the application's own block gives Cmd-Shift-T to tab.reopen and Cmd-R
  // to view.refresh, which a browser keeps for itself: shell.rs's test
  // checks those)
  const applicationsKeys = new Set(["tab.reopen", "view.refresh"]);
  // (the library switcher is offered only with an application around the
  // server, which this page's has not: switcher.spec.ts runs it, with its
  // key, Ctrl-R, the application's block's)
  const hosted = new Set(["library.switch"]);
  // (and Reopen Closed Tab, with no tab closed yet, Undo and Redo with no
  // step yet: what cannot act is not listed, as a Mac's menu greys it:
  // DESIGN, "Menus that say their state"; menustate.spec.ts; their keys
  // are the next test's)
  const cannotActYet = new Set(["tab.reopen", "edit.undo", "edit.redo"]);
  for (const { command, key } of items) {
    if (hosted.has(command)) {
      expect(listed.has(command), `${command} is offered with no application around the server`).toBe(false);
      continue;
    }
    const shown = (listed.get(command) ?? "").split(", ")[0] ?? "";
    if (key === undefined) expect(shown, `${command} has a key by default: it belongs beside its item`).toBe("");
    else if (!applicationsKeys.has(command) && !(cannotActYet.has(command) && !listed.has(command))) expect(shown, `${command}'s key in the menu`).toBe(shownOnAMac(key));
  }
  // each command of the menus is the page's: in its command list (which
  // lists every command the page has for a note)... (not each run here:
  // the files' would change the library every test's page shows)
  // (Show as Document and Show Whitespace are the list's only while the
  // note is shown as text, where Show as Text is not: "Kinds and views")
  const inTextView = new Set(["view.show_document", "view.whitespace"]);
  // (the Site view's switch is the list's only in a para site, with a
  // build that has it: siteview.spec.ts)
  inTextView.add("view.site");
  for (const { command } of items) if (!inTextView.has(command) && !hosted.has(command) && !cannotActYet.has(command)) expect(listed.has(command), `${command} is no command of the page's`).toBe(true);
  expect(await tell(page, { command: "view.show_text" })).toBe(false);
  const ofTheView = async () => [...(await commandList()).keys()].filter((c) => c === "view.show_text" || inTextView.has(c)).sort();
  await expect.poll(ofTheView).toEqual(["view.show_document", "view.whitespace"]);
  expect(await tell(page, { command: "view.show_document" })).toBe(false);
  await expect.poll(ofTheView).toEqual(["view.show_text"]);
  // ...and taken when the application asks for it (the line's value
  // false), run as from the command list
  expect(await tell(page, { command: "find.open" })).toBe(false);
  await expect(page.locator(".cm-search")).toBeVisible();
  await page.keyboard.press("Escape");
  const preview = page.locator("#preview");
  const shown = await preview.isVisible();
  expect(await tell(page, { command: "view.preview" })).toBe(false);
  await expect(preview).toBeVisible({ visible: !shown });
  expect(await tell(page, { command: "view.preview" })).toBe(false);
  await expect(preview).toBeVisible({ visible: shown });
  // one that cannot act says so, as from the command list
  expect(await tell(page, { command: "tab.keep" })).toBe(false);
  expect(await tell(page, { command: "tab.keep" })).toBe(false);
  await expect(page.locator('#notice [data-kind="answer"]')).toContainText("kept open already");
  // Ctrl-Tab and Ctrl-Shift-Tab, which the application takes before the
  // web view: left with one file tab (macOS's next tab then shows the
  // next library), done with two
  expect(await tell(page, { command: "tab.next" })).toBe(true);
  expect(await tell(page, { command: "tab.previous" })).toBe(true);
  const other = `${dir}/n.md`;
  writeDoc(other, "# n\n");
  expect(await tell(page, { open: other })).toBe(false);
  await shows(page, other);
  expect(await tell(page, { command: "tab.next" })).toBe(false);
  await shows(page, name);
  expect(await tell(page, { command: "tab.previous" })).toBe(false);
  await shows(page, other);
  // a name outside the table is still left alone
  expect(await tell(page, { command: "files.removed" })).toBe(true);
  expect(await tell(page, { command: "debug.record" })).toBe(true);
  await context.close();
});

test("Edit > Undo and Redo as the Mac's menu sends them: what Cmd-Z and Shift-Cmd-Z do, after typing, a command, a paste written as Markdown, an undo by the key; left in a field", async ({ browser }, info) => {
  const name = `t/${info.project.name}-app-undo/u.md`;
  const NOTE = "# u\n\nwords\n";
  writeDoc(name, NOTE);
  const context = await newContext(browser);
  await context.addInitScript(() => Object.defineProperty(navigator, "platform", { get: () => "MacIntel" }));
  const page = await context.newPage();
  await page.setViewportSize(WIDE);
  await openDoc(page, name, NOTE);
  await expect(page.locator("html")).toHaveAttribute("data-keyboard", "apple");
  // Undo and Redo in the command list with Cmd-Z and Shift-Cmd-Z, the
  // menus' keys, once there is a step each way
  await toEnd(page);
  await page.keyboard.type("more");
  expect(await tell(page, { command: "edit.undo" })).toBe(false);
  await expect.poll(() => editorDoc(page)).toBe(NOTE);
  expect(await tell(page, { command: "commands.show" })).toBe(false);
  const list = page.getByRole("dialog", { name: "Run a command" });
  await expect(list.locator('li[data-path="edit.redo"] .keys')).toHaveText(shownOnAMac("secondary-shift-z"));
  await page.keyboard.press("Escape");
  await expect(list).toBeHidden();
  // typed, then Edit > Redo and Undo: taken (the line's value false)
  expect(await tell(page, { command: "edit.redo" })).toBe(false);
  await expect.poll(() => editorDoc(page)).toBe(`${NOTE}more`);
  // a command (Heading 2 on the line), then Edit > Undo
  expect(await tell(page, { command: "format.heading_2" })).toBe(false);
  await expect.poll(() => editorDoc(page)).toBe(`${NOTE}## more`);
  expect(await tell(page, { command: "edit.undo" })).toBe(false);
  await expect.poll(() => editorDoc(page)).toBe(`${NOTE}more`);
  // a paste of HTML written as Markdown, then Edit > Undo: the plain
  // text, as Cmd-Z gives it (DESIGN, "Paste")
  await page.evaluate(() => {
    const dt = new DataTransfer();
    dt.setData("text/html", "<p> and <b>bold</b></p>");
    dt.setData("text/plain", " and bold");
    let e: Event;
    try {
      e = new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true });
      if ((e as ClipboardEvent).clipboardData?.getData("text/html") === "") throw new Error();
    } catch {
      e = new Event("paste", { bubbles: true, cancelable: true });
      Object.defineProperty(e, "clipboardData", { value: dt });
    }
    document.querySelector(".cm-content")!.dispatchEvent(e);
  });
  await expect.poll(() => editorDoc(page)).toContain("**bold**");
  expect(await tell(page, { command: "edit.undo" })).toBe(false);
  await expect.poll(() => editorDoc(page)).toBe(`${NOTE}more and bold`);
  // an undo by the key, then Edit > Redo
  await page.keyboard.press("Meta+z");
  await expect.poll(() => editorDoc(page)).toBe(`${NOTE}more`);
  expect(await tell(page, { command: "edit.redo" })).toBe(false);
  await expect.poll(() => editorDoc(page)).toBe(`${NOTE}more and bold`);
  // in a field (the find panel's): left, for the web view's own list (the
  // application then sends macOS's undo:), the note untouched
  expect(await tell(page, { command: "find.open" })).toBe(false);
  const field = page.locator(".cm-search input[name=search]");
  await expect(field).toBeFocused();
  await page.keyboard.type("word");
  expect(await tell(page, { command: "edit.undo" })).toBe(true);
  expect(await tell(page, { command: "edit.redo" })).toBe(true);
  expect(await editorDoc(page)).toBe(`${NOTE}more and bold`);
  // WebKit's own undo there, when its list holds typing of the text's
  // (seen on the Mac): its `historyUndo` at the text is dropped while
  // the focus is elsewhere, taken in the text
  const webkitsUndo = () =>
    page.evaluate(() => document.querySelector(".cm-content")!.dispatchEvent(new InputEvent("beforeinput", { inputType: "historyUndo", bubbles: true, cancelable: true })));
  expect(await webkitsUndo()).toBe(false);
  expect(await editorDoc(page)).toBe(`${NOTE}more and bold`);
  await page.keyboard.press("Escape");
  await expect.poll(async () => (await editorCursor(page)).focused).toBe(true);
  await webkitsUndo();
  await expect.poll(() => editorDoc(page)).toBe(`${NOTE}more`);
  await context.close();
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

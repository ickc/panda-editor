// A library's tabs back at a fresh page (DESIGN, "Tabs inside one page", a
// relaunch; memory.rs's `tabs`, memory.ts, main.ts): the core remembers
// the library's open tabs, and a page with nothing in its browser tab's own
// storage (a relaunch of the application, a new window, a new browser
// tab: here, a new browser) opens them again, the one shown first, the
// others behind it, each of its kind; files gone meanwhile are left out
// in silence; every tab closed opens the window empty; a reload keeps its
// own list; two pages of one library write the same list, the last to
// change its tabs wins.
//
// Each project has a server of its own that keeps what the page remembers
// (scripts/e2e: PANDA_RELAUNCH/PROJECT): the list is the library's, for
// every page of its server, so the tests of a project run in order.

import * as fs from "node:fs";
import * as path from "node:path";

import { type Browser, expect, type Page, type WebSocketRoute } from "@playwright/test";

import { newContext, test } from "./helpers";

const RELAUNCH = process.env.PANDA_RELAUNCH ?? "";
const MEASURE = process.env.RELAUNCH_MEASURE === "1";
const WIDE = { viewport: { width: 1280, height: 800 } };

test.describe.configure({ mode: "serial" });

/** The project's own server and its library on disk. */
function own(project: string): { url: string; library: string; dir: string } {
  const dir = path.join(RELAUNCH, project);
  return { url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(), library: path.join(dir, "library"), dir };
}

function notes(project: string, names: string[]): void {
  for (const n of names) {
    const file = path.join(own(project).library, n);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, `# ${path.basename(n, ".md")}\n\nThe note ${n}.\n`);
  }
}

const href = (name: string) => "#" + name.split("/").map(encodeURIComponent).join("/");

/** What the core remembers of the library (its `hello`), or, with
 * `remember`, those values told to it first. */
async function core(page: Page, url: string, remember: Record<string, string> = {}): Promise<Record<string, string>> {
  return page.evaluate(
    async ([ws, values]) => {
      const socket = new WebSocket(ws);
      const answers: ((m: Record<string, unknown>) => void)[] = [];
      socket.onmessage = (m) => answers.shift()?.(JSON.parse(String(m.data)) as Record<string, unknown>);
      const ask = (req: object) => new Promise<Record<string, unknown>>((r) => (answers.push(r), socket.send(JSON.stringify(req))));
      await new Promise((r) => (socket.onopen = r));
      let id = 1;
      await ask({ t: "hello", id: id++, protocol: 0, client: "probe" });
      for (const [key, value] of Object.entries(values)) await ask({ t: "remember", id: id++, key, value });
      const hello = await ask({ t: "hello", id: id++, protocol: 0, client: "probe" });
      socket.close();
      return hello["memory"] as Record<string, string>;
    },
    [`${url.replace(/^http/, "ws")}/ws`, remember] as const,
  );
}

/** The tabs the core remembers, as the page wrote them. */
async function remembered(page: Page, url: string): Promise<unknown> {
  const v = (await core(page, url))["tabs"];
  return v === undefined ? null : JSON.parse(v);
}

const list = (paths: string[], current: string, temporary = "") => ({ paths, current, temporary });

/** A new browser whose storage is empty (a relaunch, a new window), on the
 * library's page with nothing else remembered of a test before: no tabs,
 * no last note. */
async function fresh(browser: Browser): Promise<Page> {
  const context = await newContext(browser, WIDE);
  return context.newPage();
}
async function forget(browser: Browser, url: string): Promise<void> {
  const page = await fresh(browser);
  await page.goto(`${url}/healthz`);
  await core(page, url, { tabs: JSON.stringify(list([], "")), last: "" });
  await page.context().close();
}

async function shows(page: Page, name: string): Promise<void> {
  await expect(page).toHaveTitle(`${name} · Panda`);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

/** The strip's tabs: their paths, "(temporary)" after the temporary one. */
function strip(page: Page): Promise<string[]> {
  return page
    .locator("#strip [role=tab]")
    .evaluateAll((es) => es.map((e) => `${(e as HTMLElement).dataset["path"] ?? ""}${e.hasAttribute("data-temporary") ? " (temporary)" : ""}`));
}

async function run(page: Page, name: string): Promise<void> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(name);
  await expect(dialog.locator(`[role=option][data-path="${name}"]`)).toBeVisible();
  await dialog.locator(`[role=option][data-path="${name}"]`).click();
  await expect(dialog).toBeHidden();
}

async function inNewTab(page: Page, name: string): Promise<void> {
  const m = (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
  await page.keyboard.press(`${m}+p`);
  const dialog = page.locator("#quick-open");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(name);
  await expect(dialog.locator("[role=option]").first()).toHaveAttribute("data-path", name);
  await page.keyboard.press(`${m}+Enter`);
  await expect(dialog).toBeHidden();
  await shows(page, name);
}

test.beforeEach(({ browserName }, info) => {
  test.skip(RELAUNCH === "", "no relaunch servers (scripts/e2e starts them)");
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), `not in ${browserName}'s project ${info.project.name}`);
  test.skip(MEASURE !== info.title.startsWith("by hand"), MEASURE ? "measuring only" : "by hand (RELAUNCH_MEASURE=1)");
});

test("a fresh page opens the library's tabs again: their order, the one shown, the temporary one", async ({ browser }, info) => {
  const { url } = own(info.project.name);
  const [a, b, c, d] = ["fresh-a.md", "fresh-b.md", "fresh-c.md", "fresh-d.md"];
  notes(info.project.name, [a, b, c, d]);
  await forget(browser, url);
  const page = await fresh(browser);
  await page.goto(url + "/" + href(a));
  await shows(page, a);
  // typed in: kept open; b in a new tab, c clicked in the files (the
  // temporary tab), then b shown
  await page.locator(".cm-content").click();
  await page.keyboard.press("End");
  await page.keyboard.type(" typed");
  await inNewTab(page, b);
  await page.locator(`#tree [role="treeitem"][data-path="${c}"] > .row`).click();
  await shows(page, c);
  await run(page, "tab.previous");
  await shows(page, b);
  expect(await strip(page)).toEqual([a, b, `${c} (temporary)`]);
  await expect.poll(() => remembered(page, url)).toEqual(list([a, b, c], b, c));
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  await page.context().close();

  // a new browser at the library's address: the tabs as they were left
  const again = await fresh(browser);
  await again.goto(url + "/");
  await shows(again, b);
  await expect.poll(() => strip(again)).toEqual([a, b, `${c} (temporary)`]);
  expect(await again.evaluate(() => location.hash)).toBe(href(b));
  await expect(again.locator(".cm-content")).toContainText("The note fresh-b.md.");
  // the temporary one is still the one a click replaces
  await again.locator(`#tree [role="treeitem"][data-path="${d}"] > .row`).click();
  await shows(again, d);
  expect(await strip(again)).toEqual([a, b, `${d} (temporary)`]);
  await again.context().close();

  // a new browser at a note's address: that note first, the others behind
  const third = await fresh(browser);
  await third.goto(url + "/" + href(a));
  await shows(third, a);
  await expect.poll(() => strip(third)).toEqual([a, b, `${d} (temporary)`]);
  await expect(third.locator(".cm-content")).toContainText("typed");
  await third.context().close();
});

test("files gone meanwhile are left out in silence, the one shown among them", async ({ browser }, info) => {
  const { url, library } = own(info.project.name);
  const [a, b, c] = ["gone-a.md", "gone-b.md", "gone-c.md"];
  notes(info.project.name, [a, b, c]);
  await forget(browser, url);
  const page = await fresh(browser);
  await page.goto(url + "/" + href(a));
  await shows(page, a);
  await inNewTab(page, b);
  await inNewTab(page, c);
  await expect.poll(() => remembered(page, url)).toEqual(list([a, b, c], c, a));
  await page.context().close();
  // the one shown (c) and one behind (b) removed by another program
  fs.rmSync(path.join(library, b));
  fs.rmSync(path.join(library, c));
  const again = await fresh(browser);
  await again.goto(url + "/");
  await shows(again, a);
  await expect(again.locator("#strip")).toBeHidden();
  await expect.poll(() => remembered(again, url)).toEqual(list([a], a, a));
  await expect(again.locator("#notice", { hasText: "could not be opened" })).toHaveCount(0);
  expect(await again.evaluate(() => location.hash)).toBe(href(a));
  await again.context().close();
  // every file gone: the window opens with no note, saying nothing
  fs.rmSync(path.join(library, a));
  const last = await fresh(browser);
  await last.goto(url + "/");
  await expect(last.locator('#tree [role="treeitem"]').first()).toBeVisible();
  await expect(last).toHaveTitle("Panda");
  await expect(last.locator(".cm-content")).toHaveCount(0);
  await expect.poll(() => last.evaluate(() => location.hash)).toBe("");
  await expect(last.locator("#notice", { hasText: "could not be opened" })).toHaveCount(0);
  await last.context().close();
});

test("a note chosen while the remembered one, gone, is still asked for is the one shown", async ({ browser }, info) => {
  const { url, library } = own(info.project.name);
  const [a, b] = ["late-a.md", "late-b.md"];
  notes(info.project.name, [a, b]);
  await forget(browser, url);
  const page = await fresh(browser);
  await page.goto(url + "/" + href(a));
  await shows(page, a);
  await expect.poll(() => remembered(page, url)).toEqual(list([a], a, a));
  await page.context().close();
  fs.rmSync(path.join(library, a));
  // A server slow to say that the remembered note is gone (its first
  // opening after a start): its answer is held until the page has asked
  // for another note, so that it comes while that one is asked for.
  const again = await fresh(browser);
  let asked = false;
  await again.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    const held: (string | Buffer)[] = [];
    ws.onMessage((m) => {
      const req = typeof m === "string" ? (JSON.parse(m) as { t?: string; path?: string }) : {};
      if (req.t === "open" && req.path === b) {
        asked = true;
        for (const h of held.splice(0)) ws.send(h);
      }
      server.send(m);
    });
    server.onMessage((m) => {
      const answer = typeof m === "string" ? (JSON.parse(m) as { t?: string; code?: string }) : {};
      if (!asked && (held.length > 0 || (answer.t === "error" && answer.code === "not-found"))) held.push(m);
      else ws.send(m);
    });
  });
  await again.goto(url + "/");
  await expect.poll(() => again.evaluate(() => location.hash)).toBe(href(a));
  await again.evaluate((h) => {
    location.hash = h;
  }, href(b));
  await shows(again, b);
  expect(asked).toBe(true);
  expect(await again.evaluate(() => location.hash)).toBe(href(b));
  await expect(again.locator("#notice", { hasText: "could not be opened" })).toHaveCount(0);
  await again.context().close();
});

test("every tab closed: a fresh page opens the window empty, with one rule for the list and the last note", async ({ browser }, info) => {
  const { url } = own(info.project.name);
  const [a, b] = ["empty-a.md", "empty-b.md"];
  notes(info.project.name, [a, b]);
  await forget(browser, url);
  const page = await fresh(browser);
  await page.goto(url + "/" + href(a));
  await shows(page, a);
  await inNewTab(page, b);
  await run(page, "tab.close");
  await shows(page, a);
  await run(page, "tab.close");
  await expect(page).toHaveTitle("Panda");
  await expect.poll(async () => [await remembered(page, url), (await core(page, url))["last"]]).toEqual([list([], ""), ""]);
  await page.context().close();
  const again = await fresh(browser);
  await again.goto(url + "/");
  await expect(again.locator('#tree [role="treeitem"]').first()).toBeVisible();
  await expect(again.locator("#status")).toHaveAttribute("data-state", "idle");
  await expect(again).toHaveTitle("Panda");
  await expect(again.locator(".cm-content")).toHaveCount(0);
  // a note opened: remembered again
  await again.goto(url + "/" + href(b));
  await shows(again, b);
  await expect.poll(() => remembered(again, url)).toEqual(list([b], b, b));
  await again.context().close();
});

test("a reload keeps its own tabs; two pages of one library: the last to change its tabs wins", async ({ browser }, info) => {
  const { url } = own(info.project.name);
  const [a, b, c] = ["two-a.md", "two-b.md", "two-c.md"];
  notes(info.project.name, [a, b, c]);
  await forget(browser, url);
  const first = await fresh(browser);
  await first.goto(url + "/" + href(a));
  await shows(first, a);
  await inNewTab(first, b);
  await expect.poll(() => remembered(first, url)).toEqual(list([a, b], b, a));
  // a second page (another browser) restores them, then closes one and
  // opens another
  const second = await fresh(browser);
  await second.goto(url + "/");
  await shows(second, b);
  await expect.poll(() => strip(second)).toEqual([`${a} (temporary)`, b]);
  await run(second, "tab.close");
  await shows(second, a);
  await inNewTab(second, c);
  await expect.poll(() => remembered(second, url)).toEqual(list([a, c], c, a));
  // the first page reloaded: its own tabs, from its browser tab's storage;
  // and as it changes them, its list is the library's
  await first.reload();
  await shows(first, b);
  await expect.poll(() => strip(first)).toEqual([`${a} (temporary)`, b]);
  await run(first, "tab.previous");
  await shows(first, a);
  await expect.poll(() => remembered(first, url)).toEqual(list([a, b], a, a));
  await first.context().close();
  await second.context().close();
});

// A tab asked for by its number, or the last, while the remembered tabs are
// still arriving (Cmd-9 showed the ninth of ten just
// after a launch): the core's answer to one `open` behind is held, the key
// given, the answer let go; the tab shown is the one at that number once
// all are there.

const TEN = Array.from({ length: 10 }, (_, i) => `arrive-${String(i + 1).padStart(2, "0")}.md`);

/** A fresh page of a library with `TEN` remembered, `current` shown, whose
 * answer to the opening of `held` is kept back until `release` (once:
 * asked again after a reconnection, it goes through). `cut` drops the
 * connection and refuses the next until `cut(false)`. Back when `held` is
 * asked for and the tabs before it are there. */
async function arriving(
  browser: Browser,
  project: string,
  current: string,
  held: string,
): Promise<{ page: Page; release: () => void; cut: (away: boolean) => Promise<void> }> {
  const { url } = own(project);
  notes(project, TEN);
  const setter = await fresh(browser);
  await setter.goto(`${url}/healthz`);
  await core(setter, url, { tabs: JSON.stringify(list(TEN, current)), last: current });
  await setter.context().close();
  const page = await fresh(browser);
  let released = false;
  let away = false;
  let asked = false;
  let live: WebSocketRoute | null = null;
  let letGo: () => void = () => {};
  await page.routeWebSocket(/\/ws$/, (ws) => {
    if (away) {
      void ws.close();
      return;
    }
    live = ws;
    const server = ws.connectToServer();
    let id: unknown;
    const kept: (string | Buffer)[] = [];
    letGo = () => {
      for (const m of kept.splice(0)) ws.send(m);
    };
    ws.onMessage((m) => {
      const req = typeof m === "string" ? (JSON.parse(m) as { t?: string; path?: string; id?: unknown }) : {};
      if (!released && req.t === "open" && req.path === held) {
        asked = true;
        id = req.id;
      }
      server.send(m);
    });
    server.onMessage((m) => {
      const answer = typeof m === "string" ? (JSON.parse(m) as { id?: unknown }) : {};
      if (!released && id !== undefined && answer.id === id) kept.push(m);
      else ws.send(m);
    });
  });
  await page.goto(url + "/");
  await shows(page, current);
  await expect.poll(() => asked).toBe(true);
  const before = TEN.slice(0, TEN.indexOf(held)).concat(TEN.indexOf(current) > TEN.indexOf(held) ? [current] : []);
  await expect.poll(() => strip(page)).toEqual(before);
  return {
    page,
    release: () => {
      released = true;
      // (a connection cut meanwhile: asked for again, it goes through)
      if (!away) letGo();
    },
    cut: async (a) => {
      away = a;
      if (a && live !== null) await live.close();
    },
  };
}

test("the last tab asked for while the remembered tabs arrive is the last of them all", async ({ browser }, info) => {
  const { page, release } = await arriving(browser, info.project.name, TEN[5]!, TEN[4]!);
  await run(page, "tab.show_last");
  release();
  await expect.poll(() => strip(page)).toEqual(TEN);
  await shows(page, TEN[9]!);
  await page.context().close();
});

test("a tab asked for by its number while the remembered tabs arrive is the one at that number once all are there", async ({ browser }, info) => {
  const { page, release } = await arriving(browser, info.project.name, TEN[5]!, TEN[2]!);
  // (the strip: the first, the second, the sixth; the third is on its way)
  if ((await page.locator("html").getAttribute("data-keyboard")) === "apple") {
    // VS Code's key on an Apple keyboard (keymap.ts), in the text
    await page.locator(".cm-content").click();
    await page.keyboard.press("Control+3");
  } else await run(page, "tab.show_3");
  release();
  await expect.poll(() => strip(page)).toEqual(TEN);
  await shows(page, TEN[2]!);
  await page.context().close();
});

test("a tab shown by a click while the last is waited for: the wish is dropped", async ({ browser }, info) => {
  const { page, release } = await arriving(browser, info.project.name, TEN[5]!, TEN[4]!);
  await run(page, "tab.show_last");
  await page.locator(`#strip [role=tab][data-path="${TEN[1]}"]`).click();
  await shows(page, TEN[1]!);
  release();
  await expect.poll(() => strip(page)).toEqual(TEN);
  await shows(page, TEN[1]!);
  await page.context().close();
});

test("the connection away: the last tab is the last of those there, at once", async ({ browser }, info) => {
  const { page, release, cut } = await arriving(browser, info.project.name, TEN[0]!, TEN[4]!);
  await cut(true);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /offline|reconnecting/);
  await run(page, "tab.show_last");
  // (the status line says the connection is away)
  await expect(page).toHaveTitle(`${TEN[3]} · Panda`);
  release();
  await cut(false);
  await expect.poll(() => strip(page)).toEqual(TEN);
  await shows(page, TEN[3]!);
  await page.context().close();
});

test("the connection lost while the last tab is waited for: the last of those there, not waited for", async ({ browser }, info) => {
  const { page, release, cut } = await arriving(browser, info.project.name, TEN[0]!, TEN[4]!);
  await run(page, "tab.show_last");
  await expect(page).toHaveTitle(`${TEN[0]} · Panda`);
  await cut(true);
  await expect(page).toHaveTitle(`${TEN[3]} · Panda`);
  release();
  await cut(false);
  await expect.poll(() => strip(page)).toEqual(TEN);
  await shows(page, TEN[3]!);
  await page.context().close();
});

// By hand (RELAUNCH_MEASURE=1 scripts/e2e tests/relaunch.spec.ts): a fresh
// page with 1 (the one shown alone, as before), 20, 50 and 100 (the
// bound) tabs remembered, the one shown a note of
// some length with formulas: the time from the page's start to the shown
// note's text, to its preview, and to the last tab opened behind it, five
// times each (the median). The server's memory is read on the host (the
// file `mark` in the project's folder says when every tab is open).
test("by hand: a fresh page restoring 1, 20, 50 and 100 tabs", async ({ browser }, info) => {
  test.setTimeout(900_000);
  const { url, library, dir } = own(info.project.name);
  const shown = "measure/shown.md";
  const body = Array.from({ length: 60 }, (_, i) => `## Part ${i}\n\nSome words of part ${i}, with $x_${i}^2 + y = ${i}$ inline.\n\n$$\\int_0^${i} f(t)\\,dt$$\n`).join("\n");
  fs.mkdirSync(path.join(library, "measure"), { recursive: true });
  fs.writeFileSync(path.join(library, shown), `# Shown\n\n${body}`);
  // (RELAUNCH_COUNTS=200,500 with the bounds raised in memory.rs and tabs.ts:
  // the rows past the bound in DESIGN's table)
  const counts = (process.env.RELAUNCH_COUNTS || "1,20,50,100").split(",").map(Number);
  const others = Array.from({ length: Math.max(...counts) - 1 }, (_, i) => `measure/other ${String(i).padStart(3, "0")}.md`);
  for (const o of others) fs.writeFileSync(path.join(library, o), `# ${o}\n\n${"A paragraph of words. ".repeat(200)}\n`);
  const rows: string[] = [];
  for (const n of counts) {
    const times: { text: number; preview: number; all: number }[] = [];
    for (let k = 0; k < 5; k++) {
      const paths = [shown, ...others.slice(0, n - 1)];
      const setter = await fresh(browser);
      await setter.goto(`${url}/healthz`);
      const set = await core(setter, url, { tabs: JSON.stringify(list(paths, shown)), last: shown });
      // (kept: within the bound)
      expect((JSON.parse(set["tabs"] ?? "{}") as { paths?: string[] }).paths?.length).toBe(n);
      await setter.context().close();
      const page = await fresh(browser);
      await page.goto(url + "/");
      // (the editor draws what is in view: the first part)
      // (polled at each frame, its time read there)
      const text = (await (
        await page.waitForFunction(() => (document.querySelector(".cm-content")?.textContent?.includes("Some words of part 0") === true ? performance.now() : 0), null, {
          timeout: 60_000,
        })
      ).jsonValue()) as number;
      // (the preview is whole: its last part; its frame is of another
      // origin, so its moment is read in it and told as the page's)
      const frame = (await (await page.locator("#preview").elementHandle())!.contentFrame())!;
      await frame.waitForFunction(() => [...document.querySelectorAll("h2")].some((h) => h.textContent?.includes("Part 59")), null, { timeout: 60_000 });
      const preview = await page.evaluate(() => performance.now());
      if (n > 1) await expect(page.locator("#strip [role=tab]")).toHaveCount(n, { timeout: 300_000 });
      const all = await page.evaluate(() => performance.now());
      times.push({ text, preview, all });
      if (k === 4) {
        fs.writeFileSync(path.join(dir, "mark"), String(n));
        await page.waitForTimeout(3000);
        fs.rmSync(path.join(dir, "mark"));
      }
      await page.context().close();
    }
    const med = (f: (t: (typeof times)[0]) => number) => times.map(f).sort((x, y) => x - y)[2]!.toFixed(0);
    rows.push(`| ${info.project.name} | ${n} | ${med((t) => t.text)} | ${med((t) => t.preview)} | ${med((t) => t.all)} |`);
  }
  console.log(["| engine | tabs | text (ms) | preview (ms) | every tab (ms) |", ...rows].join("\n"));
});

// What the page remembers, kept by the core (DESIGN, "What the page
// remembers"; memory.ts, crates/panda-core/src/memory.rs): on the server
// under a secret path, which keeps it in its data folder as the macOS
// application does, a browser that forgets everything at every start (the
// application's web view) finds the files hidden, the preview hidden, the
// right sidebar on Contents, following off and the last note as the page
// before left them. In the
// project that runs last, alone (the values are the server's, for every
// page of it).

import { expect } from "@playwright/test";
import * as fs from "node:fs";
import * as path from "node:path";

import { bareContext, fromMenu, test } from "./helpers";

// (one test at a time: the values are the server's, for every page of it)
test.describe.configure({ mode: "serial" });

const base = process.env.PANDA_SECRET_URL ?? "";
const library = process.env.PANDA_SECRET_LIBRARY ?? "";

test("a browser that forgot everything finds the page as it was left", async ({ browser }) => {
  test.skip(base === "", "no server under a secret path (scripts/e2e starts one)");
  const name = "t/memory/left here.md";
  fs.mkdirSync(path.join(library, "t/memory"), { recursive: true });
  fs.writeFileSync(path.join(library, name), "# Left here\n");
  const wide = { viewport: { width: 1280, height: 800 } };

  const first = await bareContext(browser, wide);
  const page = await first.newPage();
  await page.goto(base + "#" + name.split("/").map(encodeURIComponent).join("/"));
  await expect(page.locator("#file")).toHaveText(name);
  await expect(page.locator(".cm-content")).toContainText("Left here");
  await page.locator("#files-toggle").click();
  await expect(page.locator("#sidebar")).toBeHidden();
  await page.locator("#preview-toggle").click();
  await expect(page.locator("body")).toHaveAttribute("data-preview", "hidden");
  await page.locator("#right-toggle").click();
  await expect(page.locator("body")).toHaveAttribute("data-right", "contents");
  await fromMenu(page, "Reading follows writing");
  await expect(page.locator("body")).toHaveAttribute("data-follow", "off");
  // (the core told: its `hello` says so)
  await expect
    .poll(() =>
      page.evaluate(async (url) => {
        const ws = new WebSocket(url);
        const answer = new Promise<Record<string, string>>((resolve) => {
          ws.onmessage = (m) => resolve((JSON.parse(String(m.data)) as { memory: Record<string, string> }).memory);
        });
        await new Promise((r) => (ws.onopen = r));
        ws.send(JSON.stringify({ t: "hello", id: 1, protocol: 0, client: "probe" }));
        const memory = await answer;
        ws.close();
        return [memory["left"], memory["preview"], memory["panel"], memory["follow"], memory["last"]];
      }, `${base.replace(/^http/, "ws")}ws`),
    )
    .toEqual(["hidden", "hidden", "contents", "off", name]);
  await first.close();

  // a new browser, its storage empty, at the page's address with no note
  const next = await bareContext(browser, wide);
  const again = await next.newPage();
  await again.goto(base);
  await expect(again.locator(".cm-content")).toContainText("Left here");
  await expect(again.locator("#file")).toHaveText(name);
  await expect(again.locator("body")).toHaveAttribute("data-sidebar", "hidden");
  await expect(again.locator("body")).toHaveAttribute("data-preview", "hidden");
  await expect(again.locator("body")).toHaveAttribute("data-right", "contents");
  await expect(again.locator("#contents-pane [role=treeitem]")).toHaveText(["Left here"]);
  await expect(again.locator("body")).toHaveAttribute("data-follow", "off");
  // put back, for whoever comes next
  await again.locator("#files-toggle").click();
  await again.locator("#preview-toggle").click();
  await again.locator("#right-toggle").click();
  await expect(again.locator("body")).toHaveAttribute("data-right", "closed");
  await fromMenu(again, "Reading follows writing");
  await expect(again.locator("body")).toHaveAttribute("data-follow", "on");
  await next.close();
  // nothing of it in the library
  const all = fs.readdirSync(library, { recursive: true }).map(String);
  expect(all.filter((f) => f.includes("memory.json"))).toEqual([]);
});

// Tabs inside one page (DESIGN, "Tabs inside one page"): a reload brings
// the tabs back from the browser tab's own storage; the core keeps none of
// them (no restore at a relaunch in the first
// version): a browser that forgot everything opens the last note alone.
test("the tabs come back at a reload, and are not remembered by the core", async ({ browser }) => {
  test.skip(base === "", "no server under a secret path (scripts/e2e starts one)");
  const [one, two] = ["t/memory-tabs/one.md", "t/memory-tabs/two.md"];
  for (const n of [one, two]) {
    fs.mkdirSync(path.join(library, path.dirname(n)), { recursive: true });
    fs.writeFileSync(path.join(library, n), `# ${path.basename(n)}\n`);
  }
  const wide = { viewport: { width: 1280, height: 800 } };
  const first = await bareContext(browser, wide);
  const page = await first.newPage();
  await page.goto(base + "#" + one.split("/").map(encodeURIComponent).join("/"));
  await expect(page.locator("#file")).toHaveText(one);
  const mod = (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
  await page.locator(".cm-content").click();
  await page.keyboard.press(`${mod}+p`);
  await page.locator("#quick-input").fill(two);
  await expect(page.locator("#quick-list [role=option]").first()).toHaveAttribute("data-path", two);
  await page.keyboard.press(`${mod}+Enter`);
  await expect(page.locator("#file")).toHaveText(two);
  const openTabs = async (p: typeof page) => {
    await p.locator("#file").click();
    const list = await p.locator("#quick-list li.open-tab").evaluateAll((es) => es.map((e) => (e as HTMLElement).dataset["path"]));
    await p.keyboard.press("Escape");
    return list;
  };
  expect(await openTabs(page)).toEqual([one, two]);
  await page.reload();
  await expect(page.locator("#file")).toHaveText(two);
  await expect.poll(() => openTabs(page)).toEqual([one, two]);
  // the core: the last note, and nothing of the tabs
  const memory = await page.evaluate(async (url) => {
    const ws = new WebSocket(url);
    const answer = new Promise<Record<string, string>>((resolve) => {
      ws.onmessage = (m) => resolve((JSON.parse(String(m.data)) as { memory: Record<string, string> }).memory);
    });
    await new Promise((r) => (ws.onopen = r));
    ws.send(JSON.stringify({ t: "hello", id: 1, protocol: 0, client: "probe" }));
    const m = await answer;
    ws.close();
    return m;
  }, `${base.replace(/^http/, "ws")}ws`);
  expect(memory["last"]).toBe(two);
  expect(Object.keys(memory).filter((k) => /tab/i.test(k))).toEqual([]);
  await first.close();
  // a browser that forgot everything: the last note, alone
  const next = await bareContext(browser, wide);
  const again = await next.newPage();
  await again.goto(base);
  await expect(again.locator("#file")).toHaveText(two);
  expect(await openTabs(again)).toEqual([]);
  await next.close();
});

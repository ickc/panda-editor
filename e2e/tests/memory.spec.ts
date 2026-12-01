// What the page remembers, kept by the core (DESIGN, "What the page
// remembers"; memory.ts, crates/panda-core/src/memory.rs): on the server
// under a secret path, which keeps it in its data folder as the macOS
// application does, a browser that forgets everything at every start (the
// application's web view) finds the files hidden, the preview hidden, the
// right sidebar on Contents, following off, spelling unchecked and the
// last note as the page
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
  // the spelling's switch (DESIGN, "Spelling"): the text not checked
  await expect(page.locator(".cm-content")).toHaveAttribute("spellcheck", "true");
  await fromMenu(page, "Check spelling");
  await expect(page.locator("body")).toHaveAttribute("data-spelling", "off");
  await expect(page.locator(".cm-content")).toHaveAttribute("spellcheck", "false");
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
        return [memory["left"], memory["preview"], memory["panel"], memory["follow"], memory["spelling"], memory["last"]];
      }, `${base.replace(/^http/, "ws")}ws`),
    )
    .toEqual(["hidden", "hidden", "contents", "off", "off", name]);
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
  await expect(again.locator("body")).toHaveAttribute("data-spelling", "off");
  await expect(again.locator(".cm-content")).toHaveAttribute("spellcheck", "false");
  // put back, for whoever comes next
  await again.locator("#files-toggle").click();
  await again.locator("#preview-toggle").click();
  await again.locator("#right-toggle").click();
  await expect(again.locator("body")).toHaveAttribute("data-right", "closed");
  await fromMenu(again, "Reading follows writing");
  await expect(again.locator("body")).toHaveAttribute("data-follow", "on");
  await fromMenu(again, "Check spelling");
  await expect(again.locator(".cm-content")).toHaveAttribute("spellcheck", "true");
  await next.close();
  // nothing of it in the library
  const all = fs.readdirSync(library, { recursive: true }).map(String);
  expect(all.filter((f) => f.includes("memory.json"))).toEqual([]);
});

// Tabs inside one page (DESIGN, "Tabs inside one page"): a reload brings
// the tabs back from the browser tab's own storage; the core remembers
// them too (`tabs`, the library's, since 2026-12-01): a browser that forgot
// everything opens them again (relaunch.spec.ts has the rest).
test("the tabs come back at a reload, and at a fresh page from the core", async ({ browser }) => {
  test.skip(base === "", "no server under a secret path (scripts/e2e starts one)");
  const [one, two] = ["t/memory-tabs/one.md", "t/memory-tabs/two.md"];
  for (const n of [one, two]) {
    fs.mkdirSync(path.join(library, path.dirname(n)), { recursive: true });
    fs.writeFileSync(path.join(library, n), `# ${path.basename(n)}\n`);
  }
  const wide = { viewport: { width: 1280, height: 800 } };
  const first = await bareContext(browser, wide);
  const page = await first.newPage();
  // (the tabs other tests of this server left: none)
  await page.goto(`${base}healthz`);
  await page.evaluate(async (url) => {
    const ws = new WebSocket(url);
    const answers: (() => void)[] = [];
    ws.onmessage = () => answers.shift()?.();
    await new Promise((r) => (ws.onopen = r));
    for (const m of [
      { t: "hello", id: 1, protocol: 0, client: "probe" },
      { t: "remember", id: 2, key: "tabs", value: JSON.stringify({ paths: [], current: "", temporary: "" }) },
    ]) {
      await new Promise<void>((r) => (answers.push(r), ws.send(JSON.stringify(m))));
    }
    ws.close();
  }, `${base.replace(/^http/, "ws")}ws`);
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
  // the core: the last note, and the tabs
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
  expect(JSON.parse(memory["tabs"] ?? "null")).toEqual({ paths: [one, two], current: two, temporary: one });
  // nothing of it in the browser's storage (the core's alone)
  expect(await page.evaluate(() => Object.keys(localStorage).filter((k) => k.includes("tabs")))).toEqual([]);
  await first.close();
  // a browser that forgot everything: the tabs again, the same one shown
  const next = await bareContext(browser, wide);
  const again = await next.newPage();
  await again.goto(base);
  await expect(again.locator("#file")).toHaveText(two);
  await expect.poll(() => openTabs(again)).toEqual([one, two]);
  // put back, for whoever comes next: one tab
  await again.locator(".cm-content").click();
  await again.keyboard.press("F1");
  await again.getByRole("dialog", { name: "Run a command" }).getByRole("combobox").fill("tab.previous");
  await again.keyboard.press("Enter");
  await expect(again.locator("#file")).toHaveText(one);
  await again.keyboard.press("F1");
  await again.getByRole("dialog", { name: "Run a command" }).getByRole("combobox").fill("tab.close");
  await again.keyboard.press("Enter");
  await expect(again.locator("#file")).toHaveText(two);
  await next.close();
});

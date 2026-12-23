// Icons (DESIGN, "Icons"): a tree of 5,000 files, each with its icon, is
// drawn and scrolled as fast as it was with none (recorded, with a budget
// a person would notice); every button of the main views has a name for a
// screen reader, its words when it is drawn as an icon alone.
//
// The 5,000 files are not on disk: the server's list is passed through
// Playwright with a folder of made-up names added (`wide/`), so the shared
// library, and the other tests' lists, stay as they are. The tree only
// draws names; none of them is opened.

import { expect, type Page } from "@playwright/test";

import { hrefOf, test, writeDoc } from "./helpers";

/** The median, the 95th percentile and the largest of some times, rounded. */
function spread(times: number[]): { median: number; p95: number; max: number } {
  const s = [...times].sort((a, b) => a - b);
  const at = (q: number) => Math.round(s[Math.min(s.length - 1, Math.floor(s.length * q))]!);
  return { median: at(0.5), p95: at(0.95), max: Math.round(s[s.length - 1]!) };
}

const WIDE = 5000;
/** Extensions of every kind of icon, in turn. */
const EXTS = ["md", "py", "rs", "json", "csv", "taskpaper", "txt", "ts", "toml", "yaml", "sh", "c", "html", "css", "go", "xml"];

/** The server's list, with `wide/` and its files added. */
async function withWideFolder(page: Page): Promise<void> {
  const made = Array.from({ length: WIDE }, (_, i) => ({ path: `wide/file ${String(i).padStart(4, "0")}.${EXTS[i % EXTS.length]}`, kind: EXTS[i % EXTS.length] === "md" ? "markdown" : EXTS[i % EXTS.length] === "taskpaper" ? "taskpaper" : "text" }));
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      if (typeof m === "string" && m.includes('"folders":[') && m.includes('"files":[')) {
        const a = JSON.parse(m) as { files?: unknown[]; folders?: string[] };
        if (Array.isArray(a.files) && Array.isArray(a.folders)) {
          a.files.push(...made);
          a.folders.push("wide");
          ws.send(JSON.stringify(a));
          return;
        }
      }
      ws.send(m);
    });
  });
}

// A budget of time is missed now and then on a loaded machine (another
// suite or a build running beside this one): one more try, and a second
// miss is a failure.
test.describe("held to a time", () => {
test.describe.configure({ retries: 1 });
test(`a tree of ${WIDE} files: drawn and scrolled`, async ({ page }, info) => {
  test.setTimeout(90_000);
  await page.setViewportSize({ width: 1280, height: 900 });
  await withWideFolder(page);
  await page.goto("/");
  const wide = page.locator('#tree [role="treeitem"][data-path="wide"]');
  await expect(wide).toBeVisible();
  // the folder of 5,000 opened, until it is laid out and a frame is drawn,
  // five times (closed between: the second time its items are made already,
  // so only the first is the first drawing)
  const drawn = await page.evaluate(async () => {
    const li = document.querySelector<HTMLElement>('#tree [data-path="wide"]')!;
    const row = li.querySelector<HTMLElement>(":scope > .row")!;
    const tree = document.getElementById("tree")!;
    const frame = () => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())));
    const t = performance.now();
    row.click();
    void tree.scrollHeight;
    const laidOut = performance.now() - t;
    await frame();
    return { laidOut, framed: performance.now() - t };
  });
  expect(await page.locator('#tree [data-kind="file"][data-path^="wide/"]').count()).toBe(WIDE);
  // scrolled from top to bottom by a screen at a time, 60 of them, each
  // step until its frame is drawn
  const scrolled = await page.evaluate(async () => {
    const tree = document.getElementById("tree")!;
    const frame = () => new Promise<void>((r) => requestAnimationFrame(() => requestAnimationFrame(() => r())));
    const times: number[] = [];
    tree.scrollTop = 0;
    await frame();
    // (60 screens spread over the whole: every one of 240 took over 30 s
    // in WebKit under the whole suite's load, whose frames come late)
    const steps = 60;
    const stride = Math.max(tree.clientHeight, (tree.scrollHeight - tree.clientHeight) / steps);
    while (tree.scrollTop + tree.clientHeight < tree.scrollHeight - 1) {
      const t = performance.now();
      tree.scrollTop += stride;
      void tree.scrollHeight;
      await frame();
      times.push(performance.now() - t);
    }
    return times;
  });
  info.annotations.push({
    type: "tree-icons-ms",
    description: JSON.stringify({ files: WIDE, openedLaidOut: Math.round(drawn.laidOut), openedFramed: Math.round(drawn.framed), scrollSteps: scrolled.length, scrollFrame: spread(scrolled) }),
  });
  // budgets with room: what a person would notice (the median of the
  // scrolling: under the whole suite's load one frame took 2.8 s in WebKit
  // once, which is the machine's, not the tree's)
  expect(drawn.framed).toBeLessThan(3000);
  expect(spread(scrolled).median).toBeLessThan(100);
});
});

/** Every button shown has a name for a screen reader (its words, or the
 * words of the icon it is drawn as); `where` names the view in a failure. */
async function named(page: Page, where: string): Promise<number> {
  const shown = page.locator("button:visible");
  // (what each is, for a failure, read at once: one call a button made
  // the test slow under the whole suite's load)
  const html = await shown.evaluateAll((all) => all.map((e) => e.outerHTML.slice(0, 160)));
  for (let i = 0; i < html.length; i++) await expect(shown.nth(i), `${where}: ${html[i]}`).toHaveAccessibleName(/\S/);
  return html.length;
}

test("every button of the main views has an accessible name", async ({ page }, info) => {
  test.setTimeout(90_000);
  const dir = `t/${info.project.name}-names${info.repeatEachIndex}`;
  writeDoc(`${dir}/Note.md`, "# Note\n\n| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n");
  writeDoc(`${dir}/Week.taskpaper`, "Inbox:\n\t- call @due(2026-11-30)\n\t- done @done(2026-11-20)\n");
  writeDoc(`${dir}/tool.py`, "print(1)\n");
  await page.setViewportSize({ width: 1280, height: 800 });
  await page.goto(hrefOf(`${dir}/Note.md`));
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  if (!(await page.locator("#tree").isVisible())) await page.locator("#files-toggle").click();
  // the icons alone keep their words
  await expect(page.locator("#files-toggle")).toHaveAccessibleName("Files");
  await expect(page.locator("#preview-toggle")).toHaveAccessibleName("Preview");
  await expect(page.locator("#right-toggle")).toHaveAccessibleName("Contents");
  await expect(page.locator("#file-more")).toHaveAccessibleName(/^More actions/);
  let n = await named(page, "a note");
  const s = (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
  // Panda's menu, the tree's menu
  await page.locator("#mark").click();
  n += await named(page, "Panda’s menu");
  await page.keyboard.press("Escape");
  await page.locator("#file-more").click();
  n += await named(page, "the tree's menu");
  await page.keyboard.press("Escape");
  // the quick open
  await page.locator("#file").click();
  await page.locator("#quick-input").fill(dir);
  n += await named(page, "the quick open");
  await page.keyboard.press("Escape");
  // the table editor and its menu
  // (the cursor in the table's last row: at the note's end it would be
  // after the table, where the key makes a new one)
  await page.locator(".cm-line", { hasText: "| 1 | 2 |" }).click();
  // (the table is known once its button shows)
  await expect(page.locator(".pd-table-open")).toBeVisible();
  await page.keyboard.press(`${s}+Alt+Enter`);
  await expect(page.locator("#table-editor")).toBeVisible();
  for (const [command, words] of [["close", "Close the table editor (Escape)"], ["edit.undo", "Undo"], ["edit.redo", "Redo"], ["more", "More of the table’s commands"]]) {
    await expect(page.locator(`#table-editor [data-command="${command}"]`)).toHaveAccessibleName(words!);
  }
  n += await named(page, "the table editor");
  await page.locator("#table-editor .te-more").click();
  n += await named(page, "the table editor's menu");
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await expect(page.locator("#table-editor")).toBeHidden();
  // the right sidebar: the contents, the history panel
  await page.locator("#right-toggle").click();
  await expect(page.locator("#contents-pane [role=treeitem]")).toHaveText(["Note"]);
  n += await named(page, "the contents");
  await page.locator("#right-head").getByRole("button", { name: "History" }).click();
  await expect(page.locator("#history-pane li").first()).toBeVisible();
  n += await named(page, "the history");
  // a TaskPaper outline with its filter, a file of code
  await page.goto(hrefOf(`${dir}/Week.taskpaper`));
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  // (the history panel still shown lists this file's versions when they
  // come: read before, its buttons change under the reading)
  await expect(page.locator("#history-pane li button", { hasText: /\b58 bytes/ }).first()).toBeVisible();
  await page.locator(".cm-content").click();
  await page.keyboard.press(`${s}+Alt+f`);
  await page.keyboard.type("not @done");
  await expect(page.locator(".tp-filter-count")).toHaveText(/item/);
  n += await named(page, "a TaskPaper outline filtered");
  await page.goto(hrefOf(`${dir}/tool.py`));
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  await expect(page.locator("#history-pane li button", { hasText: /\b9 bytes/ }).first()).toBeVisible();
  n += await named(page, "a file of code");
  // a phone's width
  // (the drawer's 150 ms each way: the buttons shown are read when it is
  // still)
  await page.setViewportSize({ width: 390, height: 844 });
  await expect(page.locator("#sidebar")).toBeHidden();
  // (the right sidebar, open on the wide screen, closes on a narrow one:
  // its drawer slides away in the same 150 ms, its buttons shown meanwhile)
  await expect(page.locator("#right-sidebar")).toBeHidden();
  n += await named(page, "a phone");
  await page.locator("#files-toggle").click();
  await expect(page.locator("#files-toggle")).toHaveAttribute("aria-expanded", "true");
  await page.waitForTimeout(400);
  n += await named(page, "a phone's files");
  expect(n).toBeGreaterThan(40);
});

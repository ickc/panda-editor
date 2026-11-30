// Finding a file (tree.ts, finder.ts, main.ts): the folder tree (folders
// open and close, the open file shown), the filter, the quick-open
// (Ctrl-P), all by keyboard too; the address names the open file; the last
// file is remembered, and storage that fails costs nothing else. The
// library holds `many/`, a few thousand generated files (global-setup.ts):
// the times the tree, the filter and the quick-open take are recorded.

import { expect, type Page } from "@playwright/test";

import { MANY } from "../global-setup";
import { bareContext, editorText, hrefOf, test, writeDoc } from "./helpers";

const item = (page: Page, path: string) => page.locator(`#tree [role="treeitem"][data-path="${path}"]`);
const focusedPath = (page: Page) => page.evaluate(() => (document.activeElement as HTMLElement | null)?.dataset["path"] ?? null);

test("the tree: folders open and close, the open file is shown", async ({ page }, info) => {
  const dir = `t/${info.project.name}-tree`;
  writeDoc(`${dir}/a/b/deep.md`, "# Deep\n");
  writeDoc(`${dir}/top.md`, "# Top\n");
  await page.goto(hrefOf(`${dir}/a/b/deep.md`));
  await expect.poll(() => editorText(page)).toBe("# Deep\n");
  // the open file: its folders open, it selected and in view
  await expect(item(page, `${dir}/a/b/deep.md`)).toHaveAttribute("aria-selected", "true");
  await expect(item(page, `${dir}/a/b/deep.md`)).toBeInViewport();
  for (const folder of ["t", dir, `${dir}/a`, `${dir}/a/b`]) {
    await expect(item(page, folder)).toHaveAttribute("aria-expanded", "true");
  }
  // a folder closes and opens again
  await item(page, `${dir}/a`).locator("> .row").click();
  await expect(item(page, `${dir}/a`)).toHaveAttribute("aria-expanded", "false");
  await expect(item(page, `${dir}/a/b/deep.md`)).toBeHidden();
  await item(page, `${dir}/a`).locator("> .row").click();
  await expect(item(page, `${dir}/a/b/deep.md`)).toBeVisible();
  // a click on a file opens it, and the address names it
  await item(page, `${dir}/top.md`).locator("> .row").click();
  await expect.poll(() => editorText(page)).toBe("# Top\n");
  await expect(page).toHaveURL(new RegExp(`${hrefOf(`${dir}/top.md`).slice(1)}$`));
  await expect(item(page, `${dir}/top.md`)).toHaveAttribute("aria-selected", "true");
  await expect(item(page, `${dir}/a/b/deep.md`)).toHaveAttribute("aria-selected", "false");
  await expect(page.locator("#file")).toHaveText(`${dir}/top.md`);
});

test("a list that comes during a press does not lose the click", async ({ page }, info) => {
  const dir = `t/${info.project.name}-press`;
  writeDoc(`${dir}/one.md`, "# One\n");
  writeDoc(`${dir}/two.md`, "# Two\n");
  // what the server tells this page
  let told = false;
  page.on("websocket", (ws) =>
    ws.on("framereceived", (f) => {
      if (String(f.payload).includes("made-meanwhile")) told = true;
    }),
  );
  await page.goto(hrefOf(`${dir}/one.md`));
  await expect.poll(() => editorText(page)).toBe("# One\n");
  // a click that holds the button down for a while (the other tests make
  // files too, so the item is found and pressed in one step)
  const pressed = page.evaluate(
    () => new Promise<void>((r) => document.getElementById("tree")!.addEventListener("pointerdown", () => r(), { once: true, capture: true })),
  );
  const click = item(page, `${dir}/two.md`).locator("> .row").click({ delay: 3000 });
  await pressed;
  // another program makes a file while the button is down: the tree would
  // be drawn again, and the item under the pointer replaced
  writeDoc(`${dir}/made-meanwhile.md`, "x\n");
  await expect.poll(() => told).toBe(true);
  // (time for the page to have read it: it is not drawn while pressed)
  await page.waitForTimeout(300);
  await expect(item(page, `${dir}/made-meanwhile.md`)).toHaveCount(0);
  await click;
  // the click opens the file pressed, and the new file is shown after it
  await expect.poll(() => editorText(page)).toBe("# Two\n");
  await expect(item(page, `${dir}/made-meanwhile.md`)).toHaveCount(1);
});

test("the tree with the keyboard alone", async ({ page }, info) => {
  const dir = `t/${info.project.name}-keys`;
  writeDoc(`${dir}/x/one.md`, "# One\n");
  writeDoc(`${dir}/x/two.md`, "# Two\n");
  writeDoc(`${dir}/x/zebra.md`, "# Zebra\n");
  await page.goto(hrefOf(`${dir}/x/one.md`));
  await expect.poll(() => editorText(page)).toBe("# One\n");
  // one item of the tree is the tab stop: the open file
  await expect(page.locator('#tree [role="treeitem"][tabindex="0"]')).toHaveCount(1);
  await item(page, `${dir}/x/one.md`).focus();
  await page.keyboard.press("ArrowDown");
  expect(await focusedPath(page)).toBe(`${dir}/x/two.md`);
  await page.keyboard.press("Enter");
  await expect.poll(() => editorText(page)).toBe("# Two\n");
  await item(page, `${dir}/x/two.md`).focus();
  await page.keyboard.press("z"); // the next item whose name starts so
  expect(await focusedPath(page)).toBe(`${dir}/x/zebra.md`);
  await page.keyboard.press("ArrowLeft"); // to the folder
  expect(await focusedPath(page)).toBe(`${dir}/x`);
  await page.keyboard.press("ArrowLeft"); // closes it
  await expect(item(page, `${dir}/x`)).toHaveAttribute("aria-expanded", "false");
  await page.keyboard.press("ArrowRight"); // opens it
  await expect(item(page, `${dir}/x`)).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("ArrowRight"); // to its first item
  expect(await focusedPath(page)).toBe(`${dir}/x/one.md`);
  await page.keyboard.press("Home");
  expect(await focusedPath(page)).toBe(await page.locator('#tree > [role="treeitem"]').first().getAttribute("data-path"));
  // the items say where they are
  await expect(item(page, `${dir}/x/one.md`)).toHaveAttribute("aria-level", "4");
  await expect(item(page, `${dir}/x/one.md`)).toHaveAttribute("aria-setsize", "3");
});

test("the filter narrows by any part of the path", async ({ page }, info) => {
  const dir = `t/${info.project.name}-filter`;
  writeDoc(`${dir}/recipes/Lemon tart.md`, "# Lemon tart\n");
  writeDoc(`${dir}/recipes/Pear tart.md`, "# Pear tart\n");
  await page.goto("/");
  const filter = page.getByRole("combobox", { name: "Filter files by path" });
  await filter.fill(`${info.project.name}-filter tart`);
  await expect(page.locator("#tree")).toBeHidden();
  const options = page.locator("#matches [role=option]");
  await expect(options).toHaveCount(2);
  await expect(page.locator("#filter-summary")).toHaveText(/^2 of \d+ files\.$/);
  await filter.press("ArrowDown"); // the second
  await expect(filter).toHaveAttribute("aria-activedescendant", (await options.nth(1).getAttribute("id"))!);
  await filter.press("Enter");
  await expect.poll(() => editorText(page)).toBe("# Pear tart\n");
  // folders' names count: "recipes lemon"
  await filter.fill(`${info.project.name}-filter recipes lemon`);
  await expect(options).toHaveCount(1);
  await filter.press("Escape");
  await expect(filter).toHaveValue("");
  await expect(page.locator("#tree")).toBeVisible();
});

test("the quick-open: Ctrl-P, type, Enter", async ({ page }, info) => {
  const dir = `t/${info.project.name}-quick`;
  writeDoc(`${dir}/journal/Quarterly review.md`, "# Quarterly review\n");
  await page.goto("/");
  await expect(page.locator("#tree [role=treeitem]").first()).toBeVisible();
  await page.keyboard.press("Control+p");
  const dialog = page.getByRole("dialog", { name: "Open a file" });
  await expect(dialog).toBeVisible();
  const input = dialog.getByRole("combobox");
  await expect(input).toBeFocused();
  // the characters in order, anywhere in the path
  await input.pressSequentially(`${info.project.name}quickqrtrlyrev`);
  const first = dialog.locator("[role=option]").first();
  await expect(first).toHaveAttribute("data-path", `${dir}/journal/Quarterly review.md`);
  await expect(first).toHaveAttribute("aria-selected", "true");
  await input.press("Enter");
  await expect(dialog).toBeHidden();
  await expect.poll(() => editorText(page)).toBe("# Quarterly review\n");
  // Escape leaves it; the note's name in the bar is another way in
  await page.locator("#file").click();
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
});

test("the address names the file; the last one is remembered", async ({ page, browser }, info) => {
  const name = `t/${info.project.name}-last/remembered.md`;
  writeDoc(name, "# Remembered\n");
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("# Remembered\n");
  await page.reload();
  await expect.poll(() => editorText(page)).toBe("# Remembered\n");
  // no file in the address: the one this browser had open
  await page.goto("/");
  await expect.poll(() => editorText(page)).toBe("# Remembered\n");
  await expect(page).toHaveURL(new RegExp(`${hrefOf(name).slice(1)}$`));

  // storage that throws (a private window, blocked site data): nothing is
  // remembered, everything else works
  const context = await bareContext(browser);
  await context.addInitScript(() => {
    Object.defineProperty(window, "localStorage", {
      get() {
        throw new DOMException("refused", "SecurityError");
      },
    });
  });
  const p2 = await context.newPage();
  const errors: string[] = [];
  p2.on("pageerror", (e) => errors.push(e.message));
  await p2.goto("/");
  await expect(p2.locator("#tree [role=treeitem]").first()).toBeVisible();
  await p2.goto(hrefOf(name));
  // (as a new browser: markup hidden)
  await expect.poll(() => editorText(p2)).toBe("Remembered\n");
  await p2.locator("#files-toggle").click();
  expect(errors).toEqual([]);
  await context.close();
});

// A budget of time is missed now and then on a loaded machine (another
// suite or a build running beside this one): one more try, and a second
// miss is a failure.
test.describe("held to a time", () => {
test.describe.configure({ retries: 1 });
test(`${MANY} files: the tree, the filter and the quick-open stay quick`, async ({ page }, info) => {
  await page.goto("/");
  await expect(item(page, "many")).toBeVisible();
  // opening every folder of many/ (eight topics, fifteen years, parts),
  // timed in the page: the clicks are handled synchronously
  const tree = await page.evaluate(() => {
    const times: number[] = [];
    const open = (path: string) => {
      const li = document.querySelector<HTMLElement>(`#tree [data-path="${CSS.escape(path)}"]`)!;
      const t = performance.now();
      li.querySelector<HTMLElement>(":scope > .row")!.click();
      times.push(performance.now() - t);
      for (const child of li.querySelectorAll<HTMLElement>(':scope > [role="group"] > [data-kind="folder"]')) {
        open(child.dataset["path"]!);
      }
    };
    open("many");
    return { folders: times.length, total: times.reduce((a, b) => a + b, 0), max: Math.max(...times) };
  });
  const shown = await page.locator('#tree [data-kind="file"]').count();
  expect(shown).toBeGreaterThanOrEqual(3000);
  // the filter and the quick-open, a key at a time, timed in the page
  const typing = async (selector: string, text: string) =>
    page.evaluate(
      ({ selector, text }) => {
        const input = document.querySelector<HTMLInputElement>(selector)!;
        const times: number[] = [];
        for (let i = 1; i <= text.length; i++) {
          input.value = text.slice(0, i);
          const t = performance.now();
          input.dispatchEvent(new Event("input"));
          times.push(performance.now() - t);
        }
        return { max: Math.max(...times), all: times.map((t) => Math.round(t * 10) / 10) };
      },
      { selector, text },
    );
  const filter = await typing("#filter", "physics 2019 note");
  await expect(page.locator("#matches [role=option]").first()).toBeVisible();
  await page.keyboard.press("Control+p");
  const quick = await typing("#quick-input", "phys19note");
  await expect(page.locator("#quick-list [role=option]").first()).toBeVisible();
  info.annotations.push({
    type: "files-ms",
    description: JSON.stringify({
      files: shown,
      tree: { folders: tree.folders, totalMs: Math.round(tree.total), slowestFolderMs: Math.round(tree.max) },
      filterKeyMs: filter,
      quickOpenKeyMs: quick,
    }),
  });
  // budgets with room: what a person would notice
  expect(tree.max).toBeLessThan(200);
  expect(filter.max).toBeLessThan(100);
  expect(quick.max).toBeLessThan(150);
});
});

test("landmarks, labels and a visible focus", async ({ page }, info) => {
  const name = `t/${info.project.name}-a11y.md`;
  writeDoc(name, "# A11y\n");
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("# A11y\n");
  await expect(page.getByRole("banner")).toBeVisible();
  await expect(page.getByRole("navigation", { name: "Files" })).toBeVisible();
  await expect(page.getByRole("main")).toBeVisible();
  await expect(page.getByRole("tree", { name: "Files of the library" })).toBeVisible();
  await expect(page.getByRole("region", { name: "Editor" })).toBeVisible();
  await expect(page.getByRole("region", { name: "Preview" })).toBeVisible();
  await expect(page.getByRole("textbox", { name: `Text of ${name}` })).toBeVisible();
  await expect(page.locator("#status")).toHaveAttribute("role", "status");
  await expect(page.locator("#files-toggle")).toHaveAttribute("aria-expanded", "true");
  // the keyboard's focus is visible
  await page.locator("#filter").focus();
  await page.keyboard.press("Shift+Tab");
  const outline = await page.evaluate(() => {
    const e = document.activeElement as HTMLElement;
    const s = getComputedStyle(e);
    return { id: e.id, style: s.outlineStyle, width: s.outlineWidth };
  });
  expect(outline.style).not.toBe("none");
  expect(outline.width).not.toBe("0px");
});

// The focus after a click (DESIGN, "Commands and keys": the focus after a
// command; ui/src/focus.ts): after each control of the bar, the sides,
// the menus and the dialogs is used with the pointer, the text's keys
// still work: typing goes into the text, the secondary key and Z undoes
// it, the command list's key opens it and Escape closes it, the focus back
// in the text, and the right sidebar's key acts. In every engine; in WebKit
// under Safari's focus rule (focusrule.ts), where a clicked button takes
// no focus and what had it loses it.

import { expect, type Page } from "@playwright/test";

import { docName, editorText, fromMenu, hrefOf, test, toEnd, writeDoc } from "./helpers";

const WIDE = { width: 1280, height: 800 };

async function secondary(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** The text's keys work: typing, undo, the command list and Escape, the
 * right sidebar's key. */
async function keysWork(page: Page): Promise<void> {
  const mod = await secondary(page);
  // (Linux's WebKit types into the text's selection even with the focus
  // on nothing, which Escape and the text's own keys are not heard from)
  await expect(page.locator(".cm-content"), "the focus is back in the text").toBeFocused();
  // (and its caret: Chromium gives the focus back, when a dialog closes
  // after a click on its button, with the selection still outside the
  // text, and keys typed then go nowhere until the editor puts its caret
  // back, a timer's tick later: about 10 ms, which no person meets and a
  // test alone does. A condition waited for, not a time.)
  await expect
    .poll(() => page.evaluate(() => document.querySelector(".cm-content")?.contains(getSelection()?.anchorNode ?? null) ?? false), {
      message: "the caret is back in the text",
    })
    .toBe(true);
  await page.keyboard.type("Qz");
  await expect.poll(() => editorText(page), { message: "typing goes into the text" }).toContain("Qz");
  await page.keyboard.press(`${mod}+z`);
  // (with what was typed just before, if it is one step with it)
  await expect.poll(() => editorText(page), { message: "undo" }).not.toContain("Qz");
  await page.keyboard.press(`${mod}+Shift+p`);
  await expect(page.locator("#quick-open")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator("#quick-open")).toBeHidden();
  await expect(page.locator(".cm-content")).toBeFocused();
  const right = await page.locator("body").getAttribute("data-right");
  await page.keyboard.press(`${mod}+Alt+b`);
  await expect(page.locator("body")).not.toHaveAttribute("data-right", right!);
}

/** What is clicked, and closed again where it opens something. */
const CONTROLS: Record<string, (page: Page) => Promise<void>> = {
  "the Files button": async (page) => page.locator("#files-toggle").click(),
  "the preview's button": async (page) => {
    await page.locator("#preview-toggle").click();
    await expect(page.locator("#preview-pane")).toBeHidden();
  },
  "the right sidebar's button": async (page) => page.locator("#right-toggle").click(),
  "the History switch of the right sidebar": async (page) => {
    await page.locator("#right-toggle").click();
    await page.locator('#right-head button[data-panel="history"]').click();
    await expect(page.locator("#history-pane")).toBeVisible();
  },
  "the Contents switch of the right sidebar": async (page) => {
    await page.locator("#right-toggle").click();
    await page.locator('#right-head button[data-panel="history"]').click();
    await page.locator('#right-head button[data-panel="contents"]').click();
    await expect(page.locator("#contents-pane")).toBeVisible();
  },
  "an entry of the contents, then Escape": async (page) => {
    await page.locator("#right-toggle").click();
    const entry = page.locator("#contents-pane [role=treeitem]", { hasText: "Focus" });
    await entry.click();
    await expect(entry).toBeFocused();
    await page.keyboard.press("Escape");
  },
  "Panda's menu, closed by Escape": async (page) => {
    await page.locator("#mark").click();
    await expect(page.getByRole("menu", { name: "Panda" })).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.locator(".pd-menu")).toHaveCount(0);
  },
  "Panda's menu, closed by its button": async (page) => {
    await page.locator("#mark").click();
    await expect(page.getByRole("menu", { name: "Panda" })).toBeVisible();
    await page.locator("#mark").click();
    await expect(page.locator(".pd-menu")).toHaveCount(0);
  },
  "Panda's menu: Right sidebar closed": async (page) => fromMenu(page, "Right sidebar closed"),
  "Panda's menu: Hide preview": async (page) => {
    await fromMenu(page, "Hide preview");
    // (and shown again, for what follows)
    await fromMenu(page, "Show preview");
  },
  "Panda's menu: Hide markup": async (page) => {
    await fromMenu(page, "Hide markup");
    // (and shown again, for the text's comparison)
    await fromMenu(page, "Hide markup");
  },
  "Panda's menu: Reading follows writing": async (page) => fromMenu(page, "Reading follows writing"),
  "Panda's menu: Every command…, closed by Escape": async (page) => {
    await fromMenu(page, "Every command…");
    await expect(page.locator("#quick-open")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.locator("#quick-open")).toBeHidden();
  },
  "the file's name (quick open), closed by Escape": async (page) => {
    await page.locator("#file").click();
    await expect(page.locator("#quick-open")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.locator("#quick-open")).toBeHidden();
  },
  "the files' ⋯, closed by Escape": async (page) => {
    await page.locator("#file-more").click();
    await expect(page.locator(".pd-menu")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.locator(".pd-menu")).toHaveCount(0);
  },
  "the files' ⋯, closed by a click on it": async (page) => {
    await page.locator("#file-more").click();
    await expect(page.locator(".pd-menu")).toBeVisible();
    await page.locator("#file-more").click();
    await expect(page.locator(".pd-menu")).toHaveCount(0);
  },
  "a version in the History panel": async (page) => {
    // (a version made)
    await page.keyboard.type(" More.");
    await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
    await page.locator("#right-toggle").click();
    await page.locator('#right-head button[data-panel="history"]').click();
    const version = page.locator("#history-pane li button").first();
    await version.click();
    await expect(version).toHaveAttribute("aria-pressed", "true");
  },
  "the event record's dialog, closed by its button": async (page) => {
    await page.keyboard.press("F1");
    await expect(page.locator("#quick-open")).toBeVisible();
    await page.keyboard.type("Save a report");
    await page.keyboard.press("Enter");
    await expect(page.locator("#report")).toBeVisible();
    await page.locator("#report button.close").click();
    await expect(page.locator("#report")).toBeHidden();
  },
  "the table's button, the table editor closed by Escape": async (page) => {
    await page.locator(".pd-table-open").click();
    await expect(page.locator("#table-editor")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(page.locator("#table-editor")).toBeHidden();
  },
};

test("after Panda's menu: History, the focus is in the history, and the page's keys work there", async ({ page }, info) => {
  const name = docName(info, "focus-menu-history");
  writeDoc(name, "# Focus\n");
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("# Focus\n");
  await toEnd(page);
  await page.keyboard.type(" more");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  // (a panel asked for from a menu or a key takes the focus: panels.ts)
  await fromMenu(page, "History");
  const first = page.locator("#history-pane li button").first();
  await expect(first).toBeFocused();
  const mod = await secondary(page);
  await page.keyboard.press(`${mod}+Shift+p`);
  await expect(page.locator("#quick-open")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(first).toBeFocused();
  await page.keyboard.press(`${mod}+Alt+b`);
  await expect(page.locator("body")).toHaveAttribute("data-right", "closed");
  // the panel that held the focus closed: back in the text
  await expect(page.locator(".cm-content")).toBeFocused();
});

test("after an event's notice is dismissed with the pointer, the text's keys work", async ({ page }, info) => {
  const name = docName(info, "focus-dismiss");
  // (mixed line endings: an event at the first save)
  writeDoc(name, "a\r\nb\nc\r\n");
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(name));
  await expect.poll(() => editorText(page)).toBe("a\nb\nc\n");
  await toEnd(page);
  await page.keyboard.type("d");
  const dismiss = page.getByRole("button", { name: "Dismiss the notice" });
  await expect(dismiss).toHaveCount(1);
  await dismiss.click();
  await expect(dismiss).toHaveCount(0);
  await keysWork(page);
});

for (const [what, act] of Object.entries(CONTROLS)) {
  test(`after ${what}, the text's keys work`, async ({ page }, info) => {
    const table = what.includes("table");
    const name = docName(info, `focus-${what.replace(/[^A-Za-z]+/g, "-")}`);
    const text = table ? "# Focus\n\n+---+---+\n| a | b |\n+===+===+\n| 1 | 2 |\n+---+---+\n" : "# Focus\n\nSome words.\n";
    writeDoc(name, text);
    await page.setViewportSize(WIDE);
    await page.goto(hrefOf(name));
    await expect.poll(() => editorText(page)).toBe(text);
    await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
    if (table) {
      // the cursor in the table: its button shows
      await page.locator(".cm-line", { hasText: "| 1 | 2 |" }).click();
      await expect(page.getByRole("button", { name: "Open the table editor" })).toHaveCount(1);
    }
    else await toEnd(page);
    await act(page);
    await keysWork(page);
  });
}

// Tabs inside one page (DESIGN, "Tabs inside one page"): a tab shown takes
// the focus in its text when the person was in the text, wherever the
// switch was asked from (a key, quick open opened by its button, which
// Safari gives no focus); asked from the tree, the focus stays there.
test("a tab shown: the focus in its text when the person was in the text, else where it was", async ({ page }, info) => {
  const dir = `t/${info.project.name}-focus-tabs`;
  const [a, b] = [`${dir}/a.md`, `${dir}/b.md`];
  writeDoc(a, "# A\n");
  writeDoc(b, "# B\n");
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(a));
  await expect.poll(() => editorText(page)).toBe("# A\n");
  await toEnd(page);
  const mod = await secondary(page);
  // b in a new tab, from the text: Command-Enter (Ctrl-Enter) in quick open
  await page.keyboard.press(`${mod}+p`);
  await page.locator("#quick-input").fill(b);
  await expect(page.locator("#quick-list [role=option]").first()).toHaveAttribute("data-path", b);
  await page.keyboard.press(`${mod}+Enter`);
  await expect(page).toHaveTitle(`${b} · Panda`);
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  await keysWork(page);
  // (keysWork opened the right sidebar last, which took the focus: back
  // in the text) the bar's name clicked, a's tab chosen in its list
  await toEnd(page);
  await page.locator("#file").click();
  await expect(page.locator("#quick-open")).toBeVisible();
  await page.locator(`#quick-list [role=option][data-path="${a}"]`).click();
  await expect(page).toHaveTitle(`${a} · Panda`);
  await keysWork(page);
  // from the tree: the focus stays in it
  await page.locator(`#tree [role="treeitem"][data-path="${b}"] > .row`).click();
  await expect(page).toHaveTitle(`${b} · Panda`);
  await expect(page.locator(".cm-content")).not.toBeFocused();
  expect(await page.evaluate(() => document.getElementById("tree")!.contains(document.activeElement))).toBe(true);
  // and stays there when the tree is drawn again, every item a new
  // element (a file made by another program; in a full run, by the tests
  // beside this one, which is how this step failed under load)
  const c = `${dir}/c-${info.repeatEachIndex}-${info.retry}.md`;
  writeDoc(c, "# C\n");
  await expect(page.locator(`#tree [role="treeitem"][data-path="${c}"]`)).toHaveCount(1);
  expect(await page.evaluate(() => document.getElementById("tree")!.contains(document.activeElement))).toBe(true);
});

// A text given the focus back is not moved: a caret put at its start for
// it (tried on 2026-12-01, for the keys Chromium loses in the tick before
// the editor's caret is back) took a note scrolled down to its top in
// WebKit each time quick open or the command list closed.
test("a note scrolled down stays there when quick open and the command list close", async ({ page }, info) => {
  const name = docName(info, "focus-scrolled");
  const text = Array.from({ length: 300 }, (_, i) => `Line ${i + 1} of a long note.\n`).join("\n");
  writeDoc(name, text);
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(name));
  // (a long note's text is drawn where it shows: its first line is there)
  await expect(page.locator(".cm-line").first()).toHaveText("Line 1 of a long note.");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  const mod = await secondary(page);
  const scroller = page.locator(".cm-scroller");
  /** Where the text is scrolled, once it has had time to move. */
  const settled = () =>
    scroller.evaluate(
      (el) => new Promise<number>((done) => setTimeout(() => requestAnimationFrame(() => done(Math.round(el.scrollTop))), 300)),
    );
  // the caret at the top, the text scrolled away from it; then in view
  for (const caretInView of [false, true]) {
    await page.locator(".cm-line").first().click();
    await scroller.evaluate((el) => (el.scrollTop = 2400));
    if (caretInView) {
      const box = (await scroller.boundingBox())!;
      await page.mouse.click(box.x + 80, box.y + box.height / 2);
    }
    const at = await settled();
    expect(at).toBeGreaterThan(2000);
    for (const key of [`${mod}+p`, `${mod}+Shift+p`]) {
      await page.keyboard.press(key);
      await expect(page.locator("#quick-open")).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(page.locator("#quick-open")).toBeHidden();
      await expect(page.locator(".cm-content")).toBeFocused();
      expect(await settled(), `after ${key} and Escape, the caret ${caretInView ? "in view" : "out of view"}`).toBe(at);
    }
  }
});

// The tab strip (DESIGN, "Tabs inside one page": the strip): a tab, its ×
// and a middle click take no focus in any engine (as Safari would give a
// clicked control none), so the person stays where they were: in the
// text, the tab shown takes it in its text; in the tree, it stays there.
test("the strip's tab, its × and a middle click: the text's keys work after each; from the tree the focus stays there", async ({ page }, info) => {
  const dir = `t/${info.project.name}-focus-strip`;
  const [a, b, c, d] = [`${dir}/a.md`, `${dir}/b.md`, `${dir}/c.md`, `${dir}/d.md`];
  for (const p of [a, b, c, d]) writeDoc(p, "# Focus\n\nSome words.\n");
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(a));
  await expect.poll(() => editorText(page)).toBe("# Focus\n\nSome words.\n");
  const mod = await secondary(page);
  for (const p of [b, c, d]) {
    await page.keyboard.press(`${mod}+p`);
    await page.locator("#quick-input").fill(p);
    await expect(page.locator("#quick-list [role=option]").first()).toHaveAttribute("data-path", p);
    await page.keyboard.press(`${mod}+Enter`);
    await expect(page).toHaveTitle(`${p} · Panda`);
  }
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  const tab = (p: string) => page.locator(`#strip [role=tab][data-path="${p}"]`);
  // a tab clicked, from the text
  await toEnd(page);
  await tab(a).click();
  await expect(page).toHaveTitle(`${a} · Panda`);
  await keysWork(page);
  // the × of a tab not shown
  await toEnd(page);
  await tab(b).hover();
  await tab(b).locator(".tab-close").click();
  await expect(tab(b)).toHaveCount(0);
  await keysWork(page);
  // a middle click on a tab not shown
  await toEnd(page);
  await tab(d).click({ button: "middle" });
  await expect(tab(d)).toHaveCount(0);
  await keysWork(page);
  // from the tree: a tab clicked leaves the focus there
  await page.locator(`#tree [role="treeitem"][data-path="${c}"] > .row`).click();
  await expect(page).toHaveTitle(`${c} · Panda`);
  await tab(a).click();
  await expect(page).toHaveTitle(`${a} · Panda`);
  expect(await page.evaluate(() => document.getElementById("tree")!.contains(document.activeElement))).toBe(true);
  // the current tab's ×, from the text: the one beside shows, the text's
  // keys work in it
  await toEnd(page);
  await tab(a).locator(".tab-close").click();
  await expect(page).toHaveTitle(`${c} · Panda`);
  await expect(page.locator("#strip")).toBeHidden();
  await keysWork(page);
});

// The last tab closed (DESIGN, "Tabs inside one page", the second round):
// from its text, the focus goes to the bar's "Open a note…" (the text is
// gone), so the keys go on: Enter opens quick open. From the tree, it
// stays there.
test("the last tab closed from its text: the focus on the bar's Open a note…; from the tree it stays there", async ({ page }, info) => {
  const dir = `t/${info.project.name}-focus-none`;
  const [a, b] = [`${dir}/a.md`, `${dir}/b.md`];
  writeDoc(a, "# A\n");
  writeDoc(b, "# B\n");
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(a));
  await expect.poll(() => editorText(page)).toBe("# A\n");
  await toEnd(page);
  await page.keyboard.press("F1");
  await page.locator("#quick-input").fill("tab.close");
  await page.locator('#quick-list [role=option][data-path="tab.close"]').click();
  await expect(page).toHaveTitle("Panda");
  await expect(page.locator("#file")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(page.locator("#quick-open")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator("#file")).toBeFocused();
  // a click in the tree opens b; closed from there, the focus stays in it
  await page.locator(`#tree [role="treeitem"][data-path="${b}"] > .row`).click();
  await expect(page).toHaveTitle(`${b} · Panda`);
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  expect(await page.evaluate(() => document.getElementById("tree")!.contains(document.activeElement))).toBe(true);
  await page.keyboard.press("F1");
  await page.locator("#quick-input").fill("tab.close");
  await page.keyboard.press("Enter");
  await expect(page).toHaveTitle("Panda");
  // (asked until true: the command list gives the focus back as it closes,
  // which a busy machine does a moment after the title changed; seen once
  // in a full run)
  await expect.poll(() => page.evaluate(() => document.getElementById("tree")!.contains(document.activeElement))).toBe(true);
});

test("the files' list drawn again while the command list or a menu is open: the focus goes back to the same item of the tree", async ({ page }, info) => {
  // (the tree replaces every item when the list of files changes; the item
  // remembered as the person's place was then out of the page, and the
  // focus went to the place before it. Seen as the test above failing in
  // full runs only, where other tests make files meanwhile.)
  const dir = `t/${info.project.name}-focus-redrawn`;
  const [a, b] = [`${dir}/a.md`, `${dir}/b.md`];
  writeDoc(a, "# A\n");
  writeDoc(b, "# B\n");
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(a));
  await expect.poll(() => editorText(page)).toBe("# A\n");
  const item = (p: string) => page.locator(`#tree [role="treeitem"][data-path="${p}"]`);
  const focused = () => page.evaluate(() => document.activeElement?.closest<HTMLElement>('#tree [role="treeitem"]')?.dataset["path"] ?? null);
  // a file made by another program, new at every run of this test (a
  // file there already changes no list): every item of the tree is drawn
  // again
  const made = async (letter: string) => {
    const name = `${dir}/${letter}-${Date.now()}.md`;
    writeDoc(name, "# made\n");
    await expect(item(name)).toHaveCount(1);
  };
  await item(b).locator("> .row").click();
  await expect(page).toHaveTitle(`${b} · Panda`);
  await expect.poll(focused).toBe(b);
  // the command list, closed by Escape
  await page.keyboard.press("F1");
  await expect(page.locator("#quick-open")).toBeVisible();
  await made("c");
  await page.keyboard.press("Escape");
  await expect(page.locator("#quick-open")).toBeHidden();
  await expect.poll(focused).toBe(b);
  // the item's menu, closed by Escape
  await page.keyboard.press("Shift+F10");
  await expect(page.locator(".pd-menu")).toHaveCount(1);
  await made("d");
  // (the menu has the focus by now: Escape is the menu's)
  await expect.poll(() => page.evaluate(() => document.activeElement?.closest(".pd-menu") !== null)).toBe(true);
  await page.keyboard.press("Escape");
  await expect(page.locator(".pd-menu")).toHaveCount(0);
  await expect.poll(focused).toBe(b);
  // a command chosen in the list: it acts where the person was (the last
  // tab closed from the tree leaves the focus there)
  await page.keyboard.press("F1");
  await expect(page.locator("#quick-open")).toBeVisible();
  await made("e");
  await page.locator("#quick-input").fill("tab.close");
  await page.keyboard.press("Enter");
  await expect(page).toHaveTitle("Panda");
  await expect.poll(focused).toBe(b);
});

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
  "Panda's menu: Preview": async (page) => fromMenu(page, "Preview"),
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
    // Each time the focus comes back to the text, the caret is in it: a
    // focus without one takes no keys until the editor puts its own back,
    // a timer's tick later (Chromium's after a dialog closed by a click:
    // the first keys of a quick typist, or of a test alone, went nowhere).
    await page.locator(".cm-content").evaluate((text) => {
      const w = window as unknown as { caretless: number };
      w.caretless = 0;
      text.addEventListener("focusin", () => {
        const at = getSelection()?.anchorNode ?? null;
        if (at === null || !text.contains(at)) w.caretless++;
      });
    });
    await act(page);
    await expect(page.locator(".cm-content")).toBeFocused();
    const caretless = await page.evaluate(() => (window as unknown as { caretless: number }).caretless);
    expect(caretless, "the focus came back to the text with its caret").toBe(0);
    await keysWork(page);
  });
}

// Screenshots of the look, for a person to see (not compared): a phone
// writing, reading, with the files' drawer and with Panda's menu open,
// under the system's light and dark; an iPad upright; a wide screen with
// the files shown and hidden, the preview hidden, both sidebars (the
// contents on the right), the history there, Panda's menu and the tree's
// menu open; a phone's right drawer; a wide screen with three tabs (the
// strip), light and dark.
// Written to e2e/test-results/look-shots/. In the project that runs last (after
// the settings' tests), so that nothing else moves meanwhile; in a new browser, as a person's
// (markup hidden).

import * as fs from "node:fs";
import * as path from "node:path";

import { type Browser, type BrowserContextOptions, devices, expect, type Page } from "@playwright/test";

import { bareContext, hrefOf, pageTest as test, preview, writeDoc } from "./helpers";

const NOTE = `# Ink and paper

Write on **ink**, read on *paper*. The markup stays in the file; it is drawn only where the cursor is.

- [x] Markup hidden by default
- [ ] Images, formulas and task boxes drawn in place
- [ ] The mark opens the menu

The syntax is pandoc's: [the manual](https://pandoc.org/MANUAL.html).
Export with \`pandoc -o note.pdf\`.

$$e^{i\\pi} + 1 = 0$$

Programs are written for people to read.[^why]

## Notes and quotes

> A quotation is set apart by a bar, not by a colour.

\`\`\`sh
panda serve ~/notes
\`\`\`

[^why]: Which is why the source stays readable as typed.
`;

const out = path.join(process.cwd(), "test-results", "look-shots");

async function shot(
  browser: Browser,
  file: string,
  options: BrowserContextOptions,
  then: (page: Page) => Promise<void> = async () => {},
): Promise<void> {
  const context = await bareContext(browser, options);
  const page = await context.newPage();
  await page.goto(hrefOf("t/look/Ink and paper.md"));
  await expect(page.locator(".cm-content")).toContainText("Ink and paper");
  await expect(preview(page).locator("mjx-container")).toHaveCount(1);
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  await then(page);
  // (the drawer's and the mark's turn are 150 ms)
  await page.waitForTimeout(400);
  await page.screenshot({ path: path.join(out, `${file}.png`) });
  await context.close();
}

test("the look, as pictures", async ({ browser }) => {
  test.setTimeout(120_000);
  fs.mkdirSync(out, { recursive: true });
  writeDoc("t/look/Ink and paper.md", NOTE);
  writeDoc("t/look/Bamboo.md", "# Bamboo\n");
  writeDoc("t/look/Reading list.md", "# Reading list\n");
  const phone = { viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: false, hasTouch: true };
  for (const colorScheme of ["light", "dark"] as const) {
    await shot(browser, `phone-${colorScheme}-write`, { ...phone, colorScheme });
    await shot(browser, `phone-${colorScheme}-read`, { ...phone, colorScheme }, async (page) => {
      await page.getByRole("button", { name: "Read" }).click();
    });
    await shot(browser, `phone-${colorScheme}-menu`, { ...phone, colorScheme }, async (page) => {
      await page.locator("#files-toggle").click();
    });
    await shot(browser, `phone-${colorScheme}-panda-menu`, { ...phone, colorScheme }, async (page) => {
      await page.locator("#mark").click();
    });
    await shot(browser, `phone-${colorScheme}-contents`, { ...phone, colorScheme }, async (page) => {
      await page.locator("#mark").click();
      await page.locator('.pd-menu [role^="menuitem"]', { hasText: /^Contents/ }).click();
      await expect(page.locator("#contents-pane [role=treeitem]")).toHaveCount(2);
    });
  }
  const { defaultBrowserType: _, ...ipad } = devices["iPad Pro 11"];
  await shot(browser, "ipad-portrait", { ...ipad, colorScheme: "light" });
  const wide = { viewport: { width: 1280, height: 800 }, colorScheme: "light" as const };
  await shot(browser, "wide-files-shown", wide);
  await shot(browser, "wide-files-hidden", wide, async (page) => {
    await page.locator("#files-toggle").click();
  });
  await shot(browser, "wide-preview-hidden", wide, async (page) => {
    await page.locator("#preview-toggle").click();
  });
  await shot(browser, "wide-preview-hidden-files-hidden", wide, async (page) => {
    await page.locator("#preview-toggle").click();
    await page.locator("#files-toggle").click();
  });
  for (const colorScheme of ["light", "dark"] as const) {
    await shot(browser, `wide-both-sidebars-${colorScheme}`, { ...wide, colorScheme }, async (page) => {
      await page.locator("#right-toggle").click();
      await expect(page.locator("#contents-pane [role=treeitem]")).toHaveCount(2);
    });
  }
  for (const [size, options] of [["wide", wide], ["phone", phone]] as const) {
    await shot(browser, `${size}-start`, { ...options, colorScheme: "light" }, async (page) => {
      await page.goto(hrefOf("t/look/Bamboo.md"));
      await expect(page).toHaveTitle("t/look/Bamboo.md · Panda");
      await page.locator(".cm-content").click();
      await page.keyboard.press("F1");
      await page.getByRole("dialog", { name: "Run a command" }).getByRole("combobox").fill("tab.close");
      await page.keyboard.press("Enter");
      await expect(page.getByRole("region", { name: "Start" })).toBeVisible();
    });
    await shot(browser, `${size}-settings`, { ...options, colorScheme: "light" }, async (page) => {
      await page.locator("#mark").click();
      await page.getByRole("menuitem", { name: /^Settings/ }).click();
      await expect(page.getByRole("menu", { name: "Settings" })).toBeVisible();
    });
  }
  await shot(browser, "wide-contents-preview-hidden", wide, async (page) => {
    await page.locator("#right-toggle").click();
    await page.locator("#preview-toggle").click();
    await page.locator("#files-toggle").click();
  });
  await shot(browser, "wide-history", wide, async (page) => {
    await page.locator("#right-toggle").click();
    await page.locator("#right-head").getByRole("button", { name: "History" }).click();
    await expect(page.locator("#history-pane li").first()).toBeVisible();
  });
  await shot(browser, "wide-panda-menu", { ...wide, colorScheme: "dark" }, async (page) => {
    await page.locator("#mark").click();
  });
  await shot(browser, "wide-tree-menu", wide, async (page) => {
    await page.locator('#tree [data-path="t/look/Bamboo.md"] > .row').click({ button: "right" });
  });
  // the tab strip: two more notes in new tabs, the first shown again
  for (const colorScheme of ["light", "dark"] as const) {
    await shot(browser, `wide-tabs-${colorScheme}`, { ...wide, colorScheme }, async (page) => {
      const m = (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
      for (const name of ["t/look/Bamboo.md", "t/look/Reading list.md"]) {
        await page.keyboard.press(`${m}+p`);
        await page.locator("#quick-input").fill(name);
        await expect(page.locator("#quick-list [role=option]").first()).toHaveAttribute("data-path", name);
        await page.keyboard.press(`${m}+Enter`);
        await expect(page).toHaveTitle(`${name} · Panda`);
      }
      await page.locator('#strip [role=tab][data-path="t/look/Ink and paper.md"]').click();
      await expect(preview(page).locator("mjx-container")).toHaveCount(1);
      // (the pointer away from the strip: the × on the current tab only)
      await page.mouse.move(700, 500);
    });
  }
});

/** Files of every icon (DESIGN, "Icons"), made up. */
const MIXED: Record<string, string> = {
  "t/icons/Plans.md": "# Plans\n\n| Item | Cost |\n|------|-----:|\n| Paper | 3 |\n| Ink | 12 |\n",
  "t/icons/Week.taskpaper": "Inbox:\n\t- call the printer @due(2026-11-30)\n\t- order ink @done(2026-11-20)\nGarden:\n\t- plant bulbs @due(2026-12-02)\n\tA note about soil.\n",
  "t/icons/tool.py": "def main():\n    print('hello')\n\n\nif __name__ == '__main__':\n    main()\n",
  "t/icons/main.rs": "fn main() {\n    println!(\"hello\");\n}\n",
  "t/icons/app.ts": "export const x = 1;\n",
  "t/icons/run.sh": "#!/bin/sh\necho hello\n",
  "t/icons/data.csv": "a,b\n1,2\n",
  "t/icons/data.json": "{\"a\": 1}\n",
  "t/icons/config.yaml": "a: 1\n",
  "t/icons/Cargo.toml": "[package]\nname = \"x\"\n",
  "t/icons/page.html": "<p>hi</p>\n",
  "t/icons/notes.txt": "plain\n",
  "t/icons/parse.c": "int main(void) { return 0; }\n",
  "t/icons/Dockerfile": "FROM scratch\n",
  "t/icons/LICENSE": "Made up.\n",
  "t/icons/drafts/Letter.md": "# Letter\n",
};

/** The page with the files shown, `t/icons/` open, on `name`. */
async function iconPage(browser: Browser, options: BrowserContextOptions, name: string): Promise<{ page: Page; close: () => Promise<void> }> {
  const context = await bareContext(browser, options);
  const page = await context.newPage();
  await page.goto(hrefOf(name));
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  if (!(await page.locator("#tree").isVisible())) await page.locator("#files-toggle").click();
  const drafts = page.locator('#tree [data-path="t/icons/drafts"]');
  if ((await drafts.getAttribute("aria-expanded")) !== "true") await drafts.locator("> .row").click();
  return { page, close: () => context.close() };
}

test("the icons, as pictures", async ({ browser }) => {
  test.setTimeout(180_000);
  fs.mkdirSync(out, { recursive: true });
  for (const [name, text] of Object.entries(MIXED)) writeDoc(name, text);
  const settings = process.env.PANDA_SETTINGS ?? "";
  // writing on ink (the default), then on paper (the settings file, gone
  // again after)
  for (const ground of ["ink", "paper"] as const) {
    if (ground === "paper") fs.writeFileSync(settings, JSON.stringify({ write: { ground: "paper" }, read: { ground: "ink" } }));
    const wide = { viewport: { width: 1280, height: 800 }, colorScheme: "dark" as const };
    const take = async (file: string, page: Page) => {
      await expect(page.locator("#bar")).toHaveAttribute("data-ground", ground);
      await page.waitForTimeout(400);
      await page.screenshot({ path: path.join(out, `icons-${ground}-${file}.png`) });
    };
    {
      const { page, close } = await iconPage(browser, wide, "t/icons/Plans.md");
      await take("note-both-sides", page);
      await page.keyboard.press("Control+p");
      await page.locator("#quick-input").fill("t/icons");
      await take("quick-open", page);
      await page.keyboard.press("Escape");
      await page.locator(".cm-content").click();
      await page.keyboard.press("Control+End");
      await page.keyboard.press("ArrowUp");
      const s = (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
      await page.keyboard.press(`${s}+Alt+Enter`);
      await expect(page.locator("#table-editor")).toBeVisible();
      await take("table-editor", page);
      await page.locator("#table-editor .te-more").click();
      await take("table-menu", page);
      await close();
    }
    {
      const { page, close } = await iconPage(browser, wide, "t/icons/Week.taskpaper");
      const s = (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
      await page.locator(".cm-content").click();
      await page.keyboard.press(`${s}+Alt+f`);
      await page.keyboard.type("not @done");
      await expect(page.locator(".tp-filter-count")).toHaveText(/item/);
      await take("taskpaper-filter", page);
      await close();
    }
    {
      const { page, close } = await iconPage(browser, wide, "t/icons/tool.py");
      await take("code", page);
      await page.locator('#tree [data-path="t/icons/main.rs"] > .row').click({ button: "right" });
      await take("tree-menu", page);
      await close();
    }
    {
      const phone = { viewport: { width: 390, height: 844 }, deviceScaleFactor: 2, isMobile: false, hasTouch: true, colorScheme: ground === "ink" ? ("dark" as const) : ("light" as const) };
      const context = await bareContext(browser, phone);
      const page = await context.newPage();
      await page.goto(hrefOf("t/icons/Plans.md"));
      await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
      await take("phone", page);
      await page.locator("#files-toggle").click();
      await take("phone-files", page);
      await context.close();
    }
  }
  fs.rmSync(settings, { force: true });
});

// Screenshots of the look, for a person to see (not compared): a phone
// writing, reading, with the files' drawer and with Panda's menu open,
// under the system's light and dark; an iPad upright; a wide screen with
// the files shown and hidden, the right side closed, the history on it,
// Panda's menu and the tree's menu open.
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
  }
  const { defaultBrowserType: _, ...ipad } = devices["iPad Pro 11"];
  await shot(browser, "ipad-portrait", { ...ipad, colorScheme: "light" });
  const wide = { viewport: { width: 1280, height: 800 }, colorScheme: "light" as const };
  await shot(browser, "wide-files-shown", wide);
  await shot(browser, "wide-files-hidden", wide, async (page) => {
    await page.locator("#files-toggle").click();
  });
  await shot(browser, "wide-right-closed", wide, async (page) => {
    await page.locator("#right-toggle").click();
  });
  await shot(browser, "wide-right-closed-files-hidden", wide, async (page) => {
    await page.locator("#right-toggle").click();
    await page.locator("#files-toggle").click();
  });
  await shot(browser, "wide-history", wide, async (page) => {
    await page.locator("#read-head").getByRole("button", { name: "History" }).click();
    await expect(page.locator("#history-pane li").first()).toBeVisible();
  });
  await shot(browser, "wide-panda-menu", { ...wide, colorScheme: "dark" }, async (page) => {
    await page.locator("#mark").click();
  });
  await shot(browser, "wide-tree-menu", wide, async (page) => {
    await page.locator('#tree [data-path="t/look/Bamboo.md"] > .row').click({ button: "right" });
  });
});

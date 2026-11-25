// Reading on a narrow window (under 720 px: one pane at a time, the
// Write/Read switch in the bar): a note opened while the Read pane shows
// is shown there, by whatever way it was opened, and its formulas are
// typeset. Run at a desktop's narrow window (600x800) in the three engines,
// and on the iPhone's profile.

import { expect, type Page } from "@playwright/test";

import { editorText, hrefOf, preview, test, writeDoc } from "./helpers";

const NARROW = { width: 600, height: 800 };

const panes = (page: Page) => page.getByRole("group", { name: "Write or read" });

async function read(page: Page): Promise<void> {
  await panes(page).getByRole("button", { name: "Read" }).click();
  await expect(page.locator("#preview-pane")).toBeVisible();
}

function notes(project: string, stem: string): { first: string; second: string; dir: string } {
  const dir = `t/${project}-${stem}`;
  writeDoc(`${dir}/first.md`, "# First note\n\nThe first.\n");
  writeDoc(`${dir}/second.md`, "# Second note\n\nThe second.\n");
  return { first: `${dir}/first.md`, second: `${dir}/second.md`, dir };
}

async function expectRead(page: Page, heading: string): Promise<void> {
  await expect(page.locator("#preview-pane")).toBeVisible();
  await expect(preview(page).locator("h1")).toHaveText(heading);
}

test.beforeEach(async ({ page }, info) => {
  test.skip(info.project.name === "ipad", "an iPad is wide");
  // (the desktop engines at a narrow window; the phone at its own size)
  if (info.project.name !== "iphone") await page.setViewportSize(NARROW);
});

test("a note opened from the menu while reading is shown", async ({ page }, info) => {
  const { first, dir } = notes(info.project.name, "read-menu");
  await page.goto(hrefOf(first));
  await expect.poll(() => editorText(page)).toContain("First note");
  await read(page);
  await expectRead(page, "First note");
  await page.locator("#files-toggle").click();
  await page.getByRole("combobox", { name: "Filter files by path" }).fill(`${dir} second`);
  await page.locator("#matches [role=option]").first().click();
  await expectRead(page, "Second note");
});

test("a note opened by quick open while reading is shown", async ({ page }, info) => {
  const { first, dir } = notes(info.project.name, "read-quick");
  await page.goto(hrefOf(first));
  await expect.poll(() => editorText(page)).toContain("First note");
  await read(page);
  await expectRead(page, "First note");
  await page.locator("#file").click();
  await page.locator("#quick-input").fill(`${dir} second`);
  await page.keyboard.press("Enter");
  await expectRead(page, "Second note");
});

test("a short note opened after a long one read to its end is shown", async ({ page }, info) => {
  const dir = `t/${info.project.name}-read-long`;
  const long = ["# Long note", "", ...Array.from({ length: 300 }, (_, i) => `Paragraph ${i} of the long note.\n`)].join("\n");
  writeDoc(`${dir}/long.md`, long);
  writeDoc(`${dir}/short.md`, "# Short note\n\nShort.\n");
  await page.goto(hrefOf(`${dir}/long.md`));
  await expect.poll(() => editorText(page)).toContain("Long note");
  await read(page);
  await expectRead(page, "Long note");
  await preview(page).locator("p").last().scrollIntoViewIfNeeded();
  await page.evaluate((h) => (location.hash = h), hrefOf(`${dir}/short.md`).slice(1));
  await expectRead(page, "Short note");
  await expect(preview(page).locator("h1")).toBeInViewport();
});

test("a note opened by the address while reading is shown",async ({ page }, info) => {
  const { first, second } = notes(info.project.name, "read-hash");
  await page.goto(hrefOf(first));
  await expect.poll(() => editorText(page)).toContain("First note");
  await read(page);
  await expectRead(page, "First note");
  await page.evaluate((h) => (location.hash = h), hrefOf(second).slice(1));
  await expectRead(page, "Second note");
  // and the page reloaded while reading
  await page.reload();
  await expect.poll(() => editorText(page).catch(() => "")).toContain("Second note");
  if (await panes(page).getByRole("button", { name: "Read" }).getAttribute("aria-pressed") !== "true") await read(page);
  await expectRead(page, "Second note");
});

test("formulas of a note opened while reading are typeset, and drawn in the editor after", async ({ page }, info) => {
  // (as a new browser: markup hidden, so that the editor draws formulas)
  await page.addInitScript(() => {
    try {
      localStorage.setItem("panda:markup", "hidden");
    } catch {
      // no storage: a new browser hides markup anyway
    }
  });
  const dir = `t/${info.project.name}-read-math`;
  const parts = ["# Formulas", ""];
  for (let i = 0; i < 20; i++) {
    parts.push(`Line ${i}: $a_${i} + b^{${i}}$ and $\\frac{x}{${i + 1}}$.`, "");
    if (i % 5 === 0) parts.push("$$", "\\begin{aligned} f(x) &= x^2 \\\\ g(x) &= \\sqrt{x} \\end{aligned}", "$$", "");
  }
  writeDoc(`${dir}/plain.md`, "# Plain\n\nNo formula.\n");
  writeDoc(`${dir}/math.md`, parts.join("\n"));
  await page.goto(hrefOf(`${dir}/plain.md`));
  await expect(page.locator(".cm-content")).toContainText("No formula");
  await read(page);
  await page.evaluate((h) => (location.hash = h), hrefOf(`${dir}/math.md`).slice(1));
  await expectRead(page, "Formulas");
  const f = preview(page);
  await expect(f.locator("span.math")).toHaveCount(44);
  await expect.poll(() => f.locator("span.math.math-pending").count(), { timeout: 20_000 }).toBe(0);
  const sized = () =>
    page.evaluate(() => {
      const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
      return Array.from(d.querySelectorAll("span.math mjx-container")).filter((c) => {
        const r = c.getBoundingClientRect();
        return r.width > 0 && r.height > 0;
      }).length;
    });
  await expect.poll(sized).toBe(44);
  await panes(page).getByRole("button", { name: "Write" }).click();
  await expect(page.locator(".cm-content .pd-math svg").first()).toBeVisible();
  await read(page);
  await expect.poll(sized).toBe(44);
});

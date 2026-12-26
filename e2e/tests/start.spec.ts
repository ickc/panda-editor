// The start screen (DESIGN, "The start screen"): shown while no note is
// open, with what one can do and the files opened last; gone as a note
// shows.

import { expect, type Page } from "@playwright/test";

import { docName, expectState, hrefOf, openDoc, test, writeDoc } from "./helpers";

const start = (page: Page) => page.getByRole("region", { name: "Start" });
const line = (page: Page, name: string | RegExp) => start(page).getByRole("button", { name });

async function closeTab(page: Page): Promise<void> {
  await page.keyboard.press("F1");
  await page.getByRole("dialog", { name: "Run a command" }).getByRole("combobox").fill("close this tab");
  await page.keyboard.press("Enter");
  await expect(page).toHaveTitle("Panda");
}

test("no note open: the start screen in the panes' place, the files opened last first; a click opens one and it goes", async ({ page }, info) => {
  const [a, b, gone] = ["first", "second", "gone"].map((n) => docName(info, `start ${n}`)) as [string, string, string];
  writeDoc(a, "# a\n");
  writeDoc(b, "# b\n");
  writeDoc(gone, "# gone\n");
  await openDoc(page, a, "# a\n");
  await expect(start(page)).toBeHidden();
  await page.goto(hrefOf(b));
  await expect(page).toHaveTitle(`${b} · Panda`);
  await closeTab(page);
  await expect(start(page)).toBeVisible();
  // nothing to preview, nothing to preview it with
  for (const id of ["#editor", "#preview-pane", "#preview-toggle"]) await expect(page.locator(id)).toBeHidden();
  const files = start(page).getByRole("list").nth(1).getByRole("button");
  await expect(files.nth(0)).toHaveAttribute("title", b);
  await expect(files.nth(1)).toHaveAttribute("title", a);
  // a reload with none open shows it again
  await page.addInitScript(() => {
    const told: string[] = ((window as unknown as { told: string[] }).told = []);
    const add = WebSocket.prototype.addEventListener;
    window.WebSocket = class extends WebSocket {
      constructor(url: string | URL, protocols?: string | string[]) {
        super(url, protocols);
        add.call(this, "message", (e) => void told.push(String((e as MessageEvent).data)));
      }
    };
  });
  await page.reload();
  await expect(files.nth(0)).toHaveAttribute("title", b);
  // (a note made by another program between the press and the release: the
  // click still counts)
  const other = docName(info, "start other");
  const told = page.waitForFunction((name) => (window as unknown as { told?: string[] }).told?.some((m) => m.includes(name)), other);
  await files.nth(1).hover();
  await page.mouse.down();
  writeDoc(other, "# other\n");
  await told;
  await page.mouse.up();
  await expect(page).toHaveTitle(`${a} · Panda`);
  await expect(start(page)).toBeHidden();
  await expect(page.locator("#editor")).toBeVisible();
  await expect(page.locator("#preview-toggle")).toBeVisible();
  await expectState(page, "saved");
});

test("its lines: a new note's name is typed in the files, a file is opened by its name, the manual opens on the web", async ({ page, context }, info) => {
  const a = docName(info, "start lines");
  writeDoc(a, "# a\n");
  await openDoc(page, a, "# a\n");
  await closeTab(page);
  await line(page, /^Open a file by name/).click();
  await expect(page.getByRole("dialog", { name: /Open a file/ })).toBeVisible();
  await page.keyboard.press("Escape");
  // the files hidden: shown for the name
  await page.locator("#files-toggle").click();
  await expect(page.locator("#sidebar")).toBeHidden();
  await line(page, "New note").click();
  await expect(page.locator("#tree input")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(start(page)).toBeVisible();
  // (no application here: the manual on the web, nothing of it fetched)
  await context.route(/github\.io/, (r) => r.fulfill({ body: "the manual" }));
  const [web] = await Promise.all([context.waitForEvent("page"), line(page, "Read the manual").click()]);
  await expect.poll(() => web.url()).toBe("https://ickc.github.io/panda-editor/");
});

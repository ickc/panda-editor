// The tab strip (DESIGN, "Tabs inside one page": the strip; ui/src/strip.ts,
// tabnames.ts): from two tabs on, under the bar, gone again at one (the
// page as it was, to the pixel); each tab's icon, name, folders when two
// share a name, a dot while a tab's typing is not on disk (a hidden one's
// too); a click shows a tab, a middle click or the × closes it (one not
// shown closes without disturbing the one shown); too many to fit, the row
// scrolls and keeps the current tab in view; a drag with the mouse moves a
// tab, Escape puts it back; the keys (a tab list's, the ARIA practice's).
// On a phone there is no strip: quick open's open tabs each have a × (and
// Shift-Delete). On a tablet the × is always there, for a finger.

import { expect, type Locator, type Page } from "@playwright/test";

import { editorText, expectOnDisk, hrefOf, test, toEnd, writeDoc } from "./helpers";
import { relay } from "./relay";

const WIDE = { width: 1280, height: 800 };
const PHONE = { width: 390, height: 844 };

const small = (project: string) => project === "iphone" || project === "ipad";

async function mod(page: Page): Promise<string> {
  return (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
}

/** The note shown, as the window's title says it. */
async function shows(page: Page, name: string): Promise<void> {
  await expect(page).toHaveTitle(`${name} · Panda`);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
}

/** Opens `name` in a new tab from quick open (Command-Enter, Ctrl-Enter). */
async function inNewTab(page: Page, name: string): Promise<void> {
  const m = await mod(page);
  await page.keyboard.press(`${m}+p`);
  const dialog = page.locator("#quick-open");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(name);
  await expect(dialog.locator("[role=option]").first()).toHaveAttribute("data-path", name);
  await page.keyboard.press(`${m}+Enter`);
  await expect(dialog).toBeHidden();
  await shows(page, name);
}

/** Runs a command of the command list by its name. */
async function run(page: Page, name: string): Promise<void> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(name);
  await expect(dialog.locator(`[role=option][data-path="${name}"]`)).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(dialog).toBeHidden();
}

function notes(dir: string, names: string[]): string[] {
  return names.map((n) => {
    const p = n.includes(".") ? `${dir}/${n}` : `${dir}/${n}.md`;
    writeDoc(p, `# ${n}\n\nThe note ${n}.\n`);
    return p;
  });
}

const strip = (page: Page) => page.getByRole("tablist", { name: "Tabs" });
const tab = (page: Page, path: string) => page.locator(`#strip [role=tab][data-path="${path}"]`);

/** The strip's tabs, in their order on screen: their paths. */
function order(page: Page): Promise<string[]> {
  return page.locator("#strip [role=tab]").evaluateAll((es) =>
    es
      .map((e) => ({ x: e.getBoundingClientRect().left, p: (e as HTMLElement).dataset["path"] ?? "" }))
      .sort((a, b) => a.x - b.x)
      .map((e) => e.p),
  );
}

/** What each tab says: its name, and its folder after a space when it has one. */
function words(page: Page): Promise<string[]> {
  return page.locator("#strip [role=tab]").evaluateAll((es) =>
    es.map((e) => [e.querySelector(".tab-name")?.textContent ?? "", e.querySelector(".tab-folder")?.textContent ?? ""].filter((x) => x !== "").join(" ")),
  );
}

async function openFirst(page: Page, name: string): Promise<void> {
  await page.setViewportSize(WIDE);
  await page.goto(hrefOf(name));
  await shows(page, name);
  await expect(page.locator(".cm-content")).toBeVisible();
}

/** Where the text and the preview begin, and the bar's place. */
function places(page: Page): Promise<number[]> {
  return page.evaluate(() =>
    ["#bar", "#editor", "#preview-pane", "#sidebar", "#right-sidebar"].map((s) => {
      const r = document.querySelector(s)!.getBoundingClientRect();
      return Math.round(r.top * 10) / 10 + Math.round(r.height * 10) / 1000;
    }),
  );
}

/** The middle of `l` on screen. */
async function middle(l: Locator): Promise<{ x: number; y: number }> {
  const b = (await l.boundingBox())!;
  return { x: b.x + b.width / 2, y: b.y + b.height / 2 };
}

test("the strip shows from two tabs and goes at one; its names, the folders of the same name, a tab list's roles", async ({ page }, info) => {
  test.skip(small(info.project.name), "a wide window's");
  const dir = `t/${info.project.name}-strip-names`;
  const [a, tool, one, two] = notes(dir, ["a", "tool.py", "one/note", "two/note"]);
  writeDoc(`${dir}/deep/x/two/note.md`, "# deep\n");
  await openFirst(page, a!);
  await expect(page.locator("#strip")).toBeHidden();
  const before = await places(page);
  await inNewTab(page, tool!);
  await expect(strip(page)).toBeVisible();
  await expect(page.locator("#strip [role=tab]")).toHaveCount(2);
  // the text moved down by the strip's height, the sidebars not
  const after = await places(page);
  expect(after[1]).toBeGreaterThan(before[1]! + 30);
  expect(after[0]).toBe(before[0]);
  // a note without .md, another file with its extension, its icon
  expect(await words(page)).toEqual(["a", "tool.py"]);
  await expect(tab(page, tool!).locator(".tab-mark .icon")).toHaveAttribute("data-icon", "brand-python");
  await expect(tab(page, a!).locator(".tab-mark .icon")).toHaveAttribute("data-icon", "file-text");
  // (a, the note shown at the start, is the temporary tab: its tooltip
  // says so; the path first)
  await expect(tab(page, a!)).toHaveAttribute("title", new RegExp(`^${a!} \\(temporary`));
  await expect(tab(page, tool!)).toHaveAttribute("title", tool!);
  // two of one name: their folders, the shortest end that tells them apart
  await inNewTab(page, one!);
  expect(await words(page)).toEqual(["a", "tool.py", "note"]);
  await inNewTab(page, two!);
  expect(await words(page)).toEqual(["a", "tool.py", "note …/one", "note …/two"]);
  await inNewTab(page, `${dir}/deep/x/two/note.md`);
  expect(await words(page)).toEqual(["a", "tool.py", "note …/one", `note …/${info.project.name}-strip-names/two`, "note …/x/two"]);
  // a tab list: one selected, one tab stop, the panel labelled by it
  const tabs = page.locator("#strip [role=tab]");
  await expect(tabs.and(page.locator('[aria-selected="true"]'))).toHaveCount(1);
  await expect(tab(page, `${dir}/deep/x/two/note.md`)).toHaveAttribute("aria-selected", "true");
  await expect(tab(page, `${dir}/deep/x/two/note.md`)).toHaveAttribute("tabindex", "0");
  await expect(page.locator('#strip [role=tab][tabindex="0"]')).toHaveCount(1);
  const id = await tab(page, `${dir}/deep/x/two/note.md`).getAttribute("id");
  await expect(page.locator("#work")).toHaveAttribute("aria-labelledby", id!);
  await expect(page.getByRole("tab", { name: "note, …/x/two" })).toHaveCount(1);
  // closed down to one: the strip goes, the page as it was
  for (let i = 0; i < 4; i++) await run(page, "tab.close");
  await expect(page.locator("#strip")).toBeHidden();
  expect(await places(page)).toEqual(before);
  await expect(page.locator("#work")).not.toHaveAttribute("aria-labelledby", /./);
});

test("a click shows a tab, a middle click and the × close one; one not shown closes without disturbing the one shown", async ({ page }, info) => {
  test.skip(small(info.project.name), "a wide window's");
  test.setTimeout(60_000);
  const net = await relay(page);
  const dir = `t/${info.project.name}-strip-click`;
  const [a, b, c, d] = notes(dir, ["a", "b", "c", "d"]);
  await openFirst(page, a!);
  for (const n of [b, c, d]) await inNewTab(page, n!);
  // a click: the tab shows, the focus in its text (it was in the text)
  await toEnd(page);
  await tab(page, b!).click();
  await shows(page, b!);
  await expect(tab(page, b!)).toHaveAttribute("aria-selected", "true");
  await expect(page.locator(".cm-content")).toBeFocused();
  // the × shows on the current tab, and on another under the pointer
  await expect(tab(page, b!).locator(".tab-close")).toBeVisible();
  await expect(tab(page, c!).locator(".tab-close")).toBeHidden();
  await tab(page, c!).hover();
  await expect(tab(page, c!).locator(".tab-close")).toBeVisible();
  // typing in b, not on disk yet (the network away), then d shown: b's
  // dot, hidden
  net.state.block = true;
  await net.kill();
  await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
  await toEnd(page);
  await page.keyboard.type("typed in b");
  await expect(tab(page, b!)).toHaveAttribute("data-unsaved", "");
  await tab(page, d!).click();
  await expect(page).toHaveTitle(`${d} · Panda`);
  await expect(tab(page, b!)).toHaveAttribute("data-unsaved", "");
  await expect(tab(page, b!)).toHaveAttribute("aria-label", "b, not on disk yet");
  await expect(tab(page, d!)).not.toHaveAttribute("data-unsaved", "");
  // b closed by its × while hidden: d stays, with what is typed in it
  await toEnd(page);
  await page.keyboard.type("typed in d");
  await tab(page, b!).hover();
  await tab(page, b!).locator(".tab-close").click();
  await expect(tab(page, b!)).toHaveCount(0);
  await expect(page).toHaveTitle(`${d} · Panda`);
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.keyboard.type("!");
  net.state.block = false;
  await expectOnDisk(b!, "# b\n\nThe note b.\ntyped in b");
  await expectOnDisk(d!, "# d\n\nThe note d.\ntyped in d!");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  await expect(page.locator("#strip [data-unsaved]")).toHaveCount(0);
  // a middle click on a tab not shown: it closes, d stays
  await tab(page, a!).click({ button: "middle" });
  await expect(tab(page, a!)).toHaveCount(0);
  await expect(page).toHaveTitle(`${d} · Panda`);
  // the current one's ×: the one on its right shows, else its left
  expect(await order(page)).toEqual([c, d]);
  await tab(page, d!).locator(".tab-close").click();
  await shows(page, c!);
  // the last tab: no strip, nothing to close
  await expect(page.locator("#strip")).toBeHidden();
  await expect.poll(() => editorText(page)).toBe("# c\n\nThe note c.\n");
});

test("too many tabs to fit: the strip scrolls sideways and keeps the current tab in view", async ({ page }, info) => {
  test.skip(small(info.project.name), "a wide window's");
  test.setTimeout(60_000);
  const dir = `t/${info.project.name}-strip-many`;
  const names = Array.from({ length: 30 }, (_, i) => `a rather long name ${String(i + 1).padStart(2, "0")}`);
  const paths = notes(dir, names);
  await openFirst(page, paths[0]!);
  await inNewTab(page, paths[1]!);
  // the thirty as a reload brings them back (the browser tab's storage,
  // written before the page's scripts run: the page writes its own when
  // it is left)
  await run(page, "tab.previous");
  await shows(page, paths[0]!);
  const id = await page.evaluate(() => (JSON.parse(sessionStorage.getItem("panda:tabs")!) as { library: string }).library);
  await page.context().addInitScript(
    ({ library, all }) => {
      if (sessionStorage.getItem("strip-test") !== null) return;
      sessionStorage.setItem("strip-test", "");
      sessionStorage.setItem("panda:tabs", JSON.stringify({ library, paths: all, current: all[0] }));
    },
    { library: id, all: paths },
  );
  await page.reload();
  await expect(page.locator("#strip [role=tab]")).toHaveCount(30);
  await shows(page, paths[0]!);
  const s = page.locator("#strip");
  // one row, of the same height, scrolling: no tab squeezed
  expect(await s.evaluate((e) => e.scrollWidth > e.clientWidth + 100)).toBe(true);
  const heights = await page.locator("#strip [role=tab]").evaluateAll((es) => [...new Set(es.map((e) => Math.round(e.getBoundingClientRect().top)))]);
  expect(heights).toHaveLength(1);
  const widths = await page.locator("#strip .tab-name").evaluateAll((es) => es.map((e) => e.scrollWidth - e.clientWidth));
  expect(Math.max(...widths), "every name whole").toBeLessThanOrEqual(0);
  const inView = (p: string) =>
    tab(page, p).evaluate((t) => {
      const r = t.getBoundingClientRect();
      const b = t.parentElement!.getBoundingClientRect();
      // (a scroll is in whole pixels in WebKit)
      return r.left >= b.left - 1 && r.right <= b.right + 1;
    });
  expect(await inView(paths[0]!)).toBe(true);
  // the previous tab from the first: the last, in view
  await run(page, "tab.previous");
  await shows(page, paths[29]!);
  await expect.poll(() => inView(paths[29]!)).toBe(true);
  expect(await inView(paths[0]!)).toBe(false);
  // from the keys too, the focus on the strip
  await tab(page, paths[29]!).focus();
  await page.keyboard.press("Home");
  await shows(page, paths[0]!);
  await expect.poll(() => inView(paths[0]!)).toBe(true);
  await expect(tab(page, paths[0]!)).toBeFocused();
  // and from quick open, a tab far along
  await page.locator("#file").click();
  await page.locator(`#quick-list [role=option][data-path="${paths[20]}"]`).click();
  await shows(page, paths[20]!);
  await expect.poll(() => inView(paths[20]!)).toBe(true);
});

test("a tab dragged with the mouse moves along the strip, its order kept; Escape puts it back", async ({ page }, info) => {
  test.skip(small(info.project.name), "a wide window's");
  const dir = `t/${info.project.name}-strip-drag`;
  const [a, b, c, d] = notes(dir, ["a", "b", "c", "d"]);
  await openFirst(page, a!);
  for (const n of [b, c, d]) await inNewTab(page, n!);
  await tab(page, b!).click();
  await shows(page, b!);
  await toEnd(page);
  // a dragged past c: it follows the pointer, c makes room; dropped there
  const from = await middle(tab(page, a!));
  const to = await middle(tab(page, c!));
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  for (let i = 1; i <= 10; i++) await page.mouse.move(from.x + ((to.x + 10 - from.x) * i) / 10, from.y);
  await expect(tab(page, a!)).toHaveClass(/dragged/);
  await page.mouse.up();
  await expect.poll(() => order(page)).toEqual([b, c, a, d]);
  // (a drag is no click: b is still shown, the focus in its text)
  await expect(page).toHaveTitle(`${b} · Panda`);
  await expect(page.locator(".cm-content")).toBeFocused();
  // the order is the group's: the next tab after b is c, and a reload keeps it
  await run(page, "tab.next");
  await shows(page, c!);
  await page.reload();
  await shows(page, c!);
  await expect.poll(() => order(page)).toEqual([b, c, a, d]);
  // d dragged to the start, then Escape: back where it was, nothing shown
  const dd = await middle(tab(page, d!));
  const start = await middle(tab(page, b!));
  await page.mouse.move(dd.x, dd.y);
  await page.mouse.down();
  for (let i = 1; i <= 10; i++) await page.mouse.move(dd.x + ((start.x - 20 - dd.x) * i) / 10, dd.y);
  await expect(tab(page, b!)).toHaveAttribute("style", /translateX/);
  await page.keyboard.press("Escape");
  await page.mouse.up();
  await expect.poll(() => order(page)).toEqual([b, c, a, d]);
  await expect(page).toHaveTitle(`${c} · Panda`);
  await expect(page.locator('#strip [style*="translate"]')).toHaveCount(0);
  // a press that hardly moves is a click
  const aa = await middle(tab(page, a!));
  await page.mouse.move(aa.x, aa.y);
  await page.mouse.down();
  await page.mouse.move(aa.x + 2, aa.y);
  await page.mouse.up();
  await shows(page, a!);
  expect(await order(page)).toEqual([b, c, a, d]);
});

test("the keys: Left and Right, Home and End show the tab beside, Delete closes it, Enter goes to its text", async ({ page }, info) => {
  test.skip(small(info.project.name), "a wide window's");
  const dir = `t/${info.project.name}-strip-keys`;
  const [a, b, c] = notes(dir, ["a", "b", "c"]);
  await openFirst(page, a!);
  for (const n of [b, c]) await inNewTab(page, n!);
  // the strip's one tab stop is the current tab: Tab from the bar's last
  // control reaches it
  await page.locator("#right-toggle").focus();
  await page.keyboard.press("Tab");
  await expect(tab(page, c!)).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await shows(page, b!);
  await expect(tab(page, b!)).toBeFocused();
  await expect(tab(page, b!)).toHaveAttribute("tabindex", "0");
  await expect(tab(page, c!)).toHaveAttribute("tabindex", "-1");
  await page.keyboard.press("Home");
  await shows(page, a!);
  await page.keyboard.press("ArrowLeft");
  await shows(page, c!);
  await page.keyboard.press("ArrowRight");
  await shows(page, a!);
  await page.keyboard.press("End");
  await shows(page, c!);
  await expect(tab(page, c!)).toBeFocused();
  // Delete: closed, the focus on the tab shown now
  await page.keyboard.press("Delete");
  await shows(page, b!);
  await expect(tab(page, c!)).toHaveCount(0);
  await expect(tab(page, b!)).toBeFocused();
  // Enter: into its text
  await page.keyboard.press("Enter");
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.keyboard.type("x");
  await expect.poll(() => editorText(page)).toContain("x");
  // Backspace on the last two: the strip goes, the focus in the text
  await tab(page, b!).focus();
  await page.keyboard.press("Backspace");
  await shows(page, a!);
  await expect(page.locator("#strip")).toBeHidden();
  await expect(page.locator(".cm-content")).toBeFocused();
});

test("a tablet: the strip, the × on every tab for a finger", async ({ page }, info) => {
  test.skip(info.project.name !== "ipad", "an iPad's");
  const dir = `t/${info.project.name}-strip-tablet`;
  const [a, b] = notes(dir, ["a", "b"]);
  await page.goto(hrefOf(a!));
  await shows(page, a!);
  await page.locator("#file").click();
  await page.locator("#quick-input").fill(b!);
  await expect(page.locator("#quick-list [role=option]").first()).toHaveAttribute("data-path", b!);
  await page.keyboard.press(`${await mod(page)}+Enter`);
  await shows(page, b!);
  await expect(strip(page)).toBeVisible();
  const close = tab(page, a!).locator(".tab-close");
  await expect(close).toBeVisible();
  expect((await close.boundingBox())!.width).toBeGreaterThanOrEqual(32);
  await close.tap();
  await expect(tab(page, a!)).toHaveCount(0);
  await expect(page.locator("#strip")).toBeHidden();
  await shows(page, b!);
});

test("a phone: no strip; quick open's open tabs each have a × that closes the tab and keeps the list", async ({ page, hasTouch }, info) => {
  test.skip(info.project.name === "ipad" || (!small(info.project.name) && info.project.name !== "chromium"), "a phone's (and Chromium's at a phone's width)");
  if (!small(info.project.name)) await page.setViewportSize(PHONE);
  const dir = `t/${info.project.name}-strip-phone`;
  const [a, b, c] = notes(dir, ["a", "b", "c"]);
  await page.goto(hrefOf(a!));
  await shows(page, a!);
  const m = await mod(page);
  for (const n of [b, c]) {
    await page.locator("#file").click();
    await page.locator("#quick-input").fill(n!);
    await expect(page.locator("#quick-list [role=option]").first()).toHaveAttribute("data-path", n!);
    await page.keyboard.press(`${m}+Enter`);
    await shows(page, n!);
  }
  await expect(page.locator("#strip")).toBeHidden();
  await page.locator("#file").click();
  const options = page.locator("#quick-list [role=option]");
  await expect(options.nth(0)).toHaveAttribute("data-path", a!);
  await expect(page.locator("#quick-list li.open-tab")).toHaveCount(3);
  // a finger's size
  const x = page.locator(`#quick-list li[data-path="${a}"] .close-tab`);
  const box = (await x.boundingBox())!;
  expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(hasTouch ? 44 : 36);
  if (hasTouch) await x.tap();
  else await x.click();
  // closed, the list still open, its rows drawn again
  await expect(page.locator("#quick-open")).toBeVisible();
  await expect(page.locator("#quick-list li.open-tab")).toHaveCount(2);
  await expect(page.locator("#quick-summary")).toHaveText(`The tab of ${a} is closed.`);
  await expect(page).toHaveTitle(`${c} · Panda`);
  // the keys: Shift-Delete on the one chosen (the current tab: the one
  // beside shows)
  await page.locator("#quick-input").fill(c!);
  await expect(options.first()).toHaveAttribute("data-path", c!);
  await page.keyboard.press("Shift+Delete");
  await expect(page.locator("#quick-list li.open-tab")).toHaveCount(0);
  await expect(page.locator("#quick-list .close-tab")).toHaveCount(0);
  await expect(page.locator("#quick-open")).toBeVisible();
  await expect(page).toHaveTitle(`${b} · Panda`);
  await page.keyboard.press("Escape");
  await expect(page.locator("#quick-open")).toBeHidden();
  await expect.poll(() => editorText(page)).toBe("# b\n\nThe note b.\n");
});

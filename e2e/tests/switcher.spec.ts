// The library switcher (DESIGN, "The library switcher"; switcher.ts): the
// library's name at the top of the files a button with a chevron when an
// application around the server switches libraries; its list the page's
// own menu (the current library first and marked, where each is, a dot for
// one a window shows, "Open a folder…" last), the drawer's width on a
// phone; Ctrl-R, the application's key; a switch asked only when every
// typing is confirmed; a library that cannot be reached said in its row's
// place, with "Pick it again…" and "Forget"; Forget in a row's own menu;
// in a browser, the name alone.
//
// Each project has a server of its own with a made-up application around
// it (scripts/e2e: PANDA_SWITCHER/PROJECT, `switcher_host`, whose
// libraries are names only and which writes what it is asked to
// `record`), since forgetting changes its list; the tests of a project run
// in order.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { library, server, test } from "./helpers";

const SWITCHER = process.env.PANDA_SWITCHER ?? "";

test.describe.configure({ mode: "serial" });

/** The project's own server, its library (Notes) and what its made-up
 * application was asked. */
function own(project: string): { url: string; library: string; record: string } {
  const dir = path.join(SWITCHER, project);
  return { url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(), library: path.join(dir, "Notes"), record: path.join(dir, "record") };
}

/** What the application was asked, one line each. */
function asked(project: string): string[] {
  return fs.readFileSync(own(project).record, "utf8").split("\n").filter((l) => l !== "");
}

const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });
const button = (page: Page) => page.locator("#library-switch");
const list = (page: Page) => page.getByRole("menu", { name: "Libraries" });
const named = (page: Page, name: string) => page.getByRole("menuitemradio", { name: new RegExp(`^${name.replace(".", "\\.")}`) });
const row = (page: Page, name: string) => list(page).locator(named(page, name));
const answer = (page: Page) => page.locator("#notice .answers");

/** The project's note open, the library's name in view (the files shown:
 * on a phone the drawer, on a tablet the column). */
async function open(page: Page, project: string): Promise<void> {
  fs.writeFileSync(path.join(own(project).library, "note.md"), "# A note\n");
  await page.goto(`${own(project).url}/#note.md`);
  await expect(line(page, "# A note").first()).toBeVisible({ timeout: 20_000 });
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved|saving/);
  await expect(button(page)).toBeAttached();
  if (!(await button(page).isVisible())) await page.locator("#files-toggle").click();
  await expect(button(page)).toBeVisible();
}

/** The name in view again: on a phone the drawer opened (closed, it is
 * off the screen but still laid out), elsewhere the files shown. */
async function showName(page: Page, project: string): Promise<void> {
  const toggle = page.locator("#files-toggle");
  if (project === "iphone") {
    if ((await toggle.getAttribute("aria-expanded")) !== "true") await toggle.click();
  } else if (!(await button(page).isVisible())) await toggle.click();
  await expect(button(page)).toBeVisible();
}

test("the name is the switcher: the list, its rows, the current one first and marked, Open a folder last; a phone's the drawer's width", async ({ page }, info) => {
  const p = info.project.name;
  await open(page, p);
  // the name, a button with its chevron; the plain name hidden
  await expect(page.locator("#library")).toBeHidden();
  await expect(button(page).locator(".name")).toHaveText("Notes");
  await expect(button(page).locator(".chevron")).toBeVisible();
  await expect(button(page)).toHaveAttribute("aria-haspopup", "menu");
  await button(page).click();
  await expect(list(page)).toBeVisible();
  await expect(button(page)).toHaveAttribute("aria-expanded", "true");
  // the current library first, marked and with the focus; the others in
  // the application's order; Open a folder last
  const rows = list(page).getByRole("menuitemradio");
  await expect(rows).toHaveCount(5);
  expect(await rows.locator(".label").evaluateAll((ls) => ls.map((l) => l.firstChild?.textContent))).toEqual(["Notes", "Research", "Panda", "Old notes", "Letter.md"]);
  await expect(row(page, "Notes")).toHaveAttribute("aria-checked", "true");
  await expect(row(page, "Research")).toHaveAttribute("aria-checked", "false");
  await expect(row(page, "Notes")).toBeFocused();
  const items = list(page).getByRole("menuitem");
  await expect(items.last()).toHaveText("Open a folder…");
  // where each is, in small grey words (none for one the application
  // does not place); the dot of one a window shows; the icons
  await expect(row(page, "Research").locator(".detail")).toHaveText("Made up › Documents");
  await expect(row(page, "Letter.md").locator(".detail")).toHaveCount(0);
  await expect(row(page, "Research").locator(".dot")).toHaveCount(1);
  await expect(row(page, "Old notes").locator(".dot")).toHaveCount(0);
  await expect(row(page, "Research")).toHaveAccessibleName(/open in a window/);
  await expect(row(page, "Panda").locator("img.mark-icon")).toHaveCount(1);
  await expect(row(page, "Research").locator('.icon[data-icon="folder"]')).toHaveCount(1);
  await expect(row(page, "Letter.md").locator('.icon[data-icon="file-text"]')).toHaveCount(1);
  // a "⋯" (Forget) only where the application allows forgetting
  const more = (name: string) => list(page).locator(".pd-menu-row", { has: named(page, name) }).locator("button.more");
  await expect(more("Research")).toHaveCount(1);
  await expect(more("Notes")).toHaveCount(0);
  await expect(more("Panda")).toHaveCount(0);
  // no address, no path, no secret of another library in the page
  expect(await list(page).innerHTML()).not.toContain("http");
  if (p === "iphone") {
    // in the drawer, its width, rows a finger can hit
    const drawer = (await page.locator("#sidebar").boundingBox())!;
    const menu = (await list(page).boundingBox())!;
    expect(menu.width).toBeGreaterThan(drawer.width - 12);
    for (const r of await rows.all()) expect((await r.boundingBox())!.height).toBeGreaterThanOrEqual(44);
  }
  await page.screenshot({ path: info.outputPath("list.png") });
  // Escape: closed, the focus where it was
  await page.keyboard.press("Escape");
  await expect(list(page)).toBeHidden();
  await expect(button(page)).toHaveAttribute("aria-expanded", "false");
  // a click on the name again closes it
  await button(page).click();
  await expect(list(page)).toBeVisible();
  await button(page).click();
  await expect(list(page)).toBeHidden();
  expect(asked(p)).toEqual([]);
});

test("Ctrl-R and the command list open it, with the files hidden too; its keys are a menu's; closed, the focus is back in the text", async ({ page }, info) => {
  const p = info.project.name;
  test.skip(p === "iphone", "a phone's keyboard: the other projects check the keys");
  await open(page, p);
  // the command, its key the application's
  await page.keyboard.press("F1");
  const commands = page.getByRole("dialog", { name: "Run a command" });
  await commands.getByRole("combobox").fill("library.switch");
  const offered = commands.locator('[role=option][data-path="library.switch"]');
  await expect(offered).toContainText("Switch library…");
  // (keys are shown only with a keyboard: not on a tablet's touch screen)
  if (p !== "ipad") await expect(offered.locator(".keys")).toHaveText("Ctrl-R");
  await offered.click();
  await expect(list(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(list(page)).toBeHidden();
  // the files hidden: no second button, the key only
  await page.locator("#files-toggle").click();
  await expect(button(page)).toBeHidden();
  await line(page, "# A note").first().click();
  await page.keyboard.press("Control+r");
  await expect(list(page)).toBeVisible();
  await expect(row(page, "Notes")).toBeFocused();
  // (not a reload: the page is the same)
  await expect(line(page, "# A note").first()).toBeVisible();
  await page.keyboard.press("ArrowDown");
  await expect(row(page, "Research")).toBeFocused();
  await page.keyboard.press("End");
  await expect(list(page).getByRole("menuitem", { name: "Open a folder…" })).toBeFocused();
  await page.keyboard.press("Home");
  await expect(row(page, "Notes")).toBeFocused();
  await page.keyboard.press("l");
  await expect(row(page, "Letter.md")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(list(page)).toBeHidden();
  await expect(page.locator(".cm-content")).toBeFocused();
  // the files shown again for the tests after
  await page.locator("#files-toggle").click();
  await expect(button(page)).toBeVisible();
  expect(asked(p)).toEqual([]);
});

test("a switch is asked of the application, by the pointer and by the keys; the current library asks nothing; Open a folder asks for the picker", async ({ page }, info) => {
  const p = info.project.name;
  await open(page, p);
  const before = asked(p).length;
  await button(page).click();
  await row(page, "Research").click();
  await expect(list(page)).toBeHidden();
  await expect.poll(() => asked(p).slice(before)).toEqual(["switch Research"]);
  // the current one: closed, nothing asked
  await button(page).click();
  await row(page, "Notes").click();
  await expect(list(page)).toBeHidden();
  // the picker
  await button(page).click();
  await list(page).getByRole("menuitem", { name: "Open a folder…" }).click();
  await expect(list(page)).toBeHidden();
  await expect.poll(() => asked(p).slice(before)).toEqual(["switch Research", "open-folder"]);
  if (p !== "iphone") {
    await button(page).click();
    await expect(row(page, "Notes")).toBeFocused();
    await page.keyboard.press("ArrowDown");
    await page.keyboard.press("Enter");
    await expect(list(page)).toBeHidden();
    await expect.poll(() => asked(p).slice(before)).toEqual(["switch Research", "open-folder", "switch Research"]);
  }
  await expect(answer(page)).not.toContainText("switch");
});

test("typing the server has not confirmed: the switch does not happen, the page says why; confirmed, it does", async ({ page }, info) => {
  const p = info.project.name;
  // the page's pushes held back, as on a network that lost them for a
  // while; everything else passes
  let hold = false;
  const held: (() => void)[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const s = ws.connectToServer();
    ws.onMessage((m) => {
      const send = () => s.send(m);
      if (hold && typeof m === "string" && m.includes('"t":"push"')) held.push(send);
      else send();
    });
    s.onMessage((m) => ws.send(m));
  });
  await open(page, p);
  const before = asked(p).length;
  hold = true;
  // (a phone's drawer closed, over the text)
  if (p === "iphone") {
    await page.keyboard.press("Escape");
    await expect(page.locator("#files-toggle")).toHaveAttribute("aria-expanded", "false");
  }
  await line(page, "# A note").first().click();
  await page.keyboard.press("End");
  await page.keyboard.type(" typed");
  await expect.poll(() => held.length).toBeGreaterThan(0);
  await showName(page, p);
  await button(page).click();
  await row(page, "Research").click();
  await expect(answer(page)).toHaveText("Your last typing in note.md has not reached Panda yet: the switch waits until it has.");
  await expect(list(page)).toBeHidden();
  // nothing else: no switch asked, the text as typed
  await page.waitForTimeout(300);
  expect(asked(p).slice(before)).toEqual([]);
  await expect(line(page, "# A note typed").first()).toBeAttached();
  // the typing reaches the server: the switch is asked
  hold = false;
  for (const send of held.splice(0)) send();
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  await showName(page, p);
  await button(page).click();
  await row(page, "Research").click();
  await expect.poll(() => asked(p).slice(before)).toEqual(["switch Research"]);
});

test("a library that cannot be reached: one sentence in its row's place, Pick it again and Forget; the window stays", async ({ page }, info) => {
  const p = info.project.name;
  await open(page, p);
  const before = asked(p).length;
  await button(page).click();
  await row(page, "Old notes").click();
  // the list again, the row replaced by why and what can be done
  await expect(list(page)).toBeVisible();
  await expect(list(page).locator("button.note")).toHaveText("Old notes cannot be reached: its folder was moved or removed.");
  const again = list(page).getByRole("menuitem", { name: "Pick it again…" });
  await expect(again).toBeFocused();
  await expect(button(page)).toHaveAttribute("aria-expanded", "true");
  await expect(again).toHaveAccessibleDescription("Old notes cannot be reached: its folder was moved or removed.");
  await expect(list(page).getByRole("menuitem", { name: "Forget" })).toBeVisible();
  await expect(row(page, "Old notes")).toHaveCount(0);
  await expect(line(page, "# A note").first()).toBeVisible();
  await page.screenshot({ path: info.outputPath("unreachable.png") });
  // Pick it again: the picker at its place
  await again.click();
  await expect(list(page)).toBeHidden();
  await expect.poll(() => asked(p).slice(before)).toEqual(["switch Old notes", "open-folder Old notes"]);
  // the list asked again shows it as a row again; failing again, Forget
  await button(page).click();
  await expect(row(page, "Old notes")).toBeVisible();
  await row(page, "Old notes").click();
  await list(page).getByRole("menuitem", { name: "Forget" }).click();
  await expect(list(page)).toBeVisible();
  await expect(row(page, "Old notes")).toHaveCount(0);
  await expect(list(page).locator("button.note")).toHaveCount(0);
  await expect(answer(page)).toContainText("Old notes is forgotten");
  await expect.poll(() => asked(p).slice(before)).toEqual(["switch Old notes", "open-folder Old notes", "switch Old notes", "forget Old notes"]);
  await page.keyboard.press("Escape");
  await expect(list(page)).toBeHidden();
});

test("Forget is in a row's own menu (its ⋯, a right click, the keys); Escape goes back to the row; only what may be forgotten has one", async ({ page }, info) => {
  const p = info.project.name;
  await open(page, p);
  const before = asked(p).length;
  await button(page).click();
  const more = list(page).locator(".pd-menu-row", { has: named(page, "Letter.md") }).locator("button.more");
  const own = page.getByRole("menu", { name: "Letter.md: more" });
  // its "⋯": a menu over the list, Escape back to the row
  await more.click();
  await expect(own).toBeVisible();
  await expect(own.getByRole("menuitem", { name: "Forget" })).toBeFocused();
  await expect(list(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(own).toBeHidden();
  await expect(list(page)).toBeVisible();
  await expect(row(page, "Letter.md")).toBeFocused();
  if (p !== "iphone") {
    // the keys: Right opens it, Left goes back
    await page.keyboard.press("ArrowRight");
    await expect(own).toBeVisible();
    await page.keyboard.press("ArrowLeft");
    await expect(own).toBeHidden();
    await expect(row(page, "Letter.md")).toBeFocused();
    // a right click on a row that cannot be forgotten: nothing
    await row(page, "Panda").click({ button: "right" });
    await expect(page.locator(".pd-menu")).toHaveCount(1);
    // a right click on one that can
    await row(page, "Letter.md").click({ button: "right" });
  } else await more.click();
  await expect(own).toBeVisible();
  await own.getByRole("menuitem", { name: "Forget" }).click();
  await expect(own).toBeHidden();
  // the list again without it, the focus on the row before it
  await expect(list(page)).toBeVisible();
  await expect(row(page, "Letter.md")).toHaveCount(0);
  await expect(list(page).getByRole("menuitemradio")).toHaveCount(3);
  await expect(row(page, "Panda")).toBeFocused();
  await expect(button(page)).toHaveAttribute("aria-expanded", "true");
  await expect(answer(page)).toContainText("Letter.md is forgotten");
  await expect.poll(() => asked(p).slice(before)).toEqual(["forget Letter.md"]);
  await page.keyboard.press("Escape");
  await expect(list(page)).toBeHidden();
});

// (the made-up application's page has the applications' keys,
// `shell::keys`: here Cmd-1 to Cmd-9 reach the page, which a browser's own
// tabs would keep)
test("the application's tab keys: Cmd-1 to Cmd-8 the tab of that number, Cmd-9 the last; Ctrl-9 still the ninth", async ({ page }, info) => {
  const p = info.project.name;
  test.skip(p === "iphone" || p === "ipad", "a keyboard's: the three engines check the keys");
  await open(page, p);
  const names = Array.from({ length: 9 }, (_, i) => `tab-${i + 1}.md`);
  for (const n of names) fs.writeFileSync(path.join(own(p).library, n), `# ${n}\n`);
  for (const n of names) {
    await page.evaluate((path) => window.dispatchEvent(new CustomEvent("panda-app", { detail: { open: path }, cancelable: true })), n);
    await expect(page).toHaveTitle(`${n} · Panda`);
  }
  const strip = page.locator("#strip [role=tab]");
  await expect(strip).toHaveCount(10);
  const apple = (await page.locator("html").getAttribute("data-keyboard")) === "apple";
  const mod = apple ? "Meta" : "Control";
  await line(page, "# tab-9.md").first().click();
  await page.keyboard.press(`${mod}+1`);
  await expect(page).toHaveTitle("note.md · Panda");
  await page.keyboard.press(`${mod}+8`);
  await expect(page).toHaveTitle("tab-7.md · Panda");
  // the tenth tab, the last
  await page.keyboard.press(`${mod}+9`);
  await expect(page).toHaveTitle("tab-9.md · Panda");
  if (apple) {
    // VS Code's Ctrl-9 is the ninth, as before
    await page.keyboard.press("Control+9");
    await expect(page).toHaveTitle("tab-8.md · Panda");
  }
  // the command list names it, with its key
  await page.keyboard.press("F1");
  const commands = page.getByRole("dialog", { name: "Run a command" });
  await commands.getByRole("combobox").fill("the last tab");
  const offered = commands.locator('[role=option][data-path="tab.show_last"]');
  await expect(offered).toContainText("Tab: the last tab");
  await expect(offered.locator(".keys")).toHaveText(apple ? "Cmd-9" : "Ctrl-9");
  await page.keyboard.press("Escape");
});

test("in a browser: the library's name alone, no chevron, no list, no command", async ({ page }) => {
  await page.goto(server.href);
  await expect(page.locator("#library")).toHaveText(path.basename(library), { timeout: 20_000 });
  await expect(button(page)).toBeHidden();
  if (await page.locator("#library").isVisible()) await expect(page.locator("#library")).toHaveText(path.basename(library));
  await page.keyboard.press("F1");
  const commands = page.getByRole("dialog", { name: "Run a command" });
  await commands.getByRole("combobox").fill("Switch library");
  await page.waitForTimeout(150);
  await expect(commands.locator('[role=option][data-path="library.switch"]')).toHaveCount(0);
  await page.keyboard.press("Escape");
});

test("an application with no file manager, a phone's: nothing of a file's place in the files' menu, nor in the command list", async ({ page }, info) => {
  const p = info.project.name;
  await open(page, p);
  await page.locator("#file-more").click();
  const menu = page.getByRole("menu", { name: "Notes and folders: note.md" });
  await expect(menu).toBeVisible();
  const labels = await menu.locator("[role=menuitem] .label").allTextContents();
  expect(labels).toContain("Rename…");
  expect(labels.filter((l) => /Reveal|Path|Containing/.test(l))).toEqual([]);
  // (two rules never meet where the group is not)
  await expect(menu.locator("[role=separator] + [role=separator]")).toHaveCount(0);
  await page.keyboard.press("Escape");
  if (p === "iphone") return;
  await page.keyboard.press("F1");
  const commands = page.getByRole("dialog", { name: "Run a command" });
  await commands.getByRole("combobox").fill("chosen note or folder");
  await expect(commands.locator('[role=option][data-path="files.rename"]')).toBeVisible();
  for (const c of ["files.reveal", "files.copy_path", "files.copy_relative_path"]) await expect(commands.locator(`[role=option][data-path="${c}"]`)).toHaveCount(0);
});

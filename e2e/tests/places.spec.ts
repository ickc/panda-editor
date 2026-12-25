// A file's place on the computer (DESIGN, "A file's place on the computer";
// places.ts): the files' menu and the command list show the note or the
// folder chosen in the system's file manager, copy its path, and copy its
// path in the library: the words of each system, the keys of VS Code, and
// nothing where it has no meaning.
//
// Each engine has a server of its own with a made-up desktop application
// around it (scripts/e2e: PANDA_PLACES/PROJECT, the example `switcher_host`
// with `--file-manager`), of a system each: macOS's for WebKit, Windows' for
// Chromium, a Linux desktop's for Firefox. It shows and copies nothing, and
// writes what it is asked to `record`: `reveal PATH`, `copy TEXT`. The
// common server is a browser's: no application. (A phone's: switcher.spec.ts.)

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { docName, editorDoc, hrefOf, menuItem, openDoc, test, writeDoc } from "./helpers";

const PLACES = process.env.PANDA_PLACES ?? "";
const ENGINES = ["webkit", "chromium", "firefox"];

/** Each engine's system: the words, the keys, what is between the names of
 * a path that is copied. */
const SYSTEMS: Record<string, { manager: string; reveal: string; title: string; keys: [string, string, string | null]; separator: string }> = {
  webkit: { manager: "finder", reveal: "Reveal in Finder", title: "in Finder", keys: ["secondary+Alt+R", "secondary+Alt+C", "secondary+Alt+Shift+C"], separator: "/" },
  chromium: { manager: "explorer", reveal: "Reveal in File Explorer", title: "in File Explorer", keys: ["Shift+Alt+R", "Shift+Alt+C", null], separator: "\\" },
  firefox: { manager: "other", reveal: "Open Containing Folder", title: "open the containing folder", keys: ["secondary+Alt+R", "secondary+Alt+C", "secondary+Alt+Shift+C"], separator: "/" },
};

/** Names that an address or a command line would take apart. */
const FOLDER = "Two words";
const NOTE = `${FOLDER}/a, #1 & 日本語 é.md`;

test.describe.configure({ mode: "serial" });

function own(project: string): { url: string; library: string; asked: () => string[] } {
  const dir = path.join(PLACES, project);
  return {
    url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(),
    // (as the server has it: through no link)
    library: fs.realpathSync(path.join(dir, "Notes")),
    asked: () => fs.readFileSync(path.join(dir, "record"), "utf8").split("\n").filter((l) => l !== ""),
  };
}

const mod = async (page: Page, keys: string) => keys.replace("secondary", (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control");
const item = (page: Page, p: string) => page.locator(`#tree [data-path="${p}"]`);
const said = (page: Page) => page.locator("#notice p");
const labels = (page: Page) => page.locator(".pd-menu [role^=menuitem] .label").allTextContents();

/** The engine's application with the note open and its folder open. */
async function open(page: Page, project: string): Promise<void> {
  const { url, library } = own(project);
  fs.mkdirSync(path.join(library, FOLDER), { recursive: true });
  fs.writeFileSync(path.join(library, NOTE), "# A note\n");
  await page.goto(`${url}/${hrefOf(NOTE)}`);
  await expect.poll(() => editorDoc(page)).toBe("# A note\n");
  await expect(item(page, NOTE)).toBeVisible();
}

/** The files' menu of `p`, by its right click. */
async function menuOf(page: Page, p: string): Promise<void> {
  await item(page, p).locator("> .row").click({ button: "right" });
  await expect(page.getByRole("menu", { name: `Notes and folders: ${p}` })).toBeVisible();
}

test("the system's three in a group of the files' menu: the application is asked to show the file, and copies its paths", async ({ page }, info) => {
  const p = info.project.name;
  test.skip(!ENGINES.includes(p), "the three engines' servers");
  const { library, asked } = own(p);
  const system = SYSTEMS[p]!;
  const native = (rel: string) => rel.replaceAll("/", system.separator);
  await open(page, p);
  const from = asked().length;
  await menuOf(page, NOTE);
  // VS Code's order and words, between two rules
  const all = await labels(page);
  const at = all.indexOf(system.reveal);
  expect(all.slice(at - 1, at + 4)).toEqual(["New folder", system.reveal, "Copy Path", "Copy Relative Path", "Rename…"]);
  for (const first of [system.reveal, "Rename…"]) await expect(menuItem(page, first).locator("xpath=preceding-sibling::*[1]")).toHaveRole("separator");
  await expect(menuItem(page, "Copy Path").locator("xpath=preceding-sibling::*[1]")).not.toHaveRole("separator");
  await page.screenshot({ path: info.outputPath("menu.png") });
  await menuItem(page, "Copy Path").click();
  await expect(said(page)).toHaveText(`Copied the path of ${NOTE}.`);
  // (the page does not know where the library is, and is not told)
  expect(await page.evaluate(() => document.documentElement.outerHTML)).not.toContain(library);
  await menuOf(page, NOTE);
  await menuItem(page, "Copy Relative Path").click();
  await expect(said(page)).toHaveText(`Copied: ${native(NOTE)}`);
  await menuOf(page, NOTE);
  await menuItem(page, system.reveal).click();
  // a folder, by the keyboard: its menu, the arrows, Enter
  await item(page, FOLDER).focus();
  await page.keyboard.press("Shift+F10");
  await expect(menuItem(page, "New note")).toBeFocused();
  for (const next of ["New folder", system.reveal, "Copy Path", "Copy Relative Path"]) {
    await page.keyboard.press("ArrowDown");
    await expect(menuItem(page, next)).toBeFocused();
  }
  await page.keyboard.press("Enter");
  await expect(said(page)).toHaveText(`Copied: ${FOLDER}`);
  // (the focus back on the folder)
  await expect(item(page, FOLDER)).toBeFocused();
  await page.keyboard.press("Shift+F10");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect
    .poll(() => asked().slice(from))
    .toEqual([`copy ${library}/${NOTE}`, `copy ${native(NOTE)}`, `reveal ${library}/${NOTE}`, `copy ${FOLDER}`, `reveal ${library}/${FOLDER}`]);
});

test("VS Code's keys, from the files and from the text; the command list's words are the system's", async ({ page }, info) => {
  const p = info.project.name;
  test.skip(!ENGINES.includes(p), "the three engines' servers");
  const { library, asked } = own(p);
  const { keys, title, separator } = SYSTEMS[p]!;
  await open(page, p);
  let from = asked().length;
  const wanted = [`reveal ${library}/${NOTE}`, `copy ${library}/${NOTE}`, ...(keys[2] === null ? [] : [`copy ${NOTE.replaceAll("/", separator)}`])];
  for (const place of [page.locator(".cm-content"), item(page, NOTE)]) {
    from = asked().length;
    await place.focus();
    for (const [i, k] of keys.entries()) {
      if (k === null) continue;
      await page.keyboard.press(await mod(page, k));
      await expect.poll(() => asked().length).toBe(from + i + 1);
    }
    expect(asked().slice(from)).toEqual(wanted);
  }
  // (nothing typed)
  expect(await editorDoc(page)).toBe("# A note\n");
  // the list finds them by the menu's words
  await page.keyboard.press("F1");
  const list = page.getByRole("dialog", { name: "Run a command" });
  const field = list.getByRole("combobox");
  const option = (name: string) => list.locator(`[role=option][data-path="${name}"]`);
  await field.fill(p === "firefox" ? "containing folder" : `reveal ${title}`);
  await expect(option("files.reveal")).toContainText(title);
  await expect(option("files.reveal").locator(".keys")).not.toHaveText("");
  await field.fill("copy path");
  await expect(option("files.copy_path")).toBeVisible();
  await field.fill("copy relative path");
  await expect(option("files.copy_relative_path")).toBeVisible();
  from = asked().length;
  await option("files.copy_relative_path").click();
  await expect.poll(() => asked().slice(from)).toEqual([`copy ${NOTE.replaceAll("/", separator)}`]);
});

test("a file gone, and an application that cannot: said in words", async ({ page }, info) => {
  const p = info.project.name;
  test.skip(!ENGINES.includes(p), "the three engines' servers");
  const { asked } = own(p);
  // (the server's answers as the application's refusal would be)
  let refuse = "";
  await page.routeWebSocket(/\/ws/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => {
      const r = typeof m === "string" ? (JSON.parse(m) as { t: string; id: number }) : null;
      if (refuse !== "" && r?.t === "reveal") ws.send(JSON.stringify({ t: "error", id: r.id, code: "io", message: refuse }));
      else server.send(m);
    });
  });
  await open(page, p);
  const from = asked().length;
  refuse = `${NOTE} is not there any more.`;
  await menuOf(page, NOTE);
  await menuItem(page, SYSTEMS[p]!.reveal).click();
  await expect(said(page)).toHaveText(refuse);
  expect(asked().slice(from)).toEqual([]);
});

test("in a browser: the path in the library alone, which the page copies; no key, no path of the computer", async ({ page, context }, info) => {
  const p = info.project.name;
  test.skip(!ENGINES.includes(p), "the three engines");
  if (p === "chromium") await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const dir = docName(info, "places").replace(/\.md$/, "");
  const note = `${dir}/a, #1 & 日本語 é.md`;
  writeDoc(note, "x\n");
  await openDoc(page, note, "x\n");
  await menuOf(page, note);
  const all = await labels(page);
  expect(all.filter((l) => /Reveal|Path|Containing/.test(l))).toEqual(["Copy Relative Path"]);
  // (no key: the browser's own, and Safari's)
  await expect(menuItem(page, "Copy Relative Path").locator(".keys")).toHaveCount(0);
  await menuItem(page, "Copy Relative Path").click();
  await expect(said(page)).toHaveText(`Copied: ${note}`);
  // what is on the clipboard, by pasting it
  await page.locator(".cm-content").click();
  await page.keyboard.press(await mod(page, "secondary+a"));
  await page.keyboard.press(await mod(page, "secondary+v"));
  await expect.poll(() => editorDoc(page)).toContain(note);
  await page.keyboard.press("F1");
  const list = page.getByRole("dialog", { name: "Run a command" });
  await list.getByRole("combobox").fill("chosen note or folder");
  await expect(list.locator('[role=option][data-path="files.copy_relative_path"]')).toBeVisible();
  for (const c of ["files.reveal", "files.copy_path"]) await expect(list.locator(`[role=option][data-path="${c}"]`)).toHaveCount(0);
});

test("a browser that does not let the page copy: the path is said", async ({ page }, info) => {
  test.skip(!ENGINES.includes(info.project.name), "the three engines");
  const note = docName(info, "places-refused");
  writeDoc(note, "x\n");
  await openDoc(page, note, "x\n");
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { value: { writeText: () => Promise.reject(new DOMException("no", "NotAllowedError")) } }));
  await menuOf(page, note);
  await menuItem(page, "Copy Relative Path").click();
  await expect(said(page)).toHaveText(`This browser did not let Panda copy. The path is ${note}`);
});

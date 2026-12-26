// "Open Remote…" of the applications (DESIGN, "A library over SSH",
// "In the applications"): its page, by the keys a person has, against a
// stand-in `ssh` that asks for a new host's key and a password as `ssh` does.
// (What it asks of `ssh` itself: crates/panda-server/tests/remote.rs.)

import * as fs from "node:fs";

import { expect, type FrameLocator, type Page } from "@playwright/test";

import { editorText, test } from "./helpers";

test("a library of another computer is opened from its page", async ({ page }, info) => {
  const at = `${process.env.PANDA_REMOTE_WINDOWS ?? ""}/${info.project.name}/url`;
  test.skip(!fs.existsSync(at), "no page of Open Remote… for this project (scripts/e2e starts them)");
  const url = fs.readFileSync(at, "utf8").trim();
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  await page.goto(url);

  // the form: the first field has the focus, Enter connects
  await expect(page.getByLabel("Computer", { exact: true })).toBeFocused();
  await page.keyboard.type("me@box");
  await page.keyboard.press("Tab");
  await page.keyboard.type("notes");
  await page.keyboard.press("Enter");

  // a new host's key: yes or no, "no" under a careless Enter
  await expect(page.locator("#question")).toContainText("authenticity of host 'box'");
  await expect(page.getByRole("heading")).toHaveText("Connecting to box…");
  await expect(page.locator("#answer")).toBeHidden();
  await expect(page.locator("#no")).toBeFocused();
  await page.getByRole("button", { name: "Yes" }).click();

  // a password: not shown, unless asked for; wrong, the form again
  await expect(page.locator("#question")).toHaveText("(me@box) Password:");
  await expect(page.locator("#said")).toHaveText("Welcome to box");
  const answer = page.locator("#answer");
  await expect(answer).toBeFocused();
  await expect(answer).toHaveAttribute("type", "password");
  await page.keyboard.type("open says me");
  await page.getByLabel("Show what I type").check();
  await expect(answer).toHaveAttribute("type", "text");
  await page.getByRole("button", { name: "Continue" }).click();
  await expect(page.getByRole("alert")).toContainText("Permission denied");
  await expect(page.getByLabel("Computer", { exact: true })).toHaveValue("me@box");

  // given up at the question; then right
  const connect = page.getByRole("button", { name: "Connect", exact: true });
  await connect.click();
  await expect(page.locator("#question")).toContainText("authenticity");
  await page.locator("#no").click();
  await expect(connect).toBeVisible();
  await expect(page.getByRole("alert")).toBeHidden();
  await connect.click();
  await page.getByRole("button", { name: "Yes" }).click();
  await expect(answer).toBeFocused();
  await expect(answer).toHaveValue("");
  await expect(answer).toHaveAttribute("type", "password");
  await page.keyboard.type("open sesame");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading")).toHaveText("Connected to box");
  expect(errors).toEqual([]);

  // the library, where the application's own window opens it
  await page.goto(url.replace("connect.html", "#there.md"));
  await expect.poll(() => editorText(page)).toBe("Of the other computer.\n");

  // it is a window of this computer: its settings, and its libraries in the
  // switcher, the other computer's told apart
  await expect(page.locator(".cm-content")).toHaveCSS("font-size", "21px");
  await page.keyboard.press("Control+r");
  const menu = page.getByRole("menu", { name: "Libraries" });
  const here = menu.getByRole("menuitemradio", { name: /^notes/ });
  await expect(here).toContainText("ssh://me@box/~/notes");
  await expect(here.locator('[data-icon="server"]')).toHaveCount(1);
  const log = at.replace(/url$/, "log");
  await menu.getByRole("menuitemradio", { name: /^Of here/ }).click();
  await expect.poll(() => fs.readFileSync(log, "utf8")).toContain("switch /here/Of here");
  await page.keyboard.press("Control+r");
  await menu.getByText("Open a folder on another computer…").click();
  await expect.poll(() => fs.readFileSync(log, "utf8")).toContain("open-remote");
});

test("with one window, a lost connection is asked about over the note", async ({ page }, info) => {
  const at = `${process.env.PANDA_REMOTE_WINDOWS ?? ""}/one-window/${info.project.name}/url`;
  test.skip(!fs.existsSync(at), "no page of Open Remote… for this project (scripts/e2e starts them)");
  const url = fs.readFileSync(at, "utf8").trim();
  const beside = (name: string) => at.replace(/url$/, name);
  const log = () => fs.readFileSync(beside("log"), "utf8");
  const lose = () => fs.writeFileSync(beside("lose"), "");
  const signIn = async (on: Page | FrameLocator) => {
    await on.getByRole("button", { name: "Yes" }).click();
    await expect(on.locator("#question")).toHaveText("(me@box) Password:");
    await on.locator("#answer").fill("open sesame");
    await on.getByRole("button", { name: "Continue" }).click();
  };

  await page.goto(url);
  await page.getByRole("button", { name: "Back" }).click();
  await expect.poll(log).toContain("left");
  await page.getByLabel("Computer", { exact: true }).fill("me@box");
  await page.getByLabel("Folder there").fill("notes");
  await page.getByRole("button", { name: "Connect", exact: true }).click();
  await signIn(page);
  await expect(page.getByRole("heading")).toHaveText("Connected to box");
  await page.goto(url.replace("connect.html", "#there.md"));
  await expect.poll(() => editorText(page)).toBe("Of the other computer.\n");

  // lost: it needs the person, and asks over the note, whose typing stays
  lose();
  const dialog = page.getByRole("dialog", { name: "The connection to the other computer" });
  const frame = dialog.frameLocator("iframe");
  await expect(frame.getByRole("heading")).toHaveText("The connection was lost");
  await dialog.getByRole("button", { name: "Not now" }).click();
  await expect(dialog).toBeHidden();
  await expect(page.locator("iframe[title='The connection to the other computer']")).toHaveCount(0);
  await page.locator(".cm-content").first().click();
  await page.keyboard.press("ControlOrMeta+Home");
  await page.keyboard.type("Typed. ");
  await page.getByRole("button", { name: "Connection…" }).click();

  // leaving names what is not saved first
  await dialog.getByRole("button", { name: "Leave this folder" }).click();
  await expect(dialog.getByRole("alert")).toContainText("there.md is not saved");
  await expect(dialog.getByRole("button", { name: "Leave without it" })).toBeVisible();

  await frame.getByRole("button", { name: "Connect again" }).click();
  await signIn(frame);
  await expect(dialog).toBeHidden();
  await expect(page.getByRole("button", { name: "Connection…" })).toHaveCount(0);
  await expect.poll(() => fs.readFileSync(beside("home/notes/there.md"), "utf8")).toBe("Typed. Of the other computer.\n");

  lose();
  const before = log().split("left").length;
  await dialog.getByRole("button", { name: "Leave this folder" }).click();
  await expect.poll(() => log().split("left").length).toBe(before + 1);
});

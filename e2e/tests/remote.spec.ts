// "Open Remote…" of the desktop applications (DESIGN, "A library over SSH",
// "In the applications"): its page, by the keys a person has, against a
// stand-in `ssh` that asks for a new host's key and a password as `ssh` does.
// (What it asks of `ssh` itself: crates/panda-server/tests/remote.rs.)

import * as fs from "node:fs";

import { expect } from "@playwright/test";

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

// Git in Panda (DESIGN, "Git in Panda", "Panda's own SSH";
// sshkey.ts): Sync now with Panda's own SSH, as the applications sync.
// The key's place ("Git: Panda's SSH key…"): the public half with Copy,
// GitHub's page, the line for a computer's authorized_keys, the known
// hosts; a host met for the first time asked about after Sync now (Cancel
// the default: nothing trusted), then trusted by its button and synced;
// a server syncing through the system's ssh offers none of it.
//
// Each engine has a server of its own (scripts/e2e: PANDA_GIT/own-ENGINE),
// started as an application starts its own, with the tests' SSH server
// on the loopback (its fingerprint in host-fingerprint).

import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { test } from "./helpers";

const GIT = process.env.PANDA_GIT ?? "";

test.describe.configure({ mode: "serial" });

function git(dir: string, ...args: string[]): string {
  return execFileSync("git", ["-C", dir, ...args], {
    env: { ...process.env, GIT_CONFIG_NOSYSTEM: "1", GIT_CONFIG_GLOBAL: "/dev/null" },
    stdio: "pipe",
    encoding: "utf8",
  });
}

const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });

async function palette(page: Page, text: string): Promise<ReturnType<Page["getByRole"]>> {
  await page.keyboard.press("F1");
  const dialog = page.getByRole("dialog", { name: "Run a command" });
  await expect(dialog).toBeVisible();
  await dialog.getByRole("combobox").fill(text);
  await page.waitForTimeout(200);
  return dialog;
}

async function offered(page: Page, text: string, name: string): Promise<number> {
  const dialog = await palette(page, text);
  const n = await dialog.locator(`[role=option][data-path="${name}"]`).count();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  return n;
}

async function run(page: Page, text: string, name: string): Promise<void> {
  const dialog = await palette(page, text);
  await dialog.locator(`[role=option][data-path="${name}"]`).click();
  await expect(dialog).toBeHidden();
}

const desktop = (name: string) => ["webkit", "chromium", "firefox"].includes(name);
const CLOCK = /\d\d:\d\d/;

test("Panda's own SSH: the key's place, a new host asked about, then trusted and synced", async ({ page }, info) => {
  test.skip(!desktop(info.project.name), "the desktop engines'");
  const dir = path.join(GIT, `own-${info.project.name}`);
  const url = fs.readFileSync(path.join(dir, "url"), "utf8").trim();
  const fingerprint = fs.readFileSync(path.join(dir, "host-fingerprint"), "utf8").trim();
  const library = path.join(dir, "library");
  await page.goto(`${url}#Beta.md`);
  await expect(line(page, "A note that does not change.").first()).toBeVisible({ timeout: 20_000 });
  // (an application's library is restricted until trusted: git is not
  // read before)
  expect(await offered(page, "Panda's SSH key", "git.key")).toBe(0);
  await run(page, "Trust this library", "library.trust");
  await expect(page.locator("body")).toHaveAttribute("data-library", "trusted");
  const bar = page.locator("#git-sync");
  await expect(bar).toBeVisible({ timeout: 10_000 });

  // the key's place
  expect(await offered(page, "Panda's SSH key", "git.key")).toBe(1);
  await run(page, "Panda's SSH key", "git.key");
  const key = page.getByRole("dialog", { name: "Panda's SSH key" });
  await expect(key).toBeVisible();
  await expect(key.locator("code.public")).toHaveText(/^ssh-ed25519 AAAA\S+ Panda$/);
  const pub = (await key.locator("code.public").textContent()) ?? "";
  await expect(key.locator("code.authorized")).toHaveText(`restrict,command="git-shell -c \\"$SSH_ORIGINAL_COMMAND\\"" ${pub}`);
  await expect(key.locator(".place")).toContainText("Panda's data folder");
  await expect(key.locator(".fingerprint")).toHaveText(/^SHA256:/);
  await expect(key.getByRole("button", { name: "Copy the public key" })).toBeFocused();
  await expect(key.getByRole("button", { name: "Add on GitHub" })).toBeVisible();
  await expect(key.locator("ul.hosts li", { hasText: "github.com" }).first()).toContainText("built in");
  // the private half is nowhere in the page
  const seed = fs.readFileSync(path.join(dir, "data", "ssh", "ed25519"));
  const html = await page.content();
  expect(html).not.toContain(seed.toString("hex"));
  expect(html).not.toContain(seed.toString("base64").slice(0, 40));
  await key.getByRole("button", { name: "Close" }).click();
  await expect(key).toBeHidden();

  // a commit here; Sync now meets the host for the first time
  fs.writeFileSync(path.join(library, "Alpha.md"), "# Alpha\n\nChanged on this device.\n");
  git(library, "add", "-A");
  git(library, "commit", "-q", "-m", "Alpha changed");
  await expect(bar).toContainText("1 change not sent", { timeout: 10_000 });
  await bar.click();
  const ask = page.getByRole("dialog", { name: /^First connection to 127\.0\.0\.1, port \d+$/ });
  await expect(ask).toBeVisible({ timeout: 10_000 });
  await expect(ask.locator("code.fingerprint")).toHaveText(fingerprint);
  await expect(ask.locator(".kind")).toHaveText("ssh-ed25519");
  // Cancel is the default: Enter trusts nothing
  await expect(ask.getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(ask).toBeHidden();
  await expect(bar).toContainText("New host: 127.0.0.1");
  await expect(page.locator("#notice")).toContainText("Not synced: Panda has not connected to 127.0.0.1 before");
  expect(fs.existsSync(path.join(dir, "data", "ssh", "known_hosts"))).toBe(false);
  // asked again; trusted by the button, then synced
  await bar.click();
  await expect(ask).toBeVisible({ timeout: 10_000 });
  await ask.getByRole("button", { name: "Trust and Sync" }).click();
  await expect(ask).toBeHidden();
  await expect(bar).toHaveText(new RegExp(`^Synced ${CLOCK.source}$`), { timeout: 15_000 });
  expect(git(path.join(dir, "remote.git"), "rev-parse", "main")).toBe(git(library, "rev-parse", "HEAD"));
  expect(fs.readFileSync(path.join(dir, "data", "ssh", "known_hosts"), "utf8")).toMatch(/^\[127\.0\.0\.1\]:\d+ ssh-ed25519 /m);

  // the host listed, with its Forget
  await run(page, "Panda's SSH key", "git.key");
  const row = key.locator("ul.hosts li", { hasText: "[127.0.0.1]:" });
  await expect(row).toContainText(fingerprint);
  await expect(row.getByRole("button", { name: /^Forget \[127\.0\.0\.1\]:\d+/ })).toBeVisible();
  await key.getByRole("button", { name: "Close" }).click();
});

test("A server syncing through the system's ssh offers no key of Panda's", async ({ page }, info) => {
  test.skip(!desktop(info.project.name), "the desktop engines'");
  const url = fs.readFileSync(path.join(GIT, `sync-${info.project.name}`, "url"), "utf8").trim();
  // (git-sync.spec.ts changes its notes: only its status line is read)
  await page.goto(`${url}/`);
  await expect(page.locator("#git-sync")).toBeVisible({ timeout: 20_000 });
  expect(await offered(page, "Panda's SSH key", "git.key")).toBe(0);
});

// A phone whose network comes and goes (what can go wrong:
// formulas missing, a preview left blank, both right again
// after a reload). Real iOS cannot be run here: the failures are made by
// Playwright. The page must recover by itself or say what is wrong, never
// be stuck in silence:
// - the formulas' code (mathload.ts) whose request failed is fetched again,
//   and the formulas are then typeset in the preview and drawn in the
//   editor, with a notice meanwhile;
// - a note opened while the connection is away, or whose request was lost
//   with it, opens when it is back;
// - a socket that looks open but carries nothing is given up and a new one
//   made (connection.ts);
// - an address that begins to serve another folder (one `panda open`
//   stopped, another started on the same port, the page
//   kept): the page starts again on it, unless it holds typing the
//   first folder never had, which then goes nowhere but stays to be copied.

import { expect, type Page, type WebSocketRoute } from "@playwright/test";

import { editorText, hrefOf, openDoc, preview, readDoc, test, toEnd, writeDoc } from "./helpers";

const NARROW = { width: 600, height: 800 };

const panes = (page: Page) => page.getByRole("group", { name: "Write or read" });
const notice = (page: Page) => page.locator("#notice");

async function read(page: Page): Promise<void> {
  await panes(page).getByRole("button", { name: "Read" }).click();
  await expect(page.locator("#preview-pane")).toBeVisible();
}

/** A note of formulas, and its count of them. */
function mathNote(): { text: string; count: number } {
  const parts = ["# Formulas", ""];
  for (let i = 0; i < 6; i++) parts.push(`Line ${i}: $a_${i} + b^{${i}}$ and $\\frac{x}{${i + 1}}$.`, "");
  parts.push("$$", "\\begin{aligned} f(x) &= x^2 \\\\ g(x) &= \\sqrt{x} \\end{aligned}", "$$", "");
  return { text: parts.join("\n"), count: 13 };
}

/** The first `failures` requests for the formulas' code fail. */
async function failMath(page: Page, failures: number): Promise<{ requests: () => number }> {
  let n = 0;
  await page.route("**/assets/mathjax-*.js", async (route) => {
    n++;
    if (n <= failures) await route.abort("internetdisconnected");
    else await route.continue();
  });
  return { requests: () => n };
}

/** As a new browser: markup hidden, so that the editor draws formulas. */
async function hideMarkup(page: Page): Promise<void> {
  await page.addInitScript(() => {
    try {
      localStorage.setItem("panda:markup", "hidden");
    } catch {
      // a new browser hides markup anyway
    }
  });
}

async function expectTypeset(page: Page, count: number): Promise<void> {
  const f = preview(page);
  await expect(f.locator("span.math")).toHaveCount(count);
  await expect.poll(() => f.locator("span.math.math-pending").count(), { timeout: 20_000 }).toBe(0);
  await expect(f.locator("span.math mjx-container")).toHaveCount(count);
}

for (const reading of [false, true]) {
  test(`the formulas' code that failed to arrive is fetched again, said meanwhile${reading ? " (reading on a narrow window)" : ""}`, async ({ page }, info) => {
    test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
    test.setTimeout(60_000);
    await hideMarkup(page);
    const math = await failMath(page, 2);
    const dir = `t/${info.project.name}-net-math${reading ? "-read" : ""}`;
    const { text, count } = mathNote();
    writeDoc(`${dir}/plain.md`, "# Plain\n");
    writeDoc(`${dir}/math.md`, text);
    if (reading) {
      await page.setViewportSize(NARROW);
      await page.goto(hrefOf(`${dir}/plain.md`));
      await expect.poll(() => editorText(page)).toContain("Plain");
      await read(page);
      await page.evaluate((h) => (location.hash = h), hrefOf(`${dir}/math.md`).slice(1));
    } else {
      await page.goto(hrefOf(`${dir}/math.md`));
    }
    await expect(notice(page)).toBeVisible();
    await expect(notice(page)).toContainText("Formulas cannot be shown yet");
    await expectTypeset(page, count);
    expect(math.requests()).toBe(3);
    await expect(notice(page)).toBeHidden();
    if (reading) await panes(page).getByRole("button", { name: "Write" }).click();
    await expect(page.locator(".cm-content .pd-math svg").first()).toBeVisible();
  });
}

test("the formulas' code is fetched again at once when the browser is back online", async ({ page, context }, info) => {
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  test.setTimeout(60_000);
  // (every timed try fails; only the one after `online` gets through)
  let allow = false;
  await page.route("**/assets/mathjax-*.js", async (route) => {
    if (allow) await route.continue();
    else await route.abort("internetdisconnected");
  });
  const name = `t/${info.project.name}-net-online.md`;
  const { text, count } = mathNote();
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(notice(page)).toContainText("Formulas cannot be shown yet");
  allow = true;
  await context.setOffline(true);
  await context.setOffline(false);
  await expectTypeset(page, count);
  await expect(notice(page)).toBeHidden();
});

/** Passes the page's WebSocket through, and keeps a handle on each
 * connection: `kill()` closes them as a network would, `block` refuses new
 * ones, `deafen()` makes the current ones pass nothing on from then on (in
 * either way) without closing, `dropOpens` closes a connection that is
 * sent an `open` request instead of passing it on, `otherVault` makes the
 * server name another vault in its `hello` (another folder served at the
 * address). */
async function relay(page: Page) {
  const state = { block: false, dropOpens: false, otherVault: false, connections: 0 };
  const live: { ws: WebSocketRoute; deaf: boolean }[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    state.connections++;
    if (state.block) {
      void ws.close();
      return;
    }
    const server = ws.connectToServer();
    const c = { ws, deaf: false };
    ws.onMessage((m) => {
      if (c.deaf) return;
      if (state.dropOpens && typeof m === "string" && m.includes('"t":"open"')) {
        void ws.close();
        return;
      }
      server.send(m);
    });
    server.onMessage((m) => {
      if (c.deaf) return;
      const other = state.otherVault && typeof m === "string" && m.includes('"vault-id":"');
      ws.send(other ? m.replace(/"vault-id":"[^"]*"/, '"vault-id":"another"') : m);
    });
    live.push(c);
  });
  return {
    state,
    kill: async () => {
      for (const c of live.splice(0)) await c.ws.close();
    },
    deafen: () => {
      for (const c of live) c.deaf = true;
    },
  };
}

async function twoNotes(page: Page, project: string, stem: string): Promise<{ first: string; second: string }> {
  const dir = `t/${project}-${stem}`;
  writeDoc(`${dir}/first.md`, "# First note\n");
  writeDoc(`${dir}/second.md`, "# Second note\n");
  await page.setViewportSize(NARROW);
  return { first: `${dir}/first.md`, second: `${dir}/second.md` };
}

test.describe("the connection on a narrow window, reading", () => {
  test.beforeEach(({}, info) => {
    test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  });

  test("closed by the network, it comes back, and a note chosen in the menu shows", async ({ page }, info) => {
    const net = await relay(page);
    const { first, second } = await twoNotes(page, info.project.name, "net-closed");
    await page.goto(hrefOf(first));
    await expect.poll(() => editorText(page)).toContain("First note");
    await read(page);
    await net.kill();
    await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
    await expect(page.locator("#status")).toHaveAttribute("data-state", /saved/);
    await page.locator("#files-toggle").click();
    await page.getByRole("combobox", { name: "Filter files by path" }).fill(second.replace(/\//g, " ").replace(".md", ""));
    await page.locator("#matches [role=option]").first().click();
    await expect(preview(page).locator("h1")).toHaveText("Second note");
  });

  test("a note opened while the connection is away opens when it is back, and the page says so meanwhile", async ({ page }, info) => {
    const net = await relay(page);
    const { first, second } = await twoNotes(page, info.project.name, "net-away");
    await page.goto(hrefOf(first));
    await expect.poll(() => editorText(page)).toContain("First note");
    await read(page);
    net.state.block = true;
    await net.kill();
    await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
    await page.evaluate((h) => (location.hash = h), hrefOf(second).slice(1));
    await expect(notice(page)).toContainText(`${second} opens when the connection to the server is back`);
    net.state.block = false;
    await expect(preview(page).locator("h1")).toHaveText("Second note", { timeout: 20_000 });
    await expect(notice(page)).toBeHidden();
  });

  test("a note whose request was lost with the connection opens when it is back", async ({ page }, info) => {
    const net = await relay(page);
    const { first, second } = await twoNotes(page, info.project.name, "net-inflight");
    await page.goto(hrefOf(first));
    await expect.poll(() => editorText(page)).toContain("First note");
    await read(page);
    net.state.dropOpens = true;
    await page.evaluate((h) => (location.hash = h), hrefOf(second).slice(1));
    await expect.poll(() => net.state.connections).toBeGreaterThan(1);
    net.state.dropOpens = false;
    await expect(preview(page).locator("h1")).toHaveText("Second note", { timeout: 20_000 });
  });

  for (const how of ["shown again", "a request that waits"] as const) {
    test(`a socket open but dead is given up and a new one made (${how})`, async ({ page }, info) => {
      test.setTimeout(60_000);
      const net = await relay(page);
      const { first, second } = await twoNotes(page, info.project.name, `net-dead-${how === "shown again" ? "shown" : "wait"}`);
      await page.goto(hrefOf(first));
      await expect.poll(() => editorText(page)).toContain("First note");
      await read(page);
      net.deafen();
      await page.evaluate((h) => (location.hash = h), hrefOf(second).slice(1));
      // (the request is lost: no answer on this socket)
      await page.waitForTimeout(500);
      await expect(preview(page).locator("h1")).toHaveCount(0);
      expect(net.state.connections).toBe(1);
      if (how === "shown again") {
        // the page shown again (a phone woken): the server is checked
        await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
        await expect(preview(page).locator("h1")).toHaveText("Second note", { timeout: 10_000 });
      } else {
        await expect(preview(page).locator("h1")).toHaveText("Second note", { timeout: 25_000 });
      }
      expect(net.state.connections).toBe(2);
    });
  }
});

test.describe("an address that begins to serve another folder", () => {
  test.beforeEach(({}, info) => {
    test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  });

  test("a page that holds nothing unsent starts again", async ({ page }, info) => {
    const net = await relay(page);
    const name = `t/${info.project.name}-other-vault/plain.md`;
    writeDoc(name, "# Kept\n");
    await page.goto(hrefOf(name));
    await expect.poll(() => editorText(page)).toContain("Kept");
    await page.evaluate(() => ((window as unknown as { first?: boolean }).first = true));
    net.state.otherVault = true;
    const loaded = page.waitForEvent("load");
    await net.kill();
    await loaded;
    // (a new page: the folder it finds first is its own from then on)
    await expect.poll(() => editorText(page)).toContain("Kept");
    expect(await page.evaluate(() => (window as unknown as { first?: boolean }).first)).toBeUndefined();
    await expect(page.locator("#alert")).toBeHidden();
  });

  test("a page that holds unsent typing keeps it, sends it nowhere and says so; the first folder back, it is saved", async ({ page }, info) => {
    test.setTimeout(90_000);
    const net = await relay(page);
    const name = `t/${info.project.name}-other-vault/typed.md`;
    const text = "# Typed\n\nplain\n";
    writeDoc(name, text);
    await openDoc(page, name, text);
    net.state.block = true;
    await net.kill();
    await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
    await toEnd(page);
    await page.keyboard.type("unsent words");
    net.state.otherVault = true;
    net.state.block = false;
    const alert = page.locator("#alert");
    await expect(alert).toContainText("now serves another folder", { timeout: 20_000 });
    await expect(alert).toContainText(name);
    // asked again, it is still another folder: nothing was written to it,
    // and the typing is where it was
    const asked = net.state.connections;
    await expect.poll(() => net.state.connections, { timeout: 20_000 }).toBeGreaterThan(asked);
    expect(readDoc(name).toString()).toBe(text);
    expect(await editorText(page)).toBe(`${text}unsent words`);
    await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
    await expect(alert).toBeVisible();
    // the first folder served here again
    net.state.otherVault = false;
    await expect.poll(() => readDoc(name).toString(), { timeout: 20_000 }).toBe(`${text}unsent words`);
    await expect(alert).toBeHidden();
  });
});

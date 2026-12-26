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
// - an address that begins to serve another folder (one `panda serve`
//   stopped, another started on the same port, the page
//   kept): the page starts again on it, unless it holds typing the
//   first folder never had, which then goes nowhere but stays to be copied.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { docName, editorText, hrefOf, openDoc, preview, readDoc, test, toEnd, library, writeDoc } from "./helpers";
import { relay } from "./relay";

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

/** Whether the preview's frame holds its own page with both its style
 * sheets loaded (each sets a property that says so). */
const frameStyled = (page: Page) =>
  page.evaluate(() => {
    const doc = (document.getElementById("preview") as HTMLIFrameElement).contentDocument;
    if (doc?.defaultView == null || doc.documentElement === null || !doc.URL.endsWith("/preview.html")) return false;
    const root = doc.defaultView.getComputedStyle(doc.documentElement);
    return root.getPropertyValue("--grounds-loaded").trim() === "1" && root.getPropertyValue("--preview-loaded").trim() === "1";
  });

test.describe("the preview's frame on a network that comes and goes", () => {
  test.beforeEach(({}, info) => {
    test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  });

  test("its own page that failed to load is asked for again, after a pause that grows", async ({ page }, info) => {
    let requests = 0;
    let allow = false;
    await page.route("**/preview.html", async (route) => {
      requests++;
      if (allow) await route.continue();
      else await route.abort("internetdisconnected");
    });
    const name = `t/${info.project.name}-net-frame.md`;
    writeDoc(name, "# In the frame\n");
    await page.goto(hrefOf(name));
    await expect.poll(() => editorText(page)).toContain("In the frame");
    await page.waitForTimeout(3000);
    // (with no pause, hundreds in these 3 s)
    expect(requests).toBeLessThanOrEqual(6);
    allow = true;
    await expect(preview(page).locator("h1")).toHaveText("In the frame", { timeout: 15_000 });
    expect(await frameStyled(page)).toBe(true);
  });

  test("its style sheets that failed to load are asked for again", async ({ page }, info) => {
    let failures = 0;
    // (the page links grounds.css too: only the frame's requests fail)
    await page.route(/\/(preview|grounds)\.css$/, async (route) => {
      if (failures < 2 && route.request().frame() !== page.mainFrame()) {
        failures++;
        await route.abort("internetdisconnected");
      } else await route.continue();
    });
    const name = `t/${info.project.name}-net-sheets.md`;
    writeDoc(name, "# Styled\n");
    await page.goto(hrefOf(name));
    await expect(preview(page).locator("h1")).toHaveText("Styled");
    // (the second sheet's request may come after the text is shown)
    await expect.poll(() => failures).toBe(2);
    await expect.poll(() => frameStyled(page), { timeout: 15_000 }).toBe(true);
    await expect(preview(page).locator("h1")).toHaveText("Styled");
  });
});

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

  test("a connection whose hello is never answered is given up, and the typing sent on the next", async ({ page }, info) => {
    test.setTimeout(60_000);
    const net = await relay(page);
    const { first } = await twoNotes(page, info.project.name, "net-hello");
    await openDoc(page, first, "# First note\n");
    // the network goes deaf to the server's messages just as a new
    // connection opens: its hello is never answered
    net.state.deaf = "down";
    await net.kill();
    await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
    await expect.poll(() => net.state.connections).toBeGreaterThan(1);
    await toEnd(page);
    await page.keyboard.type("typed meanwhile");
    net.state.deaf = "none";
    await expect.poll(() => readDoc(first).toString(), { timeout: 30_000 }).toBe("# First note\ntyped meanwhile");
  });

  // A socket that never opens and never closes (an iPhone's, made as the
  // application left the screen: "Reconnecting…" for
  // good): given up when the page is shown again, and by itself after the
  // time a hello is given. The socket is a made-up one that stays
  // "connecting" (no browser here makes one).
  for (const how of ["when the page is shown again", "after a while by itself"] as const) {
    test(`a socket that never opens is given up ${how}, and the typing sent on the next`, async ({ page }, info) => {
      test.setTimeout(60_000);
      const net = await relay(page);
      await page.addInitScript(() => {
        const w = window as unknown as { neverOpens: boolean; hung: number; WebSocket: unknown };
        const Real = WebSocket;
        const Hung = function (url: string | URL, protocols?: string | string[]) {
          if (!w.neverOpens) return new Real(url, protocols);
          w.hung = (w.hung ?? 0) + 1;
          return { readyState: 0, onopen: null, onclose: null, onmessage: null, send() {}, close() {} };
        };
        Object.assign(Hung, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3 });
        w.WebSocket = Hung;
      });
      const { first } = await twoNotes(page, info.project.name, `net-unopened-${how.split(" ")[0]}`);
      await openDoc(page, first, "# First note\n");
      await page.evaluate(() => ((window as unknown as { neverOpens: boolean }).neverOpens = true));
      await net.kill();
      await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
      await expect.poll(() => page.evaluate(() => (window as unknown as { hung?: number }).hung ?? 0)).toBeGreaterThan(0);
      await toEnd(page);
      await page.keyboard.type("typed meanwhile");
      await page.evaluate(() => ((window as unknown as { neverOpens: boolean }).neverOpens = false));
      if (how === "when the page is shown again") {
        // (at once: well within the time a socket is given to open)
        await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
        await expect.poll(() => readDoc(first).toString(), { timeout: 5_000 }).toBe("# First note\ntyped meanwhile");
      } else await expect.poll(() => readDoc(first).toString(), { timeout: 30_000 }).toBe("# First note\ntyped meanwhile");
      await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
    });
  }

  test("the list of files whose request was lost with the connection comes when it is back", async ({ page }, info) => {
    const net = await relay(page);
    const { first } = await twoNotes(page, info.project.name, "net-list");
    net.state.drop = "list";
    await page.goto(hrefOf(first));
    await expect.poll(() => net.state.connections).toBeGreaterThan(1);
    net.state.drop = "";
    // (the note first: its opening closes the drawer)
    await expect(preview(page).locator("h1")).toHaveText("First note", { timeout: 20_000 });
    await page.locator("#files-toggle").click();
    await page.getByRole("combobox", { name: "Filter files by path" }).fill(first.replace(/\//g, " ").replace(".md", ""));
    await expect(page.locator("#matches [role=option]").first()).toHaveAttribute("data-path", first, { timeout: 20_000 });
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

// The soak, seed 303 in Firefox: typed while the network was blocked (the
// socket looks open), then another note asked for: the note was closed at
// once, and the typing it held unsent went with its editor. Closed, the
// other note waits for the connection and the typing is resumed first;
// stalled (held, then delivered: a slow connection), the keys typed while
// a push waits for its answer were lost the same way.
test.describe("another note asked for while typing waits to be sent", () => {
  test.beforeEach(({}, info) => {
    test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  });

  for (const how of ["closed", "blocked", "stalled"] as const) {
    test(`the typing reaches its note (the connection ${how})`, async ({ page }, info) => {
      test.setTimeout(60_000);
      const net = await relay(page);
      const dir = `t/${info.project.name}-switch-unsent-${how}-${info.repeatEachIndex}`;
      const typed = `${dir}/typed.md`;
      const other = `${dir}/other.md`;
      writeDoc(typed, "# Typed\n\n");
      writeDoc(other, "# Other\n");
      await openDoc(page, typed, "# Typed\n\n");
      if (how === "blocked") {
        // nothing passes, the socket stays open: a push is lost on it
        net.state.deaf = "both";
        net.deafen("both");
      } else if (how === "stalled") {
        net.stall();
      } else {
        net.state.block = true;
        await net.kill();
      }
      await toEnd(page);
      await page.keyboard.type("typed while away");
      await page.evaluate((h) => (location.hash = h), hrefOf(other).slice(1));
      await page.waitForTimeout(500);
      if (how === "stalled") {
        // delivered: the slow connection catches up
        net.unstall();
      } else {
        // the network back (a dead socket closed by it)
        net.state.deaf = "none";
        net.state.block = false;
        await net.kill();
      }
      await expect.poll(() => editorText(page), { timeout: 20_000 }).toBe("# Other\n");
      await expect.poll(() => readDoc(typed).toString(), { timeout: 20_000 }).toBe("# Typed\n\ntyped while away");
    });
  }
});

// The note left with unsent typing was removed meanwhile (by another
// program): the core refuses the typing for it, and its whole text is
// kept in a note beside it, said in the notice.
test("typing left unsent for a note removed meanwhile is kept in a note beside it", async ({ page }, info) => {
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  test.setTimeout(60_000);
  const net = await relay(page);
  const dir = `t/${info.project.name}-kept-refused-${info.repeatEachIndex}`;
  const typed = `${dir}/typed.md`;
  const other = `${dir}/other.md`;
  writeDoc(typed, "# Typed\n\n");
  writeDoc(other, "# Other\n");
  // (the other note open in a tab of its own first: the note typed in is
  // kept open by its typing, so it is its tab's close that hands the
  // typing on, since the temporary tab of 2026-12-01)
  await openDoc(page, other, "# Other\n");
  const mod = (await page.locator("html").getAttribute("data-keyboard")) === "apple" ? "Meta" : "Control";
  await page.keyboard.press(`${mod}+p`);
  await page.locator("#quick-input").fill(typed);
  await expect(page.locator("#quick-list [role=option]").first()).toHaveAttribute("data-path", typed);
  await page.keyboard.press("Enter");
  await expect.poll(() => editorText(page)).toBe("# Typed\n\n");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  // nothing passes, the socket stays open: the tab closed at once, and the
  // note left hands its typing on
  net.state.deaf = "both";
  net.deafen("both");
  await toEnd(page);
  await page.keyboard.type("typed while away");
  await page.keyboard.press("F1");
  await page.locator("#quick-input").fill("tab.close");
  await page.locator('#quick-list [role=option][data-path="tab.close"]').click();
  await page.waitForTimeout(300);
  fs.rmSync(path.join(library, typed));
  await page.waitForTimeout(1500);
  net.state.deaf = "none";
  await net.kill();
  await expect.poll(() => editorText(page), { timeout: 20_000 }).toBe("# Other\n");
  const beside = `${dir}/typed (kept typing).md`;
  await expect.poll(() => fs.existsSync(path.join(library, beside)) && readDoc(beside).toString(), { timeout: 20_000 }).toBe("# Typed\n\ntyped while away");
  await expect(notice(page)).toContainText("kept whole in");
  expect(fs.existsSync(path.join(library, typed))).toBe(false);
});

// The soak, seed 303 in Firefox, after the loss above was fixed: the page
// said Saving… for good with everything on disk. A push accepted, then
// the connection lost before the save it causes (300 ms later): its
// `saved` went to no one, and the page, back, had nothing to send.
test("a save announced while the connection was away is known when it is back", async ({ page }, info) => {
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  test.setTimeout(60_000);
  const net = await relay(page);
  const name = `t/${info.project.name}-saved-unheard-${info.repeatEachIndex}.md`;
  writeDoc(name, "# Saved\n\n");
  await openDoc(page, name, "# Saved\n\n");
  await toEnd(page);
  // the answer and the updates heard, the `saved` 300 ms later not
  await page.keyboard.type("x");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saving");
  await page.waitForTimeout(100);
  net.state.block = true;
  await net.kill();
  await expect.poll(() => readDoc(name).toString()).toBe("# Saved\n\nx");
  net.state.block = false;
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved", { timeout: 20_000 });
});

// The same seed, then: the page loaded again took back typing the core
// had all of; the pull's answer confirmed it, changing no text, and the
// status was never looked at again: Saving… for good.
test("typing taken back that the core had all of is Saved", async ({ page }, info) => {
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  test.setTimeout(60_000);
  const net = await relay(page);
  const name = `t/${info.project.name}-adopt-all-heard-${info.repeatEachIndex}.md`;
  writeDoc(name, "# All\n\n");
  await openDoc(page, name, "# All\n\n");
  // the server's messages lost: it has the key, the page never hears so
  net.deafen("down");
  await toEnd(page);
  await page.keyboard.type("w");
  await expect.poll(() => readDoc(name).toString()).toBe("# All\n\nw");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saving");
  await page.reload();
  await expect.poll(() => editorText(page)).toBe("# All\n\nw");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved", { timeout: 20_000 });
  expect(readDoc(name).toString()).toBe("# All\n\nw");
});

test("typing kept for its folder, taken back when the page loads itself again on it, is Saved", async ({ page }, info) => {
  test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  test.setTimeout(60_000);
  const net = await relay(page);
  const name = `t/${info.project.name}-adopt-other-folder-${info.repeatEachIndex}.md`;
  writeDoc(name, "# Kept\n\n");
  await openDoc(page, name, "# Kept\n\n");
  // the core has it all, the page hears none of it
  net.deafen("down");
  await toEnd(page);
  await page.keyboard.type("w");
  await expect.poll(() => readDoc(name).toString()).toBe("# Kept\n\nw");
  // loaded again while another folder is served here
  net.state.otherLibrary = true;
  await page.reload();
  await expect(notice(page)).toContainText("This tab holds typing that never reached its server", { timeout: 20_000 });
  // the first folder back: the page loads itself again on it
  net.state.otherLibrary = false;
  const loaded = page.waitForEvent("load");
  await net.kill();
  await loaded;
  await expect.poll(() => editorText(page), { timeout: 20_000 }).toBe("# Kept\n\nw");
  await expect(page.locator("#status")).toHaveAttribute("data-state", "saved", { timeout: 20_000 });
  expect(readDoc(name).toString()).toBe("# Kept\n\nw");
});

// Found by the soak (soak.spec.ts, seed 7): typing a page had not sent was
// lost with the page when it was loaded again (a reload; a phone's browser
// that drops a page in the background and loads it again when shown).
test.describe("a page loaded again with typing it had not sent", () => {
  test.beforeEach(({}, info) => {
    test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  });

  test("the page loaded after it sends it", async ({ page }, info) => {
    test.setTimeout(60_000);
    const net = await relay(page);
    const name = `t/${info.project.name}-reload-unsent.md`;
    writeDoc(name, "# Kept\n\n");
    await openDoc(page, name, "# Kept\n\n");
    net.state.block = true;
    await net.kill();
    await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
    await toEnd(page);
    await page.keyboard.type("typed offline, then the page loaded again");
    await page.reload();
    net.state.block = false;
    await expect.poll(() => readDoc(name).toString(), { timeout: 20_000 }).toBe("# Kept\n\ntyped offline, then the page loaded again");
    await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
    expect(await editorText(page)).toBe("# Kept\n\ntyped offline, then the page loaded again");
  });

  test("typing in a note the page loaded again does not open is sent too", async ({ page }, info) => {
    test.setTimeout(60_000);
    const net = await relay(page);
    const typed = `t/${info.project.name}-reload-elsewhere/typed.md`;
    const other = `t/${info.project.name}-reload-elsewhere/other.md`;
    writeDoc(typed, "# Typed\n\n");
    writeDoc(other, "# Other\n");
    await openDoc(page, typed, "# Typed\n\n");
    net.state.block = true;
    await net.kill();
    await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
    await toEnd(page);
    await page.keyboard.type("typed before another note was asked for");
    // (offline, the other note waits for the connection; the page is
    // loaded again on its address)
    await page.evaluate((h) => (location.hash = h), hrefOf(other).slice(1));
    await page.reload();
    net.state.block = false;
    await expect.poll(() => editorText(page)).toBe("# Other\n");
    await expect.poll(() => readDoc(typed).toString(), { timeout: 20_000 }).toBe("# Typed\n\ntyped before another note was asked for");
  });

  test("in a note it does not open, what the server had of it is not doubled, and no copy made", async ({ page }, info) => {
    // (soak, seed 202 in Chromium: such typing was merged by its text, and
    // the line the server had in part became a conflict copy)
    test.setTimeout(60_000);
    const net = await relay(page);
    const dir = `t/${info.project.name}-reload-heard-elsewhere`;
    const typed = `${dir}/typed.md`;
    const other = `${dir}/other.md`;
    writeDoc(typed, "# Typed\n\n");
    writeDoc(other, "# Other\n");
    await openDoc(page, typed, "# Typed\n\n");
    net.deafen("down");
    await toEnd(page);
    await page.keyboard.type("first words");
    await expect.poll(() => readDoc(typed).toString()).toMatch(/^# Typed\n\nf/);
    net.deafen("up");
    await page.keyboard.type(" and more");
    net.state.block = true;
    await net.kill();
    await page.evaluate((h) => (location.hash = h), hrefOf(other).slice(1));
    await page.reload();
    net.state.block = false;
    await expect.poll(() => editorText(page)).toBe("# Other\n");
    await expect.poll(() => readDoc(typed).toString(), { timeout: 20_000 }).toBe("# Typed\n\nfirst words and more");
    expect(fs.readdirSync(path.join(library, dir)).sort()).toEqual(["other.md", "typed.md"]);
  });

  test("loaded again on another folder, it says so, and sends it when the first is back", async ({ page }, info) => {
    // (soak, seed 303 in Firefox: kept, and said nothing)
    test.setTimeout(60_000);
    const net = await relay(page);
    const name = `t/${info.project.name}-reload-other-folder.md`;
    writeDoc(name, "# First folder\n\n");
    await openDoc(page, name, "# First folder\n\n");
    net.state.block = true;
    await net.kill();
    await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
    await toEnd(page);
    await page.keyboard.type("typed for the first folder");
    // loaded again while another folder is served at the address: from
    // then on a page of that folder
    net.state.otherLibrary = true;
    await page.reload();
    net.state.block = false;
    await expect(notice(page)).toContainText("This tab holds typing that never reached its server", { timeout: 20_000 });
    await expect(notice(page)).toContainText(name);
    expect(readDoc(name).toString()).toBe("# First folder\n\n");
    // the first folder served again: the page goes back to it and sends it
    net.state.otherLibrary = false;
    await net.kill();
    await expect.poll(() => readDoc(name).toString(), { timeout: 30_000 }).toBe("# First folder\n\ntyped for the first folder");
  });

  test("what the server had of it is not doubled", async ({ page }, info) => {
    test.setTimeout(60_000);
    const net = await relay(page);
    const name = `t/${info.project.name}-reload-heard.md`;
    writeDoc(name, "# Once\n\n");
    await openDoc(page, name, "# Once\n\n");
    // the server's answers lost: it has the typing, the page does not know
    net.deafen("down");
    await toEnd(page);
    await page.keyboard.type("first words");
    // (its first push only: the page waits for the answer to push again)
    await expect.poll(() => readDoc(name).toString()).toMatch(/^# Once\n\nf/);
    // and then the page's messages lost too: the rest it never has
    net.deafen("up");
    await page.keyboard.type(" and more");
    await page.reload();
    await expect.poll(() => readDoc(name).toString(), { timeout: 20_000 }).toBe("# Once\n\nfirst words and more");
    await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
    expect(await editorText(page)).toBe("# Once\n\nfirst words and more");
  });
});

test.describe("an address that begins to serve another folder", () => {
  test.beforeEach(({}, info) => {
    test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  });

  test("a page that holds nothing unsent starts again", async ({ page }, info) => {
    const net = await relay(page);
    const name = `t/${info.project.name}-other-library/plain.md`;
    writeDoc(name, "# Kept\n");
    await page.goto(hrefOf(name));
    await expect.poll(() => editorText(page)).toContain("Kept");
    await page.evaluate(() => ((window as unknown as { first?: boolean }).first = true));
    net.state.otherLibrary = true;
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
    const name = `t/${info.project.name}-other-library/typed.md`;
    const text = "# Typed\n\nplain\n";
    writeDoc(name, text);
    await openDoc(page, name, text);
    net.state.block = true;
    await net.kill();
    await expect(page.locator("#status")).toHaveAttribute("data-state", /reconnecting|offline/);
    await toEnd(page);
    await page.keyboard.type("unsent words");
    net.state.otherLibrary = true;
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
    net.state.otherLibrary = false;
    await expect.poll(() => readDoc(name).toString(), { timeout: 20_000 }).toBe(`${text}unsent words`);
    await expect(alert).toBeHidden();
  });
});

test.describe("a file too large to send whole", () => {
  test.beforeEach(({}, info) => {
    test.skip(!["webkit", "chromium", "firefox"].includes(info.project.name), "the desktop engines");
  });

  test("a note whose colours would be too large opens without them, says why, and stays connected", async ({ page }, info) => {
    const net = await relay(page);
    const name = docName(info, "too-dense");
    // 1 MB of list items: 6.5 MB of colours, over the 4 MB a page is sent
    writeDoc(name, "- *a* **b** `c` [d](e) @f\n".repeat(40_000));
    await page.goto(hrefOf(name));
    await expect(notice(page)).toContainText("is too large to colour or preview", { timeout: 20_000 });
    await expect(page.locator(".cm-content .cm-line").first()).toHaveText("- *a* **b** `c` [d](e) @f");
    // no colours: the line has no spans of the server's styling
    expect(await page.locator(".cm-content .cm-line").first().locator("span").count()).toBe(0);
    await page.locator(".cm-content").click();
    await page.keyboard.press(process.platform === "darwin" ? "Meta+Home" : "Control+Home");
    await page.keyboard.type("# D\n");
    await expect.poll(() => readDoc(name).subarray(0, 4).toString(), { timeout: 20_000 }).toBe("# D\n");
    expect(net.state.connections).toBe(1);
  });

  test("a file whose opening drops the connection each time is not opened again", async ({ page }, info) => {
    test.setTimeout(60_000);
    const net = await relay(page);
    const { first } = await twoNotes(page, info.project.name, "net-drops");
    net.state.dropOpens = true;
    await page.goto(hrefOf(first));
    await expect(notice(page)).toContainText(`${first} is not opened again`, { timeout: 30_000 });
    await expect(notice(page)).toContainText("Reload the page to try again");
    // connected, and no more opening
    await expect(page.locator("#status")).not.toHaveAttribute("data-state", /reconnecting|offline/);
    const now = net.state.connections;
    await page.waitForTimeout(2_000);
    expect(net.state.connections).toBe(now);
  });
});

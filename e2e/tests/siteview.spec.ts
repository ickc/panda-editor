// The Site view's page (DESIGN, "The Site view's page"):
// the switch, the frame in the preview's place, its states in
// words, a page made again put in by its blocks, the panes kept together
// by headings, its links, a phone's Read pane. Against the two servers of
// the Site view's build (scripts/e2e: PANDA_SITE), each engine a made-up
// site of its own in their libraries; skipped when scripts/e2e found no
// libpandoc to build with. SITE_MEASURE=1 runs the measurements by hand
// (a key's cost with the Site view against the preview; a refresh by
// blocks against a load).

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type FrameLocator, type Page } from "@playwright/test";

import { editorCursor, editorDoc, fromMenu, hrefOf, library as mainLibrary, menuItem, summary, test } from "./helpers";

const SITE = process.env.PANDA_SITE ?? "";
const WIDE = { width: 1280, height: 800 };
const PHONE = { width: 390, height: 800 };

function own(kind: "restricted" | "trusted"): { url: string; library: string } {
  const dir = path.join(SITE, kind);
  return { url: fs.readFileSync(path.join(dir, "url"), "utf8").trim(), library: path.join(dir, "library") };
}

const CONFIG = `[site]
title = "Made up"
theme = "para"

[[collections]]
dir = "posts"

[files]
static = ""
`;

/** A made-up MathJax (the site's own script): "typesets" each formula
 * span it is given (a mark and a count), and counts its calls, as
 * MathJax 3's `typesetPromise` would be called. */
const MATHJAX = `const mj = {
  calls: 0,
  typesetPromise(nodes) {
    this.calls++;
    const roots = nodes && nodes.length ? nodes : [document.body];
    for (const r of roots) {
      const all = r.matches && r.matches("span.math") ? [r] : [];
      if (r.querySelectorAll) all.push(...r.querySelectorAll("span.math"));
      for (const m of all) if (!m.hasAttribute("data-typeset")) m.setAttribute("data-typeset", String(this.calls));
    }
    return Promise.resolve();
  },
};
// (kept: the theme's own MathJax, from a CDN in a trusted library, would
// take its place)
Object.defineProperty(window, "MathJax", { value: mj, writable: false, configurable: false });
addEventListener("DOMContentLoaded", () => mj.typesetPromise());
`;

/** Writes a site named `name` in `library`, its notes under `posts/`;
 * returns each note's path in the library. */
function writeSite(library: string, name: string, notes: Record<string, string>): Record<string, string> {
  const site = path.join(library, name);
  fs.mkdirSync(path.join(site, "posts"), { recursive: true });
  fs.mkdirSync(path.join(site, "static"), { recursive: true });
  fs.writeFileSync(path.join(site, "parasite.toml"), CONFIG);
  fs.writeFileSync(path.join(site, "static", "mj.js"), MATHJAX);
  const out: Record<string, string> = {};
  for (const [n, text] of Object.entries(notes)) {
    fs.writeFileSync(path.join(site, "posts", `${n}.md`), text);
    out[n] = `${name}/posts/${n}.md`;
  }
  return out;
}

const filler = (n: number, word = "line") => Array.from({ length: n }, (_, i) => `A ${word} of text, number ${i}, long enough to wrap in a narrow pane of the editor.`).join("\n\n");

/** A note of sections, each long. */
const SECTIONS = `---
title: Sections
---

<script src="../mj.js"></script>

Intro text.

## Alpha

${filler(30, "alpha")}

## Beta

${filler(30, "beta")}

## Gamma {#given}

${filler(30, "gamma")}

## Delta

${filler(30, "delta")} [the other note](other.md) and [away](https://example.org/away).

The end.
`;

const OTHER = `---
title: Other
---

The other note's text.
`;

/** Opens `note` of the server `url` on a wide window, and waits for its
 * text. */
async function openAt(page: Page, url: string, note: string, size = WIDE): Promise<void> {
  await page.setViewportSize(size);
  await page.goto(url + hrefOf(note));
  await expect.poll(() => editorDoc(page)).toContain("title:");
}

const site = (page: Page): FrameLocator => page.frameLocator("#site-frame");
/** The frame's own window (Playwright reaches into it whatever its origin). */
async function siteEval<T>(page: Page, f: () => T): Promise<T> {
  const frame = page.frames().find((fr) => /\/site\/[0-9a-f]{32}\//.test(fr.url()));
  if (frame === undefined) throw new Error("no Site view frame");
  return frame.evaluate(f);
}
/** The Site view frame's scroll position. */
const siteTop = (page: Page) => siteEval(page, () => scrollY).catch(() => -1);

/** The Site view chosen (the bar's button), its page there. */
async function chooseSite(page: Page, text: string): Promise<void> {
  await expect(page.locator("#site-toggle")).toBeVisible();
  await page.locator("#site-toggle").click();
  await expect(page.locator("body")).toHaveAttribute("data-site", "on");
  await expect(site(page).locator("body")).toContainText(text, { timeout: 60_000 });
}

/** The editor scrolled so that the line holding `words` is at its top. */
async function editorTo(page: Page, words: string): Promise<void> {
  await page.evaluate((w) => {
    type View = { state: { doc: { toString: () => string } }; lineBlockAt: (p: number) => { top: number }; documentTop: number; scrollDOM: HTMLElement };
    const v = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
    const at = v.state.doc.toString().indexOf(w);
    const s = v.scrollDOM;
    const put = () => {
      const pad = v.documentTop - s.getBoundingClientRect().top + s.scrollTop;
      s.scrollTop = pad + v.lineBlockAt(at).top;
    };
    s.dispatchEvent(new WheelEvent("wheel", { bubbles: true }));
    put();
    // (again once CodeMirror has drawn the lines there: their heights
    // were guessed)
    return new Promise<void>((done) =>
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          put();
          done();
        }),
      ),
    );
  }, words);
}

/** Where the line holding `words` is in the editor, from its visible
 * area's top. */
const editorHeightOf = (page: Page, words: string) =>
  page.evaluate((w) => {
    type View = { state: { doc: { toString: () => string } }; lineBlockAt: (p: number) => { top: number }; documentTop: number; scrollDOM: HTMLElement };
    const v = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
    const c = (v as unknown as { contentDOM: HTMLElement }).contentDOM;
    const top = c.getBoundingClientRect().top + parseFloat(getComputedStyle(c).paddingTop);
    return top + v.lineBlockAt(v.state.doc.toString().indexOf(w)).top - v.scrollDOM.getBoundingClientRect().top;
  }, words);

/** The editor's top line's text. */
const editorTopLine = (page: Page) =>
  page.evaluate(() => {
    type View = { state: { doc: { lineAt: (p: number) => { text: string } } }; lineBlockAtHeight: (h: number) => { from: number }; documentTop: number; scrollDOM: HTMLElement };
    const v = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
    const c = (v as unknown as { contentDOM: HTMLElement }).contentDOM;
    const top = c.getBoundingClientRect().top + parseFloat(getComputedStyle(c).paddingTop);
    return v.state.doc.lineAt(v.lineBlockAtHeight(v.scrollDOM.getBoundingClientRect().top - top + 2).from).text;
  });

/** Where an element of the Site view is from its view's top. */
const siteTopOf = (page: Page, selector: string) => site(page).locator(selector).first().evaluate((e) => e.getBoundingClientRect().top);

test.describe("the Site view", () => {
  test.skip(SITE === "", "no libpandoc: scripts/e2e built no Site view");

  test("the switch: only in a para site; remembered for the library; the frame sealed in the preview's place", async ({ page }, info) => {
    test.setTimeout(150_000);
    const engine = info.project.name;
    const server = own("restricted");
    const notes = writeSite(server.library, `switch-${engine}`, { a: SECTIONS, other: OTHER });
    const outside = `switch-${engine}-outside.md`;
    fs.writeFileSync(path.join(server.library, outside), "---\ntitle: Outside\n---\n\nNo site here.\n");
    // a server without the Site view (the main one): a note in a folder
    // with parasite.toml has no switch
    const mainNotes = writeSite(mainLibrary, `t/${engine}-nosite`, { a: SECTIONS });
    await openAt(page, "", mainNotes["a"]!);
    await expect(page.locator(".cm-content")).toContainText("Alpha");
    await expect(page.locator("#site-toggle")).toBeHidden();

    await openAt(page, server.url, notes["a"]!);
    // the switch: an icon, its words its name and tooltip, not pressed
    const toggle = page.locator("#site-toggle");
    await expect(toggle).toBeVisible();
    await expect(toggle).toHaveAccessibleName("Site view");
    await expect(toggle).toHaveAttribute("aria-pressed", "false");
    await expect(toggle).toHaveAttribute("title", /site builds it/);
    await expect(page.locator("#preview")).toBeVisible();
    await expect(page.locator("#site-frame")).toBeHidden();
    await chooseSite(page, "Intro text.");
    await expect(toggle).toHaveAttribute("aria-pressed", "true");
    // the frame: scripts on, no origin; at the capability's address
    const frame = page.locator("#site-frame");
    await expect(frame).toHaveAttribute("sandbox", "allow-scripts");
    expect(await frame.getAttribute("src")).toMatch(/^\/site\/[0-9a-f]{32}\//);
    await expect(frame).toBeVisible();
    // the preview's frame kept, not displayed
    await expect(page.locator("#preview")).toBeHidden();
    await expect(page.locator("#preview")).toHaveAttribute("src", /preview\.html/);
    // Panda's menu: a switch, checked
    await page.locator("#mark").click();
    await expect(menuItem(page, "Site view")).toHaveAttribute("aria-checked", "true");
    await page.keyboard.press("Escape");
    // a note outside a site: the preview, no switch
    await page.goto(server.url + hrefOf(outside));
    await expect.poll(() => editorDoc(page)).toContain("No site here.");
    await expect(toggle).toBeHidden();
    await expect(page.locator("body")).toHaveAttribute("data-site", "off");
    await expect(page.locator("#preview")).toBeVisible();
    // back in the site, after a reload: the choice remembered
    await openAt(page, server.url, notes["a"]!);
    await expect(page.locator("body")).toHaveAttribute("data-site", "on");
    await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
    // the command list's command turns it off; Panda's menu on again
    await fromMenu(page, "Every command…");
    await page.locator("#quick-input").fill("Site view or preview");
    await expect(page.locator("#quick-list")).toContainText("View: Site view or preview");
    await page.keyboard.press("Enter");
    await expect(page.locator("body")).toHaveAttribute("data-site", "off");
    await expect(page.locator("#preview")).toBeVisible();
    await expect(page.frameLocator("#preview").locator("body")).toContainText("Intro text.");
    await fromMenu(page, "Site view");
    await expect(page.locator("body")).toHaveAttribute("data-site", "on");
    // the preview's pane hidden: the Site view goes with it, and choosing
    // it shows the pane again
    await page.locator("#preview-toggle").click();
    await expect(page.locator("#site-frame")).toBeHidden();
    await expect(page.locator("body")).toHaveAttribute("data-site", "off");
    await page.locator("#preview-toggle").click();
    await expect(page.locator("body")).toHaveAttribute("data-site", "on");
    await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
  });

  test("states in words: the restricted library's line, a failure with the last page kept, its end", async ({ page }, info) => {
    test.setTimeout(150_000);
    const engine = info.project.name;
    for (const kind of ["restricted", "trusted"] as const) {
      const server = own(kind);
      const notes = writeSite(server.library, `states-${engine}`, { a: SECTIONS });
      await openAt(page, server.url, notes["a"]!);
      if ((await page.locator("body").getAttribute("data-site")) !== "on") await chooseSite(page, "Intro text.");
      else await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
      const notice = page.locator("#notice .states");
      if (kind === "restricted") {
        await expect(notice).toContainText("Restricted library: the page is shown without files from other hosts");
        // the way to trust is the shield's, one step away
        await expect(page.locator("#trust")).toBeVisible();
        continue;
      }
      await expect(notice).not.toContainText("Restricted library");
      // a text para cannot make a page of (its metadata unreadable): the
      // words, para's message, the last page kept under them
      await page.locator(".cm-content").click();
      await page.keyboard.press("Control+Home");
      await page.keyboard.press("ArrowDown");
      await page.keyboard.press("End");
      await page.keyboard.type(" [unclosed: {");
      await expect(notice).toContainText("The Site view could not make this page", { timeout: 30_000 });
      await expect(notice).toContainText("The last page made stays below.");
      await expect(site(page).locator("body")).toContainText("Intro text.");
      // put right: the words go
      for (let i = 0; i < " [unclosed: {".length; i++) await page.keyboard.press("Backspace");
      await expect(notice).not.toContainText("could not make this page", { timeout: 30_000 });
    }
  });

  test("a restricted library's site: its program filter said once, para's own run", async ({ page }, info) => {
    test.setTimeout(150_000);
    const server = own("restricted");
    const figure = "---\ntitle: Figures\n---\n\nIntro text.\n\n![A curve](https://example.org/a.png){#fig:a}\n\nSee @fig:a.\n";
    const shown = async (kind: "external" | "builtin") => {
      const name = `${kind}-${info.project.name}`;
      const notes = writeSite(server.library, name, { a: figure });
      fs.appendFileSync(path.join(server.library, name, "parasite.toml"), `\n[profiles.html]\nfilters = [{ ${kind} = "pandoc-xref" }]\n`);
      await openAt(page, server.url, notes["a"]!);
      if ((await page.locator("body").getAttribute("data-site")) !== "on") await chooseSite(page, "Intro text.");
      else await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
    };
    const warnings = page.locator("#notice .states").getByText("Para’s warnings for this site");
    await shown("external");
    await expect(warnings).toHaveCount(1);
    await expect(warnings).toContainText("Para’s warnings for this site (1): profile `html`: filter `pandoc-xref`: an untrusted site cannot run programs: skipped.");
    // (after the whole site's build and a page made again, the same)
    await page.locator(".cm-content").click();
    await page.keyboard.press("Control+End");
    await page.keyboard.type("More words.");
    await expect(site(page).locator("body")).toContainText("More words.", { timeout: 30_000 });
    await expect(warnings).toHaveCount(1);
    await expect(warnings).toContainText("(1)");
    await expect(site(page).locator("figcaption")).not.toContainText("Figure");
    await shown("builtin");
    await expect(site(page).locator("figcaption")).toContainText(/Figure\s1/);
    await expect(warnings).toHaveCount(0);
  });

  test("a site this build shows no page of (the App Store's, a filter that is a program): its words, in the page's place", async ({ page }, info) => {
    test.setTimeout(150_000);
    const server = own("restricted");
    const notes = writeSite(server.library, `alone-${info.project.name}`, { a: SECTIONS });
    // (the server's pages made that build's refusal, from when it is set)
    let refused = false;
    const words = "This site’s filter “f.py” is a program.";
    await page.routeWebSocket(/\/ws$/, (ws) => {
      const to = ws.connectToServer();
      ws.onMessage((m) => to.send(m));
      to.onMessage((m) => {
        if (!refused || typeof m !== "string" || !m.includes('"t":"site-page"')) return ws.send(m);
        const { t, path: of, version } = JSON.parse(m) as Record<string, unknown>;
        ws.send(JSON.stringify({ t, path: of, version, frame: "", failed: words, alone: true }));
      });
    });
    await openAt(page, server.url, notes["a"]!);
    if ((await page.locator("body").getAttribute("data-site")) !== "on") await chooseSite(page, "Intro text.");
    else await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
    refused = true;
    await page.locator(".cm-content").click();
    await page.keyboard.type("x");
    const notice = page.locator("#notice .states");
    await expect(notice).toContainText(words, { timeout: 30_000 });
    await expect(notice).not.toContainText("could not make this page");
    await expect(notice).not.toContainText("stays below");
    await expect(page.locator("#site-frame")).toHaveAttribute("src", "about:blank");
  });

  test("pandoc fetched (the App Store's build): said with its size; failed, its words alone and a Retry, which asks again once", async ({ page }, info) => {
    test.setTimeout(150_000);
    const server = own("restricted");
    const notes = writeSite(server.library, `fetch-${info.project.name}`, { a: SECTIONS });
    // (the server's pages made that build's: fetching, then failed, until
    // the Site view is asked for again)
    let failing = false;
    let asked = 0;
    const words = "The Site view needs pandoc, which could not be fetched: no network.";
    await page.routeWebSocket(/\/ws$/, (ws) => {
      const to = ws.connectToServer();
      ws.onMessage((m) => {
        if (failing && typeof m === "string" && (JSON.parse(m) as { t?: string }).t === "site") {
          asked += 1;
          failing = false;
        }
        to.send(m);
      });
      to.onMessage((m) => {
        if (!failing || typeof m !== "string" || !m.includes('"t":"site-page"')) return ws.send(m);
        const { t, path: of, version } = JSON.parse(m) as Record<string, unknown>;
        ws.send(JSON.stringify({ t, path: of, version, frame: "", preparing: true, fetching: 16_400_000 }));
        setTimeout(() => ws.send(JSON.stringify({ t, path: of, version, frame: "", failed: words, alone: true, retry: true })), 1_500);
      });
    });
    await openAt(page, server.url, notes["a"]!);
    if ((await page.locator("body").getAttribute("data-site")) !== "on") await chooseSite(page, "Intro text.");
    else await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
    failing = true;
    await page.locator(".cm-content").click();
    await page.keyboard.type("x");
    const notice = page.locator("#notice .states");
    await expect(notice).toContainText("a download of 17 MB", { timeout: 30_000 });
    await expect(notice).toContainText(words);
    await expect(notice).not.toContainText("could not make this page");
    await expect(page.locator("#site-frame")).toHaveAttribute("src", "about:blank");
    expect(asked).toBe(0);
    await notice.getByRole("button", { name: "Retry" }).click();
    await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
    await expect(notice).not.toContainText(words);
    expect(asked).toBe(1);
  });

  test("a page made again: only the blocks that changed, the scroll, typeset formulas and the page's state kept; a new head is a load", async ({ page }, info) => {
    test.setTimeout(150_000);
    const engine = info.project.name;
    const server = own("trusted"); // (a restricted site's own files are not run as scripts: its MathJax, here)
    const blocks = Array.from({ length: 300 }, (_, i) => (i % 3 === 0 ? `Block ${i} with $x_{${i}}^2 + y$ in it.` : i % 3 === 1 ? `$$\\sum_{k=0}^{${i}} k$$` : `Block ${i}, plain words.`)).join("\n\n");
    const notes = writeSite(server.library, `blocks-${engine}`, { long: `---\ntitle: Long\n---\n\n<script src="../mj.js"></script>\n\n${blocks}\n` });
    await openAt(page, server.url, notes["long"]!);
    await page.evaluate(() => localStorage.setItem("panda:follow", "off"));
    await page.reload();
    await expect.poll(() => editorDoc(page)).toContain("Block 297");
    if ((await page.locator("body").getAttribute("data-site")) !== "on") await chooseSite(page, "Block 297");
    else await expect(site(page).locator("body")).toContainText("Block 297", { timeout: 60_000 });
    // the made-up MathJax typeset every formula at the load
    await expect.poll(() => siteEval(page, () => document.querySelectorAll("span.math:not([data-typeset])").length)).toBe(0);
    // a mark on the page's window and on one block, the frame scrolled
    await siteEval(page, () => {
      (window as unknown as { kept: number }).kept = 1;
      const p = [...document.querySelectorAll("p")].find((e) => e.textContent?.includes("Block 152,"))!;
      p.dataset["kept"] = "yes";
      p.scrollIntoView({ block: "start" });
    });
    const top = await siteTop(page);
    expect(top).toBeGreaterThan(1000);
    // a word typed in block 153: that block alone replaced
    await page.evaluate(() => {
      type View = { state: { doc: { toString: () => string } }; dispatch: (t: object) => void; focus: () => void };
      const v = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
      const at = v.state.doc.toString().indexOf("Block 153 with") + "Block 153".length;
      v.dispatch({ selection: { anchor: at } });
      v.focus();
    });
    await page.keyboard.type(" changed $z$");
    await expect(site(page).locator("body")).toContainText("Block 153 changed", { timeout: 30_000 });
    await expect(page.locator("#site-frame")).toHaveAttribute("data-refresh", /^blocks \d+/);
    const after = await siteEval(page, () => ({
      kept: (window as unknown as { kept?: number }).kept,
      block: document.querySelector('p[data-kept="yes"]')?.textContent ?? "",
      calls: (window as unknown as { MathJax: { calls: number } }).MathJax.calls,
      untypeset: document.querySelectorAll("span.math:not([data-typeset])").length,
      changed: [...([...document.querySelectorAll("p")].find((e) => e.textContent?.includes("Block 153 changed"))?.querySelectorAll("span.math") ?? [])].map((m) => m.getAttribute("data-typeset")),
      first: document.querySelector("span.math")?.getAttribute("data-typeset"),
      y: scrollY,
    }));
    // no load: the window's state, the untouched block, its typeset
    // formula, the scroll position
    expect(after.kept).toBe(1);
    expect(after.block).toContain("Block 152,");
    expect(after.first).toBe("1");
    expect(after.calls).toBe(2);
    // (the changed block's new formula typeset now, its other kept as
    // typeset: only the run of nodes that differs was replaced)
    expect(after.changed).toEqual(["2", "1"]);
    expect(after.untypeset).toBe(0);
    expect(Math.abs(after.y - top)).toBeLessThan(2);
    // the title changed (the page's head): a load, the scroll kept
    await page.evaluate(() => {
      type View = { state: { doc: { toString: () => string } }; dispatch: (t: object) => void };
      const v = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
      const at = v.state.doc.toString().indexOf("title: Long") + "title: Long".length;
      v.dispatch({ changes: { from: at, insert: "er" }, userEvent: "input" });
    });
    await expect(page.locator("#site-frame")).toHaveAttribute("data-refresh", /^load \d+/, { timeout: 30_000 });
    await expect.poll(() => siteEval(page, () => (window as unknown as { kept?: number }).kept ?? 0)).toBe(0);
    await expect.poll(() => siteTop(page)).toBeGreaterThan(top - 50);
    expect(await siteTop(page)).toBeLessThan(top + 50);
  });

  test("kept together by headings: the editor leads, the Site view leads, a heading clicked", async ({ page }, info) => {
    test.setTimeout(150_000);
    const engine = info.project.name;
    const server = own("restricted");
    const notes = writeSite(server.library, `follow-${engine}`, { a: SECTIONS, other: OTHER });
    await openAt(page, server.url, notes["a"]!);
    if ((await page.locator("body").getAttribute("data-site")) !== "on") await chooseSite(page, "Intro text.");
    else await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
    await expect(site(page).locator("#given")).toHaveCount(1);
    // the editor scrolled to Gamma (its written id): the Site view shows
    // Gamma at the height it has in the editor
    const same = async (words: string, id: string, near = true) => {
      await expect
        .poll(async () => {
          const [a, b] = [await siteTopOf(page, id), await editorHeightOf(page, words)];
          return Math.abs(a - b) < 4 ? "same" : `${a} in the Site view, ${b} in the editor`;
        })
        .toBe("same");
      if (near) expect(Math.abs(await editorHeightOf(page, words))).toBeLessThan(120);
    };
    await editorTo(page, "## Gamma");
    await same("## Gamma", "#given");
    // to Beta (pandoc's id for its words)
    await editorTo(page, "## Beta");
    await same("## Beta", "#beta");
    // a line of Beta's section at the top: Beta above it, as high above
    await editorTo(page, "A beta of text, number 3,");
    await same("## Beta", "#beta", false);
    expect(await editorHeightOf(page, "## Beta")).toBeLessThan(-100);
    // the Site view scrolled with the pointer in it: it leads, the editor
    // follows by heading
    const box = (await page.locator("#site-frame").boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await site(page).locator("#delta").evaluate((e) => e.scrollIntoView({ block: "start" }));
    await expect.poll(async () => Math.abs(await editorHeightOf(page, "## Delta"))).toBeLessThan(4);
    // (waited for: the scroll may still be on its way when the height first fits)
    await expect.poll(() => editorTopLine(page)).toBe("## Delta");
    // a click on a heading in the Site view: the editor's cursor there,
    // the focus in the editor
    await site(page).locator("#alpha").scrollIntoViewIfNeeded();
    await site(page).locator("#alpha").click();
    await expect.poll(async () => (await editorCursor(page)).line).toBe("## Alpha");
    await expect.poll(async () => (await editorCursor(page)).focused).toBe(true);
    expect((await editorCursor(page)).inView).toBe(true);
  });

  test("links: another note of the site opens in the editor, another site's page in a new tab", async ({ page, context }, info) => {
    test.setTimeout(150_000);
    const engine = info.project.name;
    const server = own("restricted");
    const notes = writeSite(server.library, `links-${engine}`, { a: SECTIONS, other: OTHER });
    await openAt(page, server.url, notes["a"]!);
    if ((await page.locator("body").getAttribute("data-site")) !== "on") await chooseSite(page, "Intro text.");
    else await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
    const away = site(page).locator("a", { hasText: "away" });
    await away.scrollIntoViewIfNeeded();
    const [tab] = await Promise.all([context.waitForEvent("page"), away.click()]);
    expect(tab.url()).toBe("https://example.org/away");
    await tab.close();
    await site(page).locator("a", { hasText: "the other note" }).click();
    await expect.poll(() => editorDoc(page), { timeout: 20_000 }).toContain("The other note");
    expect(decodeURIComponent(new URL(page.url()).hash)).toBe(`#${notes["other"]}`);
    // (the note's Site view follows it)
    await expect(site(page).locator("body")).toContainText("The other note", { timeout: 60_000 });
  });

  test("a link with no click that the browser counts is not followed: said once for a page", async ({ page, context }, info) => {
    test.setTimeout(150_000);
    const engine = info.project.name;
    const server = own("restricted");
    const notes = writeSite(server.library, `unclicked-${engine}`, { a: SECTIONS, other: OTHER });
    // (Playwright's clicks count, and its `evaluate` too: the page's flag is the test's)
    await page.addInitScript(() => {
      Object.defineProperty(navigator, "userActivation", { value: { isActive: false, hasBeenActive: true }, writable: true, configurable: true });
    });
    await openAt(page, server.url, notes["a"]!);
    if ((await page.locator("body").getAttribute("data-site")) !== "on") await chooseSite(page, "Intro text.");
    else await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
    // every time it is said, counted
    await page.evaluate(() => {
      const w = window as unknown as { said: number };
      w.said = 0;
      new MutationObserver((all) => {
        for (const m of all) for (const n of m.addedNodes) if ((n.textContent ?? "").includes("did not tell of a click")) w.said++;
      }).observe(document.querySelector("#notice")!, { childList: true, subtree: true });
    });
    const said = () => page.evaluate(() => (window as unknown as { said: number }).said);
    const other = site(page).locator("a", { hasText: "the other note" });
    await other.click();
    await expect(page.locator('#notice [data-kind="answer"]')).toContainText("Not followed: the browser did not tell of a click on the link.");
    const first = await said();
    expect(first).toBeGreaterThan(0);
    // a script's links, and a page it asks to have loaded again: no more words
    await siteEval(page, () => {
      for (let i = 0; i < 20; i++) parent.postMessage({ panda: "link", href: "https://example.org/script" }, "*");
      parent.postMessage({ panda: "shown", version: 0, full: true }, "*");
    });
    await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
    await other.click();
    await page.waitForTimeout(500);
    expect(await said()).toBe(first);
    expect(await editorDoc(page)).toContain("Intro text.");
    expect(context.pages()).toHaveLength(1);
    // (the browser counts the next click)
    await page.evaluate(() => Object.assign(navigator, { userActivation: { isActive: true } }));
    await other.click();
    await expect.poll(() => editorDoc(page), { timeout: 20_000 }).toContain("The other note");
  });

  test("a notebook: the page the site's build made of it, as saved; its blocks, its headings, a link to it, a draft", async ({ page }, info) => {
    test.setTimeout(150_000);
    const server = own("restricted");
    const name = `notebook-${info.project.name}`;
    const cell = (type: string, source: string, more: object = {}) => ({ cell_type: type, id: source.replace(/\W/g, "").slice(0, 12), metadata: {}, source, ...more });
    const book = (front: string) =>
      JSON.stringify({
        nbformat: 4,
        nbformat_minor: 5,
        metadata: {},
        cells: [
          cell("raw", `---\n${front}\n---`),
          cell("markdown", `Intro of the book.\n\n## Alpha\n\n${filler(30, "alpha")}`),
          cell("code", "print(6 * 7)", { execution_count: 1, outputs: [{ output_type: "stream", name: "stdout", text: "forty-two\n" }] }),
          cell("markdown", `## Beta\n\n${filler(30, "beta")}`),
          cell("markdown", `## Gamma\n\n${filler(30, "gamma")}`),
        ],
      });
    const notes = writeSite(server.library, name, { a: "---\ntitle: A\n---\n\nSee [the book](book.ipynb).\n" });
    fs.writeFileSync(path.join(server.library, name, "parasite.toml"), CONFIG.replace('dir = "posts"', 'dir = "posts"\next = [".md", ".ipynb"]'));
    const file = path.join(server.library, name, "posts", "book.ipynb");
    fs.writeFileSync(file, book("title: Book"));
    fs.writeFileSync(path.join(server.library, name, "posts", "draft.ipynb"), book("title: Draft\ndraft: true"));

    // from a note's page, a link to it opens it, its own page in the frame
    await openAt(page, server.url, notes["a"]!);
    if ((await page.locator("body").getAttribute("data-site")) !== "on") await chooseSite(page, "See the book");
    await site(page).locator("a", { hasText: "the book" }).click({ timeout: 60_000 });
    await expect.poll(() => editorDoc(page), { timeout: 20_000 }).toContain("Intro of the book.");
    const body = site(page).locator("body");
    await expect(body).toContainText("Intro of the book.", { timeout: 60_000 });
    await expect(body).toContainText("forty-two");
    await expect(page.locator("#site-toggle")).toHaveAttribute("title", /as last saved/);
    await expect(page.locator("#notice .states")).not.toContainText("is being built");
    // the bar gets no strip for it
    await expect(page.getByRole("group", { name: "The page of the site shown" })).toBeHidden();

    // kept together by headings
    await editorTo(page, "## Beta");
    await expect.poll(async () => Math.abs((await siteTopOf(page, "#beta")) - (await editorHeightOf(page, "## Beta")))).toBeLessThan(6);

    // typed and saved: the changed blocks only, where it was scrolled to
    await siteEval(page, () => ((window as unknown as { kept: number }).kept = 1));
    const top = await siteTop(page);
    expect(top).toBeGreaterThan(500);
    await page.evaluate(() => {
      type View = { state: { doc: { toString: () => string } }; dispatch: (t: object) => void; focus: () => void };
      const v = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
      v.dispatch({ selection: { anchor: v.state.doc.toString().indexOf("A beta of text, number 1,") } });
      v.focus();
    });
    await page.keyboard.type("Typed. ");
    await expect(body).toContainText("Typed. A beta", { timeout: 30_000 });
    expect(fs.readFileSync(file, "utf8")).toContain("Typed. A beta");
    expect(await siteEval(page, () => (window as unknown as { kept?: number }).kept)).toBe(1);
    await expect(page.locator("#site-frame")).toHaveAttribute("data-refresh", /^blocks \d+/);
    await expect.poll(async () => Math.abs((await siteTop(page)) - top)).toBeLessThan(50);

    // a draft: said, and no page
    await page.goto(server.url + hrefOf(`${name}/posts/draft.ipynb`));
    await expect.poll(() => editorDoc(page)).toContain("draft: true");
    await expect(page.locator("#notice .states")).toContainText("the site does not publish this notebook", { timeout: 60_000 });
    await expect(body).not.toContainText("Intro of the book.");
  });

  for (const kind of ["restricted", "trusted"] as const) {
    test(`the whole site: its list of posts followed in the frame, kept up with a save, and back; ${kind}`, async ({ page }, info) => {
      test.setTimeout(150_000);
      const server = own(kind);
      const name = `whole-${info.project.name}`;
      const post = (title: string, words: string) => `---\ntitle: ${title}\ndate: 2026-01-02\ntags: [made]\n---\n\n${words}\n`;
      const notes = writeSite(server.library, name, {
        a: post("First post", `Words of the first. ${filler(40)}`),
        b: post("Second post", "Words of the second, about marmalade."),
      });
      fs.writeFileSync(path.join(server.library, name, "parasite.toml"), `${CONFIG.replace('dir = "posts"', 'dir = "posts"\nlisted = true')}\n[search]\n`);
      await openAt(page, server.url, notes["a"]!);
      if ((await page.locator("body").getAttribute("data-site")) !== "on") await chooseSite(page, "Words of the first.");
      else await expect(site(page).locator("body")).toContainText("Words of the first.", { timeout: 60_000 });
      const strip = page.getByRole("group", { name: "The page of the site shown" });
      await expect(strip).toBeHidden();

      // the front page, a list only the build makes: in the frame, the note
      // still in the editor
      await site(page).locator("a.brand").click();
      await expect(strip).toContainText("/", { timeout: 30_000 });
      const list = site(page).locator("main");
      await expect(list).toContainText("Second post");
      await expect(list).toContainText("First post");
      expect(decodeURIComponent(new URL(page.url()).hash)).toBe(`#${notes["a"]}`);

      // the note's title changed: the list follows the save
      const at = "---\ntitle: ".length;
      await page.evaluate((p) => {
        type View = { dispatch: (t: object) => void };
        const v = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
        v.dispatch({ changes: { from: p, insert: "New " }, userEvent: "input.type" });
      }, at);
      await expect(list).toContainText("New First post", { timeout: 30_000 });
      await expect(strip).toBeVisible();
      await page.screenshot({ path: `test-results/look-shots/whole-${info.project.name}-${kind}.png` });

      // back: the note's page, as it is now
      await strip.getByRole("button", { name: "Back" }).click();
      await expect(strip).toBeHidden();
      await expect(site(page).locator("h1").first()).toHaveText("New First post");
      await expect(site(page).locator("body")).toContainText("Words of the first.");

      // search: only where the site's own scripts run
      if (kind === "trusted") {
        await site(page).locator('form[role="search"] input').first().fill("marmalade");
        await site(page).locator('form[role="search"] input').first().press("Enter");
        await expect(strip).toContainText("search", { timeout: 30_000 });
        const found = site(page).locator("main a", { hasText: "Second post" });
        await expect(found.first()).toBeVisible({ timeout: 30_000 });
        await found.first().click();
      } else {
        await site(page).locator("a.brand").click();
        await list.locator("a", { hasText: "Second post" }).first().click({ timeout: 30_000 });
      }
      // a post in it: opened in Panda, its page in the frame
      await expect.poll(() => editorDoc(page), { timeout: 20_000 }).toContain("marmalade");
      await expect(strip).toBeHidden();
      await expect(site(page).locator("h1").first()).toHaveText("Second post", { timeout: 60_000 });
    });
  }

  test("a narrow screen: the Site view takes Read's place", async ({ page }, info) => {
    test.setTimeout(150_000);
    const engine = info.project.name;
    const server = own("restricted");
    const notes = writeSite(server.library, `narrow-${engine}`, { a: SECTIONS });
    await openAt(page, server.url, notes["a"]!);
    if ((await page.locator("body").getAttribute("data-site")) !== "on") await chooseSite(page, "Intro text.");
    await page.setViewportSize(PHONE);
    // no bar button on a phone: Panda's menu has the switch
    await expect(page.locator("#site-toggle")).toBeHidden();
    await expect(page.locator("#site-frame")).toBeHidden();
    await page.locator('#panes button[data-pane="preview"]').click();
    await expect(page.locator("#site-frame")).toBeVisible();
    await expect(page.locator("#preview")).toBeHidden();
    await expect(site(page).locator("body")).toContainText("Intro text.", { timeout: 60_000 });
    await page.locator("#mark").click();
    await expect(menuItem(page, "Site view")).toHaveAttribute("aria-checked", "true");
    await menuItem(page, "Site view").click();
    await expect(page.locator("#preview")).toBeVisible();
    await expect(page.locator("#site-frame")).toBeHidden();
    await expect(page.frameLocator("#preview").locator("body")).toContainText("Intro text.");
  });

  test("by hand: a key's cost with the Site view against the preview; a refresh by blocks against a load", async ({ page }, info) => {
    test.skip(!process.env["SITE_MEASURE"], "a measurement, run by hand: SITE_MEASURE=1 scripts/e2e tests/siteview.spec.ts");
    test.setTimeout(600_000);
    const engine = info.project.name;
    const server = own("trusted");
    const parts: string[] = [];
    for (let i = 0; i < 300; i++) parts.push(i % 30 === 0 ? `## Section ${i}\n` : i % 3 === 0 ? `Block ${i} with $x_{${i}}^2 + \\frac{a}{b}$ in it, and some more words to make a line.\n` : i % 3 === 1 ? `$$\\sum_{k=0}^{${i}} \\frac{k^2}{k+1}$$\n` : `Block ${i}, plain words, a sentence of the kind a note has, long enough.\n`);
    const notes = writeSite(server.library, `measure-${engine}`, { long: `---\ntitle: Long\n---\n\n<script src="../mj.js"></script>\n\n${parts.join("\n")}` });
    await openAt(page, server.url, notes["long"]!);
    await page.evaluate(() => localStorage.setItem("panda:follow", "off"));
    await page.reload();
    await expect.poll(() => editorDoc(page)).toContain("Block 297");
    await expect(page.locator("#status")).toHaveAttribute("data-state", /saved/);
    await expect(page.locator("#site-toggle")).toBeVisible();
    if ((await page.locator("#site-toggle").getAttribute("aria-pressed")) === "true") await page.locator("#site-toggle").click();
    await expect(page.locator("#preview")).toBeVisible();
    const cursorAt = (words: string) =>
      page.evaluate((w) => {
        type View = { state: { doc: { toString: () => string } }; dispatch: (t: object) => void; focus: () => void };
        const v = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
        const at = v.state.doc.toString().indexOf(w) + w.length;
        v.dispatch({ selection: { anchor: at }, scrollIntoView: true });
        v.focus();
      }, words);
    await page.evaluate(() => {
      const w = window as unknown as { clock: { frames: number[]; keys: number[]; painted: number[] } };
      w.clock = { frames: [], keys: [], painted: [] };
      document.addEventListener("keydown", (e) => w.clock.keys.push(e.timeStamp), true);
      const tick = (t: number) => {
        w.clock.frames.push(t);
        requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });
    const keys = async (label: string) => {
      await cursorAt("Block 152, plain words");
      await page.evaluate(() => {
        const w = window as unknown as { clock: { frames: number[]; keys: number[] } };
        w.clock.frames = [];
        w.clock.keys = [];
      });
      // 30 keys 120 ms apart, a pause of 1 s every ten (the Site view's
      // page made again in it)
      for (let i = 0; i < 30; i++) {
        await page.keyboard.type("x");
        await page.waitForTimeout(i % 10 === 9 ? 1000 : 120);
      }
      const r = await page.evaluate(() => {
        const { frames, keys } = (window as unknown as { clock: { frames: number[]; keys: number[] } }).clock;
        const toFrame = keys.map((k) => (frames.find((f) => f > k) ?? k) - k);
        const longest = keys.map((k) => {
          let worst = 0;
          for (let i = 1; i < frames.length; i++) if (frames[i]! > k && frames[i - 1]! < k + 120) worst = Math.max(worst, frames[i]! - frames[i - 1]!);
          return worst;
        });
        return { toFrame, longest };
      });
      info.annotations.push({ type: `${label}: key to its frame`, description: summary(r.toFrame) });
      info.annotations.push({ type: `${label}: longest frame after a key`, description: summary(r.longest) });
    };
    await keys("preview");
    await chooseSite(page, "Block 297");
    await keys("Site view");
    // refreshes: a word in block 152 (by blocks), the title (a load)
    const refreshes = async (label: string, words: string, n: number) => {
      const times: number[] = [];
      for (let i = 0; i < n; i++) {
        await page.evaluate(() => document.getElementById("site-frame")!.removeAttribute("data-refresh"));
        await cursorAt(words);
        await page.keyboard.type("y");
        await expect(page.locator("#site-frame")).toHaveAttribute("data-refresh", /\d/, { timeout: 30_000 });
        const how = (await page.locator("#site-frame").getAttribute("data-refresh"))!;
        expect(how.startsWith(label)).toBe(true);
        times.push(Number(how.split(" ")[1]));
        await page.waitForTimeout(300);
      }
      info.annotations.push({ type: `refresh by ${label}`, description: summary(times) });
    };
    await refreshes("blocks", "Block 152, plain words", 8);
    await refreshes("load", "title: Long", 8);
  });
});

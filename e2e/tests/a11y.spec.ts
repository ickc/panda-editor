// Accessibility (DESIGN, "Accessibility"): every view of the page and the
// preview, on ink and on paper, checked by axe-core against WCAG 2 A and
// AA, as `para` checks its themes; and what axe does not measure:
//
// - each stop of the Tab key has an outline;
// - what says something without words (a field's or a button's edge, a
//   task's box, an icon) is at least 3 to 1 on what it is drawn on (WCAG
//   1.4.11), measured from the colours computed.
//
// In Chromium only: the rules read the page's tree and its computed
// colours, which are the same in the three engines, and one engine keeps
// it quick. A view that fails says each rule with the elements.

import * as fs from "node:fs";
import { createRequire } from "node:module";

import { type Browser, type BrowserContextOptions, expect, type Frame, type Page } from "@playwright/test";

import { bareContext, expectOnDisk, hrefOf, menuItem, pageTest as test, writeDoc } from "./helpers";

const AXE = fs.readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");
const TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

/** A note with every place a colour goes wrong: code, links and marks
 * inside headings, quotes and tables, each kind of link, a formula that
 * fails, tasks, a title block. */
const NOTE = `---
title: Every kind of thing
subtitle: In one note
author: A. Writer
date: 2026-12-23
---

# A heading with \`code\` and [a link](https://example.org/)

Text with **strong**, *emphasis*, ~~struck~~, [marked]{.mark}, \`code\`,
[a link](https://example.org/), a [[wikilink]], a citation [@key] and a
note.[^n] <!-- a comment -->

- [x] done, with \`code\`
- [ ] not done, with [a link](https://example.org/)

> A quotation with \`code\` and [a link](https://example.org/).

| Item \`code\` | Cost |
|:------------|-----:|
| Paper       |    3 |
| [Ink](https://example.org/) | 12 |

: A caption with \`code\`

\`\`\`python
# a comment longer than a phone is wide, and than half of a small window is, so that it scrolls
@decorator
def name(x: int) -> str:
    return "text" + str(1.5) + None
\`\`\`

$$e^{i\\pi} + 1 = 0$$

A formula that fails: $\\frac{1$ and one that does not: $x^2$.

Term
:   What it means.

###### The smallest heading

[^n]: The note, with \`code\`.
`;

interface Found {
  rule: string;
  where: string[];
}

/** What axe finds in a frame's own document. */
async function axe(frame: Frame | Page): Promise<Found[]> {
  await frame.evaluate(AXE);
  return frame.evaluate(async (values) => {
    type Node = { target: unknown[]; any: { message: string }[]; all: { message: string }[]; none: { message: string }[] };
    const run = (window as unknown as { axe: { run: (d: Document, o: object) => Promise<{ violations: { id: string; nodes: Node[] }[] }> } }).axe;
    const r = await run.run(document, { runOnly: { type: "tag", values }, resultTypes: ["violations"], iframes: false });
    return r.violations.map((v) => ({
      rule: v.id,
      where: v.nodes
        // (the editor's text scrolls, and is itself what takes the focus:
        // axe does not count `contenteditable` as focusable, and the Tab
        // key's walk below reaches it)
        .filter((n) => !(v.id === "scrollable-region-focusable" && n.target.join(" ").endsWith(".cm-scroller")))
        .map((n) => `${n.target.join(" ")}: ${[...n.any, ...n.all, ...n.none].map((c) => c.message).join("; ")}`.slice(0, 260)),
    })).filter((f) => f.where.length > 0);
  }, TAGS);
}

/** What says something without words, and what of it must show. */
const EDGES: [selector: string, what: "border" | "icon"][] = [
  // (a table's caption has an edge only under the pointer or with the
  // focus: until then it is its words, "Add caption" or the caption; the
  // find panel's ways to match are check boxes under their icons)
  ["input:not(.te-caption, .find-switch *), textarea, select", "border"],
  [".icon", "icon"],
];

/** The contrasts under 3 to 1 of edges and icons shown. */
async function faint(frame: Frame | Page): Promise<Found[]> {
  return frame.evaluate((edges) => {
    type C = [number, number, number, number];
    const canvas = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;
    const colour = (css: string): C => {
      canvas.clearRect(0, 0, 1, 1);
      canvas.fillStyle = css;
      canvas.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = canvas.getImageData(0, 0, 1, 1).data as unknown as C;
      return [r, g, b, a / 255];
    };
    const over = (top: C, under: C): C => [0, 1, 2].map((i) => top[i]! * top[3] + under[i]! * (1 - top[3])).concat(1) as C;
    /** What `e` is drawn on: the grounds from it up, one over the other. */
    const ground = (e: Element | null): C => {
      const layers: C[] = [];
      for (let at = e; at !== null; at = at.parentElement) {
        const c = colour(getComputedStyle(at).backgroundColor);
        if (c[3] > 0) layers.push(c);
        if (c[3] === 1) break;
      }
      return layers.reduceRight((under, top) => over(top, under), [255, 255, 255, 1] as C);
    };
    const light = (c: C) => {
      const [r, g, b] = c.slice(0, 3).map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4)) as [number, number, number];
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    };
    const ratio = (a: C, b: C) => {
      const [hi, lo] = [light(a), light(b)].sort((x, y) => y - x) as [number, number];
      return (hi + 0.05) / (lo + 0.05);
    };
    const said = new Map<string, Set<string>>();
    const seen = new Set<Element>();
    for (const [selector, what] of edges) {
      for (const e of document.querySelectorAll<HTMLElement>(selector)) {
        if (seen.has(e) || !e.checkVisibility({ visibilityProperty: true, opacityProperty: true })) continue;
        seen.add(e);
        // (what cannot be used now, and what is under a dialog, need not)
        // (but a task's box, disabled in the preview, is what it says)
        if (!e.matches("[type=checkbox]") && e.closest(":disabled, [aria-disabled=true]") !== null) continue;
        const modal = document.querySelector("dialog:modal");
        if (modal !== null && !modal.contains(e)) continue;
        const s = getComputedStyle(e);
        const under = ground(e.parentElement);
        let r: number;
        if (what === "border") {
          // (a field told by its ground, or by its edge)
          const edge = parseFloat(s.borderTopWidth) > 0 && s.borderTopStyle !== "none" ? ratio(over(colour(s.borderTopColor), under), under) : 1;
          r = Math.max(edge, ratio(ground(e), under));
        } else r = ratio(over(colour(s.backgroundColor), under), under);
        if (r >= 3) continue;
        const name = `${e.tagName.toLowerCase()}${e.id === "" ? "" : `#${e.id}`}${e.dataset["icon"] === undefined ? "" : `[${e.dataset["icon"]}]`} in ${e.parentElement?.id || e.parentElement?.className || e.parentElement?.tagName.toLowerCase()}`;
        const all = said.get(what) ?? new Set();
        all.add(`${name}: ${r.toFixed(2)}`);
        said.set(what, all);
      }
    }
    return [...said].map(([what, where]) => ({ rule: `faint-${what}`, where: [...where] }));
  }, EDGES);
}

/** The stops of the Tab key with no indicator that shows. */
async function unseenFocus(page: Page): Promise<Found[]> {
  const unseen = new Set<string>();
  let first: string | null = null;
  // (in the text the Tab key indents: Escape first, as a person leaves it)
  if (await page.evaluate(() => document.activeElement?.classList.contains("cm-content") === true)) await page.keyboard.press("Escape");
  for (let i = 0; i < 80; i++) {
    await page.keyboard.press("Tab");
    const stop = await page.evaluate(() => {
      const e = document.activeElement as HTMLElement | null;
      if (e === null || e === document.body || e.tagName === "IFRAME") return null;
      // (the editor's text: its cursor is the indicator)
      if (e.classList.contains("cm-content")) return { key: "text", name: "text", seen: true };
      const shows = (x: Element | null) => {
        if (x === null) return false;
        const s = getComputedStyle(x);
        return s.outlineStyle !== "none" && parseFloat(s.outlineWidth) > 0;
      };
      const name = `${e.tagName.toLowerCase()}${e.id === "" ? "" : `#${e.id}`}${typeof e.className === "string" && e.className !== "" ? `.${e.className.split(" ")[0]}` : ""}`;
      // (an item of a tree shows it on its row)
      // (and a way to match, on the button its check box is drawn as)
      return { key: e.outerHTML.slice(0, 120), name, seen: shows(e) || shows(e.querySelector(":scope > .row")) || shows(e.closest(".find-switch")) };
    });
    if (stop === null) continue;
    if (stop.key === "text") {
      // (the find panel's stops all seen: Escape would close it)
      if ((await page.locator(".cm-search").count()) > 0) break;
      await page.keyboard.press("Escape");
    }
    if (stop.key === first) break;
    first ??= stop.key;
    if (!stop.seen) unseen.add(stop.name);
  }
  return unseen.size === 0 ? [] : [{ rule: "focus-not-visible", where: [...unseen] }];
}

/** One view on one ground: everything above, reported and expected to
 * find nothing. */
class Views {
  readonly lines: string[] = [];
  constructor(private readonly ground: string) {}

  async check(page: Page, name: string, tab = false): Promise<void> {
    // (a drawer, the mark and a folder's arrow turn for 150 ms)
    await page.waitForTimeout(300);
    const found = [...(await axe(page)), ...(await faint(page)), ...(tab ? await unseenFocus(page) : [])];
    this.say(name, found);
  }

  /** The preview: its frame runs no script at all, so what it holds is
   * copied into a page of its own, of the frame's size. */
  async checkPreview(page: Page, name: string): Promise<void> {
    const frame = page.frames().find((f) => f.url().endsWith("/preview.html"));
    if (frame === undefined) throw new Error("no preview");
    // (the keyboard on its way there: preview.ts's `reachScrollers`)
    await page.evaluate(() => window.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab" })));
    const html = await frame.evaluate(() => `<!doctype html>${document.documentElement.outerHTML}`);
    const box = (await page.locator("#preview").boundingBox())!;
    const copy = await page.context().newPage();
    await copy.setViewportSize({ width: Math.round(box.width), height: Math.round(box.height) });
    await copy.route("**/a11y-copy.html", (r) => r.fulfill({ contentType: "text/html; charset=utf-8", body: html.replace(/<meta http-equiv[^>]*>/gi, "") }));
    await copy.goto("/a11y-copy.html");
    this.say(`${name}: the preview`, [...(await axe(copy)), ...(await faint(copy))]);
    await copy.close();
  }

  /** Each fault once, under the first view that shows it. */
  private readonly said = new Set<string>();

  private say(name: string, all: Found[]): void {
    const found = all
      .map((f) => ({ rule: f.rule, where: f.where.filter((w) => !this.said.has(`${f.rule} ${w}`)) }))
      .filter((f) => f.where.length > 0);
    for (const f of found) for (const w of f.where) this.said.add(`${f.rule} ${w}`);
    for (const f of found) this.lines.push(`${this.ground}, ${name}: ${f.rule} ${f.where.length}\n    ${f.where.slice(0, process.env["A11Y_ALL"] ? Infinity : 4).join("\n    ")}`);
  }

  done(): void {
    expect(this.lines.join("\n")).toBe("");
  }
}

/** The folder of the test's own files. */
let dir = "";

const wide = { viewport: { width: 1280, height: 800 } };
const phone = { viewport: { width: 390, height: 844 }, hasTouch: true };

/** A page on `name` (none: no note open), writing and reading both on `ground`: the person's
 * settings as the server sends them, changed on their way (the settings
 * file itself is every test's). */
async function at(browser: Browser, options: BrowserContextOptions, ground: string, name: string): Promise<Page> {
  const context = await bareContext(browser, options);
  const page = await context.newPage();
  await page.routeWebSocket(/\/ws$/, (ws) => {
    const server = ws.connectToServer();
    ws.onMessage((m) => server.send(m));
    server.onMessage((m) => {
      if (typeof m !== "string" || !m.includes('"settings":{')) return ws.send(m);
      const a = JSON.parse(m) as { settings: { write: { ground: string }; read: { ground: string } } };
      a.settings.write.ground = a.settings.read.ground = ground;
      ws.send(JSON.stringify(a));
    });
  });
  await page.goto(name === "" ? "/" : hrefOf(name));
  await expect(page.locator("#bar")).toHaveAttribute("data-ground", ground);
  if (name !== "") await expect(page.locator("#status")).toHaveAttribute("data-state", "saved");
  return page;
}

/** The checks only look: the note is as it was. */
test.afterEach(async ({}, info) => {
  if (info.status === "passed") await expectOnDisk(`${dir}/Every kind.md`, NOTE);
});

test.beforeEach(({}, info) => {
  test.skip(info.project.name !== "chromium", "axe reads the tree and the colours, the same in every engine");
  test.setTimeout(120_000);
  dir = `t/a11y-${info.title.replace(/\W+/g, "-")}${info.repeatEachIndex}`;
  writeDoc(`${dir}/Every kind.md`, NOTE);
  writeDoc(`${dir}/Other.md`, "# Other\n\nA note.\n");
  writeDoc(`${dir}/Week.taskpaper`, "Inbox:\n\t- call @due(2026-11-30)\n\t- order @done(2026-11-20)\n\tA note.\n");
  writeDoc(`${dir}/tool.py`, "import os\n\n\ndef main():\n    # say it\n    print('hello', 1)\n");
  writeDoc(`${dir}/data.csv`, "a,b\n1,2\n3,4\n");
});

for (const ground of ["ink", "paper"] as const) {
  test(`${ground}: a note, its sides, the menus and the lists`, async ({ browser }) => {
    const views = new Views(ground);
    const empty = await at(browser, wide, ground, "");
    await expect(empty.locator("#tree .row").first()).toBeVisible();
    await views.check(empty, "no note open", true);
    await empty.close();
    const page = await at(browser, wide, ground, `${dir}/Every kind.md`);
    await expect(page.frameLocator("#preview").locator("mjx-container").first()).toBeVisible();
    await views.check(page, "a note beside its preview");
    await views.checkPreview(page, "beside the text");
    await page.locator("#preview-toggle").click();
    await page.locator("#right-toggle").click();
    await expect(page.locator("#contents-pane [role=treeitem]").first()).toBeVisible();
    await views.check(page, "both sidebars, Contents", true);
    await page.locator("#right-head").getByRole("button", { name: "History" }).click();
    await page.locator("#history-pane li button").first().click();
    await expect(page.locator("#history-pane pre")).not.toBeEmpty();
    await views.check(page, "History, a version shown", true);
    await page.locator("#right-toggle").click();

    await page.locator("#mark").click();
    await views.check(page, "Panda’s menu");
    await page.keyboard.press("Escape");
    await page.locator(`#tree [data-path="${dir}/Other.md"] > .row`).click({ button: "right" });
    await views.check(page, "the tree's menu");
    await menuItem(page, "Rename…").click();
    await expect(page.locator("#tree form.edit input")).toBeVisible();
    await views.check(page, "a name typed in the tree");
    await page.keyboard.press("Escape");
    await page.locator("#filter").fill(dir);
    await expect(page.locator("#matches [role=option]").first()).toBeVisible();
    await views.check(page, "the files filtered");
    await page.locator("#filter").fill("");

    await page.keyboard.press("Control+p");
    await page.locator("#quick-input").fill(dir);
    await expect(page.locator("#quick-list [role=option]").first()).toBeVisible();
    await views.check(page, "quick open");
    await page.keyboard.press("Escape");
    await page.keyboard.press("Control+Shift+p");
    await expect(page.locator("#quick-list [role=option]").first()).toBeVisible();
    await views.check(page, "the command list");
    await page.keyboard.press("Escape");

    await page.locator(".cm-content").click();
    await page.keyboard.press("Control+f");
    await page.keyboard.type("code");
    await expect(page.locator(".cm-searchMatch").first()).toBeVisible();
    await views.check(page, "finding in the note", true);

    await page.keyboard.press("Control+p");
    await page.locator("#quick-input").fill(`${dir}/Other`);
    await expect(page.locator("#quick-list [role=option]").first()).toHaveAttribute("data-path", `${dir}/Other.md`);
    await page.keyboard.press("Control+Enter");
    await expect(page.locator("#strip")).toBeVisible();
    await views.check(page, "two tabs", true);
    await page.context().close();
    views.done();
  });

  test(`${ground}: tables, outlines, code and the dialogs`, async ({ browser }) => {
    const views = new Views(ground);
    const page = await at(browser, wide, ground, `${dir}/Every kind.md`);
    await page.locator("#preview-toggle").click();
    await page.locator(".cm-line", { hasText: "Paper" }).click();
    await page.keyboard.press("Control+Alt+Enter");
    await expect(page.locator("#table-editor")).toBeVisible();
    await views.check(page, "the table editor");
    await page.locator("#table-editor .te-more").click();
    await views.check(page, "the table's menu");
    await page.keyboard.press("Escape");
    for (const [file, name] of [[`${dir}/Week.taskpaper`, "an outline, filtered"], [`${dir}/tool.py`, "a file of code"], [`${dir}/data.csv`, "a CSV file"]] as const) {
      await page.goto(hrefOf(file));
      await expect(page.locator("#file")).toContainText(file.split("/").at(-1)!.split(".")[0]!);
      if (file.endsWith(".taskpaper")) {
        await page.locator(".cm-content").click();
        await page.keyboard.press("Control+Alt+f");
        await page.keyboard.type("not @done");
        await expect(page.locator(".tp-filter-count")).toHaveText(/item/);
      }
      await views.check(page, name);
    }
    // (each dialog as the page has it, opened with nothing done first)
    const dialogs = await page.locator("dialog").evaluateAll((all) => all.map((d) => d.id));
    for (const id of dialogs.filter((d) => d !== "quick-open")) {
      await page.evaluate((id) => (document.getElementById(id) as HTMLDialogElement).showModal(), id);
      await views.check(page, `the dialog #${id}`);
      await page.evaluate((id) => (document.getElementById(id) as HTMLDialogElement).close(), id);
    }
    await page.context().close();
    views.done();
  });

  test(`${ground}: a phone`, async ({ browser }) => {
    const views = new Views(ground);
    const page = await at(browser, phone, ground, `${dir}/Every kind.md`);
    await views.check(page, "a phone, writing", true);
    await page.locator('#panes [data-pane="preview"]').click();
    await expect(page.frameLocator("#preview").locator("mjx-container").first()).toBeVisible();
    await views.check(page, "a phone, reading");
    await views.checkPreview(page, "a phone");
    await page.locator("#files-toggle").click();
    await views.check(page, "a phone, the files");
    await page.keyboard.press("Escape");
    await page.locator("#mark").click();
    await views.check(page, "a phone, Panda’s menu");
    await menuItem(page, "Contents").click();
    await views.check(page, "a phone, Contents");
    await page.context().close();
    views.done();
  });
}

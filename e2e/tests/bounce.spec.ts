// Typing near the bottom of the editor: the text
// must not move and come back within a key, nor move in two steps for one
// key, and the frames must be no longer than in the middle of the window.
//
// BOUNCE_MEASURE=1 runs the measurement by hand (recorded, not asserted):
// a made-up long note, keys typed at a person's speed with the cursor on
// the note's last lines, low in the window with text below, and in the
// middle (the control); preview shown and hidden, wide and narrow:
//
//     BOUNCE_MEASURE=1 scripts/e2e tests/bounce.spec.ts --project=webkit

import { type Browser, expect, type Page, type TestInfo } from "@playwright/test";

import { docName, hrefOf, newContext, preview, test, writeDoc } from "./helpers";

/** A long note: wrapped paragraphs, a list, hidden markup, formulas and
 * an image drawn in place, a table. */
function longNote(sections: number): string {
  const lines: string[] = [];
  for (let k = 1; k <= sections; k++) {
    lines.push(`## Section ${k}`, "");
    lines.push(
      `Prose of section ${k} with *emphasis*, **strong** words, a [link](https://example.org/${k}) and \`code\`, long enough ` +
        `to wrap in the editor: the quick brown fox jumps over the lazy dog, and again, and $x_${k}^2$ inline.`,
      "",
    );
    if (k % 2 === 0) lines.push(`- an item of ${k}`, `- another, with *emphasis*`, `- a third`, "");
    if (k % 3 === 0) lines.push("| Name | Value |", "|------|------:|", `| a${k} | ${k} |`, `| b${k} | ${k * 2} |`, "");
    if (k % 4 === 0) lines.push("$$", `\\sum_{i=1}^{${k}} i^2 = \\frac{${k}(${k}+1)(2\\cdot${k}+1)}{6}`, "$$", "");
    if (k % 5 === 0) lines.push(`![a figure](box.svg){width=240 height=160}`, "");
  }
  lines.push("The last paragraph, with *emphasis* and a formula $a^2+b^2$ in it, ends here.");
  return lines.join("\n") + "\n";
}

const SVG = '<svg xmlns="http://www.w3.org/2000/svg" width="240" height="160"><rect width="240" height="160" fill="#8ab"/></svg>';

/** What is typed: a sentence that wraps as it grows, Return, a line with
 * markup and a formula, Return twice, a short line. */
const TYPED = [
  " A sentence typed at the bottom that grows until it wraps onto a second row of the editor, and further,",
  " with a [link](https://example.org/a/long/address/hidden/away/from/the/cursor) in it.",
  "\n",
  "More words with *emphasis* and $y^2$ typed on a new line.",
  "\n\n$$\nz^2 = \\frac{1}{2}\n$$\n\n",
  "Short.",
];

type Where = "end" | "low" | "middle";

/** One frame's numbers, read after the frame's layout (a ResizeObserver
 * on an element resized at each frame), as they are painted. */
interface Frame {
  t: number;
  scroll: number;
  cursor: number;
  /** the cursor's bottom, from the top of the editor's visible area */
  bottom: number;
  /** the editor's visible height */
  client: number;
  height: number;
  preview: number;
}

interface Run {
  keys: number[];
  frames: Frame[];
  /** each animation frame's time */
  ticks: number[];
  /** when the core's styling of the text arrived */
  styled: number[];
}

/** Deterministic delays of 60 to 150 ms. */
function delays(n: number, seed: number): number[] {
  let s = seed;
  return Array.from({ length: n }, () => {
    s = (s * 1103515245 + 12345) % 2147483648;
    return 60 + (s % 91);
  });
}

type View = {
  state: {
    doc: {
      length: number;
      lineAt: (p: number) => { from: number; to: number; number: number };
      line: (n: number) => { from: number; to: number };
      toString: () => string;
    };
    selection: { main: { head: number; assoc: number } };
  };
  dispatch: (t: object) => void;
  focus: () => void;
  coordsAtPos: (p: number, side?: number) => { top: number; bottom: number } | null;
  lineBlockAt: (p: number) => { top: number; bottom: number };
  scrollDOM: HTMLElement;
  documentTop: number;
};

async function openNote(browser: Browser, name: string, look: Record<string, string>, size: { width: number; height: number }, styledDelay = 0): Promise<Page> {
  writeDoc(name, longNote(40));
  writeDoc(name.replace(/[^/]*$/, "box.svg"), SVG);
  const context = await newContext(browser, { viewport: size });
  await context.addInitScript((values) => {
    for (const [k, v] of Object.entries(values)) localStorage.setItem(`panda:${k}`, v);
  }, look);
  // (when the core's styling arrives: the socket's messages seen first)
  await context.addInitScript((delay) => {
    const Real = WebSocket;
    window.WebSocket = class extends Real {
      constructor(url: string | URL, protocols?: string | string[]) {
        super(url, protocols);
        this.addEventListener("message", (m: MessageEvent) => {
          const rec = (window as unknown as { rec?: { styled: number[] } }).rec;
          if (rec && typeof m.data === "string" && m.data.includes('"t":"styled"')) rec.styled.push(performance.now() + delay);
        });
      }
      // (a slower server: the styling's answer comes `delay` ms later)
      override set onmessage(f: ((m: MessageEvent) => void) | null) {
        super.onmessage =
          f === null || delay === 0
            ? f
            : (m: MessageEvent) => {
                if (typeof m.data === "string" && m.data.includes('"t":"styled"')) setTimeout(() => f.call(this, m), delay);
                else f.call(this, m);
              };
      }
      override get onmessage() {
        return super.onmessage;
      }
    } as typeof WebSocket;
  }, styledDelay);
  const page = await context.newPage();
  await page.goto(hrefOf(name));
  await expect.poll(async () => (await page.evaluate(() => document.querySelectorAll(".cm-line").length)) > 0).toBe(true);
  if (look["preview"] !== "hidden" && size.width >= 720) {
    await expect(preview(page).locator("h2")).toHaveCount(40);
    await expect(preview(page).locator("span.math.math-pending")).toHaveCount(0);
  }
  await page.waitForTimeout(1500);
  return page;
}

/** Puts the cursor where `where` says, as a person would (scrolled
 * there, then a click on the line's end). */
async function placeCursor(page: Page, where: Where): Promise<void> {
  await page.locator(".cm-content").click();
  if (where === "end") {
    await page.keyboard.press("Control+End");
  } else {
    // the end of a prose line near the given share of the window, with
    // text below it
    await page.evaluate(
      (share) => {
        const content = document.querySelector(".cm-content") as unknown as {
          cmTile: { root: { view: View } };
        };
        const view = content.cmTile.root.view;
        const doc = view.state.doc;
        const text = doc.toString();
        // section 20's prose: the middle of the note
        const at = text.indexOf("Prose of section 20 ");
        const line = doc.lineAt(at);
        const s = view.scrollDOM;
        const pad = view.documentTop - s.getBoundingClientRect().top + s.scrollTop;
        const block = view.lineBlockAt(line.from);
        s.scrollTop = pad + block.bottom - share * s.clientHeight;
        view.dispatch({ selection: { anchor: line.to } });
        view.focus();
      },
      where === "low" ? 0.9 : 0.5,
    );
    await page.keyboard.press("End");
  }
  await page.waitForTimeout(800);
}

/** Types `TYPED` at a person's speed, recording every frame. */
async function typeRecorded(page: Page, seed: number, chars = TYPED.join("")): Promise<Run> {
  await page.evaluate(() => {
    const content = document.querySelector(".cm-content") as unknown as {
      cmTile: { root: { view: View } };
    };
    const view = content.cmTile.root.view;
    const s = view.scrollDOM;
    const frame = document.getElementById("preview") as HTMLIFrameElement | null;
    const rec = {
      keys: [] as number[],
      frames: [] as Frame[],
      ticks: [] as number[],
      styled: [] as number[],
      on: true,
    };
    (window as unknown as { rec: typeof rec }).rec = rec;
    document.addEventListener("keydown", () => rec.keys.push(performance.now()), true);
    const probe = document.createElement("div");
    probe.style.cssText = "position:fixed;left:0;top:0;height:1px;width:1px;pointer-events:none;opacity:0";
    document.body.append(probe);
    let wide = false;
    new ResizeObserver(() => {
      const box = s.getBoundingClientRect();
      const at = view.coordsAtPos(view.state.selection.main.head, view.state.selection.main.assoc || 1);
      rec.frames.push({
        t: performance.now(),
        scroll: s.scrollTop,
        cursor: at === null ? NaN : at.top - box.top,
        bottom: at === null ? NaN : at.bottom - box.top,
        client: s.clientHeight,
        height: s.scrollHeight,
        preview: frame?.contentWindow?.scrollY ?? 0,
      });
    }).observe(probe);
    const tick = (now: number) => {
      if (!rec.on) return;
      rec.ticks.push(now);
      wide = !wide;
      probe.style.width = wide ? "2px" : "1px";
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  const waits = delays(chars.length, seed);
  for (let i = 0; i < chars.length; i++) {
    const c = chars[i]!;
    await page.keyboard.press(c === "\n" ? "Enter" : c === " " ? "Space" : c);
    await page.waitForTimeout(waits[i]!);
  }
  await page.waitForTimeout(600);
  return page.evaluate(() => {
    const rec = (window as unknown as { rec: Run & { on: boolean } }).rec;
    rec.on = false;
    return {
      keys: rec.keys,
      frames: rec.frames,
      ticks: rec.ticks,
      styled: rec.styled,
    };
  });
}

/** Per key: the frames from it to the next key. A bounce: the cursor's
 * place on screen goes one way and then the other within a key (by more
 * than 3 px each way), or the scroll position moves in two separate
 * frames for one key. */
export function analyse(run: Run): {
  keys: number;
  bounces: number;
  twoSteps: number;
  worst: number;
  frameMedian: number;
  frameP95: number;
  frameMax: number;
  scrolled: number;
  fell: number;
  gap: number;
  detail: string[];
} {
  let fell = 0;
  let gap = Infinity;
  const detail: string[] = [];
  let bounces = 0;
  let twoSteps = 0;
  let worst = 0;
  let scrolled = 0;
  const durations: number[] = [];
  const fs = run.frames;
  for (let i = 1; i < run.ticks.length; i++) durations.push(run.ticks[i]! - run.ticks[i - 1]!);
  for (let k = 0; k < run.keys.length; k++) {
    const from = run.keys[k]!;
    const to = run.keys[k + 1] ?? Infinity;
    // the frame before the key, then the key's frames
    const before = fs.filter((f) => f.t <= from).at(-1);
    const own = fs.filter((f) => f.t > from && f.t <= to);
    if (before === undefined || own.length === 0) continue;
    const series = [before, ...own];
    let moves = 0;
    let dir = 0;
    let reversed = false;
    let lo = before.cursor;
    let hi = before.cursor;
    for (let j = 1; j < series.length; j++) {
      const ds = series[j]!.scroll - series[j - 1]!.scroll;
      if (Math.abs(ds) > 0.5) moves++;
      const dc = series[j]!.cursor - series[j - 1]!.cursor;
      // (a caret moves a pixel or two within its row: not a move)
      if (Math.abs(dc) > 3) {
        const d = Math.sign(dc);
        if (dir !== 0 && d !== dir) reversed = true;
        dir = d;
      }
      lo = Math.min(lo, series[j]!.cursor);
      hi = Math.max(hi, series[j]!.cursor);
    }
    // the cursor out of view (or cut) when the next key comes: it moved
    // after the key's own scroll, and the next key scrolls again
    const last = own.at(-1)!;
    const out = last.bottom > last.client + 1 || last.cursor < -1;
    if (out) fell++;
    gap = Math.min(gap, last.client - last.bottom);
    if ((out || reversed || moves > 1) && detail.length < 10) {
      const styled = run.styled.filter((t) => t > from && t <= to).map((t) => Math.round(t - from));
      detail.push(
        `key ${k}${out ? " out" : ""}${reversed ? " back" : ""}${moves > 1 ? " two" : ""} styled@${styled.join(",")}: ` +
          series.map((f) => `${Math.round(f.t - from)}:${Math.round(f.scroll)}/${Math.round(f.cursor)}/${f.height}`).join(" "),
      );
    }
    if (moves > 0) scrolled++;
    if (moves > 1) twoSteps++;
    if (reversed) {
      bounces++;
      worst = Math.max(worst, hi - lo);
    }
  }
  durations.sort((a, b) => a - b);
  const q = (p: number) => Math.round(durations[Math.min(durations.length - 1, Math.floor(p * durations.length))] ?? NaN);
  return {
    keys: run.keys.length,
    bounces,
    twoSteps,
    worst: Math.round(worst),
    frameMedian: q(0.5),
    frameP95: q(0.95),
    frameMax: q(1),
    scrolled,
    fell,
    gap: Math.round(gap),
    detail,
  };
}

function record(info: TestInfo, line: string): void {
  console.log(`== ${info.project.name}: ${line}`);
}

test.use({ trace: "off" });

test("by hand: typing near the bottom of the editor, frame by frame", async ({ browser }, info) => {
  test.skip(!process.env["BOUNCE_MEASURE"], "a measurement, run by hand: BOUNCE_MEASURE=1 scripts/e2e tests/bounce.spec.ts");
  test.setTimeout(0);
  const layouts: [string, Record<string, string>, { width: number; height: number }][] = [
    ["wide, preview", { markup: "hidden", preview: "shown" }, { width: 1280, height: 800 }],
    ["wide, no preview", { markup: "hidden", preview: "hidden" }, { width: 1280, height: 800 }],
    ["wide, preview, markup shown", { markup: "shown", preview: "shown" }, { width: 1280, height: 800 }],
    ["narrow", { markup: "hidden" }, { width: 390, height: 760 }],
    // a phone's keyboard up: what is left of the page
    ["short", { markup: "hidden" }, { width: 390, height: 420 }],
    ["very short", { markup: "hidden" }, { width: 390, height: 260 }],
  ];
  let n = 0;
  for (const [label, look, size] of layouts) {
    for (const where of ["end", "low", "middle"] as Where[]) {
      // (BOUNCE_MEASURE=only:TEXT: the runs whose name holds TEXT)
      const only = /^only:(.*)$/.exec(process.env["BOUNCE_MEASURE"] ?? "")?.[1];
      if (only !== undefined && !`${label}, ${where}`.includes(only)) continue;
      const page = await openNote(browser, docName(info, `bounce-${n++}`), look, size, Number(process.env["BOUNCE_DELAY"] ?? 0));
      await placeCursor(page, where);
      const run = await typeRecorded(page, 7 + n);
      const a = analyse(run);
      const { detail, ...counts } = a;
      record(info, `${label}, ${where}: ${JSON.stringify(counts)}`);
      for (const d of detail) record(info, `  ${d}`);
      if (process.env["BOUNCE_MEASURE"] === "dump") {
        await info.attach(`${label}-${where}`, {
          body: JSON.stringify(run),
          contentType: "application/json",
        });
        console.log(`DUMP ${label}|${where} ${JSON.stringify(run)}`);
      }
      await page.context().close();
    }
  }
});

/** The editor's visible height, its line's height, and where the cursor
 * is in it (its top and bottom, from the editor's visible top). */
function where(page: Page): Promise<{ client: number; line: number; top: number; bottom: number }> {
  return page.evaluate(() => {
    const content = document.querySelector(".cm-content") as unknown as {
      cmTile: { root: { view: View & { defaultLineHeight: number } } };
    };
    const view = content.cmTile.root.view;
    const box = view.scrollDOM.getBoundingClientRect();
    const at = view.coordsAtPos(view.state.selection.main.head, view.state.selection.main.assoc || 1)!;
    return {
      client: view.scrollDOM.clientHeight,
      line: view.defaultLineHeight,
      top: at.top - box.top,
      bottom: at.bottom - box.top,
    };
  });
}

/** The gap a key keeps for an editor of that height (margin.ts). */
function gapFor(client: number, line: number): number {
  return Math.max(0, Math.min(3, Math.floor((Math.floor(client / line) - 1) / 2))) * line;
}

// what is typed: a sentence that wraps, a long address inside a link (a
// word wrapped in the middle), a new line
const LAST_LINES = " Words typed at the bottom that wrap, and a [link](https://example.org/a/long/address/hidden/away/from/the/cursor) in it.\nShort.";

for (const [label, size] of [
  ["wide", { width: 1280, height: 800 }],
  ["a phone's keyboard up", { width: 390, height: 420 }],
] as const) {
  test(`typing on a note's last lines (${label}): the cursor keeps a gap under it, and the text never moves back`, async ({ browser }, info) => {
    test.setTimeout(90_000);
    // (a note of its own for each size: the two tests run at once, and in
    // one note each would see the other's keys arrive as another page's,
    // a row added under its cursor a frame before the styling's scroll:
    // counted as a bounce, 6 runs of 13, by timing alone)
    const page = await openNote(browser, docName(info, `bounce-end-${size.width}`), { markup: "hidden", preview: "shown" }, size);
    await placeCursor(page, "end");
    const { client, line } = await where(page);
    const gap = gapFor(client, line);
    expect(gap).toBeGreaterThanOrEqual(size.height > 600 ? 3 * line : line);
    const a = analyse(await typeRecorded(page, 3, LAST_LINES));
    // (the measures, for the record)
    console.log(`== ${info.project.name}: ${label}: ${JSON.stringify({ ...a, detail: undefined })}`);
    for (const d of a.detail) console.log(`== ${info.project.name}:   ${d}`);
    expect(a.fell).toBe(0);
    expect(a.bounces).toBe(0);
    // (not asserted: when the cursor leaves the link, its address is
    // hidden by one answer of the core and the line's rows change again
    // at the next, so the text may move twice for that key; DESIGN,
    // "Typing near the bottom", Limits)
    // the text did move (the new rows), and the cursor kept its gap
    expect(a.scrolled).toBeGreaterThan(0);
    // (a key may add a row inside the gap: the next key scrolls by it)
    expect(a.gap).toBeGreaterThanOrEqual(gap - line - 6);
    await page.context().close();
  });
}

test("the wheel may put the cursor at the bottom edge; the next key brings the gap back, and the arrows keep it at the top", async ({ browser }, info) => {
  const page = await openNote(browser, docName(info, "bounce-wheel"), { markup: "hidden", preview: "shown" }, { width: 1280, height: 800 });
  await placeCursor(page, "middle");
  // scrolled (as by the wheel) until the cursor's line is at the bottom edge
  await page.evaluate(() => {
    const content = document.querySelector(".cm-content") as unknown as {
      cmTile: { root: { view: View } };
    };
    const view = content.cmTile.root.view;
    const s = view.scrollDOM;
    const at = view.coordsAtPos(view.state.selection.main.head, view.state.selection.main.assoc || 1)!;
    s.scrollTop += at.bottom - (s.getBoundingClientRect().top + s.clientHeight) + 2;
  });
  await page.waitForTimeout(300);
  const before = await where(page);
  expect(before.client - before.bottom).toBeLessThan(5);
  await page.keyboard.type("x");
  await expect
    .poll(async () => {
      const w = await where(page);
      return w.client - w.bottom;
    })
    .toBeGreaterThanOrEqual(3 * before.line - 6);
  // up the text by the arrows: the cursor stops three lines from the top
  for (let i = 0; i < 40; i++) await page.keyboard.press("ArrowUp");
  await expect.poll(async () => (await where(page)).top).toBeGreaterThanOrEqual(3 * before.line - 6);
  expect((await where(page)).top).toBeLessThan(4 * before.line + 6);
  await page.context().close();
});

test("a page of room below the last line: the end of a note scrolls to the top, and typing there never presses the end of what scrolls", async ({ browser }, info) => {
  const page = await openNote(browser, docName(info, "bounce-room"), { markup: "hidden", preview: "shown" }, { width: 1280, height: 800 });
  await placeCursor(page, "end");
  const room = () =>
    page.evaluate(() => {
      const content = document.querySelector(".cm-content") as HTMLElement;
      const s = content.closest(".cm-scroller") as HTMLElement;
      return { pad: parseFloat(getComputedStyle(content).paddingBottom), client: s.clientHeight, spare: s.scrollHeight - s.clientHeight - s.scrollTop };
    });
  await expect.poll(async () => (await room()).pad).toBeGreaterThan(0);
  const r = await room();
  // a page less about a line
  expect(r.pad).toBeGreaterThanOrEqual(r.client - 60);
  expect(r.pad).toBeLessThanOrEqual(r.client);
  // Returns and words at the end: there is always more to scroll below
  for (let i = 0; i < 8; i++) {
    await page.keyboard.press("Enter");
    await page.keyboard.type("more words");
  }
  await page.waitForTimeout(300);
  expect((await room()).spare).toBeGreaterThan(100);
  await page.context().close();
});

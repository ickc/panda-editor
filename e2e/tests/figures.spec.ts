// Plotly figures as pictures (DESIGN, "Plotly figures as pictures";
// figures.ts, figureload.ts, frame/figure.js, the core's shown.rs): a
// notebook's `application/vnd.plotly.v1+json` output is drawn by plotly.js
// in the page's one sealed frame and shown as a picture under its cell
// and in the preview; the same output with HTML beside its JSON; a hostile
// figure (markup and a `javascript:` link in its title, an `<img onerror>`
// in a label, a remote picture in its layout) draws with nothing run and
// nothing fetched from elsewhere, and messages forged in the frame's name
// change nothing; figures that cannot be drawn say why in both panes; a
// frame that stops answering is thrown away and made again. Every
// notebook and figure here is made by the test. With FIGURES_MEASURE set,
// the times are measured (recorded, not asserted).

import * as http from "node:http";
import type { AddressInfo } from "node:net";

import { expect, type Page } from "@playwright/test";

import { hrefOf, preview, server, test, writeDoc } from "./helpers";

const PLOTLY = "application/vnd.plotly.v1+json";

function lines(text: string): string[] {
  const out = text.split("\n").map((l) => `${l}\n`);
  out[out.length - 1] = out[out.length - 1]!.slice(0, -1);
  return out;
}

type Cell = Record<string, unknown>;
const md = (id: string, text: string): Cell => ({ cell_type: "markdown", id, metadata: {}, source: lines(text) });
const code = (id: string, text: string, count: number | null, outputs: unknown[]): Cell => ({
  cell_type: "code",
  execution_count: count,
  id,
  metadata: {},
  outputs,
  source: lines(text),
});

/** An output holding a figure (and, if given, other representations). */
const figure = (fig: unknown, more: Record<string, unknown> = {}) => ({ data: { [PLOTLY]: fig, ...more }, metadata: {}, output_type: "display_data" });

function notebook(cells: Cell[]): string {
  const nb = {
    cells,
    metadata: {
      kernelspec: { display_name: "Python 3", language: "python", name: "python3" },
      language_info: { name: "python" },
    },
    nbformat: 4,
    nbformat_minor: 5,
  };
  return JSON.stringify(nb, null, 1) + "\n";
}

const scatter = { data: [{ type: "scatter", x: [1, 2, 3, 4], y: [1, 4, 9, 16], mode: "markers" }], layout: { title: { text: "squares" } } };
const bars = { data: [{ type: "bar", x: ["a", "b", "c"], y: [3, 1, 2] }], layout: { width: 500, height: 300 } };

const line = (page: Page, text: string) => page.locator(".cm-content .cm-line", { hasText: text });

async function open(page: Page, name: string, first: string): Promise<void> {
  await page.goto(hrefOf(name));
  await expect(line(page, first).first()).toBeVisible({ timeout: 20_000 });
}

/** Each picture's state: loaded, its size, and its address's scheme. */
async function pictures(imgs: ReturnType<Page["locator"]>): Promise<{ loaded: boolean; width: number; height: number; scheme: string }[]> {
  return imgs.evaluateAll((all) =>
    all.map((e) => {
      const i = e as HTMLImageElement;
      return { loaded: i.complete && i.naturalWidth > 0, width: Number(i.getAttribute("width")), height: Number(i.getAttribute("height")), scheme: new URL(i.src).protocol };
    }),
  );
}

test("plotly figures are pictures under their cells and in the preview, and their HTML is not used", async ({ page }, info) => {
  const answered: string[] = [];
  page.context().on("request", (r) => answered.push(r.url()));
  const name = `t/${info.project.name}-fig/figures.ipynb`;
  writeDoc(
    name,
    notebook([
      md("aa11", "# Figures"),
      code("bb22", "fig.show()", 1, [figure(scatter)]),
      // as plotly's `notebook` renderer has it: the JSON beside HTML with
      // a script, which the preview's frame would not run
      code("cc33", "fig.show()", 2, [figure(bars, { "text/html": ["<div id=\"plotly-html\">html</div><script>window.ran=1</script>"], "text/plain": ["Figure()"] })]),
      md("dd44", "After the figures."),
    ]),
  );
  await open(page, name, "# Figures");
  const editor = page.locator(".cm-content .pd-out-figure img");
  await expect(editor).toHaveCount(2, { timeout: 20_000 });
  const f = preview(page);
  const shown = f.locator(".nb-figure img");
  await expect(shown).toHaveCount(2, { timeout: 20_000 });
  await expect.poll(async () => (await pictures(editor)).every((p) => p.loaded)).toBe(true);
  await expect.poll(async () => (await pictures(shown)).every((p) => p.loaded)).toBe(true);
  // the size the figure names, else plotly's own
  expect(await pictures(shown)).toEqual([
    { loaded: true, width: 700, height: 450, scheme: "blob:" },
    { loaded: true, width: 500, height: 300, scheme: "blob:" },
  ]);
  expect((await pictures(editor)).map((p) => p.scheme)).toEqual(["blob:", "blob:"]);
  // the figure, not its HTML
  await expect(f.locator(".nb-html, #plotly-html")).toHaveCount(0);
  await expect(f.locator("p", { hasText: "After the figures." })).toBeVisible();
  // one frame, sealed; each figure fetched once (the two panes share it)
  const frames = page.locator("iframe.pd-figure-frame");
  await expect(frames).toHaveCount(1);
  expect(await frames.getAttribute("sandbox")).toBe("allow-scripts");
  const fetched = answered.filter((u) => u.includes("type=plotly"));
  expect(fetched).toHaveLength(2);
  expect(answered.filter((u) => new URL(u).origin !== server.origin && !/^(data|blob|about):/.test(u))).toEqual([]);
});

test("figures that cannot be drawn say so in both panes, and a map is drawn", async ({ page }, info) => {
  const name = `t/${info.project.name}-fig/cannot.ipynb`;
  const cases: [string, unknown, string][] = [
    ["unknown", { data: [{ type: "nosuchtrace", x: [1], y: [1] }] }, "a trace type this plotly.js does not know"],
    ["tiles", { data: [{ type: "scattermap", lat: [51.5], lon: [-0.1] }] }, "map tiles"],
    ["outlines", { data: [{ type: "scattergeo", lat: [51.5], lon: [-0.1] }], layout: { geo: { resolution: 50 } } }, "detailed outlines"],
    ["invalid", { data: "not a list" }, "not a figure plotly.js can read"],
    // (a carpet of one point: plotly.js throws)
    ["threw", { data: [{ type: "carpet", a: [1], b: [1], y: [1] }] }, "plotly.js could not draw"],
    // over the bound (FIGURE_MAX, 16 MB of JSON): named, never fetched
    ["large", { data: [{ type: "scatter", y: new Array(4_300_000).fill(0.5) }] }, "too large to show"],
  ];
  writeDoc(
    name,
    notebook([
      md("aa11", "# Cannot"),
      ...cases.map(([id, fig], i) => code(`c${i}${id}`, `# ${id}`, i + 1, [figure(fig)])),
      code("map1", "# a map", 9, [figure({ data: [{ type: "scattergeo", lat: [51.5, 40.7], lon: [-0.1, -74.0] }] })]),
    ]),
  );
  await open(page, name, "# Cannot");
  const f = preview(page);
  for (const [, , words] of cases) {
    await expect(f.locator(".nb-outputs .nb-unshown", { hasText: words })).toHaveCount(1, { timeout: 20_000 });
  }
  // the editor draws only what is near its view: scrolled down, each
  for (const [, , words] of cases) {
    const said = page.locator(".cm-content .pd-outputs .pd-out-note", { hasText: words });
    for (let i = 0; i < 30 && (await said.count()) === 0; i++) {
      await page.locator(".cm-scroller").evaluate((e) => e.scrollBy(0, 300));
      await page.waitForTimeout(100);
    }
    await expect(said).toHaveCount(1, { timeout: 20_000 });
  }
  // the map: its outlines come with Panda
  await expect(f.locator(".nb-figure img")).toHaveCount(1);
  await expect.poll(async () => (await pictures(f.locator(".nb-figure img"))).every((p) => p.loaded)).toBe(true);
});

/** A hostile figure, its
 * addresses the test's own server's. */
function hostile(c: string): unknown {
  const runs = (tag: string) => `parent.pwned='${tag}';top.pwned='${tag}';fetch('${c}/ran-${tag}')`;
  return {
    data: [{ type: "scatter", x: [1, 2], y: [1, 2], mode: "markers+text", text: [`<img src="${c}/beacon-text.png" onerror="${runs("onerror")}">`, "b"] }],
    layout: {
      title: { text: `<a href="javascript:${runs("js-link")}">click</a><script>${runs("script")}</script>` },
      images: [{ source: `${c}/beacon-image.png`, xref: "paper", yref: "paper", x: 0, y: 1, sizex: 0.3, sizey: 0.3 }],
      xaxis: { title: { text: `<img src="${c}/beacon-axis.png" onerror="${runs("axis")}">` } },
    },
  };
}

test("a hostile figure is drawn with nothing run and nothing fetched from elsewhere, and no forged message is believed", async ({ page }, info) => {
  const hits: string[] = [];
  const canary = http.createServer((req, res) => {
    hits.push(req.url ?? "");
    res.end();
  });
  await new Promise<void>((done) => canary.listen(0, "127.0.0.1", done));
  const c = `http://127.0.0.1:${(canary.address() as AddressInfo).port}`;
  // (a request the policy stops is still announced, in Chromium, and
  // then fails: what counts is one that was answered)
  const requested: string[] = [];
  page.context().on("requestfinished", (r) => requested.push(r.url()));
  const dialogs: string[] = [];
  page.on("dialog", (d) => {
    dialogs.push(d.message());
    void d.dismiss();
  });
  const name = `t/${info.project.name}-fig/hostile.ipynb`;
  writeDoc(name, notebook([md("aa11", "# Hostile"), code("bb22", "fig", 1, [figure(hostile(c))]), md("cc33", "After.")]));
  await open(page, name, "# Hostile");
  const f = preview(page);
  for (const imgs of [page.locator(".cm-content .pd-out-figure img"), f.locator(".nb-figure img")]) {
    await expect(imgs).toHaveCount(1, { timeout: 20_000 });
    await expect.poll(async () => (await pictures(imgs)).every((p) => p.loaded)).toBe(true);
    await imgs.click();
    // (a click opens it live, over the preview: live.spec.ts has the
    // hostile figure live; closed here for the next click)
    await expect(page.locator("#live")).toHaveCount(1);
    await page.locator("#live").focus();
    await page.keyboard.press("Escape");
    await expect(page.locator("#live")).toHaveCount(0);
  }
  // messages in the frame's name: answers for figures never asked for,
  // a picture too large, the wrong shapes; and the same from the page's
  // own window: none of them is believed
  const sealed = page.frames().find((fr) => fr.url().includes("figure-frame-"));
  expect(sealed).toBeDefined();
  const forge = (): void => {
    const svg = '<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><text y="9">forged</text></svg>';
    const to = window === window.top ? window : window.parent;
    for (let id = 0; id < 20; id++) to.postMessage({ id, ok: true, svg, width: 10, height: 10 }, "*");
    to.postMessage({ id: 2, ok: true, svg: 5, width: 10, height: 10 }, "*");
    to.postMessage({ id: 2, ok: true, svg, width: 1e9, height: -1 }, "*");
    to.postMessage({ ready: true }, "*");
    to.postMessage("x".repeat(1 << 20), "*");
    to.postMessage(null, "*");
  };
  await sealed!.evaluate(forge);
  await page.evaluate(forge);
  // the next figure is the real one, drawn at its size
  await page.goto("about:blank");
  const second = `t/${info.project.name}-fig/after-hostile.ipynb`;
  writeDoc(second, notebook([md("aa11", "# After"), code("bb22", "fig", 1, [figure(bars)])]));
  await open(page, second, "# After");
  await expect(f.locator(".nb-figure img")).toHaveCount(1, { timeout: 20_000 });
  await page.frames().find((fr) => fr.url().includes("figure-frame-"))!.evaluate(forge);
  await page.waitForTimeout(1500);
  expect(await pictures(f.locator(".nb-figure img"))).toEqual([{ loaded: true, width: 500, height: 300, scheme: "blob:" }]);
  const outcome = await page.evaluate(() => ({
    page: (window as unknown as { pwned?: string }).pwned ?? null,
    preview: ((document.getElementById("preview") as HTMLIFrameElement).contentWindow as unknown as { pwned?: string }).pwned ?? null,
  }));
  canary.close();
  const elsewhere = requested.filter((u) => !/^(data|blob|about):/.test(u) && new URL(u).origin !== server.origin);
  expect({ outcome, dialogs, hits, elsewhere }).toEqual({ outcome: { page: null, preview: null }, dialogs: [], hits: [], elsewhere: [] });
});

test("a frame taken over: its hostile SVG runs nothing as a picture, nor opened as a page, and the frame cannot navigate away", async ({ page, context }, info) => {
  test.setTimeout(90_000);
  const hits: string[] = [];
  const canary = http.createServer((req, res) => {
    hits.push(req.url ?? "");
    res.end();
  });
  await new Promise<void>((done) => canary.listen(0, "127.0.0.1", done));
  const c = `http://127.0.0.1:${(canary.address() as AddressInfo).port}`;
  // what each would do: reach the test's server, reach this server (whose
  // origin the `blob:` address has), and leave a mark
  const runs = (tag: string) => `fetch('${c}/ran-${tag}');fetch('/healthz?pwned-${tag}');try{localStorage.setItem('pwned','${tag}')}catch(e){};document.title='pwned-${tag}';if(window.opener)window.opener.pwned='${tag}'`;
  const svg = [
    `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="300" height="200" onload="${runs("onload")}" xml:base="${c}/base/" style="background-image: image-set('${c}/image-set.png' 1x); fill: rgb(0, 0, 255)">`,
    `<script>${runs("script")}</script>`,
    `<style>@font-face { font-family: f; src: url(${c}/font.woff) } text { font-family: f }</style>`,
    `<defs><rect id="r" width="5" height="5"/></defs><use href="#r" x="200" y="150"/><text x="200" y="190" style="cursor: url(${c}/cursor.png), auto">t</text>`,
    `<a href="javascript:${runs("js-link")}"><rect width="150" height="150" fill="red"/></a>`,
    `<foreignObject x="150" width="150" height="150"><div xmlns="http://www.w3.org/1999/xhtml"><img src="${c}/fo.png" onerror="${runs("onerror")}"/></div></foreignObject>`,
    `<image href="${c}/image.png" x="0" y="150" width="20" height="20"/>`,
    `</svg>`,
  ].join("");
  // the frame, stood in for: it answers every figure with that SVG; and
  // asked for the second figure, it tries to take itself elsewhere with
  // the figure's data in the address
  await page.route("**/assets/figure-frame-*.html", (route) =>
    route.fulfill({
      status: 200,
      headers: {
        "content-type": "text/html; charset=utf-8",
        "cache-control": "no-store",
        "content-security-policy": "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'",
      },
      body: `<!doctype html><script>
        let n = 0;
        addEventListener("message", (e) => {
          if (++n === 2) { location.href = ${JSON.stringify(c)} + "/navigated?" + encodeURIComponent(e.data.figure.slice(0, 50)); return; }
          parent.postMessage({ id: e.data.id, ok: true, svg: ${JSON.stringify(svg).replace(/<\//g, "<\\/")}, width: 300, height: 200 }, "*");
        });
        parent.postMessage({ ready: true }, "*");
      </script>`,
    }),
  );
  const requested: string[] = [];
  context.on("requestfinished", (r) => requested.push(r.url()));
  const dialogs: string[] = [];
  context.on("dialog", (d) => {
    dialogs.push(d.message());
    void d.dismiss();
  });
  const name = `t/${info.project.name}-fig/taken.ipynb`;
  writeDoc(name, notebook([md("aa11", "# Taken"), code("bb22", "fig", 1, [figure(scatter)]), code("cc33", "fig", 2, [figure(bars)])]));
  await open(page, name, "# Taken");
  const f = preview(page);
  // (a) as pictures, in both panes, clicked
  const shown = f.locator(".nb-figure img");
  await expect(shown).toHaveCount(1, { timeout: 20_000 });
  await expect.poll(async () => (await pictures(shown)).every((p) => p.loaded)).toBe(true);
  await shown.click({ position: { x: 10, y: 10 } });
  const inEditor = page.locator(".cm-content .pd-out-figure img").first();
  await expect(inEditor).toHaveCount(1);
  await inEditor.click();
  // (b) its address opened as a page: in a new tab of the same context,
  // and by `window.open` from the page; its link clicked there
  const address = (await shown.getAttribute("src")) ?? "";
  expect(address.startsWith("blob:")).toBe(true);
  const tab = await context.newPage();
  await tab.goto(address).catch(() => {});
  const [popup] = await Promise.all([context.waitForEvent("page"), page.evaluate((a) => void window.open(a), address)]);
  await popup.waitForLoadState().catch(() => {});
  for (const p of [tab, popup]) await p.mouse.click(10, 10).catch(() => {});
  // opened as a page, it is drawing only (svgclean.ts)
  const left = await tab.evaluate(() => document.querySelectorAll("script, foreignObject, a, [onload], image[href]:not([href^='data:'])").length).catch(() => -1);
  expect(left).toBe(0);
  // the second figure: the frame tried to leave; it said nothing, so in
  // time the figure says so
  await expect(f.locator(".nb-figure .nb-unshown", { hasText: "took longer than 15 s" })).toHaveCount(1, { timeout: 30_000 });
  const marks = {
    page: await page.evaluate(() => ({ pwned: (window as unknown as { pwned?: string }).pwned ?? null, stored: localStorage.getItem("pwned") })),
    titles: await Promise.all([tab, popup].map((p) => p.title().catch(() => "closed"))),
  };
  canary.close();
  const ran = requested.filter((u) => u.includes("pwned") || u.startsWith(c));
  expect({ marks, dialogs, hits, ran }).toEqual({
    marks: { page: { pwned: null, stored: null }, titles: [expect.not.stringMatching(/pwned/), expect.not.stringMatching(/pwned/)] },
    dialogs: [],
    hits: [],
    ran: [],
  });
});

test("a frame that stops answering is thrown away and made again", async ({ page }, info) => {
  test.setTimeout(90_000);
  // the first frame answers that it is ready, then nothing more
  let served = 0;
  await page.route("**/assets/figure-frame-*.html", async (route) => {
    served++;
    if (served > 1) return route.continue();
    await route.fulfill({
      status: 200,
      headers: {
        "content-type": "text/html; charset=utf-8",
        "cache-control": "no-store",
        "content-security-policy": "sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline'",
      },
      body: `<!doctype html><script>parent.postMessage({ ready: true }, "*")</script>`,
    });
  });
  const name = `t/${info.project.name}-fig/stops.ipynb`;
  writeDoc(name, notebook([md("aa11", "# Stops"), code("bb22", "fig", 1, [figure(scatter)]), code("cc33", "fig", 2, [figure(bars)])]));
  await open(page, name, "# Stops");
  const f = preview(page);
  await expect(page.locator("iframe.pd-figure-frame")).toHaveCount(1, { timeout: 20_000 });
  await page.locator("iframe.pd-figure-frame").evaluate((e) => e.setAttribute("data-first", ""));
  // the first figure: no answer within the time limit, said in both panes
  const late = "took longer than 15 s to draw";
  await expect(f.locator(".nb-figure .nb-unshown", { hasText: late })).toHaveCount(1, { timeout: 30_000 });
  await expect(page.locator(".cm-content .pd-out-figure .pd-out-note", { hasText: late })).toHaveCount(1);
  // the second: drawn in a new frame
  await expect(f.locator(".nb-figure img")).toHaveCount(1, { timeout: 20_000 });
  await expect.poll(async () => (await pictures(f.locator(".nb-figure img"))).every((p) => p.loaded)).toBe(true);
  await expect(page.locator("iframe.pd-figure-frame")).toHaveCount(1);
  await expect(page.locator("iframe.pd-figure-frame[data-first]")).toHaveCount(0);
  expect(served).toBe(2);
});

/** A line of `n` points, as plotly's own JSON has it (its numbers). */
function lineOf(n: number, seed = 1): unknown {
  let v = seed;
  const y = Array.from({ length: n }, () => (v += Math.sin(v * 12.9898) * 0.5));
  return { data: [{ type: "scatter", mode: "lines", x: Array.from({ length: n }, (_, i) => i), y }], layout: { title: { text: `${n} points` } } };
}

test("a notebook of 200 figures opens and scrolls, the figures on the screen first", async ({ page }, info) => {
  test.setTimeout(180_000);
  const name = `t/${info.project.name}-fig/many.ipynb`;
  const cells: Cell[] = [md("aa11", "# Many")];
  for (let i = 0; i < 200; i++) cells.push(md(`m${i}`, `Figure ${i}.`), code(`c${i}`, `fig${i}`, i + 1, [figure(lineOf(200, i + 1))]));
  writeDoc(name, notebook(cells));
  const start = Date.now();
  await open(page, name, "# Many");
  const f = preview(page);
  // the first screen's figures, as pictures, in both panes
  await expect(page.locator(".cm-content .pd-out-figure img").first()).toBeVisible({ timeout: 30_000 });
  await expect(f.locator(".nb-figure img").first()).toBeVisible({ timeout: 30_000 });
  const firstScreen = Date.now() - start;
  // (the far ones wait: the last has no picture yet)
  await expect(f.locator(".nb-figure").last().locator("img")).toHaveCount(0);
  // the place of a figure not drawn yet is held at its size
  const held = await f.locator(".nb-figure").last().evaluate((e) => [Math.round(e.getBoundingClientRect().width), Math.round(e.getBoundingClientRect().height)]);
  expect(held[1]).toBeGreaterThan(100);
  // the last figure: drawn sooner than its turn when gone to
  // to the end of the text, as a person goes there (the preview follows)
  await line(page, "# Many").click();
  const scrolled = Date.now();
  await page.keyboard.press("Control+End");
  await expect(f.locator(".nb-figure").last().locator("img")).toHaveCount(1, { timeout: 30_000 });
  const lastDrawn = Date.now() - scrolled;
  const drawnThen = await f.locator(".nb-figure img").count();
  expect(drawnThen).toBeLessThan(150);
  // and all of them in the end, the page idle
  await expect(f.locator(".nb-figure img")).toHaveCount(200, { timeout: 120_000 });
  const all = Date.now() - start;
  // pictures only: nothing live until a click (DESIGN, "Live outputs";
  // live.spec.ts has 200 outputs with their own scripts beside them)
  await expect(page.locator("#live, iframe.pd-live-frame")).toHaveCount(0);
  // (the preview's, a frame of Panda's own; and the Site view's, empty)
  await expect(page.locator("iframe")).toHaveCount(3);
  await expect(page.locator("#site-frame")).toHaveAttribute("src", "about:blank");
  const memory = await page.evaluate(() => (performance as unknown as { memory?: { usedJSHeapSize: number } }).memory?.usedJSHeapSize ?? null);
  console.log(`${info.project.name}: 200 figures: first screen's pictures ${firstScreen} ms; the last, gone to, ${lastDrawn} ms (${drawnThen} drawn by then); all ${all} ms; JS heap ${memory === null ? "n/a" : `${Math.round(memory / 1048576)} MB`}`);
});

// ---- measurements (FIGURES_MEASURE=1 scripts/e2e tests/figures.spec.ts):
// recorded as annotations and printed, not asserted. The bounds they set
// are DESIGN's, "Plotly figures as pictures".

const measuring = process.env.FIGURES_MEASURE !== undefined && process.env.FIGURES_MEASURE !== "";

/** Opens `name` (its first line a heading `first`) and waits for the
 * preview to be its. */
async function openFresh(page: Page, name: string, first: string): Promise<void> {
  await open(page, name, first);
  await expect(preview(page).locator("h1", { hasText: first.slice(2) })).toHaveCount(1, { timeout: 60_000 });
}

/** Opens `name` and waits for its preview's `n` figures to be pictures or
 * sentences: the time, from the address. */
async function openDrawn(page: Page, name: string, first: string, n: number, timeout = 170_000): Promise<number> {
  const t0 = Date.now();
  await openFresh(page, name, first);
  await expect
    .poll(
      () =>
        preview(page)
          .locator(".nb-figure")
          .evaluateAll((all) => all.filter((e) => (e.querySelector("img") as HTMLImageElement | null)?.complete || (e.textContent !== "" && e.textContent !== "A plotly figure: being drawn.")).length),
      { timeout, intervals: [20] },
    )
    .toBe(n);
  return Date.now() - t0;
}

/** Each key's time to its character drawn, typing `chars` at the end of
 * the editor's line `at`, and the gaps between frames meanwhile. */
async function typeTimed(page: Page, at: string, chars: string): Promise<{ keys: number[]; frames: number[] }> {
  await line(page, at).click();
  await page.keyboard.press("End");
  await page.evaluate(() => {
    const w = window as unknown as { probe: { key: number; times: number[]; want: string }; frames: { last: number; gaps: number[] } };
    w.probe = { key: 0, times: [], want: "" };
    document.addEventListener("keydown", (e) => (w.probe.key = e.timeStamp), true);
    new MutationObserver(() => {
      const p = w.probe;
      if (p.want !== "" && document.querySelector(".cm-content")!.textContent!.includes(p.want)) {
        p.times.push(performance.now() - p.key);
        p.want = "";
      }
    }).observe(document.querySelector(".cm-content")!, { childList: true, subtree: true, characterData: true });
    w.frames = { last: performance.now(), gaps: [] };
    const tick = (t: number) => {
      w.frames.gaps.push(t - w.frames.last);
      w.frames.last = t;
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  });
  let typed = at;
  for (const c of chars) {
    typed += c;
    await page.evaluate((want) => ((window as unknown as { probe: { want: string } }).probe.want = want), typed);
    await page.keyboard.type(c);
    await expect.poll(() => page.evaluate(() => (window as unknown as { probe: { want: string } }).probe.want)).toBe("");
  }
  return {
    keys: await page.evaluate(() => (window as unknown as { probe: { times: number[] } }).probe.times),
    frames: await page.evaluate(() => (window as unknown as { frames: { gaps: number[] } }).frames.gaps.slice(1)),
  };
}

const stats = (xs: number[]) => {
  const s = [...xs].sort((a, b) => a - b);
  return { median: Math.round(s[Math.floor(s.length / 2)] ?? 0), max: Math.round(s.at(-1) ?? 0) };
};

test.describe("measured", () => {
  test.skip(!measuring, "FIGURES_MEASURE is not set");
  test.describe.configure({ mode: "serial" });

  test("the library's load, and figures of growing size", async ({ page }, info) => {
    test.setTimeout(900_000);
    const dir = `t/${info.project.name}-fig-measure`;
    const rows: string[] = [];
    const one = async (label: string, fig: unknown): Promise<void> => {
      const name = `${dir}/${label.replace(/[^a-z0-9]+/gi, "-")}.ipynb`;
      // (each its own first line: the editor shows the next notebook
      // before its preview, which is waited for)
      const text = notebook([md("aa11", `# M ${label}`), code("bb22", "fig", 1, [figure(fig)])]);
      writeDoc(name, text);
      const ms = await openDrawn(page, name, `# M ${label}`, 1);
      const said = await preview(page).locator(".nb-figure").textContent();
      rows.push(`${label} (${(text.length / 1048576).toFixed(1)} MB): ${ms} ms${said ? ` "${said}"` : ""}`);
    };
    await one("cold: the library loaded, a figure of 4 points", scatter);
    await one("warm: 4 points", scatter);
    for (const n of [10_000, 50_000, 100_000, 200_000, 400_000, 800_000]) {
      await one(`scatter, ${n} points`, lineOf(n));
      const gl = lineOf(n) as { data: { type: string }[] };
      gl.data[0]!.type = "scattergl";
      await one(`scattergl, ${n} points`, gl);
    }
    info.annotations.push({ type: "figures by size", description: rows.join("; ") });
    console.log(`${info.project.name}: ${rows.join("\n  ")}`);
  });

  test("many figures: 10, 50, 200", async ({ page }, info) => {
    test.setTimeout(900_000);
    const rows: string[] = [];
    for (const n of [10, 50, 200]) {
      const name = `t/${info.project.name}-fig-measure/many-${n}.ipynb`;
      const cells: Cell[] = [md("aa11", `# Many ${n}`)];
      for (let i = 0; i < n; i++) cells.push(md(`m${i}`, `Figure ${i}.`), code(`c${i}`, `fig${i}`, i + 1, [figure(lineOf(1000, i + 1))]));
      writeDoc(name, notebook(cells));
      const t0 = Date.now();
      await openFresh(page, name, `# Many ${n}`);
      await expect(preview(page).locator(".nb-figure img").first()).toBeVisible({ timeout: 60_000 });
      const first = Date.now() - t0;
      await expect(preview(page).locator(".nb-figure img")).toHaveCount(n, { timeout: 600_000 });
      const all = Date.now() - t0;
      // one picture's SVG, made again in the sealed frame (the page's
      // policy keeps the test from reading a `blob:`)
      const sealed = page.frames().find((fr) => fr.url().includes("figure-frame-"))!;
      const svg = await sealed.evaluate(async (fig) => {
        const P = (window as unknown as { Plotly: { newPlot: (...a: unknown[]) => Promise<unknown>; toImage: (...a: unknown[]) => Promise<string> } }).Plotly;
        const g = document.createElement("div");
        document.body.append(g);
        const f = fig as { data: unknown; layout: unknown };
        await P.newPlot(g, f.data, { ...(f.layout as object), width: 700, height: 450 }, { staticPlot: true });
        const url = await P.toImage(g, { format: "svg", width: 700, height: 450 });
        g.remove();
        return decodeURIComponent(url.slice("data:image/svg+xml,".length)).length;
      }, lineOf(1000, 1));
      const heap = await page.evaluate(() => (performance as unknown as { memory?: { usedJSHeapSize: number } }).memory?.usedJSHeapSize ?? 0);
      rows.push(`${n} figures of 1,000 points: first ${first} ms, all ${all} ms, SVG kept ${((svg * n) / 1048576).toFixed(1)} MB (${Math.round(svg / 1024)} KB each), JS heap ${heap ? (heap / 1048576).toFixed(0) + " MB" : "n/a"}`);
    }
    info.annotations.push({ type: "many figures", description: rows.join("; ") });
    console.log(`${info.project.name}: ${rows.join("\n  ")}`);
  });

  test("typing while 50 figures are being drawn", async ({ page }, info) => {
    test.setTimeout(600_000);
    const rows: string[] = [];
    for (const figures of [false, true]) {
      const name = `t/${info.project.name}-fig-measure/typing-${figures}.ipynb`;
      const cells: Cell[] = [md("aa11", `# Typing ${figures}\n\nSome text here`)];
      for (let i = 0; i < 50; i++) cells.push(code(`c${i}`, `fig${i}`, i + 1, figures ? [figure(lineOf(20_000, i + 1))] : []));
      writeDoc(name, notebook(cells));
      await openFresh(page, name, `# Typing ${figures}`);
      const before = await preview(page).locator(".nb-figure img").count();
      const { keys, frames } = await typeTimed(page, "Some text here", " qwertyuiopasdfghjklzxcvbnm");
      const after = await preview(page).locator(".nb-figure img").count();
      rows.push(`${figures ? "50 figures of 20,000 points" : "no figures"}: key to character ${JSON.stringify(stats(keys))} ms, frames ${JSON.stringify(stats(frames))} ms, pictures ${before} then ${after}`);
    }
    info.annotations.push({ type: "typing while drawing", description: rows.join("; ") });
    console.log(`${info.project.name}: ${rows.join("\n  ")}`);
  });

  test("an HTML output (a table) of 1, 5 and 20 MB in the preview", async ({ page }, info) => {
    test.setTimeout(900_000);
    const rows: string[] = [];
    for (const mb of [1, 5, 20]) {
      const row = (i: number) => `<tr>\n<th>${i}</th>\n<td>${(i * 0.7071).toFixed(6)}</td>\n<td>${(i * 1.4142).toFixed(6)}</td>\n<td>label ${i}</td>\n</tr>\n`;
      const parts: string[] = ['<table border="1" class="dataframe">\n<thead><tr><th></th><th>a</th><th>b</th><th>c</th></tr></thead>\n<tbody>\n'];
      let size = parts[0]!.length;
      let i = 0;
      while (size < mb << 20) {
        const r = row(i++);
        parts.push(r);
        size += r.length;
      }
      parts.push("</tbody>\n</table>\n");
      const name = `t/${info.project.name}-fig-measure/html-${mb}.ipynb`;
      writeDoc(name, notebook([md("aa11", `# Table ${mb}\n\nSome text here`), code("bb22", "df", 1, [{ data: { "text/html": [parts.join("")], "text/plain": ["df"] }, metadata: {}, output_type: "execute_result", execution_count: 1 }])]));
      const t0 = Date.now();
      await open(page, name, `# Table ${mb}`);
      const cellsWanted = 3 * (i - 1);
      let shown = -1;
      try {
        await expect
          .poll(() => preview(page).locator(".nb-html").evaluate((h, w) => (h.shadowRoot?.querySelectorAll("td").length ?? 0) >= w, cellsWanted), { timeout: 120_000 })
          .toBe(true);
        shown = Date.now() - t0;
      } catch {
        shown = -1;
      }
      const said = await preview(page).locator(".nb-unshown").allTextContents();
      const { keys, frames } = await typeTimed(page, "Some text here", " qwertyuiop");
      rows.push(`${mb} MB (${i} rows): the table shown ${shown < 0 ? "never" : `${shown} ms`}${said.length ? ` "${said.join(" ")}"` : ""}; key to character ${JSON.stringify(stats(keys))} ms, frames ${JSON.stringify(stats(frames))} ms`);
    }
    info.annotations.push({ type: "HTML tables", description: rows.join("; ") });
    console.log(`${info.project.name}: ${rows.join("\n  ")}`);
  });
});


test("the cleaning changes nothing a person sees: plotly's own pictures and the kept ones are the same pixels", async ({ page }, info) => {
  test.setTimeout(90_000);
  const figs: [string, unknown][] = [
    ["scatter", scatter],
    ["bars", bars],
    ["line", lineOf(5000)],
    ["map", { data: [{ type: "scattergeo", lat: [51.5, 40.7], lon: [-0.1, -74.0] }] }],
    ["heat map, a link in its title", { data: [{ type: "heatmap", z: [[1, 2], [3, 4]] }], layout: { title: { text: "<b>bold</b> <a href='https://example.org'>a link</a>" } } }],
    ["pie", { data: [{ type: "pie", values: [1, 2, 3], labels: ["a", "b", "c"] }] }],
    ["sankey", { data: [{ type: "sankey", node: { label: ["a", "b"] }, link: { source: [0], target: [1], value: [1] } }] }],
    ["scattergl", { data: [{ type: "scattergl", x: [1, 2, 3], y: [1, 3, 2] }] }],
  ];
  const name = `t/${info.project.name}-fig/same.ipynb`;
  writeDoc(name, notebook([md("aa11", "# Same"), ...figs.map(([id, fig], i) => code(`s${i}`, `# ${id}`, i + 1, [figure(fig)]))]));
  await open(page, name, "# Same");
  const shown = preview(page).locator(".nb-figure img");
  await expect(shown).toHaveCount(figs.length, { timeout: 30_000 });
  await expect.poll(async () => (await pictures(shown)).every((p) => p.loaded)).toBe(true);
  const sealed = page.frames().find((fr) => fr.url().includes("figure-frame-"))!;
  const rows: string[] = [];
  for (let i = 0; i < figs.length; i++) {
    const kept = (await shown.nth(i).getAttribute("src")) ?? "";
    const { width, height } = (await pictures(shown.nth(i)))[0]!;
    // plotly's own picture of the same figure, made again in the frame
    const raw = await sealed.evaluate(
      async ([fig, width, height]) => {
        const P = (window as unknown as { Plotly: { newPlot: (...a: unknown[]) => Promise<unknown>; toImage: (...a: unknown[]) => Promise<string> } }).Plotly;
        const g = document.createElement("div");
        document.body.append(g);
        const f = fig as { data: unknown; layout?: object };
        await P.newPlot(g, f.data, { ...(f.layout ?? {}), width, height }, { staticPlot: true });
        const url = await P.toImage(g, { format: "svg", width, height });
        g.remove();
        return decodeURIComponent(url.slice("data:image/svg+xml,".length));
      },
      [figs[i]![1], width, height] as const,
    );
    // both drawn on a canvas of the page; the pixels that differ
    const differ = await page.evaluate(
      async ([kept, raw, width, height]) => {
        const draw = async (src: string) => {
          const img = new Image();
          img.src = src;
          await img.decode();
          const c = document.createElement("canvas");
          [c.width, c.height] = [width, height];
          const x = c.getContext("2d")!;
          x.drawImage(img, 0, 0, width, height);
          return x.getImageData(0, 0, width, height).data;
        };
        const a = await draw(kept);
        const b = await draw(URL.createObjectURL(new Blob([raw], { type: "image/svg+xml" })));
        let n = 0;
        for (let k = 0; k < a.length; k += 4) if ([0, 1, 2, 3].some((j) => Math.abs(a[k + j]! - b[k + j]!) > 8)) n++;
        return n;
      },
      [kept, raw, width, height] as const,
    );
    rows.push(`${figs[i]![0]}: ${differ}`);
  }
  console.log(`${info.project.name}: pixels that differ, of ${700 * 450}: ${rows.join(", ")}`);
  expect(rows).toEqual(figs.map(([id]) => `${id}: 0`));
});

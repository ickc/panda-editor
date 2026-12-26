// Filters in a sealed frame (DESIGN, "Filters in a sealed frame";
// ui/src/runner.ts, ui/frame/runner.js, runner-worker.js): programs built
// here byte by byte, good and hostile, run by the page's own runner on
// the server's own page, with the server's policies.

import * as fs from "node:fs";
import * as http from "node:http";
import { createRequire } from "node:module";
import type { AddressInfo } from "node:net";
import * as path from "node:path";

import { expect, type Page } from "@playwright/test";

import { test } from "./helpers";

const ui = path.resolve(import.meta.dirname, "../../ui");

// --- programs, assembled ---------------------------------------------

/** A number as signed LEB128 (a constant's), or unsigned (a length's). */
function leb(value: number, signed = false): number[] {
  const out: number[] = [];
  for (;;) {
    const b = value & 0x7f;
    value >>= 7;
    const done = signed ? (value === 0 && (b & 0x40) === 0) || (value === -1 && (b & 0x40) !== 0) : value === 0;
    out.push(done ? b : b | 0x80);
    if (done) return out;
  }
}
const list = (items: number[][]): number[] => [...leb(items.length), ...items.flat()];
const text = (s: string): number[] => [...leb(s.length), ...Buffer.from(s)];
const section = (id: number, body: number[]): number[] => [id, ...leb(body.length), ...body];

const c = (n: number): number[] => [0x41, ...leb(n, true)];
const store = (at: number, value: number[]): number[] => [...c(at), ...value, 0x36, 2, 0];
const load = (at: number): number[] => [...c(at), 0x28, 2, 0];
const loop = (...body: number[][]): number[] => [0x03, 0x40, ...body.flat(), 0x0c, 0, 0x0b];
/** `fd_read` (0) and `fd_write` (1), of the one piece at 0; the count to 8. */
const io = (call: 0 | 1, fd: number): number[] => [...c(fd), ...c(0), ...c(1), ...c(8), 0x10, call, 0x1a];
const say = (fd: number, at: number, length: number[]): number[] => [...store(0, c(at)), ...store(4, length), ...io(1, fd)];
const exit = (code: number): number[] => [...c(code), 0x10, 2];

/** A program: its body, a text at 16, and where its third import is from. */
function program(body: number[], data = "", from = "wasi_snapshot_preview1"): number[] {
  const wasi = "wasi_snapshot_preview1";
  return [
    ...[0, 0x61, 0x73, 0x6d, 1, 0, 0, 0],
    ...section(1, list([[0x60, 0, 0], [0x60, 4, 0x7f, 0x7f, 0x7f, 0x7f, 1, 0x7f], [0x60, 1, 0x7f, 0]])),
    ...section(2, list([[...text(wasi), ...text("fd_read"), 0, 1], [...text(wasi), ...text("fd_write"), 0, 1], [...text(from), ...text("proc_exit"), 0, 2]])),
    ...section(3, list([[0]])),
    ...section(5, list([[0, 2]])),
    ...section(7, list([[...text("memory"), 2, 0], [...text("_start"), 0, 3]])),
    ...section(10, list([[...leb(body.length + 2), 0, ...body, 0x0b]])),
    ...section(11, list([[0, ...c(16), 0x0b, ...text(data)]])),
  ];
}

/** Its input to its output, after `data`. */
const prefixes = (data: string): number[] =>
  program(
    [
      ...say(1, 16, c(data.length)),
      ...loop(store(0, c(1024)), store(4, c(60000)), io(0, 0), [...load(8), 0x45, 0x04, 0x40, 0x0f, 0x0b], store(4, load(8)), io(1, 1)),
    ],
    data,
  );

const PROGRAMS = {
  a: prefixes("a"),
  b: prefixes("b"),
  loops: program(loop()),
  // (memory asked for until there is none, then a fault)
  hog: program(loop([...c(1000), 0x40, 0, ...c(-1), 0x46, 0x04, 0x40, 0x00, 0x0b])),
  flood: program(loop(say(1, 1024, c(60000)))),
  chatter: program([...say(2, 16, c(3)), ...exit(3)], "oh!"),
  asks: program(exit(0), "", "env"),
  script: [...Buffer.from("return {}")],
};
type Name = keyof typeof PROGRAMS;

// --- the page's runner -------------------------------------------------

/** ui/src/runner.ts, made one script that leaves `Runner` in the page. */
async function runnerScript(): Promise<string> {
  const { build } = createRequire(path.join(ui, "package.json"))("esbuild") as typeof import("../../ui/node_modules/esbuild");
  const frame = fs.readdirSync(path.join(ui, "dist/assets")).find((f) => /^runner-frame-.*\.html$/.test(f));
  const made = await build({
    stdin: { contents: `import { Runner } from "./src/runner"; globalThis.Runner = Runner;`, resolveDir: ui },
    bundle: true,
    write: false,
    format: "iife",
    plugins: [
      {
        name: "frame",
        setup(b) {
          b.onResolve({ filter: /^virtual:runner-frame$/ }, () => ({ path: "frame", namespace: "frame" }));
          b.onLoad({ filter: /.*/, namespace: "frame" }, () => ({ contents: `export default ${JSON.stringify(`assets/${frame}`)}` }));
        },
      },
    ],
  });
  return made.outputFiles[0]!.text;
}

let script = "";
test.beforeAll(async () => {
  script = await runnerScript();
});

async function open(page: Page): Promise<void> {
  await page.goto("/");
  await page.evaluate(script);
  await page.evaluate((programs) => {
    const g = globalThis as Record<string, any>;
    g["runner"] = new g["Runner"](1500);
    g["go"] = async (names: string[], input: string) => {
      const steps = names.map((n) => ({ key: n, bytes: async () => new Uint8Array(programs[n]!), args: ["html"], env: {} }));
      const r = await g["runner"].run(steps, new TextEncoder().encode(input));
      return r.ok ? { out: new TextDecoder().decode(r.out), said: r.said } : { why: r.why, at: r.at, code: r.code, said: r.said };
    };
  }, PROGRAMS as Record<string, number[]>);
}
const go = (page: Page, names: Name[], input = "note"): Promise<Record<string, unknown>> =>
  page.evaluate(([n, i]) => (globalThis as Record<string, any>)["go"](n, i), [names, input] as const);

test("filters run in their order, each on what the one before gave", async ({ page }) => {
  await open(page);
  expect(await go(page, ["a", "b"])).toEqual({ out: "banote", said: ["", ""] });
  expect(await go(page, ["b", "a"])).toEqual({ out: "abnote", said: ["", ""] });
  expect(await go(page, [])).toEqual({ out: "note", said: [] });
  // (more than one reading's worth, and asked for at once)
  const long = "é".repeat(300_000);
  const both = await Promise.all([go(page, ["a"], long), go(page, ["b"], "2")]);
  expect(both[0]!["out"] === `a${long}`).toBe(true);
  expect(both[1]!["out"]).toBe("b2");
  await expect(page.locator("iframe.pd-runner-frame")).toHaveCount(1);
});

test("a filter that ends badly says why, and the next run is not touched by it", async ({ page }) => {
  await open(page);
  expect(await go(page, ["a", "chatter"])).toEqual({ why: "failed", at: 1, code: 3, said: ["", "oh!"] });
  expect(await go(page, ["asks"])).toMatchObject({ why: "not a filter", at: 0 });
  expect(await go(page, ["a", "script"])).toMatchObject({ why: "not a filter", at: 1 });
  expect(await go(page, ["hog"])).toMatchObject({ why: "broke", at: 0 });
  expect(await go(page, ["flood"])).toMatchObject({ why: "too much", at: 0 });
  expect(await go(page, ["a"])).toMatchObject({ out: "anote" });
});

test("a filter that does not end is ended, and the page works meanwhile", async ({ page }) => {
  await open(page);
  const r = await page.evaluate(async () => {
    const g = globalThis as Record<string, any>;
    let longest = 0;
    let last = performance.now();
    const timer = setInterval(() => {
      const t = performance.now();
      longest = Math.max(longest, t - last);
      last = t;
    }, 10);
    const ended = await g["go"](["loops"], "");
    clearInterval(timer);
    return { ended, longest, after: await g["go"](["a", "b"], "x") };
  });
  expect(r.ended).toMatchObject({ why: "too long" });
  expect(r.longest).toBeLessThan(500);
  expect(r.after).toMatchObject({ out: "bax" });
});

test("nothing gets out of the frame, even for a script in its Worker", async ({ page }) => {
  const hits: string[] = [];
  const outside = http.createServer((q, r) => {
    hits.push(q.url ?? "");
    r.setHeader("Access-Control-Allow-Origin", "*");
    r.end("ok");
  });
  outside.on("upgrade", (q, socket) => {
    hits.push(q.url ?? "");
    socket.destroy();
  });
  await new Promise<void>((done) => outside.listen(0, "127.0.0.1", done));
  const there = `http://127.0.0.1:${(outside.address() as AddressInfo).port}`;
  try {
    // (it does answer, and count)
    await fetch(`${there}/count`);
    expect(hits.splice(0)).toEqual(["/count"]);
    await open(page);
    await go(page, ["a"]);
    const frame = page.frames().find((f) => f.url().includes("runner-frame-"))!;
    const here = new URL("/healthz", page.url()).href;
    // (a Worker as the frame makes its own: the same policy)
    const tried = await frame.evaluate(
      ([here, there]) =>
        new Promise<Record<string, string>>((done) => {
          const source = `(async () => {
            const r = {};
            const t = async (k, f) => { try { await f(); r[k] = "reached"; } catch { r[k] = "blocked"; } };
            await t("here", () => fetch(${JSON.stringify(here)}));
            await t("there", () => fetch(${JSON.stringify(there)} + "/fetch"));
            await t("script", () => importScripts(${JSON.stringify(there)} + "/script"));
            await t("socket", () => new Promise((y, n) => { const s = new WebSocket(${JSON.stringify(there!.replace("http", "ws"))} + "/socket"); s.onopen = y; s.onerror = n; }));
            await t("storage", () => new Promise((y, n) => { const q = indexedDB.open("x"); q.onsuccess = y; q.onerror = n; }));
            r.origin = self.origin;
            postMessage(r);
          })()`;
          const w = new Worker(URL.createObjectURL(new Blob([source], { type: "text/javascript" })));
          w.onmessage = (e) => done(e.data);
          w.onerror = () => done({ worker: "not started" });
        }),
      [here, there],
    );
    expect(tried).toEqual({ here: "blocked", there: "blocked", script: "blocked", socket: "blocked", storage: "blocked", origin: "null" });
    expect(hits).toEqual([]);
    expect(await page.locator("iframe.pd-runner-frame").evaluate((f) => (f as HTMLIFrameElement).contentDocument)).toBeNull();
  } finally {
    outside.close();
  }
});

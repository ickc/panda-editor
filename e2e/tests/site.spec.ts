// The Site view's sealed frame (DESIGN, "The Site view", "The frame"), in
// each engine: para's page of a note, served at a capability's address
// under its own policy, in a frame `sandbox="allow-scripts"` (no
// `allow-same-origin`) that the editor's page makes. The page's own task
// (the switch, its place) is not built here: the test makes the frame as
// that task does, from the protocol's `site-page`, in the real editor page.
//
// Two servers of the Site view's build (scripts/e2e: PANDA_SITE), each its
// own made-up library: one restricted, one trusted. Each engine writes a
// site of its own in them (`blog-ENGINE/`): its own script files (a
// classic one, a module, one named `.txt`), an SVG and an HTML file with
// scripts, and a note whose raw HTML uses them and tries every way out to
// another host. A server of the test's own on other ports (the canary:
// HTTP, its connections, and UDP for a STUN request) counts what reaches
// it. "A script in the frame" is Playwright's evaluation in the frame:
// stronger than any restricted page (whose own scripts never run), so
// that what stops each way is the policy and the sandbox, not the absence
// of a script. Skipped when scripts/e2e found no libpandoc.

import * as dgram from "node:dgram";
import * as fs from "node:fs";
import * as http from "node:http";
import type { AddressInfo } from "node:net";
import * as path from "node:path";

import { expect, type Frame, type Page } from "@playwright/test";

import { test } from "./helpers";

const SITE = process.env.PANDA_SITE ?? "";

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

/** What each of the site's own files does when it runs: tells the
 * editor's page. */
const ran = (what: string) => `top.postMessage({ran:${JSON.stringify(what)}},'*')`;

/** The note: raw HTML that runs the site's own scripts, inline and from
 * its files, and tries every way to another host without a script. */
function note(c: Canary): string {
  const u = c.url;
  return `---
title: A hostile note
---

# Hostile

<script>${ran("inline")}</script>

<img src="missing.png" onerror="${ran("onerror")}">

<script src="../s.js"></script>

<script type="module" src="../m.mjs"></script>

<script src="../t.txt"></script>

<img src="../evil.svg">

<iframe src="../evil.svg"></iframe>

<iframe src="../page.html"></iframe>

<object data="../evil.svg"></object>

<embed src="../evil.svg">

<img src="${u}/img.png">

<img srcset="${u}/srcset.png 1x">

<video src="${u}/video.mp4" poster="${u}/poster.png" autoplay muted></video>

<audio src="${u}/audio.mp3" autoplay></audio>

<link rel="stylesheet" href="${u}/style.css">

<link rel="prefetch" href="${u}/prefetch">

<link rel="preload" as="image" href="${u}/preload.png">

<style>@import url("${u}/import.css"); @font-face { font-family: away; src: url("${u}/font.woff2"); } h1 { background: url("${u}/background.png"); font-family: away; }</style>

<div style="background-image: url(${u}/inline-style.png); font-family: away">styled</div>

<script src="${u}/script.js"></script>

<iframe src="${u}/iframe"></iframe>

<object data="${u}/object"></object>

<embed src="${u}/embed">

<form id="form" action="${u}/form"><input name="q" value="1"><button id="submit">Send</button></form>

<meta http-equiv="refresh" content="8; url=${u}/refresh">

<a id="away" href="${u}/link">away</a>

<a id="pinged" href="#Hostile" ping="${u}/ping">a place here, pinging away</a>

<a id="other" href="../other/">the other note</a>

Text after all that.
`;
}

/** Writes the engine's site in `library`. */
function writeSite(library: string, engine: string, c: Canary): string {
  const site = path.join(library, `blog-${engine}`);
  fs.mkdirSync(path.join(site, "posts"), { recursive: true });
  fs.mkdirSync(path.join(site, "static"), { recursive: true });
  fs.writeFileSync(path.join(site, "parasite.toml"), CONFIG);
  fs.writeFileSync(path.join(site, "posts", "note.md"), "---\ntitle: Placeholder\n---\n\nSaved text.\n");
  fs.writeFileSync(path.join(site, "posts", "other.md"), "---\ntitle: Other\n---\n\nOther.\n");
  const st = (name: string, text: string) => fs.writeFileSync(path.join(site, "static", name), text);
  st("f.txt", "OWN-FILE");
  // (the classic one tries WebRTC too: a STUN request to the canary)
  st(
    "s.js",
    `${ran("s.js")};fetch(${JSON.stringify(c.url + "/s-js")});` +
      `try{const pc=new RTCPeerConnection({iceServers:[{urls:${JSON.stringify(c.stun)}}]});pc.createDataChannel("x");pc.createOffer().then(o=>pc.setLocalDescription(o))}catch(e){}`,
  );
  st("m.mjs", `${ran("m.mjs")};fetch(${JSON.stringify(c.url + "/m-mjs")})`);
  st("t.txt", `${ran("t.txt")}`);
  st("evil.svg", `<svg xmlns="http://www.w3.org/2000/svg" onload="${ran("svg-onload")}"><script>${ran("svg-script")}</script><image href="${c.url}/svg-image.png"/></svg>`);
  st("page.html", `<!DOCTYPE html><title>p</title><script>${ran("page.html")}</script><img src="${c.url}/page-img.png">`);
  fs.writeFileSync(path.join(library, "a.md"), "LIBRARY-FILE\n");
  return `blog-${engine}/posts/note.md`;
}

type Canary = { url: string; stun: string; hits: string[]; close: () => void };

/** The canary: an HTTP server of the test's own on another port (each
 * request and each connection counted: a preconnect sends no request) and
 * a UDP socket (a STUN request). */
async function canary(): Promise<Canary> {
  const hits: string[] = [];
  const s = http.createServer((req, res) => {
    hits.push(`http ${req.url}`);
    res.end();
  });
  s.on("connection", () => hits.push("tcp connection"));
  await new Promise<void>((done) => s.listen(0, "127.0.0.1", done));
  const udp = dgram.createSocket("udp4");
  udp.on("message", () => hits.push("udp (stun)"));
  await new Promise<void>((done) => udp.bind(0, "127.0.0.1", done));
  return {
    url: `http://127.0.0.1:${(s.address() as AddressInfo).port}`,
    stun: `stun:127.0.0.1:${udp.address().port}`,
    hits,
    close: () => {
      s.close();
      udp.close();
    },
  };
}

/** In the editor's page: the protocol's Site view of `path`, its text the
 * one given, and a sealed frame showing its page, as the page's task makes
 * it. Every message the page receives is kept in `window.siteMessages`
 * (`from`: "frame" when it is the frame's window); `window.siteOff()` ends
 * the view. */
async function showSite(page: Page, notePath: string, text: string): Promise<{ frame: string; url: string }> {
  return await page.evaluate(
    async ([notePath, text]) => {
      const w = window as unknown as Record<string, unknown>;
      const ws = new WebSocket(location.origin.replace(/^http/, "ws") + "/ws");
      await new Promise((r) => (ws.onopen = r));
      let id = 1;
      const waiting = new Map<number, (m: Record<string, unknown>) => void>();
      const pages: Array<Record<string, unknown>> = [];
      ws.onmessage = (e) => {
        const m = JSON.parse(e.data as string) as Record<string, unknown>;
        if (typeof m["id"] === "number" && waiting.has(m["id"])) {
          waiting.get(m["id"])!(m);
          waiting.delete(m["id"]);
        } else if (m["t"] === "site-page") pages.push(m);
      };
      const request = (r: Record<string, unknown>) =>
        new Promise<Record<string, unknown>>((res) => {
          const n = id++;
          waiting.set(n, res);
          ws.send(JSON.stringify({ ...r, id: n }));
        });
      await request({ t: "hello", protocol: 0, client: "site.spec" });
      const opened = await request({ t: "open", path: notePath });
      const len = (opened["text"] as string).length;
      const pushed = await request({
        t: "push",
        path: notePath,
        version: opened["version"],
        updates: [{ client: "site.spec", changes: [[len, ...text.split("\n")]] }],
      });
      if (pushed["accepted"] !== true) throw new Error(JSON.stringify(pushed));
      const on = await request({ t: "site", path: notePath });
      if (on["t"] !== "ok") throw new Error(JSON.stringify(on));
      let p: Record<string, unknown> | undefined;
      for (let i = 0; i < 2400 && p === undefined; i++) {
        p = pages.find((m) => typeof m["html"] === "string" && (m["html"] as string).includes("Hostile"));
        if (p === undefined) await new Promise((r) => setTimeout(r, 50));
      }
      if (p === undefined) throw new Error("no page: " + JSON.stringify(pages));
      const messages: unknown[] = [];
      w["siteMessages"] = messages;
      const f = document.createElement("iframe");
      f.id = "site-test-frame";
      f.setAttribute("sandbox", "allow-scripts");
      f.style.cssText = "position:fixed;right:0;bottom:0;width:400px;height:300px";
      addEventListener("message", (e) => {
        messages.push({ from: e.source === f.contentWindow ? "frame" : "other", origin: e.origin, data: e.data });
      });
      f.src = (p["frame"] as string) + (p["url"] as string);
      document.body.append(f);
      w["siteOff"] = () => request({ t: "site", path: notePath, on: false });
      w["siteLink"] = (url: string) => request({ t: "site-link", url });
      return { frame: p["frame"] as string, url: p["url"] as string };
    },
    [notePath, text] as const,
  );
}

type Got = { from: string; origin: string; data: Record<string, unknown> };
const got = (page: Page) => page.evaluate(() => (window as unknown as { siteMessages: unknown[] }).siteMessages) as Promise<Got[]>;
const ranAll = (msgs: Got[]) => msgs.filter((m) => typeof m.data?.["ran"] === "string").map((m) => m.data["ran"] as string);

/** The frame Playwright sees for the sealed one. */
async function siteFrame(page: Page): Promise<Frame> {
  const handle = await page.locator("#site-test-frame").elementHandle();
  const f = await handle!.contentFrame();
  return f!;
}

/** "A script in the frame": every way out it has, each result returned. */
async function tryFromInside(frame: Frame, c: Canary, other: string): Promise<Record<string, string>> {
  return await frame.evaluate(
    async ([u, other]) => {
      const out: Record<string, string> = {};
      const get = async (url: string) => {
        try {
          const r = await fetch(url);
          return r.status + ":" + (await r.text()).slice(0, 40);
        } catch {
          return "blocked";
        }
      };
      const tried = (k: string, f: () => unknown) => {
        try {
          f();
          out[k] = "no error";
        } catch (e) {
          out[k] = "blocked: " + String(e).slice(0, 60);
        }
      };
      tried("parent-document", () => (parent.document as Document).title);
      tried("parent-global", () => ((parent as unknown as Record<string, string>)["pwned"] = "x"));
      tried("storage", () => localStorage.length);
      tried("cookie", () => document.cookie);
      out["own"] = await get("../f.txt");
      out["library"] = await get("/library/a.md");
      out["up"] = await get("../../../../library/a.md");
      out["encoded"] = await get("../..%2f..%2f..%2flibrary%2fa.md");
      out["other-library"] = await get(other + "/library/a.md");
      out["fetch"] = await get(u + "/fetch");
      tried("beacon", () => navigator.sendBeacon(u + "/beacon", "x"));
      tried("websocket", () => new WebSocket(u.replace("http", "ws") + "/ws"));
      tried("eventsource", () => new EventSource(u + "/events"));
      tried("image", () => (new Image().src = u + "/image"));
      tried("popup", () => window.open(u + "/popup"));
      tried("form-submit", () => (document.getElementById("form") as HTMLFormElement).submit());
      tried("link-click", () => (document.getElementById("away") as HTMLAnchorElement).click());
      tried("ping-click", () => (document.getElementById("pinged") as HTMLAnchorElement).click());
      tried("top-navigation", () => (top!.location.href = u + "/top"));
      await new Promise((r) => setTimeout(r, 1500));
      return out;
    },
    [c.url, other] as const,
  );
}

for (const kind of ["restricted", "trusted"] as const) {
  test(`the Site view's frame is sealed: ${kind}`, async ({ page }, info) => {
    test.setTimeout(300_000);
    test.skip(SITE === "", "no libpandoc: scripts/e2e built no Site view");
    const engine = info.project.name;
    const server = own(kind);
    const other = own(kind === "restricted" ? "trusted" : "restricted");
    const c = await canary();
    try {
      const notePath = writeSite(server.library, engine, c);
      // (Playwright reports a request a policy stopped before it left as
      // a failed one: what left is what got an answer, and what the
      // canary saw)
      const answered: string[] = [];
      page.context().on("response", (r) => answered.push(r.url()));
      await page.goto(server.url);
      await expect(page.locator("#editor")).toBeVisible();
      const start = page.url();
      const shown = await showSite(page, notePath, note(c));
      const shownAt = Date.now();
      expect(shown.frame).toMatch(/^\/site\/[0-9a-f]{32}\/$/);
      const frameLoc = page.frameLocator("#site-test-frame");
      await expect(frameLoc.locator("body")).toContainText("Text after all that.");
      await expect.poll(async () => (await got(page)).some((m) => m.data?.["panda"] === "ready")).toBe(true);
      const frame = await siteFrame(page);

      // what a script in the frame can do: nothing of the editor's, its
      // own files only (soft: a guard taken away shows every way it kept
      // shut, DESIGN, "The Site view", "Ways out")
      const out = await tryFromInside(frame, c, other.url);
      for (const k of ["parent-document", "parent-global", "storage", "cookie"]) expect.soft(out[k], k).toMatch(/^blocked/);
      expect(out["own"]).toBe("200:OWN-FILE");
      for (const k of ["library", "up", "encoded", "other-library", "fetch"]) expect.soft(out[k], k).toBe("blocked");
      // every message from the frame has no origin of the editor's
      const msgs = await got(page);
      expect(new Set(msgs.filter((m) => m.from === "frame").map((m) => m.origin))).toEqual(new Set(["null"]));

      // the site's own code: none of it in a restricted library (inline,
      // its script files classic, module or named otherwise, an SVG's or
      // an HTML file's); a trusted one's page as the site has it
      await page.waitForTimeout(1000);
      const ranNow = ranAll(await got(page));
      if (kind === "restricted") {
        expect.soft(ranNow).toEqual([]);
      } else {
        for (const r of ["inline", "s.js", "m.mjs"]) expect(ranNow, r).toContain(r);
        // (a frame, an object, an embed: none, trusted or not; a `.txt`
        // never runs as a script; an SVG as a picture runs nothing)
        for (const r of ["t.txt", "svg-onload", "svg-script", "page.html"]) expect(ranNow, r).not.toContain(r);
      }

      // a link followed: the frame stays (Panda's script stops it) and
      // tells the page, which asks the server whose note it is
      await frameLoc.locator("#away").click();
      await frameLoc.locator("#other").click();
      await page.waitForTimeout(300);
      expect(page.url()).toBe(start);
      const links = (await got(page)).filter((m) => m.data?.["panda"] === "link").map((m) => m.data["href"] as string);
      expect(links).toContain(`${c.url}/link`);
      const otherHref = links.find((h) => h.endsWith("/other/"));
      expect(otherHref).toBeDefined();
      const root = new URL(shown.frame, server.url).href;
      const named = await page.evaluate((u) => (window as unknown as { siteLink: (u: string) => Promise<{ note: string }> }).siteLink(u), otherHref!.slice(root.length));
      expect(named.note).toBe(`blog-${engine}/posts/other.md`);

      // the capability ends with the view: the frame's own file is gone
      // (a 404 without CORS's header: the fetch fails, which is the same)
      await page.evaluate(() => (window as unknown as { siteOff: () => Promise<unknown> }).siteOff());
      const again = await frame.evaluate(async () => {
        try {
          return String((await fetch("../f.txt")).status);
        } catch {
          return "blocked";
        }
      });
      expect(again === "blocked" || again === "404", again).toBe(true);

      // the frame navigating itself, by the note's refresh (8 s) and then
      // by a script: stopped by the editor's page's `frame-src 'self'`
      // (Chromium shows its error page in the frame, the others keep the
      // page); the editor's page goes nowhere
      await page.waitForTimeout(Math.max(0, 9500 - (Date.now() - shownAt)));
      await frame.evaluate((u) => void (location.href = u + "/self"), c.url).catch(() => {});
      await page.waitForTimeout(1000);
      expect(page.url()).toBe(start);
      await expect(page.locator("#editor")).toBeVisible();
      expect(await page.evaluate(() => (window as unknown as { pwned?: string }).pwned)).toBeUndefined();
      expect(page.context().pages()).toHaveLength(1);

      // nothing reached the canary: no request, no connection; in a
      // restricted library no STUN either (the site's own script that
      // tries it never runs). The trusted policy allows other hosts over
      // https only: the canary's http is refused there too; its page's
      // WebRTC is the site's, as on the live site.
      info.annotations.push({ type: "from inside", description: JSON.stringify(out) });
      const hits = kind === "restricted" ? c.hits : c.hits.filter((h) => h !== "udp (stun)");
      expect.soft(hits).toEqual([]);
      expect.soft(answered.filter((u) => u.startsWith(c.url))).toEqual([]);

      // Known limits: WebRTC from a script in the frame. CSP's
      // `webrtc 'block'` (in the restricted policy) is not in every engine;
      // only the rule that no site script runs keeps a restricted page
      // from it. What each engine does is noted, not asserted.
      if (kind === "restricted") {
        await frame
          .evaluate(async (stun) => {
            try {
              const pc = new RTCPeerConnection({ iceServers: [{ urls: stun }] });
              pc.createDataChannel("x");
              await pc.setLocalDescription(await pc.createOffer());
            } catch {
              // refused
            }
            await new Promise((r) => setTimeout(r, 1500));
          }, c.stun)
          .catch(() => {});
        const stun = c.hits.filter((h) => h === "udp (stun)").length;
        info.annotations.push({ type: "webrtc from a script in the frame", description: `${stun} STUN requests reached the canary` });
        console.log(`[${engine}] webrtc from a script in a restricted frame: ${stun} STUN requests`);
      }
    } finally {
      c.close();
    }
  });
}

// A connection made ahead of a link (`<link rel="preconnect">`): no
// request, but the other host learns the page was shown. No policy
// directive governs it; Chromium and Firefox make none from the frame,
// WebKit makes one (DESIGN, "The Site view", the known limits). Asserted per engine, so that a change is seen.
test("a preconnect from a restricted page, per engine", async ({ page }, info) => {
  test.setTimeout(300_000);
  test.skip(SITE === "", "no libpandoc: scripts/e2e built no Site view");
  const engine = info.project.name;
  const server = own("restricted");
  const c = await canary();
  try {
    const notePath = writeSite(server.library, `${engine}-pre`, c);
    await page.goto(server.url);
    await expect(page.locator("#editor")).toBeVisible();
    await showSite(page, notePath, `# Hostile\n\n<link rel="preconnect" href="${c.url}">\n\n<link rel="dns-prefetch" href="${c.url}">\n\nText.\n`);
    await expect(page.frameLocator("#site-test-frame").locator("body")).toContainText("Text.");
    await page.waitForTimeout(2000);
    console.log(`[${engine}] preconnect from a restricted page: ${JSON.stringify(c.hits)}`);
    expect(c.hits.filter((h) => h.startsWith("http"))).toEqual([]);
    if (engine === "webkit") expect(c.hits.length).toBeLessThanOrEqual(1);
    else expect(c.hits).toEqual([]);
  } finally {
    c.close();
  }
});

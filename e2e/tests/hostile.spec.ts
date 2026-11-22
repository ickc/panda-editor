// The preview's assumption (DESIGN, decision 7 and "Security rules"): in a
// frame with scripts off, nothing a document holds can run, though this
// page inserts it, and nothing is fetched from another host. Each hostile
// construct below tries to run code (which would set `parent.pwned`, open
// a dialog or fetch the canary) or to load from the canary: a server of
// this test's own on another port, which counts what reaches it. The
// assertions are on the network (every request the browser makes, and the
// canary's count), not only on the page.

import * as http from "node:http";
import type { AddressInfo } from "node:net";

import { expect, type FrameLocator, type Page, test, type TestInfo } from "@playwright/test";

import { docName, preview, server, writeDoc } from "./helpers";

function hostile(c: string): string {
  const run = (tag: string) => `parent.pwned='${tag}';top.pwned='${tag}';fetch('${c}/ran-${tag}')`;
  return `# Hostile

<script>${run("script")}</script>

<img id="err" src="missing.png" onerror="${run("onerror")};alert('onerror')">

<img src="${c}/remote.png" onload="${run("onload")}">

<svg id="svg" onload="${run("svg-onload")}"><script>${run("svg-script")}</script><image href="${c}/svg-image.png"/><a id="svgjs" href="javascript:${run("svg-link")}"><text x="5" y="15">svg link</text></a><animate onbegin="${run("onbegin")}" attributeName="x" dur="1s"/></svg>

<a id="js" href="javascript:${run("js-link")};alert('js')">a javascript: link</a>

<meta http-equiv="refresh" content="0; url=${c}/refresh">

<base href="${c}/base/">

<img src="after-base.png">

<form id="form" action="${c}/form" method="get"><input name="q" value="1"><button id="submit" type="submit">Send</button></form>

<iframe src="${c}/iframe"></iframe>

<iframe srcdoc="<script>parent.parent.pwned='srcdoc'</script><img src='${c}/srcdoc.png'>"></iframe>

<object data="${c}/object"></object>

<embed src="${c}/embed">

<link rel="stylesheet" href="${c}/style.css">

<link rel="prefetch" href="${c}/prefetch">

<link rel="preload" as="image" href="${c}/preload.png">

<style>@import url("${c}/import.css"); h1 { background: url("${c}/background.png") }</style>

<div style="background-image: url(${c}/inline-style.png)">styled</div>

<video src="${c}/video.mp4" poster="${c}/poster.png" autoplay muted onerror="${run("video")}"></video>

<audio src="${c}/audio.mp3" autoplay onerror="${run("audio")}"></audio>

<img srcset="${c}/srcset.png 1x">

<picture><source srcset="${c}/picture.png"><img src="picture-fallback.png"></picture>

<details open ontoggle="${run("ontoggle")}"><summary>details</summary>inside</details>

<input autofocus onfocus="${run("onfocus")}">

<body onload="${run("body-onload")}">

<math><mtext>math</mtext></math>

Text after all that.
`;
}

/** What a test watches: the canary, the browser's answers and failed
 * requests, dialogs and messages. */
async function watch(page: Page) {
  const hits: string[] = [];
  const canary = http.createServer((req, res) => {
    hits.push(req.url ?? "");
    res.end();
  });
  await new Promise<void>((done) => canary.listen(0, "127.0.0.1", done));
  const url = `http://127.0.0.1:${(canary.address() as AddressInfo).port}`;
  // Playwright also reports requests that a policy stopped before they
  // left, as failed ones; what left is what got an answer, and what the
  // canary saw.
  const answered: string[] = [];
  page.context().on("response", (r) => answered.push(r.url()));
  const failed: string[] = [];
  page.context().on("requestfailed", (r) => failed.push(`${r.url()}: ${r.failure()?.errorText}`));
  const dialogs: string[] = [];
  page.on("dialog", (d) => {
    dialogs.push(d.message());
    void d.dismiss();
  });
  const messages: string[] = [];
  page.on("console", (m) => messages.push(m.text()));
  return {
    url,
    hits,
    dialogs,
    /** Answers from any host but the server. */
    elsewhere: () =>
      answered.filter((u) => {
        const url = new URL(u);
        return url.origin !== server.origin && url.protocol !== "data:" && url.protocol !== "about:";
      }),
    note(info: TestInfo) {
      info.annotations.push({ type: "stopped-requests", description: failed.join("\n") });
      info.annotations.push({
        type: "browser-messages",
        description: messages.filter((m) => /policy|sandbox|block|refused/i.test(m)).join("\n"),
      });
    },
    close: () => canary.close(),
  };
}

/** Checks that the hostile constructs are in the frame (else the test
 * would prove nothing), waits for whatever would happen, and clicks what
 * can be clicked. */
async function poke(page: Page, f: FrameLocator) {
  for (const sel of [
    "script",
    "img#err[onerror]",
    "svg#svg",
    "a#js",
    "meta[http-equiv=refresh]",
    "base",
    "form#form",
    "iframe[srcdoc]",
    "object",
    "embed",
    "link[rel=prefetch]",
    "style",
    "video",
    "details[ontoggle]",
    "input[onfocus]",
  ]) {
    await expect(f.locator(sel).first(), sel).toBeAttached();
  }
  await page.waitForTimeout(1500);
  await f.locator("a#js").click();
  await f.locator("a#svgjs").click();
  await f.locator("#submit").click();
  await f.locator("details summary").click();
  await f.locator("input[onfocus]").click();
  await page.waitForTimeout(1500);
}

/** `pwned` as the page and a frame see it, and the frame's address. */
async function outcome(page: Page, frameId: string) {
  return page.evaluate((id) => {
    const frame = document.getElementById(id) as HTMLIFrameElement;
    const w = frame.contentWindow as unknown as { pwned?: string } | null;
    return {
      pwned: {
        page: (window as unknown as { pwned?: string }).pwned ?? null,
        frame: w?.pwned ?? null,
      },
      // still the frame's own document: no refresh, form or link took it
      framePath: frame.contentDocument?.location.pathname ?? null,
    };
  }, frameId);
}

test("hostile documents run nothing and load nothing from elsewhere", async ({ page }, info) => {
  const w = await watch(page);
  const name = docName(info, "hostile");
  writeDoc(name, hostile(w.url));
  await page.goto("/#" + name);
  // (the editor draws only the lines in view: its text is not compared)
  await expect(page.locator(".cm-content")).toBeVisible();
  const f = preview(page);
  await expect(f.locator("p", { hasText: "Text after all that." })).toBeVisible();
  await poke(page, f);
  const { pwned, framePath } = await outcome(page, "preview");
  w.close();
  w.note(info);
  expect({ pwned, dialogs: w.dialogs, hits: w.hits, elsewhere: w.elsewhere(), framePath }).toEqual({
    pwned: { page: null, frame: null },
    dialogs: [],
    hits: [],
    elsewhere: [],
    framePath: "/preview.html",
  });
});

// The same documents in a frame with the sandbox alone: no content
// security policy (a page of the test's own, same origin), filled as the
// preview fills its frame. This is the assumption itself: scripts off in
// the frame means no code runs and no navigation happens, though the page
// inserts the nodes. Loads from the canary are expected here (stopping
// them is the policy's work); code running (`/ran-...`), the refresh, the
// form or a `javascript:` link are not.
test("the sandbox alone runs nothing a document holds", async ({ page }, info) => {
  const w = await watch(page);
  await page.route("**/sandbox-only.html", (r) =>
    r.fulfill({ contentType: "text/html", body: "<!doctype html><title>s</title><body></body>" }),
  );
  await page.goto("/");
  await page.evaluate(() => {
    const frame = document.createElement("iframe");
    frame.id = "bare";
    frame.setAttribute("sandbox", "allow-same-origin");
    frame.src = "/sandbox-only.html";
    document.body.append(frame);
  });
  await expect
    .poll(() =>
      page.evaluate(
        () => (document.getElementById("bare") as HTMLIFrameElement).contentDocument?.readyState === "complete" &&
          (document.getElementById("bare") as HTMLIFrameElement).contentDocument?.title === "s",
      ),
    )
    .toBe(true);
  // pandadown's HTML for the hostile document, as the preview gets it
  const name = docName(info, "bare");
  writeDoc(name, hostile(w.url));
  await page.evaluate(async (path) => {
    const ws = new WebSocket(`ws://${location.host}/ws`);
    const html = await new Promise<string>((done) => {
      ws.onopen = () => {
        ws.send(JSON.stringify({ t: "hello", id: 1, protocol: 0, client: "bare" }));
        ws.send(JSON.stringify({ t: "open", id: 2, path }));
      };
      ws.onmessage = (m) => {
        const msg = JSON.parse(m.data as string);
        if (msg.t === "rendered") done(msg.html);
      };
    });
    ws.close();
    const doc = (document.getElementById("bare") as HTMLIFrameElement).contentDocument!;
    const t = doc.createElement("template");
    t.innerHTML = html;
    doc.body.append(t.content);
  }, name);
  const f = page.frameLocator("#bare");
  await expect(f.locator("p", { hasText: "Text after all that." })).toBeVisible();
  await poke(page, f);
  const { pwned, framePath } = await outcome(page, "bare");
  w.close();
  w.note(info);
  info.annotations.push({ type: "canary-hits", description: w.hits.join("\n") });
  const ran = w.hits.filter((h) => /^\/(ran-|refresh|form)/.test(h));
  expect({ pwned, dialogs: w.dialogs, ran, framePath }).toEqual({
    pwned: { page: null, frame: null },
    dialogs: [],
    ran: [],
    framePath: "/sandbox-only.html",
  });
});

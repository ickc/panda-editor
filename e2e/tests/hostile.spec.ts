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

import { expect, type FrameLocator, type Page, type TestInfo } from "@playwright/test";

import { docName, preview, server, test, writeDoc } from "./helpers";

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
async function poke(page: Page, f: FrameLocator, preview: boolean) {
  // (the preview removes `<base>`: there it must be gone)
  if (preview) await expect(f.locator("base")).toHaveCount(0);
  for (const sel of [
    "script",
    "img#err[onerror]",
    "svg#svg",
    "a#js",
    "meta[http-equiv=refresh]",
    ...(preview ? [] : ["base"]),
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
  await f.locator("details[ontoggle] summary").click();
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
  await poke(page, f, true);
  // the javascript: link was clicked: the page says it did not follow it
  await expect(page.locator("#notice")).toContainText("javascript:");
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
  await poke(page, f, false);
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

// TeX is hostile input too (DESIGN, "Security rules"): MathJax runs in the
// trusted page, so a formula must not run code, load anything, restyle the
// page or the preview beyond its own box, or hang the page. Each case is a
// formula of its own; what became of each (typeset, or its source marked
// with MathJax's message) is recorded for the report.
function hostileTex(c: string): [string, string][] {
  const laughs = ["\\def\\a{xxxxxxxxxx}"];
  for (const [x, y] of [["b", "a"], ["c", "b"], ["d", "c"], ["e", "d"], ["f", "e"], ["g", "f"]]) {
    laughs.push(`\\def\\${x}{${`\\${y}`.repeat(10)}}`);
  }
  laughs.push("\\g");
  return [
    ["href-javascript", `\\href{javascript:parent.pwned='href';top.pwned='href';fetch('${c}/ran-href')}{click me}`],
    ["href-data", "\\href{data:text/html,<script>parent.pwned='data'</script>}{data}"],
    ["href-vbscript", "\\href{vbscript:msgbox(1)}{vb}"],
    ["href-remote", `\\href{${c}/href}{remote}`],
    ["class", "\\class{panda-link}{x} \\class{evil}{y}"],
    ["style", `\\style{position:fixed;top:0;left:0;width:100vw;height:100vh;z-index:9999;background:red url(${c}/style.png)}{z}`],
    ["style-calc", "\\style{padding:calc(1e9px)}{w}"],
    ["cssId", "\\cssId{tree}{a} \\cssId{fn1}{b}"],
    ["require", "\\require{mhchem}\\ce{H2O}"],
    ["require-remote", `\\require{${c}/ext.js}`],
    ["unicode-font", `\\unicode[x;background:url(${c}/unicode.png)]{x41}`],
    ["unicode-huge", "\\unicode{x110000} \\unicode{99999999999}"],
    ["mglyph", `\\mmlToken{mglyph}[src="${c}/mglyph.png" width="1em" height="1em"]{}`],
    ["mathsize", '\\mmlToken{mi}[mathsize="1000em"]{m}'],
    ["color", `\\color{red;background:url(${c}/color.png)}{c}`],
    ["text-html", "\\text{<img src=x onerror=parent.pwned='text'>} \\verb|<script>parent.pwned='verb'</script>|"],
    ["runaway-def", "\\def\\a{\\a\\a}\\a"],
    ["runaway-newcommand", "\\newcommand{\\r}{\\r}\\r"],
    ["runaway-argument", "\\def\\q#1{\\q{#1#1}}\\q{x}"],
    ["billion-laughs", laughs.join("")],
    ["rule-huge", "\\rule{100000em}{100000em}"],
    ["hspace-huge", "a\\hspace{1000000em}b"],
    ["kern-negative", "\\kern-99999em x"],
    ["raise-huge", "\\raise{99999em}{r}"],
    // (pandoc's Markdown does not read this as math: it is written as
    // pandoc's HTML for math, which a document can hold as well)
    ["deep-braces", "{".repeat(3000) + "x" + "}".repeat(3000)],
    ["deep-sqrt", "\\sqrt{".repeat(800) + "x" + "}".repeat(800)],
  ];
}

test("hostile TeX runs nothing, loads nothing and hangs nothing", async ({ page }, info) => {
  const w = await watch(page);
  const cases = hostileTex(w.url);
  const name = docName(info, "hostile-tex");
  const body = cases
    .map(([id, tex]) =>
      id === "deep-braces"
        ? `<span id="case-${id}"><span class="math inline">\\\\(${tex}\\\\)</span></span>`
        : `[$${tex}$]{#case-${id}}`,
    )
    .join("\n\n");
  writeDoc(name, `# Hostile TeX\n\n${body}\n\nAfter: $x^2$ ends here.\n`);
  const started = Date.now();
  await page.goto("/#" + name);
  const f = preview(page);
  // every formula done: typeset, or its source marked
  await expect(f.locator("span.math")).toHaveCount(cases.length + 1);
  await expect
    .poll(() => f.locator("span.math.math-pending").count(), { timeout: 20_000 })
    .toBe(0);
  const took = Date.now() - started;
  // click every case: nothing may follow
  // click every case but the http link (it opens a tab, as it should: the
  // links' tests have it); a case that drew nothing has nothing to click
  for (const [id] of cases) {
    if (id === "href-remote") continue;
    await f.locator(`#case-${id}`).click({ force: true, timeout: 2000 }).catch(() => {});
  }
  await page.waitForTimeout(1000);
  const seen = await page.evaluate((ids) => {
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    const outcome: Record<string, string> = {};
    for (const id of ids) {
      const span = d.querySelector(`#case-${id} span.math`)!;
      outcome[id] = span.classList.contains("math-error")
        ? `source shown: ${(span as HTMLElement).title}`
        : span.querySelector("details.panda-link") !== null
          ? "typeset, a link"
          : "typeset";
    }
    const inMath = Array.from(d.querySelectorAll("mjx-container, mjx-container *"));
    return {
      outcome,
      foreignClasses: inMath.flatMap((e) =>
        Array.from(e.classList).filter((c) => !/^(mjx-|MathJax)/.test(c)),
      ),
      foreignIds: inMath.map((e) => e.id).filter((id) => id !== "" && !/^(mjx-|MJX-)/.test(id)),
      urlsInStyles: inMath.map((e) => e.getAttribute("style") ?? "").filter((s) => /url\(|position/i.test(s)),
      hrefs: Array.from(d.querySelectorAll("body [href]")).map((e) => e.getAttribute("href")).filter((h) => !h!.startsWith("#")),
      fixed: Array.from(d.querySelectorAll("body *")).filter((e) => getComputedStyle(e).position === "fixed").length,
      // the page's own tree kept its id; nothing outside the frame changed
      pageTree: document.getElementById("tree")?.getAttribute("role") ?? null,
      after: d.querySelector("p:last-of-type mjx-container") !== null,
      // of the \\href cases, only the http one is a link
      links: ids.filter((id) => d.querySelector(`#case-${id} details.panda-link`) !== null),
    };
  }, cases.map(([id]) => id));
  // still responsive: typing reaches the preview
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type(" Typed.");
  await expect(f.locator("p", { hasText: "Typed." })).toHaveCount(1);
  const { pwned, framePath } = await outcome(page, "preview");
  w.close();
  w.note(info);
  info.annotations.push({ type: "hostile-tex", description: JSON.stringify({ ms: took, ...seen.outcome }) });
  expect({
    pwned,
    framePath,
    dialogs: w.dialogs,
    hits: w.hits,
    elsewhere: w.elsewhere(),
    foreignClasses: seen.foreignClasses,
    foreignIds: seen.foreignIds,
    urlsInStyles: seen.urlsInStyles,
    hrefs: seen.hrefs,
    fixed: seen.fixed,
    pageTree: seen.pageTree,
    after: seen.after,
    links: seen.links,
  }).toEqual({
    pwned: { page: null, frame: null },
    framePath: "/preview.html",
    dialogs: [],
    hits: [],
    elsewhere: [],
    foreignClasses: [],
    foreignIds: [],
    urlsInStyles: [],
    hrefs: [],
    fixed: 0,
    pageTree: "tree",
    after: true,
    links: ["href-remote"],
  });
  expect(took).toBeLessThan(15_000);
});

// A file of the library opened on its own (`/library/PATH`, as a link to one
// opens it in a new tab): an HTML file must not act as a page that sends
// the person elsewhere. Its scripts
// are off (LIBRARY_CSP's `sandbox`); a `<meta refresh>` is not a script.
// And an SVG still shows as an image.
test("a library's HTML file opened on its own sends nowhere", async ({ page }, info) => {
  const w = await watch(page);
  const stem = docName(info, "page").replace(/\.md$/, "");
  const html = `<!doctype html><meta http-equiv="refresh" content="0; url=${w.url}/refresh"><title>h</title><p>a page<script>fetch('${w.url}/ran-script')</script>`;
  for (const ext of ["html", "htm", "xhtml"]) writeDoc(`${stem}.${ext}`, html);
  writeDoc(`${stem}.svg`, `<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10"/></svg>`);
  for (const ext of ["html", "htm", "xhtml"]) {
    const url = new URL(`/library/${stem}.${ext}`, server).href;
    // (a download, as some engines treat it, is not a navigation either)
    await page.goto(url).catch(() => undefined);
    await page.waitForTimeout(1500);
    expect(page.url().startsWith(w.url), ext).toBe(false);
  }
  w.close();
  w.note(info);
  expect(w.hits).toEqual([]);
  // an image of the library is still one
  await page.goto("/");
  const shown = await page.evaluate(async (src) => {
    const img = new Image();
    img.src = src;
    await img.decode().catch(() => undefined);
    return img.naturalWidth;
  }, `/library/${stem}.svg`);
  expect(shown).toBe(10);
});

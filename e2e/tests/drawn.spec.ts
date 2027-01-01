// Drawn in place (drawing.ts, `drawnIn` in spans.ts; DESIGN's section of
// that name): away from the cursor a bullet, a task's box, a rule, a
// formula and an image are drawn as what they mean; the cursor at one
// shows its markup; a formula being typed is drawn beside its source at
// every key; the text is never changed, but by a click on a task's box,
// which is typing. (Playwright's own `test`: a new browser, which hides
// markup and so draws.)

import { expect, type Page } from "@playwright/test";

import { docName, expectOnDisk, expectState, hrefOf, pageTest as test, preview, readDoc, server, summary, writeDoc } from "./helpers";

/** The editor's lines as drawn. */
function drawn(page: Page): Promise<string[]> {
  return page.locator(".cm-content .cm-line").allTextContents();
}

async function open(page: Page, name: string, text: string): Promise<void> {
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(page.locator("body")).toHaveAttribute("data-markup", "hidden");
  await expectState(page, "saved");
}

const SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" width="240" height="160"><rect width="240" height="160" fill="#888"/></svg>';

test("a list's bullets and boxes, a rule and a quote's markers", async ({ page }, info) => {
  const name = docName(info, "drawn-list");
  const text = "- one\n- [ ] to do\n- [x] done\n\n---\n\n> quoted\n\n1. first\n";
  await open(page, name, text);
  const line = (n: number) => page.locator(".cm-content .cm-line").nth(n);
  await expect(line(0).locator(".pd-bullet")).toHaveText("•");
  await expect(line(0)).toHaveText("• one");
  // a task's box stands for its bullet too
  await expect(line(1).locator(".pd-bullet")).toHaveText("");
  await expect(line(1).locator(".pd-task")).toHaveAttribute("aria-checked", "false");
  await expect(line(2).locator(".pd-task")).toHaveAttribute("aria-checked", "true");
  await expect(line(4).locator(".pd-rule")).toHaveCount(1);
  await expect(line(4)).toHaveText("");
  // a quote's lines are told from the text around: a bar that can be seen
  // (the colour of what is not content, not a hairline's) and quieter text
  const look = await line(6).evaluate((l) => {
    const probe = document.createElement("span");
    probe.style.color = "var(--muted)";
    l.append(probe);
    const muted = getComputedStyle(probe).color;
    probe.remove();
    const plain = l.parentElement!.querySelector(".cm-line:not(.ps-block-quote)")!;
    return { bar: getComputedStyle(l).backgroundImage, muted, text: getComputedStyle(l).color, plain: getComputedStyle(plain).color };
  });
  expect(look.bar).toContain(look.muted);
  expect(look.text).not.toBe(look.plain);
  // the quote's `>` keeps its room, not drawn; a number is as typed
  await expect(line(6).locator(".pd-quote")).toHaveText(">");
  await expect(line(6).locator(".pd-quote")).toHaveCSS("color", "rgba(0, 0, 0, 0)");
  // (the character itself, whichever mark is the inner one)
  const seen = await line(6).evaluate((l) => {
    const walker = document.createTreeWalker(l, NodeFilter.SHOW_TEXT);
    walker.nextNode();
    return [walker.currentNode.textContent, getComputedStyle(walker.currentNode.parentElement!).color];
  });
  expect(seen).toEqual([">", "rgba(0, 0, 0, 0)"]);
  await expect(line(8)).toHaveText("1. first");

  // a drawing is as wide as its markup: showing it moves nothing
  const left = () => line(1).evaluate((l) => {
    const r = document.createRange();
    const walker = document.createTreeWalker(l, NodeFilter.SHOW_TEXT);
    let last: Node | null = null;
    while (walker.nextNode()) last = walker.currentNode;
    r.selectNodeContents(last!);
    return Math.round(r.getBoundingClientRect().right);
  });
  const drawnRight = await left();

  // a click on a box is typing: the file changes, the box stays a box
  await line(1).locator(".pd-task").click();
  await expect(line(1).locator(".pd-task")).toHaveAttribute("aria-checked", "true");
  await expectOnDisk(name, text.replace("- [ ] to do", "- [x] to do"));
  await line(1).locator(".pd-task").click();
  await expect(line(1).locator(".pd-task")).toHaveAttribute("aria-checked", "false");
  await expectOnDisk(name, text);

  // the cursor at one shows it as typed, and only it
  await page.locator(".cm-content").focus();
  await page.keyboard.press("Control+Home");
  await expect.poll(async () => (await drawn(page))[0]).toBe("- one");
  await expect(line(1).locator(".pd-task")).toHaveCount(1);
  await page.keyboard.press("ArrowDown");
  await expect.poll(async () => (await drawn(page))[1]).toBe("-  to do");
  expect(await left()).toBe(drawnRight);
  await page.keyboard.press("ArrowRight");
  await page.keyboard.press("ArrowRight");
  await expect.poll(async () => (await drawn(page))[1]).toBe(" [ ] to do");
  expect(await left()).toBe(drawnRight);
  await page.keyboard.press("End");
  await expect.poll(async () => (await drawn(page))[1]).toBe("  to do");
  // everything selected: everything as typed
  await page.keyboard.press("Control+a");
  await expect.poll(() => drawn(page)).toEqual(text.split("\n"));
  await expectState(page, "saved");
  expect(readDoc(name).toString()).toBe(text);
});

test("a formula is drawn, and drawn again at every key while it is typed", async ({ page }, info) => {
  const name = docName(info, "drawn-math");
  const text = [
    "Euler: $e^{i\\pi}+1=0$ here.",
    "",
    "$$",
    "\\int_0^1 x\\,dx",
    "$$",
    "",
    "$\\newcommand{\\R}{\\mathbb{R}}$ and $x \\in \\R$, but $\\nothing$.",
    "",
    "The end: $\\href{https://example.org/}{x}$.",
    "",
  ].join("\n");
  await open(page, name, text);
  const line = (n: number) => page.locator(".cm-content .cm-line").nth(n);
  // in a line of text: on the line; on lines of its own: in their place
  await expect(line(0).locator(".pd-math svg")).toHaveCount(1);
  await expect(page.locator(".cm-content > .pd-math-block svg")).toHaveCount(1);
  await expect(page.locator(".cm-content .cm-line")).toHaveCount(7);
  // a definition applies to the formulas after it; one that cannot be
  // typeset is its source, with why
  const third = page.locator(".cm-content .cm-line", { hasText: "but" });
  await expect(third.locator(".pd-math svg")).toHaveCount(2);
  await expect(third.locator(".pd-math-error")).toHaveText("$\\nothing$");
  await expect(third.locator(".pd-math-error")).toHaveAttribute("title", /Undefined control sequence/);
  // read aloud as its TeX; a link in a formula leads nowhere from the editor
  await expect(line(0).locator(".pd-math")).toHaveAttribute("aria-label", "e^{i\\pi}+1=0");
  const last = page.locator(".cm-content .cm-line", { hasText: "The end" });
  await expect(last.locator(".pd-math svg")).toHaveCount(1);
  await expect(page.locator(".cm-content a[href]")).toHaveCount(0);

  // the cursor in the formula: its source, and its drawing under it
  await page.locator(".cm-content").focus();
  await page.keyboard.press("Control+Home");
  for (let i = 0; i < 9; i++) await page.keyboard.press("ArrowRight");
  await expect.poll(async () => (await drawn(page))[0]).toBe("Euler: $e^{i\\pi}+1=0$ here.");
  const tip = page.locator(".cm-tooltip.pd-math-tip");
  await expect(tip.locator(".pd-drawing svg")).toHaveCount(1);
  const before = await tip.locator(".pd-drawing").innerHTML();
  // a key: drawn again
  await page.keyboard.type("2");
  await expect.poll(() => tip.locator(".pd-drawing").innerHTML()).not.toBe(before);
  await expect(tip.locator(".pd-why")).toHaveText("");
  // TeX that does not stand yet: the last drawing stays, dimmed, with why
  const standing = await tip.locator(".pd-drawing").innerHTML();
  await page.keyboard.type("\\frac{");
  await expect(tip.locator(".pd-drawing.pd-stale")).toHaveCount(1);
  await expect(tip.locator(".pd-why")).not.toHaveText("");
  expect(await tip.locator(".pd-drawing").innerHTML()).toBe(standing);
  await page.keyboard.type("1}{2}");
  await expect(tip.locator(".pd-drawing.pd-stale")).toHaveCount(0);
  await expect(tip.locator(".pd-why")).toHaveText("");
  // away: no tooltip, the formula in its place
  await page.keyboard.press("End");
  await expect(tip).toHaveCount(0);
  await expect(line(0).locator(".pd-math svg")).toHaveCount(1);

  // a click on the formula on its own lines: its source, its drawing under
  await page.locator(".cm-content > .pd-math-block").click();
  await expect(page.locator(".cm-content .cm-line")).toHaveCount(10);
  const live = page.locator(".cm-content > .pd-math-live");
  await expect(live.locator(".pd-drawing svg")).toHaveCount(1);
  const whole = await live.locator(".pd-drawing").innerHTML();
  await page.keyboard.press("Control+Home");
  for (let i = 0; i < 3; i++) await page.keyboard.press("ArrowDown");
  await page.keyboard.press("End");
  await page.keyboard.type("+y");
  await expect.poll(() => live.locator(".pd-drawing").innerHTML()).not.toBe(whole);
  await page.keyboard.press("Control+End");
  await expect(page.locator(".cm-content > .pd-math-live")).toHaveCount(0);
  await expect(page.locator(".cm-content > .pd-math-block svg")).toHaveCount(1);

  await expectOnDisk(
    name,
    text.replace("$e^{i\\pi}+1=0$", "$e2\\frac{1}{2}^{i\\pi}+1=0$").replace("x\\,dx", "x\\,dx+y"),
  );
});

test("an image alone on its line is drawn, at one height", async ({ page }, info) => {
  const name = docName(info, "drawn-image");
  const box = name.replace(/[^/]*$/, `${info.project.name}-drawn-box.svg`);
  writeDoc(box, SVG);
  const file = box.slice(box.lastIndexOf("/") + 1);
  const text = [
    `![A grey box](${file})`,
    "",
    "![far away](https://example.org/x.png)",
    "",
    "![gone](no-such-file.png)",
    "",
    `In a line ![small](${file}) of text.`,
    "",
  ].join("\n");
  // (answers, not requests: the preview's policy refuses its own copy of
  // the far image, which Chromium still reports as a request)
  const elsewhere: string[] = [];
  page.on("response", (r) => {
    if (new URL(r.url()).origin !== server.origin) elsewhere.push(r.url());
  });
  await open(page, name, text);
  const images = page.locator(".cm-content > .pd-image");
  await expect(images).toHaveCount(3);
  // the library's own file: loaded, whole, with its description
  await expect
    .poll(() => images.nth(0).locator("img").evaluate((i: HTMLImageElement) => i.complete && i.naturalWidth))
    .toBe(240);
  await expect(images.nth(0).locator(".pd-caption")).toHaveText("A grey box");
  // one from elsewhere is not fetched; one that is not there says so
  await expect(images.nth(1).locator(".pd-missing")).toContainText("example.org");
  await expect(images.nth(2).locator(".pd-missing")).toContainText("no-such-file.png");
  // one height for all, known before any loads
  const heights = await images.evaluateAll((all) => all.map((e) => Math.round(e.getBoundingClientRect().height)));
  expect(heights).toEqual([192, 192, 192]);
  // in a line of text: as typed
  await expect(page.locator(".cm-content .cm-line", { hasText: "In a line" })).toHaveText(
    `In a line ![small](${file}) of text.`,
  );
  // a click on a drawn image shows its markup
  await images.nth(0).click();
  await expect.poll(async () => (await drawn(page))[0]).toBe(`![A grey box](${file})`);
  await expect(images).toHaveCount(2);
  expect(elsewhere).toEqual([]);
  expect(readDoc(name).toString()).toBe(text);
});

test("an image by reference is drawn by its definition, and follows it", async ({ page }, info) => {
  const name = docName(info, "drawn-reference");
  const dir = name.replace(/[^/]*$/, "");
  const [box, wide] = [`${info.project.name}-ref-box.svg`, `${info.project.name}-ref-wide.svg`];
  writeDoc(dir + box, SVG);
  writeDoc(dir + wide, SVG.replace('width="240"', 'width="300"'));
  const text = [
    "![A grey box][Fig  One]",
    "",
    "![fig one][]",
    "",
    "![Fig one]",
    "",
    "![no definition][nowhere]",
    "",
    "![far][away]",
    "",
    "text",
    "",
    `[fig one]: ${box}`,
    "[away]: https://example.org/x.png",
    "",
  ].join("\n");
  await open(page, name, text);
  const images = page.locator(".cm-content > .pd-image");
  await expect(images).toHaveCount(4);
  const widths = () => images.locator("img").evaluateAll((all) => all.map((i) => (i as HTMLImageElement).naturalWidth));
  await expect.poll(widths).toEqual([240, 240, 240]);
  await expect(images.nth(0).locator(".pd-caption")).toHaveText("A grey box");
  await expect(images.nth(3).locator(".pd-missing")).toContainText("example.org");
  // no definition: as typed
  await expect(page.locator(".cm-content .cm-line", { hasText: "nowhere" })).toHaveText("![no definition][nowhere]");

  // the definition changed, far from the images: they follow
  await page.locator(".cm-content .cm-line", { hasText: "[fig one]:" }).click();
  await page.keyboard.press("End");
  for (let k = 0; k < box.length; k++) await page.keyboard.press("Backspace");
  await page.keyboard.type(wide);
  await expect.poll(widths).toEqual([300, 300, 300]);
  await expectOnDisk(name, text.replace(`[fig one]: ${box}`, `[fig one]: ${wide}`));
});

/** A long document: every section a heading and prose with a formula in
 * it; every fourth a formula on lines of its own; every sixth an image. */
function longDoc(sections: number, image: string): string {
  const lines: string[] = [];
  for (let k = 1; k <= sections; k++) {
    lines.push(`## Section ${k}`, "");
    lines.push(
      `Prose of section ${k}, long enough to wrap in both panes, with $a_{${k}} = ${k}^2$ in it: the quick brown fox`,
      "jumps over the lazy dog; more words to fill the measure, so that the paragraph has some height.",
      "",
    );
    if (k % 4 === 0) lines.push("$$", `\\sum_{i=1}^{${k}} i^2 = \\frac{${k}(${k}+1)(2\\cdot${k}+1)}{6}`, "$$", "");
    if (k % 6 === 0) lines.push(`![a figure](${image})`, "");
  }
  return lines.join("\n");
}

/** Waits until neither pane has scrolled for a few frames. */
async function still(page: Page): Promise<void> {
  await page.evaluate(async () => {
    const s = document.querySelector(".cm-scroller") as HTMLElement;
    const w = (document.getElementById("preview") as HTMLIFrameElement).contentWindow!;
    let last = "";
    for (let same = 0; same < 6; ) {
      await new Promise((r) => requestAnimationFrame(r));
      const now = `${s.scrollTop} ${w.scrollY}`;
      same = now === last ? same + 1 : 0;
      last = now;
    }
  });
}

/** Where the editor's line whose text is `t` sits, from the top of its
 * visible area (null: not drawn). */
function editorLine(page: Page, t: string): Promise<number | null> {
  return page.evaluate((t) => {
    const s = document.querySelector(".cm-scroller")!.getBoundingClientRect();
    const l = Array.from(document.querySelectorAll(".cm-line")).find((x) => x.textContent === t);
    return l === undefined ? null : l.getBoundingClientRect().top - s.top;
  }, t);
}

function previewTop(page: Page, selector: string): Promise<number> {
  return preview(page)
    .locator(selector)
    .evaluate((e) => e.getBoundingClientRect().top);
}

test("the panes stay together with formulas and images drawn", async ({ page }, info) => {
  const name = docName(info, "drawn-follow");
  const box = `${info.project.name}-drawn-follow.svg`;
  writeDoc(name.replace(/[^/]*$/, box), SVG);
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  await open(page, name, longDoc(60, box));
  await expect(preview(page).locator("h2")).toHaveCount(60);
  await expect(preview(page).locator("span.math.math-pending")).toHaveCount(0);
  // drawn: the heading without its `##`, formulas and images in their place
  await expect(page.locator(".cm-line.ps-heading-2").first()).toHaveText("Section 1");
  await expect(page.locator(".cm-content .pd-math svg").first()).toBeVisible();

  // the preview leads: a heading at its top is at the editor's top
  await page.locator("#preview").hover();
  await page.mouse.wheel(0, 200);
  await still(page);
  for (const k of [9, 44, 23, 57, 2]) {
    await page.evaluate((sel) => {
      const f = document.getElementById("preview") as HTMLIFrameElement;
      f.contentWindow!.scrollBy(0, f.contentDocument!.querySelector(sel)!.getBoundingClientRect().top);
    }, `#section-${k}`);
    await still(page);
    await expect.poll(async () => Math.abs((await editorLine(page, `Section ${k}`)) ?? 100)).toBeLessThan(3);
  }

  // the editor leads: a heading brought to its top is at the preview's top
  await page.locator(".cm-content").hover();
  await page.mouse.wheel(0, 100);
  await still(page);
  for (const k of [12, 40, 27]) {
    await page.evaluate(async (want) => {
      const s = document.querySelector(".cm-scroller") as HTMLElement;
      const frames = () => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      for (let i = 0; i < 200; i++) {
        // the drawn headings: the wanted one, or which way it is
        const drawn = Array.from(document.querySelectorAll(".cm-line.ps-heading-2")).map((l) => ({
          k: Number((l.textContent ?? "").replace("Section ", "")),
          top: l.getBoundingClientRect().top - s.getBoundingClientRect().top,
        }));
        const found = drawn.find((d) => d.k === want);
        if (found !== undefined && Math.abs(found.top) < 1.5) return;
        const onScreen = drawn.filter((d) => d.top > -50 && d.top < s.clientHeight);
        const near = onScreen[0] ?? drawn[0]!;
        s.scrollTop += found !== undefined ? found.top : (near.k < want ? 0.7 : -0.7) * s.clientHeight;
        await frames();
      }
      throw new Error(`Section ${want} not reached`);
    }, k);
    await still(page);
    await expect.poll(async () => Math.abs(await previewTop(page, `#section-${k}`))).toBeLessThan(3);
  }

  // typing above the screen's formulas moves nothing (the first key
  // brings the gap kept above the cursor, the line being near the top:
  // margin.ts)
  const line = page.locator(".cm-line", { hasText: "Prose of section 27," });
  await line.click();
  await page.keyboard.type("t");
  await still(page);
  const before = await page.evaluate(() => (document.querySelector(".cm-scroller") as HTMLElement).scrollTop);
  await page.keyboard.type("yped ");
  await still(page);
  const after = await page.evaluate(() => (document.querySelector(".cm-scroller") as HTMLElement).scrollTop);
  expect(Math.abs(after - before)).toBeLessThan(2);
  expect(errors).toEqual([]);
});

test("a formula's drawing follows the keys in a long document", async ({ page }, info) => {
  const name = docName(info, "drawn-keys");
  const box = `${info.project.name}-drawn-keys.svg`;
  writeDoc(name.replace(/[^/]*$/, box), SVG);
  // 300 sections: 300 formulas in lines of text, 75 on lines of their own
  await open(page, name, longDoc(300, box) + "\n\nLast: $x$ here.\n");
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await expect(page.locator(".cm-line", { hasText: "Last:" }).locator(".pd-math svg")).toHaveCount(1);
  // into the formula, after its `x`
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Home");
  for (let i = 0; i < 8; i++) await page.keyboard.press("ArrowRight");
  const tip = page.locator(".cm-tooltip.pd-math-tip");
  await expect(tip.locator(".pd-drawing svg")).toHaveCount(1);
  // each key: from the key to the tooltip's new drawing
  await page.evaluate(() => {
    const w = window as unknown as { keys: { key: number; times: number[]; waiting: boolean } };
    w.keys = { key: 0, times: [], waiting: false };
    document.addEventListener(
      "keydown",
      (e) => {
        w.keys.key = e.timeStamp;
        w.keys.waiting = true;
      },
      true,
    );
    new MutationObserver(() => {
      if (!w.keys.waiting) return;
      w.keys.waiting = false;
      w.keys.times.push(performance.now() - w.keys.key);
    }).observe(document.querySelector(".cm-tooltip.pd-math-tip")!, { childList: true, subtree: true });
  });
  for (const c of "^2+y_1+z") {
    const was = await tip.locator(".pd-drawing").innerHTML();
    await page.keyboard.type(c);
    if (c !== "^" && c !== "_") await expect.poll(() => tip.locator(".pd-drawing").innerHTML()).not.toBe(was);
  }
  const times = await page.evaluate(() => (window as unknown as { keys: { times: number[] } }).keys.times);
  expect(times.length).toBeGreaterThan(5);
  // (a key to its formula drawn again, with 375 formulas above it)
  info.annotations.push({ type: "key-to-formula-ms", description: summary(times) });
  await expectOnDisk(name, longDoc(300, box) + "\n\nLast: $x^2+y_1+z$ here.\n");
});

test("a line that begins with markers or spaces wraps under its text", async ({ page }, info) => {
  await page.setViewportSize({ width: 1000, height: 700 });
  const name = docName(info, "drawn-hang");
  const long = "words enough to wrap twice in a column this narrow, and then some more words, and more again, to be sure of it";
  const text = [`- [ ] ${long}`, "", `- ${long}`, "", `> ${long}`, "", `    ${long}`, "", `12. ${long}`, "", long, ""].join("\n");
  await open(page, name, text);
  await expect(page.locator(".cm-content .pd-task")).toHaveCount(1);
  // where each row of the line's text begins, from the line's left edge
  const rows = (n: number) =>
    page
      .locator(".cm-content .cm-line")
      .nth(n)
      .evaluate((line) => {
        const walker = document.createTreeWalker(line, NodeFilter.SHOW_TEXT);
        let last: Node | null = null;
        while (walker.nextNode()) if ((walker.currentNode.textContent ?? "").length > 40) last = walker.currentNode;
        const r = document.createRange();
        r.selectNodeContents(last!);
        const text = (last!.textContent ?? "").replace(/^\s+/, "");
        r.setStart(last!, (last!.textContent ?? "").length - text.length);
        const left = line.getBoundingClientRect().left;
        const tops = new Map<number, number>();
        for (const rect of r.getClientRects()) {
          const top = Math.round(rect.top);
          tops.set(top, Math.min(tops.get(top) ?? Infinity, Math.round(rect.left - left)));
        }
        return [...tops.values()];
      });
  for (const n of [0, 2, 4, 6, 8]) {
    const lefts = await rows(n);
    expect(lefts.length, `line ${n} wraps`).toBeGreaterThan(1);
    for (const left of lefts) expect(Math.abs(left - lefts[0]!), `line ${n}: ${lefts}`).toBeLessThan(2);
  }
  // a paragraph's rows all begin at the margin, as before
  const plain = await rows(10);
  const first = await rows(0);
  expect(plain.length).toBeGreaterThan(1);
  expect(new Set(plain).size).toBe(1);
  expect(first[0]!).toBeGreaterThan(plain[0]!);
  expect(readDoc(name).toString()).toBe(text);
});

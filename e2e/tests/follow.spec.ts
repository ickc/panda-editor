// The editor and the preview kept together (follow.ts, blocks.ts; DESIGN,
// "The panes kept together"): scrolling one pane brings the other to the
// matching block, a tall block by the line's place in it; the cursor's
// block is marked; typing never moves the editor; the preview keeps its
// place through an edit above it; a click on a block puts the cursor at
// its first line (a link is followed instead); following can be switched
// off, remembered, storage or not; on a narrow screen, switching panes
// lands on the same place. Documents with footnotes, metadata and `\r\n`
// on disk. The time from a scroll to the other pane settling, and the size
// of `rendered` for a 110 KB document, are recorded, not asserted.

import { expect, type Page } from "@playwright/test";

import { docName, expectOnDisk, fromMenu, hrefOf, preview, summary, test, toEnd, writeDoc } from "./helpers";

/** A long document: sections with prose, tables, display formulas, code
 * and images of known height. Returns its text and each heading's line. */
function longDoc(sections: number, image: string): { text: string; headings: Map<string, number> } {
  const lines: string[] = [];
  const headings = new Map<string, number>();
  for (let k = 1; k <= sections; k++) {
    headings.set(`Section ${k}`, lines.length + 1);
    lines.push(`## Section ${k}`, "");
    lines.push(
      `Prose of section ${k}, long enough to wrap in both panes: the quick brown fox jumps over the lazy dog, and again,`,
      `and on a second line of source; more words to fill the measure, so that the preview's paragraph has some height.`,
      "",
    );
    if (k % 3 === 0) lines.push("| Name | Value |", "|------|------:|", `| a${k} | ${k} |`, `| b${k} | ${k * 2} |`, "");
    if (k % 4 === 0) lines.push("$$", `\\sum_{i=1}^{${k}} i^2 = \\frac{${k}(${k}+1)(2\\cdot${k}+1)}{6}`, "$$", "");
    if (k % 5 === 0) {
      lines.push("```", ...Array.from({ length: 12 }, (_, i) => `code line ${i} of section ${k}`), "```", "");
    }
    if (k % 6 === 0) lines.push(`![a figure](${image}){width=240 height=160}`, "");
    if (k % 7 === 0) lines.push("<!-- a comment of the document's own -->", "");
  }
  return { text: lines.join("\n"), headings };
}

const SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" width="240" height="160"><rect width="240" height="160" fill="#8ab"/></svg>';

/** Where the editor's line whose text is exactly `t` sits, from the top
 * of its visible area (null: not drawn). */
function editorLine(page: Page, t: string): Promise<number | null> {
  return page.evaluate((t) => {
    const s = document.querySelector(".cm-scroller")!.getBoundingClientRect();
    const l = Array.from(document.querySelectorAll(".cm-line")).find((x) => x.textContent === t);
    return l === undefined ? null : l.getBoundingClientRect().top - s.top;
  }, t);
}

/** Where an element of the preview sits, from the top of its view. */
function previewTop(page: Page, selector: string): Promise<number> {
  return preview(page)
    .locator(selector)
    .evaluate((e) => e.getBoundingClientRect().top);
}

function previewScrollY(page: Page): Promise<number> {
  return page.evaluate(() => (document.getElementById("preview") as HTMLIFrameElement).contentWindow!.scrollY);
}

/** Scrolls the preview so that `selector` is at its top. */
async function previewTo(page: Page, selector: string): Promise<void> {
  await page.evaluate((sel) => {
    const f = document.getElementById("preview") as HTMLIFrameElement;
    f.contentWindow!.scrollBy(0, f.contentDocument!.querySelector(sel)!.getBoundingClientRect().top);
  }, selector);
}

/** Scrolls the editor until the heading `heading` is at its top, as a
 * person scrolling would (each step a scroll event). `headings`: each
 * heading's line, to find the way to one that is not drawn yet. */
async function editorTo(page: Page, heading: string, headings: Map<string, number>): Promise<void> {
  await page.evaluate(
    async ([target, lines]) => {
      const s = document.querySelector(".cm-scroller") as HTMLElement;
      const known = new Map(lines.map(([h, l]) => [`## ${h}`, l]));
      const want = known.get(target)!;
      for (let i = 0; i < 60; i++) {
        // the drawn heading nearest the top (CodeMirror also draws the
        // cursor's line, far away), and from it a guess at the target
        let step = (want - 1) * 25 - s.scrollTop;
        let nearest = Infinity;
        let there = false;
        for (const l of document.querySelectorAll(".cm-line")) {
          const line = known.get(l.textContent ?? "");
          const top = l.getBoundingClientRect().top - s.getBoundingClientRect().top;
          if (line !== undefined && Math.abs(top) < nearest) {
            nearest = Math.abs(top);
            step = top + (want - line) * 25;
            there = line === want;
          }
        }
        // (scroll positions are whole pixels in some engines)
        if (there && Math.abs(step) < 1.5) return;
        // (a wrapped line is more than 25 px: the guess can fall on the
        // place it is made from)
        s.scrollTop += Math.abs(step) < 1.5 ? 25 : step;
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      }
      throw new Error(`${target} not reached`);
    },
    [`## ${heading}`, [...headings]] as const,
  );
}

/** Waits until neither pane has scrolled for a few frames (a wheel's
 * scrolling is animated). */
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

async function settled(page: Page): Promise<void> {
  // the formulas typeset, then a few frames
  await expect(preview(page).locator("span.math.math-pending")).toHaveCount(0);
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 50)))));
}

async function open(page: Page, name: string, sections: number): Promise<Map<string, number>> {
  const { text, headings } = longDoc(sections, "box.svg");
  writeDoc(name, text);
  writeDoc(name.replace(/[^/]*$/, "box.svg"), SVG);
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("h2")).toHaveCount(sections);
  await settled(page);
  return headings;
}

/** The pointer on a pane, and a wheel's turn there (it then leads). */
async function wheel(page: Page, pane: "editor" | "preview", dy: number): Promise<void> {
  await page.locator(pane === "editor" ? ".cm-content" : "#preview").hover();
  await page.mouse.wheel(0, dy);
  await still(page);
}

const id = (heading: string) => "#" + heading.toLowerCase().replace(" ", "-");

test("scrolling one pane brings the other to the matching block", async ({ page }, info) => {
  const name = docName(info, "follow");
  const headings = await open(page, name, 60);

  // the editor leads: a heading at its top is at the preview's top
  await wheel(page, "editor", 300);
  for (const h of ["Section 12", "Section 31", "Section 47"]) {
    await editorTo(page, h, headings);
    await expect.poll(async () => Math.abs(await previewTop(page, id(h)))).toBeLessThan(3);
  }

  // inside a tall block: halfway down section 25's code, halfway down
  // the code's box
  await editorTo(page, "Section 25", headings);
  await page.evaluate(() => {
    const s = document.querySelector(".cm-scroller") as HTMLElement;
    const lines = Array.from(document.querySelectorAll(".cm-line"));
    const first = lines.find((l) => l.textContent === "code line 0 of section 25")!;
    const last = lines.find((l) => l.textContent === "code line 11 of section 25")!;
    // the fence lines are the block's too: 14 lines, from the fence
    const top = first.getBoundingClientRect().top;
    const step = (last.getBoundingClientRect().top - top) / 11;
    s.scrollTop += top - step - s.getBoundingClientRect().top + 7 * step;
  });
  // the preview's top, as a share of the code's box
  const share = () =>
    preview(page)
      .locator("pre", { hasText: "of section 25" })
      .evaluate((pre) => {
        const r = pre.getBoundingClientRect();
        return (-r.top / r.height) * 100;
      });
  await expect.poll(share).toBeGreaterThan(40);
  expect(await share()).toBeLessThan(60);

  // the preview leads (the pointer in it): a heading at its top is at the
  // editor's top
  await wheel(page, "preview", 200);
  for (const h of ["Section 8", "Section 40", "Section 22"]) {
    await previewTo(page, id(h));
    await still(page);
    expect(Math.abs(await previewTop(page, id(h)))).toBeLessThan(3);
    await expect.poll(async () => Math.abs((await editorLine(page, `## ${h}`)) ?? 100)).toBeLessThan(3);
  }

  // the time from a scroll to the other pane settling, both ways
  const editorToPreview: number[] = [];
  const previewToEditor: number[] = [];
  for (const h of ["Section 5", "Section 50", "Section 17", "Section 36", "Section 44"]) {
    await wheel(page, "editor", 50);
    await editorTo(page, h, headings);
    await settled(page);
    editorToPreview.push(
      await page.evaluate(async () => {
        const s = document.querySelector(".cm-scroller") as HTMLElement;
        const w = (document.getElementById("preview") as HTMLIFrameElement).contentWindow!;
        const before = w.scrollY;
        const t0 = performance.now();
        s.scrollTop += 400;
        let last = before;
        let still = 0;
        let moved = 0;
        while (still < 3) {
          await new Promise((r) => requestAnimationFrame(r));
          if (w.scrollY !== last) {
            last = w.scrollY;
            moved = performance.now();
            still = 0;
          } else still++;
        }
        return moved - t0;
      }),
    );
    await wheel(page, "preview", 50);
    await settled(page);
    previewToEditor.push(
      await page.evaluate(async () => {
        const s = document.querySelector(".cm-scroller") as HTMLElement;
        const w = (document.getElementById("preview") as HTMLIFrameElement).contentWindow!;
        const t0 = performance.now();
        w.scrollBy(0, 400);
        let last = s.scrollTop;
        let still = 0;
        let moved = 0;
        while (still < 3) {
          await new Promise((r) => requestAnimationFrame(r));
          if (s.scrollTop !== last) {
            last = s.scrollTop;
            moved = performance.now();
            still = 0;
          } else still++;
        }
        return moved - t0;
      }),
    );
  }
  info.annotations.push({ type: "editor-scroll-to-preview-settled-ms", description: summary(editorToPreview) });
  info.annotations.push({ type: "preview-scroll-to-editor-settled-ms", description: summary(previewToEditor) });
});

test("the cursor's block is marked, and typing does not move the editor", async ({ page }, info) => {
  const name = docName(info, "follow-typing");
  const headings = await open(page, name, 40);
  const f = preview(page);
  await wheel(page, "editor", 100);
  await editorTo(page, "Section 20", headings);
  await settled(page);
  // a click on the heading's line (at the editor's top): its heading marked
  await page.locator(".cm-line", { hasText: "## Section 20" }).click();
  await expect(f.locator("h2#section-20")).toHaveClass(/panda-here/);
  await expect(f.locator(".panda-here")).toHaveCount(1);
  // down two lines: the paragraph after it
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect(f.locator("h2#section-20")).not.toHaveClass(/panda-here/);
  await expect(f.locator("p.panda-here")).toContainText("Prose of section 20");

  // typing, new lines too, with the pointer resting on the preview (near
  // the editor's top: CodeMirror's own scrolling, which keeps the cursor
  // in view, has no reason to act)
  await page.keyboard.press("Home");
  await page.locator("#preview").hover();
  const scroller = page.locator(".cm-scroller");
  const before = await scroller.evaluate((s) => s.scrollTop);
  for (const chunk of [" typed", "Enter", "A new paragraph", "Enter", "Enter", "and another", " more"]) {
    if (chunk === "Enter") await page.keyboard.press("Enter");
    else await page.keyboard.type(chunk);
    await settled(page);
    expect(await scroller.evaluate((s) => s.scrollTop)).toBe(before);
  }
  await expect(f.locator("p", { hasText: "and another more" })).toHaveCount(1);
  await expect(f.locator("p.panda-here")).toContainText("and another more");
});

test("the cursor's line, out of the preview's view, is brought into it", async ({ page }, info) => {
  // tall figures, a line each: the editor shows many of them, the preview
  // two or three
  const lines = ["# Figures", ""];
  for (let k = 1; k <= 30; k++) lines.push(`![Figure ${k}](tall.svg){width=200 height=500}`, "");
  const name = docName(info, "follow-cursor");
  writeDoc(name, lines.join("\n"));
  writeDoc(name.replace(/[^/]*$/, "tall.svg"), SVG);
  await page.goto(hrefOf(name));
  const f = preview(page);
  await expect(f.locator("figure")).toHaveCount(30);
  await settled(page);
  const inView = (n: number) =>
    f.locator("figure").nth(n - 1).evaluate((fig) => {
      const r = fig.getBoundingClientRect();
      return r.top < fig.ownerDocument.defaultView!.innerHeight && r.bottom > 0;
    });
  expect(await inView(9)).toBe(false);
  // a click on figure 9's line, on screen in the editor
  await page.locator(".cm-line", { hasText: "![Figure 9]" }).click();
  await expect.poll(() => inView(9)).toBe(true);
  await expect(f.locator("figure").nth(8)).toHaveClass(/panda-here/);
  // and the keyboard: the end, then the start
  await page.keyboard.press("Control+End");
  await expect.poll(() => inView(30)).toBe(true);
  await page.keyboard.press("Control+Home");
  await expect.poll(() => previewScrollY(page)).toBe(0);
});

test("HTML that swallows the marks is shown, without following", async ({ page }, info) => {
  // an inline `<textarea>` takes the rest of the document as its text,
  // the marks with it: no map, nothing breaks
  const name = docName(info, "follow-swallowed");
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(e.message));
  writeDoc(name, "# Swallowed\n\nA <textarea> here\n\n## After\n\nMore.\n");
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("h1")).toHaveText("Swallowed");
  await expect(preview(page).locator("textarea")).toHaveCount(1);
  await page.locator(".cm-line", { hasText: "More." }).click();
  await page.keyboard.type(" Typed.");
  await expect(preview(page).locator("textarea")).toContainText("Typed.");
  expect(errors).toEqual([]);
});

test("the preview keeps its place through an edit above it", async ({ page }, info) => {
  const name = docName(info, "follow-above");
  const headings = await open(page, name, 40);
  await wheel(page, "editor", 100);
  await editorTo(page, "Section 30", headings);
  await settled(page);
  const top = async () => Math.abs(await previewTop(page, "#section-30"));
  expect(await top()).toBeLessThan(3);
  // another program adds a long passage at the start, and a table
  const { text } = longDoc(40, "box.svg");
  const added = Array.from({ length: 30 }, (_, i) => `Added paragraph ${i}, from elsewhere.`).join("\n\n");
  writeDoc(name, `${added}\n\n| x | y |\n|---|---|\n| 1 | 2 |\n\n${text}`);
  await expect(preview(page).locator("p", { hasText: "Added paragraph 29" })).toHaveCount(1);
  await settled(page);
  await expect.poll(top).toBeLessThan(3);
});

test("a click in the same frame as a change of the preview is a click; a selection the change moved is not", async ({ page }, info) => {
  const name = docName(info, "follow-click-change");
  const text = "# Clicks\n\nA first paragraph.\n\nA second one.\n\nThe end.\n";
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  const f = preview(page);
  await expect(f.locator("p")).toHaveCount(3);
  await settled(page);
  // no frame of the page's until both have happened: the click, and a
  // change of the file shown in the preview
  await page.evaluate(() => {
    const w = window as unknown as { letFrames: () => void };
    const real = window.requestAnimationFrame;
    const held: FrameRequestCallback[] = [];
    window.requestAnimationFrame = (c) => held.push(c);
    w.letFrames = () => {
      window.requestAnimationFrame = real;
      held.forEach((c) => real.call(window, c));
    };
  });
  await f.locator("p", { hasText: "A second one" }).click({ delay: 60 });
  writeDoc(name, `${text}\nAdded.\n`);
  await expect(f.locator("p", { hasText: "Added." })).toHaveCount(1);
  await expect(page.locator(".cm-content")).not.toBeFocused();
  await page.evaluate(() => (window as unknown as { letFrames: () => void }).letFrames());
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.keyboard.type("@");
  await expect(page.locator(".cm-line", { hasText: "@A second one." })).toHaveCount(1);
  await expectOnDisk(name, `${text}\nAdded.\n`.replace("A second", "@A second"));
  // the paragraph clicked (the selection is in it) taken out by a change,
  // the pointer still over the preview: the cursor stays where it is
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  writeDoc(name, `${text}\nAdded.\n`.replace("A second one.", "- now a list"));
  await expect(f.locator("li", { hasText: "now a list" })).toHaveCount(1);
  await page.waitForTimeout(500);
  await page.keyboard.type("@");
  await expect(page.locator(".cm-line", { hasText: "@" })).toHaveText(/^T@he end\.$/);
});

test("a click on a block puts the cursor at its first line; a link is followed", async ({ page }, info) => {
  const name = docName(info, "follow-click");
  const text = [
    "# Clicks",
    "",
    "A first paragraph,",
    "on two lines.",
    "",
    "- an item",
    "- another, with [a link](#far)",
    "",
    "> a quotation",
    "> of two lines",
    "",
    ...Array.from({ length: 40 }, (_, i) => `Filler ${i}.\n`),
    "## Far {#far}",
    "",
    "The end.",
    "",
  ].join("\n");
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  const f = preview(page);
  await expect(f.locator("h2#far")).toHaveCount(1);
  await settled(page);
  // a click (the button held a moment, as a hand does) on the second line
  // of the paragraph: the cursor at its first line
  await f.locator("p", { hasText: "on two lines" }).click({ delay: 60 });
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.keyboard.type("@");
  await expect(page.locator(".cm-line", { hasText: "@A first paragraph," })).toHaveCount(1);
  await f.locator("blockquote").click({ delay: 60 });
  await expect(page.locator(".cm-content")).toBeFocused();
  await page.keyboard.type("@");
  await expect(page.locator(".cm-line", { hasText: "@> a quotation" })).toHaveCount(1);
  // a link: followed (the preview goes to #far), the cursor stays
  await f.locator("summary", { hasText: "a link" }).click({ delay: 60 });
  await expect
    .poll(() =>
      f.locator("h2#far").evaluate((h) => {
        const w = h.ownerDocument.defaultView!;
        const top = h.getBoundingClientRect().top;
        return w.scrollY > 0 && top >= 0 && top < w.innerHeight - 20;
      }),
    )
    .toBe(true);
  await expect(page.locator(".cm-content")).not.toBeFocused();
  // a selection that is not collapsed (text being selected) is left alone
  await page.evaluate(() => {
    const fr = document.getElementById("preview") as HTMLIFrameElement;
    const p = Array.from(fr.contentDocument!.querySelectorAll("p")).find((x) => x.textContent === "The end.")!;
    fr.focus();
    fr.contentDocument!.getSelection()!.selectAllChildren(p);
  });
  await page.waitForTimeout(150);
  await expect(page.locator(".cm-content")).not.toBeFocused();
});

test("footnotes, metadata and CRLF on disk: the same lines", async ({ page }, info) => {
  const sections = Array.from({ length: 30 }, (_, k) => `## Part ${k}\n\nText of part ${k}.[^n${k}]\n`).join("\n");
  const notes = Array.from({ length: 30 }, (_, k) => `[^n${k}]: The note of part ${k}, which says a little more.`).join("\n\n");
  const doc = `---\ntitle: With metadata\nauthor: Someone\n---\n\n${sections}\n${notes}\n`;
  const name = docName(info, "follow-notes");
  // on disk with CRLF: the editor's lines (and the core's) are the same
  writeDoc(name, doc.replace(/\n/g, "\r\n"));
  await page.goto(hrefOf(name));
  const f = preview(page);
  await expect(f.locator("section.footnotes li")).toHaveCount(30);
  await settled(page);
  const lines = doc.split("\n");
  const headings = new Map(Array.from({ length: 30 }, (_, k) => [`Part ${k}`, lines.indexOf(`## Part ${k}`) + 1]));
  await wheel(page, "editor", 100);
  for (const k of [3, 17]) {
    await editorTo(page, `Part ${k}`, headings);
    await expect.poll(async () => Math.abs(await previewTop(page, `#part-${k}`))).toBeLessThan(3);
  }
  // the preview's end (the footnotes) is the text's end (their
  // definitions)
  await wheel(page, "preview", 100000);
  await expect.poll(() => editorLine(page, "[^n29]: The note of part 29, which says a little more.")).not.toBeNull();
  // and the other way
  await wheel(page, "editor", -100000);
  await expect.poll(() => previewScrollY(page)).toBe(0);
  await wheel(page, "editor", 100000);
  await expect
    .poll(() =>
      f.locator("section.footnotes li").last().evaluate((li) => {
        const w = li.ownerDocument.defaultView!;
        return li.getBoundingClientRect().bottom <= w.innerHeight;
      }),
    )
    .toBe(true);
});

test("following switched off, remembered, and without storage", async ({ page }, info) => {
  const name = docName(info, "follow-off");
  const headings = await open(page, name, 30);
  const toggle = page.locator("body");
  await expect(toggle).toHaveAttribute("data-follow", "on");
  await fromMenu(page, "Reading follows writing");
  await expect(toggle).toHaveAttribute("data-follow", "off");
  await wheel(page, "editor", 100);
  await editorTo(page, "Section 20", headings);
  await page.waitForTimeout(200);
  expect(await previewScrollY(page)).toBe(0);
  // remembered by this browser
  await page.reload();
  await expect(preview(page).locator("h2")).toHaveCount(30);
  await expect(page.locator("body")).toHaveAttribute("data-follow", "off");
  await fromMenu(page, "Reading follows writing");
  await expect(page.locator("body")).toHaveAttribute("data-follow", "on");

  // storage refused: it still switches, it is simply not remembered
  const other = await page.context().newPage();
  await other.addInitScript(() => {
    Object.defineProperty(window, "localStorage", {
      get() {
        throw new DOMException("refused", "SecurityError");
      },
    });
  });
  await other.goto(hrefOf(name));
  await expect(preview(other).locator("h2")).toHaveCount(30);
  // (as a new browser it hides markup; `editorTo` knows the lines as typed)
  await fromMenu(other, "Hide markup");
  await expect(other.locator("body")).toHaveAttribute("data-markup", "shown");
  await settled(other);
  const t2 = other.locator("body");
  await expect(t2).toHaveAttribute("data-follow", "on");
  await wheel(other, "editor", 100);
  await editorTo(other, "Section 10", headings);
  await expect.poll(async () => Math.abs(await previewTop(other, "#section-10"))).toBeLessThan(3);
  await fromMenu(other, "Reading follows writing");
  await expect(t2).toHaveAttribute("data-follow", "off");
  await other.close();
});

test("a narrow screen: switching panes lands on the same place", async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 760 });
  const name = docName(info, "follow-narrow");
  const headings = await open(page, name, 30);
  const panes = page.getByRole("group", { name: "Write or read" });
  await expect(page.locator("#preview-pane")).toBeHidden();
  await wheel(page, "editor", 100);
  await editorTo(page, "Section 14", headings);
  await panes.getByRole("button", { name: "Read" }).click();
  await expect.poll(async () => Math.abs(await previewTop(page, "#section-14"))).toBeLessThan(3);
  // the preview scrolled to section 22; back to the editor: there
  await previewTo(page, "#section-22");
  await panes.getByRole("button", { name: "Write" }).click();
  await expect.poll(async () => Math.abs((await editorLine(page, "## Section 22")) ?? 100)).toBeLessThan(3);
});

// (Firefox computes no style for the document of a frame not displayed:
// the preview took its page for unstyled and loaded it again and again
// while hidden, and a load as Read was pressed put it back at its top)
test("a narrow screen: the hidden preview is not loaded again", async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 760 });
  const name = docName(info, "follow-hidden");
  await open(page, name, 10);
  await expect(page.locator("#preview-pane")).toBeHidden();
  await page.evaluate(() => {
    const w = window as unknown as { loads: number };
    w.loads = 0;
    document.getElementById("preview")!.addEventListener("load", () => w.loads++);
  });
  // (it is looked at again 0.25, 0.5, 1, 2 and 4 s apart, then every 5 s)
  await page.waitForTimeout(6000);
  expect(await page.evaluate(() => (window as unknown as { loads: number }).loads)).toBe(0);
});

test("the size of rendered for a 110 KB document", async ({ page }, info) => {
  // every `rendered` the page receives: its size, and its `blocks`' size
  await page.addInitScript(() => {
    const w = window as unknown as { sizes: number[][] };
    w.sizes = [];
    const Native = window.WebSocket;
    window.WebSocket = class extends Native {
      constructor(url: string | URL, protocols?: string | string[]) {
        super(url, protocols);
        this.addEventListener("message", (m: MessageEvent) => {
          if (typeof m.data !== "string" || !m.data.startsWith('{"t":"rendered"')) return;
          const bytes = new TextEncoder().encode(m.data).length;
          const blocks = /,"blocks":\[[^\]]*\]/.exec(m.data)?.[0] ?? "";
          w.sizes.push([bytes, blocks.length]);
        });
      }
    };
  });
  const name = docName(info, "follow-size");
  const { text } = longDoc(310, "box.svg");
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("h2")).toHaveCount(310);
  const [bytes, blocks] = (await page.evaluate(() => (window as unknown as { sizes: number[][] }).sizes))[0]!;
  // A key in the middle of it: the event after it is a patch, the pieces
  // that changed and not the document again (DESIGN, protocol 0, `rendered`
  // with `keep`), and the preview is still the whole document's.
  await toEnd(page);
  await page.keyboard.type("\n\nA last line");
  await expect(preview(page).getByText("A last line")).toBeVisible();
  await expect(preview(page).locator("h2")).toHaveCount(310);
  const sizes = await page.evaluate(() => (window as unknown as { sizes: number[][] }).sizes);
  const patch = sizes[sizes.length - 1]![0]!;
  expect(patch).toBeLessThan(bytes! / 20);
  info.annotations.push({
    type: "rendered-110kb",
    description: JSON.stringify({
      document: Buffer.byteLength(text),
      event: bytes,
      blocks,
      without: bytes! - blocks!,
      "a key's event": patch,
    }),
  });
});

test("a header's title block: shown first as pandoc's template has it, followed, and not in Contents", async ({ page }, info) => {
  // (DESIGN, "The title block": a made-up note with a header, then
  // sections long enough to scroll)
  const lines = ["---", "title: A *made-up* note", "subtitle: Its subtitle", "author:", "- Ann", "- Bo", "date: 2 December 2026", "---", ""];
  for (let k = 1; k <= 12; k++) lines.push(`## Section ${k}`, "", ...Array.from({ length: 6 }, (_, i) => `Line ${i} of section ${k}, long enough to wrap a little in a narrow pane.`), "");
  const name = docName(info, "follow-title");
  writeDoc(name, lines.join("\n"));
  await page.goto(hrefOf(name));
  const f = preview(page);
  const header = f.locator("body > header#title-block-header");
  await expect(header.locator("h1.title")).toHaveText("A made-up note");
  await expect(header.locator("h1.title em")).toHaveText("made-up");
  await expect(header.locator("p.subtitle")).toHaveText("Its subtitle");
  await expect(header.locator("p.author")).toHaveText(["Ann", "Bo"]);
  await expect(header.locator("p.date")).toHaveText("2 December 2026");
  // first in the preview, the sections after it; the title in the
  // heading's style (the same size as a note's first-level heading)
  expect(await f.locator("body > *").first().evaluate((e) => e.id)).toBe("title-block-header");
  await expect(f.locator("h2")).toHaveCount(12);
  // the preview follows: the end, then a line of the header, the top
  await settled(page);
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await expect.poll(() => previewScrollY(page)).toBeGreaterThan(0);
  // (the header's third line: Ctrl-Home, then down twice)
  await page.keyboard.press("Control+Home");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await expect.poll(() => previewScrollY(page)).toBe(0);
  await expect(header).toHaveClass(/panda-here/);
  // Contents: the note's own headings, the title not among them; an
  // entry goes to its heading, and the preview follows there
  await fromMenu(page, "Contents");
  const entries = page.locator("#contents-pane [role=treeitem]");
  await expect(entries).toHaveCount(12);
  await expect(entries.first()).toContainText("Section 1");
  await entries.nth(6).locator(".words").click();
  await expect
    .poll(() =>
      f.locator("h2", { hasText: "Section 7" }).evaluate((h) => {
        const r = h.getBoundingClientRect();
        return r.top < h.ownerDocument.defaultView!.innerHeight && r.bottom > 0;
      }),
    )
    .toBe(true);
});

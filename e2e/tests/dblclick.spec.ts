// A double click on a word in the preview selects that word in the editor
// (follow.ts, wordpick.ts, wordplace.ts; DESIGN, "The panes kept
// together", "A double click on a word"): exact in a code block (plain, in
// a list item, in a quote, with tabs, a notebook's code cell), found
// elsewhere (a repeated word's first and third, in emphasis, after a link
// whose text and address have it, in a table's cell), the block's first
// line for a word that is not in the text (a notebook's output). A drag
// and a triple click move nothing; on a narrow screen a double tap in Read
// stays there, and Write lands on the word. How often the word is found
// on a made-up set of documents is recorded (`dblclick-found`) and held
// to a floor; and which engines run the page's listeners on the frame.

import { expect, type Page } from "@playwright/test";

import { docName, hrefOf, preview, test, writeDoc } from "./helpers";

interface Sel {
  from: number;
  to: number;
  focused: boolean;
}

/** The editor's selection (its state, read through CodeMirror's view). */
function editorSel(page: Page): Promise<Sel> {
  return page.evaluate(() => {
    type View = { state: { selection: { main: { from: number; to: number } } }; hasFocus: boolean };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const view = content.cmTile!.root!.view!;
    const r = view.state.selection.main;
    return { from: r.from, to: r.to, focused: view.hasFocus };
  });
}

/** Puts the editor's selection at `at` (no focus), so that a change of it
 * is seen. */
function editorAt(page: Page, at: number): Promise<void> {
  return page.evaluate((at) => {
    type View = { dispatch: (t: { selection: { anchor: number } }) => void };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    content.cmTile!.root!.view!.dispatch({ selection: { anchor: at } });
  }, at);
}

/** The `n`-th (from 0) whole `word` in the preview's text, scrolled into
 * its view: its middle, in the page, and whether it is in a link. Null
 * when there is none. */
function wordInPreview(page: Page, word: string, n: number): Promise<{ x: number; y: number; left: number; right: number; link: boolean } | null> {
  return page.evaluate(
    ([word, n]) => {
      const f = document.getElementById("preview") as HTMLIFrameElement;
      const d = f.contentDocument!;
      const letter = /[\p{L}\p{N}\p{M}]/u;
      const walker = d.createTreeWalker(d.body, 4);
      let k = 0;
      for (let t = walker.nextNode(); t !== null; t = walker.nextNode()) {
        const el = t.parentElement!;
        if (el.closest(".footnotes, .math, svg, .footnote-ref") !== null) continue;
        const s = t.nodeValue ?? "";
        for (let i = s.indexOf(word); i >= 0; i = s.indexOf(word, i + 1)) {
          if (letter.test(s[i - 1] ?? "") || letter.test(s[i + word.length] ?? "")) continue;
          if (k++ !== n) continue;
          el.scrollIntoView({ block: "center" });
          const r = d.createRange();
          r.setStart(t, i);
          r.setEnd(t, i + word.length);
          const b = r.getBoundingClientRect();
          const fb = f.getBoundingClientRect();
          return {
            x: fb.left + b.left + b.width / 2,
            y: fb.top + b.top + b.height / 2,
            left: fb.left + b.left,
            right: fb.left + b.right,
            link: el.closest("details") !== null,
          };
        }
      }
      return null;
    },
    [word, n] as const,
  );
}

/** A double click as a hand makes it: two presses, a moment apart. */
async function doubleClick(page: Page, at: { x: number; y: number }): Promise<void> {
  await page.mouse.move(at.x, at.y);
  await page.mouse.down();
  await page.mouse.up();
  await page.waitForTimeout(60);
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
}

/** Double-clicks the `n`-th `word` of the preview; the editor's selection
 * once it moved from where it was put (`from`), or after two seconds. */
async function dbl(page: Page, word: string, n: number, from = 0): Promise<Sel> {
  const at = await wordInPreview(page, word, n);
  expect(at, `${word} #${n} in the preview`).not.toBeNull();
  await editorAt(page, from);
  // (the preview scrolled to it: let the panes settle)
  await page.waitForTimeout(100);
  await doubleClick(page, at!);
  try {
    await expect.poll(async () => (await editorSel(page)).to !== from, { timeout: 2000 }).toBe(true);
  } catch {
    // it did not move: the caller says whether it should have
  }
  return editorSel(page);
}

/** The `n`-th (from 0) whole `word` in `text`. */
function nth(text: string, word: string, n: number): number {
  let k = 0;
  const letter = /[\p{L}\p{N}\p{M}]/u;
  for (let i = text.indexOf(word); i >= 0; i = text.indexOf(word, i + 1)) {
    if (letter.test(text[i - 1] ?? "") || letter.test(text[i + word.length] ?? "")) continue;
    if (k++ === n) return i;
  }
  throw new Error(`no ${word} #${n}`);
}

/** A drag along a line, from `x0` to `x1`, in `steps` moves a frame or
 * two apart (as a hand's). In Chromium, through the protocol: Playwright's
 * own move with the button held waits for a script in every frame, which
 * the preview's (scripts off) never runs. */
async function drag(page: Page, x0: number, x1: number, y: number, steps: number): Promise<void> {
  const chromium = page.context().browser()?.browserType().name() === "chromium";
  const cdp = chromium ? await page.context().newCDPSession(page) : null;
  const send = async (type: string, x: number, buttons: number) => {
    if (cdp === null) {
      if (type === "mousePressed") await page.mouse.down();
      else if (type === "mouseReleased") await page.mouse.up();
      else await page.mouse.move(x, y);
      return;
    }
    await cdp.send("Input.dispatchMouseEvent", { type: type as "mouseMoved", x, y, button: "left", buttons, clickCount: 1 });
  };
  await page.mouse.move(x0, y);
  await send("mousePressed", x0, 1);
  for (let i = 1; i <= steps; i++) {
    await send("mouseMoved", x0 + ((x1 - x0) * i) / steps, 1);
    await page.waitForTimeout(25);
  }
  await send("mouseReleased", x1, 0);
  await cdp?.detach();
}

async function openText(page: Page, name: string, text: string, ready: string): Promise<void> {
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(preview(page).locator(ready).first()).toBeVisible();
  await page.waitForTimeout(200);
}

test("in a code block the place is exact: plain, in a list item, in a quote, with tabs", async ({ page }, info) => {
  const text = [
    "# Code",
    "",
    "```",
    "let alpha = 1;",
    "let beta = alpha + 2;",
    "```",
    "",
    "- an item with code:",
    "",
    "  ```",
    "  gamma = 3",
    "    delta = gamma",
    "  ```",
    "",
    "> ```",
    "> zeta one",
    "> ```",
    "",
    "```make",
    "all:",
    "\techo epsilon done",
    "```",
    "",
  ].join("\n");
  const name = docName(info, "dbl-code");
  await openText(page, name, text, "pre");
  for (const [word, n, src] of [
    ["beta", 0, 0],
    ["alpha", 1, 1],
    ["delta", 0, 0],
    ["gamma", 1, 1],
    ["zeta", 0, 0],
    ["epsilon", 0, 0],
  ] as const) {
    const at = nth(text, word, src);
    const s = await dbl(page, word, n, text.length);
    expect(s, `${word} #${n}`).toEqual({ from: at, to: at + word.length, focused: true });
  }
});

test("elsewhere the word is found: a repeated word, emphasis, a link, a table's cell", async ({ page }, info) => {
  const text = [
    "# Found",
    "",
    "An apple a day, *an apple* at night, and an apple",
    "pie: three apples, the third apple here.",
    "",
    "See [the kiwi jam](kiwi.html \"kiwi\") and *kiwi* then kiwi.",
    "",
    "| fruit | note |",
    "|-------|------|",
    "| plum  | a plum |",
    "| fig   | no plum |",
    "",
  ].join("\n");
  const name = docName(info, "dbl-found");
  await openText(page, name, text, "table");
  // the first and the third apple (emphasis between them)
  for (const n of [0, 2]) {
    const at = nth(text, "apple", n);
    expect(await dbl(page, "apple", n, text.length)).toEqual({ from: at, to: at + 5, focused: true });
  }
  // the kiwi in emphasis, and the one after it (the link's text has one,
  // its address and title two that are not shown)
  for (const n of [1, 2]) {
    const at = nth(text, "kiwi", n + 2);
    expect(await dbl(page, "kiwi", n, text.length)).toEqual({ from: at, to: at + 4, focused: true });
  }
  // a table's cell: the third plum
  const plum = nth(text, "plum", 2);
  expect(await dbl(page, "plum", 2, text.length)).toEqual({ from: plum, to: plum + 4, focused: true });
});

test("a word that is not in the text: the block's first line; a notebook's code cell exact", async ({ page }, info) => {
  const cells = [
    { cell_type: "markdown", id: "m1", metadata: {}, source: ["# A notebook"] },
    {
      cell_type: "code",
      execution_count: 1,
      id: "c1",
      metadata: {},
      outputs: [{ name: "stdout", output_type: "stream", text: ["printed words\n"] }],
      source: ["total = 1\n", "print(total)"],
    },
  ];
  const nb = { cells, metadata: { kernelspec: { display_name: "Python 3", language: "python", name: "python3" }, language_info: { name: "python" } }, nbformat: 4, nbformat_minor: 5 };
  const name = `t/${info.project.name}-dbl/cells.ipynb`;
  writeDoc(name, JSON.stringify(nb, null, 1) + "\n");
  await page.goto(hrefOf(name));
  await expect(preview(page).locator(".nb-outputs pre")).toBeVisible();
  await page.waitForTimeout(200);
  const text = await page.evaluate(() => {
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: { state: { doc: { toString(): string } } } } } };
    return content.cmTile!.root!.view!.state.doc.toString();
  });
  // the code: exact
  const at = nth(text, "total", 1);
  expect(await dbl(page, "total", 1, text.length)).toEqual({ from: at, to: at + 5, focused: true });
  // its output: not in the text, the cell's first line (its fence)
  const fence = text.indexOf("```python");
  expect(await dbl(page, "printed", 0, text.length)).toEqual({ from: fence, to: fence, focused: true });
});

test("a drag and a triple click move nothing", async ({ page }, info) => {
  const text = "# Reading\n\nSome words to select and copy from the preview, quietly.\n";
  const name = docName(info, "dbl-drag");
  await openText(page, name, text, "p");
  await editorAt(page, text.length);
  const from = (await wordInPreview(page, "words", 0))!;
  const to = (await wordInPreview(page, "copy", 0))!;
  await drag(page, from.left + 1, to.x, from.y, 8);
  await page.waitForTimeout(600);
  expect(await editorSel(page)).toEqual({ from: text.length, to: text.length, focused: false });
  const selected = () => page.evaluate(() => (document.getElementById("preview") as HTMLIFrameElement).contentDocument!.getSelection()!.toString());
  expect(await selected()).toContain("words to select and");
  // a drag over one word, a letter at a time
  const one = (await wordInPreview(page, "preview", 0))!;
  await drag(page, one.left + 0.5, one.right - 0.5, one.y, 10);
  await page.waitForTimeout(600);
  expect(await editorSel(page)).toEqual({ from: text.length, to: text.length, focused: false });
  // a triple click: the paragraph selected, the editor untouched
  const at = (await wordInPreview(page, "select", 0))!;
  await page.mouse.move(at.x, at.y);
  for (const n of [1, 2, 3]) {
    await page.mouse.down({ clickCount: n });
    await page.mouse.up({ clickCount: n });
    await page.waitForTimeout(40);
  }
  await page.waitForTimeout(600);
  expect(await editorSel(page)).toEqual({ from: text.length, to: text.length, focused: false });
  expect(await selected()).toContain("Some words to select and copy from the preview, quietly.");
});

test("a narrow screen: a double tap in Read stays there, Write lands on the word", async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 760 });
  const filler = Array.from({ length: 60 }, (_, i) => `Filler line ${i}.\n`).join("\n");
  const text = `# Narrow\n\n${filler}\nThe target word is here, far down.\n`;
  const name = docName(info, "dbl-narrow");
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  const panes = page.getByRole("group", { name: "Write or read" });
  await panes.getByRole("button", { name: "Read" }).click();
  await expect(preview(page).locator("p", { hasText: "target" })).toHaveCount(1);
  await page.waitForTimeout(200);
  const at = (await wordInPreview(page, "target", 0))!;
  await doubleClick(page, at);
  const want = text.indexOf("target");
  await expect.poll(async () => (await editorSel(page)).from).toBe(want);
  expect(await editorSel(page)).toEqual({ from: want, to: want + 6, focused: false });
  // still reading
  await page.waitForTimeout(300);
  await expect(page.locator("#preview-pane")).toBeVisible();
  await expect(panes.getByRole("button", { name: "Read" })).toHaveAttribute("aria-pressed", "true");
  // Write: the word in view
  await panes.getByRole("button", { name: "Write" }).click();
  const line = page.locator(".cm-line", { hasText: "The target word is here" });
  await expect(line).toBeInViewport();
});

/** The made-up set: documents whose words "apple", "pear", "plum", "kiwi"
 * and "fig" are marked «so» wherever they are shown (not in an address, a
 * title, an attribute, a tag, a footnote's label); the n-th marked one of
 * a word is the n-th shown. */
const SET = [
  [
    "# «Apple» and «pear» {#apple .pear}",
    "",
    "An «apple» a day, an *«apple»* at night, **«apple»** pie and «apple» jam.",
    "The «pear» is not an «apple»; the «pear»'s skin, the «apple»'s core.",
    "",
    "1. one «pear»",
    "2. two «apple»",
    "3. [the «plum» page](plum.html \"plum\") and «plum»",
    "",
    "- [ ] «kiwi» to buy",
    "- [x] «fig» bought, a «kiwi» too",
    "",
    "> A quoted «apple», a quoted «pear».",
    "> And «apple» again.",
    "",
  ],
  [
    "| «fruit» | «note» |",
    "|-------|------|",
    "| «plum» | a «plum» and a «fig» |",
    "| «kiwi» | no «plum», one «kiwi» |",
    "| «apple» | «apple» «apple» |",
    "",
    "Text after: «plum» «kiwi».",
    "",
    "Term «fig»",
    ": The «fig» defined, «plum» beside.",
    "",
  ],
  [
    "Notes[^apple] on «apple» and «pear»[^pear], «apple» &amp; «pear», `«apple»` code.",
    "",
    "It's «kiwi» — 'the «kiwi»' — \"«kiwi»\"... and «kiwi».",
    "",
    "A <span class=\"apple\">«apple»</span> in HTML, [«fig»]{.fig} in a span, «fig».",
    "",
    "[^apple]: A note on apples.",
    "[^pear]: A note on pears.",
    "",
  ],
];

test("how often the word is found, on a made-up set", async ({ page }, info) => {
  test.setTimeout(240_000);
  const words = ["apple", "pear", "plum", "kiwi", "fig", "fruit", "note"];
  let right = 0;
  let wrong = 0;
  let links = 0;
  const missed: string[] = [];
  for (const [d, lines] of SET.entries()) {
    const marked = lines.join("\n");
    // the text, and where each marked word is in it
    const truth = new Map<string, number[]>();
    let text = "";
    for (const part of marked.split(/(«[^»]*»)/)) {
      if (part.startsWith("«")) {
        const w = part.slice(1, -1);
        truth.set(w, [...(truth.get(w) ?? []), text.length]);
        text += w;
      } else text += part;
    }
    const name = docName(info, `dbl-set-${d}`);
    await openText(page, name, text, "p");
    for (const w of words) {
      const places = truth.get(w) ?? [];
      for (let n = 0; n < places.length; n++) {
        const at = await wordInPreview(page, w, n);
        if (at === null) {
          missed.push(`${d}:${w}#${n} not shown`);
          wrong++;
          continue;
        }
        if (at.link) {
          links++;
          continue;
        }
        const s = await dbl(page, w, n, text.length);
        // (the word as the engine selects it: `apple's` is one)
        if (s.from === places[n] && s.to >= places[n]! + w.length) right++;
        else {
          wrong++;
          missed.push(`${d}:${w}#${n} at ${s.from}-${s.to}, not ${places[n]}`);
        }
      }
    }
  }
  info.annotations.push({ type: "dblclick-found", description: JSON.stringify({ right, wrong, links, missed }) });
  expect(right / (right + wrong)).toBeGreaterThan(0.9);
});

test("which engines run the page's listeners on the preview's frame", async ({ page, browserName }, info) => {
  // follow.ts tells a double click by its event where they run, by the
  // selection where they do not (DESIGN, "A double click on a word")
  const text = "# Events\n\nA word or two.\n";
  await openText(page, docName(info, "dbl-events"), text, "p");
  await page.evaluate(() => {
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    const w = window as unknown as { heard: string[] };
    w.heard = [];
    for (const t of ["mousedown", "dblclick"]) d.addEventListener(t, (e) => w.heard.push(`${t}:${(e as MouseEvent).detail}`), true);
  });
  await doubleClick(page, (await wordInPreview(page, "word", 0))!);
  await page.waitForTimeout(400);
  const heard = await page.evaluate(() => (window as unknown as { heard: string[] }).heard);
  expect(heard).toEqual(browserName === "webkit" ? [] : ["mousedown:1", "mousedown:2", "dblclick:2"]);
});

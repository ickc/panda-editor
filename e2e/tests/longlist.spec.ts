// A long nested list: typing in it, the preview shows the
// line typed; a double click on a word in it selects that word in the
// editor. Made-up lists of a few hundred items, two and three levels deep,
// of very different heights (a long wrapped line, short ones, a formula,
// a code block in an item).

import { expect, type Page } from "@playwright/test";

import { docName, hrefOf, preview, test, writeDoc } from "./helpers";

const LONG =
  "the quick brown fox jumps over the lazy dog while the five boxing wizards jump quickly and a sphinx of black quartz judges my vow";

/** A nested list of `items` top-level items, each starting with the word
 * `Item<k>`; returns its text. Its parts differ (as a person's lists do):
 * the first third long items (a line that wraps to many in the preview, a
 * formula), the second children and code, the rest short items. */
export function longList(items: number): string {
  const out: string[] = ["# A long list", ""];
  for (let k = 1; k <= items; k++) {
    const part = k <= items / 3 ? [0, 0, 2] : k <= (2 * items) / 3 ? [4, 3, 5, 1] : [1, 1, 1, 1, 5];
    const kind = part[k % part.length]!;
    if (kind === 0) out.push(`- Item${k} ${LONG}, ${LONG}, ${LONG}, ${LONG}.`);
    else if (kind === 2) out.push(`- Item${k} with a formula:`, "", "  $$", `  \\sum_{i=1}^{${k}} \\frac{i^2}{${k}+1}`, "  $$");
    else if (kind === 3) out.push(`- Item${k} with code:`, "", "  ```", ...Array.from({ length: 6 }, (_, i) => `  code line ${i} of item ${k}`), "  ```");
    else if (kind === 4) {
      out.push(`- Item${k} with children:`);
      for (let j = 1; j <= 3; j++) {
        out.push(`  - Sub${k}x${j} a child with *emphasis* and [a link](https://example.invalid/${k}) here`);
        out.push(`    - Deep${k}x${j} a grandchild, fox and dog again`);
      }
    } else if (kind === 5) out.push(`- Item${k} short`, "", `  A second paragraph of item ${k}, about the fox.`);
    else out.push(`- Item${k} short, the dog.`);
  }
  out.push("");
  return out.join("\n");
}

/** Where the cursor's line is in the editor, and where the word `word` is
 * in the preview (from the top of each pane's view), and the preview's
 * view's height. */
function places(page: Page, word: string): Promise<{ editor: number; preview: number | null; height: number }> {
  return page.evaluate((word) => {
    type View = { state: { selection: { main: { head: number } } }; coordsAtPos: (p: number) => { top: number } | null; scrollDOM: HTMLElement };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const view = content.cmTile!.root!.view!;
    const at = view.coordsAtPos(view.state.selection.main.head);
    const editor = (at?.top ?? NaN) - view.scrollDOM.getBoundingClientRect().top;
    const f = document.getElementById("preview") as HTMLIFrameElement;
    const d = f.contentDocument!;
    const walker = d.createTreeWalker(d.body, 4);
    let y: number | null = null;
    for (let t = walker.nextNode(); t !== null; t = walker.nextNode()) {
      const i = (t.nodeValue ?? "").indexOf(word);
      if (i < 0) continue;
      const r = d.createRange();
      r.setStart(t, i);
      r.setEnd(t, i + word.length);
      y = r.getBoundingClientRect().top;
      break;
    }
    return { editor, preview: y, height: f.contentWindow!.innerHeight };
  }, word);
}

/** Scrolls the editor so that the line starting with `start` is in its
 * middle (a scroll, as a wheel's: the preview follows). */
function editorToLine(page: Page, start: string): Promise<void> {
  return page.evaluate(async (start) => {
    type View = {
      state: { doc: { toString: () => string } };
      dispatch: (t: unknown) => void;
      constructor: { scrollIntoView: (p: number, o: unknown) => unknown };
    };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const view = content.cmTile!.root!.view!;
    const at = view.state.doc.toString().indexOf(start);
    view.dispatch({ effects: view.constructor.scrollIntoView(at, { y: "center" }) });
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(r, 100))));
  }, start);
}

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

/** Types a word at the end of item `k`'s first line (clicked); where the
 * line is in each pane once the preview shows it. */
async function typeAt(page: Page, k: number, start = `- Item${k} `): Promise<{ editor: number; preview: number | null; height: number }> {
  await editorToLine(page, start);
  await still(page);
  await page.locator(".cm-line", { hasText: new RegExp(`^${start.replace(/[-*]/g, "\\$&")}`) }).click();
  await page.keyboard.press("End");
  const word = `zq${k}x`;
  await page.keyboard.type(` ${word}`);
  await expect(preview(page).locator("body")).toContainText(word);
  await still(page);
  return places(page, word);
}

test("typing in a long nested list: the line typed is in the preview, at about its height in the editor", async ({ page }, info) => {
  // (the map was the list's, one piece: a line deep in it was
  // guessed by its number among the list's lines, thousands of pixels off
  // in a list whose parts differ)
  test.setTimeout(90_000);
  const name = docName(info, "longlist-typing");
  writeDoc(name, longList(240));
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("li").first()).toBeVisible();
  await page.waitForTimeout(500);
  for (const k of [30, 75, 120, 170, 235]) {
    const p = await typeAt(page, k);
    expect(p.preview, `Item${k}'s word in the preview`).not.toBeNull();
    // in the preview's view, and about where it is in the editor's
    expect(p.preview!, `Item${k}: in the preview's view (${JSON.stringify(p)})`).toBeGreaterThanOrEqual(0);
    expect(p.preview!, `Item${k}: in the preview's view (${JSON.stringify(p)})`).toBeLessThan(p.height - 20);
    expect(Math.abs(p.preview! - p.editor), `Item${k}: at about its height (${JSON.stringify(p)})`).toBeLessThan(p.height / 3);
  }
});

test("by hand: typing in a long nested list, where the line typed is in the preview", async ({ page }, info) => {
  test.skip(!process.env.LONGLIST_MEASURE, "by hand: LONGLIST_MEASURE=1");
  test.setTimeout(300_000);
  const name = docName(info, "longlist-type");
  writeDoc(name, longList(400));
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("li").first()).toBeVisible();
  await page.waitForTimeout(1500);
  const rows: string[] = [];
  for (const k of [20, 60, 120, 200, 201, 280, 350, 393, 398]) {
    const p = await typeAt(page, k);
    rows.push(`${k}: editor ${p.editor.toFixed(0)} preview ${p.preview?.toFixed(0)} height ${p.height}`);
  }
  // plain paragraphs, for comparison
  const plain = docName(info, "longlist-plain");
  writeDoc(plain, Array.from({ length: 300 }, (_, i) => `Para${i + 1} a short paragraph.`).join("\n\n") + "\n");
  await page.goto(hrefOf(plain));
  await expect(preview(page).locator("p").first()).toBeVisible();
  await page.waitForTimeout(1000);
  for (const k of [40, 150, 280]) {
    const p = await typeAt(page, k, `Para${k} `);
    rows.push(`plain ${k}: editor ${p.editor.toFixed(0)} preview ${p.preview?.toFixed(0)} height ${p.height}`);
  }
  console.log(`longlist ${info.project.name}\n` + rows.join("\n"));
});

/** The `n`-th (from 0) whole `word` in the preview, scrolled to the
 * preview's middle: its middle in the page. */
function wordAt(page: Page, word: string, n: number): Promise<{ x: number; y: number } | null> {
  return page.evaluate(
    ([word, n]) => {
      const f = document.getElementById("preview") as HTMLIFrameElement;
      const d = f.contentDocument!;
      const letter = /[\p{L}\p{N}\p{M}]/u;
      const walker = d.createTreeWalker(d.body, 4);
      let k = 0;
      for (let t = walker.nextNode(); t !== null; t = walker.nextNode()) {
        const el = t.parentElement!;
        if (el.closest(".footnotes, .math, svg, .footnote-ref, details") !== null) continue;
        const s = t.nodeValue ?? "";
        for (let i = s.indexOf(word); i >= 0; i = s.indexOf(word, i + 1)) {
          if (letter.test(s[i - 1] ?? "") || letter.test(s[i + word.length] ?? "")) continue;
          if (k++ !== n) continue;
          const r = d.createRange();
          r.setStart(t, i);
          r.setEnd(t, i + word.length);
          const w = f.contentWindow!;
          w.scrollBy(0, r.getBoundingClientRect().top - w.innerHeight / 2);
          const b = r.getBoundingClientRect();
          const fb = f.getBoundingClientRect();
          return { x: fb.left + b.left + b.width / 2, y: fb.top + b.top + b.height / 2 };
        }
      }
      return null;
    },
    [word, n] as const,
  );
}

/** The editor's selection: its ends and its text; and where the `n`-th
 * whole `word` of its text is. */
function selection(page: Page, word = "", n = 0): Promise<{ anchor: number; head: number; text: string; want: number }> {
  return page.evaluate(
    ([word, n]) => {
      type View = {
        state: { selection: { main: { anchor: number; head: number; from: number; to: number } }; sliceDoc: (a?: number, b?: number) => string };
      };
      const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
      const s = content.cmTile!.root!.view!.state;
      const m = s.selection.main;
      const doc = s.sliceDoc();
      const letter = /[\p{L}\p{N}\p{M}]/u;
      let want = -1;
      let k = 0;
      for (let i = word === "" ? -1 : doc.indexOf(word); i >= 0; i = doc.indexOf(word, i + 1)) {
        if (letter.test(doc[i - 1] ?? "") || letter.test(doc[i + word.length] ?? "")) continue;
        if (k++ === n) {
          want = i;
          break;
        }
      }
      return { anchor: m.anchor, head: m.head, text: s.sliceDoc(m.from, m.to), want };
    },
    [word, n] as const,
  );
}

/** A double click as a hand makes it, the second press `gap` ms after
 * the first is up; the editor's selection once it is the word's or after
 * two seconds. */
async function doubleClick(page: Page, word: string, n: number, gap: number): Promise<{ anchor: number; head: number; text: string; want: number }> {
  const at = await wordAt(page, word, n);
  expect(at, `${word} #${n} in the preview`).not.toBeNull();
  await page.waitForTimeout(150);
  const box = (await page.locator(".cm-scroller").boundingBox())!;
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await page.mouse.move(at!.x, at!.y, { steps: 3 });
  await page.mouse.down();
  await page.mouse.up();
  await page.waitForTimeout(gap);
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
  try {
    await expect.poll(async () => (await selection(page, word, n)).text, { timeout: 2000 }).toBe(word);
  } catch {
    // the caller says what it should have been
  }
  await page.waitForTimeout(400);
  return selection(page, word, n);
}

test("a double click in a long nested list selects the word, a slow one too; a click goes to the item, the preview still", async ({ page }, info) => {
  // (a double click slower than the wait for a second click was
  // first a click: the editor's cursor to the list's first line, both
  // panes there, and the second click on whatever came under the pointer)
  test.setTimeout(90_000);
  const name = docName(info, "longlist-dblclick");
  // an image's description is in the source and not shown: the list's
  // later `dog`s were counted one off when the word was looked for in the
  // whole list's source; in its own item it is the item's alone
  const text = longList(150).replace("- Item4 ", "- Item4 ![a dog](none.png) ");
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("li").first()).toBeVisible();
  await page.waitForTimeout(500);
  for (const [word, n, gap] of [
    ["dog", 60, 60],
    ["Item120", 0, 60],
    ["Item130", 0, 380],
    ["Deep88x3", 0, 380],
    ["fox", 40, 380],
  ] as const) {
    // (the source's n-th `dog` is one further: the image's)
    const s = await doubleClick(page, word, n, gap);
    const want = word === "dog" ? (await selection(page, word, n + 1)).want : s.want;
    expect({ word, n, gap, text: s.text, from: Math.min(s.anchor, s.head) }).toEqual({ word, n, gap, text: word, from: want });
  }
  // a click: the cursor at the first line of its item, and the preview
  // where it was
  const at = await wordAt(page, "Item100", 0);
  await page.waitForTimeout(200);
  const scrollY = () => page.evaluate(() => (document.getElementById("preview") as HTMLIFrameElement).contentWindow!.scrollY);
  const before = await scrollY();
  await page.mouse.click(at!.x, at!.y);
  await expect.poll(async () => (await selection(page)).anchor).toBe(text.indexOf("- Item100 "));
  await page.waitForTimeout(300);
  expect(await scrollY()).toBe(before);
});

test("by hand: double clicks throughout a long nested list", async ({ page }, info) => {
  test.skip(!process.env.LONGLIST_HUNT, "by hand: LONGLIST_HUNT=1");
  test.setTimeout(1_200_000);
  const name = docName(info, "longlist-dbl");
  const text = longList(300);
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("li").first()).toBeVisible();
  await page.waitForTimeout(1500);
  const tally = new Map<string, number>();
  const odd: string[] = [];
  const count = (k: string) => tally.set(k, (tally.get(k) ?? 0) + 1);
  // words: unique ones at each depth, and repeated ones (fox, dog, the,
  // emphasis, a link's text), each at many places
  const words: [string, number][] = [];
  for (let k = 3; k <= 300; k += 11) words.push([`Item${k}`, 0]);
  const subs = [...text.matchAll(/Sub(\d+)x2 /g)].map((m) => Number(m[1]));
  for (let j = 0; j < subs.length; j += 5) words.push([`Sub${subs[j]}x2`, 0], [`Deep${subs[j]}x3`, 0]);
  for (const n of [0, 7, 30, 61, 150, 299, 420]) words.push(["fox", n], ["dog", n]);
  for (const n of [0, 10, 30, 41]) words.push(["emphasis", n], ["here", n]);
  for (const n of [0, 40, 90, 170]) words.push(["quick", n], ["code", n]);
  const gaps = [40, 120, 220, 280, 330, 420];
  let i = 0;
  for (const [word, n] of words) {
    const gap = gaps[i++ % gaps.length]!;
    // every fifth: a key typed first, far away, and the double click while
    // that renders
    const typed = i % 5 === 0;
    const at = await wordAt(page, word, n);
    if (at === null) {
      count("not in the preview");
      continue;
    }
    await page.waitForTimeout(150);
    if (typed) {
      await page.evaluate(() => {
        type View = { state: { doc: { length: number } }; dispatch: (t: unknown) => void };
        const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
        const v = content.cmTile!.root!.view!;
        v.dispatch({ changes: { from: 20, insert: "z" }, userEvent: "input.type" });
      });
    }
    // (the pointer comes into the preview from the editor, as a hand's)
    const box = (await page.locator(".cm-scroller").boundingBox())!;
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(at.x, at.y, { steps: 3 });
    await page.mouse.down();
    await page.mouse.up();
    await page.waitForTimeout(gap);
    await page.mouse.down({ clickCount: 2 });
    await page.mouse.up({ clickCount: 2 });
    // every selection the editor has in the next second
    const seen: string[] = [];
    for (let t = 0; t < 12; t++) {
      const s = await selection(page);
      const key = `${s.anchor}-${s.head}`;
      if (seen.at(-1)?.startsWith(key + " ") !== true) seen.push(`${key} ${JSON.stringify(s.text.slice(0, 40))}`);
      await page.waitForTimeout(80);
    }
    const s = await selection(page, word, n);
    const framed = await page.evaluate(() => {
      const t = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!.getSelection()?.toString() ?? "";
      return t.length > 40 ? `${t.length} chars: ${JSON.stringify(t.slice(0, 20))}…${JSON.stringify(t.slice(-20))}` : JSON.stringify(t);
    });
    const kind =
      s.text === word && Math.min(s.anchor, s.head) === s.want
        ? "the word"
        : s.text === word
          ? "the same word elsewhere"
        : Math.abs(s.head - s.anchor) > word.length
          ? "a long selection"
          : s.anchor === s.head
            ? "collapsed"
            : "another selection";
    count(`${kind}${gap > 300 ? " (slow)" : ""}${typed ? " (typed)" : ""}`);
    if (kind !== "the word" || seen.length > 2) odd.push(`${word}#${n} gap ${gap}${typed ? " typed" : ""}: ${seen.join(" | ")}; preview ${framed}`);
  }
  console.log(`longlist-dbl ${info.project.name}\n${[...tally].map(([k, v]) => `${k}: ${v}`).join("\n")}\n${odd.join("\n")}`);
});

test("by hand: the cost of measuring a long list's items in the preview", async ({ page }, info) => {
  test.skip(!process.env.LONGLIST_MEASURE, "by hand: LONGLIST_MEASURE=1");
  test.setTimeout(600_000);
  const rows: string[] = [];
  for (const items of [1_000, 5_000, 20_000]) {
    // the speed test's dense list: one line an item
    const text = Array.from({ length: items }, (_, i) => `- item ${i} with *emphasis*, a [link](n${i}.md) and \`code\``).join("\n") + "\n";
    const name = docName(info, `longlist-boxes-${items}`);
    writeDoc(name, text);
    await page.goto(hrefOf(name));
    await expect(preview(page).locator("li")).toHaveCount(items, { timeout: 120_000 });
    await page.waitForTimeout(500);
    // what the map does for a piece's blocks (blocks.ts, `foundIn` and
    // `pointsOf`), after a change of the layout: the elements found by
    // their tag, then each one's first box
    const ms = await page.evaluate(() => {
      const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
      const times: number[] = [];
      for (let k = 0; k < 7; k++) {
        d.body.style.paddingLeft = `${k % 2}px`;
        void d.documentElement.scrollHeight;
        const t = performance.now();
        let sum = 0;
        for (const e of d.body.getElementsByTagName("li")) sum += e.getClientRects()[0]?.top ?? 0;
        times.push(performance.now() - t + (sum === -1 ? 1 : 0));
      }
      d.body.style.paddingLeft = "";
      times.sort((a, b) => a - b);
      return times[3]!;
    });
    rows.push(`${items} items (${Math.round(text.length / 1000)} KB): ${ms.toFixed(1)} ms`);
  }
  console.log(`longlist-boxes ${info.project.name}\n${rows.join("\n")}`);
});

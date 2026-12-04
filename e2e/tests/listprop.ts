// Tab and Shift-Tab on a list item, checked against the reader at random
// (DESIGN, "Commands and keys"): nested lists made
// at random (bullets, numbers of both delimiters, tasks, wide numbers,
// blank lines between items, in a quote or not), Tab or Shift-Tab on a
// random item, and the preview (the core's reader: pandadown, pandoc's
// HTML) must still have every item an item, the one moved a level deeper
// (or out) with its own items, the others where they were; Shift-Tab after
// a Tab gives the text back. The level is the person's setting, whichever
// is in force (keys.spec.ts runs it with Panda's own, settings.spec.ts
// with others). A failure names its seed and the text.

import { expect, type Page } from "@playwright/test";

import { editorText, preview } from "./helpers";

/** A small seeded generator (mulberry32). */
function random(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

interface Made {
  text: string;
  /** Each item's word, in the text's order: its depth (1: the outermost
   * list), its parent's word, its line. */
  items: { word: string; depth: number; parent: string | null; line: number }[];
}

/** A text of nested lists. */
function made(rnd: () => number): Made {
  const pick = <T>(xs: readonly T[]): T => xs[Math.floor(rnd() * xs.length)]!;
  const lines: string[] = [];
  const items: Made["items"] = [];
  const quote = rnd() < 0.2 ? "> " : "";
  let words = 0;
  const list = (indent: number, depth: number, parent: string | null): void => {
    const kind = pick(["-", "*", ".", ")", "task"] as const);
    const start = depth === 1 && (kind === "." || kind === ")") ? pick([1, 1, 8, 98]) : 1;
    const count = 1 + Math.floor(rnd() * (depth === 1 ? 4 : 3));
    for (let k = 0; k < count; k++) {
      // (a blank line between items: a loose list)
      if (k > 0 && rnd() < 0.15) lines.push(quote.trimEnd());
      const marker = kind === "task" ? "- [ ]" : kind === "-" || kind === "*" ? kind : `${start + k}${kind}`;
      const word = `w${++words}`;
      items.push({ word, depth, parent, line: lines.length });
      lines.push(`${quote}${" ".repeat(indent)}${marker} ${word} text`);
      const width = (kind === "task" ? 1 : marker.length) + 1;
      if (depth < 3 && rnd() < 0.35) list(indent + width, depth + 1, word);
    }
  };
  list(0, 1, null);
  return { text: `# Lists\n\n${lines.join("\n")}\n`, items };
}

/** What the preview reads: each word's depth among the lists (0 where it
 * is not an item's first word). */
async function read(page: Page): Promise<Record<string, number>> {
  return preview(page)
    .locator("body")
    .evaluate((body) => {
      const out: Record<string, number> = {};
      for (const li of Array.from(body.querySelectorAll("li"))) {
        const first = /\bw\d+\b/.exec(li.textContent ?? "");
        let depth = 0;
        for (let e: Element | null = li; e !== null; e = e.parentElement) if (e.tagName === "LI") depth++;
        // the item's own first word (a word in its text after another is
        // more text, not an item)
        if (first !== null && /^\s*w\d+\b/.test(li.textContent ?? "")) out[first[0]] = depth;
      }
      return out;
    });
}

/** Replaces the editor's text, as typing would, the cursor at `at`. */
async function setText(page: Page, text: string, at: number): Promise<void> {
  await page.evaluate(
    ([text, at]) => {
      type View = { state: { doc: { length: number } }; dispatch: (spec: unknown) => void; focus: () => void };
      const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
      const view = content.cmTile!.root!.view!;
      view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text }, selection: { anchor: at }, userEvent: "input.paste" });
      view.focus();
    },
    [text, at] as const,
  );
}

/** Runs `cases` random cases from `seed` in an opened note. */
export async function tabAtRandom(page: Page, seed: number, cases: number): Promise<void> {
  const rnd = random(seed);
  for (let c = 0; c < cases; c++) {
    const m = made(rnd);
    const what = `seed ${seed}, case ${c}:\n${m.text}`;
    const target = m.items[Math.floor(rnd() * m.items.length)]!;
    const inward = rnd() < 0.7;
    const at = m.text.indexOf(`${target.word} text`) + target.word.length;
    await setText(page, m.text, at);
    const depths = Object.fromEntries(m.items.map((i) => [i.word, i.depth]));
    await expect.poll(() => read(page), { message: `the reader reads the lists as made (${what})` }).toEqual(depths);
    // what moves: the item and its own items, if it has an item before it
    // in its list (in) or a parent (out)
    const index = m.items.indexOf(target);
    const before = m.items.slice(0, index).reverse();
    const sibling = before.find((i) => i.depth <= target.depth);
    const moves = inward ? sibling !== undefined && sibling.depth === target.depth : target.depth > 1;
    const own = new Set([target.word]);
    for (const i of m.items.slice(index + 1)) if (i.parent !== null && own.has(i.parent)) own.add(i.word);
    const expected = { ...depths };
    if (moves) for (const w of own) expected[w]! += inward ? 1 : -1;
    await page.keyboard.press(inward ? "Tab" : "Shift+Tab");
    const how = `${inward ? "Tab" : "Shift-Tab"} on ${target.word}`;
    if (moves) await expect.poll(() => editorText(page), { message: `${how} changes the text (${what})` }).not.toBe(m.text);
    await expect
      .poll(() => read(page), { message: `${how}: every item still an item, it ${inward ? "in" : "out"} a level (${what}\nnow:\n${await editorText(page)})` })
      .toEqual(expected);
    if (moves && inward) {
      // Shift-Tab takes it back
      await page.keyboard.press("Shift+Tab");
      await expect.poll(() => editorText(page), { message: `Shift-Tab after ${how} gives the text back (${what})` }).toBe(m.text);
    }
  }
}

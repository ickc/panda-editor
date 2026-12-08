// The selection shows over every piece of the text that has a ground of
// its own (DESIGN, "The look: ink and paper",
// the selection): a code block's line, a raw block's, a code span, a raw
// inline and highlighted words. The editor draws the selection in a layer
// behind the text (CodeMirror's drawSelection); a ground that is not
// see-through covered it. Read by pixels: a picture of each piece
// unselected, the same again (nothing else moves), and selected, which
// must differ. On ink and on paper, in the three engines. The library is
// read as pfm+mark (scripts/e2e: PANDA_MARK_URL), so that `==words==` are
// highlighted.

import fs from "node:fs";
import path from "node:path";

import { expect, type Page } from "@playwright/test";

import { docName, editorText, hrefOf, test } from "./helpers";

const URL_ = process.env.PANDA_MARK_URL ?? "";
const FOLDER = process.env.PANDA_MARK_LIBRARY ?? "";

/** Writes the note into that library and opens it there. */
async function open(page: Page, name: string): Promise<void> {
  const file = path.join(FOLDER, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, DOC);
  await page.goto(URL_ + hrefOf(name));
  await expect.poll(() => editorText(page), { message: "the editor's text" }).toBe(DOC);
}

const DOC = [
  "# Grounds",
  "",
  "```python",
  "first = 1",
  "middle = 2",
  "last = 3",
  "```",
  "",
  "```{=html}",
  "<p>raw one</p>",
  "<p>raw two</p>",
  "<p>raw three</p>",
  "```",
  "",
  "Some `code span` here, `<b>raw</b>`{=html} there, and ==marked words== too.",
  "",
].join("\n");

/** Sets one selection, the text keeping the focus. */
async function select(page: Page, anchor: number, head: number): Promise<void> {
  await page.evaluate(
    ([anchor, head]) => {
      type View = { dispatch: (spec: unknown) => void; focus: () => void };
      const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
      const view = content.cmTile!.root!.view!;
      view.dispatch({ selection: { anchor, head }, userEvent: "select" });
      view.focus();
    },
    [anchor, head],
  );
}

/** The pieces: what to picture (a locator's first match), and the stretch
 * to select around it (the head outside the picture: the cursor drawn at
 * a selection's head blinks). */
function pieces(page: Page): { name: string; at: () => ReturnType<Page["locator"]>; from: number; to: number }[] {
  const at = (s: string) => DOC.indexOf(s);
  const lineOf = (cls: string, text: string) => page.locator(`.cm-content .cm-line.${cls}`, { hasText: text }).first();
  return [
    { name: "a code block's line", at: () => lineOf("ps-code-block", "middle = 2"), from: at("first"), to: at("last") + 4 },
    { name: "a raw block's line", at: () => lineOf("ps-raw-block", "raw two"), from: at("<p>raw one"), to: at("<p>raw three") + 6 },
    { name: "a code span", at: () => page.locator(".cm-content .ps-code").first(), from: at("Some"), to: at(" here") + 3 },
    { name: "a raw inline", at: () => page.locator(".cm-content .ps-raw-inline").first(), from: at(" here"), to: at(" there") + 4 },
    { name: "highlighted words", at: () => page.locator(".cm-content .ps-highlight").first(), from: at(" there"), to: at(" too") + 3 },
  ];
}

/** The pieces that do not show as selected (each read in turn: none must
 * be). */
async function unseen(page: Page): Promise<string[]> {
  const out: string[] = [];
  for (const p of pieces(page)) {
    // nothing selected: the cursor at the start, far from every piece
    await select(page, 0, 0);
    const box = (await p.at().boundingBox())!;
    expect(box.width, p.name).toBeGreaterThan(4);
    // (the picture inside the piece's box, a pixel in from its edges: a
    // span's corners are rounded)
    const clip = { x: box.x + 1, y: box.y + 1, width: box.width - 2, height: box.height - 2 };
    const shot = () => page.screenshot({ clip, animations: "disabled" });
    const before = await shot();
    expect((await shot()).equals(before), `${p.name}: steady`).toBe(true);
    await select(page, p.from, p.to);
    // (the selection is drawn after a layout: a few frames)
    let shown = false;
    for (let i = 0; i < 20 && !shown; i++) {
      shown = !(await shot()).equals(before);
      if (!shown) await page.waitForTimeout(50);
    }
    if (!shown) out.push(p.name);
  }
  return out;
}

test("the selection shows over code, raw blocks and inlines, and highlighted words: on ink", async ({ page }, info) => {
  await page.setViewportSize({ width: 1280, height: 800 });
  test.skip(URL_ === "", "no pfm+mark server (scripts/e2e)");
  await open(page, docName(info, "selection-ink"));
  await expect.poll(() => page.evaluate(() => document.querySelector("#editor")!.closest("[data-ground]")?.getAttribute("data-ground"))).toBe("ink");
  await expect(page.locator(".cm-content .ps-highlight")).toHaveCount(1);
  expect(await unseen(page)).toEqual([]);
});

test("the selection shows over code, raw blocks and inlines, and highlighted words: on paper", async ({ page }, info) => {
  // one pane at a time, the system light: writing on paper
  await page.setViewportSize({ width: 600, height: 900 });
  await page.emulateMedia({ colorScheme: "light" });
  test.skip(URL_ === "", "no pfm+mark server (scripts/e2e)");
  await open(page, docName(info, "selection-paper"));
  await expect.poll(() => page.evaluate(() => document.querySelector("#editor")!.closest("[data-ground]")?.getAttribute("data-ground"))).toBe("paper");
  await expect(page.locator(".cm-content .ps-highlight")).toHaveCount(1);
  expect(await unseen(page)).toEqual([]);
});

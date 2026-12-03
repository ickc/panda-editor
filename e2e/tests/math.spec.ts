// Mathematics in the preview (DESIGN, decision 8): MathJax typesets in the
// trusted page into the frame; a document's definitions apply to the
// formulas after them; equation numbers, labels and references run across
// the document; a formula that fails shows its source, marked; a block
// whose HTML did not change is not typeset again. The time from a key to
// the preview's update in a document of 500 formulas is recorded.

import { expect, type Page } from "@playwright/test";

import { docName, openDoc, preview, summary, test, timeKeys, toEnd, writeDoc } from "./helpers";

/** What each formula of the frame shows, by the id of the span around it
 * (`[$...$]{#id}`), read from MathJax's SVG (each `<use>` names its
 * character); a failed one gives `error: <its source>`. */
async function shown(page: Page): Promise<Record<string, string>> {
  return page.evaluate(() => {
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    const out: Record<string, string> = {};
    for (const s of d.querySelectorAll("[id] > span.math, [id].math")) {
      const id = (s.parentElement?.id || s.id) ?? "";
      out[id] = s.classList.contains("math-error")
        ? `error: ${s.textContent}`
        : Array.from(s.querySelectorAll("use[data-c]"), (u) =>
            String.fromCodePoint(parseInt(u.getAttribute("data-c") ?? "0", 16)),
          )
            .join("")
            // math italic and double-struck letters as plain ones, and
            // no invisible function application
            .normalize("NFKC")
            .replace(/\u2061/g, "");
    }
    return out;
  });
}

/** Waits until no formula is left untypeset. */
async function typeset(page: Page): Promise<void> {
  const f = preview(page);
  await expect(f.locator("span.math").first()).toBeAttached();
  await expect
    .poll(() => f.locator("span.math.math-pending").count(), { timeout: 20_000 })
    .toBe(0);
}

const numbered = `\\newcommand{\\R}{\\mathbb{R}}
\\DeclareMathOperator{\\Tr}{Tr}

# Numbers and references

A forward reference: [\\eqref{eq:later}]{#fwd}, then [$x \\in \\R$]{#macro} and [$\\Tr A$]{#op}.

[$$\\begin{equation}E = mc^2 \\label{eq:first}\\end{equation}$$]{#first}

Back to the first: [\\eqref{eq:first}]{#back}.

[$$\\begin{align} a &= b \\label{eq:later} \\\\ c &= d \\end{align}$$]{#align}

[$$y \\tag{T}$$]{#tagged}

[$$\\begin{equation}z\\end{equation}$$]{#fourth}

Physics: [$\\vb{v}$]{#physics}; broken: [$\\left( x$]{#broken}; after it: [$y^2$]{#after}.
`;

test("definitions, numbering and references across the document", async ({ page }, info) => {
  const name = docName(info, "numbers");
  writeDoc(name, numbered);
  await openDoc(page, name, numbered);
  await typeset(page);
  // the forward reference is resolved by a second pass
  await expect.poll(async () => (await shown(page))["fwd"]).toBe("(2)");
  expect(await shown(page)).toEqual({
    fwd: "(2)",
    macro: "x∈R", // \R, the document's own, double-struck
    op: "TrA",
    first: "E=mc2(1)",
    back: "(1)",
    align: "a=bc=d(2)(3)", // (the tags come after the rows)
    tagged: "y(T)",
    fourth: "z(4)",
    physics: "v",
    broken: "error: \\(\\left( x\\)",
    after: "y2",
  });
  const f = preview(page);
  // the failed formula is marked, with MathJax's message
  await expect(f.locator("#broken span.math")).toHaveClass(/math-error/);
  await expect(f.locator("#broken span.math")).toHaveAttribute("title", /TeX error: .*\\right/);
  // the definitions draw nothing and take no room
  await expect(f.locator("body > span.math.math-defs")).toHaveCount(1);
  await expect(f.locator("body > span.math.math-defs")).toBeHidden();
});

const quantities = `# Quantities

A band at [$\\SI{150}{\\giga\\hertz}$]{#ghz}, a noise of
[$\\SI{1.2 \\pm 0.1}{\\micro\\kelvin\\sqrt{\\second}}$]{#noise}, a beam of
[$\\SI{3.5}{\\arcminute}$]{#beam}, [$\\SI{20}{\\percent}$]{#percent} of the sky,
[$\\num{12345.6789e3}$]{#num}, [$\\unit{\\metre\\per\\second\\squared}$]{#unit},
[$\\ang{10;30;}$]{#ang}, an abbreviation [$\\SI[detect-all]{90}{\\GHz}$]{#abbr}, a unit
written out [$\\SI{5}{m/s}$]{#written}, and a macro siunitx does not know
[$\\SI{1}{\\furlong}$]{#unknown}.
`;

test("siunitx's commands are typeset", async ({ page }, info) => {
  const name = docName(info, "quantities");
  writeDoc(name, quantities);
  await openDoc(page, name, quantities);
  await typeset(page);
  expect(await shown(page)).toEqual({
    ghz: "150GHz",
    noise: "(1.2±0.1)μK√s",
    beam: "3.5′",
    percent: "20%",
    num: "12345.6789×103",
    unit: "ms−2",
    ang: "10∘30′",
    abbr: "90GHz",
    written: "5ms−1",
    // a unit macro of the document's own that it never defined: MathJax's
    // error, the source shown
    unknown: "error: \\(\\SI{1}{\\furlong}\\)",
  });
});

test("a block whose HTML did not change is not typeset again", async ({ page }, info) => {
  const name = docName(info, "kept");
  const doc = `\\newcommand{\\R}{\\mathbb{R}}

[$a \\in \\R$]{#one} and [$b$]{#two}.

[$$\\int_0^1 f \\label{eq:k}$$]{#three}

Typing: `;
  writeDoc(name, doc);
  await openDoc(page, name, doc);
  await typeset(page);
  const mark = () =>
    page.evaluate(() => {
      const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
      for (const c of d.querySelectorAll("mjx-container")) (c as Element & { kept?: boolean }).kept = true;
    });
  const kept = () =>
    page.evaluate(() => {
      const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
      const out: Record<string, boolean> = {};
      for (const id of ["one", "two", "three"]) {
        out[id] = (d.querySelector(`#${id} mjx-container`) as (Element & { kept?: boolean }) | null)?.kept === true;
      }
      return out;
    });
  await mark();
  // typing elsewhere: the formulas are the same nodes
  await toEnd(page);
  await page.keyboard.type("abc");
  await expect(preview(page).locator("p", { hasText: "Typing: abc" })).toHaveCount(1);
  expect(await kept()).toEqual({ one: true, two: true, three: true });
  // a changed definition: the formulas below are typeset again
  await page.keyboard.press("Control+Home");
  await page.keyboard.press("End");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.press("ArrowLeft");
  await page.keyboard.type("x");
  await expect.poll(kept).toEqual({ one: false, two: false, three: false });
  await typeset(page);
});

test("a key in a list's item typesets that item's formulas, and those whose inputs changed", async ({ page }, info) => {
  // (a list is one block: DESIGN, "A key's time in a large document")
  const name = docName(info, "list");
  const doc = `- [$\\newcommand{\\V}{\\mathbf{v}}$]{#def}
- [$a + \\V$]{#one}
- typed here: [$c$]{#two}
- [$$\\begin{equation}x \\label{eq:a}\\end{equation}$$]{#three}
- [$\\eqref{eq:a}$]{#four} and [$d$]{#five}
`;
  writeDoc(name, doc);
  await openDoc(page, name, doc);
  await typeset(page);
  const ids = ["one", "two", "three", "four", "five"];
  const mark = () =>
    page.evaluate((ids) => {
      const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
      for (const id of ids) (d.querySelector(`#${id} mjx-container`) as Element & { kept?: boolean }).kept = true;
    }, ids);
  const kept = () =>
    page.evaluate((ids) => {
      const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
      const out: Record<string, boolean> = {};
      for (const id of ids) out[id] = (d.querySelector(`#${id} mjx-container`) as (Element & { kept?: boolean }) | null)?.kept === true;
      return out;
    }, ids);
  expect((await shown(page))["four"]).toBe("(1)");
  // typing in an item: the other items' formulas are the same nodes
  await mark();
  await change(page, "typed here:", "typed here, more:");
  await expect(preview(page).locator("li", { hasText: "typed here, more" })).toHaveCount(1);
  await typeset(page);
  expect(await kept()).toEqual({ one: true, two: false, three: true, four: true, five: true });
  // an equation numbered before the others: those after it typeset again
  // (their numbers, the reference), those before kept
  await mark();
  await change(page, "typed here, more:", "$$\\begin{equation}w\\end{equation}$$ typed here:");
  await expect.poll(async () => (await shown(page))["four"]).toBe("(2)");
  await typeset(page);
  expect(await kept()).toEqual({ one: true, two: false, three: false, four: false, five: false });
  // a definition changed: every formula after it typeset again
  await mark();
  await change(page, "\\mathbf{v}", "\\boldsymbol{v}");
  await expect.poll(kept).toEqual({ one: false, two: false, three: false, four: false, five: false });
  await typeset(page);
});

/** Replaces the first `find` of the editor's text with `put`, as typing
 * would (a change sent to the core). */
async function change(page: Page, find: string, put: string): Promise<void> {
  await page.evaluate(
    ([find, put]) => {
      type View = { state: { doc: { toString: () => string } }; dispatch: (t: object) => void };
      const view = (document.querySelector(".cm-content") as unknown as { cmTile: { root: { view: View } } }).cmTile.root.view;
      const at = view.state.doc.toString().indexOf(find);
      if (at < 0) throw new Error(`no ${find} in the text`);
      view.dispatch({ changes: { from: at, to: at + find.length, insert: put }, userEvent: "input.type" });
    },
    [find, put] as const,
  );
}

test("500 formulas: the time from a key to the preview", async ({ page }, info) => {
  test.setTimeout(90_000);
  const name = docName(info, "many-formulas");
  // 99 times five formulas (three inline, a reference, a numbered
  // display), and a last paragraph of five: 500, and the definition
  const parts = ["\\newcommand{\\vecv}{\\mathbf{v}}", "# Five hundred formulas"];
  for (let i = 0; i < 99; i++) {
    parts.push(`Paragraph ${i}: $x_{${i}}^2$, $\\vecv \\cdot \\nabla f$, $\\frac{a}{b+${i}}$ and see \\eqref{eq:${i}}.`);
    parts.push(`$$\\begin{equation} \\int_0^{${i}} e^{-t^2}\\,dt = \\sum_{k=0}^{\\infty} c_k \\label{eq:${i}} \\end{equation}$$`);
  }
  parts.push("Last: $a_1$, $a_2$, $a_3$, $a_4$, $\\alpha$ typed: ");
  const doc = parts.join("\n\n");
  writeDoc(name, doc);
  const started = Date.now();
  await page.goto("/#" + name);
  await typeset(page);
  const opened = Date.now() - started;
  const f = preview(page);
  await expect(f.locator("mjx-container")).toHaveCount(501);
  info.annotations.push({ type: "typeset-500-ms", description: String(opened) });

  // typing in a paragraph of five formulas (typeset again at each key)
  await toEnd(page);
  const withMath = await timeKeys(page, "typed: ", "abcdef");
  expect(withMath).toHaveLength(6);
  info.annotations.push({ type: "key-to-preview-500-math-ms", description: summary(withMath) });

  // typing in a paragraph without math
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await page.keyboard.type("Plain: ");
  await expect(f.locator("p", { hasText: "Plain:" })).toHaveCount(1);
  const plain = await timeKeys(page, "Plain: ", "ghijklmnopqr");
  expect(plain).toHaveLength(12);
  info.annotations.push({ type: "key-to-preview-500-plain-ms", description: summary(plain) });
  // nothing was lost on the way: every formula, the last reference resolved
  await expect(f.locator("mjx-container")).toHaveCount(501);
  await expect(f.locator(".math-error")).toHaveCount(0);
});

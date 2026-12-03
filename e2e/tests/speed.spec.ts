// A key's time in a large document (DESIGN, "A key's time in a large
// document"): the page's work for a key must grow with what changed and
// what is on screen, not with the whole document.
//
// TYPING_MEASURE=1 runs the measurement by hand (recorded, not asserted):
// made-up documents of 10 KB to 2 MB (a dense list, prose, a TaskPaper
// outline, a notebook of many small Markdown cells; and, named only, a
// list of items with formulas, `mathlist`, its sizes counted in items), a few keys typed in
// the middle, each timed to the editor's next frame, to the preview's
// text showing it, and the longest frame in the second after it; with
// markup hidden (a new browser's) and shown, the preview hidden, the right
// sidebar open on Contents, the spelling unchecked (`nospell`); and in
// the text view (DESIGN, "Kinds and views": a file of Python, a note or
// an outline shown as text, a file of text dense with every kind of
// space), with whitespace shown or not.
// TYPING_MEASURE may narrow it, as
// `kinds=list,prose;sizes=10,100;looks=hidden,shown` (sizes in KB):
//
//     TYPING_MEASURE=1 scripts/e2e tests/speed.spec.ts --project webkit

import { type Browser, expect, type Page, type TestInfo } from "@playwright/test";

import { editorDoc, hrefOf, newContext, preview, summary, test, writeDoc } from "./helpers";

type Kind = "list" | "mathlist" | "prose" | "taskpaper" | "notebook" | "code" | "spaces";

/** A document of about `size` bytes, with the word MIDDLE in its middle
 * (where the keys are typed), and its file's extension. */
function made(kind: Kind, size: number): { text: string; ext: string } {
  const parts: string[] = [];
  let n = 0;
  let i = 0;
  const add = (s: string) => {
    parts.push(s);
    n += s.length + 1;
  };
  const middle = () => n >= size / 2 && !parts.some((p) => p.includes("MIDDLE"));
  switch (kind) {
    case "list":
      while (n < size) {
        add(`- item ${i} with *emphasis*, a [link](n${i}.md) and \`code\`${middle() ? " MIDDLE" : ""}`);
        i++;
      }
      return { text: parts.join("\n") + "\n", ext: "md" };
    case "mathlist": {
      // a list of items with one or two formulas each; its size is the
      // number of items (a size of 100 KB: 100 items), the keys in the
      // middle one
      const items = Math.round(size / 1000);
      for (; i < items; i++) {
        const two = i % 2 === 0 ? ` and $\\frac{a_{${i}}}{b+${i}}$` : "";
        add(`- item ${i} has $x_{${i}}^2 + \\sqrt{y}$${two}${i === Math.floor(items / 2) ? " MIDDLE" : ""}`);
      }
      return { text: parts.join("\n") + "\n", ext: "md" };
    }
    case "prose":
      while (n < size) {
        if (i % 20 === 0) add(`## Section ${i}\n`);
        add(
          `Paragraph ${i} says something in *plain* words, with a **strong** one, a [link](https://example.org/${i}) and \`code\`. ` +
            `It goes on for a while, as prose does, so that a paragraph is of a common length; a second sentence ` +
            `says little more than the first did, and a third ends it.${middle() ? " MIDDLE" : ""}\n`,
        );
        i++;
      }
      return { text: parts.join("\n"), ext: "md" };
    case "taskpaper":
      while (n < size) {
        if (i % 12 === 0) add(`Project ${i}:`);
        add(`\t- task ${i} to do something @tag(${i % 7})${middle() ? " MIDDLE" : ""}`);
        if (i % 4 === 0) add(`\t\tA note under task ${i}, a line of words.`);
        if (i % 5 === 0) add(`\t- task ${i} done @done(2026-11-${String((i % 28) + 1).padStart(2, "0")})`);
        i++;
      }
      return { text: parts.join("\n") + "\n", ext: "taskpaper" };
    case "code":
      while (n < size) {
        if (i % 10 === 0) add(`\ndef f${i}(x, y):`);
        add(`    z = x * ${i} + y  # a comment with words  ${middle() ? " MIDDLE" : ""}`);
        if (i % 3 === 0) add(`\tif z > ${i}:\n\t\treturn "a string ${i}"`);
        i++;
      }
      return { text: parts.join("\n") + "\n", ext: "py" };
    case "spaces":
      // every kind of whitespace that Show Whitespace marks, on every line
      // (whitespace.ts): leading spaces, single and double ones, tabs, a
      // non-breaking space, the other spaces of Unicode's, spaces at the end
      while (n < size) {
        add(`  line ${i} one  two\tthree 10\u00a0km 5\u202f% em\u2003sp th\u2009in id\u3000eo\u205fmath\u1680og end${middle() ? " MIDDLE" : ""}  `);
        i++;
      }
      return { text: parts.join("\n") + "\n", ext: "txt" };
    case "notebook": {
      const cells: Record<string, unknown>[] = [];
      const src = (t: string) => {
        const out = t.split("\n").map((l) => `${l}\n`);
        out[out.length - 1] = out[out.length - 1]!.slice(0, -1);
        return out;
      };
      let bytes = 0;
      while (bytes < size) {
        const t =
          (i % 10 === 0 ? `## Part ${i}\n\n` : "") +
          `Cell ${i} has *emphasis*, **strong** words, \`code\` and a [link](https://example.org/${i}).${bytes >= size / 2 && !cells.some((c) => (c["source"] as string[]).join("").includes("MIDDLE")) ? " MIDDLE" : ""}\n\n- an item\n- another item`;
        cells.push({ cell_type: "markdown", id: `m${i}`, metadata: {}, source: src(t) });
        bytes += t.length + 60;
        i++;
      }
      const nb = { cells, metadata: { language_info: { name: "python" } }, nbformat: 4, nbformat_minor: 5 };
      return { text: JSON.stringify(nb, null, 1) + "\n", ext: "ipynb" };
    }
  }
}

/** How the page is set (what it remembers: memory.ts). */
const LOOKS: Record<string, Record<string, string>> = {
  hidden: { markup: "hidden", preview: "shown", panel: "closed" },
  shown: { markup: "shown", preview: "shown", panel: "closed" },
  nopreview: { markup: "hidden", preview: "hidden", panel: "closed" },
  contents: { markup: "hidden", preview: "shown", panel: "contents" },
  // the text view (a note or an outline shown so by "Show as text"), with
  // whitespace hidden or shown
  text: { markup: "hidden", preview: "shown", panel: "closed", whitespace: "hidden", view: "text" },
  spaces: { markup: "hidden", preview: "shown", panel: "closed", whitespace: "shown", view: "text" },
  // the system's spelling checker off (it is on in the others: DESIGN,
  // "Spelling")
  nospell: { markup: "hidden", preview: "shown", panel: "closed", spelling: "off" },
};

interface KeyTimes {
  /** each key's event to the editor's next frame */
  frame: number[];
  /** to the preview's text showing it (none when the preview is hidden) */
  preview: number[];
  /** the longest frame in the second after each key */
  longest: number[];
  /** to the preview's last change in that second (its formulas typeset) */
  settled: number[];
}

/** Whether `name` is a file of text (shown as text, with no preview). */
const isText = (name: string) => name.endsWith(".py") || name.endsWith(".txt");

/** Opens `name` in a new browser set as `look`, the cursor after MIDDLE. */
async function openAt(browser: Browser, name: string, look: Record<string, string>, wait: number): Promise<Page> {
  const context = await newContext(browser, { viewport: { width: 1280, height: 800 } });
  await context.addInitScript((values) => {
    for (const [k, v] of Object.entries(values)) localStorage.setItem(`panda:${k}`, v);
  }, look);
  const page = await context.newPage();
  await page.goto(hrefOf(name));
  await expect.poll(async () => (await editorDoc(page)).includes("MIDDLE"), { timeout: wait }).toBe(true);
  await expect(page.locator("#status")).toHaveAttribute("data-state", /saved/, { timeout: wait });
  // (a file of code has no preview)
  if (look["preview"] === "shown" && !isText(name)) {
    try {
      await expect(preview(page).locator("body")).toContainText("MIDDLE", { timeout: wait });
    } catch {
      const status = await page.locator("#status").textContent();
      await context.close();
      throw new Error(`no preview: ${status}`);
    }
  }
  await page.evaluate(() => {
    type View = { state: { doc: { toString: () => string } }; dispatch: (t: object) => void; focus: () => void };
    const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
    const view = content.cmTile!.root!.view!;
    const at = view.state.doc.toString().indexOf("MIDDLE") + "MIDDLE".length;
    view.dispatch({ selection: { anchor: at }, scrollIntoView: true });
    view.focus();
  });
  if (look["view"] === "text" && !isText(name)) {
    await page.keyboard.press("F1");
    const dialog = page.getByRole("dialog", { name: "Run a command" });
    await dialog.getByRole("combobox").fill("view.show_text");
    await dialog.locator(`[role=option][data-path="view.show_text"]`).click();
    await expect(dialog).toBeHidden();
    await expect(page.locator("#editor .cm-gutters")).toHaveCount(1);
    await page.evaluate(() => (document.querySelector(".cm-content") as HTMLElement).focus());
  }
  // what the page does once (the first styling, formulas, the contents)
  await page.waitForTimeout(1500);
  return page;
}

/** Types `keys` after MIDDLE, one at a time, each timed (`KeyTimes`); a
 * key waits for the last's preview, at most `wait` ms. */
async function timeKeysIn(page: Page, keys: string, previewShown: boolean, wait: number): Promise<KeyTimes> {
  await page.evaluate(() => {
    const w = window as unknown as {
      probe: { key: number; frame: number[]; preview: number[]; frames: number[]; keys: number[]; changes: number[]; want: string };
    };
    w.probe = { key: 0, frame: [], preview: [], frames: [], keys: [], changes: [], want: "" };
    document.addEventListener(
      "keydown",
      (e) => {
        const p = w.probe;
        p.key = e.timeStamp;
        p.keys.push(e.timeStamp);
        requestAnimationFrame(() => p.frame.push(performance.now() - e.timeStamp));
      },
      true,
    );
    const tick = () => {
      w.probe.frames.push(performance.now());
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
    const d = (document.getElementById("preview") as HTMLIFrameElement | null)?.contentDocument;
    if (d?.body) {
      new MutationObserver(() => {
        const p = w.probe;
        p.changes.push(performance.now());
        if (p.want && d.body.textContent?.includes(p.want)) {
          p.preview.push(performance.now() - p.key);
          p.want = "";
        }
      }).observe(d.body, { childList: true, subtree: true, characterData: true });
    }
  });
  let typed = "MIDDLE";
  for (const c of keys) {
    typed += c;
    if (previewShown) await page.evaluate((want) => ((window as unknown as { probe: { want: string } }).probe.want = want), typed);
    await page.keyboard.type(c);
    if (previewShown) {
      await expect
        .poll(() => page.evaluate(() => (window as unknown as { probe: { want: string } }).probe.want), { timeout: wait })
        .toBe("");
    }
    await page.waitForTimeout(1000);
  }
  return page.evaluate(() => {
    const p = (window as unknown as { probe: { frame: number[]; preview: number[]; frames: number[]; keys: number[]; changes: number[] } }).probe;
    const longest = p.keys.map((k) => {
      let worst = 0;
      for (let i = 1; i < p.frames.length; i++) if (p.frames[i]! > k && p.frames[i - 1]! < k + 1000) worst = Math.max(worst, p.frames[i]! - p.frames[i - 1]!);
      return worst;
    });
    const settled = p.keys.map((k) => Math.max(0, ...p.changes.filter((c) => c > k && c < k + 1000).map((c) => c - k)));
    return { frame: p.frame, preview: p.preview, longest, settled };
  });
}

// (Playwright's trace takes a snapshot of the page's DOM at each action, in
// the page: seconds in a large preview, which would be counted as the page's)
test.use({ trace: "off" });

const median = (xs: number[]) => (xs.length === 0 ? NaN : Math.round([...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)]!));

function narrowed(): { kinds: Kind[]; sizes: number[]; looks: string[] } {
  const all = { kinds: ["list", "prose", "taskpaper", "notebook", "code", "spaces"] as Kind[], sizes: [10, 100, 500, 2000], looks: Object.keys(LOOKS) };
  for (const part of (process.env["TYPING_MEASURE"] ?? "").split(";")) {
    const [k, v] = part.split("=");
    if (v === undefined) continue;
    const vs = v.split(",");
    if (k === "kinds") all.kinds = vs as Kind[];
    if (k === "sizes") all.sizes = vs.map(Number);
    if (k === "looks") all.looks = vs;
  }
  return all;
}

function record(info: TestInfo, line: string): void {
  console.log(`== ${info.project.name}: ${line}`);
}

test("by hand: a key's time in large documents of four kinds", async ({ browser }, info) => {
  test.skip(!process.env["TYPING_MEASURE"], "a measurement, run by hand: TYPING_MEASURE=1 scripts/e2e tests/speed.spec.ts");
  test.setTimeout(0);
  const { kinds, sizes, looks } = narrowed();
  record(info, "kind size look | frame (median, max) | preview (median, max) | longest frame (median, max) | preview settled (median, max)");
  for (const kind of kinds) {
    for (const look of looks) {
      for (const kb of sizes) {
        const { text, ext } = made(kind, kb * 1000);
        const name = `t/${info.project.name}-speed/${kind}-${kb}-${look}.${ext}`;
        writeDoc(name, text);
        let page: Page;
        try {
          page = await openAt(browser, name, LOOKS[look]!, 120_000);
        } catch (e) {
          // (past the server's bounds the document has no styling or
          // preview, in words: DESIGN, "Security rules")
          record(info, `${kind} ${kb}KB ${look} | not measured: ${String(e).split("\n")[0]}`);
          break;
        }
        let t: KeyTimes;
        try {
          t = await timeKeysIn(page, "abcde", LOOKS[look]!["preview"] === "shown" && kind !== "code" && kind !== "spaces", 60_000);
        } finally {
          await page.context().close();
        }
        const line = `${kind} ${kb}KB ${look} | ${median(t.frame)}, ${Math.round(Math.max(...t.frame))} | ${median(t.preview)}, ${Math.round(Math.max(...t.preview, 0))} | ${median(t.longest)}, ${Math.round(Math.max(...t.longest))} | ${median(t.settled)}, ${Math.round(Math.max(...t.settled))}`;
        record(info, line);
        info.annotations.push({ type: `${kind} ${kb} KB ${look}: frame, preview, longest (ms)`, description: summary([...t.frame, ...t.preview, ...t.longest]) });
        // (past what a person can type in, the larger sizes say nothing new)
        if (median(t.longest) > 5000) break;
      }
    }
  }
});

/** The preview's body as HTML, without what differs from one page to
 * another and is not the document's: the marking comments (a secret of
 * each page), the mark of the cursor's block, the numbers MathJax gives
 * its drawings' parts (counted from the page's first formula). */
async function previewHtml(page: Page): Promise<string> {
  await expect(preview(page).locator("span.math-pending")).toHaveCount(0);
  return preview(page)
    .locator("body")
    .evaluate((b) =>
      b.innerHTML
        .replace(/<!--panda:[0-9a-f]+-->/g, "")
        .replace(/ class="panda-here"/g, "")
        .replace(/ ?panda-here/g, "")
        .replace(/MJX-\d+-/g, "MJX-"),
    );
}

/** Replaces the first `find` of the editor's text with `put`, as typing
 * would (a change sent to the core). */
async function change(page: Page, find: string, put: string): Promise<void> {
  await page.evaluate(
    ([find, put]) => {
      type View = { state: { doc: { toString: () => string } }; dispatch: (t: object) => void };
      const content = document.querySelector(".cm-content") as unknown as { cmTile?: { root?: { view?: View } } };
      const view = content.cmTile!.root!.view!;
      const at = view.state.doc.toString().indexOf(find);
      if (at < 0) throw new Error(`no ${find} in the text`);
      view.dispatch({ changes: { from: at, to: at + find.length, insert: put }, userEvent: "input.type" });
    },
    [find, put] as const,
  );
}

// A note whose HTML the parser reads in a context of its own here and
// there as it is changed (raw HTML left open and closed again, a table, a
// comment that takes the rest, a list of many items, math), changed in
// many places: after each change, the preview made of the pieces that
// changed (preview.ts, blocks.ts) is the preview of a page that opens the
// note then.
const TRICKY = `# A title {#top}

A paragraph with *emphasis*, a [link](other.md) and $x^2$.

Raw HTML: <b>bold</b>

The next paragraph, after the bold.

<div class="box">

Inside a div that HTML opened.

</div>

- one
- two with \`code\`
- three
- four

1. first
2. second

- $\\newcommand{\\V}{\\mathbf{v}}$ defines
- $a + \\V$ uses it
- typed here: $c$
- $$\\begin{equation}x \\label{eq:a}\\end{equation}$$
- $$\\begin{equation}y \\label{eq:b}\\end{equation}$$ refers to $\\eqref{eq:a}$

<table><tr><td>a cell</td></tr></table>

After the table.

<!-- a comment -->

| a | b |
|---|---|
| 1 | 2 |

Term
:   its definition

> A quote
> of two lines

\`\`\`python
print("code")
\`\`\`

The last paragraph[^n].

[^n]: A note.
`;

const STEPS: [string, string][] = [
  ["The next paragraph", "The next, longer paragraph"],
  ["- two with", "- two, typed in, with"],
  ["# A title", "# A new title"],
  ["bold</b>", "bold"],
  ["Inside a div", "Still inside a div"],
  ["bold\n", "bold</b>\n"],
  ["- four", "- four\n- five"],
  ['<div class="box">\n\n', ""],
  ["After the table.", "After the <i>table."],
  ["After the <i>table.", "After the <i>table</i>."],
  ["A quote", "A <u>quote"],
  ["A <u>quote", "A quote"],
  ["a comment -->", "a comment"],
  ["a comment", "a comment -->"],
  ["# A new title", "<em>open\n\n# A title"],
  ["<em>open\n\n", ""],
  ["1. first", "1. first, <s>struck</s>"],
  ["$x^2$", "$x^3$"],
  ["a cell</td></tr></table>", "a cell"],
  ["a cell", "a cell</td></tr></table>"],
  ["The last paragraph", "The <b>last</b> paragraph"],
  // a list of formulas: an item changed, its others kept (typesetter.ts,
  // `Formula.done`) unless what they are typeset with changed: the
  // numbers, a definition, a label referred to
  ["typed here:", "typed here, more:"],
  ["typed here, more:", "$$\\begin{equation}w\\end{equation}$$ typed here:"],
  ["\\mathbf{v}", "\\vec{v}"],
  ["\\label{eq:a}", "\\label{eq:c}"],
  ["refers to", "now refers to"],
];

test("the preview made of the pieces a change makes is the preview of the whole", async ({ page, browser }, info) => {
  test.setTimeout(120_000);
  const name = `t/${info.project.name}-pieces.md`;
  writeDoc(name, TRICKY);
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("h1")).toHaveText("A title");
  for (const [find, put] of STEPS) {
    await change(page, find, put);
    await expect(page.locator("#status")).toHaveAttribute("data-state", /saved/);
    const text = await editorDoc(page);
    const other = await (await newContext(browser)).newPage();
    await other.goto(hrefOf(name));
    await expect.poll(() => editorDoc(other)).toBe(text);
    await expect(preview(other).locator("h1")).toHaveCount(1);
    // (the first page's preview has the change once it is saved and drawn)
    await expect
      .poll(
        async () => {
          const [mine, theirs] = [await previewHtml(page), await previewHtml(other)];
          return mine === theirs ? "the same" : `${mine}\n---- opened then:\n${theirs}`;
        },
        { message: `after "${put}"` },
      )
      .toBe("the same");
    await other.context().close();
  }
});

// What would show the causes found coming back (DESIGN, "A key's time in
// a large document"): a key in 1 MB of prose (the map of the preview's
// pieces measured in a time that grew with the square of their number in
// WebKit: about 1 s a key before) and in a list of 300 KB (the whole list
// parsed again, prepared and laid out at each key: about 0.5 s before).
// Now under 60 ms in the three engines; held to 300 ms, the bound past
// which typing is not usable. A budget of time is missed now and then on
// a loaded machine: one more try, and a second miss is a failure.
test.describe("held to a time", () => {
  test.describe.configure({ retries: 1 });
  test("a key in 1 MB of prose and in a list of 300 KB stalls the page under 300 ms", async ({ browser }, info) => {
    test.setTimeout(90_000);
    for (const [kind, size] of [
      ["prose", 1_000_000],
      ["list", 300_000],
    ] as const) {
      const { text, ext } = made(kind, size);
      const name = `t/${info.project.name}-held-${kind}.${ext}`;
      writeDoc(name, text);
      const page = await openAt(browser, name, LOOKS["hidden"]!, 30_000);
      const t = await timeKeysIn(page, "abc", true, 10_000);
      await page.context().close();
      info.annotations.push({ type: `a key in ${kind} of ${size / 1000} KB, the longest frame after it-ms`, description: summary(t.longest) });
      expect(Math.max(...t.longest), `${kind}: the longest frame after a key (ms)`).toBeLessThan(300);
    }
  });
});

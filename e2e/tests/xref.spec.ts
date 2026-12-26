// Numbers and cross-references in the preview (DESIGN, "Cross-references",
// "Filters in the preview"): pandoc-xref itself, in the sealed frame, goes
// over the note; what is typed shows at once and the numbers follow; only
// the blocks that came out otherwise are made again.

import { expect, type Page } from "@playwright/test";

import { docName, hrefOf, openDoc, preview, test, writeDoc } from "./helpers";

const body = `Refs: @fig:a; [see @fig:two, left]; @fig:r; [-@tbl:t]; @eq:b; [@eq:rows]; @eq:raw; \\eqref{eq:b}; @thm; @sec:two; [the link to @fig:a](#fig:a); @fig:nowhere; [@fig:a; @key].

![One](a.png){#fig:a}

[$$a$$]{#eq:a}

# Two {#sec:two}

::: {#fig:two .figure}
![Left](a.png)
![Right](b.png){#fig:r}

Both.
:::

| a | b |
|---|---|
| 1 | 2 |

: Table {#tbl:t}

[$$b$$]{#eq:b}

$$\\begin{align} c &= d \\label{eq:rows} \\\\ e &= f \\end{align}$$

\\begin{align} g &= h \\label{eq:raw} \\end{align}

::: {#thm .Theorem}
True.
:::
`;

const head = `---
xref: {within: section}
amsthm: {plain: [Theorem], parent_counter: section}
---

`;

/** The preview's text that is shown, formulas left out. */
async function shown(page: Page, selector: string): Promise<string[]> {
  return page.evaluate((selector) => {
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    return Array.from(d.querySelectorAll<HTMLElement>(selector), (e) => e.innerText.replace(/\s+/g, " ").trim());
  }, selector);
}

const refs = (figure: string, two: string) =>
  `Refs: Figure ${figure}; (see Figure ${two}, left); Figure ${two}b; 1.1; Equation (1.1); (Equation (1.2)); Equation (1.4); (1.1); Theorem 1.1; ` +
  `Section 1; the link to Figure ${figure}; @fig:nowhere; [@fig:a; @key].`;

test("numbers and references are pandoc-xref's, and follow what is typed", async ({ page }, info) => {
  const name = docName(info, "xref");
  writeDoc(name, head + body);
  await page.goto(hrefOf(name));
  const first = async () => (await shown(page, "body > p"))[0];
  await expect.poll(first).toBe(refs("0.1", "1.1"));
  expect(await shown(page, "figcaption, caption")).toEqual(["Figure 0.1: One", "(a) Left", "(b) Right", "Figure 1.1: Both.", "Table 1.1: Table"]);
  expect((await shown(page, "div.Theorem"))[0]).toMatch(/^Theorem 1\.1\. True/);

  // a figure and a heading typed at the top: every number follows, and the
  // blocks below are those that were there
  await page.evaluate(() => {
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    for (const e of d.body.children) (e as HTMLElement & { kept?: boolean }).kept = true;
  });
  await page.locator(".cm-line", { hasText: "Refs:" }).click({ position: { x: 8, y: 8 } });
  await page.keyboard.press("Home");
  await page.keyboard.insertText("![New](a.png)\n\n");
  // (the first paragraph is the references' again: a figure is none)
  await expect.poll(first).toBe(refs("0.2", "1.1"));
  const made = await page.evaluate(() => {
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    return Array.from(d.body.children).filter((e) => !(e as HTMLElement & { kept?: boolean }).kept).map((e) => e.localName);
  });
  // (the new one, the two whose number moved, and the references)
  expect(made).toEqual(["figure", "p", "figure"]);
  await page.keyboard.insertText("# New\n\n");
  await expect.poll(first).toBe(
    refs("1.1", "2.1").replace("; 1.1;", "; 2.1;").replace("Equation (1.1)", "Equation (2.1)").replace("(1.2)", "(2.2)").replace("(1.4)", "(2.4)").replace("; (1.1)", "; (2.1)").replace("Theorem 1.1", "Theorem 2.1").replace("Section 1", "Section 2"),
  );
});

test("a listing's code begins at the left, its caption in the middle", async ({ page }, info) => {
  const name = docName(info, "xref-listing");
  writeDoc(name, "---\nxref: true\n---\n\n::: {#lst:a .listing}\n```\nfor all\n  one\n```\n\nCode.\n:::\n\nSee @lst:a.\n\n![One](a.png){#fig:a}\n");
  await page.goto(hrefOf(name));
  const f = preview(page);
  await expect(f.locator("body > p")).toHaveText(/See Listing\s1\./);
  await expect(f.locator("figure.listing pre")).toHaveCSS("text-align", "start");
  await expect(f.locator("figure.listing > figcaption")).toHaveCSS("text-align", "center");
  await expect(f.locator("#fig\\:a")).toHaveCSS("text-align", "center");
});

test("a reference goes to what it names", async ({ page }, info) => {
  const name = docName(info, "xref-link");
  const text = `${head}See @fig:far.\n\n${"Many words. ".repeat(1500)}\n\n![Far](a.png){#fig:far}\n`;
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  const f = preview(page);
  await expect(f.locator("#fig\\:far")).not.toBeInViewport();
  await f.locator("details.panda-link summary").click();
  await expect(f.locator("#fig\\:far")).toBeInViewport();
});

test("a title is copied where it is referred to, and follows what is typed", async ({ page }, info) => {
  const name = docName(info, "xref-titles");
  const text = `---
xref: {figure: {reference: fig.}}
amsthm: {plain: [Theorem]}
---

T: @sec:no; [see @sec:no, end]; \\nameref{sec:one}; \\nameref{fig:a}; \\nameref{fig:no}; \\nameref{thm}; \\ref{sec:no}; \\nameref{eq:a}; @Fig:a; [-@Fig:a]; @fig:a; @Fig:nowhere.

# Thanks *to* [all](https://example.org), $x^2$ and @fig:a^[A note.] {#sec:no .unnumbered}

# One. {#sec:one}

# Itself: @sec:self {#sec:self .unnumbered}

![Its caption.](a.png){#fig:a}

![Not counted](a.png){#fig:no .unnumbered}

[$$a$$]{#eq:a}

::: {#thm .Theorem}
[Of whom]{.info} True.
:::

${"Many words. ".repeat(1500)}

![Far](b.png){#fig:far}

Up: @Fig:a.
`;
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  const first = async () => (await shown(page, "body > p"))[0];
  const title = (more = "") => `Thanks${more} to all, and fig. 1`;
  const all = (title: string) => `T: ${title}; (see ${title}, end); One; Its caption; Not counted; Of whom; ; ; Fig. 1; 1; fig. 1; @Fig:nowhere.`;
  await expect.poll(first).toBe(all(title()));
  // one that refers to itself ends, as in the published page
  const itself = async () => (await shown(page, "h1"))[2];
  const own = "Itself: Itself: Itself: @sec:self";
  expect(await itself()).toBe(own);
  // the formula is drawn in the copies too, and the note is not copied
  const copies = preview(page).locator("body > p").first();
  await expect(copies.locator(".math svg")).toHaveCount(3);
  await expect(copies.locator(".math-pending, .footnote-ref, details details, [id^='fnref']")).toHaveCount(0);
  await expect(copies.locator("em").first()).toHaveText("to");
  // typed in the heading
  await page.locator(".cm-line", { hasText: "# Thanks" }).click({ position: { x: 8, y: 8 } });
  await page.keyboard.press("Home");
  for (let i = 0; i < "# Thanks".length; i++) await page.keyboard.press("ArrowRight");
  await page.keyboard.insertText(" too");
  await expect.poll(first).toBe(all(title(" too")));
  // (it does not grow)
  expect(await itself()).toBe(own);
  await expect(copies.locator(".math svg")).toHaveCount(3);
  // a reference with a capital goes to the figure
  const f = preview(page);
  await f.locator("body > p").last().locator("details.panda-link summary").click();
  await expect(f.locator("#fig\\:a")).toBeInViewport();
});

test("a note of a site whose parasite.toml has pandoc-xref is numbered", async ({ page }, info) => {
  const dir = `t/${info.project.name}-xref-site`;
  writeDoc(`${dir}/meta.yaml`, "xref: {within: section}\n");
  writeDoc(`${dir}/parasite.toml`, '[read]\nmetadata-file = "meta.yaml"\nfilters = [{ external = "pandoc-xref" }]\n');
  const text = "# One\n\n![A](a.png){#fig:a}\n\nSee @fig:a.\n";
  writeDoc(`${dir}/notes/n.md`, text);
  await openDoc(page, `${dir}/notes/n.md`, text);
  await expect.poll(async () => (await shown(page, "body > p"))[0]).toBe("See Figure 1.1.");
});

test("a note that does not ask for it is read as before", async ({ page }, info) => {
  const name = docName(info, "xref-off");
  writeDoc(name, body);
  await openDoc(page, name, body);
  await expect(preview(page).locator("figure").first()).toBeVisible();
  expect(await preview(page).locator("[data-xref], .xref-cite").count()).toBe(0);
  expect((await shown(page, "body > p"))[0]).toContain("Refs: @fig:a;");
});

test("the formulas of a block made again keep their drawings", async ({ page }, info) => {
  const name = docName(info, "xref-formulas");
  const text = `---\nxref: true\n---\n\nTop.\n\n![A](a.png){#fig:a}\n\nIn @fig:a, $x^2$ and $y$.\n\n[$$z$$]{#eq:z}\n`;
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  const refs = preview(page).locator("body > p", { hasText: "In Figure" });
  await expect(refs.locator(".math svg")).toHaveCount(2);
  await expect(preview(page).locator(".math-pending")).toHaveCount(0);
  await page.evaluate(() => {
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    for (const e of d.querySelectorAll("p, svg")) (e as Element & { kept?: boolean }).kept = true;
  });
  await page.locator(".cm-line", { hasText: "Top." }).click({ position: { x: 2, y: 8 } });
  await page.keyboard.press("Home");
  await page.keyboard.insertText("![New](a.png)\n\n");
  await expect(refs).toContainText("Figure 2");
  expect(await refs.evaluate((p: Element & { kept?: boolean }) => [p.kept === true, ...Array.from(p.querySelectorAll("svg"), (s) => (s as Element & { kept?: boolean }).kept === true)])).toEqual([false, true, true]);
});

test("a note whose filter cannot be had is shown without it, and says so", async ({ page }, info) => {
  const name = docName(info, "xref-none");
  writeDoc(name, "---\nxref: true\n---\n\n![A](a.png){#fig:a}\n\nSee @fig:a.\n");
  let away = true;
  await page.route("**/assets/pandoc-xref-*.wasm", (r) => (away ? r.abort() : r.continue()));
  await page.goto(hrefOf(name));
  await expect(preview(page).locator("body > p")).toHaveText("See @fig:a.");
  await expect(page.locator("#notice")).toContainText("The preview is without pandoc-xref: it could not be loaded.");
  // it comes with the next key
  away = false;
  await page.locator(".cm-line", { hasText: "See" }).click();
  await page.keyboard.press("End");
  await page.keyboard.insertText(" Now.");
  await expect(preview(page).locator("body > p")).toHaveText(/See Figure\s1\. Now\./);
  await expect(page.locator("#notice")).not.toContainText("without pandoc-xref");
});

test("typing in a numbered note: each key shows, and it ends as the note opened anew", async ({ page }, info) => {
  const name = docName(info, `xref-typing${info.repeatEachIndex}`);
  const many = Array.from({ length: 300 }, (_, i) => `![Figure ${i}](a.png){#fig:f${i}}\n\nWords ${i}, see @fig:f${i}.^[Note ${i}.]\n`).join("\n");
  const text = `---\nxref: true\n---\n\nTyped\n\n${many}`;
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  const p = preview(page).locator("body > p");
  await expect(p.nth(300)).toContainText(/see Figure\s300\./);
  await page.locator(".cm-line", { hasText: "Typed" }).click();
  await page.keyboard.press("End");
  await page.keyboard.type(" word by word", { delay: 15 });
  await expect(p.first()).toHaveText("Typed word by word");
  // blocks and a footnote typed: every number follows
  // (Enter by itself: WebKit's insertText leaves out a line break in a line)
  for (const part of ["^[First.]", "![New](a.png)", "x"]) {
    if (part !== "^[First.]") for (let i = 0; i < 2; i++) await page.keyboard.press("Enter");
    await page.keyboard.insertText(part);
  }
  await expect(p.last()).toContainText(/see Figure\s301\.301/);
  await expect(preview(page).locator("#fn301")).toContainText("Note 299.");
  await expect(preview(page).locator("#fn1")).toContainText("First.");
  // what is there is what the note opened anew gives (but for the mark of
  // the cursor's block, which leaves an empty `class` where it was)
  const html = () =>
    page.evaluate(() => {
      const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
      return Array.from(d.body.children, (e) => e.outerHTML.replace(/^(<[^>]*?) class="(panda-here)?"/, "$1")).join("\n");
    });
  const typed = await html();
  await page.reload();
  await expect(preview(page).locator("#fn301")).toBeVisible();
  expect(await html()).toBe(typed);
  expect(await page.evaluate(() => (document.getElementById("preview") as HTMLIFrameElement).contentDocument!.querySelectorAll("figcaption").length)).toBe(301);
});

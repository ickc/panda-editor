// Numbers and cross-references in the preview (DESIGN, "Cross-references"):
// the core sends no number, the page counts (pandoc-xref's xref.js) and MathJax numbers
// the equations; a reference reads as pandoc-xref writes it, and follows
// what is typed; no block is made again for its number.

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

test("numbers and references are the page's to count", async ({ page }, info) => {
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
  expect(made).toEqual(["figure"]);
  await page.keyboard.insertText("# New\n\n");
  await expect.poll(first).toBe(
    refs("1.1", "2.1").replace("; 1.1;", "; 2.1;").replace("Equation (1.1)", "Equation (2.1)").replace("(1.2)", "(2.2)").replace("(1.4)", "(2.4)").replace("; (1.1)", "; (2.1)").replace("Theorem 1.1", "Theorem 2.1").replace("Section 1", "Section 2"),
  );
});

test("a reference goes to what it names", async ({ page }, info) => {
  const name = docName(info, "xref-link");
  const text = `${head}See @fig:far.\n\n${"Many words. ".repeat(1500)}\n\n![Far](a.png){#fig:far}\n`;
  writeDoc(name, text);
  await page.goto(hrefOf(name));
  const f = preview(page);
  await expect(f.locator("#fig\\:far")).not.toBeInViewport();
  await f.locator(".xref-to summary").click();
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
  const itself = async () => (await shown(page, "h1"))[2];
  expect(await itself()).toBe("Itself: Itself: @sec:self");
  // the formula is drawn in the copy too, and the note is not copied
  const copy = preview(page).locator(".xref-found .xref-is .xref-to[data-xref-to='sec:no']").first();
  await expect(copy.locator(".math svg")).toHaveCount(1);
  await expect(copy.locator(".math-pending, .footnote-ref, details details, [id^='fnref']")).toHaveCount(0);
  await expect(copy.locator("em")).toHaveText("to");
  // typed in the heading
  await page.locator(".cm-line", { hasText: "# Thanks" }).click({ position: { x: 8, y: 8 } });
  await page.keyboard.press("Home");
  for (let i = 0; i < "# Thanks".length; i++) await page.keyboard.press("ArrowRight");
  await page.keyboard.insertText(" too");
  await expect.poll(first).toBe(all(title(" too")));
  // one that refers to itself does not grow
  expect(await itself()).toBe("Itself: Itself: @sec:self");
  await expect(copy.locator(".math svg")).toHaveCount(1);
  // a reference with a capital goes to the figure
  const f = preview(page);
  await f.locator("body > p").last().locator(".xref-to summary").click();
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

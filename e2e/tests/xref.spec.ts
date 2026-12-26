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

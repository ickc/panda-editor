// The preview shows pandoc's rendering (pandadown's HTML), updates in
// place, and shows the library's images. The time from a key to the
// preview's update is recorded (an annotation), not yet asserted.

import { expect } from "@playwright/test";

import { docName, openDoc, preview, test, toEnd, writeDoc } from "./helpers";

const doc = `# A heading here

::: note
Inside a div.
:::

| Left | Right |
|------|------:|
| a    |     1 |

A footnote.[^n] And math: $x^2$.

[^n]: The note.

![a dot](../notes/dot.svg)

Typing: `;

test("pandoc's HTML, updated in place", async ({ page }, info) => {
  const name = docName(info, "render");
  writeDoc(name, doc);
  await openDoc(page, name, doc);
  const f = preview(page);
  await expect(f.locator("h1#a-heading-here")).toHaveText("A heading here");
  await expect(f.locator("div.note > p")).toHaveText("Inside a div.");
  await expect(f.locator("table th")).toHaveText(["Left", "Right"]);
  await expect(f.locator("table td")).toHaveText(["a", "1"]);
  await expect(f.locator("a.footnote-ref")).toHaveCount(1);
  await expect(f.locator("section.footnotes li")).toContainText("The note.");
  // typeset by the page (MathJax's SVG) into the frame
  await expect(f.locator("span.math.inline mjx-container svg")).toHaveCount(1);
  // a library's image, relative to the document's folder
  const img = f.locator("img[alt='a dot']");
  await expect(img).toHaveAttribute("src", new URL("/library/notes/dot.svg", page.url()).href);
  await expect.poll(() => img.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBeGreaterThan(0);

  // In place: the heading's node survives an edit further down.
  await page.evaluate(() => {
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    (d.querySelector("h1") as HTMLElement & { marked?: boolean }).marked = true;
  });

  // The time from each key to the preview's update, measured in the page:
  // the key's event time, and the moment the frame's body changes to show
  // it.
  await page.evaluate(() => {
    const w = window as unknown as { probe: { key: number; times: number[]; want: string } };
    w.probe = { key: 0, times: [], want: "" };
    document.addEventListener("keydown", (e) => (w.probe.key = e.timeStamp), true);
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    new MutationObserver(() => {
      const p = w.probe;
      if (p.want && d.body.textContent?.includes(p.want)) {
        p.times.push(performance.now() - p.key);
        p.want = "";
      }
    }).observe(d.body, { childList: true, subtree: true, characterData: true });
  });
  await toEnd(page);
  let typed = "Typing: ";
  for (const c of "abcdefghijkl") {
    typed += c;
    await page.evaluate((want) => {
      (window as unknown as { probe: { want: string } }).probe.want = want;
    }, typed);
    await page.keyboard.type(c);
    await expect(f.locator("p", { hasText: "Typing:" })).toHaveText(typed);
  }
  const times = await page.evaluate(
    () => (window as unknown as { probe: { times: number[] } }).probe.times,
  );
  expect(times).toHaveLength(12);
  const sorted = [...times].sort((a, b) => a - b);
  info.annotations.push({
    type: "key-to-preview-ms",
    description: JSON.stringify({
      median: Math.round(sorted[6]!),
      max: Math.round(sorted[11]!),
      all: times.map(Math.round),
    }),
  });

  const kept = await page.evaluate(() => {
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    return (d.querySelector("h1") as HTMLElement & { marked?: boolean }).marked === true;
  });
  expect(kept).toBe(true);

  // a new block appears
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await page.keyboard.type("## Added");
  await expect(f.locator("h2#added")).toHaveText("Added");
});

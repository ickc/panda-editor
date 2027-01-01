// A note's included files and CSV tables in the preview (DESIGN, "Included
// files and CSV tables"): shown in place, shown again when the file
// changes, and read again at Refresh Preview.

import { expect } from "@playwright/test";

import { docName, openDoc, preview, test, toEnd, writeDoc } from "./helpers";

test("a CSV file's table and a file's text, and their changes", async ({ page }, info) => {
  const csv = docName(info, "included").replace(/\.md$/, ".csv");
  const part = docName(info, "included-part");
  const name = docName(info, "included-note");
  const file = (n: string) => n.replace(/^.*\//, "");
  writeDoc(csv, "City,Height\nA,12\nB,7\n");
  writeDoc(part, `# Part\n\n::: {include="${file(csv)}"}\n:::\n`);
  const doc = `\`\`\` {.csv-table include="${file(csv)}" header-cols=1}\n\`\`\`\n\n::: {include="${file(part)}"}\n:::\n\n\`\`\` {include="none.txt"}\n\`\`\`\n\nTyping: `;
  writeDoc(name, doc);
  await openDoc(page, name, doc);
  const f = preview(page);
  await expect(f.locator("table")).toHaveCount(2);
  await expect(f.locator("table").first().locator("tbody th")).toHaveText(["A", "B"]);
  await expect(f.locator("h1")).toHaveText("Part");
  await expect(f.locator(".panda-not-included")).toHaveText("none.txt is not included: not found.");

  // typing goes on beside it
  await toEnd(page);
  await page.keyboard.type("on");
  await expect(f.locator("p", { hasText: "Typing:" })).toHaveText("Typing: on");
  await expect(f.locator("table")).toHaveCount(2);

  // the file changes: both tables, one of them in the included note
  writeDoc(csv, "City,Height\nA,12\nB,7\nC,31\n");
  await expect(f.locator("table").first().locator("tbody th")).toHaveText(["A", "B", "C"]);
  await expect(f.locator("table").nth(1).locator("tbody tr")).toHaveCount(3);
});

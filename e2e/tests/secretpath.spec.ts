// The page under a secret path in its own address, as the macOS
// application's window shows it (`http://127.0.0.1:PORT/SECRET/`; DESIGN,
// "The macOS application"): every address of the page relative to its
// own, so the socket, the preview's frame, the library's files and an image
// pasted all go under the secret, and typing reaches the disk. The same of a
// library of another computer (DESIGN, "A library over SSH"), whose page is
// under a secret path too.

import * as fs from "node:fs";
import * as path from "node:path";

import { expect } from "@playwright/test";

import { editorText, preview, test } from "./helpers";

for (const [title, base, library] of [
  ["the page works under a secret path", process.env.PANDA_SECRET_URL ?? "", process.env.PANDA_SECRET_LIBRARY ?? ""],
  ["the page works with a library over SSH", process.env.PANDA_REMOTE_URL ?? "", process.env.PANDA_REMOTE_LIBRARY ?? ""],
] as const) test(title, async ({ page }, info) => {
  test.skip(base === "", "no server under a secret path (scripts/e2e starts one)");
  const name = `t/${info.project.name}-secret.md`;
  const file = path.join(library, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, "# Under a secret\n\n![dot](dot.png)\n");
  const png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";
  fs.writeFileSync(path.join(path.dirname(file), "dot.png"), Buffer.from(png, "base64"));
  const refused: string[] = [];
  page.on("response", (r) => {
    if (r.status() === 404 && r.url().startsWith(new URL(base).origin)) refused.push(r.url());
  });
  await page.goto(base + "#" + name.split("/").map(encodeURIComponent).join("/"));
  await expect.poll(() => editorText(page), { message: "the editor's text" }).toBe("# Under a secret\n\n![dot](dot.png)\n");
  // the preview's frame, under the secret
  await expect(preview(page).locator("h1")).toHaveText("Under a secret");
  // typing reaches the file
  await page.locator(".cm-content").click();
  await page.keyboard.press("Control+End");
  await page.keyboard.type("typed");
  await expect
    .poll(() => fs.readFileSync(file, "utf8"), { message: "the file on disk" })
    .toBe("# Under a secret\n\n![dot](dot.png)\ntyped");
  // the preview's image is asked for under the secret
  const src = await preview(page).locator("img").first().getAttribute("src");
  expect(src ?? "").toContain(new URL(base).pathname + "library/");
  // nothing was asked for outside it
  expect(refused.filter((u) => !u.startsWith(base))).toEqual([]);
});

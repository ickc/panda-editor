// Images pasted or dropped into a note (images.ts; DESIGN, "Images pasted
// or dropped"): saved beside the note by the server, under a name it
// chooses, and their link written where they went, through the editor as
// typing is (so on disk with the note's next save); refused with a word
// why and nothing written; a paste of text and an image pastes the text.
//
// A test cannot reach the system's clipboard or drag a file from the
// desktop in every engine, so the events are made in the page: a paste
// event whose clipboard holds a file, a drop event whose data holds files,
// as a browser makes them. Which way each engine took is recorded in the
// test's annotations (`paste-event`, `drop-event`): "constructor" when the
// engine's own ClipboardEvent or DragEvent carried the data, "defined"
// when the data had to be put on a plain event. In Chromium the real
// clipboard is used as well (Ctrl-V after an image is written to it).

import * as fs from "node:fs";
import * as path from "node:path";

import { expect, type Page, type TestInfo } from "@playwright/test";

import { editorText, expectOnDisk, openDoc, preview, test, toEnd, library, writeDoc } from "./helpers";

/** A PNG of one pixel. */
const PNG = Buffer.from(
  "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==",
  "base64",
);
/** A GIF of one pixel. */
const GIF = Buffer.from("R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7", "base64");

/** A file to put in an event: its bytes, or `size` zero bytes. */
interface FileSpec {
  name: string;
  type: string;
  bytes: number[];
  size?: number;
}
const file = (name: string, type: string, bytes: Buffer | string): FileSpec => ({
  name,
  type,
  bytes: Array.from(Buffer.from(bytes)),
});

/** A paste event on the text whose clipboard holds `files` (and `text`,
 * when given); how the engine took it. */
async function paste(page: Page, info: TestInfo, files: FileSpec[], text = ""): Promise<string> {
  const how = await page.evaluate(
    ({ files, text }) => {
      const dt = new DataTransfer();
      for (const f of files) dt.items.add(new File([f.size !== undefined ? new Uint8Array(f.size) : new Uint8Array(f.bytes)], f.name, { type: f.type }));
      if (text !== "") dt.setData("text/plain", text);
      let e: Event | null = null;
      let how = "constructor";
      try {
        e = new ClipboardEvent("paste", { clipboardData: dt, bubbles: true, cancelable: true });
      } catch {
        e = null;
      }
      if (e === null || (e as ClipboardEvent).clipboardData?.items.length !== dt.items.length) {
        e = new Event("paste", { bubbles: true, cancelable: true });
        Object.defineProperty(e, "clipboardData", { value: dt });
        how = "defined";
      }
      document.querySelector(".cm-content")!.dispatchEvent(e);
      return how;
    },
    { files, text },
  );
  info.annotations.push({ type: "paste-event", description: how });
  return how;
}

/** A drop on the text, at the end of the line that holds `line`, of
 * `files`; how the engine took it. */
async function drop(page: Page, info: TestInfo, files: FileSpec[], line: string): Promise<string> {
  const box = (await page.locator(".cm-line", { hasText: line }).boundingBox())!;
  const how = await page.evaluate(
    ({ files, x, y }) => {
      const dt = new DataTransfer();
      for (const f of files) dt.items.add(new File([f.size !== undefined ? new Uint8Array(f.size) : new Uint8Array(f.bytes)], f.name, { type: f.type }));
      const init = { bubbles: true, cancelable: true, clientX: x, clientY: y };
      let e: Event | null = null;
      let how = "constructor";
      try {
        e = new DragEvent("drop", { ...init, dataTransfer: dt });
      } catch {
        e = null;
      }
      if (e === null || (e as DragEvent).dataTransfer?.files.length !== dt.files.length) {
        e = new MouseEvent("drop", init);
        Object.defineProperty(e, "dataTransfer", { value: dt });
        how = "defined";
      }
      document.querySelector(".cm-content")!.dispatchEvent(e);
      return how;
    },
    { files, x: box.x + box.width - 2, y: box.y + box.height / 2 },
  );
  info.annotations.push({ type: "drop-event", description: how });
  return how;
}

/** Puts the cursor at the end of the line that holds `text`. */
async function endOf(page: Page, text: string): Promise<void> {
  await page.locator(".cm-line", { hasText: text }).click();
  await page.keyboard.press("End");
}

/** This test's folder, made anew. */
function folder(info: TestInfo, stem: string): string {
  return `t/${info.project.name}-${stem}${"x".repeat(info.repeatEachIndex)}-img`;
}

/** The files of a folder of the library, but the notes. */
function imagesIn(dir: string): string[] {
  const at = path.join(library, dir);
  return fs.existsSync(at) ? fs.readdirSync(at).filter((n) => !n.endsWith(".md") && !n.startsWith(".")).sort() : [];
}

test("an image pasted is saved beside the note and its link written at the cursor", async ({ page }, info) => {
  const dir = folder(info, "paste");
  const note = `${dir}/note.md`;
  writeDoc(note, "Before.\n\nAfter.\n");
  await openDoc(page, note, "Before.\n\nAfter.\n");
  await endOf(page, "Before.");
  await page.keyboard.press("Enter");
  await page.keyboard.press("Enter");
  await paste(page, info, [file("image.png", "image/png", PNG)]);
  // named by the time, beside the note
  await expect.poll(() => imagesIn(dir)).toHaveLength(1);
  const [name] = imagesIn(dir);
  expect(name).toMatch(/^image-\d{8}-\d{6}\.png$/);
  expect(fs.readFileSync(path.join(library, dir, name!))).toEqual(PNG);
  const want = `Before.\n\n![](${name})\n\nAfter.\n`;
  await expect.poll(() => editorText(page)).toBe(want);
  // the note is saved with it, as with typing
  await expectOnDisk(note, want);
  // the preview shows the image, loaded from the library
  await expect
    .poll(() => preview(page).locator(`img[src$="${name}"]`).evaluate((i: HTMLImageElement) => i.naturalWidth))
    .toBe(1);
  await expect(page.locator("#notice")).toBeHidden();
});

test("files dropped on the text: the images beside the note, by their names, at the drop", async ({ page }, info) => {
  const dir = folder(info, "drop");
  const note = `${dir}/sub/note.md`;
  writeDoc(note, "First line.\nSecond line.\n");
  writeDoc(`${dir}/sub/My photo.png`, "taken");
  await openDoc(page, note, "First line.\nSecond line.\n");
  await drop(
    page,
    info,
    [file("My photo.png", "image/png", PNG), file("dot.gif", "image/gif", GIF), file("notes.txt", "text/plain", "plain text")],
    "First line.",
  );
  // never over a file there: the next name; the extension from the bytes
  await expect.poll(() => imagesIn(`${dir}/sub`)).toEqual(["My photo-2.png", "My photo.png", "dot.gif"]);
  expect(fs.readFileSync(path.join(library, dir, "sub/My photo.png"), "utf8")).toBe("taken");
  await expect.poll(() => editorText(page)).toBe("First line.![](<My photo-2.png>)\n\n![](dot.gif)\nSecond line.\n");
  await expect(page.locator("#notice")).toContainText("A file that is not an image was left out");
  await expectOnDisk(note, "First line.![](<My photo-2.png>)\n\n![](dot.gif)\nSecond line.\n");
  // the link written leads to the image, as the preview reads it
  await expect
    .poll(() => preview(page).locator('img[src$="My%20photo-2.png"]').evaluate((i: HTMLImageElement) => i.naturalWidth))
    .toBe(1);
});

test("a paste of text with an image pastes the text, and nothing is saved", async ({ page }, info) => {
  const dir = folder(info, "both");
  const note = `${dir}/note.md`;
  writeDoc(note, "x\n");
  await openDoc(page, note, "x\n");
  await toEnd(page);
  await paste(page, info, [file("image.png", "image/png", PNG)], "pasted words");
  await expect.poll(() => editorText(page)).toBe("x\npasted words");
  await expectOnDisk(note, "x\npasted words");
  expect(imagesIn(dir)).toEqual([]);
});

test("what is not an image taken is refused, with a word why, and no link is written", async ({ page }, info) => {
  const dir = folder(info, "refused");
  const note = `${dir}/note.md`;
  writeDoc(note, "x\n");
  await openDoc(page, note, "x\n");
  await toEnd(page);
  // says it is a PNG; its bytes are a page's
  await paste(page, info, [file("image.png", "image/png", "<html><script>alert(1)</script>")]);
  await expect(page.locator("#notice")).toContainText("the image was not added: this is not an image Panda takes");
  // an iPhone's photo
  const heic = Buffer.concat([Buffer.from([0, 0, 0, 0x18]), Buffer.from("ftypheic\0\0\0\0mif1heic")]);
  await drop(page, info, [file("IMG_0001.HEIC", "image/heic", heic)], "x");
  await expect(page.locator("#notice")).toContainText("IMG_0001.HEIC was not added: a HEIC photo");
  // an SVG
  await drop(page, info, [file("logo.svg", "image/svg+xml", "<svg xmlns='http://www.w3.org/2000/svg'/>")], "x");
  await expect(page.locator("#notice")).toContainText("logo.svg was not added: an SVG image is not taken");
  // over the limit: refused by the page before it is sent
  await paste(page, info, [{ name: "big.png", type: "image/png", bytes: [], size: 20_000_001 }]);
  await expect(page.locator("#notice")).toContainText("larger than 20 MB");
  expect(await editorText(page)).toBe("x\n");
  expect(imagesIn(dir)).toEqual([]);
  await expectOnDisk(note, "x\n");
});

test("at a phone's width, a pasted image is added as on a wide screen", async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 760 });
  const dir = folder(info, "phone");
  const note = `${dir}/note.md`;
  writeDoc(note, "On the go.\n");
  await openDoc(page, note, "On the go.\n");
  await endOf(page, "On the go.");
  await page.keyboard.type(" ");
  await paste(page, info, [file("image.jpeg", "image/jpeg", Buffer.from([0xff, 0xd8, 0xff, 0xe0, 0, 0x10]))]);
  await expect.poll(() => imagesIn(dir)).toHaveLength(1);
  const [name] = imagesIn(dir);
  expect(name).toMatch(/\.jpg$/);
  await expect.poll(() => editorText(page)).toBe(`On the go. ![](${name})\n`);
  await expect(page.locator("#notice")).toBeHidden();
});

test("an image on the real clipboard, pasted with the keyboard (Chromium)", async ({ page, context, browserName }, info) => {
  test.skip(browserName !== "chromium", "only Chromium lets a test write an image to the clipboard");
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  const dir = folder(info, "clipboard");
  const note = `${dir}/note.md`;
  writeDoc(note, "x\n");
  await openDoc(page, note, "x\n");
  await endOf(page, "x");
  await page.evaluate(async (bytes) => {
    const blob = new Blob([new Uint8Array(bytes)], { type: "image/png" });
    await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
  }, Array.from(PNG));
  await page.keyboard.press("Control+V");
  await expect.poll(() => imagesIn(dir)).toHaveLength(1);
  const [name] = imagesIn(dir);
  await expect.poll(() => editorText(page)).toBe(`x![](${name})\n`);
  info.annotations.push({ type: "paste-event", description: "real clipboard" });
});

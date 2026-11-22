// The time from a key to the core's acknowledgement of it (the answer
// `accepted` to its `push`) and to the preview showing it, in a short
// plain document. Recorded (annotations), not asserted: the journal of
// integrity rule 3 sits between the key and the acknowledgement, and these
// show what it costs.

import { expect, test } from "@playwright/test";

import { docName, openDoc, preview, summary, toEnd, writeDoc } from "./helpers";

test("a key to its acknowledgement and to the preview", async ({ page }, info) => {
  // Every answer `accepted: true` the page receives, with its time, seen
  // through the page's own WebSocket (wrapped before the page's code runs).
  await page.addInitScript(() => {
    const w = window as unknown as { acks: number[] };
    w.acks = [];
    const Native = window.WebSocket;
    window.WebSocket = class extends Native {
      constructor(url: string | URL, protocols?: string | string[]) {
        super(url, protocols);
        this.addEventListener("message", (m: MessageEvent) => {
          if (typeof m.data === "string" && m.data.includes('"accepted":true')) w.acks.push(performance.now());
        });
      }
    };
  });
  const name = docName(info, "timing");
  writeDoc(name, "# Timing\n\nTyped: ");
  await openDoc(page, name, "# Timing\n\nTyped: ");
  await page.evaluate(() => {
    const w = window as unknown as { probe: { key: number; shown: number; want: string } };
    w.probe = { key: 0, shown: 0, want: "" };
    document.addEventListener("keydown", (e) => (w.probe.key = e.timeStamp), true);
    const d = (document.getElementById("preview") as HTMLIFrameElement).contentDocument!;
    new MutationObserver(() => {
      const p = w.probe;
      if (p.want && d.body.textContent?.includes(p.want)) {
        p.shown = performance.now();
        p.want = "";
      }
    }).observe(d.body, { childList: true, subtree: true, characterData: true });
  });
  await toEnd(page);
  const f = preview(page);
  const toAck: number[] = [];
  const toPreview: number[] = [];
  let typed = "Typed: ";
  for (const c of "abcdefghijklmnop") {
    typed += c;
    await page.evaluate((want) => {
      const w = window as unknown as { probe: { want: string; shown: number } };
      w.probe.want = want;
      w.probe.shown = 0;
    }, typed);
    await page.keyboard.type(c);
    await expect(f.locator("p", { hasText: "Typed:" })).toHaveText(typed);
    const t = await page.evaluate(async () => {
      const w = window as unknown as { acks: number[]; probe: { key: number; shown: number } };
      // the acknowledgement of this key's push (the first after the key)
      for (let i = 0; i < 200; i++) {
        const ack = w.acks.find((a) => a >= w.probe.key);
        if (ack !== undefined && w.probe.shown > 0) return { ack: ack - w.probe.key, shown: w.probe.shown - w.probe.key };
        await new Promise((r) => setTimeout(r, 10));
      }
      return null;
    });
    expect(t).not.toBeNull();
    toAck.push(t!.ack);
    toPreview.push(t!.shown);
  }
  info.annotations.push({ type: "key-to-ack-ms", description: summary(toAck) });
  info.annotations.push({ type: "key-to-preview-plain-ms", description: summary(toPreview) });
});

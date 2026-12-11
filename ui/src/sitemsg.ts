// What the Site view's sealed frame may say to the page (DESIGN, "The Site
// view", "The frame's messages"), checked as hostile: the frame runs the
// site's own scripts beside Panda's (ui/frame/site.js), and any of them can
// post anything. A message is taken only from the frame's own window, with
// the opaque origin a sandbox without `allow-same-origin` gives ("null"),
// in one of four shapes, each field of its type and within its size;
// anything else is dropped without a word. The page's task (not built yet)
// calls these; they hold no state.

/** At most this many headings are taken from one message. */
export const MAX_HEADINGS = 5000;
/** A link's address: at most this long. */
export const MAX_HREF = 8192;
/** A heading's id: at most this long. */
const MAX_ID = 1024;

export type FrameMessage =
  | { panda: "ready" }
  | { panda: "shown"; version: number }
  | { panda: "headings"; at: Array<[string, number]> }
  | { panda: "link"; href: string };

/** The message an event carries, if it is one of the frame's shapes and
 * came from `frame` (its `contentWindow`), else null. */
export function frameMessage(
  e: { source: unknown; origin: string; data: unknown },
  frame: unknown,
): FrameMessage | null {
  if (frame === null || frame === undefined || e.source !== frame || e.origin !== "null") return null;
  const m = e.data;
  if (m === null || typeof m !== "object" || Array.isArray(m)) return null;
  const o = m as Record<string, unknown>;
  switch (o["panda"]) {
    case "ready":
      return { panda: "ready" };
    case "shown": {
      const v = o["version"];
      return Number.isSafeInteger(v) && (v as number) >= 0 ? { panda: "shown", version: v as number } : null;
    }
    case "headings": {
      const at = o["at"];
      if (!Array.isArray(at) || at.length > MAX_HEADINGS) return null;
      const out: Array<[string, number]> = [];
      for (const h of at) {
        if (!Array.isArray(h) || h.length !== 2) return null;
        const [id, y] = h as [unknown, unknown];
        if (typeof id !== "string" || id.length === 0 || id.length > MAX_ID) return null;
        if (typeof y !== "number" || !Number.isFinite(y) || y < 0) return null;
        out.push([id, y]);
      }
      return { panda: "headings", at: out };
    }
    case "link": {
      const href = o["href"];
      return typeof href === "string" && href.length > 0 && href.length <= MAX_HREF ? { panda: "link", href } : null;
    }
    default:
      return null;
  }
}

/** Where a link the frame reports leads: a page of the site (`url` from
 * the site's root, for the server's `site-link`, which names its note),
 * another site's page (`tab`: opened as the preview's are, `openTab`), or
 * nowhere (a scheme of neither: `javascript:`, `data:`, `file:`, …).
 * `frameRoot` is the frame's site root, absolute (`http://HOST/site/CAP/`):
 * the frame's address, made from the server's `frame` field. A link was
 * followed only on a person's click: the caller asks
 * `navigator.userActivation.isActive` too where the browser has it. */
export function linkTarget(href: string, frameRoot: string): { site: string } | { tab: string } | null {
  let url: URL;
  let root: URL;
  try {
    url = new URL(href);
    root = new URL(frameRoot);
  } catch {
    return null;
  }
  if (url.origin === root.origin) {
    // the site's own address: its path under the root, as written (the
    // server reads it as an address of the site and checks it)
    if (!url.pathname.startsWith(root.pathname) || url.username !== "" || url.password !== "") return null;
    return { site: url.pathname.slice(root.pathname.length) + url.search + url.hash };
  }
  if (url.protocol === "https:" || url.protocol === "http:" || url.protocol === "mailto:") return { tab: url.href };
  return null;
}

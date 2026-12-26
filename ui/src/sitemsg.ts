// What the Site view's sealed frame may say to the page (DESIGN, "The Site
// view", "The frame's messages"), checked as hostile: the frame runs the
// site's own scripts beside Panda's (ui/frame/site.js), and any of them can
// post anything. A message is taken only from the frame's own window, with
// the opaque origin a sandbox without `allow-same-origin` gives ("null"),
// in one of six shapes, each field of its type and within its size;
// anything else is dropped without a word. siteview.ts calls these; they
// hold no state.

/** At most this many headings are taken from one message. */
export const MAX_HEADINGS = 5000;
/** A link's address: at most this long. */
export const MAX_HREF = 8192;
/** A heading's id: at most this long. */
const MAX_ID = 1024;
/** A place in the frame, in pixels: at most this far (a page of 32 MB
 * is not taller). */
const MAX_Y = 1e8;

export type FrameMessage =
  | { panda: "ready" }
  | { panda: "shown"; version: number; full: boolean }
  | { panda: "headings"; at: Array<[string, number]> }
  | { panda: "scrolled"; y: number }
  | { panda: "heading"; id: string; y: number }
  | { panda: "link"; href: string };

const isId = (id: unknown): id is string => typeof id === "string" && id.length > 0 && id.length <= MAX_ID;
const isY = (y: unknown, low: number): y is number => typeof y === "number" && Number.isFinite(y) && y >= low && y <= MAX_Y;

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
      const full = o["full"];
      if (full !== undefined && typeof full !== "boolean") return null;
      return Number.isSafeInteger(v) && (v as number) >= 0 ? { panda: "shown", version: v as number, full: full === true } : null;
    }
    case "headings": {
      const at = o["at"];
      if (!Array.isArray(at) || at.length > MAX_HEADINGS) return null;
      const out: Array<[string, number]> = [];
      for (const h of at) {
        if (!Array.isArray(h) || h.length !== 2) return null;
        const [id, y] = h as [unknown, unknown];
        if (!isId(id) || !isY(y, 0)) return null;
        out.push([id, y]);
      }
      return { panda: "headings", at: out };
    }
    case "scrolled": {
      const y = o["y"];
      return isY(y, 0) ? { panda: "scrolled", y } : null;
    }
    case "heading": {
      const id = o["id"];
      const y = o["y"];
      return isId(id) && isY(y, -MAX_Y) ? { panda: "heading", id, y } : null;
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

/** The head of a page's HTML (from its start to the end of its `<head>`,
 * case aside), or null when it has none to be found in its first 256 KB:
 * two pages with the same head can be put in by their blocks; another
 * head is a load. */
export function headOf(html: string): string | null {
  const start = html.slice(0, 256 << 10);
  const end = start.toLowerCase().indexOf("</head");
  return end < 0 ? null : start.slice(0, end);
}

/** Pandoc's identifier for a heading's words, as its manual describes
 * `auto_identifiers` (no code of pandoc's read): formatting, links and
 * notes gone (the words are the reader's own stringify already), every
 * character but letters, digits, `_`, `-` and `.` removed, spaces and
 * line breaks made hyphens, lower case, everything before the first
 * letter removed, `section` when nothing is left. */
export function autoId(words: string): string {
  let out = "";
  for (const c of words.toLowerCase()) {
    if (/\s/u.test(c)) out += "-";
    else if (/[\p{L}\p{N}_.-]/u.test(c)) out += c;
  }
  const first = out.search(/\p{L}/u);
  return first < 0 ? "section" : out.slice(first);
}

/** The ids of a note's headings, in order: the one written in its
 * attributes (`{#id}`, `{.class #id}`), else pandoc's for its words, made
 * unique as pandoc's manual says (`-1`, `-2`, … after the first of a
 * name). `lines` are the headings' first lines, `words` their words. */
export function headingIds(lines: readonly string[], words: readonly string[]): string[] {
  const used = new Set<string>();
  const out: string[] = [];
  for (let i = 0; i < lines.length; i++) {
    const given = /\{[^{}]*?#([^\s{}#]+)[^{}]*\}\s*$/u.exec(lines[i] ?? "");
    let id = given !== null ? given[1]! : autoId(words[i] ?? "");
    if (given === null && used.has(id)) {
      let n = 1;
      while (used.has(`${id}-${n}`)) n++;
      id = `${id}-${n}`;
    }
    used.add(id);
    out.push(id);
  }
  return out;
}

/** Whether `frame` is where a Site view's frame loads pages from: never
 * another address of the server's, whatever a server says (a library of
 * another computer's is not trusted with this one's page). */
export const isSiteFrame = (frame: string): boolean => /^\/site\/[0-9A-Za-z_-]+\/$/.test(frame);

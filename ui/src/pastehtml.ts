// HTML pasted, as Markdown (DESIGN, "HTML pasted as Markdown"):
// the one function `htmlToMarkdown`, HTML in and
// Panda's Markdown out, and nothing else of Turndown leaves this module;
// its tests are ui/tests/pastehtml.test.mjs. Safety is exact; fidelity is
// "largely preserved": a paste is edited afterwards.
//
// Turndown only converts: it is not a sanitiser (its unconfigured output
// keeps `javascript:` links, `data:` images and the text `&lt;script&gt;`
// as a tag: its issue 395). What makes the result safe is ours, here:
// - the HTML is parsed by the caller into an inert document (the page's
//   `DOMParser`: no script of it runs, nothing of it is fetched, no
//   handler fires; it is never put in the page);
// - what is not text is taken out with its content before Turndown sees
//   it (scripts, styles, frames, objects, form controls, media, SVG,
//   MathML, comments, hidden elements);
// - every rule that writes something is ours or checked: text is escaped
//   so that it stays text (`escapeText`), an address is written only for
//   `http:`, `https:` and `mailto:` and so that it cannot end its link
//   early (`destination`), a code block's fence is longer than any run of
//   backticks in it and its language is a plain word, a table never falls
//   back to HTML (a table that cannot be a pipe table is flattened first);
// - the result is Markdown only: no rule writes HTML.
//
// Two sources are mended first: Google Docs (everything in one
// `<b style="font-weight:normal">`, bold and italic as styled spans) and a
// code editor's copy (VS Code's: lines of coloured spans in a
// `white-space: pre` box), which pastes as its plain text (null).

import TurndownService from "turndown";
import { strikethrough, tables, taskListItems } from "@joplin/turndown-plugin-gfm";

// (only a type: Node runs this file alone in its tests)
import type { Indent } from "./lists";

/** Parses HTML into a document that runs and fetches nothing (the page's
 * `DOMParser`; a test's parser in Node). */
export type ParseHtml = (html: string) => Document;

/** Elements taken out with everything in them: not text, or text that is
 * not what the person saw (a script's, a style's, a form's controls). */
const DROPPED = new Set([
  "SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "IFRAME", "FRAME", "FRAMESET", "OBJECT", "EMBED", "APPLET", "PARAM",
  "INPUT", "BUTTON", "SELECT", "OPTION", "OPTGROUP", "DATALIST", "TEXTAREA", "OUTPUT", "PROGRESS", "METER",
  "AUDIO", "VIDEO", "SOURCE", "TRACK", "PICTURE", "CANVAS", "MAP", "AREA", "SVG", "MATH",
  "HEAD", "TITLE", "META", "LINK", "BASE", "XML", "DIALOG", "SLOT",
]);

/** The most converted, past which the plain text is pasted and it is said:
 * elements, and characters of text. They are what a conversion's time goes
 * by; the clipboard's own length is not, as a browser writes every style of
 * every element into what it copies, and a table of 360 rows can be 5
 * million characters (DESIGN, "HTML pasted as Markdown"). */
export const PASTE_ELEMENTS_MAX = 250_000;
export const PASTE_TEXT_MAX = 4_000_000;
/** And a table's columns times its rows, filled or not. */
const PASTE_PLACES_MAX = 10_000_000;

/** Thrown for a clipboard over those: `what` it has too much of. */
export class TooLarge extends Error {
  readonly what: string;
  constructor(what: string) {
    super(what);
    this.what = what;
  }
}

const millions = (n: number) => `${(n / 1e6).toFixed(2)} million`;

/** What makes a clipboard's HTML more than its plain text in a wrapper:
 * with none of these, the plain text is pasted. */
const FORMATTING = "a[href],img,b,strong,i,em,code,pre,h1,h2,h3,h4,h5,h6,ul,ol,table,blockquote,del,s,strike,hr";

/** The schemes an address is kept for (as `format.link` and the address
 * pasted over words: the web's and mail's). */
const SCHEMES = new Set(["http:", "https:", "mailto:"]);

/** A code block's language as an info string may hold it. */
const LANGUAGE = /(?:^|\s)(?:language|lang|highlight-source|highlight-text)-([A-Za-z0-9_+#.-]{1,40})(?:\s|$)/;

/** An emoji's name between colons, as pfm (commonmark_x) reads it. */
const EMOJI = /^:[A-Za-z0-9_+-]+:/;

/** Text escaped so that the reader reads it as the same text (pfm:
 * CommonMark's rules and pandoc's extensions), as paths.ts's
 * `escapeText` does for a link's text: a backslash, brackets, braces
 * (attributes), emphasis, code, strikeout and subscript, superscript and
 * a note's `^`, a highlight's `==`, a tag's or a comment's `<`, a
 * formula's `$` (not before a digit or a space, where pandoc opens none),
 * a citation's `@`, an entity's `&` and an emoji's `:` (`:smile:`); an
 * `_` or `@` inside a word is
 * left (no syntax there). Turndown's own escapes leave out `<` and `&`
 * (its issue 395) and pandoc's syntax. A text node may begin a line, so
 * what is special at a line's beginning is escaped at the node's too (a
 * backslash too many in a line is still the same text): a list's marker,
 * a heading's, a quote's, a setext line, a line block's `|`, a
 * definition's or a div's `:`, a title block's `%`. What ends the node
 * is escaped whatever it is (the next node may make it syntax: `&` and
 * `lt;`), and so is an `!` there (before a link: an image). */
export function escapeText(text: string): string {
  const word = (c: string | undefined) => c !== undefined && /[\p{L}\p{N}]/u.test(c);
  return text
    .replace(/[\\`*_[\]{}<$~^@&=|:]/g, (c: string, i: number) => {
      const next = text[i + 1];
      if (c === ":") return EMOJI.test(text.slice(i)) ? "\\:" : c;
      // (at the node's end the next node may make it syntax: escaped)
      if (next === undefined) return "\\" + c;
      if ((c === "_" || c === "@") && word(text[i - 1]) && word(next)) return c;
      if (c === "&" && !/^&(#[0-9]+|#[xX][0-9a-fA-F]+|[a-zA-Z][a-zA-Z0-9]*);/.test(text.slice(i))) return c;
      if (c === "=" && i > 0 && text[i - 1] !== "=" && next !== "=") return c;
      if (c === "<" && !/[A-Za-z/!?]/.test(next)) return c;
      if (c === "$" && /[\d\s]/.test(next)) return c;
      if (c === "|" && i > 0) return c;
      return "\\" + c;
    })
    .replace(/!$/, "\\!")
    .replace(/^([-+>%:]|#{1,6}(?=\s|$)|#(?=\.))/, "\\$1")
    .replace(/^(\d+)([.)])(?=\s|$)/, "$1\\$2");
}

/** The address of a link or an image as it is written between its
 * parentheses, or null when it is not kept: only an absolute address of
 * `schemes`, as the URL parser reads it (which drops the tabs, line breaks
 * and spaces `java\tscript:` hides behind; the HTML parser has decoded the
 * entities already). Its serialisation has no `"` and (but in a
 * `mailto:` address) no space, `<` or `>`; those and a backslash are
 * percent-encoded, a parenthesis and an entity's `&` escaped, so nothing
 * in it ends the link or begins a title or an entity. */
export function destination(raw: string | null, schemes: ReadonlySet<string> = SCHEMES): string | null {
  if (raw === null) return null;
  let url: URL;
  try {
    url = new URL(raw.trim());
  } catch {
    return null;
  }
  if (!schemes.has(url.protocol)) return null;
  return url.href
    .replace(/[\\<> ]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase())
    .replace(/[()]|&(?=#?[A-Za-z0-9]+;)/g, "\\$&");
}

/** Whether an image is a tracker or a spacer: 1 pixel or none. */
function tiny(img: Element): boolean {
  const side = (name: "width" | "height") => {
    const attr = img.getAttribute(name);
    const style = new RegExp(`(?:^|;)\\s*${name}\\s*:\\s*([\\d.]+)px`, "i").exec(img.getAttribute("style") ?? "")?.[1];
    const v = attr ?? style;
    return v !== undefined && v !== null && /^\s*[\d.]+\s*(px)?\s*$/.test(v) && parseFloat(v) <= 1;
  };
  return side("width") || side("height");
}

const styleOf = (el: Element) => (el.getAttribute("style") ?? "").toLowerCase();

/** The elements of `root` that `selector` matches, as a list (taken out
 * or moved as they are gone through). */
function all(root: Element, selector: string): Element[] {
  return Array.from(root.querySelectorAll(selector));
}

/** Whether `root` holds an element `selector` matches. (A test's DOM
 * answers undefined, not null, for none.) */
function has(root: Element, selector: string): boolean {
  return (root.querySelector(selector) ?? null) !== null;
}

/** `el` replaced by its children. */
function unwrap(el: Element): void {
  const parent = el.parentNode;
  if (parent === null) return;
  while (el.firstChild !== null) parent.insertBefore(el.firstChild, el);
  parent.removeChild(el);
}

/** `el`'s children moved into a new element `name` put in its place. */
function wrapChildren(el: Element, name: string): void {
  const doc = el.ownerDocument;
  const inner = doc.createElement(name);
  while (el.firstChild !== null) inner.appendChild(el.firstChild);
  el.appendChild(inner);
}

/** Whether a `<br>` ends its block (nothing but space after it there): it
 * would write a backslash at the end of a paragraph. */
function trailingBreak(br: Element): boolean {
  let node: Node | null = br;
  while (node !== null) {
    for (let next = node.nextSibling; next !== null; next = next.nextSibling) {
      if (next.nodeType === 3 && (next.textContent ?? "").trim() === "") continue;
      if (next.nodeType === 8) continue;
      return false;
    }
    const parent: Node | null = node.parentNode;
    if (parent === null || parent.nodeType !== 1 || BLOCKS.has((parent as Element).nodeName)) return true;
    node = parent;
  }
  return true;
}

const BLOCKS = new Set([
  "ADDRESS", "ARTICLE", "ASIDE", "BLOCKQUOTE", "BODY", "CENTER", "DD", "DIV", "DL", "DT", "FIELDSET", "FIGCAPTION", "FIGURE",
  "FOOTER", "FORM", "H1", "H2", "H3", "H4", "H5", "H6", "HEADER", "HGROUP", "HR", "HTML", "LI", "MAIN", "MENU", "NAV", "OL",
  "P", "PRE", "SECTION", "TABLE", "TBODY", "TD", "TFOOT", "TH", "THEAD", "TR", "UL",
]);

/** What a table may not hold to be a pipe table (one line a row). */
const NOT_IN_PIPE_TABLE = "ul,ol,h1,h2,h3,h4,h5,h6,hr,blockquote,pre,table";

/** The document mended and emptied of what is not text (above). Null
 * when the clipboard is a code editor's. */
function clean(doc: Document): Element | null {
  const body = doc.body;
  if (body === null) return null;
  const elements = body.getElementsByTagName("*").length;
  if (elements > PASTE_ELEMENTS_MAX) throw new TooLarge(`${millions(elements)} elements, more than the ${millions(PASTE_ELEMENTS_MAX)}`);
  const length = (body.textContent ?? "").length;
  if (length > PASTE_TEXT_MAX) throw new TooLarge(`${millions(length)} characters of text, more than the ${millions(PASTE_TEXT_MAX)}`);
  // a code editor's copy (VS Code's and the like): one box of lines in
  // `white-space: pre`, coloured spans: its plain text
  const top = Array.from(body.children).filter((e) => e.nodeName !== "META" && e.nodeName !== "STYLE" && !(e.nodeName === "BR" && e.classList.contains("Apple-interchange-newline")));
  if (top.length === 1 && top[0]!.nodeName === "DIV" && /white-space\s*:\s*pre\b/.test(styleOf(top[0]!)) && !has(top[0]!, FORMATTING)) return null;
  // comments and processing instructions
  const walker = doc.createTreeWalker(body, 128 /* SHOW_COMMENT */);
  const comments: Node[] = [];
  for (let n = walker.nextNode(); n !== null; n = walker.nextNode()) comments.push(n);
  for (const c of comments) c.parentNode?.removeChild(c);
  // what is not text, and what is hidden
  for (const el of all(body, "*")) {
    if (!body.contains(el)) continue;
    const name = el.nodeName.toUpperCase();
    const keepBox = name === "INPUT" && (el.getAttribute("type") ?? "").toLowerCase() === "checkbox" && (el.closest("li") ?? null) !== null;
    if ((DROPPED.has(name) && !keepBox) || el.hasAttribute("hidden") || /display\s*:\s*none/.test(styleOf(el)) || /mso-list\s*:\s*ignore/.test(styleOf(el))) {
      el.parentNode?.removeChild(el);
    }
  }
  // Safari's spaces between elements, kept as no-break spaces so that
  // they survive its copy: spaces
  const texts = doc.createTreeWalker(body, 4 /* SHOW_TEXT */);
  for (let n = texts.nextNode(); n !== null; n = texts.nextNode()) if (n.nodeValue === "\u00a0") n.nodeValue = " ";
  // Safari's last line break of a copy
  for (const br of all(body, "br.Apple-interchange-newline")) br.parentNode?.removeChild(br);
  // Google Docs: the one bold that holds it all is none; its spans say
  // bold, italic and struck out by their style
  const docs = has(body, '[id^="docs-internal-guid"]');
  for (const b of all(body, 'b[id^="docs-internal-guid"]')) unwrap(b);
  if (docs) {
    for (const span of all(body, "span[style]")) {
      const s = styleOf(span);
      const weight = /font-weight\s*:\s*(\d+|bold)/.exec(s)?.[1];
      if (weight !== undefined && (weight === "bold" || Number(weight) >= 600)) wrapChildren(span, "strong");
      if (/font-style\s*:\s*italic/.test(s)) wrapChildren(span, "em");
      if (s.split(";").some((d) => /^\s*text-decoration/.test(d) && d.includes("line-through"))) wrapChildren(span, "del");
    }
  }
  // a line break in a code block is a line's end
  for (const br of all(body, "pre br")) br.parentNode?.replaceChild(doc.createTextNode("\n"), br);
  // a line break that ends its block writes nothing
  for (const br of all(body, "br")) if (trailingBreak(br)) br.parentNode?.removeChild(br);
  // a cell over several columns: that many cells, the others empty (the
  // plugin would write a delimiter row the reader takes for none), at most
  // as many as the widest row has (and the cells added count as elements)
  let added = 0;
  let places = 0;
  for (const table of all(body, "table")) {
    const rows = all(table, "tr");
    const widest = rows.reduce((w, tr) => Math.max(w, tr.children.length), 1);
    // (the plugin goes through every row for each column's alignment)
    places += widest * rows.length;
    if (places > PASTE_PLACES_MAX) throw new TooLarge(`a table of ${widest} columns and ${rows.length} rows, more than`);
    for (const cell of all(table, "td[colspan],th[colspan]")) {
      const span = Math.min(parseInt(cell.getAttribute("colspan") ?? "1", 10) || 1, widest);
      cell.removeAttribute("colspan");
      added += span - 1;
      if (elements + added > PASTE_ELEMENTS_MAX) throw new TooLarge(`more than ${millions(PASTE_ELEMENTS_MAX)} cells, the most`);
      for (let i = 1; i < span; i++) cell.parentNode?.insertBefore(doc.createElement(cell.nodeName.toLowerCase()), cell.nextSibling);
    }
  }
  // a table's head is one row: the others of a `<thead>` go to its body
  // (the plugin would write a delimiter row after each)
  for (const head of all(body, "thead")) {
    const rows = Array.from(head.children).filter((r) => r.nodeName === "TR");
    if (rows.length < 2) continue;
    const rest = doc.createElement("tbody");
    for (const r of rows.slice(1)) rest.appendChild(r);
    head.parentNode?.insertBefore(rest, head.nextSibling);
  }
  // a table's caption: a paragraph before it (the plugin would write it
  // unescaped)
  for (const caption of all(body, "caption")) {
    const table = caption.closest("table") ?? null;
    const p = doc.createElement("p");
    while (caption.firstChild !== null) p.appendChild(caption.firstChild);
    caption.parentNode?.removeChild(caption);
    table?.parentNode?.insertBefore(p, table);
  }
  // a table that cannot be a pipe table (lists, headings, code or a
  // table in a cell; the plugin would keep it as HTML): its cells as
  // blocks, in order (innermost tables first)
  for (const table of all(body, "table").reverse()) {
    if (!has(table, NOT_IN_PIPE_TABLE)) continue;
    const box = doc.createElement("div");
    for (const cell of all(table, "td,th")) {
      if ((cell.closest("table") ?? null) !== table) continue;
      const d = doc.createElement("div");
      while (cell.firstChild !== null) d.appendChild(cell.firstChild);
      box.appendChild(d);
    }
    table.parentNode?.replaceChild(box, table);
  }
  return body;
}

/** A list item's later lines' indentation under a marker `width` wide:
 * a level (the person's `indent`), kept where the reader still reads the
 * item's content (from its marker's width to three columns more), as Tab
 * moves an item (lists.ts, `shift`). */
function under(width: number, indent: Indent): string {
  const cols = Math.max(width, Math.min(indent === "tab" ? 4 : indent, width + 3));
  return indent === "tab" && cols === 4 ? "\t" : " ".repeat(cols);
}

/** A cell's `|`s escaped (`\\|`) but in code, where the reader keeps the
 * cell whole already (pfm, as pandoc). */
export function pipesEscaped(text: string): string {
  let out = "";
  let i = 0;
  while (i < text.length) {
    const c = text[i]!;
    if (c === "\\") {
      out += text.slice(i, i + 2);
      i += 2;
    } else if (c === "`") {
      const run = /^`+/.exec(text.slice(i))![0];
      const close = new RegExp(`(?<!\`)${run}(?!\`)`, "g");
      close.lastIndex = i + run.length;
      const m = close.exec(text);
      const end = m === null ? i + run.length : m.index + run.length;
      out += text.slice(i, end);
      i = end;
    } else {
      out += c === "|" ? "\\|" : c;
      i++;
    }
  }
  return out;
}

/** Whether a table has one row at most: asked once a table, not for every
 * cell of it. */
const oneRow = new WeakMap<Element, boolean>();
function hasOneRow(table: Element): boolean {
  let one = oneRow.get(table);
  if (one === undefined) oneRow.set(table, (one = table.querySelectorAll("tr").length <= 1));
  return one;
}

/** A list item's place among its parent's elements, from 0: each from the
 * one before it, which Turndown has asked for already. */
const places = new WeakMap<Element, number>();
function placeOf(el: Element): number {
  let back = 0;
  let at: Element | null = el;
  while (at !== null && !places.has(at)) {
    at = at.previousElementSibling ?? null;
    back++;
  }
  const place = at === null ? back - 1 : places.get(at)! + back;
  places.set(el, place);
  return place;
}

/** The one Turndown, made at the first paste and kept; its indentation
 * is set before each conversion. */
let made: { service: TurndownService; indent: { now: Indent } } | null = null;

function service(): { service: TurndownService; indent: { now: Indent } } {
  if (made !== null) return made;
  const indent: { now: Indent } = { now: 4 };
  const s = new TurndownService({
    headingStyle: "atx",
    hr: "* * *",
    bulletListMarker: "-",
    codeBlockStyle: "fenced",
    fence: "```",
    emDelimiter: "*",
    strongDelimiter: "**",
    linkStyle: "inlined",
    // a line break: a backslash at the line's end (CommonMark's; visible,
    // where two spaces are not)
    br: "\\",
  });
  s.escape = escapeText;
  // the GFM plugin's strikeout, tables and task boxes (its code blocks
  // are ours, below)
  s.use([strikethrough, tables, taskListItems]);
  // Turndown's `addRule` puts a rule before every rule added earlier:
  // these are found before the defaults and the plugin's
  s.addRule("pandaCell", {
    filter: ["th", "td"],
    replacement: (content, node) => {
      const el = node as Element;
      const table = el.closest("table") ?? null;
      const row = el.parentNode as Element | null;
      // (a table of one cell, or none: its content as it is)
      if (table === null || row === null || (hasOneRow(table) && row.children.length <= 1)) return content;
      // one line: breaks and paragraphs a space; every `|` escaped
      let text = content.replace(/\\\n/g, " ").replace(/\s*\n\s*/g, " ").trim();
      text = pipesEscaped(text);
      while (text.length < 3) text += " ";
      return ((el.previousElementSibling ?? null) === null ? "| " : " ") + text + " |";
    },
  });
  s.addRule("pandaCode", {
    filter: (node) => node.nodeName === "PRE",
    replacement: (_content, node) => {
      const el = node as Element;
      const code = (el.textContent ?? "").replace(/\r\n?/g, "\n").replace(/\n$/, "");
      if (code.trim() === "") return "";
      const classes = [el.getAttribute("class"), el.querySelector("code")?.getAttribute("class"), el.parentElement?.getAttribute("class")];
      let language = "";
      for (const c of classes) {
        const m = c === null || c === undefined ? null : LANGUAGE.exec(c);
        if (m !== null) {
          language = m[1]!;
          break;
        }
      }
      const longest = Math.max(0, ...(code.match(/`+/g) ?? []).map((r) => r.length));
      const fence = "`".repeat(Math.max(3, longest + 1));
      return `\n\n${fence}${language}\n${code}\n${fence}\n\n`;
    },
  });
  s.addRule("pandaInlineCode", {
    filter: (node) => node.nodeName === "CODE" && node.parentNode?.nodeName !== "PRE",
    replacement: (_content, node) => {
      const text = (node.textContent ?? "").replace(/\r?\n|\r/g, " ");
      if (text === "") return "";
      const runs = new Set(text.match(/`+/g) ?? []);
      let tick = "`";
      while (runs.has(tick)) tick += "`";
      const pad = /^`|`$/.test(text) || (/^ /.test(text) && / $/.test(text) && text.trim() !== "") ? " " : "";
      return tick + pad + text + pad + tick;
    },
  });
  s.addRule("pandaHeading", {
    filter: ["h1", "h2", "h3", "h4", "h5", "h6"],
    replacement: (content, node) => {
      const text = content.replace(/\\\n/g, " ").replace(/\s*\n\s*/g, " ").trim();
      return text === "" ? "" : `\n\n${"#".repeat(Number(node.nodeName.charAt(1)))} ${text}\n\n`;
    },
  });
  s.addRule("pandaLink", {
    filter: (node) => node.nodeName === "A",
    replacement: (content, node) => {
      const text = content.replace(/\\?\n+/g, " ").trim();
      if (text === "") return "";
      const href = destination((node as Element).getAttribute("href"));
      return href === null ? text : `[${text}](${href})`;
    },
  });
  s.addRule("pandaImage", {
    filter: "img",
    replacement: (_content, node) => {
      const el = node as Element;
      if (tiny(el)) return "";
      const src = destination(el.getAttribute("src"), new Set(["http:", "https:"]));
      if (src === null) return "";
      const alt = escapeText((el.getAttribute("alt") ?? "").replace(/\s+/g, " ").trim());
      return `![${alt}](${src})`;
    },
  });
  s.addRule("pandaItem", {
    filter: "li",
    replacement: (content, node) => {
      const el = node as Element;
      const parent = el.parentNode as Element | null;
      let marker = "- ";
      if (parent?.nodeName === "OL") {
        const raw = parent.getAttribute("start");
        const start = raw !== null && /^\s*\d{1,9}\s*$/.test(raw) ? parseInt(raw, 10) : 1;
        marker = `${start + placeOf(el)}. `;
      }
      const paragraph = /\n$/.test(content);
      // (a task's box and its text one space apart)
      const body = content.replace(/^\n+/, "").replace(/\n+$/, "").replace(/^(\[[ x]\]) +/, "$1 ") + (paragraph ? "\n" : "");
      const pad = under(marker.length, indent.now);
      const lines = body.split("\n").map((l, i) => (i === 0 || l === "" ? l : pad + l));
      return marker + lines.join("\n") + (el.nextSibling !== null ? "\n" : "");
    },
  });
  made = { service: s, indent };
  return made;
}

/** The clipboard's HTML as Markdown, or null where its plain text is to
 * be pasted: it is a code editor's, or nothing in it is formatting (a
 * link, emphasis, a heading, a list, a table, code, an image...). `parse`
 * makes the inert document (throws `TooLarge`); `indent` is the person's level, for a list
 * in a list. */
export function htmlToMarkdown(html: string, parse: ParseHtml, indent: Indent = 4): string | null {
  const body = clean(parse(html));
  if (body === null || !has(body, FORMATTING)) return null;
  const { service: s, indent: level } = service();
  level.now = indent;
  const md = s.turndown(body as unknown as HTMLElement);
  // (no blank lines beyond one; nothing around)
  return md.replace(/\n{3,}/g, "\n\n").replace(/^\s*\n/, "").trimEnd();
}

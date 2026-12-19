// Paths of the library, the address, and what a link in a document points
// to. Everything here is about strings a document wrote, so it is hostile
// input: a link resolves to a file of the library, a fragment, an address
// for a new tab (http, https, mailto only), or nothing.

/** The address of a file (and a place in it): `#a/b.md` or
 * `#a/b.md#section`. Each segment is encoded, so a `#` or `%` in a name
 * survives; the first bare `#` after the path starts the fragment. */
export function hrefOf(path: string, fragment = ""): string {
  const encoded = path.split("/").map(encodeURIComponent).join("/");
  return "#" + encoded + (fragment ? "#" + encodeURIComponent(fragment) : "");
}

/** The file and the fragment an address names (`""` for none). */
export function placeOfHash(hash: string): { path: string; fragment: string } {
  const raw = hash.replace(/^#/, "");
  const cut = raw.indexOf("#");
  const [p, f] = cut < 0 ? [raw, ""] : [raw.slice(0, cut), raw.slice(cut + 1)];
  return { path: decode(p), fragment: decode(f) };
}

function decode(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return "";
  }
}

/** Whether a path is a Markdown file's, as the core decides it (kind.rs:
 * pandoc's Markdown, Quarto's `.qmd`, R Markdown's `.Rmd`). */
export function isMarkdown(path: string): boolean {
  return /\.(md|markdown|qmd|rmd)$/i.test(path);
}

export function dirOf(path: string): string {
  const cut = path.lastIndexOf("/");
  return cut < 0 ? "" : path.slice(0, cut);
}

export function baseName(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

/** What a click on a link of the preview does. */
export type LinkTarget =
  /** a place in the document shown */
  | { kind: "fragment"; fragment: string }
  /** a file of the library Panda edits (a note, a file of code or plain
   * text), opened in the editor */
  | { kind: "file"; path: string; fragment: string }
  /** another file of the library, shown on its own in a new tab */
  | { kind: "asset"; path: string }
  /** a page elsewhere, in a new tab */
  | { kind: "external"; url: string }
  /** nothing, and why; `missing`: the file named is not in the list (a
   * list still arriving may not have it yet) */
  | { kind: "none"; why: string; missing?: string };

const EXTERNAL = new Set(["http:", "https:", "mailto:"]);

/** Where a link (its `href` as the document wrote it) in the document at
 * `from` goes. `files` are the files the library lists (every kind). */
export function resolveLink(href: string, from: string, files: ReadonlySet<string>): LinkTarget {
  const h = href.trim();
  if (h === "") return { kind: "none", why: "the link has no address" };
  if (h.startsWith("#")) return { kind: "fragment", fragment: decode(h.slice(1)) };
  const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(h);
  if (scheme !== null || h.startsWith("//")) {
    let url: URL;
    try {
      url = new URL(h, location.href);
    } catch {
      return { kind: "none", why: `not an address: ${h}` };
    }
    if (EXTERNAL.has(url.protocol)) return { kind: "external", url: url.href };
    return { kind: "none", why: `Panda does not open ${url.protocol} links` };
  }
  // Relative to the document's folder; a leading `/` is the library's root.
  // Resolved as a URL under a root of our own, so that `..` cannot climb
  // above it unnoticed.
  const root = "http://library.invalid/";
  const base = h.startsWith("/") ? root : root + hrefOf(from).slice(1);
  let url: URL;
  try {
    url = new URL(h.startsWith("/") ? "." + h : h, base);
  } catch {
    return { kind: "none", why: `not an address: ${h}` };
  }
  if (url.origin !== new URL(root).origin) return { kind: "none", why: `outside the library: ${h}` };
  const path = url.pathname.slice(1).split("/").map(decode).join("/");
  const fragment = decode(url.hash.slice(1));
  const rooted = h.startsWith("/");
  if (path === "" || climbsOut(rooted ? "" : dirOf(from), rooted ? h.slice(1) : h)) {
    return { kind: "none", why: `outside the library: ${h}` };
  }
  if (path === from) return fragment ? { kind: "fragment", fragment } : { kind: "file", path, fragment };
  // a file the list has opens in the editor, whatever its kind
  if (files.has(path)) return { kind: "file", path, fragment };
  if (isMarkdown(path)) return { kind: "none", why: `no such file: ${path}`, missing: path };
  return { kind: "asset", path };
}

/** Whether a relative link climbs above the library's root (a URL clamps at
 * its root silently; a link that tries is not followed). */
function climbsOut(dir: string, href: string): boolean {
  let depth = dir === "" ? 0 : dir.split("/").length;
  for (const part of href.split(/[?#]/)[0]!.split("/")) {
    if (part === "..") depth--;
    else if (part !== "." && part !== "") depth++;
    if (depth < 0) return true;
  }
  return false;
}

/** Where a wikilink goes: `href` is a page's name (`Page`, `folder/Page`,
 * with `#section` perhaps); the file is that name with `.md` added,
 * anywhere in the library, if exactly one matches. */
export function resolveWikilink(href: string, files: Iterable<string>): LinkTarget {
  const raw = href.trim();
  const cut = raw.indexOf("#");
  const name = decodeLoose(cut < 0 ? raw : raw.slice(0, cut)).replace(/^\/+/, "");
  const fragment = cut < 0 ? "" : decodeLoose(raw.slice(cut + 1));
  if (name === "") return fragment ? { kind: "fragment", fragment } : { kind: "none", why: "an empty wikilink" };
  const want = isMarkdown(name) ? name : name + ".md";
  const matches = (exact: boolean) => {
    const w = exact ? want : want.toLowerCase();
    const found: string[] = [];
    for (const f of files) {
      const p = exact ? f : f.toLowerCase();
      if (p === w || p.endsWith("/" + w)) found.push(f);
    }
    return found;
  };
  let found = matches(true);
  if (found.length === 0) found = matches(false);
  if (found.length === 1) return { kind: "file", path: found[0]!, fragment };
  if (found.length === 0) return { kind: "none", why: `no file named ${want} in the library`, missing: want };
  const shown = found.slice(0, 3).join(", ") + (found.length > 3 ? ", …" : "");
  return { kind: "none", why: `${found.length} files are named ${want}: ${shown}` };
}

/** Names in wikilinks are written as text, but may come percent-encoded. */
function decodeLoose(s: string): string {
  try {
    return decodeURIComponent(s);
  } catch {
    return s;
  }
}

/** What a link's destination, as written in the text, says (the `href`
 * pandoc gives it): without its `<…>`, its backslash escapes and its
 * character references read. */
export function hrefOfDestination(raw: string): string {
  let s = raw.trim();
  if (s.startsWith("<") && s.endsWith(">")) s = s.slice(1, -1);
  const named: Readonly<Record<string, string>> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " " };
  return s.replace(
    /\\([!-/:-@[-`{-~])|&(#[0-9]{1,7}|#[xX][0-9a-fA-F]{1,6}|amp|lt|gt|quot|apos|nbsp);/g,
    (all: string, escaped: string | undefined, ref: string | undefined) => {
      if (escaped !== undefined) return escaped;
      const r = ref ?? "";
      const name = named[r];
      if (name !== undefined) return name;
      const code = r[1] === "x" || r[1] === "X" ? parseInt(r.slice(2), 16) : parseInt(r.slice(1), 10);
      return code > 0 && code <= 0x10ffff ? String.fromCodePoint(code) : all;
    },
  );
}

/** The path of the file `to` relative to the folder of the file `from`
 * (both relative to the library). */
export function relativePath(from: string, to: string): string {
  const dir = dirOf(from);
  const a = dir === "" ? [] : dir.split("/");
  const b = to.split("/");
  let i = 0;
  while (i < a.length && i < b.length - 1 && a[i] === b[i]) i++;
  return [...a.slice(i).map(() => ".."), ...b.slice(i)].join("/");
}

/** A Markdown link, written in the note at `from`, to the note at `to`,
 * with `text` as its text: `[text](relative/path.md)` (a note chosen is linked so, never by a wikilink). In the
 * text, what Markdown would read as syntax is escaped (`escapeText`); in
 * the destination, what a URL or the link would read otherwise is
 * percent-encoded (`%`, `#`, `?`, `\`, `<`, `>`, control characters), and a
 * path with spaces or parentheses is put in `<…>`. `resolveLink` reads it
 * back to `to`. */
export function markdownLink(text: string, from: string, to: string): string {
  let path = relativePath(from, to).replace(
    /[%#?\\<>\u0000-\u001f\u007f]/g,
    (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase().padStart(2, "0"),
  );
  // (a first segment with a colon would be read as a scheme)
  if (path.split("/")[0]!.includes(":")) path = "./" + path;
  const destination = /[ ()]/.test(path) ? `<${path}>` : path;
  return `[${escapeText(text)}](${destination})`;
}

/** `text` with what Markdown (pandoc's, with its extensions) would read as
 * syntax in a link's text backslash-escaped: brackets, emphasis, code,
 * math, sub- and superscript (and a note's `^`), strikeout, raw HTML, a
 * citation's `@`, a highlight's `==`, a table's pipe, an emoji's `:`
 * (`:smile:`), and the `&` of a character reference. An `_` or `@`
 * inside a word is left as it is (it is no syntax there). */
export function escapeText(text: string): string {
  const word = (c: string | undefined) => c !== undefined && /[\p{L}\p{N}]/u.test(c);
  return text.replace(/[\\`*_[\]<>$~^@&=|:]/g, (c: string, i: number) => {
    if (c === ":") return /^:[A-Za-z0-9_+-]+:/.test(text.slice(i)) ? "\\:" : c;
    if ((c === "_" || c === "@") && word(text[i - 1]) && word(text[i + 1])) return c;
    if (c === "&" && !/^&(#[0-9]+|#[xX][0-9a-fA-F]+|[a-zA-Z][a-zA-Z0-9]*);/.test(text.slice(i))) return c;
    if (c === "=" && text[i - 1] !== "=" && text[i + 1] !== "=") return c;
    return "\\" + c;
  });
}

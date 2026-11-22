// Paths of the vault, the address, and what a link in a document points
// to. Everything here is about strings a document wrote, so it is hostile
// input: a link resolves to a file of the vault, a fragment, an address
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

export function isMarkdown(path: string): boolean {
  return /\.(md|markdown)$/i.test(path);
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
  /** a Markdown file of the vault, opened in the editor */
  | { kind: "file"; path: string; fragment: string }
  /** another file of the vault, shown on its own in a new tab */
  | { kind: "asset"; path: string }
  /** a page elsewhere, in a new tab */
  | { kind: "external"; url: string }
  /** nothing, and why */
  | { kind: "none"; why: string };

const EXTERNAL = new Set(["http:", "https:", "mailto:"]);

/** Where a link (its `href` as the document wrote it) in the document at
 * `from` goes. `files` are the vault's Markdown files. */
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
  // Relative to the document's folder; a leading `/` is the vault's root.
  // Resolved as a URL under a root of our own, so that `..` cannot climb
  // above it unnoticed.
  const root = "http://vault.invalid/";
  const base = h.startsWith("/") ? root : root + hrefOf(from).slice(1);
  let url: URL;
  try {
    url = new URL(h.startsWith("/") ? "." + h : h, base);
  } catch {
    return { kind: "none", why: `not an address: ${h}` };
  }
  if (url.origin !== new URL(root).origin) return { kind: "none", why: `outside the vault: ${h}` };
  const path = url.pathname.slice(1).split("/").map(decode).join("/");
  const fragment = decode(url.hash.slice(1));
  const rooted = h.startsWith("/");
  if (path === "" || climbsOut(rooted ? "" : dirOf(from), rooted ? h.slice(1) : h)) {
    return { kind: "none", why: `outside the vault: ${h}` };
  }
  if (path === from) return fragment ? { kind: "fragment", fragment } : { kind: "file", path, fragment };
  if (isMarkdown(path)) {
    return files.has(path) ? { kind: "file", path, fragment } : { kind: "none", why: `no such file: ${path}` };
  }
  return { kind: "asset", path };
}

/** Whether a relative link climbs above the vault's root (a URL clamps at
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
 * anywhere in the vault, if exactly one matches. */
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
  if (found.length === 0) return { kind: "none", why: `no file named ${want} in the vault` };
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

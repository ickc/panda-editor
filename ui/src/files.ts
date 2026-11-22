// The file list: links to `#path`, so that the address names the open file
// and a reload opens it again.

import type { FileEntry } from "./protocol";

export function hrefOf(path: string): string {
  return "#" + path.split("/").map(encodeURIComponent).join("/");
}

/** The path in the address, or "" for none. */
export function pathOfHash(hash: string): string {
  try {
    return decodeURIComponent(hash.replace(/^#/, ""));
  } catch {
    return "";
  }
}

export function showFiles(nav: HTMLElement, files: FileEntry[], current: string): void {
  const list = document.createElement("ul");
  for (const f of files) {
    const a = document.createElement("a");
    a.href = hrefOf(f.path);
    a.textContent = f.path;
    if (f.path === current) a.setAttribute("aria-current", "page");
    const li = document.createElement("li");
    li.append(a);
    list.append(li);
  }
  nav.replaceChildren(list);
}

export function markCurrent(nav: HTMLElement, current: string): void {
  for (const a of nav.querySelectorAll("a")) {
    if (a.getAttribute("href") === hrefOf(current)) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  }
}

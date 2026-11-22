// The preview: a frame with scripts off (`sandbox="allow-same-origin"`, no
// `allow-scripts`) whose document's own policy allows no script and nothing
// from another host (public/preview.html; DESIGN, decision 7). This page,
// which is trusted, fills the frame's body; the frame's document parses the
// HTML, so nothing in it ever belongs to this page. Only the top-level
// nodes that changed are replaced: the rest, and the scrolling, stay.

export class Preview {
  private html = "";
  private dir = "";

  constructor(private readonly frame: HTMLIFrameElement) {
    // A click on a link can take the frame to another page (still without
    // scripts); come back to the preview when it does.
    frame.addEventListener("load", () => {
      if (this.document() === null) frame.src = "/preview.html";
      else this.fill();
    });
  }

  /** The frame's document, if it is the preview's and has loaded. */
  private document(): Document | null {
    const doc = this.frame.contentDocument;
    if (doc === null || doc.readyState !== "complete") return null;
    return new URL(doc.URL).pathname === "/preview.html" ? doc : null;
  }

  /** Shows pandoc's HTML for the file at `path` (relative to the vault). */
  show(path: string, html: string): void {
    this.html = html;
    this.dir = path.split("/").slice(0, -1).map(encodeURIComponent).join("/");
    this.fill();
  }

  private fill(): void {
    const doc = this.document();
    if (doc === null) return; // the load event fills it
    // parsed by the frame's document, in a template: inert until inserted
    const t = doc.createElement("template");
    t.innerHTML = this.html;
    // relative images are the vault's files, beside the document
    const base = new URL(`/vault/${this.dir ? this.dir + "/" : ""}`, location.origin);
    for (const img of t.content.querySelectorAll("img[src]")) {
      img.setAttribute("src", new URL(img.getAttribute("src") ?? "", base).href);
    }
    morph(doc.body, t.content);
  }
}

/** Makes `body`'s children those of `fresh`, replacing only the run of
 * nodes between the first and the last that differ. */
function morph(body: HTMLElement, fresh: DocumentFragment): void {
  const old = Array.from(body.childNodes);
  const next = Array.from(fresh.childNodes);
  let start = 0;
  while (start < old.length && start < next.length && old[start]!.isEqualNode(next[start]!)) start++;
  let endOld = old.length;
  let endNew = next.length;
  while (endOld > start && endNew > start && old[endOld - 1]!.isEqualNode(next[endNew - 1]!)) {
    endOld--;
    endNew--;
  }
  const after = old[endOld] ?? null;
  for (const n of old.slice(start, endOld)) n.remove();
  for (const n of next.slice(start, endNew)) body.insertBefore(n, after);
}

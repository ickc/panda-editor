// The preview: a frame with scripts off (`sandbox="allow-same-origin"`, no
// `allow-scripts`) whose document's own policy allows no script and nothing
// from another host (public/preview.html; DESIGN, decision 7). This page,
// which is trusted, fills the frame's body; the frame's document parses the
// HTML, so nothing in it ever belongs to this page.
//
// Updates are in place: the body's top-level nodes are blocks, each keyed
// by the HTML the core sent for it, and only the run of blocks between the
// first and the last that changed is replaced. Formulas are typeset by
// this page (typesetter.ts) into the frame's document, so a typeset block
// is kept as long as its HTML is.
//
// Links: WebKit runs none of this page's event listeners on a document
// whose scripts are off (Chromium and Firefox do), so a click cannot be
// caught there. Instead each link loses its address, which stays here, and
// its content goes into a `<details>`, whose opening by a click or a key
// is a change of the DOM that a `MutationObserver` of this page sees in
// every engine. The frame is never navigated: it has nothing to follow.
//
// Code blocks are coloured by this page too (codepreview.ts), a block
// when it is new.
//
// A notebook's HTML output (DESIGN, "Notebooks in the editor") comes as
// an attribute of an empty `div` (`data-panda-html`), never as markup: it
// is parsed here on its own, in a template of the frame's document (inert),
// and put into a shadow root of that `div`, so that its markup cannot
// reach the rest of the preview and its styles stay inside it. In it,
// links lose their address (not followed), `<base>`, `<meta>`, `<link>`,
// `<script>` and frames (`<iframe>`, `<object>`, `<embed>`: a live
// output's, never the preview's) are taken out, and images are the
// library's, as the preview's are; the frame's policy and sandbox hold for it as for the
// rest (no script, nothing from another host, no form sent).
//
// A notebook's plotly figure (DESIGN, "Plotly figures as pictures") comes
// as an empty `div` with its JSON's address (`data-panda-figure`): this
// page draws it (figures.ts, in a sealed frame of its own, never this
// one) and puts its picture there, an `<img>` of a `blob:` SVG, or a
// sentence saying why not.
//
// What can be opened live (live.ts; DESIGN, "Live outputs"): a figure's
// picture and a cell's place for its outputs' own scripts
// (`div.nb-live`, which says what the library's trust allows) are put in a
// `<details>`, as links are, whose opening the page sees and answers by
// opening the live panel; nothing runs here.
//
// Where each block came from (blocks.ts): the HTML is filled with a comment
// before each piece the core named, and `map()` finds them.

import { serverAddress } from "./address";
import { BlockMap, type Lines, markPieces } from "./blocks";
import { CodeColourer } from "./codepreview";
import { showFigure } from "./figureload";
import { FIGURE_TITLE, type LiveTarget, SCRIPTS_RESTRICTED, SCRIPTS_TRUSTED } from "./live";
import { blockOf, type Block, type Formula, Typesetter } from "./typesetter";

export interface LinkClick {
  /** The address as the document wrote it. */
  href: string;
  /** pandoc's wikilink (`class="wikilink"`): `href` is a page's name. */
  wikilink: boolean;
}

const XLINK = "http://www.w3.org/1999/xlink";

/** Whether both style sheets of the frame's page have loaded: each sets a
 * property that says so. (A sheet that failed to load still has a
 * `sheet`, empty, in the three engines, and is not asked for again by
 * itself; and a failed load of the page can leave a document at its
 * address without them, which the page took for its own.) */
function styled(doc: Document): boolean {
  const root = doc.defaultView?.getComputedStyle(doc.documentElement);
  return root?.getPropertyValue("--grounds-loaded").trim() === "1" && root.getPropertyValue("--preview-loaded").trim() === "1";
}

export class Preview {
  private html = "";
  private path = "";
  private dir = "";
  /** The frame's document that `blocks` belong to. */
  private doc: Document | null = null;
  private blocks: Block[] = [];
  /** Each link's activator (`<details>`), and where it goes. */
  private readonly links = new WeakMap<Element, LinkClick>();
  /** Each live activator (`<details>`), and what it opens. */
  private readonly lives = new WeakMap<Element, LiveTarget>();
  /** What opens an output live, and whether this library is trusted
   * (main.ts gives them). */
  onLive: (t: LiveTarget) => void = () => {};
  trusted: () => boolean = () => false;
  private mathStyles = "";
  /** A place to show once the document is shown. */
  private pending = "";
  private readonly typesetter: Typesetter;
  /** Colours the code blocks (codepreview.ts). */
  private readonly colourer = new CodeColourer();
  /** Each piece's lines (null: no map for this HTML), and the map of the
   * frame's content, found when first asked for. */
  private lines: Lines[] | null = null;
  private blockMap: BlockMap | null = null;
  /** How many links were followed (a click on one is not a place). */
  linksFollowed = 0;
  /** The elements marked as the cursor's block. */
  private marked: Element[] = [];
  /** Sets the frame's root's look (look.ts: its ground, fonts, size). */
  private root: (root: HTMLElement) => void = () => {};

  constructor(
    private readonly frame: HTMLIFrameElement,
    private readonly onLink: (link: LinkClick) => void,
    /** Called when the content changed (a document shown, a formula
     * typeset): what was where may have moved. */
    private readonly changed: () => void = () => {},
    /** Called when the preview went to a place by itself (a fragment). */
    private readonly jumped: () => void = () => {},
  ) {
    this.typesetter = new Typesetter(
      (css) => {
        this.mathStyles = css;
        if (this.doc !== null) this.addStyles(this.doc);
      },
      (f, ok) => {
        this.formulaShown(f, ok);
        this.blockMap?.stale();
        this.changed();
      },
    );
    // Whatever takes the frame elsewhere (nothing should), or a load that
    // failed (the network away: the browser's error page, the first empty
    // document left, or a style sheet missing), come back: after a pause
    // that grows, so that a network that stays away is not asked again
    // and again. A failed load does not always end in a `load` event
    // (WebKit, Firefox), and the first can end before this script runs:
    // so the frame is also looked at after each pause until its page is
    // there.
    frame.addEventListener("load", () => this.loaded());
    this.watch();
  }

  /** The pause before the frame is looked at again, and its timer. */
  private retry = 0;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;

  /** The frame loaded, or is looked at: its page is filled, or it is
   * watched again. Whether its page is there, styled. */
  private loaded(): boolean {
    const doc = this.document();
    if (doc !== null) {
      this.root(doc.documentElement);
      this.fill();
    }
    if (doc === null || !styled(doc)) {
      this.watch();
      return false;
    }
    this.retry = 0;
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
    this.retryTimer = null;
    return true;
  }

  /** After a pause (longer each time, at most 5 s), the frame's page is
   * loaded again unless it is there by then. */
  private watch(): void {
    if (this.retryTimer !== null) return;
    this.retry = Math.min(Math.max(this.retry * 2, 250), 5000);
    this.retryTimer = setTimeout(() => {
      this.retryTimer = null;
      if (!this.loaded()) this.frame.src = serverAddress("preview.html").href;
    }, this.retry);
  }

  /** How the frame's root element is to look, now and after every load. */
  setRoot(apply: (root: HTMLElement) => void): void {
    this.root = apply;
    const doc = this.document();
    if (doc !== null) apply(doc.documentElement);
  }

  /** The frame's document, if it is the preview's and has loaded. */
  private document(): Document | null {
    const doc = this.frame.contentDocument;
    if (doc === null || doc.readyState !== "complete") return null;
    return new URL(doc.URL).pathname === serverAddress("preview.html").pathname ? doc : null;
  }

  /** Shows pandoc's HTML for the file at `path` (relative to the library),
   * with where its pieces came from (`rendered`'s `blocks`). */
  show(path: string, html: string, blocks?: readonly number[]): void {
    if (path !== this.path) {
      this.path = path;
      this.dir = path.split("/").slice(0, -1).map(encodeURIComponent).join("/");
      this.clear();
    }
    const marked = markPieces(html, blocks);
    this.html = marked?.html ?? html;
    this.lines = marked?.lines ?? null;
    this.fill();
    if (this.pending && this.scrollTo(this.pending)) this.pending = "";
  }

  /** Empties the preview (another file is being opened). */
  clear(): void {
    this.typesetter.cancel();
    this.colourer.cancel();
    this.blocks = [];
    this.html = "";
    this.lines = null;
    this.blockMap = null;
    this.marked = [];
    this.doc?.body.replaceChildren();
  }

  /** The frame's document, when it is the preview's, has loaded, and is
   * shown (on a narrow screen the pane can be hidden). */
  shown(): Document | null {
    return this.frame.getClientRects().length > 0 ? this.document() : null;
  }

  /** Marks the block that has `line` (the editor's cursor), and unmarks
   * the one before; null: none. */
  mark(line: number | null): void {
    const now = line === null ? [] : (this.map()?.elementsAt(line) ?? []);
    for (const e of this.marked) if (!now.includes(e)) e.classList.remove("panda-here");
    for (const e of now) e.classList.add("panda-here");
    this.marked = now;
  }

  /** Where the content's pieces came from; null when there is no map
   * (no document, or HTML whose pieces could not be found). */
  map(): BlockMap | null {
    const doc = this.document();
    if (doc === null || this.lines === null || doc !== this.doc) return null;
    this.blockMap ??= BlockMap.of(doc, this.lines);
    return this.blockMap;
  }

  /** Shows the element `id` names (or a named anchor); false if none. */
  scrollTo(id: string): boolean {
    const doc = this.document();
    if (doc === null || id === "") return false;
    const target = doc.getElementById(id) ?? doc.getElementsByName(id)[0] ?? null;
    if (target === null) return false;
    target.scrollIntoView({ block: "start" });
    this.jumped();
    return true;
  }

  /** Shows `id` as soon as the next document shown has it. */
  scrollLater(id: string): void {
    this.pending = id;
  }

  private fill(): void {
    const doc = this.document();
    if (doc === null) return; // the load event fills it
    if (doc !== this.doc) {
      // a new frame document (the first, or after a reload): start again
      this.doc = doc;
      this.blocks = [];
      doc.body.replaceChildren();
      this.addStyles(doc);
      this.watchLinks(doc);
    }
    // parsed by the frame's document, in a template: inert until inserted
    const t = doc.createElement("template");
    t.innerHTML = this.html;
    const fresh = Array.from(t.content.childNodes);
    const keys = fresh.map(keyOf);
    const old = this.blocks;
    let start = 0;
    while (start < old.length && start < fresh.length && old[start]!.key === keys[start]) start++;
    let endOld = old.length;
    let endNew = fresh.length;
    while (endOld > start && endNew > start && old[endOld - 1]!.key === keys[endNew - 1]) {
      endOld--;
      endNew--;
    }
    // Typing in a coloured code block: its code changed in place (only
    // what the change reached is laid out again; codepreview.ts)
    if (endOld - start === 1 && endNew - start === 1 && this.colourer.patch(old[start]!.node, fresh[start]!)) {
      this.blocks = [...old.slice(0, start), blockOf(keys[start]!, old[start]!.node), ...old.slice(endOld)];
      this.blockMap = null;
      this.changed();
      return;
    }
    const added: Block[] = [];
    for (let i = start; i < endNew; i++) {
      added.push(blockOf(keys[i]!, this.prepare(fresh[i]!, doc)));
    }
    const after = old[endOld]?.node ?? null;
    for (const b of old.slice(start, endOld)) b.node.remove();
    for (const b of added) doc.body.insertBefore(b.node, after);
    this.blocks = [...old.slice(0, start), ...added, ...old.slice(endOld)];
    this.blockMap = null;
    this.colourer.run(added.map((b) => b.node));
    void this.typesetter.run(this.blocks, doc);
    this.changed();
  }

  private addStyles(doc: Document): void {
    if (this.mathStyles === "" || doc.getElementById("panda-math") !== null) return;
    const style = doc.createElement("style");
    style.id = "panda-math";
    style.textContent = this.mathStyles;
    doc.head.append(style);
  }

  /** Makes a fresh node ready for the frame: images from the library, links
   * that this page follows, nothing that could navigate. Returns what to
   * insert in its place. */
  private prepare(node: ChildNode, doc: Document): ChildNode {
    if (node.nodeType !== Node.ELEMENT_NODE) return node;
    let top: ChildNode = node;
    const root = node as Element;
    const wanted = "img[src], [*|href], base, input, table, div[data-panda-html], div[data-panda-figure], div[data-panda-live]";
    const all = [root, ...root.querySelectorAll(wanted)].filter((e, i) => i > 0 || e.matches(wanted));
    // relative images are the library's files, beside the document
    const base = serverAddress(`library/${this.dir ? this.dir + "/" : ""}`);
    for (const e of all) {
      const tag = e.localName;
      const html = e.namespaceURI === "http://www.w3.org/1999/xhtml";
      if (html && tag === "img" && e.hasAttribute("src")) {
        e.setAttribute("src", new URL(e.getAttribute("src") ?? "", base).href);
      } else if (html && tag === "a" && e.hasAttribute("href")) {
        this.arm(e, { href: e.getAttribute("href") ?? "", wikilink: e.classList.contains("wikilink") }, doc);
      } else if (html && tag === "base") {
        if (e === root) top = doc.createComment("base");
        e.remove();
      } else if (html && tag === "table") {
        // a wide table scrolls in its own box
        const box = doc.createElement("div");
        box.className = "panda-scroll";
        if (e === root) top = box;
        else e.replaceWith(box);
        box.append(e);
      } else if (html && tag === "div" && e.hasAttribute("data-panda-html")) {
        contain(e, doc, base);
      } else if (html && tag === "div" && e.hasAttribute("data-panda-figure")) {
        // a plotly figure: its picture, drawn by this page (figures.ts),
        // put in place of the words
        const address = new URL(e.getAttribute("data-panda-figure") ?? "", base).href;
        const hash = e.getAttribute("data-panda-hash") ?? "";
        showFigure(
          e as HTMLElement,
          address,
          hash,
          "nb-unshown",
          true,
          () => {
            this.blockMap?.stale();
            this.changed();
          },
          (img) => this.liveActivator({ kind: "figure", address, hash }, [img], doc, FIGURE_TITLE),
        );
      } else if (html && tag === "div" && e.hasAttribute("data-panda-live")) {
        // a cell's outputs that bring their own scripts: what the
        // library's trust allows, and the way to it
        this.fillLive(e as HTMLElement, doc);
      } else if (html && tag === "input" && e.getAttribute("type") === "checkbox") {
        // a task list's box: the preview shows the source, it does not
        // change it
        e.setAttribute("disabled", "");
      } else if (!(html && (tag === "link" || tag === "input")) && tag !== "use") {
        // any other link (SVG's `<a>`, an image map's `<area>`, MathML's
        // `href`): not followed
        e.removeAttribute("href");
        e.removeAttributeNS(XLINK, "href");
      }
    }
    return top;
  }

  /** Makes `a` a link this page follows: no address, its content in an
   * activator. */
  private arm(a: Element, link: LinkClick, doc: Document): void {
    a.removeAttribute("href");
    a.removeAttribute("target");
    a.removeAttribute("ping");
    a.append(this.activator(link, Array.from(a.childNodes), doc));
  }

  private activator(link: LinkClick, content: Node[], doc: Document): HTMLElement {
    const details = doc.createElement("details");
    details.className = "panda-link";
    const summary = doc.createElement("summary");
    summary.setAttribute("role", "link");
    summary.title = link.href;
    summary.append(...content);
    details.append(summary);
    this.links.set(details, link);
    return details;
  }

  /** An activator that opens `t` live, holding `content`. */
  private liveActivator(t: LiveTarget, content: Node[], doc: Document, title: string): HTMLElement {
    const details = doc.createElement("details");
    details.className = "panda-live";
    const summary = doc.createElement("summary");
    summary.setAttribute("role", "button");
    summary.title = title;
    summary.append(...content);
    details.append(summary);
    this.lives.set(details, t);
    return details;
  }

  /** A cell's live place (`div[data-panda-live]`), filled as the
   * library's trust says. */
  private fillLive(box: HTMLElement, doc: Document): void {
    const cell = Number(box.getAttribute("data-panda-live"));
    const hash = box.getAttribute("data-panda-hash") ?? "";
    if (!Number.isInteger(cell) || cell < 0 || !/^[0-9a-f]{64}$/.test(hash)) {
      box.replaceChildren();
      return;
    }
    const trusted = this.trusted();
    box.dataset["trusted"] = String(trusted);
    const words = trusted ? SCRIPTS_TRUSTED : SCRIPTS_RESTRICTED;
    box.replaceChildren(
      this.liveActivator({ kind: "scripts", path: this.path, cell, hash }, [doc.createTextNode(words)], doc, trusted ? "Open it live" : "How to run it: trust this library"),
    );
  }

  /** The library's trust changed: each cell's live place says so. */
  trustChanged(): void {
    const doc = this.document();
    if (doc === null) return;
    for (const box of doc.querySelectorAll<HTMLElement>("div[data-panda-live]")) this.fillLive(box, doc);
  }

  private watchLinks(doc: Document): void {
    new MutationObserver((records) => {
      for (const r of records) {
        const details = r.target as Element;
        if (!details.hasAttribute("open")) continue;
        const live = this.lives.get(details);
        if (live !== undefined) {
          details.removeAttribute("open");
          this.onLive(live);
          continue;
        }
        const link = this.links.get(details);
        if (link === undefined) continue;
        details.removeAttribute("open");
        this.linksFollowed++;
        this.onLink(link);
      }
    }).observe(doc.body, { subtree: true, attributes: true, attributeFilter: ["open"] });
  }

  /** A typeset formula's links (`\eqref`, `\href`): an inline formula
   * becomes a link to the first; a display formula's are not followed.
   * MathJax's SVG anchors become plain groups: a click inside one does
   * not open a `<details>` in Chromium and WebKit, even without its
   * address. */
  private formulaShown(f: Formula, ok: boolean): void {
    if (!ok) return;
    const anchors = Array.from(f.span.querySelectorAll("a"));
    if (anchors.length === 0) return;
    const href = anchors[0]!.getAttribute("href") ?? anchors[0]!.getAttributeNS(XLINK, "href");
    const doc = f.span.ownerDocument;
    for (const a of anchors) {
      const g = doc.createElementNS(a.namespaceURI ?? "http://www.w3.org/2000/svg", "g");
      for (const attr of Array.from(a.attributes)) {
        if (attr.localName !== "href") g.setAttributeNS(attr.namespaceURI, attr.name, attr.value);
      }
      g.append(...Array.from(a.childNodes));
      a.replaceWith(g);
    }
    if (f.display || href === null) return;
    f.span.replaceChildren(this.activator({ href, wikilink: false }, Array.from(f.span.childNodes), doc));
  }
}

/** The look of an HTML output in its shadow root (the preview's style
 * sheets do not reach in): the text's colour and font, tables ruled. */
const OUTPUT_STYLE = `:host{display:block;overflow:auto;max-width:100%}
table{border-collapse:collapse;font-size:0.9em}
th,td{border:1px solid var(--line,#8884);padding:0.15em 0.5em;text-align:right}
img,svg{max-width:100%}`;

/** A notebook's HTML output (the attribute `data-panda-html` of `host`)
 * parsed on its own and put into a shadow root of `host`. */
function contain(host: Element, doc: Document, base: URL): void {
  const source = host.getAttribute("data-panda-html") ?? "";
  host.removeAttribute("data-panda-html");
  const t = doc.createElement("template");
  t.innerHTML = source;
  for (const e of t.content.querySelectorAll("script, base, meta, link, iframe, object, embed, [srcset], img[src], [*|href]")) {
    const tag = e.localName;
    // (a frame of an output, folium's map's `srcdoc` among them, is a
    // live output's: never one of the preview's)
    if (tag === "script" || tag === "base" || tag === "meta" || tag === "link" || tag === "iframe" || tag === "object" || tag === "embed") {
      e.remove();
      continue;
    }
    e.removeAttribute("srcset");
    if (tag === "img" && e.hasAttribute("src")) e.setAttribute("src", new URL(e.getAttribute("src") ?? "", base).href);
    e.removeAttribute("href");
    e.removeAttributeNS(XLINK, "href");
  }
  const root = host.attachShadow({ mode: "open" });
  const style = doc.createElement("style");
  style.textContent = OUTPUT_STYLE;
  root.append(style, t.content);
}

/** A top-level node's key: its HTML as the core sent it. */
function keyOf(node: ChildNode): string {
  if (node.nodeType === Node.ELEMENT_NODE) return (node as Element).outerHTML;
  return `${node.nodeType}:${node.textContent ?? ""}`;
}

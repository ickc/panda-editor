// Where the preview's top-level blocks came from: the core sends, beside
// the HTML, each piece's length and lines (DESIGN, protocol 0, `rendered`'s
// `blocks`). Before the frame parses the HTML, a comment is put before each
// piece, its text a secret of this page (a document cannot forge one); the
// content between two of them is a piece. So a piece is found wherever the
// parser put it, even inside an element a raw HTML block left open, and the
// HTML is pandoc's unchanged (a comment shows nothing and matches no
// selector).
//
// Geometry: a piece's box is the bounding box of the content between its
// comment and the next (`Range.getBoundingClientRect`). A line's place in the
// preview is interpolated: within a piece by the line's place among its
// lines, between pieces (blank lines, definitions that make nothing) across
// the gap; a piece that shows nothing (raw TeX, an HTML comment) is part
// of the gap too. The boxes are measured together, once, and measured
// again only when the frame's content changed or its height did (an image
// that loaded): a scroll reads them, it does not lay anything out.
//
// Inside a piece (since 2026-12-04): the core also sends where the
// blocks inside it begin that pandoc's HTML has an element for (a list's
// items, a table's rows, a definition list's terms and definitions, a
// quotation, a code block: `rendered`'s `inner`). They are found again
// by their tags, in order, among the piece's elements; a kind is used in
// a piece only when there are as many elements of it as the reader read
// blocks (raw HTML can add a `<li>`). Their tops are measured when a line
// of that piece is first asked for (a piece at a time), and a line inside
// the piece is interpolated between the blocks around it: a line deep in
// a long list is placed by its item, not guessed across the list.

/** A piece's lines, first and last; null for the end (the footnotes). */
export type Lines = readonly [number, number] | null;

/** A block inside a piece (`rendered`'s `inner`): its first line, and the
 * tag of its element (an index of `INNER_TAGS`). */
export interface Inner {
  line: number;
  kind: number;
}

/** The elements of the blocks inside a piece, by kind (the core's
 * `render::Inner`). */
const INNER_TAGS = ["li", "tr", "dt", "dd", "blockquote", "pre"];

/** The marking comments' text: random, made when the page loads. */
const MARK =
  "panda:" + Array.from(crypto.getRandomValues(new Uint8Array(12)), (b) => b.toString(16).padStart(2, "0")).join("");

/** `html` with the marking comment before each piece, each piece's
 * lines, and where each piece starts in `html` (and, last, its length);
 * null when `blocks` does not fit `html` (the HTML is then shown without a
 * map). */
export function markPieces(
  html: string,
  blocks: readonly number[] | undefined,
  innerOf: readonly (readonly number[])[] = [],
): { html: string; lines: Lines[]; starts: number[]; inner: Inner[][] } | null {
  if (blocks === undefined || blocks.length % 3 !== 0) return null;
  const parts: string[] = [];
  const lines: Lines[] = [];
  const inner: Inner[][] = [];
  const starts: number[] = [];
  let at = 0;
  let last = 0;
  for (let i = 0; i < blocks.length; i += 3) {
    // its length; how far its first line is past the last piece's last
    // (0: it has no lines); how many lines it has after its first
    const [n, gap, span] = [blocks[i]!, blocks[i + 1]!, blocks[i + 2]!];
    if (at + n > html.length) return null;
    parts.push(`<!--${MARK}-->`, html.slice(at, at + n));
    starts.push(at);
    const own: Inner[] = [];
    if (gap > 0) {
      lines.push([last + gap, last + gap + span]);
      // (each past the one before, the first past the piece's first line;
      // one past the piece's last is not the piece's)
      let line = last + gap;
      for (const v of innerOf[i / 3] ?? []) {
        line += Math.floor(v / 8);
        const kind = v % 8;
        if (line > last + gap + span) break;
        if (kind < INNER_TAGS.length) own.push({ line, kind });
      }
      last += gap + span;
    } else lines.push(null);
    inner.push(own);
    at += n;
  }
  starts.push(at);
  return at === html.length ? { html: parts.join(""), lines, starts, inner } : null;
}

// Parsing a few pieces instead of the whole (DESIGN, "A key's time in a
// large document"). The frame parses the HTML in a template; a piece
// parsed alone is parsed as in the whole when the parser is in the same
// state at its start: in the body, no element open, no formatting
// element to reopen (`<p><b>x</p>` leaves a `<b>` that the next text is
// put in), and the tokenizer reading text. A probe after each marking
// comment tests it: the comment is a top-level node only with no element
// open (and when the tokenizer read it as a comment), and a paragraph of
// the probe's text, `<p>PROBE</p>`, is a top-level paragraph of that text
// alone only with no formatting element to reopen; after it the parser is
// in that state again, so that the probes change nothing else. A parse
// whose every comment and probe passes is the parse without the probes,
// the probes taken out; and when every piece's start passes, a run of
// pieces parsed alone, with a probe at each start (and a comment and a
// probe at its end, when pieces follow), is parsed as in the whole.

/** The probes' text: random too, so that a document cannot forge one. */
const PROBE = MARK + "-probe";

/** The start tags with which the parser of a template's content does not
 * go into the body (and those of a whole page). */
const NOT_BODY = new Set(["caption", "col", "colgroup", "tbody", "tfoot", "thead", "tr", "td", "th", "template", "html", "head", "body", "frameset"]);

/** Whether `html` (marked) begins, past comments and white space, with a
 * start tag that puts the template's parser in the body: then a probe at
 * its start changes nothing (before that tag, both read comments and
 * white space alike). */
export function startsInBody(html: string): boolean {
  let at = 0;
  for (;;) {
    while (at < html.length && /[ \t\n\f\r]/.test(html[at]!)) at++;
    if (!html.startsWith("<!--", at)) break;
    const end = html.indexOf("-->", at + 4);
    if (end < 0) return false;
    at = end + 3;
  }
  const m = /^<([a-zA-Z][^\s/>]*)/.exec(html.slice(at, at + 64));
  return m !== null && !NOT_BODY.has(m[1]!.toLowerCase());
}

/** The pieces `from` to `to` of `html` (unmarked; `starts` from
 * `markPieces`), each marked and probed; with `end`, a comment and a
 * probe after them. */
export function probedPieces(html: string, starts: readonly number[], from: number, to: number, end: boolean): string {
  const parts: string[] = [];
  const probe = `<!--${MARK}--><p>${PROBE}</p>`;
  for (let i = from; i < to; i++) parts.push(probe, html.slice(starts[i], starts[i + 1]));
  if (end) parts.push(probe);
  return parts.join("");
}

/** `markPieces`'s HTML with a probe after each comment. */
export function probedWhole(marked: string): string {
  return marked.replaceAll(`<!--${MARK}-->`, `<!--${MARK}--><p>${PROBE}</p>`);
}

/** Whether a node is a probe (a top-level paragraph of the probe's text
 * alone). */
function isProbe(node: Node | undefined): boolean {
  return (
    node !== undefined &&
    node.nodeType === Node.ELEMENT_NODE &&
    (node as Element).localName === "p" &&
    (node as Element).attributes.length === 0 &&
    node.childNodes.length === 1 &&
    node.firstChild!.nodeType === Node.TEXT_NODE &&
    node.firstChild!.nodeValue === PROBE
  );
}

/** The top-level nodes of a parse of `probedPieces(…, end)` of `pieces`
 * pieces, the probes (and the end's comment) taken out; null when a
 * comment or a probe did not pass. */
export function unprobed(nodes: readonly ChildNode[], pieces: number, end: boolean): ChildNode[] | null {
  const out: ChildNode[] = [];
  let marks = 0;
  for (let i = 0; i < nodes.length; i++) {
    const n = nodes[i]!;
    if (!isMark(n)) {
      out.push(n);
      continue;
    }
    if (!isProbe(nodes[i + 1])) return null;
    marks++;
    if (end && marks === pieces + 1) {
      // the end: its comment and probe last
      return i + 2 === nodes.length ? out : null;
    }
    out.push(n);
    i++;
  }
  return !end && marks === pieces ? out : null;
}

/** Whether a node is one of the marking comments. */
export function isMark(node: Node): boolean {
  return node.nodeType === Node.COMMENT_NODE && node.nodeValue === MARK;
}

/** A piece that has lines; with its box, when measured. */
interface Ranged {
  /** Its index (in `lines` and among the comments). */
  piece: number;
  first: number;
  last: number;
}
interface Placed extends Ranged {
  /** In the frame's document. */
  top: number;
  bottom: number;
}

/** A line and its place in the frame's document. */
interface Point {
  line: number;
  y: number;
}

/** A block inside a piece, found: its element, and its lines (first and
 * last). */
export interface Found {
  element: Element;
  lines: readonly [number, number];
}

/** The index of the last item whose `key` is at or before `v`; -1 if none. */
function lastAt<T>(items: readonly T[], key: (t: T) => number, v: number): number {
  let lo = 0;
  let hi = items.length;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (key(items[mid]!) <= v) lo = mid + 1;
    else hi = mid;
  }
  return lo - 1;
}

export class BlockMap {
  /** The pieces that have lines, in order. */
  private readonly ranged: Ranged[] = [];
  /** Those that show something, with their boxes, measured at the
   * document's height `measuredAt`. */
  private placed: Placed[] = [];
  private measuredAt = -1;
  /** For a piece that has blocks inside it (by its index), those found
   * (null: none found), and their points as measured at `measuredAt`. */
  private readonly found = new Map<number, Found[] | null>();
  private readonly points = new Map<number, Point[] | null>();

  /** Null when the comments found are not one per piece (a raw-text
   * element, `<textarea>` say, took some as text). */
  static of(doc: Document, lines: readonly Lines[], found?: readonly Comment[], inner: readonly Inner[][] = []): BlockMap | null {
    // (the comments, when the preview knows them all: the body's children)
    if (found !== undefined && found.length === lines.length) return new BlockMap(doc, [...found], lines, inner);
    const marks: Comment[] = [];
    // (the frame's own `NodeFilter.SHOW_COMMENT`: 128)
    const walker = doc.createTreeWalker(doc.body, 128);
    for (let n = walker.nextNode(); n !== null; n = walker.nextNode()) if (isMark(n)) marks.push(n as Comment);
    return marks.length === lines.length ? new BlockMap(doc, marks, lines, inner) : null;
  }

  private constructor(
    private readonly doc: Document,
    /** The comments, one per piece, in document order. */
    private readonly marks: Comment[],
    private readonly lines: readonly Lines[],
    /** Each piece's blocks inside it. */
    private readonly inner: readonly Inner[][],
  ) {
    lines.forEach((l, piece) => {
      if (l) this.ranged.push({ piece, first: l[0], last: l[1] });
    });
  }

  /** The content changed (a formula typeset): measure again when asked. */
  stale(): void {
    this.measuredAt = -1;
  }

  private height(): number {
    return this.doc.documentElement.scrollHeight;
  }

  /** The boxes of the pieces that show something. A piece that shows
   * nothing (raw TeX, an HTML comment) is left out: its lines are in the
   * gap between its neighbours, as blank lines are. */
  private measure(): Placed[] {
    const height = this.height();
    if (height === this.measuredAt) return this.placed;
    this.measuredAt = height;
    this.points.clear();
    const scrollY = this.doc.defaultView?.scrollY ?? 0;
    const range = this.doc.createRange();
    const placed: Placed[] = [];
    // (kept in order, a float or a positioned element being out of it, so
    // that lines to places and back are monotonic)
    let floor = 0;
    for (const r of this.ranged) {
      const box = this.boxOf(r.piece, range);
      if (box.width === 0 && box.height === 0) continue;
      const top = Math.max(box.top + scrollY, floor);
      floor = Math.max(box.bottom + scrollY, top);
      placed.push({ ...r, top, bottom: floor });
    }
    // (a range left in the body, and it stays until it is collected, makes
    // WebKit walk the body's children at every change of them: 1,250 of
    // 20,000 paragraphs replaced took 740 ms, and 1 ms without it)
    range.setStart(this.doc, 0);
    range.collapse(true);
    // a first block on the first line begins at the very top (above the
    // page's padding), so that the top of both panes is line 1
    if (placed[0]?.first === 1) placed[0].top = 0;
    this.placed = placed;
    return placed;
  }

  /** The bounding box of piece `i`'s content (`range`: one to reuse).
   * A `Range` from its comment to the next, whose ends are the body and
   * an offset, costs in WebKit a walk of the body's children to find the
   * offset of a node: over thousands of pieces the time grew with the
   * square of the document's (2 s a key at 1.5 MB, DESIGN, "A key's time
   * in a large document"). So, when both comments are the body's children
   * (always, but where raw HTML put one elsewhere), the box is made from
   * the nodes between them by the CSSOM's rule for a range (the union of
   * the boxes that are not empty, or the first box if all are): each
   * element's boxes, and a text's by a range within it. (A range of
   * WebKit and Chromium adds the boxes of the text inside the elements,
   * which are within theirs unless it overflows them; Firefox's does
   * not.) */
  private boxOf(i: number, range: Range): DOMRect {
    const mark = this.marks[i]!;
    const next = this.marks[i + 1];
    const body = this.doc.body;
    if (mark.parentNode !== body || (next !== undefined && next.parentNode !== body)) {
      range.setStartAfter(mark);
      if (next !== undefined) range.setEndBefore(next);
      else range.setEnd(body, body.childNodes.length);
      return range.getBoundingClientRect();
    }
    let first: DOMRect | null = null;
    let [top, left, bottom, right] = [Infinity, Infinity, -Infinity, -Infinity];
    const add = (rects: DOMRectList) => {
      for (const b of rects) {
        first ??= b;
        if (b.width === 0 || b.height === 0) continue;
        top = Math.min(top, b.top);
        left = Math.min(left, b.left);
        bottom = Math.max(bottom, b.bottom);
        right = Math.max(right, b.right);
      }
    };
    for (let n = mark.nextSibling; n !== null && n !== next; n = n.nextSibling) {
      if (n.nodeType === Node.ELEMENT_NODE) add((n as Element).getClientRects());
      else if (n.nodeType === Node.TEXT_NODE) {
        range.selectNodeContents(n);
        add(range.getClientRects());
      }
    }
    if (top === Infinity) return first ?? new DOMRect(0, 0, 0, 0);
    return new DOMRect(left, top, right - left, bottom - top);
  }

  /** The top-level nodes of piece `i` (after its comment, up to the
   * next one, among its siblings: a piece is the children of one
   * parent). */
  private nodesOf(i: number): ChildNode[] {
    const nodes: ChildNode[] = [];
    const next = this.marks[i + 1] ?? null;
    for (let n = this.marks[i]!.nextSibling; n !== null && n !== next; n = n.nextSibling) nodes.push(n);
    return nodes;
  }

  /** The blocks inside piece `i` found in it, in the text's order, each
   * with its lines (to the line before the next block that is not inside
   * it); null when none is. */
  private foundIn(i: number): Found[] | null {
    const known = this.found.get(i);
    if (known !== undefined) return known;
    const inner = this.inner[i] ?? [];
    const lines = this.lines[i];
    let out: Found[] | null = null;
    if (inner.length > 0 && lines) {
      const nodes = this.nodesOf(i);
      // each kind's elements in the piece, in document order; a kind is
      // used only where there are as many as the reader read
      const byKind = INNER_TAGS.map((tag, kind) => {
        const want = inner.filter((b) => b.kind === kind).length;
        if (want === 0) return [];
        const els: Element[] = [];
        for (const n of nodes) {
          if (n.nodeType !== Node.ELEMENT_NODE) continue;
          const e = n as Element;
          if (e.localName === tag) els.push(e);
          els.push(...e.getElementsByTagName(tag));
        }
        return els.length === want ? els : null;
      });
      const next = INNER_TAGS.map(() => 0);
      const list: { element: Element; first: number }[] = [];
      for (const b of inner) {
        const els = byKind[b.kind];
        if (els === null || els === undefined) continue;
        list.push({ element: els[next[b.kind]!++]!, first: b.line });
      }
      // a block's last line: before the next that is not inside it
      out = list.map((b, k) => {
        let end = lines[1];
        for (let j = k + 1; j < list.length; j++) {
          if (!b.element.contains(list[j]!.element)) {
            end = Math.max(b.first, list[j]!.first - 1);
            break;
          }
        }
        return { element: b.element, lines: [b.first, end] as const };
      });
      if (out.length === 0) out = null;
    }
    this.found.set(i, out);
    return out;
  }

  /** The points of placed piece `b`: its start, each block inside it
   * that shows, its end; in order of both line and place (kept so, a
   * float being out of order). Null when it has no block inside. */
  private pointsOf(b: Placed): Point[] | null {
    const known = this.points.get(b.piece);
    if (known !== undefined) return known;
    const found = this.foundIn(b.piece);
    let out: Point[] | null = null;
    if (found !== null) {
      const scrollY = this.doc.defaultView?.scrollY ?? 0;
      out = [{ line: b.first, y: b.top }];
      let floor = b.top;
      for (const f of found) {
        const rects = f.element.getClientRects();
        if (rects.length === 0) continue;
        const y = Math.min(b.bottom, Math.max(floor, rects[0]!.top + scrollY));
        floor = y;
        out.push({ line: f.lines[0], y });
      }
      out.push({ line: b.last + 1, y: b.bottom });
    }
    this.points.set(b.piece, out);
    return out;
  }

  /** The stretch a line or a place is in, as [line, place] at its start
   * and at its end: the piece `i`'s (`inside`), or the gap after it (`i`
   * is -1: before the first). Inside a piece with blocks inside it, the
   * stretch between the two of them around `at` (a line, or with `byPlace`
   * a place). */
  private stretch(p: Placed[], i: number, inside: boolean, lineCount: number, at = 0, byPlace = false): [[number, number], [number, number]] {
    if (i < 0) return [[1, 0], [p[0]!.first, p[0]!.top]];
    const b = p[i]!;
    if (inside) {
      const pts = this.pointsOf(b);
      if (pts !== null) {
        const j = Math.max(0, Math.min(pts.length - 2, lastAt(pts, (x) => (byPlace ? x.y : x.line), at)));
        return [
          [pts[j]!.line, pts[j]!.y],
          [pts[j + 1]!.line, pts[j + 1]!.y],
        ];
      }
      return [[b.first, b.top], [b.last + 1, b.bottom]];
    }
    const next = p[i + 1];
    const end: [number, number] = next ? [next.first, next.top] : [Math.max(lineCount + 1, b.last + 2), this.height()];
    return [[b.last + 1, b.bottom], end];
  }

  /** The place in the frame's document of line `line` (fractional: 12.5
   * is the middle of line 12), in a text of `lineCount` lines. */
  place(line: number, lineCount: number): number {
    const p = this.measure();
    if (p.length === 0) return 0;
    const i = lastAt(p, (b) => b.first, Math.floor(line));
    const [[l0, y0], [l1, y1]] = this.stretch(p, i, i >= 0 && line < p[i]!.last + 1, lineCount, line);
    const t = l1 > l0 ? (line - l0) / (l1 - l0) : 0;
    return y0 + Math.min(1, Math.max(0, t)) * (y1 - y0);
  }

  /** The line (fractional) at a place in the frame's document: the
   * inverse of `place`. */
  lineAt(y: number, lineCount: number): number {
    const p = this.measure();
    if (p.length === 0) return 1;
    const i = lastAt(p, (b) => b.top, y);
    const [[l0, y0], [l1, y1]] = this.stretch(p, i, i >= 0 && y < p[i]!.bottom, lineCount, y, true);
    const t = y1 > y0 ? (y - y0) / (y1 - y0) : 0;
    return l0 + Math.min(1, Math.max(0, t)) * (l1 - l0);
  }

  /** The piece a node is in, when it has lines: its lines, and its nodes
   * (the comment's siblings up to the next one); or, when the node is in
   * a block inside the piece, the innermost such block: its lines and its
   * element. */
  pieceOf(node: Node): { lines: readonly [number, number]; nodes: ChildNode[] } | null {
    const i = lastAt(
      this.marks,
      (m) => (m === node || m.compareDocumentPosition(node) & Node.DOCUMENT_POSITION_FOLLOWING ? 0 : 1),
      0,
    );
    const lines = i >= 0 ? this.lines[i]! : null;
    if (lines === null) return null;
    const nodes = this.nodesOf(i);
    // (a node of another document, or no longer in this one: its piece is
    // not known)
    if (!nodes.some((n) => n === node || n.contains(node))) return null;
    // the innermost block inside the piece that has it
    let inner: Found | null = null;
    for (const f of this.foundIn(i) ?? []) if (f.element.contains(node)) inner = f;
    return inner === null ? { lines, nodes } : { lines: inner.lines, nodes: [inner.element as ChildNode] };
  }

  /** The elements of the piece that has `line` (none: in no piece). */
  elementsAt(line: number): Element[] {
    const r = this.ranged[lastAt(this.ranged, (x) => x.first, line)];
    if (r === undefined || line > r.last) return [];
    return this.nodesOf(r.piece).filter((n): n is Element => n.nodeType === Node.ELEMENT_NODE);
  }
}

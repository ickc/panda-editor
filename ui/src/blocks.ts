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

/** A piece's lines, first and last; null for the end (the footnotes). */
export type Lines = readonly [number, number] | null;

/** The marking comments' text: random, made when the page loads. */
const MARK =
  "panda:" + Array.from(crypto.getRandomValues(new Uint8Array(12)), (b) => b.toString(16).padStart(2, "0")).join("");

/** `html` with the marking comment before each piece, and each piece's
 * lines; null when `blocks` does not fit `html` (the HTML is then shown
 * without a map). */
export function markPieces(html: string, blocks: readonly number[] | undefined): { html: string; lines: Lines[] } | null {
  if (blocks === undefined || blocks.length % 3 !== 0) return null;
  const parts: string[] = [];
  const lines: Lines[] = [];
  let at = 0;
  let last = 0;
  for (let i = 0; i < blocks.length; i += 3) {
    // its length; how far its first line is past the last piece's last
    // (0: it has no lines); how many lines it has after its first
    const [n, gap, span] = [blocks[i]!, blocks[i + 1]!, blocks[i + 2]!];
    if (at + n > html.length) return null;
    parts.push(`<!--${MARK}-->`, html.slice(at, at + n));
    if (gap > 0) {
      lines.push([last + gap, last + gap + span]);
      last += gap + span;
    } else lines.push(null);
    at += n;
  }
  return at === html.length ? { html: parts.join(""), lines } : null;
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

  /** Null when the comments found are not one per piece (a raw-text
   * element, `<textarea>` say, took some as text). */
  static of(doc: Document, lines: readonly Lines[]): BlockMap | null {
    const marks: Comment[] = [];
    // (the frame's own `NodeFilter.SHOW_COMMENT`: 128)
    const walker = doc.createTreeWalker(doc.body, 128);
    for (let n = walker.nextNode(); n !== null; n = walker.nextNode()) if (isMark(n)) marks.push(n as Comment);
    return marks.length === lines.length ? new BlockMap(doc, marks, lines) : null;
  }

  private constructor(
    private readonly doc: Document,
    /** The comments, one per piece, in document order. */
    private readonly marks: Comment[],
    private readonly lines: readonly Lines[],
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
    const scrollY = this.doc.defaultView?.scrollY ?? 0;
    const range = this.doc.createRange();
    const placed: Placed[] = [];
    // (kept in order, a float or a positioned element being out of it, so
    // that lines to places and back are monotonic)
    let floor = 0;
    for (const r of this.ranged) {
      range.setStartAfter(this.marks[r.piece]!);
      const next = this.marks[r.piece + 1];
      if (next !== undefined) range.setEndBefore(next);
      else range.setEnd(this.doc.body, this.doc.body.childNodes.length);
      const box = range.getBoundingClientRect();
      if (box.width === 0 && box.height === 0) continue;
      const top = Math.max(box.top + scrollY, floor);
      floor = Math.max(box.bottom + scrollY, top);
      placed.push({ ...r, top, bottom: floor });
    }
    // a first block on the first line begins at the very top (above the
    // page's padding), so that the top of both panes is line 1
    if (placed[0]?.first === 1) placed[0].top = 0;
    this.placed = placed;
    return placed;
  }

  /** The stretch a line or a place is in, as [line, place] at its start
   * and at its end: the piece `i`'s (`inside`), or the gap after it (`i`
   * is -1: before the first). */
  private stretch(p: Placed[], i: number, inside: boolean, lineCount: number): [[number, number], [number, number]] {
    if (i < 0) return [[1, 0], [p[0]!.first, p[0]!.top]];
    const b = p[i]!;
    if (inside) return [[b.first, b.top], [b.last + 1, b.bottom]];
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
    const [[l0, y0], [l1, y1]] = this.stretch(p, i, i >= 0 && line < p[i]!.last + 1, lineCount);
    const t = l1 > l0 ? (line - l0) / (l1 - l0) : 0;
    return y0 + Math.min(1, Math.max(0, t)) * (y1 - y0);
  }

  /** The line (fractional) at a place in the frame's document: the
   * inverse of `place`. */
  lineAt(y: number, lineCount: number): number {
    const p = this.measure();
    if (p.length === 0) return 1;
    const i = lastAt(p, (b) => b.top, y);
    const [[l0, y0], [l1, y1]] = this.stretch(p, i, i >= 0 && y < p[i]!.bottom, lineCount);
    const t = y1 > y0 ? (y - y0) / (y1 - y0) : 0;
    return l0 + Math.min(1, Math.max(0, t)) * (l1 - l0);
  }

  /** The lines of the piece a node is in (null: before every piece, or in
   * one without lines). */
  linesOf(node: Node): Lines {
    // the last comment at or before the node
    const i = lastAt(
      this.marks,
      (m) => (m === node || m.compareDocumentPosition(node) & Node.DOCUMENT_POSITION_FOLLOWING ? 0 : 1),
      0,
    );
    return i >= 0 ? this.lines[i]! : null;
  }

  /** The piece a node is in, when it has lines: its lines, and its nodes
   * (the comment's siblings up to the next one). */
  pieceOf(node: Node): { lines: readonly [number, number]; nodes: ChildNode[] } | null {
    const i = lastAt(
      this.marks,
      (m) => (m === node || m.compareDocumentPosition(node) & Node.DOCUMENT_POSITION_FOLLOWING ? 0 : 1),
      0,
    );
    const lines = i >= 0 ? this.lines[i]! : null;
    if (lines === null) return null;
    const nodes: ChildNode[] = [];
    const next = this.marks[i + 1] ?? null;
    for (let n = this.marks[i]!.nextSibling; n !== null && n !== next; n = n.nextSibling) nodes.push(n);
    return { lines, nodes };
  }

  /** The elements of the piece that has `line` (none: in no piece). */
  elementsAt(line: number): Element[] {
    const r = this.ranged[lastAt(this.ranged, (x) => x.first, line)];
    if (r === undefined || line > r.last) return [];
    // after its comment, up to the next one (among the comment's
    // siblings: a piece is the children of one parent)
    const out: Element[] = [];
    const next = this.marks[r.piece + 1] ?? null;
    for (let n = this.marks[r.piece]!.nextSibling; n !== null && n !== next; n = n.nextSibling) {
      if (n.nodeType === Node.ELEMENT_NODE) out.push(n as Element);
    }
    return out;
  }
}

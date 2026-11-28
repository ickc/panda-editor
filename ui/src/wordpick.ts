// A word double-clicked in the preview, read from the frame's document:
// its block's text as shown, the word's place in it, or its place in a
// code block; wordplace.ts finds it in the block's source (DESIGN, "The
// panes kept together", "A double click on a word").

import { codePlace, findWord, oneWord } from "./wordplace";

/** What shows words that are not the text's: a formula's drawing, a
 * notebook's outputs and execution count, a footnote's mark. A word there
 * is the block's first line. */
const MADE = ".math, .nb-outputs, .nb-count, .footnote-ref, svg";

/** Elements whose text is apart from what is before and after it (a
 * table's cell and the next are two words, not one). */
const BLOCKS = new Set([
  "address", "blockquote", "caption", "dd", "div", "dl", "dt", "figcaption", "figure", "h1", "h2", "h3", "h4", "h5", "h6",
  "header", "li", "ol", "p", "pre", "section", "table", "td", "th", "tr", "ul",
]);

/** The text node and offset at a boundary of a range (Firefox puts a
 * selection's ends on an element when a word fills it: `<em>word</em>`). */
function textPoint(node: Node, offset: number, end: boolean): [Node, number] {
  if (node.nodeType === Node.TEXT_NODE) return [node, offset];
  const doc = node.ownerDocument!;
  const kids = node.childNodes;
  // the first text at or after the place (a start), the last before it
  // (an end)
  const walker = doc.createTreeWalker(doc.body, 4);
  const at = kids[offset] ?? null;
  if (!end) {
    walker.currentNode = at ?? node;
    if (at !== null && at.nodeType === Node.TEXT_NODE) return [at, 0];
    for (let t = walker.nextNode(); t !== null; t = walker.nextNode()) if (at === null ? !node.contains(t) : true) return [t, 0];
    return [node, offset];
  }
  walker.currentNode = at ?? lastIn(node);
  const t = walker.previousNode();
  return t === null ? [node, offset] : [t, (t.nodeValue ?? "").length];
}

function lastIn(node: Node): Node {
  let n = node;
  while (n.lastChild !== null) n = n.lastChild;
  return n;
}

/** The selection is exactly one whole word: one word, with no letter just
 * before or after it in its block. */
export function isOneWord(range: Range): boolean {
  if (oneWord(range.toString()) === null) return false;
  const [sn, so] = textPoint(range.startContainer, range.startOffset, false);
  const [en, eo] = textPoint(range.endContainer, range.endOffset, true);
  const block = (n: Node) => blockOf(elementOf(n), n.ownerDocument!.body) ?? n.ownerDocument!.body;
  const r = range.startContainer.ownerDocument!.createRange();
  r.setStart(block(sn), 0);
  r.setEnd(sn, so);
  const before = r.toString();
  const after = (en.nodeValue ?? "").slice(eo);
  return !/[\p{L}\p{N}\p{M}]$/u.test(before) && !/^[\p{L}\p{N}\p{M}]/u.test(after);
}

function elementOf(node: Node): Element | null {
  return node.nodeType === Node.ELEMENT_NODE ? (node as Element) : node.parentElement;
}

function blockOf(el: Element | null, top: Node): Element | null {
  for (let e = el; e !== null; e = e.parentElement) {
    if (BLOCKS.has(e.localName) || e === top) return e;
  }
  return null;
}

/** The text shown by a piece's nodes (what is made left out, a line break
 * between blocks), and the place in it of `node`'s `offset` (a text node's). */
function shownText(nodes: readonly ChildNode[], node: Node, offset: number): { text: string; at: number } {
  const parts: string[] = [];
  let length = 0;
  let at = -1;
  let last: Element | null = null;
  for (const top of nodes) {
    const doc = top.ownerDocument!;
    // (the frame's own `NodeFilter.SHOW_TEXT`: 4)
    const walker = doc.createTreeWalker(top, 4);
    for (let t: Node | null = top.nodeType === Node.TEXT_NODE ? top : walker.nextNode(); t !== null; t = walker.nextNode()) {
      const el = t.parentElement;
      if (el !== null && el.closest(MADE) !== null) continue;
      const block = blockOf(el, top);
      if (block !== last && length > 0) {
        parts.push("\n");
        length++;
      }
      last = block;
      if (t === node) at = length + offset;
      const s = t.nodeValue ?? "";
      parts.push(s);
      length += s.length;
      if (top.nodeType === Node.TEXT_NODE) break;
    }
  }
  return { text: parts.join(""), at };
}

/** The text of `root` up to `node`'s `offset`: its length. */
function offsetIn(root: Node, node: Node, offset: number): number {
  const r = root.ownerDocument!.createRange();
  r.setStart(root, 0);
  r.setEnd(node, offset);
  return r.toString().length;
}

/** Where the word selected (`range`) is in its block's source (`source`,
 * the block's lines of the text, its piece `nodes`): `[from, to)` in
 * `source`; null when it is not there (the block's first line, then). */
export function wordPlace(range: Range, nodes: readonly ChildNode[], source: string): [number, number] | null {
  const start = elementOf(range.startContainer);
  if (start === null || start.closest(MADE) !== null) return null;
  // in a code block: exact
  const pre = start.closest("pre");
  if (pre !== null && nodes.some((n) => n.contains(pre))) {
    const pres = nodes.flatMap((n) =>
      n.nodeType !== Node.ELEMENT_NODE ? [] : [...((n as Element).matches("pre") ? [n as Element] : []), ...(n as Element).querySelectorAll("pre")],
    );
    const k = pres.filter((p) => p.closest(MADE) === null).indexOf(pre);
    const code = pre.textContent ?? "";
    const place = codePlace(source, code, k, offsetIn(pre, range.startContainer, range.startOffset), offsetIn(pre, range.endContainer, range.endOffset));
    if (place !== null) return place;
  }
  // elsewhere: the same occurrence
  const [node, offset] = textPoint(range.startContainer, range.startOffset, false);
  const [end] = textPoint(range.endContainer, range.endOffset, true);
  // a word that runs into the next element (a footnote's mark, `word²`):
  // its part in the first
  const word = oneWord(end === node ? range.toString() : (node.nodeValue ?? "").slice(offset)) ?? oneWord(range.toString());
  if (word === null) return null;
  const { text, at } = shownText(nodes, node, offset);
  if (at < 0) return null;
  const found = findWord(source, text, at, word);
  return found === null ? null : [found, found + word.length];
}

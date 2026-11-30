// The preview's HTML, kept whole. The core sends a document's first
// rendering whole and, after it, what changed: a patch of the rendering
// before (DESIGN, protocol 0, `rendered` with `keep`), since typing changes
// a block or two of a long document. This puts the patch into the rendering
// this page has, so that the rest of the page sees whole renderings only.
//
// Only erasable TypeScript, so that Node can run the tests on this file as
// it is.

/** A `rendered` event's fields that matter here. */
export interface RenderedEvent {
  path: string;
  version: number;
  html: string;
  blocks?: number[];
  base?: number;
  keep?: [number, number];
  gap?: number;
}

export interface Rendering {
  html: string;
  /** Three numbers for each piece: its length in UTF-16 units, how far its
   * first line is past the piece before's last, its lines after the first. */
  blocks: number[];
}

export class Renderings {
  private last: (Rendering & { path: string; version: number }) | null = null;

  /** The whole rendering after `e`; or null when `e` is a patch of a
   * rendering this page does not have (the page then asks for the whole:
   * the `render` request), or does not fit it. */
  take(e: RenderedEvent): Rendering | null {
    const made = e.keep === undefined ? { html: e.html, blocks: e.blocks ?? [] } : this.patched(e);
    if (made === null) return null;
    this.last = { ...made, path: e.path, version: e.version };
    return made;
  }

  /** The rendering as it is now, whole (null: none yet, or forgotten):
   * what a tab shown again fills the preview with. */
  get current(): Rendering | null {
    const last = this.last;
    return last === null ? null : { html: last.html, blocks: last.blocks };
  }

  /** Forgets the rendering (its document is too large to preview). */
  clear(): void {
    this.last = null;
  }

  private patched(e: RenderedEvent): Rendering | null {
    const old = this.last;
    if (old === null || old.path !== e.path || old.version !== e.base || e.keep === undefined) return null;
    const [head, tail] = e.keep;
    const pieces = old.blocks.length / 3;
    if (!Number.isInteger(head) || !Number.isInteger(tail) || head < 0 || tail < 0 || head + tail > pieces) return null;
    // where the kept pieces end and begin, in UTF-16 units: a string's own
    let headEnd = 0;
    for (let i = 0; i < head; i++) headEnd += old.blocks[3 * i]!;
    let tailStart = headEnd;
    for (let i = head; i < pieces - tail; i++) tailStart += old.blocks[3 * i]!;
    const between = e.blocks ?? [];
    const blocks = [...old.blocks.slice(0, 3 * head), ...between, ...old.blocks.slice(3 * (pieces - tail))];
    // the first kept end piece's lines begin elsewhere now
    if (tail > 0) blocks[3 * head + between.length + 1] = e.gap ?? 0;
    return { html: old.html.slice(0, headEnd) + e.html + old.html.slice(tailStart), blocks };
  }
}

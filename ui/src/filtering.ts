// The preview of a note that goes through filters (DESIGN, "Filters in the
// preview"): between the core's rendering, which is the note without them,
// and the preview, which shows the note as they leave it.
//
// The filters run in the sealed frame (runner.ts), which keeps the note's
// blocks and says which pieces of the preview came out otherwise. There are
// two passes after a key: the piece typed in, alone and at once, if it is
// one that comes out alone as it does in the note (which the frame finds
// out: nobody declares it); and the whole note behind it, which brings the
// numbers and the references. A pass takes the newest text only, and what
// is shown stays until there is something newer to show.
//
// A note whose filters fail, or take long to begin with, is shown without
// them.

import filterNames from "virtual:filters";

import { serverAddress } from "./address";
import type { RenderedEvent, Rendering } from "./rendering";
import { type NoteAnswer, type NotePiece, Runner, type Step, type Why } from "./runner";

/** How long a note opened may show nothing before it is shown without its
 * filters. */
const PATIENCE = 1000;
/** The pause before a tree that is of another version is asked for again. */
const AGAIN = 20;

/** What the filters made of a note, whole: kept by its tab. */
export interface Filtered {
  version: number;
  pieces: string[];
  head: string[];
}

/** What shows it (preview.ts). */
export interface Shower {
  show(
    path: string,
    html: string,
    blocks?: readonly number[],
    keep?: readonly [number, number],
    inner?: readonly (readonly number[])[],
    changed?: readonly number[],
  ): void;
  setHead(head: readonly string[]): void;
  clear(): void;
}

/** A tab, as far as this needs to know it. */
export interface FilteredTab {
  readonly path: string;
  filtered: Filtered | null;
}

/** Pieces `head` to the last `tail` gave way to those of `trees` (null:
 * not sent, too large). */
interface Edit {
  head: number;
  tail: number;
  added: number;
  trees: string[] | null;
}

interface Note {
  tab: FilteredTab;
  latest: Rendering;
  /** What the core sent since the frame's newest text. */
  edits: Edit[];
  /** The frame has the note's blocks. */
  opened: boolean;
  /** The first piece is the title's, not one of the text's blocks. */
  titled: boolean;
  /** The filters' work, each piece's HTML and how many footnotes it has;
   * null: none yet. */
  made: { version: number; pieces: string[]; notes: number[]; end: string; head: string[] } | null;
  /** The pieces shown, null: none; and the run of them that the core
   * replaced since, as the least kept at the start and at the end. */
  shown: string[] | null;
  /** The rendering whose lines the preview has with them. */
  shownFor: Rendering | null;
  kept: [number, number] | null;
  /** Counts the changes that were not one piece for one: what is shown can
   * take a piece in its place only while it is `shownShape`. */
  shape: number;
  shownShape: number;
  /** The piece typed in, and whether it comes out alone as in the note
   * (null: not known). */
  typed: { at: number; same: boolean | null } | null;
  /** The pieces typed since the filters' newest work, made alone. */
  alone: Map<number, { version: number; html: string }>;
  /** It is shown without its filters, until they do their work. */
  plain: boolean;
  /** Its filters did not do it: not tried again before the next key, or
   * (they broke, or took too long) before it is opened again. */
  stopped: boolean;
  givenUp: boolean;
  busy: boolean;
  timer: ReturnType<typeof setTimeout> | null;
}

const fetched = async (name: string): Promise<Uint8Array> => {
  const r = await fetch(serverAddress(name));
  if (!r.ok) throw new Error(`${r.status}`);
  return new Uint8Array(await r.arrayBuffer());
};
/** A filter by its name: one built into Panda, or `SHA256/NAME`, a
 * plugin's of the library, which the server has under that address while
 * the person allows it (DESIGN, "Plugins"). */
const stepOf = (name: string, args: string[]): Step | null => {
  const address = name.includes("/") ? `plugin/${name.split("/").map(encodeURIComponent).join("/")}` : (filterNames as Record<string, string>)[name];
  return address === undefined ? null : { key: address, bytes: () => fetched(address), args, env: {} };
};
const WRITER = stepOf("panda-pieces", [])!;

const WORDS: Record<Why, string> = {
  "not fetched": "could not be loaded",
  "not a filter": "is not one that Panda can run",
  failed: "ended with an error",
  broke: "broke",
  moved: "moves blocks, which the preview cannot show yet",
  "too much": "wrote more than Panda takes",
  "too long": "took too long",
};

/** A whole rendering's pieces, each its HTML. */
function piecesOf(r: Rendering): string[] {
  const out: string[] = [];
  let at = 0;
  for (let i = 0; i < r.blocks.length; i += 3) out.push(r.html.slice(at, (at += r.blocks[i]!)));
  return out;
}

export class Filtering {
  private note: Note | null = null;
  private readonly whole = new Runner();
  /** For the piece typed in: the note's own Worker may be at a pass. */
  private readonly quick = new Runner();
  /** The piece to be made alone next, while one is being made. */
  private nextAlone: (() => Promise<void>) | null = null;
  private makingAlone = false;

  constructor(
    private readonly preview: Shower,
    /** What to say of a note whose filters did not do it ("": they did). */
    private readonly say: (tab: FilteredTab, words: string) => void,
  ) {}

  /** Shows `r`, the newest rendering of `tab`'s note; `e`: the event that
   * made it of the one before, when that was given here too. */
  show(tab: FilteredTab, r: Rendering, e?: RenderedEvent): void {
    if (r.filter === undefined) {
      const was = this.note;
      this.leave();
      tab.filtered = null;
      if (was !== null) this.say(tab, "");
      this.preview.setHead([]);
      this.preview.show(tab.path, r.html, r.blocks, was === null ? e?.keep : undefined, r.inner);
      return;
    }
    const n = this.note;
    if (n === null || n.tab !== tab || e?.keep === undefined) this.begin(tab, r);
    else this.edited(n, r, e, e.keep);
    if (this.note !== null) void this.pump(this.note);
  }

  /** Nothing of this is shown any more. */
  clear(): void {
    this.leave();
    this.preview.clear();
  }

  private leave(): void {
    if (this.note?.timer != null) clearTimeout(this.note.timer);
    this.note = null;
  }

  private begin(tab: FilteredTab, r: Rendering): void {
    const was = this.note?.tab === tab ? this.note : null;
    this.leave();
    const n: Note = {
      tab,
      latest: r,
      edits: [],
      opened: false,
      titled: false,
      made: null,
      // (what is shown of this note stays, but no piece of it is known to
      // be one of the new ones)
      shown: null,
      shownFor: null,
      kept: null,
      shape: 0,
      shownShape: 0,
      typed: null,
      alone: new Map(),
      plain: was?.plain ?? false,
      stopped: false,
      givenUp: false,
      busy: false,
      timer: null,
    };
    this.note = n;
    const kept = tab.filtered;
    if (kept !== null && kept.version === r.version && kept.pieces.length === r.blocks.length / 3) {
      this.preview.setHead(kept.head);
      this.display(n, kept.pieces);
    } else if (was === null || was.shown === null) {
      n.timer = setTimeout(() => {
        if (this.note === n && n.shown === null) this.unfiltered(n);
      }, PATIENCE);
    }
  }

  /** The core replaced a run of pieces. */
  private edited(n: Note, r: Rendering, e: RenderedEvent, [head, tail]: readonly [number, number]): void {
    const before = n.latest.blocks.length / 3;
    const added = r.blocks.length / 3 - head - tail;
    n.latest = r;
    n.stopped = n.givenUp;
    n.edits.push({ head, tail, added, trees: added > 0 && (e.trees ?? []).length !== added ? null : (e.trees ?? []) });
    n.kept = n.kept === null ? [head, tail] : [Math.min(n.kept[0], head), Math.min(n.kept[1], tail)];
    const one = added === 1 && before - head - tail === 1;
    if (!one) {
      if (added !== 0 || before !== head + tail) {
        n.shape++;
        n.typed = null;
        n.alone.clear();
      }
    } else if (n.typed?.at !== head) n.typed = { at: head, same: null };
    if (n.plain || (n.made === null && n.shown !== null && n.tab.filtered === null)) this.unfiltered(n);
    else if (one && n.typed?.same === true) this.makeAlone(n, head, e.trees?.[0]);
  }

  private unfiltered(n: Note): void {
    n.plain = true;
    this.preview.setHead([]);
    this.display(n, piecesOf(n.latest));
  }

  /** Shows `pieces`, which are the newest text's. */
  private display(n: Note, pieces: string[]): void {
    const { blocks, inner } = n.latest;
    const now = blocks.slice();
    pieces.forEach((p, i) => (now[3 * i] = p.length));
    let keep: [number, number] | undefined;
    const changed: number[] = [];
    const was = n.shown;
    if (was !== null) {
      const most = Math.min(was.length, pieces.length);
      const head = Math.min(n.kept?.[0] ?? most, most);
      const tail = Math.min(n.kept?.[1] ?? 0, most - head);
      keep = [head, tail];
      for (let i = 0; i < head; i++) if (was[i] !== pieces[i]) changed.push(i);
      for (let i = pieces.length - tail; i < pieces.length; i++) if (was[i - pieces.length + was.length] !== pieces[i]) changed.push(i);
    }
    // (nothing to show: most of what is behind a key. The preview would
    // measure every block of a long note again)
    if (keep !== undefined && n.kept === null && changed.length === 0 && n.shownFor === n.latest) return;
    n.shown = pieces;
    n.shownFor = n.latest;
    n.kept = null;
    n.shownShape = n.shape;
    this.preview.show(n.tab.path, pieces.join(""), now, keep, inner, changed);
  }

  /** What the filters made, as pieces of the preview. */
  private composed(n: Note): string[] {
    const { pieces, end } = n.made!;
    const out = pieces.slice();
    if (end !== "") out[out.length - 1] += `\n${end}`;
    return out;
  }

  /** Runs passes until the newest text is through. One at a time. */
  private async pump(n: Note): Promise<void> {
    if (n.busy) return;
    n.busy = true;
    try {
      while (this.note === n && !n.stopped && (!n.opened || n.edits.length > 0)) await this.turn(n);
    } finally {
      n.busy = false;
    }
  }

  private async turn(n: Note): Promise<void> {
    const filter = n.latest.filter!;
    const steps: Step[] = [];
    for (const name of filter.run) {
      const s = stepOf(name, ["html"]);
      if (s === null) return this.failed(n, name, "not fetched");
      steps.push(s);
    }
    const version = n.latest.version;
    const raw = n.latest;
    let answer: NoteAnswer;
    if (!n.opened || n.edits.some((e) => e.trees === null)) {
      const t = await this.trees(n.tab.path);
      if (this.note !== n) return;
      if (t === null) return this.failed(n, filter.run[0]!, "not fetched");
      if (t.version !== n.latest.version) {
        // (typed meanwhile, or its rendering is on its way here)
        await new Promise((r) => setTimeout(r, AGAIN));
        return;
      }
      if (t.trees.length !== n.latest.blocks.length / 3) return this.failed(n, filter.run[0]!, "broke");
      n.edits = [];
      n.opened = true;
      n.titled = t.trees[0] === "[]";
      const latest = n.latest;
      answer = await this.whole.note(steps, WRITER, { note: "open", meta: latest.filter!.meta, trees: t.trees });
      this.took(n, filter.run, answer, latest, []);
      return;
    }
    const edits = n.edits;
    n.edits = [];
    let count = n.made!.pieces.length;
    const sent = edits.map((e): [number, number, string[]] => {
      const to = count - e.tail;
      count += e.added - (to - e.head);
      if (e.head === 0 && e.added > 0) n.titled = e.trees![0] === "[]";
      return [e.head, to, e.trees!];
    });
    const [first] = sent;
    const typed = sent.length === 1 && first![1] === first![0] + 1 && first![2].length === 1 ? n.typed : null;
    const ask = typed !== null && typed.same !== true && typed.at === first![0] && first![2][0] !== "null" && first![2][0] !== "[]";
    answer = await this.whole.note(steps, WRITER, { note: "edit", meta: filter.meta, edits: sent, ...(ask ? { typed: typed.at } : {}) }, (made) => {
      if (this.note !== n || n.typed !== typed || typed === null) return;
      typed.same = true;
      this.placed(n, typed.at, version, made);
    });
    if (ask && n.typed === typed && answer.why === null) typed.same = answer.same;
    this.took(n, filter.run, answer, raw, sent);
  }

  /** The answer of a pass over the text of `raw`. */
  private took(n: Note, run: readonly string[], a: NoteAnswer, raw: Rendering, sent: [number, number, string[]][]): void {
    if (this.note !== n) return;
    if (a.why !== null) return this.failed(n, run[a.at] ?? "", a.why, a.said[a.at]);
    const pieces = n.made?.pieces ?? [];
    for (const [from, to, trees] of sent) pieces.splice(from, to - from, ...trees.map(() => ""));
    const plain = piecesOf(raw);
    a.changed.forEach((i, k) => (pieces[i] = this.joined(n, i, a.html[k]!, plain)));
    n.made = { version: raw.version, pieces, notes: a.notes, end: a.end, head: a.head };
    for (const [i, x] of n.alone) {
      if (x.version > raw.version) continue;
      // (made alone it was not what it is in the note)
      if (x.version === raw.version && n.typed?.at === i && x.html !== pieces[i]) n.typed.same = null;
      n.alone.delete(i);
    }
    // the text went on: what is typed in stays as it is shown, unless
    // blocks came or went
    const done = n.edits.length === 0;
    if (!done && n.edits.some((e) => e.added !== 1 || n.latest.blocks.length / 3 - e.head - e.tail !== 1)) return;
    if (!done && n.latest.blocks.length !== raw.blocks.length) return;
    const now = this.composed(n);
    const same = n.shown !== null && n.shownShape === n.shape && !n.plain;
    for (const e of n.edits) {
      const made = n.alone.get(e.head);
      if (made !== undefined) now[e.head] = made.html;
      else if (same) now[e.head] = n.shown![e.head]!;
    }
    if (n.timer !== null) clearTimeout(n.timer);
    n.timer = null;
    n.plain = false;
    this.preview.setHead(a.head);
    this.display(n, now);
    if (done) n.tab.filtered = { version: raw.version, pieces: now, head: a.head };
    this.say(n.tab, "");
  }

  /** Piece `i`'s HTML: the filters', with the title's own before it. */
  private joined(n: Note, i: number, html: string, plain: readonly string[]): string {
    const made = html === "" ? "" : i === 0 ? html : `\n${html}`;
    return i === 0 && n.titled ? (plain[0] ?? "") + (html === "" ? "" : `\n${html}`) : made;
  }

  private failed(n: Note, filter: string, why: Why, said?: string): void {
    if (this.note !== n) return;
    // (its blocks are asked for again with the next key)
    n.opened = false;
    n.made = null;
    n.typed = null;
    n.alone.clear();
    n.stopped = true;
    n.givenUp = why !== "not fetched" && why !== "failed" && why !== "moved";
    n.tab.filtered = null;
    this.unfiltered(n);
    const last = said?.trim().split("\n").at(-1)?.slice(0, 200) ?? "";
    this.say(n.tab, `The preview is without ${filter.replace(/^.*\//, "") || "its filters"}: it ${WORDS[why]}${last === "" ? "" : ` (${last})`}.`);
  }

  private async trees(path: string): Promise<{ version: number; trees: string[] } | null> {
    try {
      const r = await fetch(serverAddress(`tree/${path.split("/").map(encodeURIComponent).join("/")}`));
      if (!r.ok) return null;
      return { version: Number(r.headers.get("x-panda-version")), trees: (await r.text()).split("\n") };
    } catch {
      return null;
    }
  }

  /** The piece typed in, through the filters alone: the newest only. */
  private makeAlone(n: Note, at: number, tree: string | undefined): void {
    if (tree === undefined || tree === "null" || tree === "[]" || n.made === null) return;
    const { version, filter } = n.latest;
    const { shape } = n;
    const before = n.made.notes.slice(0, at).reduce((a, b) => a + b, 0);
    const make = async (): Promise<void> => {
      const steps = filter!.run.map((name) => stepOf(name, ["html"])!);
      const made = await this.quick.alone(steps, WRITER, { note: "alone", meta: filter!.meta, tree, before });
      if (made !== null && this.note === n && n.shape === shape) this.placed(n, at, version, made);
    };
    this.nextAlone = make;
    if (this.makingAlone) return;
    this.makingAlone = true;
    void (async () => {
      while (this.nextAlone !== null) {
        const next = this.nextAlone;
        this.nextAlone = null;
        await next();
      }
      this.makingAlone = false;
    })();
  }

  /** A piece made alone, of the text `version`: shown at once. */
  private placed(n: Note, at: number, version: number, piece: NotePiece): void {
    if (n.made === null || n.made.version >= version || n.plain || n.shown === null || n.shownShape !== n.shape) return;
    if ((n.alone.get(at)?.version ?? -1) >= version) return;
    const html = this.joined(n, at, piece.html, []);
    n.alone.set(at, { version, html });
    const now = n.shown.slice();
    // (the last piece has the footnotes after it when a filter made them)
    now[at] = at === now.length - 1 && n.made.end !== "" ? `${html}\n${n.made.end}` : html;
    this.display(n, now);
  }
}

// A note's filters, kept up with typing (DESIGN, "Filters in the preview"):
// the other half of the sealed frame's Worker (runner-worker.js), which has
// `run`, `modules`, `encoder` and `decoder`.
//
// The Worker keeps the note's blocks as the core gave them, a list of
// pandoc's JSON for each piece of the preview, and what the filters made of
// each. A pass puts the whole note through the filters, finds the pieces
// that came out otherwise than last time, and writes those as HTML
// (crates/panda-pieces). Which blocks came of which piece is told by a mark
// before each: a raw block of a format that no filter knows.
"use strict";

/** The marks' format: no note can have written it. */
const MARK = `panda-${Array.from(crypto.getRandomValues(new Uint8Array(12)), (b) => b.toString(16).padStart(2, "0")).join("")}`;
const markOf = (text) => `{"t":"RawBlock","c":["${MARK}","${text}"]}`;
const documentOf = (meta, blocks) => `{"pandoc-api-version":[1,23,1],"meta":${meta},"blocks":[${blocks}]}`;

/** A filter did not do it: what the page is told. */
class Failed extends Error {
  constructor(why, at, said) {
    super(why);
    this.at = at;
    this.said = said;
  }
}

let note = null;

/** A list's items, as text: `[a,b]` as `a,b`. */
const itemsOf = (list) => list.slice(1, -1);

/** `input` through the steps `m` names. */
function through(m, input) {
  const said = [];
  for (const [at, step] of m.steps.entries()) {
    const r = run(modules.get(step.key), step.args, step.env, input, m.limits);
    said.push(r.said);
    if (r.why !== null) throw new Failed(r.why, at, said);
    input = r.out;
  }
  return decoder.decode(input);
}

/** The program that writes HTML (the last to blame: `at` past the filters). */
function written(m, args, text) {
  const r = run(modules.get(m.writer), ["pieces", ...args], {}, encoder.encode(text), m.limits);
  if (r.why !== null) throw new Failed(r.why, m.steps.length, [r.said]);
  return decoder.decode(r.out);
}

/** The pieces' HTML and notes; `list`: each piece's blocks as text, and the
 * footnotes before it. */
function htmlOf(m, list) {
  if (list.length === 0) return [];
  const blocks = list.map(([items, before]) => markOf(before) + (items === "" ? "" : `,${items}`)).join(",");
  return JSON.parse(written(m, [MARK], documentOf("{}", blocks)));
}

/** The document that came out: its metadata, and each piece's blocks as
 * text. */
function parted(out, pieces) {
  // (as our own filters write it, without reading 20 MB of JSON)
  const at = out.indexOf('"blocks":[');
  const metaAt = out.indexOf('"meta":');
  if (metaAt >= 0 && metaAt < at && out.startsWith(markOf(0), at + 10) && out.endsWith("]}")) {
    const items = [];
    let p = at + 10;
    for (let i = 0; i < pieces; i++) {
      const next = i + 1 < pieces ? out.indexOf(`,${markOf(i + 1)}`, p) : out.length - 2;
      if (next < 0) break;
      items.push(out.slice(p + markOf(i).length + 1, next));
      p = next + 1;
    }
    if (items.length === pieces) return { meta: JSON.parse(out.slice(metaAt + 7, at - 1)), items };
  }
  const doc = JSON.parse(out);
  const items = [];
  for (const b of doc.blocks) {
    if (b.t === "RawBlock" && b.c[0] === MARK && b.c[1] === String(items.length)) items.push([]);
    else if (items.length === 0) throw new Failed("moved", 0, []);
    else items.at(-1).push(JSON.stringify(b));
  }
  if (items.length !== pieces) throw new Failed("moved", 0, []);
  return { meta: doc.meta, items: items.map((list) => list.join(",")) };
}

/** The raw HTML of a metadata's `header-includes`: the styles that the
 * filters' output needs. */
function headOf(meta) {
  const found = [];
  const walk = (x) => {
    if (Array.isArray(x)) x.forEach(walk);
    else if (typeof x !== "object" || x === null) return;
    else if (x.t === "RawBlock" || x.t === "RawInline") {
      if (x.c[0] === "html") found.push(x.c[1]);
    } else walk(x.c);
  };
  walk(meta["header-includes"]);
  return found;
}

/** One piece's blocks through the filters, with no other piece there. */
function alone(m, items) {
  const blocks = markOf(0) + (items === "" ? "" : `,${items}`);
  return parted(through(m, encoder.encode(documentOf(m.meta ?? note.meta, blocks))), 1).items[0];
}

/** The whole note through the filters, and what came out otherwise. */
function pass(m) {
  const marks = note.blocks.map((items, i) => markOf(i) + (items === "" ? "" : `,${items}`));
  const { meta, items } = parted(through(m, encoder.encode(documentOf(note.meta, marks.join(",")))), note.blocks.length);
  const own = new Set(headOf(JSON.parse(note.meta)));
  const changed = new Set();
  // (each `{ html, notes, before }`; what a pass that fails made is lost)
  const made = note.made.slice();
  let notesChanged = false;
  let todo = [];
  items.forEach((x, i) => x !== note.last[i] && todo.push(i));
  // A piece is written again when more or fewer footnotes come before it.
  // How many a new piece has is known once it is written: a second round
  // at most
  for (let first = true; first || todo.length > 0; first = false) {
    let before = 0;
    const befores = items.map((x, i) => {
      const n = before;
      before += first && todo.length > 0 && x !== note.last[i] ? x.split('{"t":"Note"').length - 1 : (made[i]?.notes.length ?? 0);
      return n;
    });
    if (first) for (const [i, x] of made.entries()) if (x !== null && items[i] === note.last[i] && x.notes.length > 0 && x.before !== befores[i]) todo.push(i);
    const out = htmlOf(m, todo.map((i) => [items[i], befores[i]]));
    todo.forEach((i, k) => {
      if (out[k].notes.length > 0 || (made[i]?.notes.length ?? 0) > 0) notesChanged = true;
      made[i] = { ...out[k], before: befores[i] };
      changed.add(i);
    });
    before = 0;
    todo = [];
    made.forEach((x, i) => {
      if (x.notes.length > 0 && x.before !== before) todo.push(i);
      before += x.notes.length;
    });
  }
  if (notesChanged || note.gone) note.end = written(m, ["--notes"], JSON.stringify(made.flatMap((x) => x.notes)));
  note.gone = false;
  note.last = items;
  note.made = made;
  const list = [...changed].sort((a, b) => a - b);
  return {
    changed: list,
    html: list.map((i) => made[i].html),
    notes: made.map((x) => x.notes.length),
    end: note.end,
    head: headOf(meta).filter((s) => !own.has(s)),
  };
}

function edit(from, to, items) {
  if (note.made.slice(from, to).some((x) => x !== null && x.notes.length > 0)) note.gone = true;
  note.blocks.splice(from, to - from, ...items);
  note.last.splice(from, to - from, ...items.map(() => null));
  note.made.splice(from, to - from, ...items.map(() => null));
}

/** What the page asks of a note; `say` answers it, and may be called twice
 * (`early`: the typed piece, before the whole). */
function noteMessage(m, say) {
  // (a `null` tree is the footnotes': no block)
  const read = (trees) => trees.map((t) => (t === "null" ? "" : itemsOf(t)));
  try {
    if (m.note === "alone") {
      const [made] = htmlOf(m, [[alone(m, itemsOf(m.tree)), m.before]]);
      say({ why: null, made });
      return;
    }
    if (m.note === "open") {
      const blocks = read(m.trees);
      note = { meta: m.meta, blocks, last: blocks.map(() => null), made: blocks.map(() => null), end: "", gone: false };
    }
    if (m.meta !== undefined && m.meta !== note.meta) note.meta = m.meta;
    // the one piece typed in: does it come out alone as it does in the note?
    let same = null;
    if (m.typed !== undefined) {
      const i = m.typed;
      const was = note.last[i];
      same = was !== null && alone(m, note.blocks[i]) === was;
      if (same) {
        const [made] = htmlOf(m, [[alone(m, itemsOf(m.edits[0][2][0])), note.made[i].before]]);
        say({ early: true, made });
      }
    }
    for (const [from, to, trees] of m.edits ?? []) edit(from, to, read(trees));
    say({ why: null, same, ...pass(m) });
  } catch (e) {
    if (e instanceof Failed) say({ why: e.message, at: e.at, said: e.said });
    else say({ why: "broke", at: 0, said: [String(e)] });
  }
}

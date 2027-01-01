// What the page remembers (DESIGN, "What the page remembers"): whether the
// files show, whether the preview does, the right sidebar's panel or
// closed, the view's switches (spelling's among them), the
// event record's switch, the last note of the library, the files opened last
// (the start screen's), its open tabs (for a
// fresh page: a relaunch, a new window), whether its notes in a para site
// show the Site view in place of the preview, its open notes' folded
// headings, and (power mode) the
// address of the Jupyter server last connected to, never its token. The core keeps
// them in the data folder of its device, sends them with `hello` and is
// told each change (`remember`), so that a browser that forgets its
// storage at every start (the macOS application's web view) finds them
// again. This module is the one place in the page that knows where they
// are kept.
//
// The browser's storage keeps a copy, read at the page's start, so that the
// page is drawn as it was left before the core answers; the core's values
// are the truth, taken once, at the first `hello` (later ones, after a
// reconnection, would change what the person sees while they work). A
// change made before that first `hello` wins over the core's. A server
// that keeps nothing (`panda serve --no-memory`: its `hello` has no
// `memory`) leaves the browser's copy as the only one, as before.
// Storage can be missing, full or refused (a private window): then the
// copy is lost, nothing else.

/** The values the page remembers; each module reads and watches its own. */
export type Key = "left" | "preview" | "panel" | "markup" | "follow" | "whitespace" | "spelling" | "record" | "last" | "recent" | "tabs" | "jupyter" | "site" | "folds";

const KEYS: readonly Key[] = ["left", "preview", "panel", "markup", "follow", "whitespace", "spelling", "record", "last", "recent", "tabs", "jupyter", "site", "folds"];
/** The keys whose values are the library's (the core keeps them in the
 * library's folder of its data folder; the browser's copy is named after the
 * library). */
const OF_THE_LIBRARY: ReadonlySet<Key> = new Set(["last", "recent", "tabs", "site", "folds"]);
/** The keys with no copy in the browser's storage: the core's alone. The
 * open tabs are read at the first `hello` only, so a copy would draw nothing
 * sooner; and a server that keeps nothing (`--no-memory`) restores no tabs
 * at a fresh page (a reload still does: the browser tab's own storage). */
const NOT_COPIED: ReadonlySet<Key> = new Set(["tabs"]);

const PREFIX = "panda:";

/** The values as the page has them now. */
const values = new Map<Key, string>();
/** Changes not yet acknowledged by the core, sent when it can be told. */
const pending = new Map<Key, string>();
const watchers = new Map<Key, Set<(value: string) => void>>();
/** The library's name, once `hello` gave it (the copy of a library's value is
 * under it: `panda:last:NAME`, as before the core kept them). */
let library: string | null = null;
/** Whether the core keeps the values (its `hello` had `memory`). */
let kept = false;
/** Whether the core's values were taken (at the first `hello`). */
let taken = false;
/** Tells the core a value: true when kept, false when refused; rejected
 * when the connection was lost before the answer. */
let send: ((key: Key, value: string) => Promise<boolean>) | null = null;
let sending = false;

function copyKey(key: Key): string | null {
  if (NOT_COPIED.has(key)) return null;
  if (!OF_THE_LIBRARY.has(key)) return PREFIX + key;
  return library === null ? null : `${PREFIX}${key}:${library}`;
}

function readCopy(key: Key): string | null {
  const k = copyKey(key);
  if (k === null) return null;
  try {
    return window.localStorage.getItem(k);
  } catch {
    return null;
  }
}

function writeCopy(key: Key, value: string): void {
  const k = copyKey(key);
  if (k === null) return;
  try {
    window.localStorage.setItem(k, value);
  } catch {
    // not copied: drawn as the default at the next start, until the core
    // answers
  }
}

for (const k of KEYS) {
  const v = readCopy(k);
  if (v !== null) values.set(k, v);
}
// A copy from before 2026-11-28 has the one right side (`right`: a panel,
// the preview among them, or `closed`): it is the preview's switch and the
// right sidebar's panel now, as the core maps its own (memory.rs).
{
  let right: string | null = null;
  try {
    right = window.localStorage.getItem(`${PREFIX}right`);
  } catch {
    // (no storage: nothing to map)
  }
  if (right !== null) {
    const [preview, panel] = fromRight(right);
    if (!values.has("preview")) values.set("preview", preview);
    if (!values.has("panel")) values.set("panel", panel);
  }
}

/** The one right side of before as the preview's switch and the right
 * sidebar's panel: `preview`, the preview shown and the sidebar closed;
 * `closed`, both closed; a panel (the history), the sidebar on it with the
 * preview shown. */
export function fromRight(right: string): [string, string] {
  if (right === "closed") return ["hidden", "closed"];
  if (right === "preview") return ["shown", "closed"];
  return ["shown", right];
}

/** The value remembered under `key`, or null. */
export function recall(key: Key): string | null {
  return values.get(key) ?? null;
}

/** Remembers `value` under `key`: at once in the page, in the browser's
 * copy, and at the core as soon as it can be told. */
export function remember(key: Key, value: string): void {
  values.set(key, value);
  writeCopy(key, value);
  pending.set(key, value);
  flush();
}

/** Calls `f` when the core's value of `key` replaces the one the page
 * started with (at the first `hello`). */
export function watch(key: Key, f: (value: string) => void): void {
  let set = watchers.get(key);
  if (set === undefined) watchers.set(key, (set = new Set()));
  set.add(f);
}

/** How the core is told a value (`remember`): main.ts gives it. */
export function connect(sender: (key: Key, value: string) => Promise<boolean>): void {
  send = sender;
}

/** A `hello` came (every connection): the library's values, and, the first
 * time, the core's values in place of the copy's. What the page holds that
 * the core does not (a change made meanwhile, or a browser's copy from
 * before the core kept them) is sent to it. */
export function hello(answer: { library: string; memory?: Record<string, string> }): void {
  if (library === null) {
    library = answer.library;
    for (const k of OF_THE_LIBRARY) {
      const v = readCopy(k);
      if (v !== null && !pending.has(k)) values.set(k, v);
    }
  }
  const core = answer.memory;
  kept = core !== undefined;
  if (core !== undefined && !taken) {
    taken = true;
    for (const k of KEYS) {
      if (pending.has(k)) continue;
      const v = core[k];
      if (v === undefined) {
        const mine = values.get(k);
        if (mine !== undefined) pending.set(k, mine);
        continue;
      }
      if (values.get(k) === v) continue;
      values.set(k, v);
      writeCopy(k, v);
      for (const f of watchers.get(k) ?? []) f(v);
    }
  }
  if (!kept) pending.clear();
  sending = false;
  flush();
}

/** Sends what the core was not told yet, one at a time; a value lost with
 * the connection is sent after the next `hello`. */
function flush(): void {
  if (!kept || sending || send === null) return;
  const next = pending.entries().next();
  if (next.done === true) return;
  const [key, value] = next.value;
  sending = true;
  // kept, or refused (a value the core does not allow: not sent again);
  // lost with the connection: sent after the next `hello`
  send(key, value).then(
    () => {
      if (pending.get(key) === value) pending.delete(key);
      sending = false;
      flush();
    },
    () => {},
  );
}

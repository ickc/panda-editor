// The event record (DESIGN, "The event record"): a small debugging aid a
// person turns on (the command "Turn the event record on or off"), off
// otherwise, when it costs one test per call. While on, the page keeps
// its last events in memory (commands by name, modes opened and closed
// and why, messages by kind, connection changes), and "Save a report"
// gives them as a file to attach to an issue.
//
// What is never recorded: the note's text, a message's text, what is
// typed. A note's path is recorded as "note 1", "note 2"… (`alias`), in
// the order the record first met it: enough to tell notes apart, nothing
// of their names. Callers pass names of the page's own (a command's, a
// dialog's, a reason's) and counts, never text from a note or a person.
//
// The table editor calls `record("closed", { mode: "table-editor", why })`
// when it closes, as it does when it opens and when it refuses.

/** What an event says: short words of the page's, numbers, switches. */
export type Detail = Readonly<Record<string, string | number | boolean>>;

interface Entry {
  /** Milliseconds since the record was turned on. */
  t: number;
  what: string;
  detail: Detail | undefined;
}

/** The record's bound: the last this many events. */
export const MAX_ENTRIES = 1000;

let on = false;
let since = Date.now();
let entries: Entry[] = [];
let dropped = 0;
let aliases = new Map<string, string>();
const watchers: ((on: boolean) => void)[] = [];

/** Records an event, when the record is on (else does nothing). */
export function record(what: string, detail?: Detail): void {
  if (!on) return;
  entries.push({ t: Date.now() - since, what, detail });
  if (entries.length > MAX_ENTRIES) {
    entries.shift();
    dropped++;
  }
}

/** A note's path as the record has it: "note 1", "note 2"… ("" stays
 * ""). The map lives while the record is on, in memory only. */
export function alias(path: string): string {
  if (path === "") return "";
  let a = aliases.get(path);
  if (a === undefined) {
    a = `note ${aliases.size + 1}`;
    if (on) aliases.set(path, a);
  }
  return a;
}

export function recording(): boolean {
  return on;
}

/** Turns the record on (a new, empty one) or off (what it held is
 * forgotten). (main.ts remembers it for this browser.) */
export function setRecording(value: boolean): void {
  on = value;
  since = Date.now();
  entries = [];
  dropped = 0;
  aliases = new Map();
  if (value) record("record on");
  for (const w of watchers) w(value);
}

/** `f` is called when the record is turned on or off (and now, with
 * whether it is on). */
export function whenRecording(f: (on: boolean) => void): void {
  watchers.push(f);
  f(on);
}

/** What the report says of where it was made. */
export interface Place {
  /** The browser's own description of itself. */
  agent: string;
  width: number;
  height: number;
  narrow: boolean;
}

/** The report: plain text, a line an event. */
export function report(place: Place, now = Date.now()): string {
  const out = [
    "Panda: a report of the page's events",
    `made: ${new Date(now).toISOString()}`,
    `browser: ${place.agent}`,
    `window: ${place.width}×${place.height}${place.narrow ? ", one pane at a time" : ""}`,
  ];
  if (!on) {
    out.push(
      "record: off. Turn it on (the command “Turn the event record on or off”), do again what went wrong, then save a report.",
    );
    return out.join("\n") + "\n";
  }
  out.push(
    `record: on since ${new Date(since).toISOString()}; ${entries.length} events${dropped > 0 ? `, the ${dropped} oldest left out` : ""}`,
    "No note's text and no message's text is in this report; notes are named note 1, note 2… in the order the record met them.",
    "",
  );
  for (const e of entries) {
    const d = e.detail === undefined ? "" : Object.entries(e.detail).map(([k, v]) => ` ${k}=${clean(String(v))}`).join("");
    out.push(`+${(e.t / 1000).toFixed(3)} s  ${e.what}${d}`);
  }
  return out.join("\n") + "\n";
}

/** One line, a bounded length: a value never breaks the report's lines. */
function clean(v: string): string {
  const one = v.replace(/\s+/g, " ");
  return one.length > 80 ? `${one.slice(0, 79)}…` : one;
}

/** The file's name: the day and time, nothing else. */
export function reportName(now = Date.now()): string {
  return `panda-report-${new Date(now).toISOString().slice(0, 19).replace(/:/g, "-")}.txt`;
}

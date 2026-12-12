// Format Document (DESIGN, "Formatting"): the core formats its copy of the
// text at a version and answers the edits (formatdoc's `format` request);
// the page applies them as one transaction of its own (editor.ts,
// `Session.format`). Text typed while the request was in flight is kept:
// the edits are moved over it, and an edit that touches it is dropped
// (nothing typed is lost; formatting again picks up what was dropped).
//
// Nothing here knows the page: Node tests it as it is
// (ui/tests/formatdoc.test.mjs).

import type { ChangeSet, ChangeSpec } from "@codemirror/state";

/** An edit of the core's: UTF-16 places of the text it was worked out on. */
export interface CoreEdit {
  from: number;
  to: number;
  insert: string;
}

/** The core's edits (in the text's order, apart) as changes of the text
 * now, `since` being every change made since the version they were
 * worked out on: each moved over it, and dropped when it touches it. */
export function editsNow(edits: readonly CoreEdit[], since: ChangeSet): { changes: ChangeSpec[]; dropped: number } {
  const changes: ChangeSpec[] = [];
  let dropped = 0;
  for (const e of edits) {
    if (!since.empty && since.touchesRange(e.from, e.to) !== false) {
      dropped++;
      continue;
    }
    // (untouched: nothing was typed at its ends, so either side maps)
    const from = since.mapPos(e.from, 1);
    const to = e.from === e.to ? from : since.mapPos(e.to, -1);
    changes.push({ from, to, insert: e.insert });
  }
  return { changes, dropped };
}

/** The effective `format_on_save`: the library's, else the person's (off
 * by default). */
export function formatsOnSave(library: "on" | "off" | undefined, person: "on" | "off" | undefined): boolean {
  return (library ?? person ?? "off") === "on";
}

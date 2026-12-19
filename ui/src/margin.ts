// The gap kept around the cursor (DESIGN, "Typing near the bottom"):
// when a key moves the cursor (typing, the arrows,
// a command) the editor scrolls so that its line keeps three lines of text
// between it and the bottom of the editor, and the top, as Zed's
// `vertical_scroll_margin` does. Scrolling by the wheel or the trackpad
// puts any line anywhere; the gap comes back at the next key. In a short
// editor (a phone's keyboard up) the gap is at most half of what is left
// beside the cursor's line, so that the cursor never stands still in a
// band too thin to see. The text has a page of room below its last line
// (the content's bottom padding, style.css, from `--room` here: VS Code's
// and Zed's "scroll beyond last line", where the
// gap alone still let the text bounce at a note's end on macOS), so the
// gap holds at the end of a note too and typing there never presses the
// end of what scrolls.
//
// CodeMirror's `cursorScrollMargin` is the margin of what keys scroll into
// view (a transaction's `scrollIntoView`); explicit scrolls (a heading
// chosen in Contents put at the top, a search's match in the middle) keep
// their own places.

import { type Extension, StateEffect, StateField } from "@codemirror/state";
import { EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";

/** The gap's size in lines, where the editor is tall enough. */
export const GAP_LINES = 3;

/** The gap in pixels for an editor `height` pixels tall whose lines are
 * `line` pixels: `GAP_LINES` lines, or fewer in a short editor (at most
 * half the lines beside the cursor's own). */
export function gapFor(height: number, line: number): number {
  if (line <= 0) return 0;
  const lines = Math.floor(height / line);
  return Math.max(0, Math.min(GAP_LINES, Math.floor((lines - 1) / 2))) * line;
}

/** The room below the last line for an editor `height` pixels tall whose
 * lines are `line` pixels: a page less a line, so that the last line can
 * be scrolled to the top (VS Code's and Zed's convention). */
export function roomFor(height: number, line: number): number {
  return Math.max(0, Math.round(height - line));
}

interface Kept {
  gap: number;
  room: number;
}

const setGap = StateEffect.define<Kept>();
const gapField = StateField.define<Kept>({
  create: () => ({ gap: 0, room: 0 }),
  update: (kept, tr) => tr.effects.reduce((k, e) => (e.is(setGap) ? e.value : k), kept),
  provide: (f) => [
    EditorView.cursorScrollMargin.from(f, (k) => ({
      x: 5,
      y: Math.max(5, k.gap),
    })),
    EditorView.contentAttributes.from(f, (k) => ({ style: `--room: ${k.room}px` })),
  ],
});

/** The gap kept now (pixels). */
export function cursorGap(view: EditorView): number {
  return Math.max(5, view.state.field(gapField, false)?.gap ?? 0);
}

/** Keeps the gap's size to the editor's height and line height. */
export const keptGap: Extension = [
  gapField,
  ViewPlugin.fromClass(
    class {
      constructor(readonly view: EditorView) {
        this.measure();
      }
      update(u: ViewUpdate): void {
        if (u.geometryChanged || u.heightChanged) this.measure();
      }
      measure(): void {
        this.view.requestMeasure({
          read: (view) => ({
            gap: gapFor(view.scrollDOM.clientHeight, view.defaultLineHeight),
            room: roomFor(view.scrollDOM.clientHeight, view.defaultLineHeight),
          }),
          write: (kept, view) => {
            const same = () => {
              const now = view.state.field(gapField);
              return now.gap === kept.gap && now.room === kept.room;
            };
            // (no update is allowed during a measure: right after it)
            if (!same()) queueMicrotask(() => same() || view.dispatch({ effects: setGap.of(kept) }));
          },
        });
      }
    },
  ),
];

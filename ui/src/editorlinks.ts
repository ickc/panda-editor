// Links where one writes (DESIGN, "Links in the editor"): a link the
// cursor is in is followed by a command (`link.follow`), by Command-click
// (Ctrl-click elsewhere), or, after a touch, by a small button at the
// link; in a new tab by Command-Shift-click (Ctrl-Shift-click), as a
// browser's, or a command (`link.follow_new_tab`); and `[[` offers the library's notes, of which the one chosen is
// written as a Markdown link.
//
// Where a link is, and where it points, is the reader's to say: the spans
// the core sent (spans.ts, `linkAt`), not a grammar of this page's. What
// the link then does is the preview's rule, in main.ts (`follow`): one
// resolver for both.

import { acceptCompletion, autocompletion, type CompletionContext, type CompletionResult, pickedCompletion } from "@codemirror/autocomplete";
import { EditorSelection, type EditorState, type Extension, Prec, StateEffect, StateField } from "@codemirror/state";
import { EditorView, keymap, showTooltip, type Tooltip, type TooltipView } from "@codemirror/view";

import { rankPaths } from "./match";
import { dirOf, hrefOfDestination, markdownLink } from "./paths";
import type { LinkClick } from "./preview";
import { definitionsIn, linkAt, normalLabel, spansIn } from "./spans";
import { syntaxOf } from "./styling";
import { shownName } from "./tree";

/** A link of the text: where it points (as the preview would be told),
 * or why it points nowhere. */
export type EditorLink = LinkClick | { none: string };

/** The link at `pos` of the editor's text (touching counts), if the
 * reader found one there. */
export function linkAtPos(state: EditorState, pos: number): { link: EditorLink; from: number; to: number } | null {
  const syn = syntaxOf(state);
  if (syn === null) return null;
  const found = linkAt(syn.table, syn.names, syn.back.mapPos(pos, -1));
  if (found === null) return null;
  const from = syn.startOf(found.from);
  const to = syn.endOf(found.to);
  if (pos < from || pos > to) return null;
  const text = (at: readonly [number, number]) => {
    const [a, b] = [syn.startOf(at[0]), syn.endOf(at[1])];
    return b > a ? state.sliceDoc(a, b) : "";
  };
  const written = text(found.at);
  let link: EditorLink;
  switch (found.kind) {
    case "destination":
      link = { href: hrefOfDestination(written), wikilink: false };
      break;
    case "autolink":
      // (an address with no scheme and an `@` is an e-mail's)
      link = { href: !/^[a-z][a-z0-9+.-]*:/i.test(written) && written.includes("@") ? `mailto:${written}` : written, wikilink: false };
      break;
    case "wikilink":
      link = { href: written, wikilink: true };
      break;
    case "reference": {
      // `[text]()`: an inline link with no address
      if (state.sliceDoc(to - 1, to) === ")") {
        link = { href: "", wikilink: false };
        break;
      }
      const label = normalLabel(written);
      const d = definitionsIn(syn.table, syn.names).find((x) => normalLabel(text(x.label)) === label);
      link = d === undefined ? { none: `no definition of [${written}]` } : { href: hrefOfDestination(text(d.destination)), wikilink: false };
      break;
    }
  }
  return { link, from, to };
}

/** Whether the last pointer that touched the text was a finger (or a
 * pen): the button at a link is for those. */
const setTouch = StateEffect.define<boolean>();
const touched = StateField.define<boolean>({
  create: () => typeof matchMedia === "function" && matchMedia("(pointer: coarse)").matches,
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setTouch)) return e.value;
    return value;
  },
});

/** Whether the text has the focus (the button shows only then). */
const setFocus = StateEffect.define<boolean>();
const hasFocus = StateField.define<boolean>({
  create: () => false,
  update(value, tr) {
    for (const e of tr.effects) if (e.is(setFocus)) return e.value;
    return value;
  },
});

/** Following links: Command-click on an Apple keyboard, Ctrl-click on
 * any other (a plain click only places the cursor), with Shift in a new
 * tab; after a touch, a button at the link the cursor is in. `follow` is
 * the page's (the preview's rule). The key is the keymap's (`link.follow`,
 * main.ts). */
export function followLinks(follow: (link: EditorLink, newTab?: boolean) => void, apple: boolean): Extension {
  const button = (state: EditorState): { pos: number; href: string } | null => {
    if (!state.field(touched) || !state.field(hasFocus)) return null;
    const sel = state.selection;
    if (sel.ranges.length > 1 || !sel.main.empty) return null;
    const at = linkAtPos(state, sel.main.head);
    if (at === null) return null;
    return { pos: at.from, href: "href" in at.link ? at.link.href : "" };
  };
  const view = (v: EditorView): TooltipView => {
    const dom = document.createElement("div");
    dom.className = "pd-follow";
    const b = document.createElement("button");
    b.type = "button";
    b.textContent = "Open link";
    const where = document.createElement("span");
    where.className = "pd-follow-where";
    const go = (e: Event) => {
      e.preventDefault();
      const at = linkAtPos(v.state, v.state.selection.main.head);
      if (at !== null) follow(at.link);
    };
    // The text keeps the focus (the button is no place for it), and on a
    // phone the keyboard stays: as a task's box (drawing.ts), a touch is
    // refused, which makes no click, and its end follows, unless it moved.
    b.addEventListener("mousedown", (e) => e.preventDefault());
    b.addEventListener("click", go);
    let pressed: { x: number; y: number } | null = null;
    b.addEventListener(
      "touchstart",
      (e) => {
        const touch = e.touches[0];
        pressed = e.touches.length === 1 && touch !== undefined ? { x: touch.clientX, y: touch.clientY } : null;
        e.preventDefault();
      },
      { passive: false },
    );
    b.addEventListener("touchend", (e) => {
      const touch = e.changedTouches[0];
      const still = pressed !== null && touch !== undefined && Math.hypot(touch.clientX - pressed.x, touch.clientY - pressed.y) < 10;
      pressed = null;
      if (still) go(e);
      else e.preventDefault();
    });
    dom.append(b, where);
    const show = (state: EditorState) => {
      where.textContent = button(state)?.href ?? "";
    };
    show(v.state);
    return { dom, update: (u) => show(u.state) };
  };
  const tip = StateField.define<Tooltip | null>({
    create: () => null,
    update(value, tr) {
      const b = button(tr.state);
      if (b === null) return null;
      return value !== null && value.pos === b.pos ? value : { pos: b.pos, above: true, arrow: false, create: view };
    },
    provide: (f) => showTooltip.from(f),
  });
  return [
    touched,
    hasFocus,
    tip,
    EditorView.focusChangeEffect.of((_, focusing) => setFocus.of(focusing)),
    EditorView.domEventHandlers({
      pointerdown(e, v) {
        const touch = e.pointerType === "touch" || e.pointerType === "pen";
        if (touch !== v.state.field(touched)) v.dispatch({ effects: setTouch.of(touch) });
        return false;
      },
      mousedown(e, v) {
        if (e.button !== 0 || e.altKey || !(apple ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey)) return false;
        const pos = v.posAtCoords({ x: e.clientX, y: e.clientY }, false);
        const at = pos === null ? null : linkAtPos(v.state, pos);
        if (at === null) return false;
        e.preventDefault();
        follow(at.link, e.shiftKey);
        return true;
      },
    }),
  ];
}

/** The styles in which `[[` is not the beginning of a link. */
const VERBATIM = new Set(["code", "code-block", "inline-math", "display-math", "raw-block", "raw-inline", "raw-html", "html-block", "raw-tex", "metadata", "html-comment"]);

function verbatimAt(state: EditorState, pos: number): boolean {
  const syn = syntaxOf(state);
  if (syn === null) return false;
  const at = syn.back.mapPos(pos, -1);
  return spansIn(syn.table, at, at).some((i) => {
    const name = syn.names[syn.table.style[i]!] ?? "";
    return VERBATIM.has(name) && syn.table.start[i]! < at && syn.table.end[i]! >= at;
  });
}

/** What `[[` and the query typed after it look like before the cursor. */
const OPENED = /\[\[[^[\]\n]*$/;

/** How many notes the list offers at once. */
const OFFERED = 50;

/** `[[` offers the library's notes (`files`), ranked as the quick open
 * ranks them (match.ts) by what is typed after it; the note chosen
 * replaces the `[[`, what was typed and the `]]` the editor closed it
 * with by a Markdown link to it from the note open (`here`). Tab and Enter
 * choose while the list is open, and only then; Escape closes it. */
export function noteCompletion(files: () => readonly string[], here: () => string): Extension {
  const source = (ctx: CompletionContext): CompletionResult | null => {
    const typed = ctx.matchBefore(OPENED);
    if (typed === null) return null;
    // (`![[` is an image's, or an embed's)
    if (ctx.state.sliceDoc(typed.from - 1, typed.from) === "!" || verbatimAt(ctx.state, typed.from)) return null;
    const query = typed.text.slice(2);
    return {
      from: typed.from + 2,
      filter: false,
      options: rankPaths(files(), query, OFFERED).map((path) => ({
        label: shownName(path),
        detail: dirOf(path),
        apply: (view, completion) => {
          const state = view.state;
          // `[[` and what was typed after it, before a cursor
          const typedAt = (head: number) => {
            const line = state.doc.lineAt(head);
            const m = OPENED.exec(line.text.slice(0, head - line.from));
            return m === null ? null : { from: line.from + m.index, text: m[0] };
          };
          const main = typedAt(state.selection.main.head);
          if (main === null) return;
          const insert = markdownLink(shownName(path), here(), path);
          // (at several cursors, at each where the same was typed; the
          // others are left as they are)
          view.dispatch(
            state.update(
              state.changeByRange((r) => {
                const at = r.empty ? typedAt(r.head) : null;
                if (at === null || at.text !== main.text) return { range: r };
                // the closers the editor put after `[[` (an `]]` right
                // after what was typed: closeBrackets adds two, or none)
                const to = state.sliceDoc(r.head, r.head + 2) === "]]" ? r.head + 2 : r.head;
                return { changes: { from: at.from, to, insert }, range: EditorSelection.cursor(at.from + insert.length) };
              }),
              { annotations: pickedCompletion.of(completion), scrollIntoView: true, userEvent: "input.complete" },
            ),
          );
        },
      })),
    };
  };
  return [
    autocompletion({
      override: [source],
      icons: false,
      tooltipClass: () => "pd-complete",
      // A list that `[[` opened is there to be chosen from: Enter or Tab
      // right after a keystroke chooses (CodeMirror waits 75 ms by
      // default, so that an Enter meant as a line break does not choose
      // from a list that has just appeared; here it would leave a line
      // break inside `[[…]]`).
      interactionDelay: 0,
      // and the list follows each keystroke at once (ranking the notes
      // takes well under a millisecond: match.ts), so that what Enter
      // chooses is what the list shows for all that was typed
      activateOnTypingDelay: 0,
      // (the list's own keys: Enter, the arrows, Escape, Page Up and Down,
      // while it is open)
      defaultKeymap: true,
    }),
    Prec.highest(keymap.of([{ key: "Tab", run: acceptCompletion }])),
  ];
}

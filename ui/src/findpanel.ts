// The find panel's look (DESIGN, "Icons"): CodeMirror's own panel, its
// words drawn as the icons VS Code's find box has. Next and previous are
// arrows, the three ways to match are buttons that stay pressed (still
// check boxes: their keys and what CodeMirror reads of them are its own),
// "all" is an icon, and Replace and Replace all keep their words, since no
// icon says which of the two it is. Each icon keeps its words as its
// name and its tooltip.

import { searchPanelOpen } from "@codemirror/search";
import { EditorState, type Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";

import { icon, iconButton, type IconName } from "./icons";

/** CodeMirror's words, as a person reads them. */
const WORDS = EditorState.phrases.of({
  next: "Next match",
  previous: "Previous match",
  all: "Select all matches",
  "match case": "Match case",
  regexp: "Regular expression",
  "by word": "Whole words",
  replace: "Replace",
  "replace all": "Replace all",
  close: "Close",
});

const BUTTONS: Record<string, IconName> = { next: "arrow-down", prev: "arrow-up", select: "select-all", close: "x" };
const SWITCHES: Record<string, IconName> = { case: "letter-case", re: "regex", word: "letter-w" };

/** Draws the panel's icons, once. */
function draw(panel: HTMLElement): void {
  if (panel.dataset["drawn"] !== undefined) return;
  panel.dataset["drawn"] = "";
  for (const [name, drawn] of Object.entries(BUTTONS)) {
    const b = panel.querySelector<HTMLElement>(`button[name="${name}"]`);
    if (b !== null) iconButton(b, drawn, b.getAttribute("aria-label") ?? b.textContent ?? "");
  }
  for (const [name, drawn] of Object.entries(SWITCHES)) {
    const box = panel.querySelector<HTMLInputElement>(`input[name="${name}"]`);
    const label = box?.parentElement;
    if (box == null || label == null) continue;
    const words = (label.textContent ?? "").trim();
    box.setAttribute("aria-label", words);
    label.title = words;
    label.className = "find-switch";
    label.replaceChildren(box, icon(drawn));
  }
}

/** The panel's words, and its icons each time it opens. */
export const findPanelLook: Extension = [
  WORDS,
  EditorView.updateListener.of((u) => {
    if (!searchPanelOpen(u.state) || searchPanelOpen(u.startState)) return;
    const panel = u.view.dom.querySelector<HTMLElement>(".cm-search");
    if (panel !== null) draw(panel);
  }),
];

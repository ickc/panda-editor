// A file of code or plain text in the editor (DESIGN, "Kinds, and files of
// text"), and the text view of a note or an outline (DESIGN, "Kinds and
// views"): the same editor as a note's, without Markdown's look (no styled
// spans, no hidden markup, nothing drawn in place), with line numbers in a
// muted gutter, one fixed-width font, and the whole text coloured by its
// language, found from the file's name (code.ts) and loaded when first
// met, with its retries. CodeMirror's own highlighting is used here: the
// document is the code, so its parser follows typing incrementally and
// parses only as far as the screen asks, which keeps a long file
// smooth. Its classes are the `tok-*` of grounds.css, the palette the code
// blocks of notes have. No completion, no linting: the language's parser
// and its indentation only (its `LanguageSupport.language`, not the
// extras its package adds).

import { indentUnit, type LanguageSupport, syntaxHighlighting } from "@codemirror/language";
import { Compartment, type Extension, Facet, StateEffect } from "@codemirror/state";
import { EditorView, highlightTrailingWhitespace, lineNumbers, ViewPlugin } from "@codemirror/view";
import { classHighlighter } from "@lezer/highlight";

import { onCodeArrived, supportForFile } from "./code";
import { whitespaceMarks } from "./whitespace";

/** The width of a level of indentation (commands.ts's `INDENT`). */
const UNIT = "    ";

/** A language's parser arrived: the text is coloured. */
const arrived = StateEffect.define<null>();

/** Whether the editor shows its text as text (the text view: a file of
 * text, a CSV file's text, a note or an outline shown as text): what is
 * drawn for a note, a table's button, spelling, ask it. */
export const shownAsText = Facet.define<boolean, boolean>({ combine: (values) => values.some((v) => v) });

/** The language of a file (`supportForFile`), as an extension. */
function languageOf(support: LanguageSupport | null | undefined): Extension {
  return support == null ? [] : support.language;
}

/** Whitespace shown (`view.whitespace`; DESIGN, "Kinds and views"): VS
 * Code's "boundary" rule for spaces and tabs, a mark for every other space
 * of Unicode's (whitespace.ts), and the spaces at a line's end on a tint
 * (style.css gives them the palette's colours). */
export const whitespaceShown: Extension = [whitespaceMarks, highlightTrailingWhitespace()];

/** What the text view has in the editor beside what every document has:
 * `name` is its file's name (a note's text view is given a Markdown
 * file's name: its own may be `.qmd`). The language is set again when its
 * parser arrives (a moment, the first time), and when the file is renamed
 * (`renamed`). `own`: a file of text's (its indentation by four spaces,
 * `data-kind`); a note's or an outline's text view keeps the document's
 * own. */
export class TextMode {
  private readonly language = new Compartment();
  private name: string;
  private waiting = false;

  constructor(
    name: string,
    private readonly own = true,
  ) {
    this.name = name;
  }

  extension(): Extension {
    const self = this;
    const support = supportForFile(this.name);
    this.waiting = support === undefined;
    return [
      this.own ? [indentUnit.of(UNIT), EditorView.contentAttributes.of({ "data-kind": "text" })] : [],
      lineNumbers(),
      syntaxHighlighting(classHighlighter),
      this.language.of(languageOf(support)),
      shownAsText.of(true),
      EditorView.editorAttributes.of({ class: "pd-text" }),
      ViewPlugin.define((view) => {
        const stop = onCodeArrived(() => {
          if (!self.waiting) return;
          const support = supportForFile(self.name);
          if (support === undefined) return;
          self.waiting = false;
          // (after the update that told it: none is allowed during one)
          queueMicrotask(() => view.dispatch({ effects: [self.language.reconfigure(languageOf(support)), arrived.of(null)] }));
        });
        return { destroy: stop };
      }),
    ];
  }

  /** The file was renamed: its language is the new name's. */
  renamed(view: EditorView, name: string): void {
    this.name = name;
    const support = supportForFile(name);
    this.waiting = support === undefined;
    view.dispatch({ effects: this.language.reconfigure(languageOf(support)) });
  }
}

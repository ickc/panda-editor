// A file of code or plain text in the editor (DESIGN, "Kinds, and files of
// text"): the same editor as a note's, without Markdown (no styled spans,
// no hidden markup, nothing drawn in place, no tables, no list keys), with
// line numbers in a muted gutter and the whole text coloured by its
// language, found from the file's name (code.ts) and loaded when first
// met, with its retries. CodeMirror's own highlighting is used here: the
// document is the code, so its parser follows typing incrementally and
// parses only as far as the screen asks, which keeps a long file
// smooth. Its classes are the `tok-*` of grounds.css, the palette the code
// blocks of notes have. No completion, no linting: the language's parser
// and its indentation only (its `LanguageSupport.language`, not the
// extras its package adds).

import { indentUnit, type LanguageSupport, syntaxHighlighting } from "@codemirror/language";
import { Compartment, type Extension, StateEffect } from "@codemirror/state";
import { EditorView, lineNumbers, ViewPlugin } from "@codemirror/view";
import { classHighlighter } from "@lezer/highlight";

import { onCodeArrived, supportForFile } from "./code";

/** The width of a level of indentation (commands.ts's `INDENT`). */
const UNIT = "    ";

/** A language's parser arrived: the text is coloured. */
const arrived = StateEffect.define<null>();

/** The language of a file (`supportForFile`), as an extension. */
function languageOf(support: LanguageSupport | null | undefined): Extension {
  return support == null ? [] : support.language;
}

/** What a file of text has in the editor beside what every document has:
 * `name` is its file's name. The language is set again when its parser
 * arrives (a moment, the first time), and when the file is renamed
 * (`renamed`). */
export class TextMode {
  private readonly language = new Compartment();
  private name: string;
  private waiting: boolean;

  constructor(name: string) {
    this.name = name;
    this.waiting = supportForFile(name) === undefined;
  }

  extension(): Extension {
    const self = this;
    return [
      lineNumbers(),
      indentUnit.of(UNIT),
      syntaxHighlighting(classHighlighter),
      this.language.of(languageOf(supportForFile(this.name))),
      EditorView.contentAttributes.of({ "data-kind": "text" }),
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

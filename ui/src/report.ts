// "Save a report" (record.ts; DESIGN, "The event record"): the report is
// shown before it leaves the page, so that the person sees what they
// would attach, then saved as a file (a download) or copied. In the
// macOS application a download is not taken yet (DESIGN, "The event
// record", what the application needs): Copy works there.

import { iconButton } from "./icons";
import { reportName } from "./record";

export class ReportDialog {
  private text = "";

  constructor(
    private readonly dialog: HTMLDialogElement,
    private readonly say: (text: string) => void,
  ) {
    this.part("button.save").addEventListener("click", () => this.save());
    this.part("button.copy").addEventListener("click", () => void this.copy());
    const close = this.part("button.close");
    iconButton(close, "x", "Close");
    close.addEventListener("click", () => dialog.close());
  }

  show(text: string): void {
    this.text = text;
    this.part("pre").textContent = text;
    if (!this.dialog.open) this.dialog.showModal();
    this.part<HTMLButtonElement>("button.save").focus();
  }

  /** A download of the report, by the browser's own means. */
  private save(): void {
    const url = URL.createObjectURL(new Blob([this.text], { type: "text/plain;charset=utf-8" }));
    const a = document.createElement("a");
    a.href = url;
    a.download = reportName();
    a.rel = "noopener";
    document.body.append(a);
    a.click();
    a.remove();
    // (after the browser took it)
    setTimeout(() => URL.revokeObjectURL(url), 10_000);
    this.dialog.close();
    this.say(`The report was given to the browser to save as ${a.download}.`);
  }

  private async copy(): Promise<void> {
    try {
      await navigator.clipboard.writeText(this.text);
      this.dialog.close();
      this.say("The report was copied: paste it into the issue.");
    } catch {
      // (no clipboard here: the text can be selected by hand)
      const range = document.createRange();
      range.selectNodeContents(this.part("pre"));
      const sel = window.getSelection();
      sel?.removeAllRanges();
      sel?.addRange(range);
      this.part(".summary").textContent = "It could not be copied by the page: it is selected, copy it with the keyboard.";
    }
  }

  private part<T extends HTMLElement = HTMLElement>(selector: string): T {
    const e = this.dialog.querySelector<T>(selector);
    if (e === null) throw new Error(`#${this.dialog.id} ${selector} is missing`);
    return e;
  }
}

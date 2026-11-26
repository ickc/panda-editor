// What state the page is in, always visible and never noisy: a short
// word in the bar (saved, saving, reconnecting, offline), a notice that
// stays until it is dismissed or replaced (line endings made one, a link
// that goes nowhere), and an alert that cannot be missed when a save
// fails.

export type State = "connecting" | "idle" | "saved" | "saving" | "reconnecting" | "offline" | "failed";

const WORDS: Record<State, string> = {
  connecting: "Connecting…",
  idle: "",
  saved: "Saved",
  saving: "Saving…",
  reconnecting: "Reconnecting…",
  offline: "Offline",
  failed: "Not saved",
};

const TITLES: Record<State, string> = {
  connecting: "Connecting to the server",
  idle: "",
  saved: "Everything typed is on disk",
  saving: "What was typed is on its way to disk",
  reconnecting: "The connection to the server was lost; trying again. What you type is kept and sent when it is back.",
  offline: "This device is offline. What you type is kept and sent when the server is back.",
  failed: "The server could not write the file; it tries again. Keep this page open.",
};

export class StatusLine {
  private current: State = "connecting";

  /** The state shown. */
  get state(): State {
    return this.current;
  }


  constructor(
    private readonly line: HTMLElement,
    private readonly notice: HTMLElement,
    private readonly alert: HTMLElement,
  ) {
    notice.querySelector("button")?.addEventListener("click", () => this.tell(""));
  }

  set(state: State, detail = ""): void {
    if (state === this.current && this.line.dataset["detail"] === detail) return;
    this.current = state;
    this.line.dataset["state"] = state;
    this.line.dataset["detail"] = detail;
    this.line.textContent = detail ? `${WORDS[state]} ${detail}` : WORDS[state];
    this.line.title = TITLES[state];
  }

  /** A sentence that stays until dismissed or replaced; "" removes it. */
  tell(text: string): void {
    const p = this.notice.querySelector("p");
    if (p !== null) p.textContent = text;
    this.notice.hidden = text === "";
  }

  /** The alert of a failed save; "" when the file is saved again. */
  fail(text: string): void {
    this.alert.textContent = text;
    this.alert.hidden = text === "";
  }

  get failed(): boolean {
    return !this.alert.hidden;
  }
}

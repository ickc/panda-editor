// What state the page is in, always visible and never noisy: a short
// word in the bar (saved, saving, reconnecting, offline), the messages
// under it, and an alert that cannot be missed when a save fails.
//
// Three kinds of message (DESIGN, "Messages"):
//
// - an **answer** to a command just given: shown, then gone after a few
//   seconds or at the next command, whichever is first (not while the
//   pointer rests on it or the focus is in it); one at a time;
// - a **state** (the formulas' code missing, a settings file that says
//   something wrong, typing that waits for its server): raised under a
//   key, and cleared under that key by the code that knows it ended;
//   several may show; one that something else on the page still tells
//   (a tab's notice: notices.ts) has a × and goes at Escape, the others
//   cannot be dismissed while true;
// - an **event about the person's data** (a conflict copy made, typing
//   kept beside, a removal, line endings changed): stays until it is
//   acknowledged, and stacks; nothing overwrites or clears it.

import { icon, iconButton, type IconName } from "./icons";
import { record } from "./record";

export type State = "connecting" | "idle" | "saved" | "saving" | "reconnecting" | "offline" | "failed" | "readonly" | "listing";

/** The kinds of message. */
export type Kind = "answer" | "state" | "event";

const WORDS: Record<State, string> = {
  connecting: "Connecting…",
  idle: "",
  saved: "Saved",
  saving: "Saving…",
  reconnecting: "Reconnecting…",
  offline: "Offline",
  failed: "Not saved",
  readonly: "Read only",
  // (with its count: "Reading folders: 120 so far…")
  listing: "Reading folders:",
};

/** The states drawn as an icon alone on a wide screen: those of every
 * day, where nothing is asked of the person. The rest, and all of them
 * under the name on a phone, keep their words. */
const ICONS: Partial<Record<State, IconName>> = { saved: "circle-check", saving: "circle-dashed" };

const TITLES: Record<State, string> = {
  connecting: "Connecting to the server",
  idle: "",
  saved: "Everything typed is on disk",
  saving: "What was typed is on its way to disk",
  reconnecting: "The connection to the server was lost; trying again. What you type is kept and sent when it is back.",
  offline: "This device is offline. What you type is kept and sent when the server is back.",
  failed: "The server could not write the file; it tries again. Keep this page open.",
  readonly: "Panda’s manual comes with the application: it can be read, searched and copied from, not changed. What is typed here is not taken.",
  listing:
    "The library’s list is still arriving, folder by folder (a library in iCloud Drive opened for the first time on this device: the system fetches each folder’s list as it is read). Notes open meanwhile; what is not listed yet is not said to be missing.",
};

/** How long an answer shows: long enough to read it (about 15 characters
 * a second after the first four seconds), never more than 15 s. */
export function answerTime(text: string): number {
  return Math.min(15_000, 4_000 + 65 * text.length);
}

export class StatusLine {
  private current: State = "connecting";
  private readonly states: HTMLElement;
  private readonly events: HTMLElement;
  private readonly answers: HTMLElement;
  private timer: ReturnType<typeof setTimeout> | null = null;
  /** Whether the pointer or the focus is on the answer. */
  private held = false;
  /** The order messages that stay came in: each one's number. */
  private count = 0;
  private readonly order = new WeakMap<Element, number>();
  /** What a state's dismissal tells its owner (a tab's notices). */
  private readonly dismissals = new WeakMap<Element, () => void>();

  /** The state shown. */
  get state(): State {
    return this.current;
  }

  constructor(
    private readonly line: HTMLElement,
    notice: HTMLElement,
    private readonly alert: HTMLElement,
  ) {
    const part = (cls: string) => {
      const p = notice.querySelector<HTMLElement>(`.${cls}`);
      if (p === null) throw new Error(`#notice .${cls} is missing`);
      return p;
    };
    this.states = part("states");
    this.events = part("events");
    this.answers = part("answers");
    // An answer stays while it is being read: the pointer on it, or the
    // focus in it (a screen reader's, a keyboard's).
    const hold = () => {
      this.held = true;
      this.stopTimer();
    };
    const release = () => {
      this.held = false;
      if (this.answer !== "") this.startTimer(2_000);
    };
    this.answers.addEventListener("pointerenter", hold);
    this.answers.addEventListener("pointerleave", release);
    this.answers.addEventListener("focusin", hold);
    this.answers.addEventListener("focusout", release);
  }

  /** The state shown; `title`, its tooltip when it says more than the
   * state's own (Saving…: which notes hold typing not yet on disk). */
  set(state: State, detail = "", title = ""): void {
    const tip = title || TITLES[state];
    if (state === this.current && this.line.dataset["detail"] === detail && this.line.title === tip) return;
    this.current = state;
    this.line.dataset["state"] = state;
    this.line.dataset["detail"] = detail;
    const drawn = detail === "" ? ICONS[state] : undefined;
    const said = detail ? `${WORDS[state]} ${detail}` : WORDS[state];
    const words = document.createElement("span");
    words.className = "words";
    words.textContent = said;
    // (a state with no words leaves the line empty: it is then not drawn)
    this.line.replaceChildren(...(drawn === undefined ? [] : [icon(drawn)]), ...(said === "" ? [] : [words]));
    this.line.classList.toggle("drawn", drawn !== undefined);
    this.line.title = tip;
  }

  /** An answer to a command just given; "" takes the answer away. */
  say(text: string): void {
    this.stopTimer();
    this.answers.replaceChildren();
    if (text === "") return;
    // (a note this page removed while it was open: the event that stays
    // says it already, whichever of the two came first)
    if (this.has(this.events, text)) return;
    this.answers.append(message("answer", text));
    record("message", { kind: "answer" });
    if (!this.held) this.startTimer(answerTime(text));
  }

  /** The answer shown, or "". */
  get answer(): string {
    return this.answers.textContent ?? "";
  }

  /** A command begins: the answer to the one before goes. */
  commandStarts(): void {
    this.say("");
  }

  /** A state, under `key`, shown until the code that knows it ended
   * clears it (`clear`, or `raise` with ""). Raised again, its text is
   * replaced. With `dismiss`, the person may take it away (its ×, or
   * Escape: `dismissNewest`), and `dismiss` is told: something else on
   * the page still says it. */
  raise(key: string, text: string, dismiss?: () => void, action?: { words: string; run: () => void }): void {
    if (text === "") return this.clear(key);
    const was = this.stateOf(key);
    if (
      was !== null &&
      was.querySelector("p")?.textContent === text &&
      this.dismissals.has(was) === (dismiss !== undefined) &&
      (was.querySelector("button.action")?.textContent ?? null) === (action?.words ?? null)
    ) {
      if (dismiss !== undefined) this.dismissals.set(was, dismiss);
      return;
    }
    const m = message("state", text);
    m.dataset["key"] = key;
    // (a state's one action, in words: the conflict rule's Compare)
    if (action !== undefined) {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "action";
      b.textContent = action.words;
      b.addEventListener("click", action.run);
      m.append(b);
    }
    if (dismiss !== undefined) {
      this.dismissals.set(m, dismiss);
      m.append(this.dismissButton(m));
    }
    this.order.set(m, ++this.count);
    if (was !== null) was.replaceWith(m);
    else this.states.append(m);
    record("message", { kind: "state", key: keyName(key) });
  }

  /** The state under `key` ended. */
  clear(key: string): void {
    const was = this.stateOf(key);
    if (was === null) return;
    was.remove();
    record("message", { kind: "state", key: keyName(key), cleared: true });
  }

  /** Whether a state is raised under `key`. */
  raised(key: string): boolean {
    return this.stateOf(key) !== null;
  }

  /** Something that happened to the person's data: it stays until they
   * acknowledge it, under the others. `key`, when given, lets the code
   * that said it say it better (a removal, then where the typing in it
   * went): an event of that key not yet acknowledged has its text
   * replaced; nothing else can change or remove one. */
  event(text: string, key = ""): void {
    if (text === "") return;
    const was = key === "" ? null : this.find(this.events, key);
    const m = message("event", text);
    if (key !== "") m.dataset["key"] = key;
    m.append(this.dismissButton(m));
    this.order.set(m, ++this.count);
    if (was !== null) was.replaceWith(m);
    else this.events.append(m);
    if (this.answer === text) this.say("");
    record("message", { kind: "event" });
  }

  /** Dismisses the newest message that stays and has a × (Escape, with
   * nothing else for it to close: main.ts), as its × does; whether there
   * was one. Newest by the time it came on the line, an event or a state
   * alike: what just appeared goes first. A
   * state with no × is never dismissed: it is still true, and nothing
   * else says so. */
  dismissNewest(): boolean {
    let newest: Element | null = null;
    for (const m of [...this.events.children, ...this.states.children]) {
      if (m.parentElement === this.states && !this.dismissals.has(m)) continue;
      if (newest === null || (this.order.get(m) ?? 0) > (this.order.get(newest) ?? 0)) newest = m;
    }
    if (newest === null) return false;
    this.dismissOne(newest);
    return true;
  }

  /** The alert of a failed save; "" when the file is saved again. */
  fail(text: string): void {
    this.alert.textContent = text;
    this.alert.hidden = text === "";
  }

  get failed(): boolean {
    return !this.alert.hidden;
  }

  /** The × of a message that stays. */
  private dismissButton(m: HTMLElement): HTMLButtonElement {
    const ok = document.createElement("button");
    ok.type = "button";
    iconButton(ok, "x", "Dismiss the notice", "Seen: dismiss");
    ok.addEventListener("click", () => {
      // the focus, if the button had it (the keyboard's, or an engine
      // that focuses a clicked button), is not lost with it: to the next
      // one; else, or with none left, where the person was (focus.ts)
      const had = document.activeElement === ok;
      const next = m.nextElementSibling ?? m.previousElementSibling;
      this.dismissOne(m);
      if (had && next !== null) next.querySelector("button")?.focus();
    });
    return ok;
  }

  /** Takes away a message that stays, as the person asked. */
  private dismissOne(m: Element): void {
    m.remove();
    const dismiss = this.dismissals.get(m);
    if (dismiss === undefined) {
      record("message", { kind: "event", acknowledged: true });
      return;
    }
    record("message", { kind: "state", key: keyName((m as HTMLElement).dataset["key"] ?? ""), dismissed: true });
    dismiss();
  }

  private stateOf(key: string): HTMLElement | null {
    return this.find(this.states, key);
  }

  /** Whether a message of `in_` says `text`. */
  private has(in_: HTMLElement, text: string): boolean {
    for (const c of in_.children) if (c.querySelector("p")?.textContent === text) return true;
    return false;
  }

  private find(in_: HTMLElement, key: string): HTMLElement | null {
    for (const c of in_.children) if (c instanceof HTMLElement && c.dataset["key"] === key) return c;
    return null;
  }

  private startTimer(ms: number): void {
    this.stopTimer();
    this.timer = setTimeout(() => {
      this.timer = null;
      if (!this.held) this.say("");
    }, ms);
  }

  private stopTimer(): void {
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = null;
  }
}

function message(kind: Kind, text: string): HTMLElement {
  const m = document.createElement("div");
  m.className = "message";
  m.dataset["kind"] = kind;
  const p = document.createElement("p");
  p.textContent = text;
  m.append(p);
  return m;
}

/** A state's key as the record has it: its kind, never the path some
 * keys carry after a colon. */
function keyName(key: string): string {
  return key.split(":")[0] ?? key;
}

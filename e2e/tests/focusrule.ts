// How a click moves the focus, by platform (DESIGN, "Testing and the
// loop"). Safari on macOS, iOS and iPadOS does not focus a clicked
// control; Playwright's WebKit here is Linux's (WPE/GTK), where WebKit
// turns that rule off, and Chromium and Firefox (Firefox since 88, on a
// Mac too) focus it. So every WebKit project emulates Safari's rule
// (playwright.config.ts), and Chromium and Firefox keep their own, which
// is also what a person on Windows, Linux or Chrome meets.
//
// The rule, from WebKit's source (read 2026-11-27):
// - `HTMLFormControlElement::isMouseFocusable`, outside GTK and WPE: a
//   form control takes the focus on a click only if it has a `tabindex`
//   attribute (or a site's quirk): not a button, nor an input of type
//   button, submit, reset, image, checkbox, radio, range or file. Text
//   fields, `textarea`, `select` and the like take it.
// - `HTMLAnchorElement::isMouseFocusable`: "Only allow links with
//   tabIndex or contentEditable to be mouse focusable."
// - `EventHandler::dispatchMouseEvent`, on mousedown: "Walk up the DOM
//   tree to search for an element to focus": the nearest ancestor that
//   takes a click's focus (an element with a `tabindex`, even -1; an
//   editable root; a field) gets it; with none, the focus is on nothing
//   (`<body>`). A mousedown whose default is prevented changes nothing.
// - The keyboard's settings (Full Keyboard Access, "Press Tab to
//   highlight each item") change Tab's order only, not a click's focus.
// - iOS and iPadOS run the same code for a tap (its click).
// WebKit bug 22261 (WONTFIX: "Mac users expect the focus to remain in the
// text field if you click on a button"); MDN, <button>, "Clicking and
// focus".
//
// What this cannot emulate: iOS's tap on something that does not answer
// clicks (it leaves the focus where it was), and its on-screen keyboard;
// :focus-visible's heuristics; a click in a frame whose scripts are off
// (the preview: this script does not run there); the window's own focus
// (another application in front); Safari's per-site quirks; a label's
// click passed to its control. The mousedown's default is cancelled after
// the page's listeners ran, to stop the engine's own focus, which also
// stops a text selection begun on a control (Safari's would begin).

import type { BrowserContext } from "@playwright/test";

/** "apple": Safari's rule, above; "native": the engine's own. */
export type FocusRule = "native" | "apple";

/** Safari's rule, run in the page before its own scripts. */
function appleFocusRule(): void {
  const CONTROL =
    "button, input[type=button i], input[type=submit i], input[type=reset i], input[type=image i], " +
    "input[type=checkbox i], input[type=radio i], input[type=range i], input[type=file i], a[href], area[href]";
  /** Takes the focus on a click, on a Mac (and by an engine that focuses
   * controls too: what is not a control is the same in both). */
  const takesFocus = (e: Element): e is HTMLElement => {
    if (!(e instanceof HTMLElement)) return false;
    if ((e as HTMLButtonElement).disabled === true || e.closest("[inert]") !== null) return false;
    if (e.hasAttribute("tabindex")) return true;
    if (e.isContentEditable && !(e.parentElement?.isContentEditable ?? false)) return true;
    return e.matches("input, textarea, select, summary, iframe, [contenteditable]:not([contenteditable=false i])") && !e.matches(CONTROL);
  };
  /** Where Safari puts the focus for a mousedown on `target`: undefined
   * when the engine here does the same (no control on the way). */
  const safariFocus = (target: EventTarget | null): HTMLElement | null | undefined => {
    let e = target instanceof Element ? target : null;
    let control = false;
    for (; e !== null; e = e.parentElement) {
      if (e.matches(CONTROL) && !e.hasAttribute("tabindex")) control = true;
      else if (takesFocus(e)) break;
    }
    return control ? (e as HTMLElement | null) : undefined;
  };
  const apply = (to: HTMLElement | null): void => {
    if (to !== null) {
      if (document.activeElement !== to) to.focus({ preventScroll: true });
    } else if (document.activeElement instanceof HTMLElement && document.activeElement !== document.body) {
      document.activeElement.blur();
    }
  };
  // As Safari: the focus moves after the mousedown was dispatched (the
  // page's listeners see it where it was), and not at all if one of them
  // prevented its default. So the change is made by the last listener of
  // all, on the window (this one is the first registered there, but the
  // event reaches it after every element's); and the engine's own focus
  // is prevented there, before it happens.
  let pending: { ev: Event; to: HTMLElement | null } | null = null;
  window.addEventListener(
    "mousedown",
    (ev) => {
      const to = safariFocus(ev.target);
      pending = to === undefined ? null : { ev, to };
      if (pending === null) return;
      // a listener stopped the event on its way: the engine focused the
      // control, which Safari would not have
      const mine = pending;
      setTimeout(() => {
        if (pending !== mine) return;
        pending = null;
        const a = document.activeElement;
        if (a instanceof Element && ev.target instanceof Node && a.contains(ev.target) && a.matches(CONTROL)) apply(mine.to);
      }, 0);
    },
    true,
  );
  window.addEventListener("mousedown", (ev) => {
    if (pending?.ev !== ev) return;
    const { to } = pending;
    pending = null;
    if (ev.defaultPrevented) return;
    ev.preventDefault();
    apply(to);
  });
}

/** Gives `context`'s pages the rule `rule`. */
export async function withFocusRule(context: BrowserContext, rule: FocusRule): Promise<void> {
  if (rule === "apple") await context.addInitScript(appleFocusRule);
}

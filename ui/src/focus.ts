// Where the person was (DESIGN, "Commands and keys": the focus after a
// command). Safari, on a Mac and on iOS, gives a clicked button no focus:
// what had it loses it, to nothing (`<body>`) or to the nearest element
// around the button that takes a focus (the files' column, the table
// editor's panel). Chromium and Firefox give the button the focus. Either
// way the text's keys stopped working after a click on the bar. One rule
// for the page, the same in every engine, as a Mac's own windows have
// it: after a click (the pointer's) on a control, a command run from it
// leaves the focus where the person was, the last place that had it (the
// text, a cell, a field, an item of the tree), unless the command put it
// somewhere itself (a menu, a dialog, a field). A control chosen with the
// keys (Tab, then Enter or Space) keeps the focus, as it should. Menus
// and dialogs give it back the same way (menu.ts; the dialogs' `close`,
// below).
//
// Not on a touch screen, into a place one types in: the focus there
// raises the on-screen keyboard, which the person put away by tapping.

/** The controls Safari gives no focus on a click (e2e/tests/focusrule.ts
 * has where that is read): those a command is run from. An element with a
 * `tabindex` takes the focus on purpose (an item of the tree, a menu's). */
const CONTROL =
  'button:not([tabindex]), a[href]:not([tabindex]), input:is([type="button"], [type="submit"], [type="reset"], [type="checkbox"], [type="radio"]):not([tabindex])';
/** Where the focus is only for a moment: a menu, a dialog. */
const PASSING = ".pd-menu, dialog";

/** The last places of the person's that had the focus, the latest
 * first (a few: when the latest is hidden, a panel closed, the one before
 * it is where the person was). */
let places: HTMLElement[] = [];
/** The control being pressed, and what the press gave the focus to: the
 * control (Chromium, Firefox) or an element around it (Safari). */
let pressed: { control: Element; took: Element | null } | null = null;

function shown(e: HTMLElement | null): e is HTMLElement {
  return e !== null && e.isConnected && e.getClientRects().length > 0 && e.closest("[inert]") === null;
}

/** The element that is the same place now. The files' tree replaces every
 * item when the list of files changes (a file made elsewhere, a sync):
 * an item taken out of the page that way is still where the person was,
 * the item now shown for the same path. Without this a list drawn again
 * while a menu or a dialog was open lost the place, and the focus went
 * back to the place before it (the text, the bar). Any other element gone
 * stays gone. */
export function present(e: HTMLElement): HTMLElement {
  if (e.isConnected) return e;
  const path = e.closest<HTMLElement>('[role="treeitem"][data-path]')?.dataset["path"];
  if (path === undefined) return e;
  for (const item of document.querySelectorAll<HTMLElement>('#tree [role="treeitem"][data-path]')) if (item.dataset["path"] === path) return item;
  return e;
}

/** The latest place that is still shown. */
function lastShown(): HTMLElement | null {
  return places.map(present).find(shown) ?? null;
}

/** Whether the focus is lost: on nothing, on an element gone or hidden,
 * or where the press of a control put it. */
export function focusLost(): boolean {
  const a = document.activeElement;
  if (a === null || a === document.body || (pressed !== null && a === pressed.took)) return true;
  return !(a instanceof HTMLElement && shown(a));
}

/** Where the person was: the element with the focus, unless the focus is
 * lost; then the last place that had it, if it is still shown. */
export function here(): HTMLElement | null {
  const a = document.activeElement;
  if (!focusLost() && a instanceof HTMLElement) return a;
  return lastShown();
}

/** The focus back where the person was, if it is lost. */
export function backIfLost(): void {
  const to = lastShown();
  if (!focusLost() || to === null) return;
  focusBack(to);
}

/** The focus to `to`, a place of the person's: not into a place one types
 * in on a touch screen (its keyboard, put away, would rise). */
export function focusBack(to: HTMLElement): void {
  const types = to.isContentEditable || /^(INPUT|TEXTAREA)$/.test(to.tagName);
  if (types && matchMedia("(pointer: coarse)").matches) return;
  to.focus({ preventScroll: true });
}

/** Starts following the focus (once, as the page starts). */
export function followFocus(): void {
  document.addEventListener(
    "focusin",
    (e) => {
      const t = e.target;
      if (!(t instanceof HTMLElement) || t.closest(PASSING) !== null) return;
      if (pressed !== null && t.contains(pressed.control)) pressed.took = t;
      else places = [t, ...places.map(present).filter((p) => p !== t && p.isConnected)].slice(0, 8);
    },
    true,
  );
  document.addEventListener(
    "mousedown",
    (e) => {
      const control = e.target instanceof Element ? e.target.closest(CONTROL) : null;
      pressed = control === null ? null : { control, took: null };
    },
    true,
  );
  // A dialog closed: the browser gives the focus back to what had it when
  // it opened, which in Safari, after a click, was nothing.
  document.addEventListener(
    "close",
    (e) => {
      if (e.target instanceof HTMLDialogElement) backIfLost();
    },
    true,
  );
  // After the click's own work (the window hears it after the page's
  // elements and the document), on a control outside a menu and a dialog
  // (those give the focus back themselves), pressed with the pointer (a
  // click made with a key has `detail` 0).
  window.addEventListener("click", (e) => {
    const control = e.target instanceof Element ? e.target.closest(CONTROL) : null;
    if (control !== null && e.detail > 0 && control.closest(PASSING) === null) backIfLost();
    pressed = null;
  });
}

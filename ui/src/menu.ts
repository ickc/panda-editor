// A menu of commands at a place (DESIGN, "The table editor": its context
// menu and its "⋯"): a plain list of items, each the words of a command
// and its keys, shown over the page by the pointer, a finger or a key,
// closed by Escape, a choice, Tab or a press elsewhere, the focus then
// back where it was. Nothing in it knows the table: another part of the
// page opens one with its own items (the file tree, Panda's menu: main.ts,
// fileops.ts).
//
// The keys are a menu's (WAI-ARIA's menu pattern): Up and Down move,
// Home and End go to the ends, Enter and Space choose, Escape closes, a
// letter goes to the next item that begins with it.

import { focusLost, here, present } from "./focus";
import { keyHints } from "./hints";
import { icon } from "./icons";

/** An item of a menu: a command's words, its keys as the keyboard says
 * them ("" for none), and what choosing it does. `checked` makes it one
 * of a group of choices (a column's alignment), true for the one that
 * holds; with `toggle`, a switch of its own (Hide markup), on or off. */
export interface MenuItem {
  label: string;
  keys: string;
  disabled?: boolean | undefined;
  checked?: boolean | undefined;
  toggle?: boolean | undefined;
  run: () => void;
}

/** What else a menu may be told: the button that opened it (a press on
 * it does not count as one elsewhere, so that it can close the menu
 * itself), what to do when it closes (`chosen`: by a choice), and where
 * the focus goes back to when what had it is gone from the page (`back`:
 * the files' tree draws its items again when the list changes, also
 * while its menu is open, and the item that had the focus is then
 * another element of the same path). */
export interface MenuOptions {
  opener?: Element | undefined;
  closed?: ((chosen: boolean) => void) | undefined;
  back?: (() => HTMLElement | null) | undefined;
}

/** Items, with null between groups (a rule). */
export type MenuItems = readonly (MenuItem | null)[];

/** Where the menu goes: under an element (a button), or at a point (the
 * pointer's). */
export type MenuPlace = Element | { x: number; y: number };

let open: { root: HTMLElement; close: (back: boolean) => void } | null = null;

/** Whether a menu is open (a page's Escape is then the menu's). */
export function menuOpen(): boolean {
  return open !== null;
}

/** Closes the menu that is open, if any (the focus stays where it is). */
export function closeMenu(): void {
  open?.close(false);
}

/** Opens a menu of `items` (`label` names it for a screen reader) at
 * `place`, its first item that can be chosen focused. Closed by Escape or
 * Tab, the focus goes back to what had it; by a choice, it stays where
 * the command put it, or goes back if that is nowhere; by a press
 * elsewhere, it stays where that put it. One menu is open at a time. */
export function showMenu(items: MenuItems, place: MenuPlace, label: string, options: MenuOptions = {}): void {
  closeMenu();
  // (where the person was: a click on the opener took the focus from
  // there in Safari, to nothing: focus.ts)
  const before = here();
  const root = document.createElement("div");
  root.className = "pd-menu";
  root.setAttribute("role", "menu");
  root.setAttribute("aria-label", label);
  // on the ground of what it was opened from (look.ts)
  const ground = (place instanceof Element ? place : before)?.closest("[data-ground]")?.getAttribute("data-ground");
  if (ground != null) root.dataset["ground"] = ground;
  const buttons: HTMLButtonElement[] = [];
  for (const item of items) {
    if (item === null) {
      if (root.lastElementChild !== null && !root.lastElementChild.matches("[role=separator]")) {
        const rule = document.createElement("div");
        rule.setAttribute("role", "separator");
        root.append(rule);
      }
      continue;
    }
    const b = document.createElement("button");
    b.type = "button";
    b.tabIndex = -1;
    b.setAttribute("role", item.checked === undefined ? "menuitem" : item.toggle === true ? "menuitemcheckbox" : "menuitemradio");
    if (item.checked !== undefined) b.setAttribute("aria-checked", String(item.checked));
    if (item.disabled === true) b.setAttribute("aria-disabled", "true");
    const words = document.createElement("span");
    words.className = "label";
    words.textContent = item.label;
    const keys = document.createElement("span");
    keys.className = "keys";
    // (none with no keyboard: hints.ts)
    const shown = keyHints() ? item.keys : "";
    keys.textContent = shown;
    // (the keys are read out after the words: "…, Shift-Cmd-Enter")
    if (shown !== "") b.setAttribute("aria-keyshortcuts", item.keys.replace(/-/g, "+").replace(/Cmd/g, "Meta").replace(/Ctrl/g, "Control").replace(/Option/g, "Alt"));
    // a choice's tick, shown while it holds (the style sheet)
    if (item.checked !== undefined) {
      const tick = icon("check");
      tick.classList.add("tick");
      b.append(tick);
    }
    b.append(words, keys);
    b.addEventListener("click", () => {
      if (item.disabled === true) return;
      finish(true, false);
      item.run();
      // a command that put the focus nowhere: back where the person was
      if (focusLost()) where()?.focus({ preventScroll: true });
    });
    buttons.push(b);
    root.append(b);
  }
  if (root.lastElementChild?.matches("[role=separator]")) root.lastElementChild.remove();

  const enabled = () => buttons.filter((b) => b.getAttribute("aria-disabled") !== "true");
  const move = (to: HTMLButtonElement | undefined) => to?.focus({ preventScroll: false });
  root.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    const list = enabled();
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    let done = true;
    if (e.key === "ArrowDown") move(list[(i + 1) % list.length]);
    else if (e.key === "ArrowUp") move(list[(i - 1 + list.length) % list.length]);
    else if (e.key === "Home") move(list[0]);
    else if (e.key === "End") move(list.at(-1));
    else if (e.key === "Escape") finish(false, true);
    else if (e.key === "Tab") finish(false, true);
    else if ((e.key === "Enter" || e.key === " ") && i >= 0) list[i]!.click();
    else if ([...e.key].length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      const k = e.key.toLowerCase();
      const from = i + 1;
      move([...list.slice(from), ...list.slice(0, from)].find((b) => b.textContent?.trim().toLowerCase().startsWith(k)));
    } else done = false;
    if (done) {
      e.preventDefault();
      e.stopPropagation();
    }
  });
  // a press elsewhere closes it (and does what it does there)
  const outside = (e: Event) => {
    if (e.target instanceof Node && (root.contains(e.target) || options.opener?.contains(e.target) === true)) return;
    finish(false, false);
  };
  // (the keyboard's menu key, pressed again: not the browser's menu)
  root.addEventListener("contextmenu", (e) => e.preventDefault());
  const away = () => finish(false, false);
  // where the focus goes back: what had it, or what stands for it now
  // (an item of the files' tree drawn again meanwhile: the item now)
  const where = (): HTMLElement | null => {
    const was = before === null ? null : present(before);
    return was?.isConnected ? was : (options.back?.() ?? null);
  };

  function finish(chosen: boolean, back: boolean): void {
    if (open?.root !== root) return;
    open = null;
    document.removeEventListener("pointerdown", outside, true);
    window.removeEventListener("blur", away);
    root.remove();
    if (back) where()?.focus({ preventScroll: true });
    options.closed?.(chosen);
  }

  open = { root, close: (back) => finish(false, back) };
  document.body.append(root);
  place_(root, place);
  document.addEventListener("pointerdown", outside, true);
  window.addEventListener("blur", away);
  move(enabled()[0]);
}

/** The menu put at its place, inside the window: below it, or above where
 * there is more room there, never over it (an element's end aligned with
 * the menu's; a point's left); scrolled when neither side holds it. */
function place_(root: HTMLElement, place: MenuPlace): void {
  const gap = 4;
  const r = place instanceof Element ? place.getBoundingClientRect() : { left: place.x, right: place.x, top: place.y, bottom: place.y };
  const box = root.getBoundingClientRect();
  const w = innerWidth;
  const h = innerHeight;
  let x = place instanceof Element ? r.right - box.width : r.left;
  if (x + box.width > w - gap) x = w - gap - box.width;
  x = Math.max(gap, x);
  const below = h - r.bottom - 2 * gap;
  const above = r.top - 2 * gap;
  const down = box.height <= below || below >= above;
  const room = down ? below : above;
  const height = Math.min(box.height, room);
  root.style.left = `${Math.round(x)}px`;
  root.style.top = `${Math.round(down ? r.bottom + gap : r.top - gap - height)}px`;
  root.style.maxHeight = `${Math.floor(room)}px`;
}

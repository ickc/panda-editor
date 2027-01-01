// A menu of commands at a place (DESIGN, "The table editor": its context
// menu and its "⋯"): a plain list of items, each the words of a command
// and its keys, shown over the page by the pointer, a finger or a key,
// closed by Escape, a choice, Tab or a press elsewhere, the focus then
// back where it was. Nothing in it knows the table: another part of the
// page opens one with its own items (the file tree, Panda's menu, the
// library switcher: main.ts, fileops.ts, switcher.ts).
//
// The keys are a menu's (WAI-ARIA's menu pattern): Up and Down move,
// Home and End go to the ends, Enter and Space choose, Escape closes, a
// letter goes to the next item that begins with it. An item with a menu
// of its own (the switcher's rows: Forget) opens it by Right, the menu
// key, Shift-F10, a right click, a long press or its "⋯"; that menu sits
// over the first, and Left or Escape goes back to it.

import { focusLost, here, present } from "./focus";
import { keyHints } from "./hints";
import { icon, type IconName } from "./icons";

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
  /** An icon before the words (`mark`: Panda's own mark, the page's
   * picture of it). */
  icon?: IconName | "mark" | undefined;
  /** A second line under the words, small and muted (where a library is). */
  detail?: string | undefined;
  /** A small dot after the words, and what it means for a screen reader
   * (a library that has a window open). */
  dot?: string | undefined;
  /** A sentence, not a command (why a library cannot be reached): shown
   * wrapped, never chosen; the items after it, up to a rule, are
   * described by it. */
  note?: boolean | undefined;
  /** The item's own menu (the switcher's row: Forget), and its name. */
  more?: { label: string; items: () => MenuItems } | undefined;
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
  /** The item that has the focus first (the first that can be chosen,
   * without it). */
  focus?: MenuItem | undefined;
  /** Drawn the full width of this element, under the place (the phone's
   * drawer: rows a finger can hit). */
  cover?: Element | undefined;
  /** A class of the menu's own (its style). */
  className?: string | undefined;
  /** Over the menu open, not in its place (an item's own menu). */
  nested?: boolean | undefined;
}

/** Items, with null between groups (a rule). */
export type MenuItems = readonly (MenuItem | null)[];

/** Where the menu goes: under an element (a button), or at a point (the
 * pointer's). */
export type MenuPlace = Element | { x: number; y: number };

/** The menus open: one, and over it an item's own menu. */
const open: { root: HTMLElement; close: (back: boolean) => void; where: () => HTMLElement | null }[] = [];

/** Whether a menu is open (a page's Escape is then the menu's). */
export function menuOpen(): boolean {
  return open.length > 0;
}

/** Closes the menus that are open, if any (the focus stays where it is). */
export function closeMenu(): void {
  open[0]?.close(false);
}

let notes = 0;

/** Opens a menu of `items` (`label` names it for a screen reader) at
 * `place`, its first item that can be chosen focused. Closed by Escape or
 * Tab, the focus goes back to what had it; by a choice, it stays where
 * the command put it, or goes back if that is nowhere; by a press
 * elsewhere, it stays where that put it. One menu is open at a time. */
export function showMenu(items: MenuItems, place: MenuPlace, label: string, options: MenuOptions = {}): void {
  if (options.nested !== true) closeMenu();
  // (where the person was: a click on the opener took the focus from
  // there in Safari, to nothing: focus.ts)
  const before = here();
  const root = document.createElement("div");
  root.className = "pd-menu";
  if (options.className !== undefined) root.classList.add(options.className);
  root.setAttribute("role", "menu");
  root.setAttribute("aria-label", label);
  // on the ground of what it was opened from (look.ts)
  const ground = (place instanceof Element ? place : before)?.closest("[data-ground]")?.getAttribute("data-ground");
  if (ground != null) root.dataset["ground"] = ground;
  const buttons: HTMLButtonElement[] = [];
  /** Each item's element, and its own menu's opener (its "⋯"). */
  const elements = new Map<HTMLButtonElement, MenuItem>();
  /** The sentence the items after it are described by, up to a rule. */
  let note: string | null = null;
  for (const item of items) {
    if (item === null) {
      note = null;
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
    if (item.disabled === true || item.note === true) b.setAttribute("aria-disabled", "true");
    if (item.note === true) {
      b.classList.add("note");
      b.id = `pd-menu-note-${++notes}`;
      note = b.id;
    } else if (note !== null) b.setAttribute("aria-describedby", note);
    const words = document.createElement("span");
    words.className = "label";
    words.textContent = item.label;
    // (a second line under the words: where a library is)
    let text: HTMLElement = words;
    if (item.detail !== undefined) {
      text = document.createElement("span");
      text.className = "text";
      const detail = document.createElement("span");
      detail.className = "detail";
      detail.textContent = item.detail;
      text.append(words, ...(item.detail === "" ? [] : [detail]));
    }
    if (item.dot !== undefined) {
      const dot = document.createElement("span");
      dot.className = "dot";
      dot.title = item.dot;
      // (read after the words: "Notes, open in a window")
      const said = document.createElement("span");
      said.className = "visually-hidden";
      said.textContent = `, ${item.dot}`;
      words.append(said);
      text.append(dot);
    }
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
    if (item.icon === "mark") {
      const mark = document.createElement("img");
      mark.className = "mark-icon";
      mark.src = "mark.svg";
      mark.alt = "";
      b.append(mark);
    } else if (item.icon !== undefined) b.append(icon(item.icon));
    b.append(text, keys);
    b.addEventListener("click", () => {
      if (item.disabled === true || item.note === true) return;
      // (a choice in an item's own menu closes the menu under it too, and
      // the person was where that one was opened from)
      const back = open[0]?.where ?? where;
      closeAll(true);
      item.run();
      // a command that put the focus nowhere: back where the person was
      if (focusLost()) back()?.focus({ preventScroll: true });
    });
    buttons.push(b);
    elements.set(b, item);
    if (item.more === undefined) {
      root.append(b);
      continue;
    }
    // an item with a menu of its own: its "⋯" beside it (the pointer's;
    // the keys and a right click open it from the item), a long press
    const row = document.createElement("div");
    row.className = "pd-menu-row";
    const more = document.createElement("button");
    more.type = "button";
    more.tabIndex = -1;
    more.className = "more";
    more.setAttribute("aria-hidden", "true");
    more.title = item.more.label;
    more.append(icon("dots"));
    more.addEventListener("click", (e) => {
      e.stopPropagation();
      openMore(b, b);
    });
    b.setAttribute("aria-haspopup", "menu");
    b.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      openMore(b, { x: e.clientX, y: e.clientY });
    });
    longPress(b, (at) => openMore(b, at));
    row.append(b, more);
    root.append(row);
  }
  if (root.lastElementChild?.matches("[role=separator]")) root.lastElementChild.remove();

  /** Opens `b`'s item's own menu over this one, at `at`; its Escape and
   * Left come back to `b`. */
  function openMore(b: HTMLButtonElement, at: MenuPlace): void {
    const item = elements.get(b);
    if (item?.more === undefined) return;
    b.focus({ preventScroll: true });
    showMenu(item.more.items(), at, item.more.label, { nested: true, back: () => b });
  }

  const enabled = () => buttons.filter((b) => b.getAttribute("aria-disabled") !== "true");
  const move = (to: HTMLButtonElement | undefined) => to?.focus({ preventScroll: false });
  root.addEventListener("keydown", (e) => {
    if (e.isComposing) return;
    const list = enabled();
    const i = list.indexOf(document.activeElement as HTMLButtonElement);
    const at = list[i];
    let done = true;
    if (e.key === "ArrowDown") move(list[(i + 1) % list.length]);
    else if (e.key === "ArrowUp") move(list[(i - 1 + list.length) % list.length]);
    else if (e.key === "Home") move(list[0]);
    else if (e.key === "End") move(list.at(-1));
    else if (e.key === "Escape") finish(false, true);
    // (Left: an item's own menu goes back to the one under it)
    else if (e.key === "ArrowLeft" && options.nested === true) finish(false, true);
    else if ((e.key === "ArrowRight" || e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) && at !== undefined && elements.get(at)?.more !== undefined) {
      openMore(at, at);
    } else if (e.key === "Tab") closeAll(false, true);
    else if ((e.key === "Enter" || e.key === " ") && at !== undefined) at.click();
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
  // a press elsewhere closes it (and does what it does there); a press in
  // a menu over it does not
  const outside = (e: Event) => {
    const over = open.slice(open.findIndex((m) => m.root === root));
    if (e.target instanceof Node && (over.some((m) => m.root.contains(e.target as Node)) || options.opener?.contains(e.target) === true)) return;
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

  /** Closes this menu and those over it. */
  function finish(chosen: boolean, back: boolean): void {
    const at = open.findIndex((m) => m.root === root);
    if (at < 0) return;
    // (an item's own menu over it first)
    open[at + 1]?.close(false);
    open.splice(at, 1);
    document.removeEventListener("pointerdown", outside, true);
    window.removeEventListener("blur", away);
    root.remove();
    if (back) where()?.focus({ preventScroll: true });
    options.closed?.(chosen);
  }
  /** Closes every menu, this one's under it too (a choice, Tab). */
  function closeAll(chosen: boolean, back = false): void {
    if (options.nested === true && open[0] !== undefined && open[0].root !== root) {
      finish(chosen, false);
      open[0].close(back);
    } else finish(chosen, back);
  }

  open.push({ root, close: (back) => finish(false, back), where });
  document.body.append(root);
  place_(root, place, options.cover);
  document.addEventListener("pointerdown", outside, true);
  window.addEventListener("blur", away);
  const first = options.focus === undefined ? undefined : [...elements].find(([, i]) => i === options.focus)?.[0];
  move(first ?? enabled()[0]);
}

/** A long press of a finger on `e` (iOS's Safari sends no `contextmenu`
 * for it): `then` at its place; the click that ends it is not one. */
export function longPress(e: HTMLElement, then: (at: { x: number; y: number }) => void): void {
  let timer = 0;
  let from: { x: number; y: number } | null = null;
  let pressed = false;
  e.addEventListener("pointerdown", (p) => {
    if (p.pointerType !== "touch") return;
    from = { x: p.clientX, y: p.clientY };
    const at = from;
    timer = window.setTimeout(() => {
      from = null;
      pressed = true;
      then(at);
    }, 500);
  });
  e.addEventListener("pointermove", (p) => {
    if (from !== null && Math.hypot(p.clientX - from.x, p.clientY - from.y) > 10) {
      clearTimeout(timer);
      from = null;
    }
  });
  for (const t of ["pointerup", "pointercancel"]) {
    e.addEventListener(t, () => {
      clearTimeout(timer);
      from = null;
    });
  }
  // (the release of a long press that opened the menu)
  e.addEventListener(
    "click",
    (c) => {
      if (!pressed) return;
      pressed = false;
      c.stopImmediatePropagation();
      c.preventDefault();
    },
    true,
  );
}

/** The menu put at its place, inside the window: below it, or above where
 * there is more room there, never over it (an element's end aligned with
 * the menu's; a point's left); scrolled when neither side holds it. */
function place_(root: HTMLElement, place: MenuPlace, cover?: Element): void {
  const gap = 4;
  const r = place instanceof Element ? place.getBoundingClientRect() : { left: place.x, right: place.x, top: place.y, bottom: place.y };
  // (the full width of `cover`: the phone's drawer)
  if (cover !== undefined) {
    const c = cover.getBoundingClientRect();
    root.style.width = `${Math.round(c.width - 2 * gap)}px`;
    root.style.minWidth = "0";
    root.style.left = `${Math.round(c.left + gap)}px`;
  }
  const box = root.getBoundingClientRect();
  const w = innerWidth;
  const h = innerHeight;
  let x = place instanceof Element ? r.right - box.width : r.left;
  if (cover !== undefined) x = box.left;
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

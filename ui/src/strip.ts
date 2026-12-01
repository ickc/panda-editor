// The tab strip (DESIGN, "Tabs inside one page": the strip): one row of a
// group's tabs, under the bar, over the editor and the preview that show
// its current tab. It is given a group (tabs.ts) and draws it: shown from
// two tabs, gone again at one (decision 4, as macOS's own tab bar); not on
// a phone (the style sheet: quick open lists the open tabs there). Nothing
// of it is the bar's or the page's, so that a second group can have one
// of its own.
//
// - A tab: the tree's icon for its kind, the file's name (a note without
//   `.md`), its folder when another tab has the same name (tabnames.ts), a
//   dot while its typing is not on disk, a × on the current tab and under
//   the pointer (always on a touch screen); its path as the tooltip.
// - The temporary tab (opened by a plain click, replaced by the next one:
//   main.ts) has its name in italics; a double click on it, or a drag,
//   keeps it open (an ordinary tab).
// - A click shows it, a middle click or the × closes it. A press takes no
//   focus (its default is prevented, in every engine as in Safari), so a
//   switch finds the person where they were: in the text, the new tab's
//   text gets the focus (main.ts's `switchTo`).
// - Dragged with a mouse (pointer events: the HTML drag and drop differs
//   per engine and shows a ghost), the tab follows the pointer along the
//   row and the others make room; dropped, it stays there; Escape puts it
//   back. A finger's drag scrolls the row instead.
// - The keys: one tab stop (the current tab), Left and Right (Home, End)
//   show the tab beside (automatic activation: a switch is cheap),
//   Delete or Backspace closes it, Enter goes to its text.
// - Too many to fit: the row scrolls sideways (a wheel's turn too) and
//   keeps the current tab in view.

import { fileIcon } from "./fileicons";
import { icon } from "./icons";
import type { Tab } from "./tab";
import { placeAmong, tabNames } from "./tabnames";
import type { TabGroup } from "./tabs";

/** What the strip asks of the page. */
export interface StripActions {
  /** Shows `tab` (a switch: main.ts's `switchTo`). */
  show(tab: Tab): void;
  /** Closes `tab` as the person asks (nothing is asked); whether it
   * closed. */
  close(tab: Tab): boolean;
  /** Keeps `tab` open: a temporary tab double-clicked becomes ordinary. */
  keep(tab: Tab): void;
  /** `tab` was moved by a drag (kept open, the order kept for a reload). */
  moved(tab: Tab): void;
  /** The current tab's text, for Enter. */
  text(): HTMLElement | null;
}

/** How far a mouse moves, pressed on a tab, before it drags it: a press
 * that moves less is a click (4 px: Windows' default drag threshold,
 * `SM_CXDRAG`; a click's own jitter stays under it). */
const SLOP = 4;
/** Near either end of the row, a dragged tab scrolls it (pixels from the
 * end, and pixels a frame at the end itself). */
const EDGE = 32;
const EDGE_SPEED = 12;

/** A drag under way: the tab, where the press began, the tabs' places
 * when it began (in the row's own coordinates, scrolling apart). */
interface Drag {
  tab: Tab;
  el: HTMLElement;
  pointer: number;
  x0: number;
  scroll0: number;
  moved: boolean;
  /** From here on, set when it moves past the slop. */
  from: number;
  lefts: number[];
  width: number;
  step: number;
  at: number;
  lastX: number;
  frame: number;
}

let count = 0;

export class Strip {
  private readonly els = new Map<Tab, HTMLElement>();
  private scheduled = false;
  private drag: Drag | null = null;
  /** A drag just ended: the click that follows it is not a click. */
  private swallow = false;
  /** The current tab and the number of tabs when last drawn (to keep the
   * current one in view when either changes). */
  private drawn: { current: Tab | null; n: number } = { current: null, n: 0 };
  private readonly prefix = `tab-${++count}-`;
  private made = 0;

  constructor(
    private readonly el: HTMLElement,
    /** What shows the group's current tab: labelled by it. */
    private readonly panel: HTMLElement,
    private readonly group: TabGroup<Tab>,
    private readonly actions: StripActions,
  ) {
    el.setAttribute("role", "tablist");
    el.setAttribute("aria-label", "Tabs");
    el.setAttribute("aria-orientation", "horizontal");
    el.hidden = true;
    group.listen(() => this.update());
    // a press takes no focus (and a middle one starts no scrolling)
    el.addEventListener("mousedown", (e) => {
      if (this.tabAt(e.target) !== null) e.preventDefault();
    });
    el.addEventListener("pointerdown", (e) => this.press(e));
    el.addEventListener("pointermove", (e) => this.pointerMoved(e));
    el.addEventListener("pointerup", (e) => this.release(e));
    el.addEventListener("pointercancel", () => this.cancel());
    el.addEventListener("lostpointercapture", () => {
      if (this.drag?.moved === true) this.cancel();
    });
    el.addEventListener("click", (e) => this.clicked(e));
    // a double click keeps the temporary tab open (not on its ×)
    el.addEventListener("dblclick", (e) => {
      const tab = this.tabAt(e.target);
      if (tab === null || (e.target instanceof Element && e.target.closest(".tab-close") !== null)) return;
      this.actions.keep(tab);
    });
    el.addEventListener("auxclick", (e) => {
      const tab = this.tabAt(e.target);
      if (e.button !== 1 || tab === null) return;
      e.preventDefault();
      this.actions.close(tab);
    });
    el.addEventListener("keydown", (e) => this.key(e));
    // a wheel's turn scrolls the row sideways
    el.addEventListener(
      "wheel",
      (e) => {
        if (e.deltaX !== 0 || e.deltaY === 0 || el.scrollWidth <= el.clientWidth) return;
        el.scrollLeft += e.deltaY;
        e.preventDefault();
      },
      { passive: false },
    );
    new ResizeObserver(() => this.keepInView()).observe(el);
  }

  /** Draws the group again (soon: several changes at once are drawn once):
   * after a change of its order or current tab, and of a tab's name or
   * whether its typing is on disk (main.ts calls it with the status). */
  update(): void {
    if (this.scheduled) return;
    this.scheduled = true;
    queueMicrotask(() => {
      this.scheduled = false;
      this.draw();
    });
  }

  private draw(): void {
    const tabs = this.group.tabs;
    const current = this.group.current;
    // a drag is over when the tabs change under it
    if (this.drag?.moved === true && (tabs.length !== this.drawn.n || !tabs.includes(this.drag.tab))) this.cancel();
    for (const [tab, el] of this.els) {
      if (!tabs.includes(tab)) {
        el.remove();
        this.els.delete(tab);
      }
    }
    const shown = tabs.length >= 2;
    this.el.hidden = !shown;
    if (!shown) {
      this.panel.removeAttribute("aria-labelledby");
      this.drawn = { current, n: tabs.length };
      return;
    }
    const names = tabNames(tabs.map((t) => t.path));
    tabs.forEach((tab, i) => this.drawTab(tab, names[i]!.name, names[i]!.folder, tab === current));
    if (this.drag?.moved !== true) {
      // (in the group's order: moved only where it differs, so that a
      // tab with the focus keeps it)
      let before: Element | null = this.el.firstElementChild;
      for (const tab of tabs) {
        const el = this.els.get(tab)!;
        if (el === before) before = el.nextElementSibling;
        else this.el.insertBefore(el, before);
      }
    }
    const now = current === null ? null : (this.els.get(current) ?? null);
    if (now !== null) this.panel.setAttribute("aria-labelledby", now.id);
    const changed = current !== this.drawn.current || tabs.length !== this.drawn.n;
    this.drawn = { current, n: tabs.length };
    if (changed) this.keepInView();
  }

  private drawTab(tab: Tab, name: string, folder: string, current: boolean): void {
    let el = this.els.get(tab);
    if (el === undefined) {
      el = document.createElement("div");
      el.id = this.prefix + ++this.made;
      el.className = "tab";
      el.setAttribute("role", "tab");
      el.setAttribute("aria-controls", this.panel.id);
      const mark = document.createElement("span");
      mark.className = "tab-mark";
      const words = document.createElement("span");
      words.className = "tab-name";
      const where = document.createElement("span");
      where.className = "tab-folder";
      // (the keys close it: Delete; a screen reader's person reads the
      // tab's own name)
      const close = document.createElement("span");
      close.className = "tab-close";
      close.setAttribute("aria-hidden", "true");
      close.append(icon("x"));
      el.append(mark, words, where, close);
      this.els.set(tab, el);
    }
    const [mark, words, where, close] = [...el.children] as HTMLElement[];
    const path = tab.path;
    if (el.dataset["path"] !== path) {
      el.dataset["path"] = path;
      close!.title = `Close ${path} (a middle click; Delete on the tab)`;
      mark!.replaceChildren(icon(fileIcon(path, tab.kind)));
    }
    if (words!.textContent !== name) words!.textContent = name;
    if (where!.textContent !== folder) where!.textContent = folder;
    const unsaved = !tab.session.isSaved();
    el.toggleAttribute("data-unsaved", unsaved);
    el.toggleAttribute("data-temporary", tab.temporary);
    el.title = tab.temporary ? `${path} (temporary: the next file clicked takes its place; a double click keeps it open)` : path;
    const label = `${name}${folder === "" ? "" : `, ${folder}`}${tab.temporary ? ", temporary" : ""}${unsaved ? ", not on disk yet" : ""}`;
    if (el.getAttribute("aria-label") !== label) el.setAttribute("aria-label", label);
    el.setAttribute("aria-selected", String(current));
    el.tabIndex = current ? 0 : -1;
  }

  /** The current tab scrolled into the row's view. */
  private keepInView(): void {
    const current = this.group.current;
    const el = current === null ? undefined : this.els.get(current);
    if (el === undefined || this.el.hidden || this.drag?.moved === true) return;
    const r = el.getBoundingClientRect();
    const s = this.el.getBoundingClientRect();
    // (whole pixels, rounded outwards: WebKit's scroll is in whole pixels)
    if (r.left < s.left) this.el.scrollLeft -= Math.ceil(s.left - r.left);
    else if (r.right > s.right) this.el.scrollLeft += Math.ceil(Math.min(r.right - s.right, r.left - s.left));
  }

  private tabAt(target: EventTarget | null): Tab | null {
    const el = target instanceof Element ? target.closest<HTMLElement>('[role="tab"]') : null;
    if (el === null) return null;
    for (const [tab, e] of this.els) if (e === el) return tab;
    return null;
  }

  private clicked(e: MouseEvent): void {
    if (this.swallow) {
      this.swallow = false;
      return;
    }
    const tab = this.tabAt(e.target);
    if (tab === null || e.button !== 0) return;
    if (e.target instanceof Element && e.target.closest(".tab-close") !== null) this.actions.close(tab);
    else if (tab !== this.group.current) this.actions.show(tab);
  }

  private key(e: KeyboardEvent): void {
    const tab = this.tabAt(e.target);
    if (tab === null || e.altKey || e.ctrlKey || e.metaKey) return;
    if (this.drag !== null) return;
    const tabs = this.group.tabs;
    const i = tabs.indexOf(tab);
    const n = tabs.length;
    let to: Tab | undefined;
    switch (e.key) {
      case "ArrowLeft":
        to = tabs[(i - 1 + n) % n];
        break;
      case "ArrowRight":
        to = tabs[(i + 1) % n];
        break;
      case "Home":
        to = tabs[0];
        break;
      case "End":
        to = tabs[n - 1];
        break;
      case "Delete":
      case "Backspace": {
        e.preventDefault();
        if (!this.actions.close(tab)) return;
        const next = this.group.current;
        if (next !== null && this.group.tabs.length >= 2) this.els.get(next)?.focus();
        else this.actions.text()?.focus();
        return;
      }
      case "Enter":
      case " ":
        e.preventDefault();
        this.actions.text()?.focus();
        return;
      default:
        return;
    }
    e.preventDefault();
    if (to === undefined) return;
    this.actions.show(to);
    const el = this.els.get(to);
    if (el !== undefined) {
      el.tabIndex = 0;
      el.focus();
    }
  }

  // ---- dragging ----

  private press(e: PointerEvent): void {
    // (a mouse's or a pen's main button, not on the ×; a finger scrolls)
    if (e.button !== 0 || e.pointerType === "touch" || this.drag !== null) return;
    if (e.target instanceof Element && e.target.closest(".tab-close") !== null) return;
    const tab = this.tabAt(e.target);
    const el = tab === null ? undefined : this.els.get(tab);
    if (tab === null || el === undefined) return;
    this.drag = {
      tab,
      el,
      pointer: e.pointerId,
      x0: e.clientX,
      scroll0: this.el.scrollLeft,
      moved: false,
      from: 0,
      lefts: [],
      width: 0,
      step: 0,
      at: 0,
      lastX: e.clientX,
      frame: 0,
    };
  }

  private pointerMoved(e: PointerEvent): void {
    const d = this.drag;
    if (d === null || e.pointerId !== d.pointer) return;
    d.lastX = e.clientX;
    if (!d.moved) {
      if (Math.abs(e.clientX - d.x0) < SLOP) return;
      const tabs = this.group.tabs;
      d.from = tabs.indexOf(d.tab);
      if (d.from < 0) {
        this.drag = null;
        return;
      }
      const els = tabs.map((t) => this.els.get(t)!);
      d.lefts = els.map((x) => x.offsetLeft);
      d.width = d.el.offsetWidth;
      // (the room a tab takes: its width and the gap after it)
      d.step = d.from + 1 < els.length ? d.lefts[d.from + 1]! - d.lefts[d.from]! : d.from > 0 ? d.lefts[d.from]! - d.lefts[d.from - 1]! - els[d.from - 1]!.offsetWidth + d.width : d.width;
      d.at = d.from;
      d.moved = true;
      this.el.setPointerCapture(d.pointer);
      this.el.classList.add("dragging");
      d.el.classList.add("dragged");
      window.addEventListener("keydown", this.escape, true);
    }
    this.follow();
  }

  /** The dragged tab under the pointer, the others making room; the row
   * scrolled near its ends. */
  private follow(): void {
    const d = this.drag;
    if (d === null || !d.moved) return;
    const tabs = this.group.tabs;
    const first = d.lefts[0]!;
    const lastTab = this.els.get(tabs[tabs.length - 1]!)!;
    const end = d.lefts[d.lefts.length - 1]! + lastTab.offsetWidth;
    const dx = Math.max(first - d.lefts[d.from]!, Math.min(end - d.width - d.lefts[d.from]!, d.lastX - d.x0 + this.el.scrollLeft - d.scroll0));
    d.el.style.transform = `translateX(${dx}px)`;
    const others = tabs.filter((t) => t !== d.tab);
    const centres = others.map((t, j) => {
      const i = j < d.from ? j : j + 1;
      return d.lefts[i]! + this.els.get(t)!.offsetWidth / 2;
    });
    d.at = placeAmong(centres, d.lefts[d.from]! + dx + d.width / 2);
    others.forEach((t, j) => {
      const i = j < d.from ? j : j + 1;
      const shift = i < d.from && j >= d.at ? d.step : i > d.from && j < d.at ? -d.step : 0;
      this.els.get(t)!.style.transform = shift === 0 ? "" : `translateX(${shift}px)`;
    });
    // near an end of a row that scrolls: on, a frame at a time
    const s = this.el.getBoundingClientRect();
    const speed = d.lastX < s.left + EDGE ? -EDGE_SPEED : d.lastX > s.right - EDGE ? EDGE_SPEED : 0;
    cancelAnimationFrame(d.frame);
    if (speed !== 0) {
      d.frame = requestAnimationFrame(() => {
        const before = this.el.scrollLeft;
        this.el.scrollLeft += speed;
        if (this.el.scrollLeft !== before) this.follow();
      });
    }
  }

  private release(e: PointerEvent): void {
    const d = this.drag;
    if (d === null || e.pointerId !== d.pointer) return;
    if (!d.moved) {
      this.drag = null;
      return;
    }
    const by = d.at - d.from;
    this.end();
    // (the click that follows the release is the drag's)
    this.swallow = true;
    setTimeout(() => (this.swallow = false));
    if (by !== 0 && this.group.move(d.tab, by)) this.actions.moved(d.tab);
    this.draw();
  }

  /** The drag given up: every tab back where it was. */
  private cancel(): void {
    if (this.drag === null) return;
    const moved = this.drag.moved;
    this.end();
    if (moved) {
      this.swallow = true;
      setTimeout(() => (this.swallow = false));
    }
  }

  private readonly escape = (e: KeyboardEvent): void => {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    this.cancel();
  };

  private end(): void {
    const d = this.drag;
    this.drag = null;
    if (d === null) return;
    cancelAnimationFrame(d.frame);
    window.removeEventListener("keydown", this.escape, true);
    if (this.el.hasPointerCapture(d.pointer)) this.el.releasePointerCapture(d.pointer);
    this.el.classList.remove("dragging");
    d.el.classList.remove("dragged");
    for (const el of this.els.values()) el.style.transform = "";
  }
}

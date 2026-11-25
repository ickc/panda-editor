// The page's layout. On a wide screen three columns: the menu (the files,
// which can be hidden), the editor and the preview. Under 720 px one pane
// at a time, writing or reading (the switch in the bar), and the menu a
// drawer from the left over a scrim. The mark is the menu's button in
// both. The page's height is kept to what the on-screen keyboard leaves
// visible (`visualViewport`), so that the line being typed is not hidden
// behind it.

import { remember, recall } from "./memory";

export type Pane = "editor" | "preview";

/** The width under which one pane is shown at a time (style.css has the
 * same number). */
const NARROW = "(max-width: 719.98px)";

export class Layout {
  private readonly narrowQuery = matchMedia(NARROW);
  /** On a narrow screen: whether the drawer is open. */
  private drawer = false;
  /** What a change of the layout tells (look.ts: the grounds follow). */
  onChange: () => void = () => {};

  constructor(
    private readonly body: HTMLElement,
    private readonly panes: HTMLElement,
    private readonly mark: HTMLButtonElement,
    private readonly menu: HTMLElement,
    private readonly scrim: HTMLElement,
    /** Called when the visible area changes size (the keyboard came or
     * went), to keep the cursor in view. */
    private readonly resized: () => void,
    /** Called on a narrow screen before one pane is hidden for another,
     * and after the other is shown (the panes land on the same place). */
    private readonly switching: { leaving(from: Pane): void; shown(to: Pane): void } = {
      leaving: () => {},
      shown: () => {},
    },
  ) {
    panes.addEventListener("click", (e) => {
      const b = (e.target as Element).closest<HTMLElement>("button[data-pane]");
      if (b !== null) this.show(b.dataset["pane"] as Pane);
    });
    mark.addEventListener("click", () => this.toggleMenu());
    scrim.addEventListener("click", () => this.closeMenu());
    document.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && this.drawer && !e.defaultPrevented && document.querySelector("dialog[open]") === null) {
        e.preventDefault();
        this.closeMenu();
      }
    });
    // the files are shown at first on a screen wide enough for three panes
    const shown = recall("sidebar") ?? (innerWidth >= 1000 ? "shown" : "hidden");
    this.body.dataset["sidebar"] = shown === "shown" ? "shown" : "hidden";
    this.narrowQuery.addEventListener("change", () => {
      // a drawer open on a phone turned to a wide screen: just the column
      this.setDrawer(false, false);
      this.update();
    });
    this.update();
    this.fitViewport();
  }

  get narrow(): boolean {
    return this.narrowQuery.matches;
  }

  /** Whether the menu shows: the drawer open, or the files' column. */
  get menuShown(): boolean {
    return this.narrow ? this.drawer : this.body.dataset["sidebar"] !== "hidden";
  }

  /** On a narrow screen, shows one pane (on a wide one both show). */
  show(pane: Pane): void {
    const from = this.pane;
    const switched = this.narrow && from !== pane;
    if (switched) this.switching.leaving(from);
    this.body.dataset["pane"] = pane;
    if (switched) this.switching.shown(pane);
    this.update();
  }

  get pane(): Pane {
    return (this.body.dataset["pane"] as Pane | undefined) ?? "editor";
  }

  /** On a narrow screen, opens the drawer (focus in it); on a wide one,
   * shows the files. */
  openMenu(): void {
    if (this.narrow) this.setDrawer(true, true);
    else this.setColumn(true);
  }

  /** On a narrow screen, closes the drawer, the focus back on the mark. */
  closeMenu(): void {
    if (this.narrow && this.drawer) this.setDrawer(false, true);
  }

  private toggleMenu(): void {
    if (this.narrow) this.setDrawer(!this.drawer, true);
    else this.setColumn(this.body.dataset["sidebar"] === "hidden");
  }

  private setColumn(shown: boolean): void {
    this.body.dataset["sidebar"] = shown ? "shown" : "hidden";
    remember("sidebar", shown ? "shown" : "hidden");
    this.update();
  }

  private setDrawer(open: boolean, moveFocus: boolean): void {
    if (open === this.drawer) return;
    this.drawer = open;
    this.update();
    if (!moveFocus) return;
    // (not into the filter: that would raise a phone's keyboard)
    if (open) this.menu.focus();
    else this.mark.focus();
  }

  /** Puts the attributes where the style sheet and assistive technology
   * read them, and tells look.ts. */
  private update(): void {
    const drawer = this.narrow && this.drawer;
    this.body.toggleAttribute("data-drawer", drawer);
    this.scrim.hidden = !drawer;
    this.mark.setAttribute("aria-expanded", String(this.menuShown));
    for (const b of this.panes.querySelectorAll<HTMLElement>("button[data-pane]")) {
      b.setAttribute("aria-pressed", String(b.dataset["pane"] === this.pane));
    }
    // while the drawer is open, the rest of the page is out of reach (the
    // mark stays: it closes the drawer)
    for (const e of this.body.children) {
      if (e === this.menu || e === this.mark || e === this.scrim || e.tagName === "DIALOG" || e.tagName === "SCRIPT") continue;
      (e as HTMLElement).inert = drawer;
    }
    this.onChange();
  }

  /** The page's height follows the visual viewport: on a phone or a
   * tablet the on-screen keyboard shrinks it, and the editor, sized to
   * the page, keeps its cursor in what is left. */
  private fitViewport(): void {
    const vv = window.visualViewport;
    if (!vv) return;
    const fit = () => {
      document.documentElement.style.setProperty("--app-height", `${Math.round(vv.height)}px`);
      // iOS scrolls the page up under the keyboard; the page is the
      // visible area, so it has nothing to scroll
      if (window.scrollY !== 0) window.scrollTo(0, 0);
      this.resized();
    };
    vv.addEventListener("resize", fit);
    fit();
  }
}

// The page's layout. On a wide screen four regions: the left sidebar (the
// files, which can be hidden), the editor's pane, the preview's (which can
// be hidden) and the right sidebar (panels.ts, which can be closed). Under
// 720 px one pane at a time, writing or reading (the switch in the bar),
// the files a drawer from the left and the right sidebar one from the
// right, over a scrim. The Files button in the bar shows or hides the
// files in both. The page's height is kept to what the on-screen keyboard leaves
// visible (`visualViewport`), so that the line being typed is not hidden
// behind it.

import { recall, remember, watch } from "./memory";

/** On a narrow screen, the pane shown: the editor, or the preview. */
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
  /** Whether the right sidebar is open (on a narrow screen, its drawer),
   * and how it is closed (the scrim, Escape): main.ts gives them. */
  rightOpen: () => boolean = () => false;
  closeRight: () => void = () => {};
  /** Called when the screen becomes narrow or wide. */
  onNarrow: (narrow: boolean) => void = () => {};

  constructor(
    private readonly body: HTMLElement,
    private readonly panes: HTMLElement,
    /** The Files button: it shows or hides the files. */
    private readonly opener: HTMLButtonElement,
    private readonly menu: HTMLElement,
    /** The right sidebar: on a narrow screen, a drawer. */
    private readonly aside: HTMLElement,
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
    opener.addEventListener("click", () => this.toggleMenu());
    scrim.addEventListener("click", () => {
      this.closeMenu();
      if (this.rightDrawer) this.closeRight();
    });
    document.addEventListener("keydown", (e) => {
      if (e.key !== "Escape" || e.defaultPrevented || document.querySelector("dialog[open]") !== null) return;
      if (this.drawer) {
        e.preventDefault();
        this.closeMenu();
      } else if (this.rightDrawer) {
        e.preventDefault();
        this.closeRight();
      }
    });
    // the files are shown at first on a screen wide enough for three panes
    const shown = recall("left") ?? (innerWidth >= 1000 ? "shown" : "hidden");
    this.body.dataset["sidebar"] = shown === "shown" ? "shown" : "hidden";
    // (the core's value, once it answers)
    watch("left", (v) => {
      this.body.dataset["sidebar"] = v === "shown" ? "shown" : "hidden";
      this.update();
    });
    this.narrowQuery.addEventListener("change", () => {
      // a drawer open on a phone turned to a wide screen: just the column
      this.setDrawer(false, false);
      this.onNarrow(this.narrow);
      this.update();
    });
    this.update();
    this.fitViewport();
  }

  get narrow(): boolean {
    return this.narrowQuery.matches;
  }

  /** On a narrow screen, whether the right sidebar's drawer is open. */
  private get rightDrawer(): boolean {
    return this.narrow && this.rightOpen();
  }

  /** The right sidebar opened or closed (panels.ts): on a narrow screen
   * the scrim and the rest of the page follow. */
  rightChanged(): void {
    this.update();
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

  /** Shows or hides the files: the drawer on a narrow screen, the column
   * on a wide one (`view.files`). */
  toggleFiles(): void {
    this.toggleMenu();
  }

  /** On a narrow screen, closes the drawer, the focus back on the Files
   * button. */
  closeMenu(): void {
    if (this.narrow && this.drawer) this.setDrawer(false, true);
  }

  private toggleMenu(): void {
    if (this.narrow) this.setDrawer(!this.drawer, true);
    else this.setColumn(this.body.dataset["sidebar"] === "hidden");
  }

  private setColumn(shown: boolean): void {
    this.body.dataset["sidebar"] = shown ? "shown" : "hidden";
    remember("left", shown ? "shown" : "hidden");
    this.update();
  }

  private setDrawer(open: boolean, moveFocus: boolean): void {
    if (open === this.drawer) return;
    this.drawer = open;
    this.update();
    if (!moveFocus) return;
    // (not into the filter: that would raise a phone's keyboard)
    if (open) this.menu.focus();
    else this.opener.focus();
  }

  /** Puts the attributes where the style sheet and assistive technology
   * read them, and tells look.ts. */
  private update(): void {
    const drawer = this.narrow && this.drawer;
    const right = this.rightDrawer;
    this.body.toggleAttribute("data-drawer", drawer);
    this.scrim.hidden = !drawer && !right;
    this.opener.setAttribute("aria-expanded", String(this.menuShown));
    for (const b of this.panes.querySelectorAll<HTMLElement>("button[data-pane]")) {
      b.setAttribute("aria-pressed", String(b.dataset["pane"] === this.pane));
    }
    // while a drawer is open, the rest of the page is out of reach (but
    // the dialogs and the menus, menu.ts's)
    for (const e of this.body.children) {
      if (e === this.scrim || e.tagName === "DIALOG" || e.tagName === "SCRIPT" || e.classList.contains("pd-menu")) continue;
      if (e === this.menu) (e as HTMLElement).inert = right;
      else if (e === this.aside) (e as HTMLElement).inert = drawer || (this.narrow && !right);
      else (e as HTMLElement).inert = drawer || right;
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

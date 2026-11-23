// The page's layout: the files beside the editor and the preview on a wide
// screen (the files can be hidden), one pane at a time on a narrow one
// (style.css's `NARROW`), and the page's height kept to what the on-screen
// keyboard leaves visible (`visualViewport`), so that the line being typed
// is not hidden behind it.

import { remember, recall } from "./memory";

export type Pane = "files" | "editor" | "preview";

/** The width under which one pane is shown at a time (style.css has the
 * same number). */
const NARROW = "(max-width: 719.98px)";

export class Layout {
  private readonly narrowQuery = matchMedia(NARROW);

  constructor(
    private readonly body: HTMLElement,
    private readonly panes: HTMLElement,
    private readonly filesToggle: HTMLButtonElement,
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
    filesToggle.addEventListener("click", () => this.toggleFiles());
    // the files are shown at first on a screen wide enough for three panes
    const shown = recall("sidebar") ?? (innerWidth >= 1000 ? "shown" : "hidden");
    this.setSidebar(shown === "shown");
    this.narrowQuery.addEventListener("change", () => this.setSidebar(this.sidebarShown()));
    this.fitViewport();
  }

  get narrow(): boolean {
    return this.narrowQuery.matches;
  }

  /** On a narrow screen, shows one pane; on a wide one, the files pane is
   * the sidebar. */
  show(pane: Pane): void {
    const from = this.pane;
    const switched = this.narrow && from !== pane;
    if (switched) this.switching.leaving(from);
    this.body.dataset["pane"] = pane;
    if (switched) this.switching.shown(pane);
    for (const b of this.panes.querySelectorAll<HTMLElement>("button[data-pane]")) {
      b.setAttribute("aria-pressed", String(b.dataset["pane"] === pane));
    }
    if (!this.narrow && pane === "files") this.setSidebar(true);
  }

  get pane(): Pane {
    return (this.body.dataset["pane"] as Pane | undefined) ?? "editor";
  }

  private sidebarShown(): boolean {
    return this.body.dataset["sidebar"] !== "hidden";
  }

  private setSidebar(shown: boolean): void {
    this.body.dataset["sidebar"] = shown ? "shown" : "hidden";
    this.filesToggle.setAttribute("aria-expanded", String(this.narrow ? this.pane === "files" : shown));
  }

  private toggleFiles(): void {
    if (this.narrow) {
      this.show(this.pane === "files" ? "editor" : "files");
      this.filesToggle.setAttribute("aria-expanded", String(this.pane === "files"));
      return;
    }
    const shown = !this.sidebarShown();
    this.setSidebar(shown);
    remember("sidebar", shown ? "shown" : "hidden");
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

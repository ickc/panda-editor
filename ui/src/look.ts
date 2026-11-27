// The look (DESIGN, "The look: ink and paper"): which ground each side is
// on, and the person's fonts and sizes (their settings file, read by the
// core: protocol 0's `settings`). Writing is the editor, the menu, the bars
// and the dialogs; reading is the preview.
//
// A ground setting is "auto" (side by side, writing on ink
// and reading on paper; one pane at a time, both follow the system's light
// or dark), "system" (the system's everywhere), "ink" or "paper". The
// tokens are ui/public/grounds.css's; this only says which set applies
// where, by `data-ground`.

import type { Layout } from "./layout";
import type { Preview } from "./preview";

export type Ground = "ink" | "paper";
export type GroundSetting = "auto" | "system" | Ground;

export interface SideSettings {
  ground: GroundSetting;
  /** A CSS font list; "" for Panda's own. */
  font: string;
  /** Pixels. */
  size: number;
}

export interface LookSettings {
  write: SideSettings;
  read: SideSettings;
}

/** Panda's own, as the core's (`user.rs`). */
export const DEFAULT_LOOK: LookSettings = {
  write: { ground: "auto", font: "", size: 16 },
  read: { ground: "auto", font: "", size: 17 },
};

export class Look {
  private settings: LookSettings = DEFAULT_LOOK;
  private readonly dark = matchMedia("(prefers-color-scheme: dark)");
  private readonly themeColor = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');

  constructor(
    private readonly layout: Layout,
    private readonly preview: Preview,
    private readonly els: {
      bar: HTMLElement;
      mark: HTMLElement;
      menu: HTMLElement;
      readHead: HTMLElement;
      /** The right side's panels (panels.ts). */
      panels: readonly HTMLElement[];
    },
  ) {
    this.dark.addEventListener("change", () => this.apply());
    layout.onChange = () => this.apply();
    this.apply();
  }

  /** The person's settings, from the core. */
  set(settings: LookSettings): void {
    this.settings = settings;
    this.apply();
  }

  private ground(setting: GroundSetting, side: "write" | "read"): Ground {
    if (setting === "ink" || setting === "paper") return setting;
    if (setting === "auto" && !this.layout.narrow) return side === "write" ? "ink" : "paper";
    return this.dark.matches ? "ink" : "paper";
  }

  private apply(): void {
    const write = this.ground(this.settings.write.ground, "write");
    const read = this.ground(this.settings.read.ground, "read");
    const narrow = this.layout.narrow;
    // on a narrow screen the bar is on the ground of the pane it is over
    const bar = narrow && this.layout.pane === "preview" ? read : write;
    const root = document.documentElement;
    root.dataset["ground"] = write;
    this.els.menu.dataset["ground"] = write;
    this.els.bar.dataset["ground"] = bar;
    this.els.mark.dataset["ground"] = narrow && !this.layout.menuShown ? bar : write;
    this.els.readHead.dataset["ground"] = read;
    for (const p of this.els.panels) p.dataset["ground"] = read;
    side(root.style, "write", this.settings.write);
    this.preview.setRoot((frameRoot) => {
      frameRoot.dataset["ground"] = read;
      side(frameRoot.style, "read", this.settings.read);
    });
    if (this.themeColor !== null) {
      // (the bar's colour, as the style sheet computes it from the tokens)
      this.themeColor.content = getComputedStyle(this.els.bar).backgroundColor;
    }
  }
}

/** A side's font and size as custom properties (style.css and
 * preview.css read them, with Panda's own as their fallbacks). */
function side(style: CSSStyleDeclaration, name: string, s: SideSettings): void {
  if (s.font === "") style.removeProperty(`--${name}-font`);
  else style.setProperty(`--${name}-font`, s.font);
  style.setProperty(`--${name}-size`, `${s.size}px`);
}

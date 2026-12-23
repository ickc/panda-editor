// The look (DESIGN, "The look: ink and paper"): which ground each side is
// on, and the person's fonts and sizes (their settings file, read by the
// core: protocol 0's `settings`). Writing is the editor, the sidebars, the
// bar and the dialogs; reading is the preview.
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
  /** Whether the font's ligatures are drawn (off for writing, on for
   * reading, by default). */
  ligatures: boolean;
}

export interface LookSettings {
  write: SideSettings;
  read: SideSettings;
  /** What is fixed-width and not the person's writing (code in the
   * preview, files of code, the text view, code spans and blocks in the
   * editor): a CSS font list, "" for Panda's own. */
  code: { font: string; ligatures: boolean };
  /** The formulas' font, one of the core's `MATH_FONTS` (mathfonts.ts). */
  math: { font: string };
}

/** Panda's own, as the core's (`user.rs`). */
export const DEFAULT_LOOK: LookSettings = {
  write: { ground: "auto", font: "", size: 16, ligatures: false },
  read: { ground: "auto", font: "", size: 17, ligatures: true },
  code: { font: "", ligatures: false },
  math: { font: "tex" },
};

/** The sizes a side's text may take, as the core's (`user.rs`). */
export const SIZES = { min: 12, max: 32 } as const;

export class Look {
  settings: LookSettings = DEFAULT_LOOK;
  private readonly dark = matchMedia("(prefers-color-scheme: dark)");
  private readonly themeColor = document.querySelector<HTMLMetaElement>('meta[name="theme-color"]');

  constructor(
    private readonly layout: Layout,
    private readonly preview: Preview,
    private readonly els: {
      bar: HTMLElement;
      mark: HTMLElement;
      menu: HTMLElement;
      /** The right sidebar (panels.ts). */
      aside: HTMLElement;
      /** The preview's pane. */
      reading: HTMLElement;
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
    this.els.aside.dataset["ground"] = write;
    this.els.bar.dataset["ground"] = bar;
    this.els.mark.dataset["ground"] = narrow && !this.layout.menuShown ? bar : write;
    this.els.reading.dataset["ground"] = read;
    side(root.style, "write", this.settings.write);
    codeFont(root.style, this.settings.code);
    this.preview.setRoot((frameRoot) => {
      frameRoot.dataset["ground"] = read;
      side(frameRoot.style, "read", this.settings.read);
      codeFont(frameRoot.style, this.settings.code);
    });
    if (this.themeColor !== null) {
      // (the bar's colour, as the style sheet computes it from the tokens)
      this.themeColor.content = getComputedStyle(this.els.bar).backgroundColor;
    }
  }
}

/** The code font as a custom property (style.css's `--mono` and
 * preview.css read it, with Panda's own list as their fallback). */
function codeFont(style: CSSStyleDeclaration, code: LookSettings["code"]): void {
  if (code.font === "") style.removeProperty("--code-font");
  else style.setProperty("--code-font", code.font);
  // (older cores send no `ligatures`: the default, off)
  style.setProperty("--code-ligatures", code.ligatures === true ? "normal" : "none");
}

/** A side's font and size as custom properties (style.css and
 * preview.css read them, with Panda's own as their fallbacks). */
function side(style: CSSStyleDeclaration, name: string, s: SideSettings): void {
  if (s.font === "") style.removeProperty(`--${name}-font`);
  else style.setProperty(`--${name}-font`, s.font);
  style.setProperty(`--${name}-size`, `${s.size}px`);
  // (font-variant-ligatures: style.css and preview.css)
  style.setProperty(`--${name}-ligatures`, (s.ligatures ?? name === "read") ? "normal" : "none");
}

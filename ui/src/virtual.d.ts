// The sealed frame's page, as the build names it (vite.config.ts,
// `figureFrame`): relative to the page's own address.
declare module "virtual:figure-frame" {
  const name: string;
  export default name;
}

// The live frame's page (vite.config.ts, `liveFrame`; DESIGN, "Live
// outputs").
declare module "virtual:live-frame" {
  const name: string;
  export default name;
}

// The filters' frame (vite.config.ts, `runnerFrame`; DESIGN, "Filters in
// a sealed frame").
declare module "virtual:runner-frame" {
  const name: string;
  export default name;
}

// The GFM plugin of Turndown (pastehtml.ts), which ships no types: the
// three plugins used.
declare module "@joplin/turndown-plugin-gfm" {
  import type TurndownService from "turndown";
  export const strikethrough: TurndownService.Plugin;
  export const tables: TurndownService.Plugin;
  export const taskListItems: TurndownService.Plugin;
}

// The programs of the preview's filters that Panda ships, by name: each
// one's address (vite.config.ts, filters.mjs).
declare module "virtual:filters" {
  const addresses: Record<string, string>;
  export default addresses;
}

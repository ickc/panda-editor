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

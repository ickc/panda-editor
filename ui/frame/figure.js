// The sealed frame's own script (DESIGN, "Plotly figures as pictures"):
// it runs after plotly.js and the map outlines, in a frame with no origin
// (`sandbox="allow-scripts"`) whose policy lets nothing in or out. The
// page hands it a figure's JSON, as text, by `postMessage`; it draws it
// with plotly.js, makes an SVG of it, and hands back that SVG's text. It
// answers its parent only, and only messages of the one shape. Nothing it
// says is believed by the page beyond that shape (figures.ts checks it),
// and the SVG is shown only as an `<img>`.
//
// Plain JavaScript, put into the frame's page by the build (vite.config.ts)
// as it is, under its hash.
"use strict";
(() => {
  /** Traces drawn on a map of tiles fetched from the network (maplibre's):
   * they cannot be drawn here, so they are not tried. */
  const TILES = new Set(["scattermap", "choroplethmap", "densitymap", "scattermapbox", "choroplethmapbox", "densitymapbox"]);
  /** A picture's size when the figure names none: plotly's own for a
   * static picture. And the sizes a figure may name. */
  const WIDTH = 700;
  const HEIGHT = 450;
  const SIDE_MIN = 10;
  const SIDE_MAX = 4000;
  const PREFIX = "data:image/svg+xml,";
  const g = document.getElementById("g");
  const answer = (m) => parent.postMessage(m, "*");
  const side = (v, dflt) => (typeof v === "number" && v >= SIDE_MIN && v <= SIDE_MAX ? Math.round(v) : dflt);
  const isObject = (v) => v !== null && typeof v === "object" && !Array.isArray(v);

  async function draw(id, text) {
    let fig;
    try {
      fig = JSON.parse(text);
    } catch {
      return { id, ok: false, reason: "invalid" };
    }
    if (!isObject(fig) || !Array.isArray(fig.data)) return { id, ok: false, reason: "invalid" };
    const data = fig.data.filter(isObject);
    const layout = isObject(fig.layout) ? fig.layout : {};
    if (data.some((t) => TILES.has(t.type))) return { id, ok: false, reason: "tiles" };
    // the detailed outlines (50m) are not shipped: only plotly's default
    for (const [k, v] of Object.entries(layout)) {
      if (/^geo\d*$/.test(k) && isObject(v) && Number(v.resolution) === 50) return { id, ok: false, reason: "outlines" };
    }
    const width = side(layout.width, WIDTH);
    const height = side(layout.height, HEIGHT);
    g.style.width = `${width}px`;
    g.style.height = `${height}px`;
    try {
      await Plotly.newPlot(g, data, { ...layout, width, height }, { staticPlot: true, displayModeBar: false, responsive: false });
      // a type plotly.js does not know becomes a scatter: said, not drawn
      const unknown = (g._fullData || []).some((t) => t._input && typeof t._input.type === "string" && t._input.type !== t.type);
      if (unknown) return { id, ok: false, reason: "unknown" };
      const url = await Plotly.toImage(g, { format: "svg", width, height });
      if (typeof url !== "string" || !url.startsWith(PREFIX)) return { id, ok: false, reason: "threw" };
      return { id, ok: true, svg: decodeURIComponent(url.slice(PREFIX.length)), width, height };
    } catch {
      return { id, ok: false, reason: "threw" };
    } finally {
      try {
        Plotly.purge(g);
      } catch {
        // (the next figure starts from an empty element anyway)
      }
      g.replaceChildren();
    }
  }

  addEventListener("message", (e) => {
    if (e.source !== parent) return;
    const m = e.data;
    if (!isObject(m) || typeof m.id !== "number" || typeof m.figure !== "string") return;
    draw(m.id, m.figure).then(answer, () => answer({ id: m.id, ok: false, reason: "threw" }));
  });
  answer({ ready: true });
})();

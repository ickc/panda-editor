import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

import { defineConfig, type Plugin } from "vite";

/** Modules of the page generated from a package's files, and that
 * package: what they carry of it ships, as if it were imported. */
const GENERATED: Record<string, string> = {
  // scripts/icons.mjs: the icons, from Tabler Icons
  "src/icondata.ts": "node_modules/@tabler/icons",
};

/** Packages that ship outside the page's chunks (the sealed frame's). */
const SHIPPED_ELSEWHERE = new Set<string>();

/** The fonts MathJax's font packages are made from (math-font-licences.json),
 * by package: their glyphs ship under the font's licence, whose text the
 * packages do not carry. */
interface FontLicence {
  font: string;
  licence: "OFL-1.1" | "GFL";
  notice: string;
  also?: string;
}

/** The texts of those licences, in licences/. */
const FONT_LICENCE_TEXTS: Record<FontLicence["licence"], string[]> = {
  "OFL-1.1": ["OFL-1.1.txt"],
  GFL: ["GUST-FONT-LICENSE.txt", "LPPL-1.3c.txt"],
};

/** What plotly's bundle holds (scripts/plotly-bundled.mjs). */
interface Bundled {
  bundle: string;
  packages: { name: string; version: string; license: string; declared?: string; via: string; text: string }[];
}

/** The sealed frame that draws plotly figures (DESIGN, "Plotly figures as
 * pictures"): one page, `assets/figure-frame-<hash>.html`, holding the
 * map outlines plotly.js would fetch, plotly.js (the bundle that
 * figure-bundle.json names) and frame/figure.js, each inline, and a
 * policy that runs those three scripts only, by their hashes, and lets
 * nothing in or out (the server adds its own: FRAME_CSP). The page names
 * it through `virtual:figure-frame`; it is fetched only when a figure is
 * first drawn, never with the page. */
function figureFrame(): Plugin {
  const id = "virtual:figure-frame";
  let made: { name: string; html: string } | null = null;
  let building = false;
  const make = (): { name: string; html: string } => {
    if (made !== null) return made;
    const dir = import.meta.dirname;
    const choice = JSON.parse(readFileSync(join(dir, "figure-bundle.json"), "utf8")) as { package: string; file: string };
    const library = readFileSync(join(dir, "node_modules", choice.package, choice.file), "utf8");
    // (a script's text ends at `</script`, and `<script` after `<!--`
    // would change where: neither may be in it)
    if (/<\/?script/i.test(library)) throw new Error(`${choice.file} holds "<script" or "</script": it cannot be put inline`);
    // the coarse outlines (110m), all of them: the detailed ones (50m)
    // weigh 3.3 MB more, and a figure that asks for them says so
    const topo = join(dir, "node_modules/sane-topojson/dist");
    const outlines: Record<string, unknown> = {};
    for (const f of readdirSync(topo).sort()) {
      const m = /^(.+_110m)\.json$/.exec(f);
      if (m) outlines[m[1]!] = JSON.parse(readFileSync(join(topo, f), "utf8"));
    }
    const assets = `window.PlotlyGeoAssets={topojson:${JSON.stringify(outlines).replace(/</g, "\\u003c")}};`;
    const own = readFileSync(join(dir, "frame/figure.js"), "utf8");
    const scripts = [assets, library, own];
    const hashes = scripts.map((s) => `'sha256-${createHash("sha256").update(s).digest("base64")}'`).join(" ");
    const policy = `default-src 'none'; script-src ${hashes}; style-src 'unsafe-inline'; img-src data: blob:; base-uri 'none'; form-action 'none'`;
    const html =
      `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${policy}">` +
      `<title>Figures</title></head><body><div id="g"></div>` +
      scripts.map((s) => `<script>${s}</script>`).join("") +
      `</body></html>\n`;
    const name = `assets/figure-frame-${createHash("sha256").update(html).digest("hex").slice(0, 12)}.html`;
    SHIPPED_ELSEWHERE.add(`node_modules/${choice.package}`);
    SHIPPED_ELSEWHERE.add("node_modules/sane-topojson");
    made = { name, html };
    return made;
  };
  return {
    name: "figure-frame",
    configResolved(config) {
      building = config.command === "build";
    },
    resolveId: (source) => (source === id ? "\0" + id : null),
    load(source) {
      if (source !== "\0" + id) return null;
      const { name, html } = make();
      if (building) {
        this.emitFile({ type: "asset", fileName: name, source: html });
      }
      return `export default ${JSON.stringify(name)};`;
    },
    configureServer(server) {
      // `npm run dev`: the same page at the same address
      server.middlewares.use((req, res, next) => {
        const { name, html } = make();
        if (req.url !== `/${name}`) return next();
        res.setHeader("Content-Type", "text/html; charset=utf-8");
        res.end(html);
      });
    },
  };
}

/** The live frame (DESIGN, "Live outputs"): one page,
 * `assets/live-frame-<hash>.html`, holding frame/live.js inline, which
 * runs a cell's outputs the page hands it. Its policy is the server's
 * header only (LIVE_CSP: no origin, inline scripts, the library hosts),
 * since what it runs is the outputs' own inline scripts: a `<meta>` could
 * add nothing. The page names it through `virtual:live-frame`; it is
 * fetched only when an output is opened live. */
function liveFrame(): Plugin {
  const id = "virtual:live-frame";
  let building = false;
  const make = (): { name: string; html: string } => {
    const own = readFileSync(join(import.meta.dirname, "frame/live.js"), "utf8");
    if (/<\/?script/i.test(own)) throw new Error('frame/live.js holds "<script" or "</script": it cannot be put inline');
    const style =
      "html{color-scheme:light}body{margin:0;padding:12px;background:#fff;color:#111;font:14px/1.4 system-ui,sans-serif}" +
      "#before{display:none}pre{white-space:pre-wrap;margin:0 0 8px}img{max-width:100%}.output{margin-bottom:8px}";
    const html =
      `<!doctype html><html><head><meta charset="utf-8"><title>Live output</title><style>${style}</style></head>` +
      `<body><div id="before"></div><div id="out"></div><script>${own}</script></body></html>\n`;
    const name = `assets/live-frame-${createHash("sha256").update(html).digest("hex").slice(0, 12)}.html`;
    return { name, html };
  };
  return {
    name: "live-frame",
    configResolved(config) {
      building = config.command === "build";
    },
    resolveId: (source) => (source === id ? "\0" + id : null),
    load(source) {
      if (source !== "\0" + id) return null;
      const { name, html } = make();
      if (building) this.emitFile({ type: "asset", fileName: name, source: html });
      return `export default ${JSON.stringify(name)};`;
    },
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const { name, html } = make();
        if (req.url !== `/${name}`) return next();
        res.setHeader("Content-Type", "text/html; charset=utf-8");
        res.end(html);
      });
    },
  };
}

/** The sealed frame that runs filters (DESIGN, "Filters in a sealed
 * frame"): one page, `assets/runner-frame-<hash>.html`, whose one script
 * is frame/runner.js with frame/runner-worker.js in it as text. Its own
 * policy runs that script only, by its hash, and WebAssembly (the server
 * adds its own: RUNNER_CSP). The page names it through
 * `virtual:runner-frame`; it is fetched when a filter is first run. */
function runnerFrame(): Plugin {
  const id = "virtual:runner-frame";
  const make = (): { name: string; html: string } => {
    const read = (f: string): string => readFileSync(join(import.meta.dirname, "frame", f), "utf8");
    const script = `const WORKER=${JSON.stringify(read("runner-worker.js") + read("note-worker.js"))};\n${read("runner.js")}`;
    if (/<\/?script|<!--/i.test(script)) throw new Error('the runner holds "<script", "</script" or "<!--": it cannot be put inline');
    const hash = createHash("sha256").update(script).digest("base64");
    const policy = `default-src 'none'; script-src 'sha256-${hash}' 'wasm-unsafe-eval'; worker-src blob:; base-uri 'none'; form-action 'none'`;
    const html =
      `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${policy}">` +
      `<title>Filters</title></head><body><script>${script}</script></body></html>\n`;
    const name = `assets/runner-frame-${createHash("sha256").update(html).digest("hex").slice(0, 12)}.html`;
    return { name, html };
  };
  return {
    name: "runner-frame",
    resolveId: (source) => (source === id ? "\0" + id : null),
    load: (source) => (source === "\0" + id ? `export default ${JSON.stringify(make().name)};` : null),
    generateBundle() {
      const { name, html } = make();
      this.emitFile({ type: "asset", fileName: name, source: html });
    },
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const { name, html } = make();
        if (req.url !== `/${name}`) return next();
        res.setHeader("Content-Type", "text/html; charset=utf-8");
        res.end(html);
      });
    },
  };
}

/** The programs the sealed frame runs that Panda ships (DESIGN, "Filters in
 * the preview"), as `filters.mjs` built them: `virtual:filters`, each one's
 * address (named by its bytes, so that a browser keeps it). */
function shippedFilters(): Plugin {
  const id = "virtual:filters";
  const files = (): { name: string; address: string; bytes: Buffer }[] =>
    ["pandoc-xref", "panda-pieces"].map((name) => {
      const bytes = readFileSync(join(import.meta.dirname, "filters", `${name}.wasm`));
      return { name, address: `assets/${name}-${createHash("sha256").update(bytes).digest("hex").slice(0, 16)}.wasm`, bytes };
    });
  return {
    name: "shipped-filters",
    resolveId: (source) => (source === id ? "\0" + id : null),
    load: (source) => (source === "\0" + id ? `export default ${JSON.stringify(Object.fromEntries(files().map((f) => [f.name, f.address])))};` : null),
    generateBundle() {
      for (const f of files()) this.emitFile({ type: "asset", fileName: f.address, source: f.bytes });
    },
    configureServer(server) {
      server.middlewares.use((req, res, next) => {
        const f = files().find((f) => req.url === `/${f.address}`);
        if (f === undefined) return next();
        res.setHeader("Content-Type", "application/wasm");
        res.end(f.bytes);
      });
    },
  };
}

/** Writes `dist/shipped.json`: the folders (as `node_modules/...`, the
 * lock file's keys) of the packages whose code is in the built page, for
 * scripts/check-js-licences.mjs. What a package lists as dependencies but
 * never reaches the page (MathJax lists its build tools) does not ship.
 * And `dist/third-party-licences.txt`: their licences' texts, which the
 * minified code no longer carries (MIT and Apache-2.0 ask for them). */
function shippedPackages(): Plugin {
  return {
    name: "shipped-packages",
    generateBundle(_options, bundle) {
      const folders = new Set<string>();
      for (const file of Object.values(bundle)) {
        if (file.type !== "chunk") continue;
        for (const id of file.moduleIds) {
          const path = id.replace(/\\/g, "/");
          const m = /^.*\/(node_modules\/(?:@[^/]+\/)?[^/]+)\//.exec(path);
          if (m) folders.add(m[1]!);
          // a module generated from a package's files, committed in src/
          const from = GENERATED[path.replace(/^.*\/src\//, "src/")];
          if (from !== undefined) folders.add(from);
        }
      }
      for (const f of SHIPPED_ELSEWHERE) folders.add(f);
      const sorted = [...folders].sort();
      this.emitFile({ type: "asset", fileName: "shipped.json", source: JSON.stringify(sorted, null, 1) });
      const fonts = JSON.parse(readFileSync(join(import.meta.dirname, "math-font-licences.json"), "utf8")) as Record<string, FontLicence>;
      const fontTexts = new Set<string>();
      const texts = sorted.map((folder) => {
        const dir = join(import.meta.dirname, folder);
        const pkg = JSON.parse(readFileSync(join(dir, "package.json"), "utf8")) as { name: string; version: string; license?: string };
        const file = readdirSync(dir).find((f) => /^(licen[cs]e|copying)(\.(md|txt))?$/i.test(f));
        let text = file ? readFileSync(join(dir, file), "utf8").trim() : `(no licence file; package.json: ${folder})`;
        // a font of MathJax's: the font it is made from, under its own licence
        const font = fonts[pkg.name];
        if (font !== undefined) {
          const texts = [...FONT_LICENCE_TEXTS[font.licence], ...(font.also === undefined ? [] : [font.also])];
          for (const t of texts) fontTexts.add(t);
          text =
            `(no licence file in the package; it declares ${pkg.license}, for MathJax's packaging)\n\n` +
            `Its glyphs come from ${font.font}:\n${font.notice}\n` +
            `Under the ${font.licence === "GFL" ? "GUST Font License (an instance of the LaTeX Project Public License 1.3c)" : "SIL Open Font License 1.1"}: ` +
            `its text is at the end of this file${font.also === undefined ? "" : `, with ${font.also}`}.`;
        }
        return `${pkg.name} ${pkg.version}\n\n${text}\n`;
      });
      for (const t of [...fontTexts].sort()) {
        texts.push(`${t} (licences/, for the fonts above)\n\n${readFileSync(join(import.meta.dirname, "licences", t), "utf8").trim()}\n`);
      }
      // what plotly's bundle holds, as its own list says
      if (folders.has(`node_modules/${JSON.parse(readFileSync(join(import.meta.dirname, "figure-bundle.json"), "utf8")).package}`)) {
        const held = JSON.parse(readFileSync(join(import.meta.dirname, "plotly-bundled.json"), "utf8")) as Bundled;
        for (const p of held.packages) {
          const text = p.text || `(no licence file in the package; it declares ${p.declared ?? p.license})`;
          texts.push(`${p.name} ${p.version} (in ${held.bundle}${p.via ? ", " + p.via : ""})\n\n${text}\n`);
        }
      }
      this.emitFile({
        type: "asset",
        fileName: "third-party-licences.txt",
        source: `The page's code includes these packages, under these licences.\n\n${texts.join("\n" + "-".repeat(72) + "\n\n")}`,
      });
    },
  };
}

// `npm run dev` serves the interface with Vite and sends the server's own
// routes to a `panda serve` on its default port.
const panda = "http://127.0.0.1:7263";

export default defineConfig({
  // every address relative to the page's own, so that it works under a
  // secret path too (the macOS application's window: src/address.ts)
  base: "./",
  plugins: [figureFrame(), liveFrame(), runnerFrame(), shippedFilters(), shippedPackages()],
  resolve: {
    alias: [
      // MathJax's SVG output imports its default font through this name:
      // none, MathJax's own module for that, so that the code carries no
      // font; every renderer is given the person's (src/mathfonts.ts, the
      // TeX font of MathJax 3 by default), a file of its own, whole, so
      // that nothing is loaded on demand (DESIGN, decision 8)
      { find: /^#default-font\/.*$/, replacement: "@mathjax/mathjax-tex-font/js/nofont.js" },
    ],
  },
  build: {
    target: "es2022",
    // the page's policy allows scripts from this server only: no inline
    // modulepreload polyfill
    modulePreload: { polyfill: false },
    rolldownOptions: {
      output: {
        // a package's chunk named after it (`lang-python-….js`, not
        // `dist-….js`): what the network tab and the tests can tell apart
        chunkFileNames: (chunk) => {
          const m = /node_modules\/(?:@[^/]+\/)?([^/]+)\/dist\/index\.js$/.exec((chunk.facadeModuleId ?? "").replace(/\\/g, "/"));
          return `assets/${m?.[1] ?? "[name]"}-[hash].js`;
        },
      },
    },
  },
  server: {
    proxy: {
      "/ws": { target: panda, ws: true },
      "/library": panda,
      "/tree": panda,
    },
  },
});

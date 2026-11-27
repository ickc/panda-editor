import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

import { defineConfig, type Plugin } from "vite";

/** Modules of the page generated from a package's files, and that
 * package: what they carry of it ships, as if it were imported. */
const GENERATED: Record<string, string> = {
  // scripts/icons.mjs: the icons, from Tabler Icons
  "src/icondata.ts": "node_modules/@tabler/icons",
};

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
      const sorted = [...folders].sort();
      this.emitFile({ type: "asset", fileName: "shipped.json", source: JSON.stringify(sorted, null, 1) });
      const texts = sorted.map((folder) => {
        const dir = join(import.meta.dirname, folder);
        const pkg = JSON.parse(readFileSync(join(dir, "package.json"), "utf8")) as { name: string; version: string };
        const file = readdirSync(dir).find((f) => /^(licen[cs]e|copying)(\.(md|txt))?$/i.test(f));
        const text = file ? readFileSync(join(dir, file), "utf8").trim() : `(no licence file; package.json: ${folder})`;
        return `${pkg.name} ${pkg.version}\n\n${text}\n`;
      });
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
  plugins: [shippedPackages()],
  resolve: {
    alias: [
      // MathJax's SVG output imports its default font through this name;
      // the font of MathJax 3 (mathjax-tex) is used instead, whole, so that
      // nothing is loaded on demand (DESIGN, decision 8)
      { find: /^#default-font\/(.*)$/, replacement: "@mathjax/mathjax-tex-font/js/$1" },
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
      "/vault": panda,
    },
  },
});

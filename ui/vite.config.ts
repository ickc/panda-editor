import { defineConfig } from "vite";

// `npm run dev` serves the interface with Vite and sends the server's own
// routes to a `panda serve` on its default port.
const panda = "http://127.0.0.1:7263";

export default defineConfig({
  build: {
    target: "es2022",
    // the page's policy allows scripts from this server only: no inline
    // modulepreload polyfill
    modulePreload: { polyfill: false },
  },
  server: {
    proxy: {
      "/ws": { target: panda, ws: true },
      "/vault": panda,
    },
  },
});

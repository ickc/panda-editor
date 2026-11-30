// The page's WebSocket passed through Playwright, so that a test can make
// the network's failures: a connection closed, refused, deaf (nothing passes
// one way or both, nothing is closed), stalled (held, then delivered), or
// a server that names another library (network.spec.ts, soak.spec.ts).

import type { Page, WebSocketRoute } from "@playwright/test";

/** Which way messages are lost: `up` the page's, `down` the server's. */
export type Deaf = "none" | "up" | "down" | "both";

interface Live {
  ws: WebSocketRoute;
  deaf: boolean;
  /** Lost one way only (`deafen(way)` and `state.deaf`). */
  deafUp: boolean;
  deafDown: boolean;
  /** Held while stalled: delivered in order when it ends. */
  held: (() => void)[];
}

/** Passes the page's WebSocket through, and keeps a handle on each
 * connection: `kill()` closes them as a network would, `block` refuses new
 * ones, `deafen()` makes the current ones pass nothing on from then on (in
 * either way) without closing, `dropOpens` closes a connection that is
 * sent an `open` request instead of passing it on, `otherLibrary` makes the
 * server name another library in its `hello` (another folder served at the
 * address). For the soak: `state.deaf` makes the connections made from
 * then on lose messages one way or both (`deafen(way)` the current ones),
 * and `stall()` holds every message, both ways, until `unstall()`. */
export async function relay(page: Page) {
  const state = {
    block: false,
    dropOpens: false,
    /** A request's type (`list`, say): a connection that is sent one is
     * closed instead, as `dropOpens` does for `open`. */
    drop: "",
    otherLibrary: false,
    connections: 0,
    deaf: "none" as Deaf,
    stalled: false,
  };
  const live: Live[] = [];
  await page.routeWebSocket(/\/ws$/, (ws) => {
    state.connections++;
    if (state.block) {
      void ws.close();
      return;
    }
    const server = ws.connectToServer();
    const c: Live = {
      ws,
      deaf: false,
      deafUp: state.deaf === "up" || state.deaf === "both",
      deafDown: state.deaf === "down" || state.deaf === "both",
      held: [],
    };
    const pass = (send: () => void) => {
      if (state.stalled) c.held.push(send);
      else send();
    };
    ws.onMessage((m) => {
      if (c.deaf || c.deafUp) return;
      if (
        typeof m === "string" &&
        ((state.dropOpens && m.includes('"t":"open"')) || (state.drop !== "" && m.includes(`"t":"${state.drop}"`)))
      ) {
        void ws.close();
        return;
      }
      pass(() => server.send(m));
    });
    server.onMessage((m) => {
      if (c.deaf || c.deafDown) return;
      const other = state.otherLibrary && typeof m === "string" && m.includes('"library-id":"');
      pass(() => ws.send(other ? m.replace(/"library-id":"[^"]*"/, '"library-id":"another"') : m));
    });
    live.push(c);
  });
  return {
    state,
    kill: async () => {
      for (const c of live.splice(0)) await c.ws.close();
    },
    /** The current connections lose every message from now on, or only
     * those one way. */
    deafen: (way: Deaf = "both") => {
      for (const c of live) {
        if (way === "both") c.deaf = true;
        if (way === "up") c.deafUp = true;
        if (way === "down") c.deafDown = true;
      }
    },
    stall: () => {
      state.stalled = true;
    },
    unstall: () => {
      state.stalled = false;
      for (const c of live) {
        for (const send of c.held.splice(0)) {
          try {
            send();
          } catch {
            // closed meanwhile: lost with it, as on a network
          }
        }
      }
    },
  };
}

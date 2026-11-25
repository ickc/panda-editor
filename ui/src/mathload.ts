// The formulas' code (MathJax, mathjax.ts: the largest part of the page's
// code), fetched once a note has a formula, for the preview and the editor
// both. A phone whose network comes and goes (a VPN waking) can lose that
// one request: it is then tried again, a few times with growing waits, and
// again whenever the browser says it is online, the page is shown again,
// or the connection to the server comes back. Meanwhile the formulas wait
// (their source shows), and the page says so once. WebKit, Chromium and
// Firefox all fetch a module again when the same `import()` is repeated
// after a failure (tried by the tests, 2026-11-25), so no other address is
// needed.

import type * as MathJaxModule from "./mathjax";

export type MathModule = typeof MathJaxModule;

/** The waits between the tries by themselves, in milliseconds. */
const WAITS = [1000, 4000, 15000];

let module: Promise<MathModule> | null = null;
let arrived: (m: MathModule) => void = () => {};
let done = false;
let trying = false;
let failures = 0;
let timer: ReturnType<typeof setTimeout> | undefined;
let told: (state: "failed" | "arrived") => void = () => {};

/** Who to tell when the code failed to arrive, and when it arrives after
 * a failure (main.ts: the page's notice). */
export function onMathLoading(f: (state: "failed" | "arrived") => void): void {
  told = f;
}

/** The formulas' code: a promise that never fails, kept for the page's
 * life; it settles once the code has arrived, however many tries that
 * took. */
export function loadMath(): Promise<MathModule> {
  if (module === null) {
    module = new Promise((resolve) => (arrived = resolve));
    attempt();
  }
  return module;
}

/** Tries again now, if a try failed (the network may be back). */
export function retryMath(): void {
  if (module !== null && !done && failures > 0) attempt();
}

function attempt(): void {
  if (trying || done) return;
  trying = true;
  clearTimeout(timer);
  import("./mathjax").then(
    (m) => {
      trying = false;
      done = true;
      arrived(m);
      if (failures > 0) told("arrived");
    },
    () => {
      trying = false;
      failures++;
      told("failed");
      const wait = WAITS[failures - 1];
      if (wait !== undefined) timer = setTimeout(attempt, wait);
    },
  );
}

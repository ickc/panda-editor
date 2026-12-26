// The sealed frame that runs filters (DESIGN, "Filters in a sealed frame"):
// it only starts the Worker (frame/runner-worker.js, which the build puts
// in WORKER), hands messages through, and ends a Worker that does not
// come back, which only the page that made it can.
"use strict";
(() => {
  const address = URL.createObjectURL(new Blob([WORKER], { type: "text/javascript" }));
  const page = window.parent;
  let worker = null;
  const start = () => {
    worker?.terminate();
    const w = new Worker(address);
    worker = w;
    w.onmessage = (e) => {
      if (w !== worker) return;
      const out = e.data.out;
      page.postMessage(e.data, "*", out === undefined ? [] : [out.buffer]);
    };
    // (its script did not load, or ran out of memory)
    w.onerror = () => w === worker && page.postMessage({ dead: true }, "*");
    page.postMessage({ ready: true }, "*");
  };
  window.addEventListener("message", (e) => {
    if (e.source !== page) return;
    if (e.data.restart === true) start();
    else worker.postMessage(e.data);
  });
  start();
})();

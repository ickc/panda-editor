// The sealed frame that runs filters (DESIGN, "Filters in a sealed frame"):
// it only starts the Worker (frame/runner-worker.js, which the build puts
// in WORKER) and ends one that does not come back, which only the page that
// made it can. The page and the Worker talk through a port of their own: a
// message through this frame would wait for the page's thread, which the
// frame shares, once more each way.
"use strict";
(() => {
  const address = URL.createObjectURL(new Blob([WORKER], { type: "text/javascript" }));
  const page = window.parent;
  let worker = null;
  const start = () => {
    worker?.terminate();
    const w = new Worker(address);
    const { port1, port2 } = new MessageChannel();
    worker = w;
    // (its script did not load, or ran out of memory)
    w.onerror = () => w === worker && page.postMessage({ dead: true }, "*");
    w.postMessage(null, [port1]);
    page.postMessage({ ready: true }, "*", [port2]);
  };
  window.addEventListener("message", (e) => {
    if (e.source === page && e.data.restart === true) start();
  });
  start();
})();

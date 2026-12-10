// Panda's own script in the Site view's sealed frame (DESIGN, "The Site
// view", "The frame's script"). The server puts it first in the page's
// <head>, before any of the site's: it runs with no origin of the editor's
// (`sandbox allow-scripts`), beside the site's own scripts, which can read
// and change all it does here. So it holds nothing the page needs to keep,
// and the page believes nothing of it that the site could not say itself.
//
// Messages (`postMessage`; the page's side checks each as hostile,
// ui/src/sitemsg.ts):
//   in, from the parent only:
//     {panda: "page", version, html}  the page made again: its body put in
//                                     place of this one's (the page's task
//                                     replaces only the blocks that changed)
//     {panda: "scroll", id}           show the element of that id at the top
//   out, to the parent:
//     {panda: "ready"}                the page is loaded
//     {panda: "shown", version}       a page handed in is in place
//     {panda: "headings", at: [[id, y], …]}  the headings with an id, and
//                                     where each is from the top
//     {panda: "link", href}           a link was followed: the page decides
//                                     (a note of the site, or a new tab)
//
// Plain JavaScript, served as it is (the server hashes its text for the
// policy: any change of a byte changes the hash, which is computed at run
// time, not written down). It is put inline: neither the end of a script
// element nor the start of an HTML comment may be written in it (the
// server's test checks).
"use strict";
(() => {
  const up = window.parent;
  const say = (m) => up.postMessage(m, "*");
  const MAX_HEADINGS = 5000;

  // A click never navigates the frame: the page decides where a link
  // leads. First of every listener (capture, on the window), so that a
  // site's own (fetched navigation) never sees it.
  const follow = (e) => {
    const t = e.target;
    const a = t instanceof Element ? t.closest("a[href], area[href]") : null;
    if (a === null) return;
    const raw = a.getAttribute("href") ?? "";
    let url;
    try {
      // a link from the site's root (`/x`): from the frame's site root,
      // which is not its origin's (DESIGN, "The frame's address")
      const root = /^\/site\/[0-9a-f]{32}\//.exec(location.pathname);
      url =
        root !== null && raw.startsWith("/") && !raw.startsWith("//")
          ? new URL(raw.slice(1), location.origin + root[0])
          : new URL(raw, document.baseURI);
    } catch {
      e.preventDefault();
      return;
    }
    // a place on this page: the frame scrolls to it itself
    const here = new URL(location.href);
    if (url.hash !== "" && url.origin === here.origin && url.pathname === here.pathname && url.search === here.search) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    say({ panda: "link", href: url.href });
  };
  addEventListener("click", follow, true);
  addEventListener("auxclick", follow, true);

  const headings = () => {
    const at = [];
    for (const h of document.querySelectorAll("h1[id], h2[id], h3[id], h4[id], h5[id], h6[id]")) {
      if (at.length >= MAX_HEADINGS) break;
      at.push([h.id, Math.max(0, Math.round(h.getBoundingClientRect().top + scrollY))]);
    }
    say({ panda: "headings", at });
  };

  addEventListener("message", (e) => {
    if (e.source !== up) return;
    const m = e.data;
    if (m === null || typeof m !== "object") return;
    if (m.panda === "page" && typeof m.html === "string") {
      // parsed inertly: what it holds runs nothing when put in place
      const doc = new DOMParser().parseFromString(m.html, "text/html");
      document.body.replaceWith(document.adoptNode(doc.body));
      if (doc.title !== "") document.title = doc.title;
      say({ panda: "shown", version: Number.isSafeInteger(m.version) ? m.version : 0 });
      headings();
    } else if (m.panda === "scroll" && typeof m.id === "string") {
      document.getElementById(m.id)?.scrollIntoView({ block: "start" });
    }
  });

  addEventListener("DOMContentLoaded", () => {
    say({ panda: "ready" });
    headings();
  });
})();

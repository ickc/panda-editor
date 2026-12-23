// Panda's own script in the Site view's sealed frame (DESIGN, "The Site
// view", "The frame", and "The Site view's page"). The server
// puts it first in the page's <head>, before any of the site's: it runs
// with no origin of the editor's (`sandbox allow-scripts`), beside the
// site's own scripts, which can read and change all it does here. So it
// holds nothing the page needs to keep, and the page believes nothing of
// it that the site could not say itself.
//
// Messages (`postMessage`; the page's side checks each as hostile,
// ui/src/sitemsg.ts):
//   in, from the parent only:
//     {panda: "page", version, html}  the page made again. The first after
//                                     a load is the page loaded (its
//                                     parsed copy kept, nothing changed);
//                                     each after it replaces only the run
//                                     of nodes whose HTML changed
//     {panda: "scroll", id, y}        the element of that id put y pixels
//                                     from the top (y may be negative)
//     {panda: "scroll", top}          scrolled to `top`
//   out, to the parent:
//     {panda: "ready"}                the page is loaded
//     {panda: "shown", version}       a page handed in is in place (a
//                                     frame later); "full" when it could
//                                     not be put in by its blocks: the
//                                     parent loads it again
//     {panda: "headings", at: [[id, y], …]}  the headings with an id, and
//                                     where each is from the top
//     {panda: "scrolled", y}          the page was scrolled (once a frame)
//     {panda: "heading", id, y}       a click on a heading (not a link):
//                                     its id, its top in the frame's view
//     {panda: "link", href}           a link was followed: the page decides
//                                     (a note of the site, or a new tab)
//
// Blocks replaced: the HTML handed in is parsed inertly and compared, node
// by node, with the parsed copy of the page before (never with the live
// page, which the site's scripts change: MathJax's output, a theme's
// buttons). At each level the run between the first and the last child
// whose HTML differs is replaced in the live page; a run of one element
// for one of the same tag and attributes is gone into instead, so that a
// key in one paragraph of `<main><article>…` replaces that paragraph. The
// live page's children at a level are those this script put there or
// found at the load (`ours`): what the site's scripts added later is left
// where it is. A level whose children no longer match is replaced whole
// one level up; the <body> itself, or a <head> or the body's attributes
// that differ: the parent loads the page again (its scroll kept). After a
// replacement, MathJax (if the page has it) typesets the new nodes, and
// the event `panda:replaced` (its `detail.nodes` the new nodes) is
// dispatched on the document for a theme's own scripts: the one hook.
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
  /** How deep the comparison goes into one element for one. */
  const MAX_DEPTH = 12;

  // A click never navigates the frame: the page decides where a link
  // leads. First of every listener (capture, on the window), so that a
  // site's own (fetched navigation) never sees it.
  const follow = (e) => {
    const t = e.target;
    const a = t instanceof Element ? t.closest("a[href], area[href]") : null;
    if (a === null) {
      // a click on a heading: the editor goes to it
      const h = e.type === "click" && t instanceof Element ? t.closest("h1[id], h2[id], h3[id], h4[id], h5[id], h6[id]") : null;
      if (h !== null && (getSelection()?.isCollapsed ?? true)) say({ panda: "heading", id: h.id, y: Math.round(h.getBoundingClientRect().top) });
      return;
    }
    const raw = a.getAttribute("href") ?? "";
    let url;
    try {
      // a link from the site's root (`/x`): from the frame's site root,
      // which is not its origin's (DESIGN, "The frame"); one a script made
      // from the frame's address (Pagefind's results) has it already
      const root = /^\/site\/[0-9a-f]{32}\//.exec(location.pathname);
      url =
        root !== null && raw.startsWith("/") && !raw.startsWith("//") && !raw.startsWith(root[0])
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
  // A search box (a form sent by GET): the sandbox sends no form, so its
  // address is told as a link's. (After the site's own listeners, which may
  // have taken it.)
  const send = (e, form) => {
    if (e.defaultPrevented || form === null || form.method !== "get") return;
    e.preventDefault();
    const url = new URL(form.action);
    url.search = new URLSearchParams([...new FormData(form)].filter((f) => typeof f[1] === "string")).toString();
    say({ panda: "link", href: url.href });
  };
  addEventListener("keydown", (e) => {
    const t = e.target;
    if (e.key === "Enter" && !e.isComposing && t instanceof HTMLInputElement) send(e, t.form);
  });
  addEventListener("click", (e) => {
    const b = e.target instanceof Element ? e.target.closest("button, input[type=submit]") : null;
    if (b !== null && b.type === "submit") send(e, b.form);
  });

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
  // (again once a frame at most, when the page's height changes: an image
  // or a font that loaded, MathJax's output)
  let measuring = false;
  const remeasure = () => {
    if (measuring) return;
    measuring = true;
    requestAnimationFrame(() => {
      measuring = false;
      headings();
    });
  };

  // the scroll position, once a frame at most
  let scrolling = false;
  addEventListener(
    "scroll",
    () => {
      if (scrolling) return;
      scrolling = true;
      requestAnimationFrame(() => {
        scrolling = false;
        say({ panda: "scrolled", y: Math.max(0, scrollY) });
      });
    },
    { passive: true },
  );

  /** The live nodes that are the page's (found at the load, or put in by
   * this script), as opposed to the site's scripts' own. */
  const ours = new WeakSet();
  const own = (n) => {
    ours.add(n);
    const walk = document.createTreeWalker(n, NodeFilter.SHOW_ALL);
    for (let m = walk.nextNode(); m !== null; m = walk.nextNode()) ours.add(m);
  };
  /** The parsed copy of the page now (never shown). */
  let copy = null;

  const keys = new WeakMap();
  const keyOf = (n) => {
    let k = keys.get(n);
    if (k === undefined) {
      k = n.nodeType === Node.ELEMENT_NODE ? n.outerHTML : n.nodeType + ":" + n.nodeValue;
      keys.set(n, k);
    }
    return k;
  };
  const shell = (e) => e.cloneNode(false).outerHTML;

  /** Puts `next`'s children in place of `old`'s (both parsed) in `live`,
   * replacing the run that differs; the new live nodes into `added`.
   * False when `live`'s children are not `old`'s (nothing changed). */
  const patch = (old, next, live, depth, added, gone) => {
    const a = Array.from(old.childNodes);
    const b = Array.from(next.childNodes);
    const l = Array.from(live.childNodes).filter((n) => ours.has(n));
    if (l.length !== a.length) return false;
    for (let i = 0; i < a.length; i++) {
      if (l[i].nodeType !== a[i].nodeType || (a[i].nodeType === Node.ELEMENT_NODE && l[i].localName !== a[i].localName)) return false;
    }
    let s = 0;
    while (s < a.length && s < b.length && keyOf(a[s]) === keyOf(b[s])) s++;
    if (s === a.length && s === b.length) return true;
    let ea = a.length;
    let eb = b.length;
    while (ea > s && eb > s && keyOf(a[ea - 1]) === keyOf(b[eb - 1])) {
      ea--;
      eb--;
    }
    // one element for one of the same tag and attributes: gone into
    const one = ea - s === 1 && eb - s === 1 && a[s].nodeType === Node.ELEMENT_NODE && b[s].nodeType === Node.ELEMENT_NODE;
    if (one && depth < MAX_DEPTH && shell(a[s]) === shell(b[s]) && patch(a[s], b[s], l[s], depth + 1, added, gone)) return true;
    const after = ea < l.length ? l[ea] : null;
    for (const n of l.slice(s, ea)) {
      gone.push(n);
      n.remove();
    }
    for (const n of b.slice(s, eb)) {
      const fresh = document.importNode(n, true);
      own(fresh);
      live.insertBefore(fresh, after);
      added.push(fresh);
    }
    return true;
  };

  /** What the page's own scripts redo after a replacement: MathJax's
   * typeset of the new nodes (version 3's, or 2's queue), and the one
   * hook. Any error is the site's. */
  const redo = (added, gone) => {
    const mj = window.MathJax;
    try {
      if (mj && typeof mj.typesetPromise === "function") {
        if (typeof mj.typesetClear === "function") mj.typesetClear(gone);
        mj.typesetPromise(added).catch(() => {});
      } else if (mj && mj.Hub && typeof mj.Hub.Queue === "function") {
        for (const n of added) mj.Hub.Queue(["Typeset", mj.Hub, n]);
      }
    } catch {
      // the site's MathJax
    }
    try {
      document.dispatchEvent(new CustomEvent("panda:replaced", { detail: { nodes: added } }));
    } catch {
      // a listener of the site's
    }
  };

  /** A page handed in: true when it is in place, false when it must be
   * loaded again (its head or the body's attributes changed, or the body
   * is no longer the page's). */
  const update = (html) => {
    const next = new DOMParser().parseFromString(html, "text/html");
    if (copy === null) {
      // the page that was loaded: kept to compare with
      copy = next;
      return true;
    }
    const before = copy;
    copy = next;
    if (shell(before.body) !== shell(next.body)) return false;
    const added = [];
    const gone = [];
    if (!patch(before.body, next.body, document.body, 0, added, gone)) return false;
    if (next.title !== "") document.title = next.title;
    if (added.length > 0 || gone.length > 0) redo(added, gone);
    return true;
  };

  /** Scrolls as asked; again at the load's end (Firefox can put a page
   * back at its top then). */
  let wanted = null;
  const scroll = (m) => {
    if (typeof m.id === "string") {
      const e = document.getElementById(m.id);
      if (e === null) return;
      const y = typeof m.y === "number" && Number.isFinite(m.y) ? m.y : 0;
      scrollTo(0, Math.max(0, e.getBoundingClientRect().top + scrollY - y));
    } else if (typeof m.top === "number" && Number.isFinite(m.top)) {
      scrollTo(0, Math.max(0, m.top));
    } else return;
    if (document.readyState !== "complete") wanted = m;
  };
  addEventListener("load", () => {
    if (wanted !== null) scroll(wanted);
    wanted = null;
    remeasure();
  });

  addEventListener("message", (e) => {
    if (e.source !== up) return;
    const m = e.data;
    if (m === null || typeof m !== "object") return;
    if (m.panda === "page" && typeof m.html === "string") {
      const version = Number.isSafeInteger(m.version) ? m.version : 0;
      const ok = update(m.html);
      requestAnimationFrame(() => {
        say(ok ? { panda: "shown", version } : { panda: "shown", version, full: true });
        if (ok) headings();
      });
    } else if (m.panda === "scroll") {
      scroll(m);
    }
  });

  addEventListener("DOMContentLoaded", () => {
    if (document.body !== null) own(document.body);
    if (typeof ResizeObserver === "function") new ResizeObserver(remeasure).observe(document.documentElement);
    // (ready at once: a frame out of view may get no animation frame in
    // WebKit; the headings once laid out)
    say({ panda: "ready" });
    requestAnimationFrame(headings);
  });
})();

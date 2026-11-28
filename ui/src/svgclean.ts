// The sealed frame's SVG, made safe to be a document (DESIGN, "Plotly
// figures as pictures"). As an `<img>` an SVG runs nothing and fetches
// nothing; but its `blob:` address is of the page's origin, and opened as
// a page of its own ("Open Image in New Tab") it is a document: tried in
// the three engines, its `javascript:` link ran with the page's origin in
// Chromium, and Firefox ran its script and its handlers and fetched its
// images. The frame is not trusted (a figure that took plotly.js over
// could make it say anything), so what it hands back is parsed here,
// inertly (a parsed XML document runs nothing and loads nothing), and
// only drawing is kept: SVG elements of a list (no `<style>`: plotly's
// pictures have none), attributes that are not handlers, addresses that
// are fragments (or, on an image, a picture's `data:`), values that call
// only the functions of a list (colours, transforms, `url(#…)`) and hold
// no at-rule. What is left can do nothing as a document either.

const SVG = "http://www.w3.org/2000/svg";
const XLINK = "http://www.w3.org/1999/xlink";

/** The elements kept (drawing only); any other is removed with all it
 * holds (`script`, `foreignObject`, `a` with its link: see below, the
 * animations, which can set an address). */
const KEPT = new Set([
  "svg", "g", "defs", "symbol", "use", "title", "desc", "metadata",
  "path", "rect", "circle", "ellipse", "line", "polyline", "polygon",
  "text", "tspan", "textPath",
  "image", "clipPath", "mask", "pattern", "marker",
  "linearGradient", "radialGradient", "stop",
  "filter", "feBlend", "feColorMatrix", "feComponentTransfer", "feComposite", "feConvolveMatrix",
  "feDiffuseLighting", "feDisplacementMap", "feDistantLight", "feDropShadow", "feFlood", "feFuncA",
  "feFuncB", "feFuncG", "feFuncR", "feGaussianBlur", "feMerge", "feMergeNode", "feMorphology",
  "feOffset", "fePointLight", "feSpecularLighting", "feSpotLight", "feTile", "feTurbulence",
]);

/** A picture's `data:` address, which an `<image>` may keep (a raster
 * image: no script, nothing fetched). */
const PICTURE = /^data:image\/(png|jpeg|gif|webp);/i;

/** The functions a value may call: those plotly's pictures use, and their
 * kin (colours, transforms). `url(` only to a fragment (below). */
const FUNCTIONS = new Set(["url", "rgb", "rgba", "hsl", "hsla", "translate", "rotate", "scale", "matrix", "skewx", "skewy"]);

/** Whether a value (an attribute, a `style`'s declarations) could name
 * something outside: a function not of the list (CSS has many ways to
 * name an address: `image-set(`, `image(`, `cross-fade(`, `src(`…), a
 * `url(` that is not a fragment, an at-rule, an escape. */
function outward(value: string): boolean {
  if (/[@\\]/.test(value)) return true;
  for (const m of value.matchAll(/([a-zA-Z_-]*)\s*\(/g)) {
    const name = (m[1] ?? "").toLowerCase();
    if (!FUNCTIONS.has(name)) return true;
    if (name === "url" && !/^\s*['"]?\s*#/.test(value.slice((m.index ?? 0) + m[0].length))) return true;
  }
  return false;
}

/** The attributes of the XML namespace kept: not `xml:base`, which would
 * make a fragment an address elsewhere. */
const XML_KEPT = new Set(["space", "lang"]);

/** The SVG's text with only drawing left, or null when it is not an SVG. */
export function cleanSvg(text: string): string | null {
  const doc = new DOMParser().parseFromString(text, "image/svg+xml");
  const root = doc.documentElement;
  if (root.namespaceURI !== SVG || root.localName !== "svg" || doc.getElementsByTagName("parsererror").length > 0) return null;
  clean(root);
  return new XMLSerializer().serializeToString(root);
}

function clean(e: Element): void {
  for (const a of Array.from(e.attributes)) {
    const name = a.localName.toLowerCase();
    const value = a.value.trim();
    const isHref = name === "href" && (a.namespaceURI === null || a.namespaceURI === XLINK);
    const keep =
      !name.startsWith("on") &&
      (a.namespaceURI === null ||
        a.namespaceURI === XLINK ||
        (a.namespaceURI === "http://www.w3.org/XML/1998/namespace" && XML_KEPT.has(a.localName)) ||
        a.namespaceURI === "http://www.w3.org/2000/xmlns/") &&
      (!isHref || value.startsWith("#") || (e.localName === "image" && PICTURE.test(value))) &&
      (a.namespaceURI !== XLINK || isHref) &&
      !outward(value);
    if (!keep) e.removeAttributeNode(a);
  }
  for (const c of Array.from(e.childNodes)) {
    if (c.nodeType === Node.ELEMENT_NODE) {
      const child = c as Element;
      if (child.namespaceURI !== SVG) {
        child.remove();
      } else if (child.localName === "a") {
        // a link's content kept, without the link (in a text, as a span)
        const inText = e.localName === "text" || e.localName === "tspan" || e.localName === "textPath";
        const g = e.ownerDocument.createElementNS(SVG, inText ? "tspan" : "g");
        g.append(...Array.from(child.childNodes));
        child.replaceWith(g);
        clean(g);
      } else if (!KEPT.has(child.localName)) {
        child.remove();
      } else {
        clean(child);
      }
    } else if (c.nodeType !== Node.TEXT_NODE && c.nodeType !== Node.CDATA_SECTION_NODE) {
      // (comments, processing instructions: `<?xml-stylesheet?>`)
      c.remove();
    }
  }
}

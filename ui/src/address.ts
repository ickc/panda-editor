// The server's addresses, made from the page's own: `/` as a rule, and
// `/SECRET/` when the address holds a secret path (the macOS
// application's window: DESIGN, "The macOS application"), which the server
// takes off before its routes see a request. No address of the page
// begins with `/`.

/** The folder the page was served from (the `.` of its address). */
export function pageRoot(): URL {
  return new URL(".", location.href);
}

/** The address of `rel` (no leading `/`) on this server. */
export function serverAddress(rel: string): URL {
  return new URL(rel, pageRoot());
}

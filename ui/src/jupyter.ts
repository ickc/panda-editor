// The Jupyter server's address as a person types or pastes it (power
// mode's connect dialog: power.ts; DESIGN, "Power mode: a Jupyter
// server"). Pure, so that Node can run its tests on this file as it is
// (only erasable TypeScript).
//
// Jupyter prints `http://127.0.0.1:8888/lab?token=abc`: the token is
// moved out of the address (it goes in its own field, and the core sends
// it in a header only), and the address keeps only what the core takes:
// `http` or `https`, the host and port, and a path for a server under one
// (JupyterHub's `/user/NAME`), never a user, a query or a fragment.

/** What an address typed or pasted gives: the address the core is sent,
 * and the token it held (`null` when it held none). */
export interface SplitAddress {
  address: string;
  token: string | null;
}

/** The longest address the core takes (and remembers), in bytes. */
export const ADDRESS_MAX = 2048;

/** The pages of Jupyter's own interfaces, at the end of an address
 * copied from a browser or from what the server printed: what follows
 * them is not the server's address. */
const PAGES = new Set(["lab", "tree", "notebooks", "edit", "view", "doc", "nbclassic", "retro", "voila", "consoles", "terminals"]);

/** Reads an address: the address itself, and the token it held; a
 * sentence when it cannot be an address of a Jupyter server. */
export function splitAddress(typed: string): SplitAddress | { error: string } {
  let text = typed.trim();
  if (text === "") return { error: "Type the Jupyter server’s address (as it prints it: http://127.0.0.1:8888/…)." };
  // (`localhost:8888`, as people say it: http)
  if (!/^[a-z][a-z0-9+.-]*:\/\//i.test(text)) text = `http://${text}`;
  let url: URL;
  try {
    url = new URL(text);
  } catch {
    return { error: "This is not an address (http://… or https://…)." };
  }
  if (url.protocol !== "http:" && url.protocol !== "https:") return { error: "The address must begin with http:// or https://." };
  if (url.hostname === "") return { error: "The address has no host." };
  if (url.username !== "" || url.password !== "") {
    return { error: "The address holds a user name or a password: give the token in its own field instead." };
  }
  const token = url.searchParams.get("token");
  // the path up to Jupyter's own pages (`/lab`, `/tree/…`), without a
  // final slash: the server's base
  const parts = url.pathname.split("/").filter((p) => p !== "");
  const page = parts.findIndex((p) => PAGES.has(p));
  const base = (page < 0 ? parts : parts.slice(0, page)).join("/");
  const address = `${url.protocol}//${url.host}${base === "" ? "" : `/${base}`}`;
  if (new TextEncoder().encode(address).length > ADDRESS_MAX) return { error: "The address is too long." };
  return { address, token: token === null || token === "" ? null : token };
}

/** What the address's way to the server says about the token and the
 * code sent on it: nothing to say (`https`, or this machine), a tailnet
 * (which encrypts it), or plain `http` over a network. */
export type Transport = "safe" | "tailnet" | "plain";

/** Whether `host` (a URL's `hostname`) is this machine. */
function loopback(host: string): boolean {
  const h = host.toLowerCase();
  return h === "localhost" || h.endsWith(".localhost") || h === "[::1]" || /^127\.\d+\.\d+\.\d+$/.test(h);
}

/** Whether `host` is a tailnet's: an address of Tailscale's range
 * (100.64.0.0/10), or a name of its MagicDNS (`….ts.net`). */
function tailnet(host: string): boolean {
  const h = host.toLowerCase();
  if (h.endsWith(".ts.net") || h === "ts.net") return true;
  const m = /^100\.(\d+)\.\d+\.\d+$/.exec(h);
  return m !== null && Number(m[1]) >= 64 && Number(m[1]) <= 127;
}

/** How the token and the code travel to the server at `address` (an
 * address `splitAddress` gave). */
export function transportOf(address: string): Transport {
  let url: URL;
  try {
    url = new URL(address);
  } catch {
    return "safe";
  }
  if (url.protocol !== "http:" || loopback(url.hostname)) return "safe";
  return tailnet(url.hostname) ? "tailnet" : "plain";
}

/** The words under the address (none when there is nothing to say). */
export function transportWords(t: Transport): string {
  switch (t) {
    case "safe":
      return "";
    case "tailnet":
      return "Plain http, but over your tailnet, which encrypts it.";
    case "plain":
      return "Plain http: the token and your code travel unencrypted.";
  }
}

// ---- the cells, for running and moving on (notebook.ts gives them) ----

/** A notebook's cell in its text: its kind, and where it is (UTF-16). */
export interface CellPlace {
  kind: "markdown" | "code" | "raw";
  from: number;
  to: number;
}

/** The cell that holds `pos` (its index), or -1. */
export function cellAt(cells: readonly CellPlace[], pos: number): number {
  return cells.findIndex((c) => c.from <= pos && pos <= c.to);
}

/** The cell after the one at `pos` (or, at no cell, the first after
 * `pos`): its index, or -1 when there is none. */
export function nextCell(cells: readonly CellPlace[], pos: number): number {
  const here = cellAt(cells, pos);
  if (here >= 0) return here + 1 < cells.length ? here + 1 : -1;
  return cells.findIndex((c) => c.from > pos);
}

/** How many lines of a cell come before its content (0 or 1): a code
 * cell's opening fence, a raw cell's or a region's opening marker. */
export function contentLine(kind: CellPlace["kind"], first: string): 0 | 1 {
  const line = first.trim();
  if (kind === "code") return /^(`{3,}|~{3,})/.test(line) ? 1 : 0;
  return /^<!--\s*#(raw|region|md)\b.*-->$/.test(line) ? 1 : 0;
}

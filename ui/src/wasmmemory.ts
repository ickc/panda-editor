// A bound on the memory of a WebAssembly program, written into the
// program itself (DESIGN, "Filters in a sealed frame"): a program that
// makes its own memory says in its bytes how far it may grow, and a web
// engine takes a bound from nowhere else.

/** A page of a wasm memory, in bytes. */
export const PAGE = 65536;

const MEMORY_SECTION = 5;

/** `value` as LEB128. */
function leb(value: number): number[] {
  const out: number[] = [];
  do {
    const more = value > 0x7f;
    out.push((value & 0x7f) | (more ? 0x80 : 0));
    value >>>= 7;
  } while (value > 0);
  return out;
}

/** `bytes` with its memory bound to `pages` (or to its own bound, if that
 * is lower). Null: not a module of one ordinary memory of its own, or one
 * that begins with more than that. The rest of it is not looked at: the
 * engine does that when it compiles it. */
export function withMemoryBound(bytes: Uint8Array, pages: number): Uint8Array<ArrayBuffer> | null {
  if (bytes.length < 8 || bytes[0] !== 0 || bytes[1] !== 0x61 || bytes[2] !== 0x73 || bytes[3] !== 0x6d) return null;
  let at = 8;
  const number = (): number => {
    let value = 0;
    for (let shift = 0; shift < 35; shift += 7) {
      const b = bytes[at++];
      if (b === undefined) return NaN;
      value += (b & 0x7f) * 2 ** shift;
      if ((b & 0x80) === 0) return value;
    }
    return NaN;
  };
  while (at < bytes.length) {
    const start = at;
    const id = bytes[at++];
    const size = number();
    const end = at + size;
    if (!(end <= bytes.length)) return null;
    if (id !== MEMORY_SECTION) {
      at = end;
      continue;
    }
    const count = number();
    const flags = number();
    const least = number();
    // (0: no bound; 1: one. The others are shared and 64-bit memories)
    if (count !== 1 || (flags !== 0 && flags !== 1)) return null;
    const own = flags === 1 ? number() : pages;
    if (at !== end || !(least <= pages) || Number.isNaN(own)) return null;
    const body = [1, 1, ...leb(least), ...leb(Math.min(own, pages))];
    const section = [MEMORY_SECTION, ...leb(body.length), ...body];
    const out = new Uint8Array(start + section.length + bytes.length - end);
    out.set(bytes.subarray(0, start));
    out.set(section, start);
    out.set(bytes.subarray(end), start + section.length);
    return out;
  }
  return null;
}

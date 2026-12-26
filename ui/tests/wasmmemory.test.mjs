// A bound on a program's memory (src/wasmmemory.ts).
import assert from "node:assert/strict";
import { test } from "node:test";

import { withMemoryBound } from "../src/wasmmemory.ts";

/** A module of one memory (its limits as bytes), exported as `memory`, and
 * a custom section before and after. */
const module = (...limits) => {
  const custom = [0, 3, 1, 0x61, 9];
  return new Uint8Array([0, 0x61, 0x73, 0x6d, 1, 0, 0, 0, ...custom, 5, 1 + limits.length, 1, ...limits, 7, 10, 1, 6, ...Buffer.from("memory"), 2, 0, ...custom]);
};
const memoryOf = (bytes) => new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports.memory;
const grows = (bytes, to) => {
  const m = memoryOf(bytes);
  const now = m.buffer.byteLength / 65536;
  try {
    m.grow(to - now);
    return true;
  } catch {
    return false;
  }
};

test("a memory with no bound gets one", () => {
  const m = module(0, 2);
  assert.ok(grows(m, 301));
  const b = withMemoryBound(m, 300);
  assert.equal(memoryOf(b).buffer.byteLength, 2 * 65536);
  assert.ok(grows(b, 300));
  assert.ok(!grows(b, 301));
});

test("a bound of its own is kept if lower, and lowered if higher", () => {
  assert.ok(!grows(withMemoryBound(module(1, 1, 5), 300), 6));
  const b = withMemoryBound(module(1, 1, 0x80, 0x80, 4), 300);
  assert.ok(grows(b, 300));
  assert.ok(!grows(b, 301));
});

test("what is not one ordinary memory within the bound is refused", () => {
  assert.equal(withMemoryBound(module(0, 9), 8), null, "begins with more");
  assert.equal(withMemoryBound(module(3, 1, 2), 8), null, "shared");
  assert.equal(withMemoryBound(module(4, 1), 8), null, "64-bit");
  assert.equal(withMemoryBound(new Uint8Array([0, 0x61, 0x73, 0x6d, 1, 0, 0, 0]), 8), null, "none");
  assert.equal(withMemoryBound(new TextEncoder().encode("#!/usr/bin/env lua"), 8), null, "not wasm");
  const whole = module(0, 1);
  // (its memory section ends at 18: a cut after it is the engine's to refuse)
  for (let n = 0; n < 18; n++) assert.equal(withMemoryBound(whole.subarray(0, n), 8), null, `cut at ${n}`);
});

// A Jupyter server's address as typed or pasted (jupyter.ts): the token
// moved out of it, Jupyter's own pages and the query dropped, what the
// core refuses refused here first, and what is said of plain http. Run by
// Node, which reads the TypeScript file as it is:
//
//     node --experimental-strip-types --test ui/tests/jupyter.test.mjs
import assert from "node:assert/strict";
import test from "node:test";

import { ADDRESS_MAX, splitAddress, transportOf, transportWords } from "../src/jupyter.ts";

test("what Jupyter prints: the token moved out, /lab and the query dropped", () => {
  assert.deepEqual(splitAddress("http://127.0.0.1:8888/lab?token=abc123"), { address: "http://127.0.0.1:8888", token: "abc123" });
  assert.deepEqual(splitAddress("  http://localhost:8888/tree?token=x%2By  "), { address: "http://localhost:8888", token: "x+y" });
  assert.deepEqual(splitAddress("http://127.0.0.1:8888/?token=t"), { address: "http://127.0.0.1:8888", token: "t" });
  assert.deepEqual(splitAddress("http://127.0.0.1:8888/lab/tree/a/b.ipynb?token=t#x"), { address: "http://127.0.0.1:8888", token: "t" });
});

test("an address alone: kept, its final slash and fragment dropped; no token", () => {
  assert.deepEqual(splitAddress("http://127.0.0.1:8888"), { address: "http://127.0.0.1:8888", token: null });
  assert.deepEqual(splitAddress("https://jupyter.example.org/"), { address: "https://jupyter.example.org", token: null });
  assert.deepEqual(splitAddress("http://h:1/?token="), { address: "http://h:1", token: null });
  assert.deepEqual(splitAddress("http://h:1/#frag"), { address: "http://h:1", token: null });
  // (as people say it: http)
  assert.deepEqual(splitAddress("localhost:8888"), { address: "http://localhost:8888", token: null });
});

test("a server under a path (JupyterHub) keeps it", () => {
  assert.deepEqual(splitAddress("https://hub.example.org/user/me/lab?token=abc"), {
    address: "https://hub.example.org/user/me",
    token: "abc",
  });
  assert.deepEqual(splitAddress("https://hub.example.org/user/me/"), { address: "https://hub.example.org/user/me", token: null });
});

test("what is not an address of a server is refused in words", () => {
  for (const bad of ["", "   ", "ftp://h/x", "file:///etc/passwd", "javascript:alert(1)", "http://", "http://user:pw@h:8888/", "http://user@h/"]) {
    const r = splitAddress(bad);
    assert.ok("error" in r, `${JSON.stringify(bad)} refused`);
    assert.match(r.error, /\w/);
  }
  assert.ok("error" in splitAddress(`http://h/${"a".repeat(ADDRESS_MAX)}`));
});

test("what is said of the way there: nothing on loopback or https, the tailnet's, plain http's", () => {
  for (const a of ["http://127.0.0.1:8888", "http://127.1.2.3", "http://localhost:8888", "http://[::1]:8888", "http://a.localhost", "https://example.org"]) {
    assert.equal(transportOf(a), "safe", a);
  }
  for (const a of ["http://100.64.0.1:8888", "http://100.101.102.103", "http://100.127.255.255", "http://box.tail1234.ts.net:8888"]) {
    assert.equal(transportOf(a), "tailnet", a);
  }
  for (const a of ["http://100.63.0.1", "http://100.128.0.1", "http://192.168.1.10:8888", "http://example.org", "http://ts.net.example.org"]) {
    assert.equal(transportOf(a), "plain", a);
  }
  assert.equal(transportWords("safe"), "");
  assert.match(transportWords("tailnet"), /tailnet/);
  assert.match(transportWords("plain"), /unencrypted/);
});

test("the cell at a place, the next one, where content begins", async () => {
  const { cellAt, nextCell, contentLine } = await import("../src/jupyter.ts");
  const cells = [
    { kind: "markdown", from: 10, to: 20 },
    { kind: "code", from: 22, to: 40 },
    { kind: "raw", from: 42, to: 60 },
  ];
  assert.equal(cellAt(cells, 10), 0);
  assert.equal(cellAt(cells, 20), 0);
  assert.equal(cellAt(cells, 21), -1);
  assert.equal(cellAt(cells, 30), 1);
  assert.equal(nextCell(cells, 15), 1);
  assert.equal(nextCell(cells, 30), 2);
  // the last: none (a new code cell is made below it)
  assert.equal(nextCell(cells, 50), -1);
  // in the header, or between cells: the first after
  assert.equal(nextCell(cells, 0), 0);
  assert.equal(nextCell(cells, 21), 1);
  assert.equal(nextCell(cells, 70), -1);
  assert.equal(contentLine("code", "```python"), 1);
  assert.equal(contentLine("code", "~~~~ {.python}"), 1);
  assert.equal(contentLine("raw", "<!-- #raw -->"), 1);
  assert.equal(contentLine("markdown", '<!-- #region tags=["a"] -->'), 1);
  assert.equal(contentLine("markdown", "# A heading"), 0);
  assert.equal(contentLine("markdown", "<!-- a comment -->"), 0);
});

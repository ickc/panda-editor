// A started server's Site view and TLS, tried over its WebSocket
// (scripts/try-release):
//
//     node scripts/try-release.mjs HOST:PORT ACCEPTED REFUSED
//
// The library served has a para site in `blog/` and a notebook `n.ipynb`.
// The site's note is rendered while the library is restricted (by
// libpandoc.wasm) and again once it is trusted (by libpandoc); then a
// Jupyter server is asked for at each of two https addresses, neither of
// which is one: ACCEPTED, whose certificate the system trusts, must answer
// over TLS, and REFUSED, whose certificate it does not, must be refused.

const [address, accepted, refused] = process.argv.slice(2);
const ws = new WebSocket(`ws://${address}/ws`, { headers: { Origin: `http://${address}` } });
const got = [];
let arrived = () => {};
ws.onmessage = (e) => {
  got.push(JSON.parse(e.data));
  arrived();
};
ws.onclose = () => fail("the server closed the connection");

function fail(why) {
  console.error(`try-release: ${why}`);
  process.exit(1);
}

// The first message for which `want` holds, taken from those received;
// libpandoc.wasm's compilation takes minutes.
async function wait(want, what) {
  const late = setTimeout(() => fail(`no ${what} in 15 minutes`), 15 * 60_000);
  for (;;) {
    const i = got.findIndex(want);
    if (i >= 0) {
      clearTimeout(late);
      return got.splice(i, 1)[0];
    }
    await new Promise((next) => (arrived = next));
  }
}

let id = 0;
async function ask(request) {
  ws.send(JSON.stringify({ ...request, id: ++id }));
  const answer = await wait((m) => m.id === id, `answer to ${request.t}`);
  console.log(`${request.t}: ${answer.t}`);
  return answer;
}

async function ok(request) {
  const answer = await ask(request);
  if (answer.t !== "ok") fail(JSON.stringify(answer));
  return answer;
}

async function render(how) {
  await ok({ t: "site", path: "blog/posts/note.md" });
  const page = await wait(
    (m) => m.t === "site-page" && (m.html !== undefined || m.failed !== undefined),
    "page",
  );
  if (page.failed !== undefined || !page.html.includes("The words of the note")) {
    fail(`${how}: ${JSON.stringify(page).slice(0, 2000)}`);
  }
  console.log(`rendered ${how}: ${page.html.length} characters of HTML`);
}

async function tls(server) {
  const answer = await ask({ t: "kernel-connect", path: "n.ipynb", address: server, token: "none" });
  console.log(`${server}: ${answer.message}`);
  return answer.message ?? "";
}

await new Promise((open) => (ws.onopen = open));
await ok({ t: "hello", protocol: 0, client: "try-release" });
await ok({ t: "open", path: "blog/posts/note.md" });
await render("restricted");
await ok({ t: "site", path: "blog/posts/note.md", on: false });
got.length = 0;
await ok({ t: "trust", trusted: true });
await render("trusted");
await ok({ t: "open", path: "n.ipynb" });
// an answer to an HTTP request, or a refusal of what it answered
const answered = await tls(accepted);
if (answered.includes("secure connection") || !/HTTP|not found|redirect|JSON/.test(answered)) {
  fail(`${accepted} was not accepted`);
}
if (!/secure connection .*certificate/s.test(await tls(refused))) fail(`${refused} was not refused`);
ws.onclose = null;
ws.close();

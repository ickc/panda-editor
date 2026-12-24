// For scripts/ios-smoke and scripts/android-smoke: a note made and then typed into over a running
// server's WebSocket, as the page does it (DESIGN, "The interface between
// `ui/` and the core").
//
//   node scripts/smoke-note.mjs ADDRESS NOTE EXPECTED
//
// ADDRESS is the server's, with its secret; NOTE, a name that is not there
// yet; EXPECTED gets the bytes the note's file must then hold.
import { writeFileSync } from "node:fs";

const [address, path, expected] = process.argv.slice(2);
const url = new URL("ws", address);
url.protocol = "ws:";

const first = "# Written in CI\n\nNaïve café, 漢字, 🐼 and $x^2$.\n";
const typed = "\nTyped afterwards.\n";

const fail = (why) => {
  console.error(why);
  process.exit(1);
};
setTimeout(() => fail("no answer within 60 s"), 60_000).unref();

const ws = new WebSocket(url, { headers: { Origin: new URL(address).origin } });
const waiting = [];
const seen = [];
ws.onmessage = (m) => {
  seen.push(JSON.parse(m.data));
  for (const w of waiting.splice(0)) w();
};
ws.onerror = (e) => fail(`the WebSocket failed: ${e.message ?? e.type}`);
ws.onclose = () => fail("the server closed the connection");

async function next(wanted) {
  for (;;) {
    const found = seen.find(wanted);
    if (found) return found;
    await new Promise((resolve) => waiting.push(resolve));
  }
}

let id = 0;
async function request(message) {
  id += 1;
  const mine = id;
  ws.send(JSON.stringify({ ...message, id: mine }));
  const answer = await next((m) => m.id === mine);
  if (answer.t !== "ok") fail(`${message.t}: ${JSON.stringify(answer)}`);
  return answer;
}

await new Promise((resolve) => (ws.onopen = resolve));
await request({ t: "hello", protocol: 0, client: "ci" });
await request({ t: "create", path, text: first });
const { version, text } = await request({ t: "open", path });
if (text !== first) fail(`opened with other text: ${JSON.stringify(text)}`);
// CodeMirror's ChangeSet: keep the whole text, then insert these lines
const changes = [text.length, [0, ...typed.split("\n")]];
const pushed = await request({ t: "push", path, version, updates: [{ client: "ci", changes }] });
if (!pushed.accepted) fail("the typing was not accepted");
await next((m) => m.t === "saved" && m.path === path && m.version > version);
writeFileSync(expected, first + typed);
process.exit(0);

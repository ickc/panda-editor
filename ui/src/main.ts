// The page: the file list, the editor and the preview, wired to the
// connection. The open file is the address's `#path`.

import "./style.css";

import { Connection } from "./connection";
import { Session } from "./editor";
import { markCurrent, pathOfHash, showFiles } from "./files";
import { Preview } from "./preview";
import { ProtocolError } from "./protocol";

function element<T extends HTMLElement>(id: string): T {
  const e = document.getElementById(id);
  if (e === null) throw new Error(`#${id} is missing`);
  return e as T;
}

const nav = element<HTMLElement>("files");
const editorBox = element<HTMLElement>("editor");
const vaultName = element<HTMLElement>("vault");
const fileName = element<HTMLElement>("file");
const statusLine = element<HTMLElement>("status");
const preview = new Preview(element<HTMLIFrameElement>("preview"));

const scheme = location.protocol === "https:" ? "wss:" : "ws:";
const conn = new Connection(`${scheme}//${location.host}/ws`);

let session: Session | null = null;
let instance = "";
/** A sentence that stays until the next change of status. */
let notice = "";

function showStatus(): void {
  let s: string;
  if (conn.status === "connecting") s = "connecting…";
  else if (conn.status === "offline") s = "offline: typing is kept and sent when the server is back";
  else if (session === null) s = "";
  else s = session.isSaved() ? "saved" : "editing";
  statusLine.textContent = notice ? `${s} · ${notice}` : s;
}

function tell(text: string): void {
  notice = text;
  showStatus();
}

async function refreshList(): Promise<void> {
  const { files } = await conn.request({ t: "list" });
  showFiles(nav, files, session?.path ?? "");
}

/** Opens the file the address names, if it is not open. */
async function openFromHash(): Promise<void> {
  const path = pathOfHash(location.hash);
  if (path === "" || path === session?.path || conn.status !== "open") return;
  session?.close();
  session = null;
  editorBox.replaceChildren();
  try {
    const opened = await conn.request({ t: "open", path });
    if (pathOfHash(location.hash) !== path) {
      // another file was asked for meanwhile
      conn.request({ t: "close", path }).catch(() => {});
      return;
    }
    session = new Session(editorBox, conn, path, opened, instance, showStatus, tell);
    fileName.textContent = path;
    document.title = `${path} · Panda`;
    markCurrent(nav, path);
    notice = "";
  } catch (e) {
    tell(e instanceof ProtocolError ? `${path}: ${e.message}` : String(e));
  }
  showStatus();
}

conn.onStatus(showStatus);

conn.onReady((hello) => {
  vaultName.textContent = hello.vault;
  instance = hello.instance;
  refreshList().catch(() => {});
  if (session !== null) session.resume(hello).catch(() => {});
  else void openFromHash();
});

conn.onEvent((e) => {
  if (e.t === "error") {
    tell(e.message);
    return;
  }
  if (session === null || e.path !== session.path) return;
  switch (e.t) {
    case "updates":
      session.receive(e.version, e.updates);
      break;
    case "rendered":
      preview.show(e.path, e.html);
      break;
    case "saved":
      if (e.endings) tell(`line endings made ${e.endings.toUpperCase()} throughout`);
      session.savedVersion(e.version);
      break;
  }
  showStatus();
});

window.addEventListener("hashchange", () => void openFromHash());

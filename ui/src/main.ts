// The page: the files (a tree, a filter, a quick-open), the editor and the
// preview, wired to the connection. The open file is the address's
// `#path` (with `#fragment` after it for a place in it), so that reload,
// back and forward work and an address can be opened on another device.

import "./style.css";

import { Connection } from "./connection";
import { Session } from "./editor";
import { Filter, QuickOpen } from "./finder";
import { Layout } from "./layout";
import { recall, remember } from "./memory";
import { hrefOf, type LinkTarget, placeOfHash, resolveLink, resolveWikilink } from "./paths";
import { type LinkClick, Preview } from "./preview";
import { ProtocolError } from "./protocol";
import { StatusLine } from "./status";
import { FileTree } from "./tree";

function element<T extends HTMLElement>(id: string): T {
  const e = document.getElementById(id);
  if (e === null) throw new Error(`#${id} is missing`);
  return e as T;
}

const editorBox = element("editor");
const vaultName = element("vault");
const fileName = element("file");
const status = new StatusLine(element("status"), element("notice"), element("alert"));
const layout = new Layout(document.body, element("panes"), element<HTMLButtonElement>("files-toggle"), () =>
  session?.keepCursorInView(),
);
const tree = new FileTree(element("tree"), (p) => go(p));
const filter = new Filter(
  element<HTMLInputElement>("filter"),
  element("matches"),
  element("filter-summary"),
  element("tree"),
  (p) => go(p),
);
const quickOpen = new QuickOpen(
  element<HTMLDialogElement>("quick-open"),
  element<HTMLInputElement>("quick-input"),
  element("quick-list"),
  element("quick-summary"),
  (p) => go(p),
);
const preview = new Preview(element<HTMLIFrameElement>("preview"), follow);

const scheme = location.protocol === "https:" ? "wss:" : "ws:";
const conn = new Connection(`${scheme}//${location.host}/ws`);

let session: Session | null = null;
let instance = "";
let vault = "";
/** The vault's Markdown files, as last listed. */
let files: string[] = [];
let fileSet = new Set<string>();
/** Whether the connection has been open once (else it is connecting, not
 * reconnecting). */
let connected = false;

function showStatus(): void {
  if (conn.status !== "open") {
    if (!connected) status.set("connecting");
    else status.set(navigator.onLine === false ? "offline" : "reconnecting");
  } else if (status.failed) status.set("failed");
  else if (session === null) status.set("idle");
  else status.set(session.isSaved() ? "saved" : "saving");
}

/** Opens `path` (at `fragment`) through the address, so that it is in
 * the history. */
function go(path: string, fragment = ""): void {
  const href = hrefOf(path, fragment);
  if (location.hash === href) void openFromHash();
  else location.hash = href;
}

async function refreshList(): Promise<void> {
  const list = await conn.request({ t: "list" });
  files = list.files.map((f) => f.path);
  fileSet = new Set(files);
  tree.setFiles(files);
  filter.setFiles(files);
  quickOpen.setFiles(files);
}

/** Opens the file the address names, if it is not open; with no file
 * named, the one this browser had open last. */
async function openFromHash(): Promise<void> {
  if (conn.status !== "open") return;
  const { path, fragment } = placeOfHash(location.hash);
  if (path === "") {
    const last = recall(`last:${vault}`);
    if (last) location.replace(hrefOf(last));
    else if (layout.narrow) layout.show("files");
    return;
  }
  if (layout.narrow && layout.pane === "files") layout.show("editor");
  if (path === session?.path) {
    if (fragment && !preview.scrollTo(fragment)) preview.scrollLater(fragment);
    return;
  }
  session?.close();
  session = null;
  editorBox.replaceChildren();
  preview.clear();
  status.tell("");
  try {
    const opened = await conn.request({ t: "open", path });
    if (placeOfHash(location.hash).path !== path) {
      // another file was asked for meanwhile
      conn.request({ t: "close", path }).catch(() => {});
      return;
    }
    session = new Session(editorBox, conn, path, opened, instance, showStatus, (t) => status.tell(t));
    fileName.textContent = path;
    document.title = `${path} · Panda`;
    tree.setCurrent(path);
    remember(`last:${vault}`, path);
    if (fragment) preview.scrollLater(fragment);
  } catch (e) {
    const why = e instanceof ProtocolError ? e.message : String(e);
    status.tell(`${path} could not be opened: ${why}`);
    if (recall(`last:${vault}`) === path) remember(`last:${vault}`, "");
  }
  showStatus();
}

/** A click on a link of the preview (the frame is never navigated). */
function follow(link: LinkClick): void {
  const from = session?.path ?? "";
  const target: LinkTarget = link.wikilink ? resolveWikilink(link.href, files) : resolveLink(link.href, from, fileSet);
  switch (target.kind) {
    case "fragment":
      if (!preview.scrollTo(target.fragment)) status.tell(`There is no #${target.fragment} in ${from}.`);
      break;
    case "file":
      go(target.path, target.fragment);
      break;
    case "asset":
      openTab(new URL("/vault/" + hrefOf(target.path).slice(1), location.origin).href);
      break;
    case "external":
      openTab(target.url);
      break;
    case "none":
      status.tell(`Not followed: ${target.why}.`);
      break;
  }
}

/** A new tab, from this page, that cannot reach back to it and is not
 * told where it came from. */
function openTab(url: string): void {
  window.open(url, "_blank", "noopener,noreferrer");
}

conn.onStatus(showStatus);
window.addEventListener("online", showStatus);
window.addEventListener("offline", showStatus);

conn.onReady((hello) => {
  connected = true;
  vault = hello.vault;
  vaultName.textContent = hello.vault;
  instance = hello.instance;
  refreshList().catch(() => {});
  if (session !== null) session.resume(hello).catch(() => {});
  else void openFromHash();
});

conn.onEvent((e) => {
  if (e.t === "error") {
    // a save that failed (it is tried again): impossible to miss
    status.fail(`${e.message}. Panda tries again every few seconds: keep this page open until it says Saved.`);
    showStatus();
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
      status.fail("");
      if (e.endings) {
        status.tell(
          `${e.path} had mixed line endings: it was saved with ${e.endings.toUpperCase()} throughout.`,
        );
      }
      session.savedVersion(e.version);
      break;
  }
  showStatus();
});

window.addEventListener("hashchange", () => void openFromHash());

// Ctrl-P (Cmd-P on a Mac): the quick-open, wherever the focus is in this
// page (in the preview's frame the browser's own keys apply: it runs no
// script).
window.addEventListener(
  "keydown",
  (e) => {
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "p") {
      e.preventDefault();
      quickOpen.show();
    }
  },
  true,
);
element("find").addEventListener("click", () => quickOpen.show());

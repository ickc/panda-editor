// The connection to the core: requests with ids and their answers, events,
// and reconnection. After every (re)connection it says hello, then tells
// whoever registered with `onReady`, so that they can follow their
// documents again and catch up (the editor pulls; see editor.ts).
//
// A socket can die without a `close` event for a long while (a phone that
// slept, a VPN that dropped): it looks open and delivers nothing. So the
// page checks that the server still answers when it is shown again, when
// the browser says it is online, and when a request has waited long with
// nothing heard; a socket that does not answer the check in a few seconds
// is given up and a new one made. The check is a `close` of no note, which
// the core answers at once and which changes nothing (no message of its
// own was needed).
//
// A socket can also never open: one made as an iPhone's application left
// the screen stayed "connecting" for good, with no `close` and no error,
// and the page with it ("Reconnecting…" until Panda was started again,
// on an iPhone). So a socket that has not opened in the time
// a hello is given is given up like one that does not answer; and when the
// page is shown again, a socket still opening is given up and another made
// at once, as is one waited for (the wait between tries is not sat out).
//
// The server that answers may not be the one this page came from: one
// `panda open` stopped and another started on another folder at the same
// port. `hello` names the library by its id.
// When the id is not the first one's, the connection is not used: nothing
// this page holds is sent to that folder, whoever registered with
// `onOtherLibrary` is told, and the page goes on trying, as when offline,
// in case the first folder is served here again.

import {
  type Answers,
  ConnectionLost,
  type HelloAnswer,
  ProtocolError,
  type Request,
  type ServerEvent,
} from "./protocol";

export type Status = "connecting" | "open" | "offline";

/** How long a request waits with nothing heard before the server is
 * checked, and how long the check waits before the socket is given up. */
const QUIET_MS = 10_000;
const CHECK_MS = 4_000;
/** How long before a server that serves another library is asked again. */
const OTHER_LIBRARY_MS = 5_000;

interface Waiting {
  resolve: (answer: never) => void;
  reject: (error: Error) => void;
}

function randomId(): string {
  // (crypto.randomUUID needs a secure context; this does not)
  const bytes = crypto.getRandomValues(new Uint8Array(8));
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

export class Connection {
  /** This page's identifier in `hello` and in its updates. */
  readonly client = randomId();
  status: Status = "connecting";

  private ws: WebSocket | null = null;
  private nextId = 1;
  private waiting = new Map<number, Waiting>();
  private ready: ((hello: HelloAnswer) => void)[] = [];
  private events: ((e: ServerEvent) => void)[] = [];
  private statuses: ((s: Status) => void)[] = [];
  private delay = 250;
  /** When something last came from the server. */
  private lastHeard = 0;
  /** A check is waiting for its answer. */
  private checking = false;
  /** The wait before the next try, while one is waited for. */
  private retry: ReturnType<typeof setTimeout> | null = null;
  /** The library this page came from: the id in its first `hello`. */
  private libraryId: string | null = null;
  private otherLibrary: ((hello: HelloAnswer) => void) | null = null;

  constructor(private readonly url: string) {
    this.connect();
    const check = () => this.check();
    document.addEventListener("visibilitychange", () => {
      if (document.visibilityState === "visible") check();
    });
    window.addEventListener("pageshow", (e) => {
      if (e.persisted) check();
    });
    window.addEventListener("online", check);
  }

  /** Makes sure the socket still carries answers: a cheap request, and a
   * socket that does not answer it in a few seconds is given up (a new one
   * is made at once). */
  check(): void {
    const ws = this.ws;
    if (ws === null) {
      // (between two tries: the next one now)
      if (this.retry !== null) {
        clearTimeout(this.retry);
        this.retry = null;
        this.connect();
      }
      return;
    }
    // (still opening: it may never open; another, at once)
    if (ws.readyState === WebSocket.CONNECTING) {
      this.lost(ws, 0);
      return;
    }
    if (ws.readyState !== WebSocket.OPEN || this.status !== "open" || this.checking) return;
    this.checking = true;
    const sent = Date.now();
    const id = this.nextId++;
    this.waiting.set(id, { resolve: () => {}, reject: () => {} });
    ws.send(JSON.stringify({ t: "close", path: "", id }));
    setTimeout(() => {
      this.checking = false;
      if (this.ws === ws && this.lastHeard < sent) this.lost(ws, 0);
    }, CHECK_MS);
  }

  onReady(f: (hello: HelloAnswer) => void): void {
    this.ready.push(f);
  }
  onEvent(f: (e: ServerEvent) => void): void {
    this.events.push(f);
  }
  /** `f` is called, instead of the `onReady` functions, each time the
   * server that answers serves another library than this page's. */
  onOtherLibrary(f: (hello: HelloAnswer) => void): void {
    this.otherLibrary = f;
  }
  /** Returns a function that stops the calls. */
  onStatus(f: (s: Status) => void): () => void {
    this.statuses.push(f);
    return () => {
      this.statuses = this.statuses.filter((g) => g !== f);
    };
  }

  /** Sends a request; its answer, or an error (`ProtocolError` from the
   * core, `ConnectionLost` when there is no connection to send it on or it
   * drops before the answer). */
  request<R extends Request>(r: R): Promise<Answers[R["t"]]> {
    const ws = this.ws;
    if (ws === null || ws.readyState !== WebSocket.OPEN) {
      return Promise.reject(new ConnectionLost());
    }
    if (this.status !== "open" && r.t !== "hello") {
      return Promise.reject(new ConnectionLost());
    }
    const id = this.nextId++;
    const sent = Date.now();
    // nothing heard for long while it waits: is the server still there?
    setTimeout(() => {
      if (this.ws === ws && this.waiting.has(id) && this.lastHeard < sent) this.check();
    }, QUIET_MS);
    return new Promise((resolve, reject) => {
      this.waiting.set(id, { resolve: resolve as (a: never) => void, reject });
      ws.send(JSON.stringify({ ...r, id }));
    });
  }

  private setStatus(s: Status): void {
    this.status = s;
    for (const f of this.statuses) f(s);
  }

  private connect(): void {
    this.setStatus("connecting");
    const ws = new WebSocket(this.url);
    this.ws = ws;
    // (a socket that neither opens nor closes would be waited for for ever)
    const unopened = setTimeout(() => {
      if (ws.readyState === WebSocket.CONNECTING) this.lost(ws, this.delay);
    }, QUIET_MS);
    ws.onopen = async () => {
      clearTimeout(unopened);
      // A hello never answered (a network gone deaf as the socket opened)
      // would wait for ever: the check below needs an open connection.
      const unanswered = setTimeout(() => this.lost(ws, this.delay), QUIET_MS);
      try {
        const hello = await this.request({ t: "hello", protocol: 0, client: this.client });
        clearTimeout(unanswered);
        const libraryId = hello["library-id"] ?? "";
        if (this.libraryId !== null && libraryId !== this.libraryId) {
          this.lost(ws, OTHER_LIBRARY_MS);
          this.otherLibrary?.(hello);
          return;
        }
        this.libraryId = libraryId;
        this.delay = 250;
        this.setStatus("open");
        for (const f of this.ready) f(hello);
      } catch {
        clearTimeout(unanswered);
        ws.close();
      }
    };
    ws.onmessage = (m: MessageEvent<string>) => {
      if (this.ws !== ws) return;
      this.lastHeard = Date.now();
      this.receive(m.data);
    };
    ws.onclose = () => this.lost(ws, this.delay);
  }

  /** `ws` closed, or was given up: what waited on it fails, and a new
   * socket is tried after `wait` ms (then less and less often, at most
   * every 5 s). */
  private lost(ws: WebSocket, wait: number): void {
    if (this.ws !== ws) return;
    this.ws = null;
    this.checking = false;
    ws.onmessage = null;
    ws.onclose = null;
    ws.onopen = null;
    if (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING) ws.close();
    for (const w of this.waiting.values()) w.reject(new ConnectionLost());
    this.waiting.clear();
    this.setStatus("offline");
    if (this.retry !== null) clearTimeout(this.retry);
    this.retry = setTimeout(() => {
      this.retry = null;
      this.connect();
    }, wait);
    this.delay = Math.min(Math.max(this.delay, 250) * 2, 5000);
  }

  private receive(data: string): void {
    let m: { t: string; id?: number; code?: string; message?: string };
    try {
      m = JSON.parse(data);
    } catch {
      return;
    }
    if (m.id !== undefined) {
      const w = this.waiting.get(m.id);
      this.waiting.delete(m.id);
      if (w === undefined) return;
      if (m.t === "error") w.reject(new ProtocolError(m.code ?? "", m.message ?? ""));
      else w.resolve(m as never);
      return;
    }
    for (const f of this.events) f(m as ServerEvent);
  }
}

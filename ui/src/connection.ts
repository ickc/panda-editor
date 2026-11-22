// The connection to the core: requests with ids and their answers, events,
// and reconnection. After every (re)connection it says hello, then tells
// whoever registered with `onReady`, so that they can follow their
// documents again and catch up (the editor pulls; see editor.ts).

import {
  type Answers,
  ConnectionLost,
  type HelloAnswer,
  ProtocolError,
  type Request,
  type ServerEvent,
} from "./protocol";

export type Status = "connecting" | "open" | "offline";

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

  constructor(private readonly url: string) {
    this.connect();
  }

  onReady(f: (hello: HelloAnswer) => void): void {
    this.ready.push(f);
  }
  onEvent(f: (e: ServerEvent) => void): void {
    this.events.push(f);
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
    ws.onopen = async () => {
      try {
        const hello = await this.request({ t: "hello", protocol: 0, client: this.client });
        this.delay = 250;
        this.setStatus("open");
        for (const f of this.ready) f(hello);
      } catch {
        ws.close();
      }
    };
    ws.onmessage = (m: MessageEvent<string>) => this.receive(m.data);
    ws.onclose = () => {
      if (this.ws !== ws) return;
      this.ws = null;
      for (const w of this.waiting.values()) w.reject(new ConnectionLost());
      this.waiting.clear();
      this.setStatus("offline");
      // try again, less and less often (at most every 5 s)
      setTimeout(() => this.connect(), this.delay);
      this.delay = Math.min(this.delay * 2, 5000);
    };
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

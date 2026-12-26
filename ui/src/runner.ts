// Runs pandoc filters built as WebAssembly (DESIGN, "Filters in a sealed
// frame"), each a program that takes a document's JSON and gives it
// changed.
//
// They run in a Worker of one hidden frame, `sandbox="allow-scripts"` (no
// origin: it can reach neither this page nor the server), whose policy
// lets nothing in or out. A filter has no script there: only the few
// functions of frame/runner-worker.js. This page hands the frame the
// filters' bytes and the document's, and takes back bytes or why there
// are none; what the bytes say is for the caller to doubt.
//
// One run at a time, in the order asked for. A run that takes longer than
// RUN_TIME is ended, with its Worker; the next has a new one.

import frameName from "virtual:runner-frame";

import { serverAddress } from "./address";
import { PAGE, withMemoryBound } from "./wasmmemory";

/** The longest a run may take, all its filters together, in milliseconds. */
export const RUN_TIME = 10_000;
/** The longest the frame may take to load, or a filter to compile. */
const LOAD_TIME = 60_000;
/** The longest the frame may take to start its Worker again. */
const RESTART_TIME = 2_000;
/** The most memory a filter may have, in bytes. */
export const MEMORY = 512 << 20;
/** The most a filter may write, and say, in bytes. */
const LIMITS = { output: 256 << 20, said: 64 << 10 };

/** One filter of a run. */
export interface Step {
  /** Its bytes' digest: the same key, the same bytes. */
  key: string;
  bytes: () => Promise<Uint8Array>;
  /** After its own name: the output's format, as pandoc gives it. */
  args: string[];
  env: Record<string, string>;
}

/** Why there is no result:
 * - `not fetched`: the filter's bytes, or the frame, did not come
 * - `not a filter`: not WebAssembly, or a program that asks for more than
 *   a filter is given (DESIGN)
 * - `failed`: it ended with an error (`code`)
 * - `broke`: a fault in it (its memory at its bound, too)
 * - `too much`: it wrote more than is taken
 * - `too long`: it was ended */
export type Why = "not fetched" | "not a filter" | "failed" | "broke" | "too much" | "too long";

/** What the filters said (their error output), in their order, as text of
 * theirs; `at`: which of them did not do it. */
export type Result = { ok: true; out: Uint8Array; said: string[] } | { ok: false; why: Why; at: number; code: number; said: string[] };

type Answer = Record<string, unknown>;

export class Runner {
  private frame: HTMLIFrameElement | null = null;
  /** The filters the frame's Worker has. */
  private readonly loaded = new Set<string>();
  /** The filters' bytes, their memory bound: a new Worker needs them. */
  private readonly kept = new Map<string, Uint8Array<ArrayBuffer>>();
  private last: Promise<unknown> = Promise.resolve();
  private nextId = 1;
  private waiting: { id: number; done: (a: Answer | null) => void } | null = null;
  private started: ((ok: boolean) => void) | null = null;

  constructor(private readonly runTime = RUN_TIME) {
    addEventListener("message", (e) => this.heard(e));
  }

  /** Runs `steps` on `input`, each on what the one before gave. */
  run(steps: readonly Step[], input: Uint8Array): Promise<Result> {
    const r = this.last.then(() => this.now(steps, input));
    this.last = r.catch(() => {});
    return r;
  }

  private async now(steps: readonly Step[], input: Uint8Array): Promise<Result> {
    const not = (why: Why, at: number, code = 0, said: string[] = []): Result => ({ ok: false, why, at, code, said });
    if (steps.length === 0) return { ok: true, out: input, said: [] };
    if (!(await this.open())) return not("not fetched", 0);
    for (const [at, s] of steps.entries()) {
      if (this.loaded.has(s.key)) continue;
      let bytes = this.kept.get(s.key);
      if (bytes === undefined) {
        let whole: Uint8Array;
        try {
          whole = await s.bytes();
        } catch {
          return not("not fetched", at);
        }
        const bound = withMemoryBound(whole, MEMORY / PAGE);
        if (bound === null) return not("not a filter", at);
        this.kept.set(s.key, (bytes = bound));
      }
      const a = await this.ask({ load: s.key, bytes }, LOAD_TIME);
      if (a === null) {
        await this.restart();
        return not("too long", at);
      }
      if (a["why"] !== null) return not("not a filter", at);
      this.loaded.add(s.key);
    }
    const a = await this.ask({ steps: steps.map((s) => ({ key: s.key, args: ["filter", ...s.args], env: s.env })), input, limits: LIMITS }, this.runTime);
    if (a === null) {
      await this.restart();
      return not("too long", 0);
    }
    const said = Array.isArray(a["said"]) ? a["said"].map(String) : [];
    if (a["why"] === null && a["out"] instanceof Uint8Array) return { ok: true, out: a["out"], said };
    const why = a["why"];
    const at = typeof a["at"] === "number" ? a["at"] : 0;
    return not(why === "failed" || why === "too much" ? why : "broke", at, Number(a["code"] ?? 0), said);
  }

  /** The frame there, with a Worker. */
  private async open(): Promise<boolean> {
    if (this.frame?.isConnected === true) return true;
    this.discard();
    const f = document.createElement("iframe");
    f.setAttribute("sandbox", "allow-scripts");
    f.setAttribute("aria-hidden", "true");
    f.tabIndex = -1;
    f.title = "Filters run here";
    f.className = "pd-runner-frame";
    f.hidden = true;
    f.src = serverAddress(frameName).href;
    this.frame = f;
    const ready = this.starting(LOAD_TIME);
    document.body.append(f);
    if (await ready) return true;
    this.discard();
    return false;
  }

  /** Ends the Worker, and what it was at; the next run has a new one. */
  private async restart(): Promise<void> {
    this.loaded.clear();
    const ready = this.starting(RESTART_TIME);
    this.frame?.contentWindow?.postMessage({ restart: true }, "*");
    if (!(await ready)) this.discard();
  }

  private discard(): void {
    this.frame?.remove();
    this.frame = null;
    this.loaded.clear();
  }

  /** Whether the frame says that its Worker is started, within `time`. */
  private starting(time: number): Promise<boolean> {
    return new Promise((resolve) => {
      const timer = setTimeout(() => done(false), time);
      const done = (ok: boolean): void => {
        clearTimeout(timer);
        this.started = null;
        resolve(ok);
      };
      this.started = done;
    });
  }

  /** The Worker's answer to `message`; null: none within `time`. */
  private ask(message: Record<string, unknown>, time: number): Promise<Answer | null> {
    const id = this.nextId++;
    return new Promise((resolve) => {
      const done = (a: Answer | null): void => {
        clearTimeout(timer);
        this.waiting = null;
        resolve(a);
      };
      const timer = setTimeout(() => done(null), time);
      this.waiting = { id, done };
      this.frame?.contentWindow?.postMessage({ ...message, id }, "*");
    });
  }

  private heard(e: MessageEvent): void {
    if (this.frame === null || e.source !== this.frame.contentWindow) return;
    const m: unknown = e.data;
    if (typeof m !== "object" || m === null) return;
    const a = m as Answer;
    if (a["ready"] === true) this.started?.(true);
    else if (a["dead"] === true) this.waiting?.done(null);
    else if (this.waiting !== null && a["id"] === this.waiting.id) this.waiting.done(a);
  }
}

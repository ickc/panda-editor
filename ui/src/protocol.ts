// Protocol 0 (DESIGN.md, "The interface between ui/ and the core"), as
// TypeScript. panda-core's `protocol.rs` is the other half; keep the two
// alike.

/** CodeMirror's `ChangeSet.toJSON()`. */
export type ChangesJSON = unknown;

export interface UpdateJSON {
  client: string;
  changes: ChangesJSON;
}

export interface FileEntry {
  path: string;
  size: number;
  modified: number;
}

export type Request =
  | { t: "hello"; protocol: 0; client: string }
  | { t: "list" }
  | { t: "open"; path: string }
  | { t: "push"; path: string; version: number; updates: UpdateJSON[] }
  | { t: "pull"; path: string; version: number }
  | { t: "close"; path: string }
  | { t: "versions"; path: string }
  | { t: "fetch"; path: string; n: number }
  | { t: "restore"; path: string; n: number }
  | { t: "merge"; path: string; base: string; text: string };

export interface HelloAnswer {
  protocol: 0;
  vault: string;
  /** The history database's identifier: versions mean something only
   * within one. */
  instance: string;
  /** What the person should know about the vault's settings or history. */
  notes?: string[];
}
export interface ListAnswer {
  files: FileEntry[];
}
export interface OpenAnswer {
  path: string;
  version: number;
  text: string;
}
export interface PushAnswer {
  accepted: boolean;
}
export interface PullAnswer {
  version: number;
  updates: UpdateJSON[];
}

/** A version of a file in the history. */
export interface VersionInfo {
  n: number;
  /** Milliseconds since 1970. */
  time: number;
  origin: "opened" | "saved" | "disk" | "merged" | "restored";
  size: number;
}
export interface VersionsAnswer {
  versions: VersionInfo[];
}
export interface FetchAnswer {
  n: number;
  text: string;
}
export interface MergeAnswer {
  clean: boolean;
  /** The second file that keeps the text whole, when it did not merge. */
  copy: string | null;
}

/** The answer to each request. */
export interface Answers {
  hello: HelloAnswer;
  list: ListAnswer;
  open: OpenAnswer;
  push: PushAnswer;
  pull: PullAnswer;
  close: Record<string, never>;
  versions: VersionsAnswer;
  fetch: FetchAnswer;
  restore: Record<string, never>;
  merge: MergeAnswer;
}

export type LineEnding = "lf" | "crlf" | "cr";

export type ServerEvent =
  | { t: "updates"; path: string; version: number; updates: UpdateJSON[] }
  | { t: "rendered"; path: string; version: number; html: string }
  | { t: "saved"; path: string; version: number; endings?: LineEnding }
  /** Files made, changed, removed or renamed by another program (`gone`:
   * with everything under them). */
  | { t: "files"; present: FileEntry[]; gone: string[] }
  /** An open document's file was removed by another program. */
  | { t: "removed"; path: string }
  /** A change on disk could not be merged; the file's text is in `copy`. */
  | { t: "conflict"; path: string; copy: string }
  | { t: "notice"; message: string }
  /** An error that answers no request (a save that failed). */
  | { t: "error"; code: string; message: string };

/** An `error` answer. */
export class ProtocolError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message);
  }
}

/** The connection went before the answer came. */
export class ConnectionLost extends Error {
  constructor() {
    super("the connection to the server was lost");
  }
}

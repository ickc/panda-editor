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
  | { t: "close"; path: string };

export interface HelloAnswer {
  protocol: 0;
  vault: string;
  /** This run of the server: versions mean something only within one. */
  instance: string;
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

/** The answer to each request. */
export interface Answers {
  hello: HelloAnswer;
  list: ListAnswer;
  open: OpenAnswer;
  push: PushAnswer;
  pull: PullAnswer;
  close: Record<string, never>;
}

export type LineEnding = "lf" | "crlf" | "cr";

export type ServerEvent =
  | { t: "updates"; path: string; version: number; updates: UpdateJSON[] }
  | { t: "rendered"; path: string; version: number; html: string }
  | { t: "saved"; path: string; version: number; endings?: LineEnding }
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

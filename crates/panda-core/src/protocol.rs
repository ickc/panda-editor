//! Protocol 0's messages (DESIGN.md, "The interface between `ui/` and the
//! core"), as types every carrier shares. The interface's TypeScript
//! (`ui/src/protocol.ts`) mirrors them by hand.
//!
//! Unknown fields are ignored, so that a field added later (the protocol is
//! additive) does not break an older reader.

use serde::{Deserialize, Serialize};

use crate::changes::ChangeSet;

/// The protocol's version, sent in `hello`.
pub const PROTOCOL: u32 = 0;

/// One client's step: CodeMirror's `Update` without its effects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    /// The client's identifier, so that a client recognises its own updates
    /// when they come back (`@codemirror/collab`'s `clientID`).
    pub client: String,
    pub changes: ChangeSet,
}

/// What a client asks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Request {
    Hello {
        id: u64,
        protocol: u32,
        client: String,
    },
    List {
        id: u64,
    },
    Open {
        id: u64,
        path: String,
    },
    Push {
        id: u64,
        path: String,
        version: u64,
        updates: Vec<Update>,
    },
    Pull {
        id: u64,
        path: String,
        version: u64,
    },
    Close {
        id: u64,
        path: String,
    },
    /// A file's versions in the history, newest first.
    Versions {
        id: u64,
        path: String,
    },
    /// One version's text.
    Fetch {
        id: u64,
        path: String,
        n: i64,
    },
    /// Makes an open document that version's text, as an update from the
    /// client `restore`.
    Restore {
        id: u64,
        path: String,
        n: i64,
    },
    /// A page whose typing cannot be pushed (its versions are not the
    /// core's any more) sends its text instead: `text` was made from
    /// `base`; the core merges it with the document as rule 6 merges a
    /// change from the disk.
    Merge {
        id: u64,
        path: String,
        base: String,
        text: String,
    },
}

impl Request {
    pub fn id(&self) -> u64 {
        match self {
            Request::Hello { id, .. }
            | Request::List { id }
            | Request::Open { id, .. }
            | Request::Push { id, .. }
            | Request::Pull { id, .. }
            | Request::Close { id, .. }
            | Request::Versions { id, .. }
            | Request::Fetch { id, .. }
            | Request::Restore { id, .. }
            | Request::Merge { id, .. } => *id,
        }
    }
}

/// What the core sends: answers (`ok`, `error`) and events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Message {
    Ok {
        id: u64,
        #[serde(flatten)]
        answer: Answer,
    },
    /// The answer to a request that failed; without `id` when the request
    /// could not be read far enough to know it, or when no request caused
    /// it (a save that failed).
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        code: ErrorCode,
        message: String,
    },
    /// The document went from `version` to `version + updates.len()`.
    Updates {
        path: String,
        version: u64,
        updates: Vec<Update>,
    },
    /// The preview of a version, as pandoc's HTML.
    Rendered {
        path: String,
        version: u64,
        html: String,
    },
    /// That version is on disk. `endings` is there when this save wrote a
    /// file of mixed line endings with one ending (integrity rule 4: "the
    /// client is told").
    Saved {
        path: String,
        version: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        endings: Option<LineEnding>,
    },
    /// Files of the vault made, changed, removed or renamed by something
    /// else: `present` are there now (made or changed), `gone` are no
    /// longer, with everything under them if they were folders.
    Files {
        present: Vec<FileEntry>,
        gone: Vec<String>,
    },
    /// An open document's file was removed by something else. The
    /// document stays open, and the next edit writes the file again.
    Removed { path: String },
    /// An open document's file changed on disk while it had edits not yet
    /// saved, and some lines changed on both sides: the document kept its
    /// own, and the file's text as it was on disk is kept whole in `copy`
    /// (rule 6).
    Conflict { path: String, copy: String },
    /// Something the person should know that answers no request (the
    /// history database failed and this run keeps it in memory).
    Notice { message: String },
}

/// The fields of an `ok`, by request. Untagged: the request's `id` says
/// which it answers; when reading, the variants are tried in this order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Answer {
    Hello {
        protocol: u32,
        vault: String,
        /// This run of the server. Versions count updates since the server
        /// loaded a document, so they mean something only within one
        /// instance: a client that reconnects to another one must not
        /// `pull` with its old version.
        instance: String,
        /// What the person should know about the vault's settings or its
        /// history (a format pandadown refuses, a settings file that could
        /// not be read or written, a database that could not be opened).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        notes: Vec<String>,
    },
    List {
        files: Vec<FileEntry>,
    },
    Open {
        path: String,
        version: u64,
        text: String,
    },
    Push {
        accepted: bool,
    },
    Pull {
        version: u64,
        updates: Vec<Update>,
    },
    Versions {
        versions: Vec<VersionInfo>,
    },
    Fetch {
        n: i64,
        /// The version's bytes exactly (it is UTF-8: a version that is not
        /// is answered `not-utf8`).
        text: String,
    },
    Merge {
        /// Whether `text` merged with no conflict.
        clean: bool,
        /// When it did not: the second file that keeps `text` whole.
        copy: Option<String>,
    },
    /// `close`, `restore`: nothing more to say.
    Done {},
}

/// A version of a file in the history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionInfo {
    /// Its number in the history (increasing in time across the vault).
    pub n: i64,
    /// Milliseconds since 1970.
    pub time: i64,
    /// `opened`, `saved`, `disk`, `merged` or `restored`.
    pub origin: String,
    /// In bytes.
    pub size: i64,
}

/// A Markdown file of the vault, as `list` gives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Relative to the vault's root, with `/`.
    pub path: String,
    /// In bytes.
    pub size: u64,
    /// Seconds since 1970 (0 when the system does not say).
    pub modified: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErrorCode {
    /// Not a request of protocol 0 (not JSON, a field missing or of the
    /// wrong type, an unknown `t`).
    BadRequest,
    /// No `hello` first, or a protocol this core does not speak.
    Protocol,
    /// A path that is not relative, has `..`, or leaves the vault through a
    /// symbolic link (integrity rule 7).
    OutsideVault,
    NotFound,
    /// Only Markdown files (`.md`, `.markdown`) are opened.
    NotMarkdown,
    /// Integrity rule 5.
    NotUtf8,
    /// `push` or `pull` on a document this connection has not opened.
    NotOpen,
    /// `pull` from a version the document has not reached.
    BadVersion,
    /// A change set whose lengths do not fit the document, or that cuts a
    /// character in two.
    BadChanges,
    /// The disk refused (a read or a save).
    Io,
}

/// A file's line ending (integrity rule 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    Lf,
    Crlf,
    /// A lone carriage return, as old Mac files have. CodeMirror reads it as
    /// a line break, so the core must too, or positions would disagree.
    Cr,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::Crlf => "\r\n",
            LineEnding::Cr => "\r",
        }
    }
}

impl Message {
    pub fn ok(id: u64, answer: Answer) -> Message {
        Message::Ok { id, answer }
    }

    pub fn error(id: Option<u64>, code: ErrorCode, message: impl Into<String>) -> Message {
        Message::Error {
            id,
            code,
            message: message.into(),
        }
    }

    pub fn to_json(&self) -> String {
        // (serialising these types cannot fail: no maps with non-string
        // keys, no floats)
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// Reads a request; on failure, the error to send back, with the request's
/// `id` when one can be found in it.
pub fn parse_request(text: &str) -> Result<Request, Message> {
    serde_json::from_str(text).map_err(|e| {
        let id = serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|v| v.get("id").and_then(serde_json::Value::as_u64));
        Message::error(id, ErrorCode::BadRequest, e.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_of_design_read() {
        let cases = [
            r#"{"t":"hello","id":1,"protocol":0,"client":"c1"}"#,
            r#"{"t":"list","id":2}"#,
            r#"{"t":"open","id":3,"path":"a/b.md"}"#,
            r#"{"t":"push","id":4,"path":"a/b.md","version":7,"updates":[{"client":"c1","changes":[5,[0,"ab"],5]}]}"#,
            r#"{"t":"pull","id":5,"path":"a/b.md","version":7}"#,
            r#"{"t":"close","id":6,"path":"a/b.md"}"#,
            r#"{"t":"versions","id":7,"path":"a/b.md"}"#,
            r#"{"t":"fetch","id":8,"path":"a/b.md","n":12}"#,
            r#"{"t":"restore","id":9,"path":"a/b.md","n":12}"#,
            r#"{"t":"merge","id":10,"path":"a/b.md","base":"a","text":"ab"}"#,
        ];
        for (i, c) in cases.iter().enumerate() {
            let r = parse_request(c).unwrap();
            assert_eq!(r.id(), i as u64 + 1);
        }
    }

    #[test]
    fn answers_are_written_as_design_shows() {
        let m = Message::ok(
            1,
            Answer::Hello {
                protocol: 0,
                vault: "v".into(),
                instance: "x".into(),
                notes: vec![],
            },
        );
        assert_eq!(
            m.to_json(),
            r#"{"t":"ok","id":1,"protocol":0,"vault":"v","instance":"x"}"#
        );
        let m = Message::ok(4, Answer::Push { accepted: true });
        assert_eq!(m.to_json(), r#"{"t":"ok","id":4,"accepted":true}"#);
        assert_eq!(
            Message::ok(6, Answer::Done {}).to_json(),
            r#"{"t":"ok","id":6}"#
        );
        let m = Message::Saved {
            path: "a.md".into(),
            version: 9,
            endings: None,
        };
        assert_eq!(m.to_json(), r#"{"t":"saved","path":"a.md","version":9}"#);
        // and read back, as the tests' clients do
        for m in [
            Message::ok(4, Answer::Push { accepted: false }),
            Message::ok(
                3,
                Answer::Open {
                    path: "a.md".into(),
                    version: 0,
                    text: "x".into(),
                },
            ),
            Message::ok(
                5,
                Answer::Pull {
                    version: 0,
                    updates: vec![],
                },
            ),
            Message::ok(6, Answer::Done {}),
            Message::ok(
                7,
                Answer::Versions {
                    versions: vec![VersionInfo {
                        n: 1,
                        time: 2,
                        origin: "saved".into(),
                        size: 3,
                    }],
                },
            ),
            Message::ok(
                8,
                Answer::Fetch {
                    n: 1,
                    text: "x".into(),
                },
            ),
            Message::ok(
                10,
                Answer::Merge {
                    clean: false,
                    copy: Some("c.md".into()),
                },
            ),
            Message::Files {
                present: vec![],
                gone: vec!["a".into()],
            },
            Message::Conflict {
                path: "a.md".into(),
                copy: "b.md".into(),
            },
        ] {
            let back: Message = serde_json::from_str(&m.to_json()).unwrap();
            assert_eq!(back, m);
        }
    }

    #[test]
    fn a_bad_request_keeps_its_id_when_it_has_one() {
        let e = parse_request(r#"{"t":"open","id":9}"#).unwrap_err();
        assert!(matches!(
            e,
            Message::Error {
                id: Some(9),
                code: ErrorCode::BadRequest,
                ..
            }
        ));
        let e = parse_request("not json").unwrap_err();
        assert!(matches!(e, Message::Error { id: None, .. }));
    }
}

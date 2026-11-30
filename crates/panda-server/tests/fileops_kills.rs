//! A server (the command, as a child process) under a stream of
//! operations on notes and folders (renames, moves, renames that change
//! only the case, removals of notes and of folders, new notes) and of
//! typing into a document that is renamed along the way, killed (SIGKILL)
//! at varied moments, many times. After each restart every file's bytes
//! are exactly once in the library or its trash: where the last acknowledged
//! operation put them, or, for the one under way, where it was going;
//! never nowhere, never twice. Every acknowledged edit of the document is
//! in it, wherever it is.

#![cfg(unix)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use serde_json::{Value, json};

/// A small deterministic random sequence (no dependency for it).
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }
}

/// An operation sent and not yet answered.
#[derive(Clone, Debug)]
enum Op {
    /// A note or a folder (everything under it) going from one path to
    /// another.
    Move { from: String, to: String },
    /// Going to the trash.
    Remove { path: String },
    /// A new note with these bytes (known once acknowledged).
    Create { path: String, bytes: Vec<u8> },
}

/// What the client knows: where each file's bytes are (by their unique
/// content), the document's path and its acknowledged typing.
#[derive(Default)]
struct Model {
    /// A file's bytes (a note's `tok-N\n`, a picture's) → its path in the
    /// library, the trash's included.
    at: BTreeMap<Vec<u8>, String>,
    in_flight: Option<Op>,
    /// The document typed into: its path, and every token acknowledged.
    live: String,
    typed: Vec<String>,
    next: u64,
    /// Operations acknowledged, by kind.
    done: BTreeMap<&'static str, u64>,
    /// Operations refused, by kind and code.
    refused: BTreeMap<(&'static str, String), u64>,
}

impl Op {
    fn kind(&self) -> &'static str {
        match self {
            Op::Move { from, to } if from.to_lowercase() == to.to_lowercase() => "case",
            Op::Move { .. } => "move",
            Op::Remove { .. } => "remove",
            Op::Create { .. } => "create",
        }
    }
}

/// `path` is `prefix` or under it.
fn under(path: &str, prefix: &str) -> bool {
    path == prefix || path.starts_with(&format!("{prefix}/"))
}

fn moved(path: &str, from: &str, to: &str) -> String {
    format!("{to}{}", &path[from.len()..])
}

impl Model {
    /// Notes and folders outside the trash.
    fn visible(&self) -> (Vec<String>, Vec<String>) {
        let mut notes: Vec<String> = self
            .at
            .values()
            .filter(|p| !p.starts_with('.') && p.to_lowercase().ends_with(".md"))
            .cloned()
            .collect();
        notes.push(self.live.clone());
        let mut folders: Vec<String> = notes
            .iter()
            .chain(self.at.values().filter(|p| !p.starts_with('.')))
            .filter_map(|p| p.rsplit_once('/').map(|(d, _)| d.to_string()))
            .collect();
        folders.sort();
        folders.dedup();
        (notes, folders)
    }

    fn apply(&mut self, op: &Op, answer: &Value) {
        *self.done.entry(op.kind()).or_default() += 1;
        match op {
            Op::Create { bytes, .. } => {
                let path = answer["path"].as_str().unwrap();
                self.at.insert(bytes.clone(), path.to_string());
            }
            Op::Move { from, .. } => {
                let to = answer["path"].as_str().unwrap();
                for p in self.at.values_mut() {
                    if under(p, from) {
                        *p = moved(p, from, to);
                    }
                }
                if under(&self.live, from) {
                    self.live = moved(&self.live, from, to);
                }
            }
            Op::Remove { path } => {
                let trash = answer["trash"].as_str().unwrap();
                for p in self.at.values_mut() {
                    if under(p, path) {
                        *p = moved(p, path, trash);
                    }
                }
            }
        }
    }
}

/// Every regular file under `dir` (hidden ones and the trash included):
/// its bytes → its paths.
fn scan(dir: &Path) -> BTreeMap<Vec<u8>, Vec<String>> {
    let mut out: BTreeMap<Vec<u8>, Vec<String>> = BTreeMap::new();
    for f in files_under(dir) {
        let rel = f.to_string_lossy().into_owned();
        let bytes = std::fs::read(dir.join(&f)).unwrap();
        out.entry(bytes).or_default().push(rel);
    }
    out
}

/// One client: operations and typing, until the connection drops.
async fn work(addr: std::net::SocketAddr, model: Arc<Mutex<Model>>, seed: u64) {
    let mut c = Client::connect_to(addr).await;
    let mut rng = Rng(seed);
    let live = model.lock().unwrap().live.clone();
    let Some(open) = try_request(&mut c, json!({"t": "open", "path": live})).await else {
        return;
    };
    let mut version = open["version"].as_u64().unwrap();
    let mut len = open["text"].as_str().unwrap().encode_utf16().count();
    loop {
        let choice = rng.below(10);
        if choice < 4 {
            // type a token at the end of the document
            let (live, token) = {
                let mut m = model.lock().unwrap();
                m.next += 1;
                (m.live.clone(), format!("[t{}]", m.next))
            };
            let r = json!({"t": "push", "path": live, "version": version,
                "updates": [{"client": "k", "changes": insert(len, len, &token)}]});
            let Some(a) = try_request(&mut c, r).await else {
                return;
            };
            assert_eq!(a["accepted"], true, "{a}");
            version += 1;
            len += token.len();
            model.lock().unwrap().typed.push(token);
            continue;
        }
        let (op, request) = {
            let mut m = model.lock().unwrap();
            let (notes, folders) = m.visible();
            m.next += 1;
            let n = m.next;
            let op = match choice {
                // a note to a new name, here or in another folder (new or not)
                4 | 5 => {
                    let from = rng.pick(&notes).clone();
                    let dir = match rng.below(3) {
                        0 => String::new(),
                        1 if !folders.is_empty() => format!("{}/", rng.pick(&folders)),
                        _ => format!("d{n}/"),
                    };
                    Op::Move {
                        from,
                        to: format!("{dir}note {n}.md"),
                    }
                }
                // only the case
                6 => {
                    let from = rng.pick(&notes).clone();
                    let (dir, name) = from.rsplit_once('/').unwrap_or(("", &from));
                    let flipped: String = name
                        .chars()
                        .map(|c| {
                            if c.is_lowercase() {
                                c.to_ascii_uppercase()
                            } else {
                                c.to_ascii_lowercase()
                            }
                        })
                        .collect();
                    let to = if dir.is_empty() {
                        flipped
                    } else {
                        format!("{dir}/{flipped}")
                    };
                    Op::Move { from, to }
                }
                // a folder
                7 if !folders.is_empty() => Op::Move {
                    from: rng.pick(&folders).clone(),
                    to: format!("f{n}"),
                },
                // a new note
                8 => {
                    let dir = if folders.is_empty() {
                        String::new()
                    } else {
                        format!("{}/", rng.pick(&folders))
                    };
                    Op::Create {
                        path: format!("{dir}new {n}"),
                        bytes: format!("tok-new-{n}\n").into_bytes(),
                    }
                }
                // a note or a folder to the trash (never the document's)
                9 => {
                    let candidates: Vec<String> = notes
                        .iter()
                        .chain(folders.iter())
                        .filter(|p| !under(&m.live, p))
                        .cloned()
                        .collect();
                    if candidates.is_empty() {
                        continue;
                    }
                    Op::Remove {
                        path: rng.pick(&candidates).clone(),
                    }
                }
                _ => continue,
            };
            let request = match &op {
                Op::Move { from, to } => json!({"t": "rename", "from": from, "to": to}),
                Op::Remove { path } => json!({"t": "remove", "path": path}),
                Op::Create { path, bytes } => json!({"t": "create", "path": path,
                    "text": String::from_utf8(bytes.clone()).unwrap()}),
            };
            m.in_flight = Some(op.clone());
            (op, request)
        };
        let Some(a) = try_request(&mut c, request).await else {
            return;
        };
        let mut m = model.lock().unwrap();
        m.in_flight = None;
        if a["t"] == "ok" {
            m.apply(&op, &a);
        } else {
            // a refusal (a name taken, a folder into itself): nothing moved
            let code = a["code"].as_str().unwrap();
            assert!(
                ["exists", "bad-name", "bad-request"].contains(&code),
                "{op:?}: {a}"
            );
            *m.refused.entry((op.kind(), code.to_string())).or_default() += 1;
        }
    }
}

/// A request, or `None` when the connection is gone.
async fn try_request(c: &mut Client, mut r: Value) -> Option<Value> {
    use futures_util::{SinkExt, StreamExt};
    let id = c.next;
    c.next += 1;
    r["id"] = json!(id);
    c.ws.send(tokio_tungstenite::tungstenite::Message::Text(
        r.to_string().into(),
    ))
    .await
    .ok()?;
    loop {
        let m = tokio::time::timeout(Duration::from_secs(10), c.ws.next())
            .await
            .ok()??
            .ok()?;
        if let tokio_tungstenite::tungstenite::Message::Text(t) = m {
            let v: Value = serde_json::from_str(t.as_str()).ok()?;
            if v["id"] == json!(id) {
                return Some(v);
            }
        }
    }
}

/// After a restart: every file once, where the model says or where the
/// operation under way was taking it; the document whole.
async fn check(library: &Path, addr: std::net::SocketAddr, model: &mut Model, round: u64) {
    let found = scan(library);
    let in_flight = model.in_flight.take();
    for (bytes, want) in model.at.clone() {
        let paths = found.get(&bytes).cloned().unwrap_or_default();
        assert_eq!(
            paths.len(),
            1,
            "round {round}: {:?} (expected at {want}) is at {paths:?}",
            String::from_utf8_lossy(&bytes)
        );
        let got = &paths[0];
        if *got == want {
            continue;
        }
        // the operation under way may have been done
        let done = match &in_flight {
            Some(Op::Move { from, to }) if under(&want, from) => *got == moved(&want, from, to),
            Some(Op::Remove { path }) if under(&want, path) => {
                got.starts_with(".panda/trash/") && got.ends_with(&format!("/{want}"))
            }
            _ => false,
        };
        assert!(
            done,
            "round {round}: {want} is at {got}; under way: {in_flight:?}"
        );
        model.at.insert(bytes, got.clone());
    }
    // the document: one file outside the trash, whole with its journal
    let live: Vec<&String> = found
        .iter()
        .filter(|(b, _)| b.starts_with(b"live"))
        .flat_map(|(_, p)| p)
        .filter(|p| !p.starts_with('.'))
        .collect();
    assert_eq!(live.len(), 1, "round {round}: the document is at {live:?}");
    let at = live[0].clone();
    if at != model.live {
        let ok = matches!(&in_flight, Some(Op::Move { from, to })
            if under(&model.live, from) && at == moved(&model.live, from, to));
        assert!(
            ok,
            "round {round}: the document is at {at}, not {}",
            model.live
        );
        model.live = at;
    }
    let mut c = Client::connect_to(addr).await;
    let open = c.request(json!({"t": "open", "path": model.live})).await;
    let text = open["text"].as_str().unwrap_or_else(|| panic!("{open}"));
    for t in &model.typed {
        assert!(
            text.contains(t.as_str()),
            "round {round}: {t} was acknowledged and is lost"
        );
    }
    // nothing left half done: no temporary name
    for paths in found.values() {
        for p in paths {
            assert!(!p.contains(".panda-"), "round {round}: {p} left");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn kills_during_operations_leave_every_file_where_it_was_or_was_going() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let mut model = Model {
        live: "live.md".into(),
        ..Model::default()
    };
    std::fs::write(library.path().join("live.md"), "live\n").unwrap();
    for i in 0..12u8 {
        let path = match i % 4 {
            0 => format!("n{i}.md"),
            1 => format!("a/n{i}.md"),
            2 => format!("a/b/n{i}.md"),
            _ => format!("c/n{i}.md"),
        };
        let file = library.path().join(&path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let bytes = format!("tok-{i}\n").into_bytes();
        std::fs::write(&file, &bytes).unwrap();
        model.at.insert(bytes, path);
    }
    // a file that is not a note, which folders carry along
    std::fs::write(library.path().join("a/pic.png"), [0u8, 1, 2, 3]).unwrap();
    model.at.insert(vec![0, 1, 2, 3], "a/pic.png".into());
    let port = free_port();
    let model = Arc::new(Mutex::new(model));
    let mut rng = Rng(11);
    // At least 30 kills, and more until each kind of operation has been
    // acknowledged more than 30 times and the typing more than 90 keys: a
    // machine where an operation takes longer (macOS, whose `sync_all` is
    // `F_FULLFSYNC`, about 8 ms a file against well under one on Linux)
    // does fewer between two kills. At most four times as many.
    let least = 30;
    let enough = |m: &Model| {
        m.done.len() == 4 && m.done.values().all(|n| *n > least) && m.typed.len() as u64 > least * 3
    };
    let mut rounds = 0;
    while rounds < least || (rounds < least * 4 && !enough(&model.lock().unwrap())) {
        let round = rounds;
        rounds += 1;
        let (mut child, addr) = spawn_server(library.path(), data.path(), port);
        // (no worker runs meanwhile: the model is taken out to check)
        let mut m = std::mem::take(&mut *model.lock().unwrap());
        check(library.path(), addr, &mut m, round).await;
        *model.lock().unwrap() = m;
        let worker = tokio::spawn(work(addr, model.clone(), round * 7 + 1));
        tokio::time::sleep(Duration::from_millis(20 + rng.below(300))).await;
        child.kill();
        let _ = worker.await;
    }
    let (mut child, addr) = spawn_server(library.path(), data.path(), port);
    let mut m = std::mem::take(&mut *model.lock().unwrap());
    check(library.path(), addr, &mut m, rounds).await;
    let trashed =
        m.at.values()
            .filter(|p| p.starts_with(".panda/trash/"))
            .count();
    println!(
        "{rounds} kills; operations acknowledged: {:?}; refused: {:?}; {} files followed, \
         {trashed} of them in the trash; {} keys acknowledged",
        m.done,
        m.refused,
        m.at.len(),
        m.typed.len()
    );
    assert!(enough(&m), "{:?}, {} keys", m.done, m.typed.len());
    child.kill();
}

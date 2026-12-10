//! `panda-site ROOT CACHE trusted|restricted`: the Site view's worker
//! (DESIGN, "The Site view", "The worker"). The server starts it, from
//! beside its own program, at the first Site view of a site, and speaks to
//! it in frames on its standard input and output (`site/wire.rs`): it
//! opens the site in ROOT with para (`parasite::Site::open`, the trust
//! given, its cache in CACHE and its output a folder of CACHE that is
//! never written) and answers `preview`, `resource`, `page_url` and
//! `warnings`, nothing else. It is the only program of Panda's that links
//! libpandoc: the server's process stays light, and a render can be
//! stopped by ending this one.
//!
//! It holds no secret and no socket. It ends when its standard input
//! closes (the server ended or let it go), and with it its process group:
//! a trusted site's filters, which para starts.

#[path = "../site/wire.rs"]
mod wire;

use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

use serde_json::{Value, json};

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let trust = match args.get(2).and_then(|a| a.to_str()) {
        Some("trusted") => parasite::Trust::Trusted,
        Some("restricted") => parasite::Trust::Untrusted,
        _ => {
            eprintln!("usage: panda-site ROOT CACHE trusted|restricted (started by Panda)");
            std::process::exit(2);
        }
    };
    let (root, cache) = (PathBuf::from(&args[0]), PathBuf::from(&args[1]));
    // The frames go to standard output as it was given; anything else
    // written there (by para, libpandoc or a filter) goes to standard
    // error instead, so that it cannot break a frame.
    let out = match rustix::io::dup(io::stdout())
        .and_then(|fd| rustix::stdio::dup2_stdout(io::stderr()).map(|()| fd))
    {
        Ok(fd) => Arc::new(Mutex::new(File::from(fd))),
        Err(e) => {
            eprintln!("panda-site: {e}");
            std::process::exit(1);
        }
    };
    let options = parasite::Options {
        output: Some(cache.join("output-never-written")),
        cache: Some(cache.join("cache")),
        config: None,
    };
    let site: Result<Arc<parasite::Site>, String> = parasite::Site::open(&root, trust, options)
        .map(Arc::new)
        .map_err(|e| e.to_string());

    // the renders: one at a time, in order, apart from the other answers
    let (renders, todo) = mpsc::channel::<(Value, PathBuf, String)>();
    if let Ok(site) = &site {
        let (site, out) = (site.clone(), out.clone());
        std::thread::spawn(move || {
            for (id, source, text) in todo {
                let answer = site.preview(&source, &text);
                let _ = match answer {
                    Ok(page) => send(&out, json!({"id": id, "ok": true}), &page),
                    Err(e) => send(&out, json!({"id": id, "error": e.to_string()}), b""),
                };
            }
        });
    }

    let mut input = io::stdin().lock();
    while let Ok(Some(frame)) = wire::read(&mut input) {
        let id = frame.head.get("id").cloned().unwrap_or(Value::Null);
        let op = frame.head.get("op").and_then(Value::as_str).unwrap_or("");
        let text = |k: &str| {
            frame
                .head
                .get(k)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let site = match &site {
            Ok(s) => s,
            Err(e) => {
                let _ = send(&out, json!({"id": id, "error": e}), b"");
                continue;
            }
        };
        let sent = match op {
            "open" | "warnings" => send(
                &out,
                json!({"id": id, "ok": true, "warnings": site.warnings()}),
                b"",
            ),
            "preview" => {
                let body = String::from_utf8_lossy(&frame.body).into_owned();
                let _ = renders.send((id, PathBuf::from(text("source")), body));
                Ok(())
            }
            "resource" => match site.resource(&text("url")) {
                Some(parasite::Resource::Bytes { bytes }) => {
                    send(&out, json!({"id": id, "kind": "bytes"}), &bytes)
                }
                Some(parasite::Resource::File(p)) => send(
                    &out,
                    json!({"id": id, "kind": "file", "path": path_text(&p)}),
                    b"",
                ),
                Some(parasite::Resource::Page(p)) => send(
                    &out,
                    json!({"id": id, "kind": "page", "path": path_text(&p)}),
                    b"",
                ),
                None => send(&out, json!({"id": id, "kind": "none"}), b""),
            },
            "page_url" => send(
                &out,
                json!({"id": id, "url": site.page_url(Path::new(&text("source")))}),
                b"",
            ),
            _ => send(&out, json!({"id": id, "error": "no such request"}), b""),
        };
        if sent.is_err() {
            break;
        }
    }
    end();
}

/// A path as the server reads it (a name that is not UTF-8: none).
fn path_text(p: &Path) -> Value {
    p.to_str().map_or(Value::Null, |s| Value::String(s.into()))
}

fn send(out: &Mutex<File>, head: Value, body: &[u8]) -> io::Result<()> {
    let mut f = out.lock().unwrap_or_else(|e| e.into_inner());
    wire::write(&mut *f, &head, body)?;
    f.flush()
}

/// The end: the worker's process group (a trusted site's filters) killed
/// with it, when the server made it a group of its own; then the worker.
fn end() -> ! {
    let pid = rustix::process::getpid();
    if rustix::process::getpgrp() == pid {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
    std::process::exit(0)
}

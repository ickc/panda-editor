//! `panda-site LIBRARY CACHE trusted|restricted`: the Site view's worker
//! (DESIGN, "The Site view", "The worker"). The server starts it, from
//! beside its own program, at the first Site view of its library, and
//! speaks to it in frames on its standard input and output
//! (`site/wire.rs`): it opens the library's sites asked for with para
//! (`parasite::Site::open`, the trust given, each site's cache a folder of
//! CACHE and its output a folder of that which is never written) and
//! answers `preview`, `resource`, `page_url` and `warnings`, nothing else.
//! It is the only program of Panda's that links libpandoc: the server's
//! process stays light, and a render can be stopped by ending this one.
//! One per library: libpandoc compiles its wasm module once per process,
//! and the sites share it.
//!
//! It holds no secret and no socket. It ends when its standard input
//! closes (the server ended or let it go), and with it its process group:
//! a trusted site's filters, which para starts.
//!
//! `panda-site --prepare` (DESIGN, "The Site view", "Preparing"): before a
//! restricted library's first worker, libpandoc.wasm compiled for this
//! user, once, in a process of its own, whose memory (about 7 GB at the
//! most) goes when it ends; each worker then maps the compiled module.
//! Says `preparing` on its standard output first if it compiles it (or
//! waits for another process compiling it); its status 0 once it is there.

#[path = "../site/wire.rs"]
mod wire;

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

use serde_json::{Value, json};

/// A site opened, and its renders' queue (one at a time, in order, apart
/// from the other answers and from the other sites').
struct Open {
    site: Arc<parasite::Site>,
    renders: mpsc::Sender<(Value, PathBuf, String)>,
}

fn main() {
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--prepare" {
        prepare();
    }
    let trust = match args.get(2).and_then(|a| a.to_str()) {
        Some("trusted") => parasite::Trust::Trusted,
        Some("restricted") => parasite::Trust::Untrusted,
        _ => {
            eprintln!(
                "usage: panda-site LIBRARY CACHE trusted|restricted, or panda-site --prepare \
                 (started by Panda)"
            );
            std::process::exit(2);
        }
    };
    let (library, cache) = (PathBuf::from(&args[0]), PathBuf::from(&args[1]));
    // The frames travel on standard input and output as they were given,
    // moved to descriptors of the worker's own that no program it starts
    // inherits (close-on-exec); descriptor 1 then points at standard
    // error and descriptor 0 at /dev/null, so that nothing para,
    // libpandoc, a Lua filter's `print` or a filter's process writes or
    // reads (it inherits only 0, 1 and 2) can break or take a frame.
    let (out, input) = match frames() {
        Ok((out, input)) => (Arc::new(Mutex::new(out)), input),
        Err(e) => {
            eprintln!("panda-site: {e}");
            std::process::exit(1);
        }
    };

    let mut sites: HashMap<u64, Open> = HashMap::new();
    let mut opened = 0;
    let mut input = io::BufReader::new(input);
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
        let n = frame.head.get("site").and_then(Value::as_u64).unwrap_or(0);
        let sent = match (op, sites.get(&n)) {
            ("open", _) => match open(&library, &cache, &text("root"), &text("cache"), trust) {
                Ok(site) => {
                    opened += 1;
                    let warnings = site.warnings().to_vec();
                    sites.insert(opened, Open::new(site, out.clone()));
                    send(
                        &out,
                        json!({"id": id, "ok": true, "site": opened, "warnings": warnings}),
                        b"",
                    )
                }
                Err(e) => send(&out, json!({"id": id, "error": e}), b""),
            },
            ("close", _) => {
                // (its renders' thread ends after the one running)
                sites.remove(&n);
                send(&out, json!({"id": id, "ok": true}), b"")
            }
            (_, None) => send(&out, json!({"id": id, "error": "no such site"}), b""),
            ("warnings", Some(o)) => send(
                &out,
                json!({"id": id, "ok": true, "warnings": o.site.warnings()}),
                b"",
            ),
            ("preview", Some(o)) => {
                let body = String::from_utf8_lossy(&frame.body).into_owned();
                let _ = o.renders.send((id, PathBuf::from(text("source")), body));
                Ok(())
            }
            ("resource", Some(o)) => match o.site.resource(&text("url")) {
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
            ("page_url", Some(o)) => send(
                &out,
                json!({"id": id, "url": o.site.page_url(Path::new(&text("source")))}),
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

impl Open {
    fn new(site: Arc<parasite::Site>, out: Arc<Mutex<File>>) -> Open {
        let (renders, todo) = mpsc::channel::<(Value, PathBuf, String)>();
        let s = site.clone();
        std::thread::spawn(move || {
            for (id, source, text) in todo {
                let _ = match s.preview(&source, &text) {
                    Ok(page) => send(&out, json!({"id": id, "ok": true}), &page),
                    Err(e) => send(&out, json!({"id": id, "error": e.to_string()}), b""),
                };
            }
        });
        Open { site, renders }
    }
}

/// `--prepare`: libpandoc.wasm compiled if it is not (said first), then
/// the end, 0 once it is there to map.
fn prepare() -> ! {
    #[cfg(target_os = "macos")]
    shipped_module();
    if !libpandoc::sandbox_prepared() {
        let mut out = io::stdout();
        let _ = writeln!(out, "preparing").and_then(|()| out.flush());
    }
    match libpandoc::prepare_sandbox() {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            eprintln!("panda-site: {e}");
            std::process::exit(1)
        }
    }
}

/// A libpandoc.wasm compiled when the application was built, shipped in
/// its bundle (`Contents/Resources/libpandoc-compiled/NAME.cwasm`, named by
/// libpandoc-rs as it names its cache's files: the module's hash and the
/// engine's), linked under its name into libpandoc-rs's cache folder
/// (`~/Library/Caches/libpandoc/compiled`, the container's in the sandbox)
/// if nothing is there by that name: libpandoc then maps it from the bundle
/// rather than compile (DESIGN, "The Site view", "The macOS application's
/// worker and libpandoc"). A module made for other settings or another
/// chip's features has another name and is never looked at; wasmtime checks
/// the one taken. Nothing shipped, nothing done.
#[cfg(target_os = "macos")]
fn shipped_module() {
    use std::os::unix::fs::DirBuilderExt;
    let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| Some(e.parent()?.parent()?.join("Resources/libpandoc-compiled")))
    else {
        return;
    };
    let (Ok(entries), Some(home)) = (std::fs::read_dir(&dir), std::env::var_os("HOME")) else {
        return;
    };
    let cache = Path::new(&home).join("Library/Caches/libpandoc/compiled");
    for e in entries.flatten() {
        let link = cache.join(e.file_name());
        if e.path().extension().is_none_or(|x| x != "cwasm") {
            continue;
        }
        // (a link left by an application since moved or removed: made again)
        if link.symlink_metadata().is_ok_and(|m| m.is_symlink()) && !link.exists() {
            let _ = std::fs::remove_file(&link);
        }
        if link.symlink_metadata().is_err() {
            let _ = std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(&cache);
            let _ = std::os::unix::fs::symlink(e.path(), &link);
        }
    }
}

/// The site in `root` (from the library's folder), its cache `name` (a
/// folder of CACHE): names within, never `..` or a root.
fn open(
    library: &Path,
    cache: &Path,
    root: &str,
    name: &str,
    trust: parasite::Trust,
) -> Result<Arc<parasite::Site>, String> {
    let within = |p: &Path| p.components().all(|c| matches!(c, Component::Normal(_)));
    let name = Path::new(name);
    if !within(Path::new(root)) || !within(name) || name.components().count() != 1 {
        return Err("not a site of the library".into());
    }
    let cache = cache.join(name);
    let options = parasite::Options {
        output: Some(cache.join("output-never-written")),
        cache: Some(cache.join("cache")),
        config: None,
    };
    parasite::Site::open(library.join(root), trust, options)
        .map(Arc::new)
        .map_err(|e| e.to_string())
}

/// The frames' output and input, on descriptors of their own
/// (close-on-exec, above 2); 1 made standard error's and 0 /dev/null's.
fn frames() -> io::Result<(File, File)> {
    use rustix::io::fcntl_dupfd_cloexec;
    let out = fcntl_dupfd_cloexec(io::stdout(), 3)?;
    let input = fcntl_dupfd_cloexec(io::stdin(), 3)?;
    rustix::stdio::dup2_stdout(io::stderr())?;
    rustix::stdio::dup2_stdin(File::open("/dev/null")?)?;
    Ok((File::from(out), File::from(input)))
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

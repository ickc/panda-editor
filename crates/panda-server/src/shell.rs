//! What a window around the server needs (the macOS application,
//! `crates/panda-app`; DESIGN, "The macOS application"), in plain Rust so
//! that it is tested here: the server started inside the application's
//! process on a free loopback port under a new secret path, and stopped
//! with what is not on disk saved; where an address the page asks for
//! goes; and the list of folders opened recently.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use panda_core::settings;
use serde_json::{Value, json};

use crate::{AppState, Config, DEBOUNCE, open};

/// A server running in this process, on its own runtime.
pub struct Running {
    /// `http://127.0.0.1:PORT/SECRET/`: the page, and every address of
    /// this server, are under it.
    base: String,
    /// The note asked for, as the address's `#fragment` (or empty).
    fragment: String,
    vault: PathBuf,
    state: Option<Arc<AppState>>,
    runtime: Option<tokio::runtime::Runtime>,
}

/// Why a server did not start: the folder (it cannot be read, another
/// server holds it, …), or the server itself (no loopback port to listen
/// on, no runtime): not the folder's fault, and said differently.
#[derive(Debug)]
pub enum StartError {
    Folder(io::Error),
    Server(io::Error),
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StartError::Folder(e) => write!(f, "{e}"),
            StartError::Server(e) => write!(
                f,
                "the server inside Panda could not start on this computer's loopback \
                 address: {e}"
            ),
        }
    }
}

impl std::error::Error for StartError {}

/// Starts a server for `path` (a folder, or a note of one: as `panda
/// open`), on 127.0.0.1 and a free port, under a secret path of 128 random
/// bits made for this run. `ui` is the built interface; `settings` the
/// person's settings file.
pub fn start(
    path: &Path,
    data: PathBuf,
    ui: PathBuf,
    settings: Option<PathBuf>,
) -> Result<Running, StartError> {
    let (vault, note) = open::vault_and_note(path).map_err(StartError::Folder)?;
    // a folder that cannot be listed is refused here, not served empty (in
    // macOS's sandbox: a folder the person did not choose)
    std::fs::read_dir(&vault).map_err(|e| {
        StartError::Folder(io::Error::new(
            e.kind(),
            format!("{}: {e}", vault.display()),
        ))
    })?;
    let secret = settings::random_id().map_err(StartError::Server)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_name("panda-server")
        .build()
        .map_err(StartError::Server)?;
    // the loopback address only (DESIGN, "Security rules"), before the
    // folder is opened
    let listener = runtime
        .block_on(tokio::net::TcpListener::bind(SocketAddr::from((
            Ipv4Addr::LOCALHOST,
            0,
        ))))
        .map_err(StartError::Server)?;
    let port = listener.local_addr().map_err(StartError::Server)?.port();
    let state = runtime
        .block_on(async {
            AppState::new(Config {
                vault: vault.clone(),
                data,
                ui,
                allow_login: None,
                tailnet_name: None,
                secret: Some(secret.clone()),
                debounce: DEBOUNCE,
                watch: true,
                settings,
                memory: true,
            })
        })
        .map_err(StartError::Folder)?;
    runtime.spawn(crate::serve(listener, state.clone()));
    Ok(Running {
        base: format!("http://127.0.0.1:{port}/{secret}/"),
        fragment: note.as_deref().map(open::fragment).unwrap_or_default(),
        vault: state.docs.vault().root().to_path_buf(),
        state: Some(state),
        runtime: Some(runtime),
    })
}

impl Running {
    /// Everything this server answers is under this address.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// The address to show: the page, and the note asked for.
    pub fn address(&self) -> String {
        format!("{}{}", self.base, self.fragment)
    }

    /// The folder served (the vault's root, its links resolved).
    pub fn vault(&self) -> &Path {
        &self.vault
    }

    /// Stops the server: its connections are closed first, so that
    /// nothing more arrives, then what is not on disk yet is saved (as
    /// `panda serve` does at Ctrl-C or SIGHUP), and the vault is let go.
    /// Dropping a `Running` does the same.
    pub fn stop(mut self) {
        self.stop_now();
    }

    fn stop_now(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            // (a save under way in a blocking task goes on; the flush
            // below waits for its lock)
            runtime.shutdown_timeout(Duration::from_secs(2));
        }
        if let Some(state) = self.state.take() {
            state.docs.flush_all();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop_now();
    }
}

/// Where an address the page asks for goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// This server's page, its frame or its files: shown where asked.
    Here,
    /// A file of the vault opened on its own (`/vault/PATH`, under the
    /// secret path): a plain window of the application, never the
    /// browser, since its address holds the secret.
    VaultWindow,
    /// `http`, `https` or `mailto` elsewhere: the default browser.
    Browser,
    /// Anything else: nowhere.
    Refused,
}

/// Where `url` goes when a window of the server at `base` asks for it:
/// navigating in place (`new_window` false) or opening a new one (`true`).
/// An empty `base`: no server runs. `url` is as the web view gives it, parsed and normalized (its scheme
/// in lower case, no `..` left in its path), so a prefix is a real one.
pub fn target(base: &str, url: &str, new_window: bool) -> Target {
    // (no server: nothing is this server's)
    if !base.is_empty()
        && let Some(rest) = url.strip_prefix(base)
    {
        return if rest.starts_with("vault/") {
            Target::VaultWindow
        } else if new_window {
            // (the page opens no other window of its own)
            Target::Refused
        } else {
            Target::Here
        };
    }
    // (a frame's empty document)
    if !new_window && (url == "about:blank" || url == "about:srcdoc") {
        return Target::Here;
    }
    let scheme = url.split_once(':').map(|(s, _)| s);
    match scheme {
        Some("http" | "https") if url[scheme.map_or(0, str::len)..].starts_with("://") => {
            Target::Browser
        }
        Some("mailto") => Target::Browser,
        _ => Target::Refused,
    }
}

/// Whether a window may stay on the address it has committed to (the
/// second gate, after the navigation handler: DESIGN, "The macOS
/// application"). `bases` are the servers of this run, the stopped ones
/// too (a page of a folder just replaced is harmless, and may still be
/// shown while the next one loads); `committed` is `None` when the
/// address could not be read or parsed. The main window keeps only those
/// servers' addresses and an empty page; a window of a vault's file only
/// their vaults' files. What is not kept is blanked or closed.
pub fn keeps(bases: &[String], committed: Option<&str>, file_window: bool) -> bool {
    let Some(url) = committed else {
        return false;
    };
    let want = if file_window {
        Target::VaultWindow
    } else {
        Target::Here
    };
    // ("": no server, so an empty page only)
    std::iter::once("")
        .chain(bases.iter().map(String::as_str))
        .any(|base| target(base, url, false) == want)
}

/// The recent folders' file, in the data folder.
pub const RECENT_FILE: &str = "recent.json";

/// How many folders the list keeps.
pub const RECENT_MAX: usize = 10;

/// A folder opened recently: its path, and what lets the sandboxed
/// application open it again (a security-scoped bookmark: bytes the system
/// made and signed, kept as they are). The bookmark is what is opened; the
/// path is for the menu. There is no entry without one: a path alone
/// would let a changed `recent.json` point the application at any folder
/// its sandbox reaches (its own container, say).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recent {
    pub path: PathBuf,
    pub bookmark: Vec<u8>,
}

/// The list in `data`'s recent file, most recent first; empty when there is
/// none or it cannot be read (it is a convenience, not a record). An entry
/// without a bookmark, or with one that is not hexadecimal, is left out.
pub fn recent(data: &Path) -> Vec<Recent> {
    let Ok(text) = std::fs::read_to_string(data.join(RECENT_FILE)) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return Vec::new();
    };
    let Some(folders) = v["folders"].as_array() else {
        return Vec::new();
    };
    folders
        .iter()
        .filter_map(|f| {
            let path = PathBuf::from(f["path"].as_str()?);
            let bookmark = unhex(f["bookmark"].as_str()?).filter(|b| !b.is_empty())?;
            Some(Recent { path, bookmark })
        })
        .take(RECENT_MAX)
        .collect()
}

/// `list` with `entry` first (an older entry of its path taken out), at
/// most [`RECENT_MAX`] long.
pub fn remember(list: &[Recent], entry: Recent) -> Vec<Recent> {
    let mut out: Vec<Recent> = list
        .iter()
        .filter(|r| r.path != entry.path)
        .cloned()
        .collect();
    out.insert(0, entry);
    out.truncate(RECENT_MAX);
    out
}

/// `list` without `path`.
pub fn forget(list: &[Recent], path: &Path) -> Vec<Recent> {
    list.iter().filter(|r| r.path != path).cloned().collect()
}

/// Writes `list` to `data`'s recent file (a new file renamed over the old
/// one: a stop half way leaves one or the other). Paths that are not UTF-8
/// are left out.
pub fn write_recent(data: &Path, list: &[Recent]) -> io::Result<()> {
    let folders: Vec<Value> = list
        .iter()
        .filter_map(|r| {
            let path = r.path.to_str()?;
            Some(json!({ "path": path, "bookmark": hex(&r.bookmark) }))
        })
        .collect();
    std::fs::create_dir_all(data)?;
    let file = data.join(RECENT_FILE);
    let new = data.join(format!("{RECENT_FILE}.new"));
    let text = serde_json::to_string_pretty(&json!({ "folders": folders }))?;
    std::fs::write(&new, text + "\n")?;
    std::fs::rename(&new, &file)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "http://127.0.0.1:4321/0123456789abcdef0123456789abcdef/";

    #[test]
    fn where_an_address_goes() {
        let at = |rest: &str, new_window| target(BASE, &format!("{BASE}{rest}"), new_window);
        assert_eq!(at("", false), Target::Here);
        assert_eq!(at("#notes/a.md", false), Target::Here);
        assert_eq!(at("preview.html", false), Target::Here);
        assert_eq!(at("vault/a/b.pdf", true), Target::VaultWindow);
        assert_eq!(at("vault/a/b.pdf", false), Target::VaultWindow);
        // the page opens no other window of its own
        assert_eq!(at("", true), Target::Refused);
        assert_eq!(target(BASE, "about:blank", false), Target::Here);
        // with no server, nothing is its
        assert_eq!(target("", &format!("{BASE}vault/a"), true), Target::Browser);
        assert_eq!(target("", "about:blank", false), Target::Here);
        assert_eq!(target(BASE, "about:blank", true), Target::Refused);
        for web in [
            "https://example.com/",
            "http://example.com/a?b#c",
            "mailto:someone@example.com",
            // this machine's other servers, and this one without the secret
            "http://127.0.0.1:4321/",
            "http://127.0.0.1:8000/x",
        ] {
            assert_eq!(target(BASE, web, false), Target::Browser, "{web}");
            assert_eq!(target(BASE, web, true), Target::Browser, "{web}");
        }
        for not in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,x",
            "blob:http://127.0.0.1:4321/x",
            "tauri://localhost/",
            "ftp://example.com/",
            "http:example.com",
        ] {
            assert_eq!(target(BASE, not, true), Target::Refused, "{not}");
            assert_eq!(target(BASE, not, false), Target::Refused, "{not}");
        }
        // under another secret, or the secret not first: not this
        // server's, so the browser's (which gets nothing from it)
        for other in [
            "http://127.0.0.1:4321/0123456789abcdef0123456789abcdee/vault/a",
            "http://127.0.0.1:4321/x/0123456789abcdef0123456789abcdef/vault/a",
            "http://127.0.0.1:4322/0123456789abcdef0123456789abcdef/vault/a",
        ] {
            assert_eq!(target(BASE, other, true), Target::Browser, "{other}");
        }
    }

    #[test]
    fn what_a_window_may_stay_on() {
        let old = "http://127.0.0.1:1234/ffffffffffffffffffffffffffffffff/".to_string();
        let bases = [old.clone(), BASE.to_string()];
        let main = |u: Option<&str>| keeps(&bases, u, false);
        let file = |u: Option<&str>| keeps(&bases, u, true);
        // a folder replaced: its page may show while the next one loads
        assert!(main(Some(&old)));
        assert!(main(Some(BASE)));
        assert!(main(Some(&format!("{BASE}#a.md"))));
        assert!(main(Some("about:blank")));
        assert!(file(Some(&format!("{BASE}vault/a.pdf"))));
        // a file's window never becomes the page, nor blank (it is closed)
        assert!(!file(Some(BASE)));
        assert!(!file(Some("about:blank")));
        assert!(!main(Some(&format!("{BASE}vault/a.pdf"))));
        // an address that could not be read (the `url` crate refuses hosts
        // that WebKit loads, as `http://xn--a.com/`): never kept
        assert!(!main(None));
        assert!(!file(None));
        // and those hosts, read: elsewhere, so not kept either
        for host in [
            "http://xn--a.com/",
            "http://xn--/",
            "http://a..b/",
            "https://xn--a.com/x",
            "http://127.0.0.1:4321/xn--a/",
        ] {
            assert!(!main(Some(host)), "{host}");
            assert!(!file(Some(host)), "{host}");
        }
        // with no server, only an empty page
        assert!(keeps(&[], Some("about:blank"), false));
        assert!(!keeps(&[], Some(BASE), false));
    }

    #[test]
    fn the_recent_list() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        // none yet, or unreadable: empty
        assert!(recent(&data).is_empty());
        let a = Recent {
            path: "/v/a".into(),
            bookmark: vec![0, 1, 0xfe, 0xff],
        };
        let b = Recent {
            path: "/v/b".into(),
            bookmark: vec![7],
        };
        let list = remember(&remember(&[], a.clone()), b.clone());
        assert_eq!(list, vec![b.clone(), a.clone()]);
        // again: first, once
        let list = remember(&list, a.clone());
        assert_eq!(list, vec![a.clone(), b.clone()]);
        write_recent(&data, &list).unwrap();
        assert_eq!(recent(&data), list);
        assert!(!data.join("recent.json.new").exists());
        assert_eq!(forget(&list, Path::new("/v/a")), vec![b.clone()]);
        // at most RECENT_MAX
        let mut long = list.clone();
        for i in 0..20 {
            long = remember(
                &long,
                Recent {
                    path: format!("/v/{i}").into(),
                    bookmark: vec![1],
                },
            );
        }
        assert_eq!(long.len(), RECENT_MAX);
        assert_eq!(long[0].path, Path::new("/v/19"));
        // a damaged file, or a damaged entry
        std::fs::write(data.join(RECENT_FILE), "{").unwrap();
        assert!(recent(&data).is_empty());
        // an entry without a bookmark is never kept or opened: a changed
        // file cannot point the application at a folder by its path alone
        // (its container, say)
        let container = "/Users/x/Library/Containers/dev.kolen.panda/Data";
        std::fs::write(
            data.join(RECENT_FILE),
            format!(
                r#"{{"folders": [{{"path": "/v/x", "bookmark": "zz"}}, {{"path": "{container}"}},
                {{"path": "/v/e", "bookmark": ""}}, {{"path": "/v/n", "bookmark": null}}, {{}},
                {{"path": "/v/y", "bookmark": "0a0b"}}]}}"#
            ),
        )
        .unwrap();
        let read = recent(&data);
        assert_eq!(
            read,
            vec![Recent {
                path: "/v/y".into(),
                bookmark: vec![10, 11]
            }]
        );
        // and what is written again holds only that
        write_recent(&data, &read).unwrap();
        let text = std::fs::read_to_string(data.join(RECENT_FILE)).unwrap();
        assert!(
            !text.contains(container) && !text.contains("/v/n"),
            "{text}"
        );
    }

    #[test]
    fn a_server_started_and_stopped_in_this_process() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        std::fs::create_dir(&vault).unwrap();
        std::fs::write(vault.join("a.md"), "# A\n").unwrap();
        let data = dir.path().join("data");
        let get = |addr: &str, path: &str| -> String {
            use std::io::{Read, Write};
            let mut s = std::net::TcpStream::connect(addr).unwrap();
            write!(
                s,
                "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        let running = start(
            &vault.join("a.md"),
            data.clone(),
            "/nonexistent".into(),
            None,
        )
        .unwrap();
        let base = running.base().to_string();
        let rest = base.strip_prefix("http://127.0.0.1:").unwrap();
        let (port, secret) = rest.split_once('/').unwrap();
        let secret = secret.trim_end_matches('/');
        assert_eq!(secret.len(), 32);
        assert!(running.address().ends_with("/#a.md"));
        assert_eq!(running.vault(), vault.canonicalize().unwrap());
        let addr = format!("127.0.0.1:{port}");
        assert!(get(&addr, &format!("/{secret}/healthz")).contains("200 OK"));
        assert!(get(&addr, &format!("/{secret}/vault/a.md")).ends_with("# A\n"));
        assert!(get(&addr, "/healthz").starts_with("HTTP/1.1 404"));
        // a second server on the same vault and data folder is refused
        // while the first holds it, and allowed once it stopped
        // (the folder's fault: another server holds it)
        assert!(matches!(
            start(&vault, data.clone(), "/nonexistent".into(), None),
            Err(StartError::Folder(_))
        ));
        running.stop();
        assert!(std::net::TcpStream::connect(&addr).is_err());
        let again = start(&vault, data.clone(), "/nonexistent".into(), None).unwrap();
        assert_ne!(again.base(), base);
        drop(again);
        // a folder that cannot be listed is refused, as it is
        use std::os::unix::fs::PermissionsExt;
        let closed = dir.path().join("closed");
        std::fs::create_dir(&closed).unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o300)).unwrap();
        if std::fs::read_dir(&closed).is_err() {
            // (not as root, which may list anything)
            let e = start(&closed, data, "/nonexistent".into(), None)
                .err()
                .unwrap();
            match e {
                StartError::Folder(e) => {
                    assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e}")
                }
                StartError::Server(e) => panic!("the folder's fault, not the server's: {e}"),
            }
        }
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}

//! `panda open` (DESIGN, "Opening a folder: `panda open`"): the command
//! run as a person runs it, on a folder and on a note; that a terminal
//! closing (SIGHUP) stops it as Ctrl-C does, with what was typed on the
//! disk; and the secret path a proxy in front adds, outside of which
//! nothing is answered. (What Tailscale itself does is not tried here: no
//! test may publish anything.)

mod common;

use std::io::BufRead;
use std::net::SocketAddr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use common::*;
use serde_json::json;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// `panda open PATH` of its own; it, and the lines it printed until the
/// address (the address's line included).
fn spawn_open(path: &Path, data: &Path) -> (Running, Vec<String>) {
    let mut child = stoppable(&mut Command::new(env!("CARGO_BIN_EXE_panda")))
        .args(["open", path.to_str().unwrap()])
        .args(["--data", data.to_str().unwrap(), "--ui", "/nonexistent"])
        .args(["--settings", "/nonexistent/settings.json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        assert!(
            out.read_line(&mut line).unwrap() > 0,
            "no address: {lines:?}"
        );
        let found = line.contains("http://");
        lines.push(line.trim_end().to_string());
        if found {
            break;
        }
    }
    std::thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
    let mut err = child.stderr.take().unwrap();
    std::thread::spawn(move || std::io::copy(&mut err, &mut std::io::sink()));
    (Running(child), lines)
}

/// The address's server, its secret and its `#fragment`.
fn address_of(line: &str) -> (SocketAddr, String, String) {
    let rest = line.trim().strip_prefix("http://").unwrap();
    let (host, after) = rest.split_once('/').unwrap();
    let (secret, fragment) = after.split_once('/').unwrap();
    assert_eq!(secret.len(), 32, "{line}");
    assert!(secret.bytes().all(|b| b.is_ascii_hexdigit()), "{line}");
    (
        host.parse().unwrap(),
        secret.to_string(),
        fragment.to_string(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_is_opened_and_its_address_printed() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "one\n").unwrap();
    let (_running, lines) = spawn_open(library.path(), data.path());
    let root = panda_core::paths::real(library.path()).unwrap();
    assert_eq!(lines[0], format!("panda: {}", root.display()));
    let (addr, secret, fragment) = address_of(&lines[1]);
    assert!(addr.ip().is_loopback());
    assert_ne!(addr.port(), 0);
    assert_eq!(fragment, "");
    let (status, _) = http_get(addr, &format!("/{secret}/healthz"), &[]).await;
    assert_eq!(status, 200);
    let mut c = Client::connect_under(addr, &secret).await;
    let opened = c.request(json!({"t": "open", "path": "a.md"})).await;
    assert_eq!(opened["text"], "one\n");

    // nothing without the secret, or with another
    let wrong = "0".repeat(32);
    for path in [
        "/".to_string(),
        "/healthz".to_string(),
        "/ws".to_string(),
        "/library/a.md".to_string(),
        format!("/{wrong}/healthz"),
        format!("/{wrong}/library/a.md"),
        format!("/{}/healthz", &secret[..31]),
    ] {
        let (status, body) = http_get(addr, &path, &[]).await;
        assert_eq!(status, 404, "{path}");
        assert!(!body.contains("one\n"), "{path}");
    }
    let origin = format!("http://{addr}");
    assert!(try_connect(addr, Some(&origin)).await.is_err());

    // another run, another secret; and it is written in neither folder
    let other = tempfile::tempdir().unwrap();
    let (_second, lines) = spawn_open(library.path(), other.path());
    assert_ne!(address_of(&lines[1]).1, secret);
    for folder in [library.path(), data.path()] {
        assert!(!holds(folder, secret.as_bytes()), "{}", folder.display());
    }
}

/// Whether a file under `folder` holds `bytes`, or has them in its name.
fn holds(folder: &Path, bytes: &[u8]) -> bool {
    std::fs::read_dir(folder).unwrap().any(|entry| {
        let path = entry.unwrap().path();
        let found = |in_: &[u8]| in_.windows(bytes.len()).any(|w| w == bytes);
        found(path.as_os_str().as_encoded_bytes())
            || if path.is_dir() {
                holds(&path, bytes)
            } else {
                std::fs::read(&path).is_ok_and(|b| found(&b))
            }
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_is_opened_in_its_library_and_a_closed_terminal_saves_and_stops() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let root = panda_core::paths::real(library.path()).unwrap();
    std::fs::create_dir_all(root.join("sub dir")).unwrap();
    std::fs::write(root.join("sub dir/a b.md"), "one\n").unwrap();
    // no library above the note yet: its own folder is the library
    let (mut running, lines) = spawn_open(&root.join("sub dir/a b.md"), data.path());
    assert_eq!(
        lines[0],
        format!("panda: {}", root.join("sub dir").display())
    );
    let (addr, secret, fragment) = address_of(&lines[1]);
    assert_eq!(fragment, "#a%20b.md");
    let mut c = Client::connect_under(addr, &secret).await;
    let opened = c.request(json!({"t": "open", "path": "a b.md"})).await;
    let version = opened["version"].as_u64().unwrap();
    let pushed = c
        .request(json!({"t": "push", "path": "a b.md", "version": version,
            "updates": [{"client": "c", "changes": insert(4, 3, " two")}]}))
        .await;
    assert_eq!(pushed["accepted"], true);
    // the terminal closes (a connection by SSH that drops) before the
    // save's time has come: what was typed is on the disk, and the
    // command ends well
    #[cfg(unix)]
    assert!(
        Command::new("kill")
            .args(["-HUP", &running.0.id().to_string()])
            .status()
            .unwrap()
            .success()
    );
    // (a console's window closing cannot be made up from outside)
    #[cfg(windows)]
    running.ask_to_stop();
    let status = tokio::task::spawn_blocking(move || running.0.wait().unwrap())
        .await
        .unwrap();
    assert!(status.success(), "{status:?}");
    assert_eq!(
        std::fs::read_to_string(root.join("sub dir/a b.md")).unwrap(),
        "one two\n"
    );
    // the library that the first run made is found from a note under it
    std::fs::create_dir(root.join("sub dir/deeper")).unwrap();
    std::fs::write(root.join("sub dir/deeper/c.md"), "c\n").unwrap();
    let (_again, lines) = spawn_open(&root.join("sub dir/deeper/c.md"), data.path());
    assert_eq!(
        lines[0],
        format!("panda: {}", root.join("sub dir").display())
    );
    assert_eq!(address_of(&lines[1]).2, "#deeper/c.md");
}

#[test]
fn what_cannot_be_opened_says_why() {
    let data = tempfile::tempdir().unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_panda"))
        .args(["open", "/nonexistent/folder/note.md"])
        .args(["--data", data.path().to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("/nonexistent/folder/note.md"), "{said}");
    // a port of the tailnet is a port
    let out = Command::new(env!("CARGO_BIN_EXE_panda"))
        .args(["open", ".", "--tailnet", "soon"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--tailnet takes a port"));
}

/// With a secret path (which the proxy in front adds to every request),
/// nothing is answered outside it, whatever the login.
#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_answered_outside_the_secret_path() {
    let secret = "0123456789abcdef0123456789abcdef";
    let login = ("Tailscale-User-Login", "someone@example.com");
    let host = ("Host", "box.tailnet.ts.net");
    let s = start_with_secret(login.1, secret).await;
    for path in [
        "/",
        "/healthz",
        "/ws",
        "/library/a.md",
        "/0123456789abcdef",
        "/x/healthz",
    ] {
        let (status, body) = http_get(s.addr, path, &[login, host]).await;
        assert_eq!(status, 404, "{path}");
        assert!(!body.contains("Title"), "{path}");
    }
    // under it: the server, as anywhere (and the login still asked for)
    let (status, _) = http_get(s.addr, &format!("/{secret}/healthz"), &[login, host]).await;
    assert_eq!(status, 200);
    let (status, _) = http_get(s.addr, &format!("/{secret}/healthz"), &[host]).await;
    assert_eq!(status, 403);
    let (status, body) = http_get(s.addr, &format!("/{secret}/"), &[login, host]).await;
    assert_eq!(status, 200);
    assert!(body.contains("<title>t</title>"), "{body}");
    let (status, body) = http_get(s.addr, &format!("/{secret}/library/a.md"), &[login, host]).await;
    assert_eq!(status, 200);
    assert!(body.contains("# Title"), "{body}");
    let (status, _) = http_get(
        s.addr,
        &format!("/{secret}/library/../../etc/passwd"),
        &[login, host],
    )
    .await;
    assert_ne!(status, 200);
    // a path that only begins like the secret is not under it
    let (status, _) = http_get(s.addr, &format!("/{secret}x/healthz"), &[login, host]).await;
    assert_eq!(status, 404);
    let (status, _) = http_get(s.addr, &format!("/{secret}"), &[login, host]).await;
    assert_eq!(status, 200);
    // the WebSocket, as the proxy forwards it
    let mut req = format!("ws://{}/{secret}/ws", s.addr)
        .into_client_request()
        .unwrap();
    let h = req.headers_mut();
    h.insert("Origin", "https://box.tailnet.ts.net".parse().unwrap());
    h.insert("Host", "box.tailnet.ts.net".parse().unwrap());
    h.insert(login.0, login.1.parse().unwrap());
    let (ws, _) = tokio_tungstenite::connect_async(req).await.unwrap();
    drop(ws);
    tokio::time::sleep(Duration::from_millis(10)).await;
}

/// `panda serve --secret-file` (the
/// working service had only the login header, which any program reaching
/// the loopback port can send): the secret path from a file of the
/// person's alone, never from the command line; nothing answered outside
/// it.
#[tokio::test(flavor = "multi_thread")]
async fn serve_takes_its_secret_path_from_a_file() {
    use common::test_system::{Access, access};
    let library = tempfile::tempdir().unwrap();
    std::fs::write(library.path().join("a.md"), "# Title\n").unwrap();
    let data = tempfile::tempdir().unwrap();
    let keep = tempfile::tempdir().unwrap();
    let file = keep.path().join("secret");
    let secret = "00112233445566778899aabbccddeeff";
    std::fs::write(&file, format!("{secret}\n")).unwrap();
    access(&file, Access::Mine);
    let login = ("Tailscale-User-Login", "someone@example.com");
    let host = ("Host", "box.tailnet.ts.net:8443");
    let (server, addr) = spawn_server_with(
        library.path(),
        data.path(),
        0,
        &[
            "--secret-file",
            file.to_str().unwrap(),
            "--allow-login",
            login.1,
            "--tailnet-name",
            "box.tailnet.ts.net",
        ],
    );
    for path in [
        "/healthz",
        "/library/a.md",
        "/",
        "/00112233445566778899aabbccddeefe/",
    ] {
        let (status, body) = http_get(addr, path, &[login, host]).await;
        assert_eq!(status, 404, "{path}");
        assert!(!body.contains("Title"), "{path}");
    }
    let (status, _) = http_get(addr, &format!("/{secret}/healthz"), &[login, host]).await;
    assert_eq!(status, 200);
    let (status, body) = http_get(addr, &format!("/{secret}/library/a.md"), &[login, host]).await;
    assert_eq!(status, 200);
    assert!(body.contains("# Title"));
    // under it, the login and the host are still asked for
    let (status, _) = http_get(
        addr,
        &format!("/{secret}/healthz"),
        &[login, ("Host", "evil.example")],
    )
    .await;
    assert_eq!(status, 403);
    drop(server);
    // a file others may read is refused, and so is a short secret
    let out = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_panda"))
            .args(["serve", library.path().to_str().unwrap()])
            .args(["--data", data.path().to_str().unwrap(), "--port", "0"])
            .args(["--settings", "/nonexistent/settings.json"])
            .args(args)
            .output()
            .unwrap()
    };
    access(&file, Access::OthersRead);
    let o = out(&["--secret-file", file.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&o.stderr).contains(if cfg!(windows) {
            "icacls"
        } else {
            "chmod 600"
        })
    );
    std::fs::write(&file, "short").unwrap();
    access(&file, Access::Mine);
    let o = out(&["--secret-file", file.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("32 to 128"));
    // the login without the name its requests carry is refused
    let o = out(&["--allow-login", "someone@example.com"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&o.stderr).contains("--tailnet-name"));
}

#[test]
fn secrets_are_compared_whole() {
    use panda_server::same_secret;
    assert!(same_secret(b"abc", b"abc"));
    assert!(!same_secret(b"abc", b"abd"));
    assert!(!same_secret(b"abc", b"ab"));
    assert!(!same_secret(b"", b"a"));
}

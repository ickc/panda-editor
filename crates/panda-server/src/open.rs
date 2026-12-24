//! `panda open PATH [--tailnet PORT]` (DESIGN, "Opening a folder: `panda
//! open`"): what the command works out before it serves. Which folder a
//! path means and which note of it; and, for a person at another machine of
//! their tailnet, what Tailscale says of this one and how it is asked to
//! publish the server.

use std::fmt::Write as _;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use panda_core::paths::real;
use panda_core::settings;
use serde_json::Value;

/// The folder to open for `path`, and the note in it to begin with, as a
/// path of the library. A folder is the library itself. A file is a note of
/// the nearest folder above it that is a library already (it has Panda's
/// settings file); when none is, of its own folder.
pub fn library_and_note(path: &Path) -> io::Result<(PathBuf, Option<String>)> {
    let named = |e: io::Error| io::Error::other(format!("{}: {e}", path.display()));
    let path = real(path).map_err(named)?;
    if path.is_dir() {
        return Ok((path, None));
    }
    let folder = path
        .parent()
        .ok_or_else(|| io::Error::other(format!("{} is in no folder", path.display())))?;
    let library = folder
        .ancestors()
        .find(|a| settings::has_file(a))
        .unwrap_or(folder);
    let rel = path.strip_prefix(library).map_err(io::Error::other)?;
    let mut note = Vec::new();
    for part in rel.components() {
        let part = part.as_os_str().to_str().ok_or_else(|| {
            io::Error::other(format!("{}: its name is not UTF-8", path.display()))
        })?;
        note.push(part);
    }
    Ok((library.to_path_buf(), Some(note.join("/"))))
}

/// The address's `#fragment` that names the note `rel`: each segment
/// encoded as the page encodes it.
pub fn fragment(rel: &str) -> String {
    let mut out = String::from("#");
    for (i, segment) in rel.split('/').enumerate() {
        if i > 0 {
            out.push('/');
        }
        for b in segment.bytes() {
            match b {
                b'A'..=b'Z'
                | b'a'..=b'z'
                | b'0'..=b'9'
                | b'-'
                | b'_'
                | b'.'
                | b'!'
                | b'~'
                | b'*'
                | b'\''
                | b'('
                | b')' => out.push(b as char),
                _ => {
                    let _ = write!(out, "%{b:02X}");
                }
            }
        }
    }
    out
}

/// What Tailscale says of this machine: its name in the tailnet, and the
/// login of the person it belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tailnet {
    pub name: String,
    pub login: String,
}

/// Reads `tailscale status --json`.
pub fn tailnet_of(status: &str) -> Result<Tailnet, String> {
    let v: Value =
        serde_json::from_str(status).map_err(|e| format!("Tailscale's status is not JSON: {e}"))?;
    let me = &v["Self"];
    let name = me["DNSName"]
        .as_str()
        .map(|n| n.trim_end_matches('.'))
        .filter(|n| !n.is_empty())
        .ok_or("Tailscale gives this machine no name in a tailnet (is it logged in?)")?;
    let user = match &me["UserID"] {
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        _ => return Err("Tailscale's status names no user of this machine".into()),
    };
    let login = v["User"][&user]["LoginName"]
        .as_str()
        .filter(|l| !l.is_empty())
        .ok_or("Tailscale's status has no login for this machine's user")?;
    Ok(Tailnet {
        name: name.to_string(),
        login: login.to_string(),
    })
}

/// What the tailnet's HTTPS port `port` of this machine serves now, by
/// `tailscale serve status --json`: `None` when nothing.
pub fn served_on(serve_status: &str, name: &str, port: u16) -> Option<String> {
    let v: Value = serde_json::from_str(serve_status).ok()?;
    v["TCP"].get(port.to_string())?;
    let handlers = &v["Web"][format!("{name}:{port}")]["Handlers"];
    let what = handlers
        .as_object()
        .and_then(|h| h.values().next())
        .and_then(|h| h["Proxy"].as_str().or(h["Path"].as_str()))
        .unwrap_or("something else");
    Some(what.to_string())
}

/// Whether `target` is what a `panda open` that is gone left behind: a
/// proxy to a loopback port under a secret path, with nothing listening.
pub fn is_stale(target: &str) -> bool {
    let Some(rest) = target.strip_prefix("http://127.0.0.1:") else {
        return false;
    };
    let Some((port, secret)) = rest.split_once('/') else {
        return false;
    };
    let ours = secret.len() == 32 && secret.bytes().all(|b| b.is_ascii_hexdigit());
    let Ok(port) = port.parse::<u16>() else {
        return false;
    };
    ours && TcpStream::connect_timeout(
        &SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
        Duration::from_millis(300),
    )
    .is_err()
}

fn tailscale(args: &[&str]) -> io::Result<String> {
    let out = Command::new("tailscale")
        .args(args)
        .output()
        .map_err(|e| io::Error::other(format!("tailscale could not be run ({e})")))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        let said = said.trim();
        return Err(io::Error::other(format!(
            "tailscale {} failed{}{said}",
            args.first().copied().unwrap_or(""),
            if said.is_empty() { "" } else { ": " }
        )));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// This machine in its tailnet.
pub fn tailnet() -> io::Result<Tailnet> {
    tailnet_of(&tailscale(&["status", "--json"])?).map_err(io::Error::other)
}

/// Refuses a port of the tailnet that serves something else; one that a
/// `panda open` that is gone left is taken over.
pub fn port_is_free(tailnet: &Tailnet, port: u16) -> io::Result<()> {
    let status = tailscale(&["serve", "status", "--json"])?;
    match served_on(&status, &tailnet.name, port) {
        Some(target) if !is_stale(&target) => Err(io::Error::other(format!(
            "port {port} of this machine in your tailnet already serves {}: give another port, \
             or stop that with `tailscale serve --https={port} off`",
            // (a path of ours is a secret: not for a terminal)
            target.split('/').take(3).collect::<Vec<_>>().join("/")
        ))),
        _ => Ok(()),
    }
}

/// Asks Tailscale to serve the loopback port `local`, under its secret
/// path, at the tailnet's HTTPS port `port` (the tailnet only: `tailscale
/// serve`, never `funnel`). Tailscale adds the secret path to every
/// request, so the browser's addresses do not hold it.
pub fn publish(port: u16, local: u16, secret: &str) -> io::Result<()> {
    tailscale(&[
        "serve",
        "--bg",
        &format!("--https={port}"),
        &format!("http://127.0.0.1:{local}/{secret}"),
    ])
    .map(|_| ())
}

/// Takes the tailnet's port back.
pub fn unpublish(port: u16) -> io::Result<()> {
    tailscale(&["serve", &format!("--https={port}"), "off"]).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_the_library_and_a_file_a_note_of_the_library_above_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = panda_core::paths::real(dir.path()).unwrap();
        std::fs::create_dir_all(root.join("notes/sub dir")).unwrap();
        std::fs::write(root.join("notes/sub dir/a b.md"), "x").unwrap();
        std::fs::write(root.join("notes/top.md"), "x").unwrap();
        // a folder: itself, no note
        assert_eq!(
            library_and_note(&root.join("notes")).unwrap(),
            (root.join("notes"), None)
        );
        // a file with no library above it: its own folder
        assert_eq!(
            library_and_note(&root.join("notes/sub dir/a b.md")).unwrap(),
            (root.join("notes/sub dir"), Some("a b.md".into()))
        );
        // with a library above it: that library, and the path in it
        std::fs::create_dir(root.join("notes/.panda")).unwrap();
        std::fs::write(
            root.join("notes").join(settings::SETTINGS_FILE),
            "id = \"x\"\n",
        )
        .unwrap();
        assert_eq!(
            library_and_note(&root.join("notes/sub dir/a b.md")).unwrap(),
            (root.join("notes"), Some("sub dir/a b.md".into()))
        );
        // (by the settings file's old name too)
        std::fs::rename(
            root.join("notes").join(settings::SETTINGS_FILE),
            root.join("notes").join(settings::OLD_SETTINGS_FILE),
        )
        .unwrap();
        assert_eq!(
            library_and_note(&root.join("notes/sub dir/a b.md")).unwrap(),
            (root.join("notes"), Some("sub dir/a b.md".into()))
        );
        assert_eq!(
            library_and_note(&root.join("notes/top.md")).unwrap(),
            (root.join("notes"), Some("top.md".into()))
        );
        // a folder in a library is still what was asked for
        assert_eq!(
            library_and_note(&root.join("notes/sub dir")).unwrap(),
            (root.join("notes/sub dir"), None)
        );
        // what is not there says which
        let e = library_and_note(&root.join("nowhere.md")).unwrap_err();
        assert!(e.to_string().contains("nowhere.md"), "{e}");
    }

    #[test]
    fn a_notes_fragment_is_encoded_as_the_page_does() {
        assert_eq!(fragment("a.md"), "#a.md");
        assert_eq!(fragment("sub dir/a b.md"), "#sub%20dir/a%20b.md");
        assert_eq!(fragment("é/#1?.md"), "#%C3%A9/%231%3F.md");
        assert_eq!(fragment("it's (1)!.md"), "#it's%20(1)!.md");
    }

    const STATUS: &str = r#"{
      "Self": {"DNSName": "box.tail-net.ts.net.", "UserID": 12345, "HostName": "box"},
      "User": {"12345": {"ID": 12345, "LoginName": "someone@example.com", "DisplayName": "S"}}
    }"#;

    #[test]
    fn tailscales_status_gives_the_name_and_the_login() {
        assert_eq!(
            tailnet_of(STATUS).unwrap(),
            Tailnet {
                name: "box.tail-net.ts.net".into(),
                login: "someone@example.com".into()
            }
        );
        assert!(tailnet_of("{").is_err());
        assert!(tailnet_of(r#"{"Self": {"DNSName": ""}}"#).is_err());
        assert!(tailnet_of(r#"{"Self": {"DNSName": "a.b.", "UserID": 1}, "User": {}}"#).is_err());
    }

    #[test]
    fn what_a_port_of_the_tailnet_serves() {
        let serve = r#"{
          "TCP": {"8443": {"HTTPS": true}},
          "Web": {"box.tail-net.ts.net:8443": {"Handlers": {"/": {"Proxy": "http://127.0.0.1:7263"}}}}
        }"#;
        assert_eq!(
            served_on(serve, "box.tail-net.ts.net", 8443).as_deref(),
            Some("http://127.0.0.1:7263")
        );
        assert_eq!(served_on(serve, "box.tail-net.ts.net", 443), None);
        assert_eq!(served_on("{}", "box.tail-net.ts.net", 443), None);
        // a port taken by what is no web handler of this name
        let other = r#"{"TCP": {"443": {"TCPForward": "127.0.0.1:22"}}}"#;
        assert_eq!(
            served_on(other, "box.tail-net.ts.net", 443).as_deref(),
            Some("something else")
        );
    }

    #[test]
    fn only_a_dead_proxy_under_a_secret_path_is_taken_over() {
        // nothing listens on a port just freed
        let port = {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let secret = "0123456789abcdef0123456789abcdef";
        assert!(is_stale(&format!("http://127.0.0.1:{port}/{secret}")));
        // someone else's proxy, a live one, a path that is no secret of ours
        assert!(!is_stale(&format!("http://127.0.0.1:{port}")));
        assert!(!is_stale(&format!("http://127.0.0.1:{port}/app")));
        assert!(!is_stale(&format!("http://10.0.0.1:{port}/{secret}")));
        let live = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = live.local_addr().unwrap().port();
        assert!(!is_stale(&format!("http://127.0.0.1:{port}/{secret}")));
    }
}

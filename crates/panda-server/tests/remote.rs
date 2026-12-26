//! `panda open ssh://HOST/PATH` and `panda connect` (DESIGN, "A library over
//! SSH"): the two commands as a person has them, first with a stand-in
//! `ssh` that runs the command here, with a home folder of its own (what is
//! Panda's: the two ends, what goes over, a connection lost and made again);
//! then through OpenSSH itself, two servers of the test's own on the
//! loopback address, one the way to the other (that `ssh` is asked for the
//! right things). Never the person's `~/.ssh`, agent, keys or library.
#![cfg(all(unix, feature = "remote"))]

mod common;

use std::io::BufRead;
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use common::*;
use serde_json::json;

const PANDA: &str = env!("CARGO_BIN_EXE_panda");

/// The two computers' folders: `here` has `bin/ssh` and the interface,
/// `there` is the other's home folder, with a library in `notes`.
struct Two {
    dir: tempfile::TempDir,
}

fn script(file: &Path, text: &str) {
    std::fs::write(file, format!("#!/bin/sh\n{text}\n")).unwrap();
    std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).unwrap();
}

impl Two {
    /// `ssh`: the stand-in's body, after `ARGS` is written down and `$last`
    /// is the command asked for; `there` becomes that command (`exec`, which
    /// some shells do of themselves and dash does not), so that killing the
    /// stand-in ends the far end, as the end of `ssh` does.
    fn new(ssh: &str) -> Two {
        let two = Two {
            dir: tempfile::tempdir().unwrap(),
        };
        for d in ["bin", "tools", "ui", "there/notes", "there/.local/bin"] {
            std::fs::create_dir_all(two.at(d)).unwrap();
        }
        std::fs::write(two.at("ui/index.html"), "<title>the page of here</title>").unwrap();
        std::fs::write(two.at("there/notes/a b.md"), "one\n").unwrap();
        std::fs::write(two.at("there/notes/x.html"), "<script>1</script>").unwrap();
        std::os::unix::fs::symlink(PANDA, two.at("there/.local/bin/panda")).unwrap();
        // (no test fetches anything from the network)
        script(&two.at("tools/curl"), "exit 22");
        two.ssh(ssh);
        two
    }

    fn at(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    /// The folder of the settings on the computer `of`, made.
    fn config(&self, of: &str) -> PathBuf {
        let folder = self.at(of).join(match cfg!(target_os = "macos") {
            true => "Library/Application Support/panda",
            false => ".config/panda",
        });
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// Its data folder.
    fn data(&self, of: &str) -> PathBuf {
        self.at(of).join(match cfg!(target_os = "macos") {
            true => "Library/Application Support/panda",
            false => ".local/share/panda",
        })
    }

    fn ssh(&self, body: &str) {
        let d = self.dir.path().display();
        let head = format!(
            "D='{d}'\nprintf '%s\\n' \"$*\" >> \"$D/args\"\nfor last; do :; done\n\
             echo $$ > \"$D/pid\"\n\
             there() {{ exec env -i HOME=\"$D/there\" PATH=\"$D/tools:/usr/bin:/bin\" sh -c \"exec $last\"; }}\n"
        );
        // (written whole, then put in place: a try may be starting it)
        script(&self.at("bin/ssh.new"), &format!("{head}{body}"));
        std::fs::rename(self.at("bin/ssh.new"), self.at("bin/ssh")).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(PANDA);
        c.arg("open")
            .args(args)
            .args(["--ui", self.at("ui").to_str().unwrap()])
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.at("bin").display()),
            )
            // (never the person's settings file, nor their data folder)
            .env("HOME", self.at("here"))
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c
    }

    fn open(&self, args: &[&str]) -> Near {
        Near::new(self.command(args).spawn().unwrap())
    }

    /// What it says when it cannot.
    fn refused(&self, args: &[&str]) -> String {
        let out = self.command(args).output().unwrap();
        assert!(!out.status.success());
        String::from_utf8(out.stderr).unwrap()
    }
}

/// A `panda open ssh://…` that has printed its address.
struct Near {
    child: Running,
    library: String,
    addr: SocketAddr,
    secret: String,
    fragment: String,
    /// What it prints after.
    said: std::sync::mpsc::Receiver<String>,
}

impl Near {
    fn new(mut child: Child) -> Near {
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut err = child.stderr.take().unwrap();
        let child = Running(child);
        std::thread::spawn(move || std::io::copy(&mut err, &mut std::io::stderr()));
        let (tx, said) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for l in out.lines().map_while(Result::ok) {
                let _ = tx.send(l);
            }
        });
        let line = || said.recv_timeout(Duration::from_secs(30)).unwrap();
        let library = line().strip_prefix("panda: ").unwrap().to_string();
        let address = line();
        let rest = address.trim().strip_prefix("http://").unwrap();
        let mut parts = rest.splitn(3, '/').map(str::to_string);
        let (addr, secret) = (parts.next().unwrap(), parts.next().unwrap());
        Near {
            child,
            library,
            addr: addr.parse().unwrap(),
            secret,
            fragment: parts.next().unwrap(),
            said,
        }
    }

    fn says(&self, what: &str) {
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            if let Ok(l) = self.said.recv_timeout(Duration::from_secs(1))
                && l.contains(what)
            {
                return;
            }
        }
        panic!("it never said {what:?}");
    }

    async fn get(&self, path: &str, headers: &[(&str, &str)]) -> (u16, String) {
        http_get(self.addr, &format!("/{}{path}", self.secret), headers).await
    }

    async fn page(&self) -> Client {
        Client::connect_under(self.addr, &self.secret).await
    }
}

/// The line `text` added at the end of the note, as a page types it.
async fn typed(c: &mut Client, text: &str) {
    let opened = c.request(json!({"t": "open", "path": "a b.md"})).await;
    let len = opened["text"].as_str().unwrap().len();
    let pushed = c
        .request(
            json!({"t": "push", "path": "a b.md", "version": opened["version"],
            "updates": [{"client": "c", "changes": json!([len, [0, text, ""]])}]}),
        )
        .await;
    assert_eq!(pushed["accepted"], true, "{pushed}");
}

fn wait_for(what: &str, holds: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !holds() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_of_another_computer_is_read_typed_in_and_saved_there() {
    // (its shell greets whoever comes, before anything of Panda's)
    let two = Two::new("echo Welcome; echo 'panda is a bear'; there");
    let near = two.open(&["ssh://me@box:2222/~/notes/a%20b.md", "--jump", "gate"]);
    let notes = panda_core::paths::real(&two.at("there/notes")).unwrap();
    assert_eq!(near.library, format!("box:{}", notes.display()));
    assert_eq!(near.fragment, "#a%20b.md");
    let args = std::fs::read_to_string(two.at("args")).unwrap();
    assert!(args.contains("-J gate -p 2222 -l me -- box "), "{args}");
    assert!(!args.contains("notes"), "{args}");

    // the page is this computer's; the library, the other's
    let (status, body) = near.get("/", &[]).await;
    assert_eq!(status, 200);
    assert!(body.contains("the page of here"), "{body}");
    assert!(body.contains("script-src 'self'"), "{body}");
    let (status, body) = near.get("/library/a%20b.md", &[]).await;
    assert_eq!(status, 200);
    assert!(body.ends_with("one\n"), "{body}");
    // whatever comes over is in a sandbox of this end's own
    let (_, body) = near.get("/library/x.html", &[]).await;
    assert!(
        body.contains("content-security-policy: sandbox\r\n") && !body.contains("allow-scripts"),
        "{body}"
    );
    // and may not ask as the page does, though it knew the address (the
    // page itself does, below)
    for origin in ["null", "http://evil.example"] {
        let headers = [("Origin", origin)];
        assert_eq!(near.get("/ws", &headers).await.0, 403, "{origin}");
    }
    assert_eq!(near.get("/ws", &[]).await.0, 403);
    // nothing outside the secret path, nothing under another name
    for path in ["/", "/ws", "/library/a%20b.md", "/healthz"] {
        assert_eq!(http_get(near.addr, path, &[]).await.0, 404, "{path}");
    }
    assert_eq!(
        near.get("/healthz", &[("Host", "evil.example")]).await.0,
        403
    );
    assert_eq!(near.get("/healthz", &[]).await.0, 200);

    // typed, and saved there; an image goes over
    let mut c = near.page().await;
    typed(&mut c, "two").await;
    let note = two.at("there/notes/a b.md");
    wait_for("saved", || {
        std::fs::read_to_string(&note).unwrap() == "one\ntwo\n"
    });
    let origin = format!("http://{}", near.addr);
    let image = [b"\x89PNG\r\n\x1a\n".as_slice(), &[7; 300_000]].concat();
    let (status, body) = http_post(
        near.addr,
        &format!("/{}/attach?note=a%20b.md&name=p.png", near.secret),
        &[("Origin", &origin)],
        &image,
        false,
    )
    .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(std::fs::read(two.at("there/notes/p.png")).unwrap(), image);
    let (_, body) = near.get("/library/p.png", &[]).await;
    assert!(body.len() > 300_000);
    // the history is the other computer's
    assert!(two.data("there").is_dir());

    // stopped before the save's time has come: saved there by the time it
    // has ended
    typed(&mut c, "three").await;
    near.child.stop();
    let saved = std::fs::read_to_string(&note).unwrap();
    assert_eq!(saved, "one\ntwo\nthree\n");
    let again = two.open(&["ssh://box/~/notes"]);
    assert_eq!(again.fragment, "");
    let mut c = again.page().await;
    let opened = c.request(json!({"t": "open", "path": "a b.md"})).await;
    assert_eq!(opened["text"], "one\ntwo\nthree\n");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_lost_is_made_again_with_nothing_lost() {
    let two = Two::new("there");
    let near = two.open(&["ssh://box/~/notes"]);
    let mut c = near.page().await;
    typed(&mut c, "two").await;
    // the network goes (`ssh`, which is the far end here: killed), and for
    // a while there is none
    two.ssh("echo 'ssh: connect to host box port 22: No route to host' >&2; exit 255");
    let pid = std::fs::read_to_string(two.at("pid")).unwrap();
    let killed = Command::new("kill").args(["-KILL", pid.trim()]).status();
    assert!(killed.unwrap().success());
    near.says("was lost");
    assert_eq!(near.get("/healthz", &[]).await.0, 502);
    assert_eq!(near.get("/", &[]).await.0, 200);
    let tries = || std::fs::read_to_string(two.at("args")).unwrap();
    wait_for("tried again", || tries().lines().count() >= 3);
    // it never asks when it tries by itself
    assert!(tries().lines().skip(1).all(|l| l.contains("BatchMode=yes")));
    two.ssh("there");
    near.says("connected again");
    let mut c = near.page().await;
    let opened = c.request(json!({"t": "open", "path": "a b.md"})).await;
    assert_eq!(opened["text"], "one\ntwo\n");
    typed(&mut c, "three").await;

    // refused: not tried again and again (no terminal here to ask on)
    two.ssh("echo 'me@box: Permission denied (keyboard-interactive).' >&2; exit 255");
    let before = tries().lines().count();
    let pid = std::fs::read_to_string(two.at("pid")).unwrap();
    let killed = Command::new("kill").args(["-KILL", pid.trim()]).status();
    assert!(killed.unwrap().success());
    let mut near = near;
    let status = near.child.0.wait().unwrap();
    assert!(!status.success());
    assert_eq!(tries().lines().count(), before + 1);
}

#[test]
fn what_cannot_be_opened_there_is_said_here() {
    let two = Two::new("there");
    let said = two.refused(&["ssh://box/~/nowhere"]);
    assert!(said.contains("box: ") && said.contains("nowhere"), "{said}");
    std::fs::remove_file(two.at("there/.local/bin/panda")).unwrap();
    let said = two.refused(&["ssh://box/~/notes"]);
    assert!(said.contains("could not be fetched"), "{said}");
    let said = two.refused(&["ssh://box/~/notes", "--remote-install", "false"]);
    assert!(said.contains("no `panda` was found on box"), "{said}");
    assert!(said.contains("--remote-panda"), "{said}");
    // (another program of that name, or an older Panda)
    script(&two.at("there/.local/bin/panda"), "exit 2");
    let said = two.refused(&["ssh://box/~/notes"]);
    assert!(said.contains("an older one?"), "{said}");
    script(
        &two.at("there/.local/bin/panda"),
        "echo 'panda-connect {\"wire\":99,\"version\":\"9.0\"}'; cat",
    );
    let said = two.refused(&["ssh://box/~/notes"]);
    assert!(
        said.contains("9.0") && said.contains("up to date"),
        "{said}"
    );
    two.ssh("echo 'ssh: Could not resolve hostname box' >&2; exit 255");
    let said = two.refused(&["ssh://box/~/notes"]);
    assert!(said.contains("Could not resolve hostname box"), "{said}");
    assert!(said.contains("no connection to box"), "{said}");
    for bad in [
        &["ssh://box"][..],
        &["ssh://-oProxyCommand=x/y"],
        &["ssh://box/x", "--jump", "-x"],
        &["ssh://box/x", "--data", "/tmp"],
        &["/tmp", "--jump", "gate"],
    ] {
        two.refused(bad);
    }
    // by itself it is no command of a person's
    let out = Command::new(PANDA).args(["connect", "x"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
}

/// The settings, the keys and what a page remembers of this device are this
/// computer's; the library's tabs, the other's (DESIGN, "A library over SSH",
/// "Whose settings").
#[tokio::test(flavor = "multi_thread")]
async fn the_settings_and_the_keys_are_this_computers() {
    let two = Two::new("there");
    // (a file of each computer: what only the other one's says is not seen)
    let (here, there) = (two.config("here"), two.config("there"));
    let person = r#""git": {"name": "Me Here", "email": "me@here.example"}"#;
    std::fs::write(
        here.join("settings.json"),
        format!(r#"{{"write": {{"size": 20}}, {person}}}"#),
    )
    .unwrap();
    std::fs::write(
        here.join("keymap.json"),
        r#"[{"bindings": {"f7": "note.quick_open"}}]"#,
    )
    .unwrap();
    let theirs = r#"{"write": {"size": 30}, "indent": 8, "nonsense": 1}"#;
    std::fs::write(there.join("settings.json"), theirs).unwrap();
    std::fs::write(there.join("keymap.json"), r#"[{"bindings": {"f8": null}}]"#).unwrap();
    let git = |args: &[&str]| {
        let mut c = Command::new("git");
        c.args(args).current_dir(two.at("there/notes"));
        c.env("HOME", two.at("there"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("XDG_CONFIG_HOME");
        let out = c.output().unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    git(&["init", "-q"]);

    let near = two.open(&["ssh://box/~/notes", "--git"]);
    let mut c = near.page().await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "c"}))
        .await;
    let settings = &hello["settings"];
    let file = here.join("settings.json");
    assert_eq!(settings["file"], file.to_str().unwrap());
    assert_eq!(settings["write"]["size"], 20);
    assert_eq!(settings["indent"], 4, "{settings}");
    let keys = settings["keymap"].to_string();
    assert!(keys.contains("f7") && !keys.contains("f8"), "{keys}");
    assert!(hello["settings-notes"].as_array().is_none_or(Vec::is_empty));
    assert_eq!(hello["library"], "notes");
    // (no application is around the command)
    assert_eq!(hello["libraries"], false);
    let no = c.request(json!({"t": "libraries"})).await;
    assert_eq!(
        (&no["t"], &no["code"]),
        (&json!("error"), &json!("no-libraries"))
    );

    // chosen in the page: written here, and every page follows
    let mut other = near.page().await;
    let done = c.request(json!({"t": "look", "look": "larger"})).await;
    assert_eq!(done["t"], "ok", "{done}");
    let told = other.event("settings").await;
    assert_eq!(told["settings"]["write"]["size"], 21, "{told}");
    assert!(std::fs::read_to_string(&file).unwrap().contains("21"));
    // saved there: nothing to a page; saved here: every page
    std::fs::write(there.join("settings.json"), r#"{"write": {"size": 31}}"#).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let mine = format!(r#"{{"write": {{"size": 22}}, {person}}}"#);
    std::fs::write(&file, mine).unwrap();
    let told = other.event("settings").await;
    assert_eq!(told["settings"]["write"]["size"], 22, "{told}");

    // remembered: this device's here, the library's there, and where its
    // Jupyter server is
    for (key, value) in [
        ("left", "hidden"),
        ("jupyter", "http://127.0.0.1:8888"),
        ("last", "a b.md"),
    ] {
        let r = json!({"t": "remember", "key": key, "value": value});
        let done = c.request(r).await;
        assert_eq!(done["t"], "ok", "{key}: {done}");
    }
    let device = |of: &str| std::fs::read_to_string(two.data(of).join("memory.json")).unwrap();
    assert!(device("here").contains("hidden") && !device("here").contains("jupyter"));
    assert!(device("there").contains("8888") && !device("there").contains("hidden"));
    let mut again = near.page().await;
    let hello = again
        .request(json!({"t": "hello", "protocol": 0, "client": "d"}))
        .await;
    let all = json!({"left": "hidden", "jupyter": "http://127.0.0.1:8888", "last": "a b.md"});
    assert_eq!(hello["memory"], all);

    // the commit is the person's, where git there names no one
    c.trust().await;
    let done = c
        .request(json!({"t": "git-commit", "paths": ["a b.md"], "message": "One"}))
        .await;
    assert_eq!(done["t"], "ok", "{done}");
    assert_eq!(
        git(&["log", "--format=%an <%ae>"]),
        "Me Here <me@here.example>\n"
    );
    // the other computer's own file is as it was
    let kept = std::fs::read_to_string(there.join("settings.json")).unwrap();
    assert_eq!(kept, r#"{"write": {"size": 31}}"#);
}

/// Panda missing there is fetched from its releases (a stand-in `curl`),
/// checked, kept, and found the next time; never where the person says no.
#[test]
fn panda_is_fetched_where_it_is_missing() {
    let two = Two::new("there");
    let d = two.dir.path().display().to_string();
    let command = two.at("there/.local/bin/panda");
    std::fs::remove_file(&command).unwrap();
    // (the Mac's application has a command of that name, which opens files in
    // it: as good as none)
    let bin = two.at("Panda.app/Contents/Resources/bin");
    std::fs::create_dir_all(&bin).unwrap();
    script(&bin.join("panda"), "exit 2");
    std::os::unix::fs::symlink(bin.join("panda"), command).unwrap();
    // the release: an archive under each platform's name
    std::fs::create_dir(two.at("releases")).unwrap();
    let make = "cd releases && for p in linux-x86_64 linux-aarch64 macos-arm64 macos-x86_64; do \
                for n in panda-$p panda-$p-musl; do mkdir $n && cp ../panda.sh $n/panda && \
                tar -czf $n.tar.gz $n || exit 1; done; done; \
                { sha256sum *.gz || shasum -a 256 *.gz; } 2>/dev/null >SHA256SUMS";
    script(&two.at("panda.sh"), &format!("exec {PANDA} \"$@\""));
    let made = Command::new("sh")
        .args(["-c", make])
        .current_dir(&d)
        .status();
    assert!(made.unwrap().success());
    script(
        &two.at("tools/curl"),
        &format!("echo \"$2\" >>'{d}/fetched'; cat \"{d}/releases/${{2##*/}}\""),
    );
    let fetched = || std::fs::read_to_string(two.at("fetched")).unwrap_or_default();

    // not when the settings say no, nor when the option does, which wins
    let settings = two.config("here").join("settings.json");
    std::fs::write(&settings, r#"{"remote": {"install": false}}"#).unwrap();
    let said = two.refused(&["ssh://box/~/notes"]);
    assert!(said.contains("--remote-install true"), "{said}");
    std::fs::write(&settings, r#"{"remote": {"install": true}}"#).unwrap();
    two.refused(&["ssh://box/~/notes", "--remote-install", "false"]);
    assert_eq!(fetched(), "");
    std::fs::remove_file(&settings).unwrap();

    // what is not what was released is neither run nor kept
    let sums = two.at("releases/SHA256SUMS");
    let good = std::fs::read_to_string(&sums).unwrap();
    let bad = good
        .lines()
        .map(|l| format!("{}{}\n", "0".repeat(64), &l[64..]));
    std::fs::write(&sums, bad.collect::<String>()).unwrap();
    let said = two.refused(&["ssh://box/~/notes"]);
    assert!(said.contains("is not what was released"), "{said}");
    let kept = two.at("there/.local/share/panda-remote");
    assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 0);

    // with no word from the person: the default
    std::fs::write(&sums, good).unwrap();
    two.open(&["ssh://box/~/notes"]).child.stop();
    assert!(kept.join("panda/panda").is_file());
    assert_eq!(std::fs::read_dir(&kept).unwrap().count(), 1);
    assert!(fetched().contains("/releases/download/continuous/panda-"));
    // there now: nothing is fetched again
    std::fs::remove_file(two.at("fetched")).unwrap();
    let again = two.open(&["ssh://box/~/notes", "--remote-install", "false"]);
    again.child.stop();
    assert_eq!(fetched(), "");
}

// ---- "Open Remote…" of the applications ----

/// The near end with its window's page, as an application starts it
/// (`examples/remote_window.rs`).
struct Window {
    _child: Option<Running>,
    addr: SocketAddr,
    secret: String,
    said: std::sync::mpsc::Receiver<String>,
}

impl Window {
    fn new(two: &Two) -> Window {
        Window::with(two, &[])
    }

    fn with(two: &Two, args: &[&str]) -> Window {
        // (built with the tests, beside the programs)
        let program = Path::new(PANDA).with_file_name("examples/remote_window");
        assert!(
            program.is_file(),
            "`cargo build -p panda-server --example remote_window` first (`cargo test` does)"
        );
        let mut child = Command::new(program)
            .arg("--data")
            .arg(two.at("data"))
            .arg("--ui")
            .arg(two.at("ui"))
            .args(args)
            .env("PATH", format!("{}:/usr/bin:/bin", two.at("bin").display()))
            .env("HOME", two.at("here"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = std::io::BufReader::new(child.stdout.take().unwrap());
        let child = Running(child);
        let (tx, said) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for l in out.lines().map_while(Result::ok) {
                let _ = tx.send(l);
            }
        });
        let at = said.recv_timeout(Duration::from_secs(20)).unwrap();
        let rest = at.strip_prefix("at http://").unwrap();
        let (addr, rest) = rest.split_once('/').unwrap();
        Window {
            _child: Some(child),
            addr: addr.parse().unwrap(),
            secret: rest.strip_suffix("/connect.html").unwrap().to_string(),
            said,
        }
    }

    async fn state(&self) -> serde_json::Value {
        let path = format!("/{}/connect/state", self.secret);
        let (status, body) = http_get(self.addr, &path, &[]).await;
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(body.rsplit_once("\r\n").unwrap().1).unwrap()
    }

    /// The state, once `holds` of it.
    async fn until(&self, holds: impl Fn(&serde_json::Value) -> bool) -> serde_json::Value {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let s = self.state().await;
            if holds(&s) {
                return s;
            }
            assert!(Instant::now() < until, "{s}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    async fn post(&self, what: &str, body: serde_json::Value) {
        let path = format!("/{}/connect/{what}", self.secret);
        let body = body.to_string();
        let other = [("Origin", "null")];
        let (status, _) = http_post(self.addr, &path, &other, body.as_bytes(), false).await;
        assert_eq!(status, 403);
        let origin = format!("http://{}", self.addr);
        let page = [("Origin", origin.as_str())];
        let (status, said) = http_post(self.addr, &path, &page, body.as_bytes(), false).await;
        assert_eq!(status, 204, "{said}");
    }

    /// The next question, answered.
    async fn answer(&self, with: &str) -> String {
        let s = self.until(|s| !s["asked"].is_null()).await;
        let id = s["asked"]["id"].clone();
        self.post("answer", json!({"id": id, "text": with})).await;
        self.until(|s| s["asked"]["id"] != id).await;
        format!(
            "{}: {}",
            s["asked"]["kind"].as_str().unwrap(),
            s["asked"]["text"].as_str().unwrap()
        )
    }

    fn says(&self, what: &str) {
        let l = self.said.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(l, what);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_applications_window_asks_what_ssh_asks() {
    // (as `ssh` asks: a new host's key, then a password, by the program it
    // is given)
    let asks = r#"[ "$SSH_ASKPASS_REQUIRE" = force ] || exit 9
echo "Welcome to box" >&2
k=$("$SSH_ASKPASS" "The authenticity of host 'box' can't be established.
Are you sure you want to continue connecting (yes/no/[fingerprint])? ") || exit 255
[ "$k" = yes ] || { echo "Host key verification failed." >&2; exit 255; }
p=$("$SSH_ASKPASS" "(me@box) Password: ") || exit 255
[ "$p" = "it's a \$ecret " ] || { echo "me@box: Permission denied (password)." >&2; exit 255; }
there"#;
    let two = Two::new(asks);
    let w = Window::new(&two);
    let s = w.state().await;
    assert_eq!((&s["phase"], &s["kept"]), (&json!("form"), &json!([])));
    let page = http_get(w.addr, &format!("/{}/connect.html", w.secret), &[]).await;
    assert_eq!(page.0, 404, "(the test's interface has none)");
    // what is no computer, and no folder, is said before any `ssh`
    for (host, path) in [
        ("-oProxyCommand=x", "x"),
        ("a b", "x"),
        ("box", ""),
        ("box", "/"),
    ] {
        let seen = w.state().await["version"].clone();
        w.post("open", json!({"host": host, "path": path})).await;
        let s = w.until(|s| s["version"] != seen).await;
        assert!(s["why"].is_string(), "{host}: {s}");
    }
    assert!(!two.at("args").exists());

    let open = json!({"host": "me@box", "path": "notes", "jump": "gate"});
    // a wrong password: said, and the form again
    w.post("open", open.clone()).await;
    let asked = w.answer("yes").await;
    assert!(asked.starts_with("yes: The authenticity"), "{asked}");
    assert!(asked.contains("established.\nAre you sure"), "{asked}");
    let asked = w.answer("wrong").await;
    assert_eq!(asked, "secret: (me@box) Password:");
    let s = w.until(|s| s["phase"] == "form").await;
    assert!(
        s["why"].as_str().unwrap().contains("Permission denied"),
        "{s}"
    );
    assert_eq!(s["kept"], json!([]));
    // given up at a question: nothing of it is left running
    w.post("open", open.clone()).await;
    w.until(|s| !s["asked"].is_null()).await;
    let pid = std::fs::read_to_string(two.at("pid")).unwrap();
    w.post("cancel", json!({})).await;
    let s = w.until(|s| s["phase"] == "form").await;
    assert!(s["why"].is_null() && s["asked"].is_null(), "{s}");
    wait_for("`ssh` ended", || {
        let there = Command::new("kill").args(["-0", pid.trim()]).output();
        !there.unwrap().status.success()
    });
    // right
    w.post("open", open.clone()).await;
    w.answer("yes").await;
    w.answer("it's a $ecret ").await;
    let s = w.until(|s| s["phase"] == "open").await;
    assert_eq!(s["said"], json!(["Welcome to box"]));
    assert_eq!(s["kept"], json!([open]));
    let mut events: Vec<String> = Vec::new();
    while events.last().is_none_or(|l| l != "settled") {
        events.push(w.said.recv_timeout(Duration::from_secs(20)).unwrap());
    }
    assert!(
        events.contains(&"opened ssh://me@box/~/notes ".to_string()),
        "{events:?}"
    );
    let args = std::fs::read_to_string(two.at("args")).unwrap();
    assert!(args.contains("-J gate -l me -- box "), "{args}");
    // no answer is written anywhere
    let kept = std::fs::read_to_string(two.at("data/remote.json")).unwrap();
    assert!(!kept.contains("ecret"), "{kept}");
    // the library's page, at the same address, with the application's keys
    let mut c = Client::connect_under(w.addr, &w.secret).await;
    typed(&mut c, "two").await;
    let note = two.at("there/notes/a b.md");
    wait_for("saved", || {
        std::fs::read_to_string(&note).unwrap() == "one\ntwo\n"
    });
    // no other way in: the program's own secret is not the page's
    let ask = format!("/{}/ask", w.secret);
    let (status, _) = http_post(w.addr, &ask, &[], b"{}", false).await;
    assert_eq!(status, 405);

    // lost, and refused without a question: the person is asked, once
    two.ssh(&format!(
        "case \"$*\" in *BatchMode=yes*) echo 'me@box: Permission denied (password).' >&2; exit 255;; esac\n{asks}"
    ));
    let pid = std::fs::read_to_string(two.at("pid")).unwrap();
    let killed = Command::new("kill").args(["-KILL", pid.trim()]).status();
    assert!(killed.unwrap().success());
    w.says("asks");
    let s = w.until(|s| s["phase"] == "lost").await;
    assert!(
        s["why"].as_str().unwrap().contains("Permission denied"),
        "{s}"
    );
    let tries = || {
        std::fs::read_to_string(two.at("args"))
            .unwrap()
            .lines()
            .count()
    };
    let before = tries();
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(tries(), before);
    w.post("open", json!({})).await;
    w.answer("yes").await;
    w.answer("it's a $ecret ").await;
    w.until(|s| s["phase"] == "open").await;
    let mut c = Client::connect_under(w.addr, &w.secret).await;
    let opened = c.request(json!({"t": "open", "path": "a b.md"})).await;
    assert_eq!(opened["text"], "one\ntwo\n");
}

/// The application around the window is this computer's: its switcher, which
/// lists the libraries of both and opens one of the other's again; nothing
/// of it goes over.
#[tokio::test(flavor = "multi_thread")]
async fn a_remote_librarys_page_has_this_computers_application() {
    // (what goes over, written down)
    let two = Two::new("tee \"$D/over\" | there");
    let w = Window::new(&two);
    let open = json!({"host": "me@box", "path": "notes", "jump": ""});
    w.post("open", open.clone()).await;
    w.until(|s| s["phase"] == "open").await;
    let mut c = Client::connect_under(w.addr, &w.secret).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "c"}))
        .await;
    for has in ["libraries", "remote", "settings-file", "menus"] {
        assert_eq!(hello[has], true, "{has}");
    }
    // (the application's own keys)
    assert!(
        hello["settings"]["keymap"]
            .to_string()
            .contains("library.switch")
    );
    // no file manager here shows a file of there
    assert!(
        hello["places"]["file-manager"].is_null(),
        "{}",
        hello["places"]
    );
    let said = |what: &str| loop {
        let l = w.said.recv_timeout(Duration::from_secs(20)).unwrap();
        if l == what {
            return;
        }
        assert!(!l.starts_with("switch"), "{l}");
    };
    let listed = c.request(json!({"t": "libraries"})).await;
    let rows = listed["libraries"].as_array().unwrap();
    let row = |i: usize| {
        let r = &rows[i];
        let s = |k: &str| r[k].as_str().unwrap().to_string();
        (s("name"), s("place"), s("kind"), r["current"] == true)
    };
    let far = "ssh://me@box/~/notes".to_string();
    assert_eq!(row(0), ("notes".into(), far.clone(), "remote".into(), true));
    assert_eq!(row(1).0, "Of here");
    let to = rows[1]["token"].clone();
    c.request(json!({"t": "switch", "library": to})).await;
    said("switch /here/Of here");
    c.request(json!({"t": "open-folder", "remote": true})).await;
    said("open-remote");
    c.request(json!({"t": "settings-file"})).await;
    said("settings");
    let done = c.request(json!({"t": "menus", "off": [], "on": []})).await;
    assert_eq!(done["t"], "ok", "{done}");
    said("menus");
    typed(&mut c, "two").await;
    drop(c);
    drop(w);

    // from the list: connected to at once, with nothing chosen again
    let w = Window::with(&two, &["--connect", &far]);
    w.until(|s| s["phase"] == "open").await;
    let mut c = Client::connect_under(w.addr, &w.secret).await;
    let opened = c.request(json!({"t": "open", "path": "a b.md"})).await;
    assert_eq!(opened["text"], "one\ntwo\n");
    drop(c);
    drop(w);
    // refused: the form has where it was to go
    two.ssh("echo 'me@box: Permission denied (password).' >&2; exit 255");
    let w = Window::with(&two, &["--connect", &far]);
    let s = w.until(|s| s["phase"] == "form").await;
    assert_eq!(s["to"], open);
    assert!(s["why"].as_str().unwrap().contains("Permission denied"));
}

/// The library held by a Panda whose connection was lost without a word is
/// waited for, not refused.
#[tokio::test(flavor = "multi_thread")]
async fn a_library_that_is_still_held_there_is_waited_for() {
    let two = Two::new("there");
    let first = two.open(&["ssh://box/~/notes"]);
    let waiting = two.command(&["ssh://box/~/notes"]).spawn().unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    first.child.stop();
    let second = Near::new(waiting);
    let mut c = second.page().await;
    let opened = c.request(json!({"t": "open", "path": "a b.md"})).await;
    assert_eq!(opened["text"], "one\n");
}

// ---- OpenSSH itself ----

/// An `sshd` of the test's own, as this user, on a loopback port.
struct Sshd {
    child: Child,
    port: u16,
}

impl Drop for Sshd {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn keygen(file: &Path) -> String {
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f"])
        .arg(file)
        .status();
    assert!(made.unwrap().success());
    std::fs::read_to_string(file.with_extension("pub"))
        .unwrap()
        .trim()
        .to_string()
}

/// `allowed`: the one line of its `authorized_keys`.
fn sshd(program: &Path, dir: &Path, allowed: &str) -> (Sshd, String) {
    std::fs::create_dir(dir).unwrap();
    let host = keygen(&dir.join("host"));
    std::fs::write(dir.join("allowed"), format!("{allowed}\n")).unwrap();
    let port = free_port();
    let d = dir.display();
    std::fs::write(
        dir.join("config"),
        format!(
            "ListenAddress 127.0.0.1\nPort {port}\nHostKey {d}/host\nPidFile none\n\
             AuthorizedKeysFile {d}/allowed\nStrictModes no\nPasswordAuthentication no\n\
             KbdInteractiveAuthentication no\n"
        ),
    )
    .unwrap();
    let child = Command::new(program)
        .args(["-D", "-E", dir.join("log").to_str().unwrap(), "-f"])
        .arg(dir.join("config"))
        .spawn()
        .unwrap();
    let sshd = Sshd { child, port };
    wait_for("sshd listens", || {
        std::net::TcpStream::connect(("127.0.0.1", port)).is_ok()
    });
    let key = host.rsplit_once(' ').unwrap().0;
    (sshd, format!("[127.0.0.1]:{port} {key}\n"))
}

/// OpenSSH's program of that name, where there is one.
fn openssh(name: &str) -> Option<PathBuf> {
    let found = ["/usr/sbin", "/usr/bin", "/usr/local/sbin"]
        .iter()
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file());
    if found.is_none() {
        // (GitHub's Linux machine has them, and says so)
        let needed = std::env::var_os("PANDA_NEEDS_SSHD").is_some_and(|v| !v.is_empty());
        assert!(!needed, "no {name}");
        eprintln!("not tried: no OpenSSH {name} on this computer");
    }
    found
}

/// Through a jump host that lets the key go to the one computer and nowhere
/// else, to one where the key may start `panda connect` and nothing else:
/// the lines the manual gives.
#[tokio::test(flavor = "multi_thread")]
async fn through_openssh_and_a_jump_host() {
    let (Some(server), Some(client)) = (openssh("sshd"), openssh("ssh")) else {
        return;
    };
    let two = Two::new("exit 1");
    let key = keygen(&two.at("key"));
    let d = two.dir.path().display();
    let (inner, inner_key) = sshd(
        &server,
        &two.at("inner"),
        &format!(
            "restrict,command=\"{PANDA} connect --data {d}/data --settings {d}/none.json\" {key}"
        ),
    );
    let (gate, gate_key) = sshd(
        &server,
        &two.at("gate"),
        &format!(
            "restrict,port-forwarding,permitopen=\"127.0.0.1:{}\" {key}",
            inner.port
        ),
    );
    std::fs::write(two.at("known"), format!("{inner_key}{gate_key}")).unwrap();
    std::fs::write(
        two.at("config"),
        format!(
            "Host *\n IdentityFile {d}/key\n IdentitiesOnly yes\n IdentityAgent none\n \
             UserKnownHostsFile {d}/known\n GlobalKnownHostsFile none\n \
             StrictHostKeyChecking yes\n"
        ),
    )
    .unwrap();
    script(
        &two.at("bin/ssh"),
        &format!("exec {} -F {d}/config \"$@\"", client.display()),
    );
    let url = format!("ssh://127.0.0.1:{}{d}/there/notes", inner.port);
    let jump = format!("127.0.0.1:{}", gate.port);
    let near = two.open(&[&url, "--jump", &jump]);
    let mut c = near.page().await;
    typed(&mut c, "two").await;
    let note = two.at("there/notes/a b.md");
    wait_for("saved", || {
        std::fs::read_to_string(&note).unwrap() == "one\ntwo\n"
    });
    let log = std::fs::read_to_string(two.at("gate/log")).unwrap();
    assert!(!log.contains("refused"), "{log}");

    // how long a key's answer takes, over what the network itself takes
    // (printed: `--nocapture`)
    let mut took = Vec::new();
    for _ in 0..50 {
        let start = Instant::now();
        c.request(json!({"t": "close", "path": ""})).await;
        took.push(start.elapsed());
    }
    took.sort();
    eprintln!("an answer through both: median {:?}", took[25]);

    typed(&mut c, "three").await;
    near.child.stop();
    wait_for("saved at the end", || {
        std::fs::read_to_string(&note).unwrap() == "one\ntwo\nthree\n"
    });
    // a host's key that is not the known one: `ssh`'s refusal, in its words
    std::fs::write(two.at("known"), &gate_key).unwrap();
    let said = two.refused(&[&url, "--jump", &jump]);
    assert!(said.contains("Host key verification failed"), "{said}");

    // the application's window asks what `ssh` itself does: each new host's
    // key, and the key's passphrase for each
    std::fs::remove_file(two.at("known")).unwrap();
    let config = std::fs::read_to_string(two.at("config")).unwrap();
    let config = config.replace("StrictHostKeyChecking yes", "StrictHostKeyChecking ask");
    std::fs::write(two.at("config"), config).unwrap();
    let locked = Command::new("ssh-keygen")
        .args(["-q", "-p", "-P", "", "-N", "a phrase", "-f"])
        .arg(two.at("key"))
        .status();
    assert!(locked.unwrap().success());
    let w = Window::new(&two);
    let open = json!({
        "host": format!("127.0.0.1:{}", inner.port),
        "path": format!("{d}/there/notes"),
        "jump": jump,
    });
    w.post("open", open).await;
    for port in [gate.port, inner.port] {
        let asked = w.answer("yes").await;
        assert!(asked.starts_with("yes: "), "{asked}");
        assert!(asked.contains(&format!("[127.0.0.1]:{port}")), "{asked}");
        let asked = w.answer("a phrase").await;
        assert!(asked.starts_with("secret: Enter passphrase"), "{asked}");
    }
    w.until(|s| s["phase"] == "open").await;
    let mut c = Client::connect_under(w.addr, &w.secret).await;
    let opened = c.request(json!({"t": "open", "path": "a b.md"})).await;
    assert_eq!(opened["text"], "one\ntwo\nthree\n");
}

// ---- Panda's own SSH (the App Store's build and the phone's) ----

#[cfg(feature = "own-ssh")]
#[path = "../../panda-core/src/git/test_sshd.rs"]
mod test_sshd;

#[cfg(feature = "own-ssh")]
mod own_ssh {
    use super::*;
    use test_sshd::{Serve, Sshd};

    /// A computer that runs what it is asked in `two`'s other home folder.
    fn server(two: &Two, log: &str) -> Sshd {
        let s = Sshd::start(two.dir.path(), Vec::new(), &two.at(log));
        let d = two.dir.path().display();
        s.serve(Serve::Script(format!(
            "echo $$ > '{d}/pid'; exec env -i HOME='{d}/there' PATH='{d}/tools:/usr/bin:/bin' sh -c \"exec $last\""
        )));
        s
    }

    fn log(two: &Two, of: &str) -> String {
        std::fs::read_to_string(two.at(of)).unwrap_or_default()
    }

    /// The far end killed.
    fn end(two: &Two) {
        let pid = std::fs::read_to_string(two.at("pid")).unwrap();
        let killed = Command::new("kill").args(["-KILL", pid.trim()]).status();
        assert!(killed.unwrap().success());
    }

    async fn reads(w: &Window, text: &str) {
        let mut c = Client::connect_under(w.addr, &w.secret).await;
        let opened = c.request(json!({"t": "open", "path": "a b.md"})).await;
        assert_eq!(opened["text"], text);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_password_and_a_code_through_a_jump_host() {
        // (no `ssh` is ever started)
        let two = Two::new("exit 1");
        let mut inner = server(&two, "inner.log");
        let gate = server(&two, "gate.log");
        inner.password("it's a $ecret ", Some("123456"));
        gate.password("gate's", None);
        let w = Window::with(&two, &["--own-ssh", "me"]);
        let s = w.state().await;
        assert_eq!(s["own"], true);
        let key = s["key"].as_str().unwrap().to_string();
        assert!(key.starts_with("ssh-ed25519 "), "{s}");
        let open = json!({
            "host": format!("her@127.0.0.1:{}", inner.port),
            "path": "notes",
            "jump": format!("127.0.0.1:{}", gate.port),
        });

        // a new host that is not the one meant: nothing is said to it
        w.post("open", open.clone()).await;
        let print = panda_core::git::hosts::fingerprint(&gate.host_key());
        let s = w.until(|s| !s["asked"].is_null()).await;
        assert_eq!(s["asked"]["kind"], "yes");
        assert!(s["asked"]["text"].as_str().unwrap().contains(&print), "{s}");
        w.answer("no").await;
        let s = w.until(|s| s["phase"] == "form").await;
        assert!(s["why"].as_str().unwrap().contains("not accepted"), "{s}");
        assert!(!log(&two, "gate.log").contains("password"));

        w.post("open", open.clone()).await;
        assert!(w.answer("yes").await.contains(&format!(":{}", gate.port)));
        assert_eq!(w.answer("gate's").await, "secret: me@127.0.0.1’s password:");
        assert!(w.answer("yes").await.contains(&format!(":{}", inner.port)));
        // a wrong password is asked for again; a code is seen as it is typed
        for password in ["wrong", "it's a $ecret "] {
            assert_eq!(
                w.answer(password).await,
                "secret: her@127.0.0.1’s password:"
            );
        }
        assert_eq!(
            w.answer("123456").await,
            "text: (her@127.0.0.1) The code of your device.\nCode:"
        );
        w.until(|s| s["phase"] == "open").await;
        assert!(log(&two, "gate.log").contains(&format!("to 127.0.0.1:{}", inner.port)));
        assert!(
            log(&two, "inner.log")
                .contains("password her wrong\npassword her right\ncode her right\n")
        );
        assert!(!two.at("args").exists(), "no `ssh` was started");
        let mut c = Client::connect_under(w.addr, &w.secret).await;
        typed(&mut c, "two").await;
        let note = two.at("there/notes/a b.md");
        wait_for("saved", || {
            std::fs::read_to_string(&note).unwrap() == "one\ntwo\n"
        });
        let kept = std::fs::read_to_string(two.at("data/remote.json")).unwrap();
        assert!(
            !kept.contains("ecret") && !kept.contains("123456"),
            "{kept}"
        );

        // lost: what it would be asked for, it is not tried with
        inner.stop();
        drop(gate);
        let s = w.until(|s| s["phase"] == "lost").await;
        assert!(s["asked"].is_null(), "{s}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn with_the_key_known_there_nothing_is_asked_again() {
        let two = Two::new("exit 1");
        let gate = server(&two, "gate.log");
        let inner = server(&two, "inner.log");
        let w = Window::with(&two, &["--own-ssh", "me"]);
        // (the line as the page gives it, put where the servers read it)
        let key = w.state().await["key"].as_str().unwrap().to_string();
        std::fs::write(two.at("allowed"), format!("{key}\n")).unwrap();
        gate.allow_file(&two.at("allowed"));
        let open = json!({
            "host": format!("127.0.0.1:{}", inner.port),
            "path": "notes",
            "jump": format!("127.0.0.1:{}", gate.port),
        });
        // a computer that takes keys only, and not this one
        w.post("open", open.clone()).await;
        w.answer("yes").await;
        w.answer("yes").await;
        let s = w.until(|s| s["phase"] == "form").await;
        assert!(
            s["why"].as_str().unwrap().contains("authorized_keys"),
            "{s}"
        );
        inner.allow_file(&two.at("allowed"));
        w.post("open", open.clone()).await;
        w.until(|s| s["phase"] == "open").await;
        reads(&w, "one\n").await;

        // the way there is gone, then back: connected again with no question
        let far = log(&two, "inner.log").matches("auth me").count();
        end(&two);
        wait_for("signed in again", || {
            log(&two, "inner.log").matches("auth me").count() > far
        });
        w.until(|s| s["phase"] == "open").await;
        reads(&w, "one\n").await;

        // another key at its address: refused, whatever is said, until the
        // person has Panda forget the one it knows
        inner.new_host_key();
        end(&two);
        let s = w
            .until(|s| !s["changed"].is_null() || !s["why"].is_null())
            .await;
        assert_eq!(s["phase"], "lost");
        w.post("open", json!({})).await;
        let s = w.until(|s| !s["changed"].is_null()).await;
        assert!(s["why"].as_str().unwrap().contains("reading along"), "{s}");
        assert!(s["asked"].is_null());
        w.post("forget", json!({})).await;
        w.post("open", json!({})).await;
        let print = panda_core::git::hosts::fingerprint(&inner.host_key());
        assert!(w.answer("yes").await.contains(&print));
        w.until(|s| s["phase"] == "open").await;
        reads(&w, "one\n").await;
    }
    /// OpenSSH's own servers, each with the line the manual gives for Panda's
    /// key: to the one computer and nowhere else, `panda connect` and nothing
    /// else.
    #[tokio::test(flavor = "multi_thread")]
    async fn through_openssh_with_pandas_own_key() {
        let Some(program) = openssh("sshd") else {
            return;
        };
        let two = Two::new("exit 1");
        // (not `USER`, which a container may not set)
        let me = Command::new("id").arg("-un").output().unwrap().stdout;
        let me = String::from_utf8(me).unwrap().trim().to_string();
        let w = Window::with(&two, &["--own-ssh", &me]);
        let key = w.state().await["key"].as_str().unwrap().to_string();
        let d = two.dir.path().display();
        let line = format!(
            "restrict,command=\"{PANDA} connect --data {d}/data-there --settings {d}/none.json\" {key}"
        );
        let (inner, _) = sshd(&program, &two.at("inner"), &line);
        let to = format!("127.0.0.1:{}", inner.port);
        let line = format!("restrict,port-forwarding,permitopen=\"{to}\" {key}");
        let (gate, _) = sshd(&program, &two.at("gate"), &line);
        let jump = format!("127.0.0.1:{}", gate.port);
        let open = json!({ "host": to, "path": format!("{d}/there/notes"), "jump": jump });
        w.post("open", open).await;
        for port in [gate.port, inner.port] {
            let asked = w.answer("yes").await;
            assert!(asked.contains(&format!(":{port}")), "{asked}");
        }
        w.until(|s| s["phase"] == "open").await;
        let mut c = Client::connect_under(w.addr, &w.secret).await;
        typed(&mut c, "two").await;
        let note = two.at("there/notes/a b.md");
        wait_for("saved", || {
            std::fs::read_to_string(&note).unwrap() == "one\ntwo\n"
        });
        assert!(!two.at("args").exists(), "no `ssh` was started");

        // a computer the jump host does not let the key go to
        let w = Window::with(&two, &["--own-ssh", &me]);
        let elsewhere = format!("127.0.0.1:{}", free_port());
        let open = json!({ "host": elsewhere, "path": "notes", "jump": jump });
        w.post("open", open).await;
        let s = w.until(|s| !s["why"].is_null()).await;
        assert!(s["asked"].is_null(), "{s}");
        assert_eq!(s["phase"], "form");
    }

    /// What the application of one window hears.
    #[derive(Default)]
    struct Heard(std::sync::Mutex<Vec<&'static str>>);

    impl panda_server::remote::Events for Heard {
        fn is_open(&self, _: &str) -> bool {
            false
        }
        fn opened(&self, _: &str, _: Option<String>) {
            self.0.lock().unwrap().push("opened");
        }
        fn asks(&self) {}
        fn settled(&self) {}
        fn left(&self) {
            self.0.lock().unwrap().push("left");
        }
    }

    /// A phone's: held by the system for a while, its connection dead without
    /// a word and its listening socket gone, then back on the screen.
    #[test]
    fn a_phone_that_slept_finds_out_at_once() {
        use panda_core::git::{key::FileStore, own::Own};
        use std::sync::Arc;
        let two = Two::new("exit 1");
        let inner = server(&two, "inner.log");
        inner.allow_file(&two.at("allowed"));
        let folder = two.at("phone/ssh");
        let store = Arc::new(FileStore::new(&folder));
        let ssh = Arc::new(Own::new(store, &folder, String::new()));
        let key = panda_core::git::key::openssh(&ssh.key().public().unwrap());
        std::fs::write(two.at("allowed"), format!("{key}\n")).unwrap();
        let heard = Arc::new(Heard::default());
        let running = panda_server::shell::start_remote(panda_server::remote::Setup {
            ui: two.at("ui"),
            data: two.at("phone"),
            settings: None,
            path: Box::new(|| None),
            askpass: PathBuf::new(),
            own_ssh: Some(ssh),
            host: None,
            connect: None,
            one_window: true,
            events: heard.clone(),
        })
        .unwrap();
        let (addr, secret) = running.base()["http://".len()..].split_once('/').unwrap();
        let w = Window {
            _child: None,
            addr: addr.parse().unwrap(),
            secret: secret.trim_end_matches('/').to_string(),
            said: std::sync::mpsc::channel().1,
        };
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let within = Duration::from_secs(1);
        // (no connection yet: this end answers all the same)
        assert!(running.is_remote() && running.answers(within));
        runtime.block_on(async {
            // whose folder it is, a phone does not know
            let open = json!({ "host": format!("127.0.0.1:{}", inner.port), "path": "notes" });
            w.post("open", open).await;
            let s = w.until(|s| !s["why"].is_null()).await;
            assert!(s["why"].as_str().unwrap().contains("USER@HOST"), "{s}");
            assert_eq!(s["one-window"], true);
            let open = json!({ "host": format!("me@127.0.0.1:{}", inner.port), "path": "notes" });
            w.post("open", open).await;
            w.answer("yes").await;
            w.until(|s| s["phase"] == "open").await;
            reads(&w, "one\n").await;
        });
        // still there: nothing is made again
        running.returned();
        running.listen_again().unwrap();
        assert!(running.answers(within));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(runtime.block_on(w.state())["phase"], "open");

        // (the far end of now: the one of the next connection writes its own
        // number there, as soon as this one is given up)
        let pid = std::fs::read_to_string(two.at("pid")).unwrap();
        let signal = |name: &str| {
            let sent = Command::new("kill").args([name, pid.trim()]).status();
            assert!(sent.unwrap().success());
        };
        signal("-STOP");
        let since = Instant::now();
        running.returned();
        runtime.block_on(w.until(|s| s["phase"] == "lost"));
        assert!(since.elapsed() < Duration::from_secs(8));
        signal("-KILL");
        runtime.block_on(async {
            w.until(|s| s["phase"] == "open").await;
            reads(&w, "one\n").await;
            w.post("leave", json!({})).await;
        });
        assert_eq!(*heard.0.lock().unwrap(), ["opened", "left"]);
        running.stop();
    }
}

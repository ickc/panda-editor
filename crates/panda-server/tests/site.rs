//! The Site view (DESIGN, "The Site view"): a note of a para site shown as
//! para builds its page, at the protocol's level and its frame's routes;
//! on made-up sites in temporary libraries. Built with the `site` feature,
//! which builds the worker too, or with the server's half alone
//! (`site-view`) and the worker's path in `PANDA_SITE` (Windows on ARM,
//! where the worker is x86_64's).

#![cfg(all(feature = "site-view", not(feature = "site-store")))]

mod common;

use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::test_system::{posix, script};
use common::*;
use panda_server::site::{Opener, Pages, Resource};
use serde_json::{Value, json};

/// A small site of the `para` theme in the library's `blog/`: posts, a
/// page, a static folder (with a script of the site's).
const CONFIG: &str = r#"
[site]
title = "Made up"
theme = "para"

[[collections]]
dir = "posts"

[files]
static = ""
"#;

const NOTE: &str =
    "---\ntitle: A note\n---\n\nSee [the other](other.md) and [a file](../static/f.txt).\n";

fn make_site(library: &Path) {
    let site = library.join("blog");
    for d in ["posts", "static"] {
        std::fs::create_dir_all(site.join(d)).unwrap();
    }
    std::fs::write(site.join("parasite.toml"), CONFIG).unwrap();
    std::fs::write(site.join("posts/note.md"), NOTE).unwrap();
    std::fs::write(
        site.join("posts/other.md"),
        "---\ntitle: Other\n---\n\nOther.\n",
    )
    .unwrap();
    std::fs::write(site.join("static/f.txt"), "F").unwrap();
    std::fs::write(site.join("static/s.js"), "document.title = 'ran';\n").unwrap();
}

/// The worker: Cargo's build of it, or `PANDA_SITE`.
fn worker() -> PathBuf {
    std::env::var_os("PANDA_SITE")
        .or_else(|| option_env!("CARGO_BIN_EXE_panda-site").map(Into::into))
        .map(PathBuf::from)
        .expect("the worker: build with the `site` feature, or name it in PANDA_SITE")
}

/// A server whose sites are opened by the worker.
async fn server() -> Server {
    let s = start().await;
    make_site(s.library.path());
    s.state.sites.set_worker(worker());
    s
}

/// Whether process `pid` runs (Linux: its `/proc` entry, not a zombie).
#[cfg(any(target_os = "linux", windows))]
fn alive(pid: u32) -> bool {
    #[cfg(windows)]
    return !panda_windows::has_ended(pid);
    #[cfg(target_os = "linux")]
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| {
        s.rsplit(')')
            .next()
            .is_some_and(|r| !r.trim_start().starts_with('Z'))
    })
}

/// Waits for `pid` to end.
#[cfg(any(target_os = "linux", windows))]
async fn ends(pid: u32) -> bool {
    let start = Instant::now();
    while alive(pid) && start.elapsed() < PATIENCE {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    !alive(pid)
}

/// The answer's headers, by lower-case name, and its body.
fn parts(answer: &str) -> (Vec<(String, String)>, String) {
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((answer, ""));
    let headers = head
        .lines()
        .skip(1)
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
        .collect();
    (headers, body.to_string())
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|h| h.0 == name).map(|h| h.1.as_str())
}

/// Starts the Site view of `path` (opened first); its answer.
async fn site_on(c: &mut Client, path: &str) -> Value {
    let o = c.request(json!({"t": "open", "path": path})).await;
    assert_eq!(o["t"], "ok", "{o}");
    c.request(json!({"t": "site", "path": path})).await
}

/// The next `site-page` with a page or a failure: not "opening" or
/// "preparing", nor the word that a render still running is slow (a first
/// page on a busy machine can pass [`SITE_TIME`]). One that says the render
/// was stopped is returned.
async fn page(c: &mut Client) -> Value {
    loop {
        let m = c.event("site-page").await;
        let running = m["slow"] == true
            && m["failed"]
                .as_str()
                .is_some_and(|f| f.contains("until it ends"));
        if m.get("opening").is_none() && m.get("preparing").is_none() && !running {
            return m;
        }
    }
}

/// The next [`page`] of the note `path`: one of the note viewed before may
/// still be on its way.
async fn page_of(c: &mut Client, path: &str) -> Value {
    loop {
        let p = page(c).await;
        if p["path"] == path {
            return p;
        }
    }
}

#[tokio::test]
async fn hello_says_so_and_open_finds_the_site() {
    let s = server().await;
    let mut c = Client::connect(&s).await;
    let hello = c
        .request(json!({"t": "hello", "protocol": 0, "client": "x"}))
        .await;
    assert_eq!(hello["site"], true, "{hello}");
    let o = c
        .request(json!({"t": "open", "path": "blog/posts/note.md"}))
        .await;
    assert_eq!(o["site"], "blog", "{o}");
    let o = c.request(json!({"t": "open", "path": "a.md"})).await;
    assert!(o.get("site").is_none(), "{o}");
    // a note in no site, a config: refused, in words
    let a = c.request(json!({"t": "site", "path": "a.md"})).await;
    assert_eq!(a["code"], "site", "{a}");
    let o = c
        .request(json!({"t": "open", "path": "blog/parasite.toml"}))
        .await;
    assert_eq!(o["t"], "ok", "{o}");
    let a = c
        .request(json!({"t": "site", "path": "blog/parasite.toml"}))
        .await;
    assert_eq!(a["code"], "site", "{a}");
    // a link with no view on
    let a = c.request(json!({"t": "site-link", "url": "other/"})).await;
    assert_eq!(a["code"], "site", "{a}");
}

#[tokio::test]
async fn the_page_and_its_frame_in_a_restricted_library() {
    let s = server().await;
    let mut c = Client::connect(&s).await;
    let a = site_on(&mut c, "blog/posts/note.md").await;
    assert_eq!(a["site"], "blog", "{a}");
    let p = page(&mut c).await;
    assert_eq!(p["path"], "blog/posts/note.md");
    let html = p["html"].as_str().unwrap_or_else(|| panic!("{p}"));
    assert!(html.contains("A note"), "{html}");
    // (para's warnings alone: what a restricted library does not run is
    // the page's to say)
    let warnings = p["warnings"].as_array().unwrap();
    assert!(
        !warnings
            .iter()
            .any(|w| w.as_str().unwrap().contains("restricted")),
        "{p}"
    );
    let frame = p["frame"].as_str().unwrap();
    let url = p["url"].as_str().unwrap();
    assert!(
        frame.starts_with("/site/") && frame.len() == "/site/".len() + 33,
        "{frame}"
    );
    // the page, Panda's script first in its head, under the restricted policy
    let (status, answer) = http_get(s.addr, &format!("{frame}{url}"), &[]).await;
    assert_eq!(status, 200, "{answer}");
    let (h, body) = parts(&answer);
    let csp = header(&h, "content-security-policy").unwrap();
    assert!(
        csp.starts_with("sandbox allow-scripts; default-src 'none'"),
        "{csp}"
    );
    let host = s.addr.to_string();
    let own = format!("http://{host}{frame} https://{host}{frame}");
    assert!(csp.contains(&format!("script-src {own} 'sha256-")), "{csp}");
    assert!(
        !csp.contains("unsafe-inline';")
            || !csp
                .split("script-src")
                .nth(1)
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .contains("unsafe"),
        "{csp}"
    );
    assert!(
        !csp.contains("https:;") && !csp.contains("https: "),
        "no other host: {csp}"
    );
    assert!(
        csp.contains("connect-src ") && csp.contains("frame-src 'none'"),
        "{csp}"
    );
    assert!(
        csp.contains("form-action 'none'") && csp.contains("base-uri 'none'"),
        "{csp}"
    );
    assert!(header(&h, "permissions-policy").is_some_and(|p| p.contains("camera=()")));
    assert_eq!(header(&h, "cache-control"), Some("no-store"));
    assert_eq!(header(&h, "referrer-policy"), Some("no-referrer"));
    let head = body.find("<head").unwrap();
    assert!(body[head..].find("<script>").unwrap() < body[head..].find("<title").unwrap());
    // the theme's style sheet: para's bytes; a static file of the site
    for (u, want) in [("assets/para.css", "text/css"), ("f.txt", "text/plain")] {
        let (status, answer) = http_get(s.addr, &format!("{frame}{u}"), &[]).await;
        assert_eq!(status, 200, "{u}: {answer}");
        let (h, _) = parts(&answer);
        assert!(header(&h, "content-type").unwrap().starts_with(want), "{u}");
        assert_eq!(
            header(&h, "cross-origin-resource-policy"),
            Some("cross-origin")
        );
        assert_eq!(header(&h, "access-control-allow-origin"), Some("*"));
    }
    // another page of the site is no file of the frame's: a link opens it
    // (shown in the frame itself, it is the built one's: below)
    let fetched = [("Sec-Fetch-Dest", "empty")];
    let (status, _) = http_get(s.addr, &format!("{frame}other/"), &fetched).await;
    assert_eq!(status, 404);
    let l = c
        .request(json!({"t": "site-link", "url": "other/#x"}))
        .await;
    assert_eq!(l["note"], "blog/posts/other.md", "{l}");
    let l = c.request(json!({"t": "site-link", "url": "f.txt"})).await;
    assert_eq!(l["note"], "", "{l}");
    let l = c.request(json!({"t": "site-link", "url": "../a.md"})).await;
    assert_eq!(l["note"], "", "{l}");
    // every other answer of the server keeps its own policy
    let (_, answer) = http_get(s.addr, "/library/a.md", &[]).await;
    let (h, _) = parts(&answer);
    assert_eq!(
        header(&h, "cross-origin-resource-policy"),
        Some("same-origin")
    );
    // nothing written in the library: no output, no cache
    assert!(!s.library.path().join("blog/output").exists());
    assert!(!s.library.path().join("blog/_site").exists());
    let made: Vec<PathBuf> = files_under(s.library.path())
        .into_iter()
        .filter(|f| f.starts_with("blog"))
        .collect();
    assert_eq!(made.len(), 5, "{made:?}");
}

/// The next `site-built` that is not of a build's start.
async fn built(c: &mut Client) -> Value {
    loop {
        let m = c.event("site-built").await;
        if m.get("building").is_none() {
            return m;
        }
    }
}

const LISTED: &str = r#"
[site]
title = "Made up"
theme = "para"

[[collections]]
dir = "posts"
listed = true

[files]
static = ""

[search]
"#;

/// A post of the listed site, with a date and a tag.
fn post(title: &str) -> String {
    format!("---\ntitle: {title}\ndate: 2026-01-02\ntags: [made]\n---\n\nText of it.\n")
}

/// The whole site is built behind the note's page: a page only the build
/// makes is a link the frame follows, served under the page's own policy;
/// a note saved is in it after the next build; nothing of it is written in
/// the library.
#[tokio::test]
async fn the_whole_site_is_built_behind_the_page() {
    let s = server().await;
    let site = s.library.path().join("blog");
    std::fs::write(site.join("parasite.toml"), LISTED).unwrap();
    std::fs::write(site.join("posts/note.md"), post("First")).unwrap();
    std::fs::write(site.join("posts/other.md"), post("Second")).unwrap();
    s.state
        .sites
        .set_build_limits(Duration::from_millis(100), Duration::from_secs(60));
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    let frame = p["frame"].as_str().unwrap().to_string();
    // (asked for before the build ended: waited for)
    let (status, _) = http_get(
        s.addr,
        &format!("{frame}pagefind/pagefind-entry.json"),
        &[("Sec-Fetch-Dest", "empty")],
    )
    .await;
    assert_eq!(status, 200);
    let b = built(&mut c).await;
    assert!(b.get("failed").is_none(), "{b}");
    assert_eq!(b["changed"], true, "{b}");
    // the front page: a list of the posts, no note's
    let l = c.request(json!({"t": "site-link", "url": ""})).await;
    assert_eq!((&l["note"], &l["page"]), (&json!(""), &json!(true)), "{l}");
    let l = c.request(json!({"t": "site-link", "url": "no/"})).await;
    assert!(l.get("page").is_none() && l["note"] == "", "{l}");
    let dest = [("Sec-Fetch-Dest", "iframe")];
    let (status, answer) = http_get(s.addr, &frame, &dest).await;
    assert_eq!(status, 200, "{answer}");
    let (h, body) = parts(&answer);
    assert!(
        body.contains("First") && body.contains("Second") && !body.contains("Third"),
        "{body}"
    );
    let csp = header(&h, "content-security-policy").unwrap();
    assert!(
        csp.starts_with("sandbox allow-scripts; default-src 'none'") && !csp.contains("wasm"),
        "{csp}"
    );
    assert!(body.contains("panda: \"ready\""), "Panda's script in it");
    // search's scripts are files of the site's output: not run here
    let script = [("Sec-Fetch-Dest", "script")];
    for (u, want) in [("pagefind/pagefind.js", 404), ("assets/para.js", 200)] {
        let (status, _) = http_get(s.addr, &format!("{frame}{u}"), &script).await;
        assert_eq!(status, want, "{u}");
    }
    // a title changed: the list has it once the note is saved
    let at = "---\ntitle: ".len();
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": 0,
        "updates": [{"client": "test", "changes": insert(post("First").len(), at, "Third ")}]}),
    )
    .await;
    let until = Instant::now() + PATIENCE;
    loop {
        let b = built(&mut c).await;
        let (_, answer) = http_get(s.addr, &frame, &dest).await;
        if answer.contains("Third First") {
            assert_eq!(b["changed"], true, "{b}");
            break;
        }
        assert!(Instant::now() < until, "{answer}");
    }
    assert!(!site.join("output").exists());
    let made = files_under(s.library.path());
    let made: Vec<_> = made.iter().filter(|f| f.starts_with("blog")).collect();
    assert_eq!(made.len(), 5, "{made:?}");
}

/// In a trusted library the site's search runs: its scripts are given, and
/// its wasm may be compiled.
#[tokio::test]
async fn a_trusted_sites_search_runs() {
    let s = server().await;
    let site = s.library.path().join("blog");
    std::fs::write(site.join("parasite.toml"), LISTED).unwrap();
    std::fs::write(site.join("posts/other.md"), post("Second")).unwrap();
    let mut c = Client::connect(&s).await;
    c.trust().await;
    site_on(&mut c, "blog/posts/note.md").await;
    let frame = page(&mut c).await["frame"].as_str().unwrap().to_string();
    let b = built(&mut c).await;
    assert!(b.get("failed").is_none(), "{b}");
    let script = [("Sec-Fetch-Dest", "script")];
    let (status, answer) = http_get(s.addr, &format!("{frame}pagefind/pagefind.js"), &script).await;
    assert_eq!(status, 200, "{answer}");
    let (_, answer) = http_get(s.addr, &frame, &[("Sec-Fetch-Dest", "iframe")]).await;
    assert!(answer.contains("'wasm-unsafe-eval'"), "{answer}");
}

/// One page that cannot be built stops no other, and is said.
#[tokio::test]
async fn a_page_that_fails_is_said_and_the_rest_built() {
    let s = server().await;
    let site = s.library.path().join("blog");
    std::fs::write(site.join("parasite.toml"), LISTED).unwrap();
    std::fs::write(
        site.join("posts/bad.md"),
        "---\ntitle: Bad\nbibliography: none.bib\n---\n\nSee @a.\n",
    )
    .unwrap();
    std::fs::write(site.join("posts/other.md"), post("Second")).unwrap();
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let frame = page(&mut c).await["frame"].as_str().unwrap().to_string();
    let b = built(&mut c).await;
    assert!(b["failed"].as_str().unwrap().contains("bad"), "{b}");
    let (status, answer) = http_get(s.addr, &frame, &[("Sec-Fetch-Dest", "iframe")]).await;
    assert_eq!(status, 200);
    assert!(answer.contains("Second"), "{answer}");
}

const BOOK: &str = "blog/posts/book.ipynb";

/// A notebook: its front matter a raw cell of `front`, a Markdown cell of
/// `text`, and a code cell with an output (text, and HTML with a script).
fn notebook(front: &str, text: &str) -> String {
    json!({
        "nbformat": 4, "nbformat_minor": 5, "metadata": {},
        "cells": [
            {"cell_type": "raw", "id": "a", "metadata": {}, "source": format!("---\n{front}\n---")},
            {"cell_type": "markdown", "id": "b", "metadata": {}, "source": text},
            {"cell_type": "code", "id": "c", "metadata": {}, "execution_count": 1,
             "source": "6 * 7", "outputs": [
                {"output_type": "stream", "name": "stdout", "text": "printed by the cell\n"},
                {"output_type": "execute_result", "execution_count": 1, "metadata": {},
                 "data": {"text/plain": "42",
                          "text/html": "<b>forty-two</b><script>document.title='ran'</script>"}}
            ]}
        ]
    })
    .to_string()
}

/// A server with [`BOOK`] in its site, that builds soon after a save.
async fn server_with_book(front: &str, debounce: Duration) -> Server {
    let s = start_with(debounce, None).await;
    make_site(s.library.path());
    let config = CONFIG.replace(
        "dir = \"posts\"",
        "dir = \"posts\"\next = [\".md\", \".ipynb\"]",
    );
    std::fs::write(s.file("blog/parasite.toml"), config).unwrap();
    std::fs::write(s.file(BOOK), notebook(front, "Words of *it*.")).unwrap();
    s.state.sites.set_worker(worker());
    s.state
        .sites
        .set_build_limits(Duration::from_millis(100), Duration::from_secs(60));
    s
}

/// `text` typed at the start of `words` in the open document `path`.
async fn type_before(c: &mut Client, path: &str, words: &str, text: &str) {
    let o = c.request(json!({"t": "open", "path": path})).await;
    let now = o["text"].as_str().unwrap_or_else(|| panic!("{o}"));
    let at = now.find(words).unwrap_or_else(|| panic!("{now}"));
    let change = insert(
        now.encode_utf16().count(),
        now[..at].encode_utf16().count(),
        text,
    );
    let a = c
        .request(json!({"t": "push", "path": path, "version": o["version"],
            "updates": [{"client": "test", "changes": change}]}))
        .await;
    assert_eq!(a["accepted"], true, "{a}");
}

/// The next page with `words` in it.
async fn page_with(c: &mut Client, words: &str) -> Value {
    loop {
        let p = page(c).await;
        if p["html"].as_str().is_some_and(|h| h.contains(words)) {
            return p;
        }
    }
}

/// A notebook's page is the built one, under the library's policy, in a
/// restricted library and a trusted one; a link to it opens it; a view of a
/// note in its place, and back, leaves no page served.
#[tokio::test]
async fn a_notebooks_page_is_the_built_one() {
    let s = server_with_book("title: Book", Duration::from_millis(50)).await;
    let mut c = Client::connect(&s).await;
    let a = site_on(&mut c, BOOK).await;
    assert_eq!(a["site"], "blog", "{a}");
    // the build is said, then the page comes with it
    let b = c.event("site-built").await;
    assert_eq!(b["building"], true, "{b}");
    let p = page(&mut c).await;
    assert_eq!((&p["path"], &p["url"]), (&json!(BOOK), &json!("book/")));
    assert!(p["warnings"].is_array(), "{p}");
    let html = p["html"].as_str().unwrap_or_else(|| panic!("{p}"));
    for w in [
        "<title>Book",
        "<em>it</em>",
        "printed by the cell",
        "forty-two",
    ] {
        assert!(html.contains(w), "{w}: {html}");
    }
    // byte for byte what the build wrote
    let written = files_under(s.data.path())
        .into_iter()
        .find(|f| f.ends_with("output/book/index.html"))
        .unwrap();
    let written = std::fs::read_to_string(s.data.path().join(written)).unwrap();
    assert_eq!(html, written);
    let at = |p: &Value| {
        format!(
            "{}{}",
            p["frame"].as_str().unwrap(),
            p["url"].as_str().unwrap()
        )
    };
    let restricted = at(&p);
    let (status, answer) = http_get(s.addr, &restricted, &[]).await;
    assert_eq!(status, 200, "{answer}");
    let (h, body) = parts(&answer);
    let csp = header(&h, "content-security-policy").unwrap();
    assert!(csp.starts_with("sandbox allow-scripts; default-src 'none'"));
    let scripts = csp
        .split("script-src")
        .nth(1)
        .unwrap()
        .split(';')
        .next()
        .unwrap();
    assert!(
        !scripts.contains("unsafe") && !csp.contains("https:;"),
        "{csp}"
    );
    assert!(body.contains("panda: \"ready\""), "Panda's script in it");
    // a note of the site in its place: the notebook's page is over; and a
    // link of the note's to the notebook names it
    site_on(&mut c, "blog/posts/note.md").await;
    let note = page(&mut c).await;
    assert_eq!(note["path"], "blog/posts/note.md", "{note}");
    assert_eq!(http_get(s.addr, &restricted, &[]).await.0, 404);
    let l = c.request(json!({"t": "site-link", "url": "book/"})).await;
    assert_eq!(l["note"], BOOK, "{l}");
    // and back: at once, the site being built already
    c.request(json!({"t": "site", "path": BOOK})).await;
    let p = page(&mut c).await;
    assert_eq!(
        (&p["path"], p["html"].as_str()),
        (&json!(BOOK), Some(&*written))
    );
    assert_eq!(http_get(s.addr, &at(&note), &[]).await.0, 404);
    // trusted: made again under the other policy
    let restricted = at(&p);
    c.trust().await;
    let p = page_with(&mut c, "forty-two").await;
    assert_eq!(http_get(s.addr, &restricted, &[]).await.0, 404);
    let (_, answer) = http_get(s.addr, &at(&p), &[]).await;
    assert!(answer.contains("'wasm-unsafe-eval'"), "{answer}");
    // nothing left once it ends
    c.request(json!({"t": "site", "path": BOOK, "on": false}))
        .await;
    assert_eq!(http_get(s.addr, &at(&p), &[]).await.0, 404);
    assert_eq!(s.state.sites.live_capabilities(), 0);
}

/// Typing makes no page of a notebook; its save does, and so does another
/// program's.
#[tokio::test]
async fn a_notebooks_page_is_made_again_after_a_save_and_not_for_typing() {
    let s = server_with_book("title: Book", Duration::from_millis(1500)).await;
    let mut c = Client::connect(&s).await;
    site_on(&mut c, BOOK).await;
    page_with(&mut c, "Words of").await;
    built(&mut c).await;
    type_before(&mut c, BOOK, "Words of", "Typed. ").await;
    // everything until the save: nothing of the Site view's
    let site = |m: &Value| m["t"] == "site-page" || m["t"] == "site-built";
    let m = c
        .wait(|m| m["t"] == "saved" && m["version"] != 0 || site(m))
        .await;
    assert_eq!(m["t"], "saved", "{m}");
    assert!(!c.pending.iter().any(site), "{:?}", c.pending);
    let p = page(&mut c).await;
    assert!(p["html"].as_str().unwrap().contains("Typed. Words"), "{p}");
    assert_eq!(p["version"], m["version"]);
    // Jupyter's save, its outputs alone new
    let other = std::fs::read_to_string(s.file(BOOK))
        .unwrap()
        .replace("printed by the cell", "printed again");
    replace_from_outside(&s.file(BOOK), &other);
    page_with(&mut c, "printed again").await;
}

/// A notebook the site does not publish, and one whose page cannot be
/// built, say so; put right, the page comes; broken again, the reason, the
/// last page left to the frame.
#[tokio::test]
async fn a_notebook_without_a_page_says_why() {
    let s = server_with_book("title: Book\ndraft: true", Duration::from_millis(50)).await;
    std::fs::create_dir_all(s.file("blog/work")).unwrap();
    std::fs::write(s.file("blog/work/n.ipynb"), notebook("title: N", "Out.")).unwrap();
    let mut c = Client::connect(&s).await;
    for (path, because) in [
        (BOOK, "it is a draft"),
        ("blog/work/n.ipynb", "parasite.toml leaves it out"),
    ] {
        site_on(&mut c, path).await;
        let p = page_of(&mut c, path).await;
        let why = p["failed"].as_str().unwrap_or_else(|| panic!("{p}"));
        assert!(why.contains("does not publish this notebook"), "{p}");
        assert!(why.contains(because), "{p}");
        let frame = p["frame"].as_str().unwrap();
        let (_, answer) = http_get(s.addr, &format!("{frame}book/"), &[]).await;
        assert!(!answer.contains("forty-two"), "{answer}");
    }
    // published, with front matter that cannot be read: para's words (and
    // the draft, meanwhile, is not said to fail for it)
    std::fs::write(
        s.file("blog/posts/bad.ipynb"),
        notebook("title: [open", "Bad."),
    )
    .unwrap();
    site_on(&mut c, "blog/posts/bad.ipynb").await;
    let p = page_of(&mut c, "blog/posts/bad.ipynb").await;
    assert!(p["failed"].as_str().unwrap().contains("YAML"), "{p}");
    site_on(&mut c, BOOK).await;
    let p = page_of(&mut c, BOOK).await;
    let why = p["failed"].as_str().unwrap();
    assert!(why.starts_with("it is a draft, or"), "{p}");
    site_on(&mut c, "blog/posts/bad.ipynb").await;
    type_before(&mut c, "blog/posts/bad.ipynb", "[open", "'").await;
    type_before(&mut c, "blog/posts/bad.ipynb", "\njupyter:", "'").await;
    let p = page_with(&mut c, "Bad.").await;
    let at = format!(
        "{}{}",
        p["frame"].as_str().unwrap(),
        p["url"].as_str().unwrap()
    );
    type_before(&mut c, "blog/posts/bad.ipynb", "'[open", "[").await;
    let p = page(&mut c).await;
    assert!(p["failed"].as_str().unwrap().contains("YAML"), "{p}");
    assert_eq!(http_get(s.addr, &at, &[]).await.0, 200);
}

/// A build that never ends is stopped, and the notebook's view says so; the
/// config saved, it is built again.
#[tokio::test]
async fn a_notebooks_build_that_is_stopped_is_said() {
    let s = server_with_book("title: Book", Duration::from_millis(50)).await;
    let limits = |time| {
        s.state
            .sites
            .set_build_limits(Duration::from_millis(100), time)
    };
    limits(Duration::ZERO);
    let mut c = Client::connect(&s).await;
    site_on(&mut c, BOOK).await;
    let p = page(&mut c).await;
    assert!(p["failed"].as_str().unwrap().contains("was stopped"), "{p}");
    limits(Duration::from_secs(60));
    type_before(&mut c, "blog/parasite.toml", "\n[site]", "# again").await;
    page_with(&mut c, "forty-two").await;
}

#[tokio::test]
async fn addresses_out_of_the_site_are_refused() {
    let s = server().await;
    // a link out of the site, to a note of the library and to a file
    // outside it
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "S").unwrap();
    {
        test_system::symlink(s.file("a.md"), s.file("blog/static/a.txt"));
        test_system::symlink(
            outside.path().join("secret.txt"),
            s.file("blog/static/s.txt"),
        );
        test_system::symlink(s.library.path(), s.file("blog/static/up"));
    }
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    let frame = p["frame"].as_str().unwrap().to_string();
    let (status, _) = http_get(s.addr, &format!("{frame}f.txt"), &[]).await;
    assert_eq!(status, 200);
    for u in [
        "../../a.md",
        "%2e%2e/%2e%2e/a.md",
        "..%2f..%2fa.md",
        "static/..%2F..%2Fa.md",
        "%2E%2E%5C..%5Ca.md",
        "a.txt",
        "s.txt",
        "up/a.md",
        "up/.panda/library.toml",
        "%00",
        "posts/note.md",
        "parasite.toml",
        "/etc/passwd",
        "%2fetc%2fpasswd",
    ] {
        let (status, answer) = http_get(s.addr, &format!("{frame}{u}"), &[]).await;
        assert_ne!(status, 200, "{u}: {answer}");
        assert!(
            !answer.contains("Some text.") && !answer.ends_with("\r\nS"),
            "{u}"
        );
    }
    // another capability, none at all
    let other = format!("/site/{}/f.txt", "0".repeat(32));
    assert_eq!(http_get(s.addr, &other, &[]).await.0, 404);
    assert_eq!(http_get(s.addr, "/site//f.txt", &[]).await.0, 404);
}

/// A made-up site: its pages from the text as given, each after `slow`
/// if the text says "slow", its files as `files` says.
struct Fake {
    files: Vec<(String, Resource)>,
    slow: Duration,
    opened: Arc<Mutex<u32>>,
}

struct FakeSite {
    files: Vec<(String, Resource)>,
    slow: Duration,
}

impl Opener for Fake {
    fn open(&self, _root: &Path, _trusted: bool, _cache: &Path) -> Result<Arc<dyn Pages>, String> {
        *self.opened.lock().unwrap() += 1;
        let files = self
            .files
            .iter()
            .map(|(u, r)| {
                let r = match r {
                    Resource::Bytes(b) => Resource::Bytes(b.clone()),
                    Resource::File(p) => Resource::File(p.clone()),
                    Resource::Page(p) => Resource::Page(p.clone()),
                };
                (u.clone(), r)
            })
            .collect();
        Ok(Arc::new(FakeSite {
            files,
            slow: self.slow,
        }))
    }
}

impl Pages for FakeSite {
    fn preview(&self, _source: &Path, text: &str) -> Result<Vec<u8>, String> {
        if text.contains("slow") {
            std::thread::sleep(self.slow);
        }
        if text.contains("fail") {
            return Err("para: it failed".into());
        }
        Ok(
            format!("<!DOCTYPE html><html><head><title>t</title></head><body>{text}</body></html>")
                .into_bytes(),
        )
    }

    fn resource(&self, url: &str) -> Option<Resource> {
        self.files
            .iter()
            .find(|f| f.0 == url)
            .map(|(_, r)| match r {
                Resource::Bytes(b) => Resource::Bytes(b.clone()),
                Resource::File(p) => Resource::File(p.clone()),
                Resource::Page(p) => Resource::Page(p.clone()),
            })
    }

    fn page_url(&self, _source: &Path) -> Option<String> {
        Some("posts/note.html".into())
    }

    fn warnings(&self) -> Vec<String> {
        vec!["one thing left out".into()]
    }
}

fn fake(s: &Server, files: Vec<(String, Resource)>, slow: Duration) -> Arc<Mutex<u32>> {
    let opened = Arc::new(Mutex::new(0));
    s.state.sites.set_opener(Arc::new(Fake {
        files,
        slow,
        opened: opened.clone(),
    }));
    opened
}

/// Whatever para says a file is, the frame is given only the site's own
/// files (and the pictures a preview put in its cache) in a restricted
/// library: a link out of the site is not followed. (Fails without the
/// guard in `site.rs`: para's own rule is the first, this the second.)
#[tokio::test]
async fn a_link_out_of_the_site_is_not_served_whatever_para_says() {
    let s = server().await;
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "S").unwrap();
    test_system::symlink(
        outside.path().join("secret.txt"),
        s.file("blog/static/s.txt"),
    );
    test_system::symlink(s.file("a.md"), s.file("blog/static/a.txt"));
    fake(
        &s,
        vec![
            ("s.txt".into(), Resource::File(s.file("blog/static/s.txt"))),
            ("a.txt".into(), Resource::File(s.file("blog/static/a.txt"))),
            (
                "out.txt".into(),
                Resource::File(outside.path().join("secret.txt")),
            ),
            ("lib.md".into(), Resource::File(s.file("a.md"))),
            ("f.txt".into(), Resource::File(s.file("blog/static/f.txt"))),
            ("b.css".into(), Resource::Bytes(Cow::Borrowed(b"p{}"))),
        ],
        Duration::ZERO,
    );
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    assert_eq!(p["warnings"], json!(["one thing left out"]), "{p}");
    let frame = p["frame"].as_str().unwrap().to_string();
    for (u, want) in [
        ("f.txt", 200),
        ("b.css", 200),
        ("s.txt", 404),
        ("a.txt", 404),
        ("out.txt", 404),
        ("lib.md", 404),
    ] {
        let (status, _) = http_get(s.addr, &format!("{frame}{u}"), &[]).await;
        assert_eq!(status, want, "{u}");
    }
}

#[tokio::test]
async fn the_capability_ends_with_the_view() {
    let s = server().await;
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    let at = format!(
        "{}{}",
        p["frame"].as_str().unwrap(),
        p["url"].as_str().unwrap()
    );
    assert_eq!(http_get(s.addr, &at, &[]).await.0, 200);
    // turned off
    let a = c
        .request(json!({"t": "site", "path": "blog/posts/note.md", "on": false}))
        .await;
    assert_eq!(a["t"], "ok");
    assert_eq!(http_get(s.addr, &at, &[]).await.0, 404);
    assert_eq!(s.state.sites.live_capabilities(), 0);
    // another view, then the note closed
    let a = c
        .request(json!({"t": "site", "path": "blog/posts/note.md"}))
        .await;
    assert_eq!(a["t"], "ok");
    let p = page(&mut c).await;
    let at = format!(
        "{}{}",
        p["frame"].as_str().unwrap(),
        p["url"].as_str().unwrap()
    );
    assert_eq!(http_get(s.addr, &at, &[]).await.0, 200);
    c.request(json!({"t": "close", "path": "blog/posts/note.md"}))
        .await;
    assert_eq!(http_get(s.addr, &at, &[]).await.0, 404);
    // another view, then the connection gone
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    let at = format!(
        "{}{}",
        p["frame"].as_str().unwrap(),
        p["url"].as_str().unwrap()
    );
    assert_eq!(http_get(s.addr, &at, &[]).await.0, 200);
    drop(c);
    let start = Instant::now();
    while s.state.sites.live_capabilities() > 0 && start.elapsed() < PATIENCE {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(http_get(s.addr, &at, &[]).await.0, 404);
}

#[tokio::test]
async fn typing_makes_the_page_again_after_a_pause() {
    let s = server().await;
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let first = page(&mut c).await;
    let mut version = first["version"].as_u64().unwrap();
    // five keys 100 ms apart: one page, after the last and a pause
    let len = NOTE.encode_utf16().count();
    let start = Instant::now();
    for (i, ch) in "Hello".chars().enumerate() {
        let a = c
            .request(json!({"t": "push", "path": "blog/posts/note.md", "version": version,
                "updates": [{"client": "test", "changes": insert(len + i, len + i, &ch.to_string())}]}))
            .await;
        assert_eq!(a["accepted"], true, "{a}");
        version += 1;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let p = page(&mut c).await;
    let took = start.elapsed();
    assert_eq!(p["version"].as_u64(), Some(version), "{p}");
    assert!(p["html"].as_str().unwrap().contains("Hello"));
    assert!(took >= Duration::from_millis(400 + 500), "{took:?}");
    // its warnings only with the first page
    assert!(p.get("warnings").is_none(), "{p}");
    // no other page was sent meanwhile
    assert!(!c.pending.iter().any(|m| m["t"] == "site-page"));
}

/// One render at a time per site; the newest text wins and a result
/// overtaken is dropped; a render past the limit is stopped and said, in
/// words (a made-up site, which cannot be killed: its result dropped).
#[tokio::test]
async fn a_slow_page_throttles_itself_and_is_given_up() {
    let s = server().await;
    std::fs::write(s.file("blog/posts/note.md"), "slow 0\n").unwrap();
    fake(&s, vec![], Duration::from_millis(1500));
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    // (opening first)
    let o = c.event("site-page").await;
    assert_eq!(o["opening"], true, "{o}");
    let mut version = 0;
    for i in 0..3 {
        c.request(
            json!({"t": "push", "path": "blog/posts/note.md", "version": version,
            "updates": [{"client": "test", "changes": insert(7 + i, 7 + i, "x")}]}),
        )
        .await;
        version += 1;
        tokio::time::sleep(Duration::from_millis(700)).await;
    }
    // the first render's page (version 0) was overtaken: dropped; the
    // newest text's comes, and no other between
    let p = page(&mut c).await;
    assert_eq!(p["version"].as_u64(), Some(version), "{p}");
    assert!(
        !c.pending
            .iter()
            .any(|m| m["t"] == "site-page" && m.get("opening").is_none())
    );
    // past the limit (not a first page): stopped, said, the last page
    // kept; the render's page, when it ends, never shown
    s.state.sites.set_limits(
        Duration::from_millis(300),
        Duration::from_secs(10),
        Duration::from_secs(60),
    );
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": version,
        "updates": [{"client": "test", "changes": insert(10, 10, "y")}]}),
    )
    .await;
    let p = page(&mut c).await;
    assert_eq!(p["slow"], true, "{p}");
    assert!(p["failed"].as_str().unwrap().contains("stopped"), "{p}");
    // the next text: the site opened again (a new worker), its first page
    // given the longer limit
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": version + 1,
        "updates": [{"client": "test", "changes": insert(11, 11, "z")}]}),
    )
    .await;
    let p = loop {
        let p = page(&mut c).await;
        if p["html"].is_string() {
            break p;
        }
        assert_eq!(p["slow"], true, "{p}");
    };
    assert_eq!(p["version"].as_u64(), Some(version + 2), "{p}");
    assert!(p["html"].as_str().unwrap().contains("yz"), "{p}");
}

#[tokio::test]
async fn a_failure_is_said_and_the_frame_keeps_the_last_page() {
    let s = server().await;
    fake(&s, vec![], Duration::ZERO);
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    let at = format!(
        "{}{}",
        p["frame"].as_str().unwrap(),
        p["url"].as_str().unwrap()
    );
    let len = NOTE.encode_utf16().count();
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": p["version"],
        "updates": [{"client": "test", "changes": insert(len, len, "fail")}]}),
    )
    .await;
    let f = page(&mut c).await;
    assert_eq!(f["failed"], "para: it failed", "{f}");
    let (status, answer) = http_get(s.addr, &at, &[]).await;
    assert_eq!(status, 200);
    assert!(!answer.contains("fail"));
}

/// A made-up site whose render, and whose end, wait to be let go on, so
/// that a change of trust comes between them.
#[derive(Clone, Default)]
struct Held {
    /// The next preview, and the next stop, wait.
    preview: Arc<Gate>,
    stop: Arc<Gate>,
}

#[derive(Default)]
struct Gate {
    armed: std::sync::atomic::AtomicBool,
    entered: std::sync::atomic::AtomicBool,
    go: std::sync::atomic::AtomicBool,
}

impl Gate {
    fn pass(&self) {
        use std::sync::atomic::Ordering::SeqCst;
        if !self.armed.swap(false, SeqCst) {
            return;
        }
        self.entered.store(true, SeqCst);
        // (never for ever: a test that fails must end)
        let start = Instant::now();
        while !self.go.load(SeqCst) && start.elapsed() < Duration::from_secs(8) {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    async fn reached(&self) {
        let start = Instant::now();
        while !self.entered.load(std::sync::atomic::Ordering::SeqCst) {
            assert!(start.elapsed() < Duration::from_secs(8), "never reached");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    fn open(&self) {
        self.go.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Opener for Held {
    fn open(&self, _root: &Path, _trusted: bool, _cache: &Path) -> Result<Arc<dyn Pages>, String> {
        Ok(Arc::new(self.clone()))
    }
}

impl Pages for Held {
    fn preview(&self, _source: &Path, text: &str) -> Result<Vec<u8>, String> {
        self.preview.pass();
        Ok(format!("<!DOCTYPE html><html><body>{text}</body></html>").into_bytes())
    }

    fn resource(&self, _url: &str) -> Option<Resource> {
        None
    }

    fn page_url(&self, _source: &Path) -> Option<String> {
        Some("posts/note.html".into())
    }

    fn warnings(&self) -> Vec<String> {
        Vec::new()
    }

    fn stop(&self) {
        self.stop.pass();
    }
}

/// The policy the page named by `m` is served with.
async fn served_policy(s: &Server, m: &Value) -> Option<String> {
    let at = format!("{}{}", m["frame"].as_str()?, m["url"].as_str()?);
    let (status, answer) = http_get(s.addr, &at, &[]).await;
    (status == 200).then(|| {
        header(&parts(&answer).0, "content-security-policy")
            .unwrap()
            .to_string()
    })
}

/// A render made while the library was trusted, on its way when trust is
/// taken back, does not bring the trusted policy (scripts) back.
#[tokio::test]
async fn a_page_made_before_trust_was_taken_back_is_not_shown() {
    let s = server().await;
    let held = Held::default();
    s.state.sites.set_opener(Arc::new(held.clone()));
    let mut c = Client::connect(&s).await;
    c.trust().await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    let trusted = served_policy(&s, &p).await.expect("a page");
    assert!(trusted.contains("'unsafe-inline' https:;"), "{trusted}");
    // a render under way, held
    held.preview
        .armed
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let len = NOTE.encode_utf16().count();
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": p["version"],
        "updates": [{"client": "test", "changes": insert(len, len, "more")}]}),
    )
    .await;
    held.preview.reached().await;
    // trust taken back: the view is told, and is held as it ends the site,
    // before it asks for the page again
    held.stop
        .armed
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let a = c.request(json!({"t": "trust", "trusted": false})).await;
    assert_eq!(a["t"], "ok", "{a}");
    held.stop.reached().await;
    held.preview.open();
    // (what the render delivers, if anything, is here well within this)
    let early = tokio::time::timeout(Duration::from_millis(700), page(&mut c)).await;
    if let Ok(m) = early {
        let policy = served_policy(&s, &m).await;
        assert!(
            !policy
                .as_ref()
                .is_some_and(|p| p.contains("'unsafe-inline' https:;")),
            "{m} {policy:?}"
        );
    }
    held.stop.open();
    let p = page(&mut c).await;
    let policy = served_policy(&s, &p).await.expect("a page again");
    assert!(!policy.contains("'unsafe-inline' https:;"), "{policy}");
}

/// Trust taken back while the person types, with never a pause long enough
/// for a page: the old frame ends all the same, and the page made then is
/// restricted. (On a slow machine the typing may pause, which only makes
/// this pass.)
#[tokio::test]
async fn trust_taken_back_while_typing_ends_the_frame_at_once() {
    let s = server().await;
    s.state.sites.set_opener(Arc::new(Held::default()));
    let mut c = Client::connect(&s).await;
    c.trust().await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    let old = format!(
        "{}{}",
        p["frame"].as_str().unwrap(),
        p["url"].as_str().unwrap()
    );
    assert_eq!(http_get(s.addr, &old, &[]).await.0, 200);
    let mut other = Client::connect(&s).await;
    let mut len = NOTE.encode_utf16().count();
    let mut version = p["version"].as_u64().unwrap();
    let (mut pushes, mut start) = (0, Instant::now());
    let (mut gone, mut restricted) = (false, None);
    while !(gone && restricted.is_some()) {
        assert!(
            start.elapsed() < Duration::from_secs(8),
            "while typing: old frame gone {gone}, new page {restricted:?}"
        );
        let a = c
            .request(
                json!({"t": "push", "path": "blog/posts/note.md", "version": version,
                "updates": [{"client": "test", "changes": insert(len, len, "a")}]}),
            )
            .await;
        assert_eq!(a["accepted"], true, "{a}");
        (len, version, pushes) = (len + 1, version + 1, pushes + 1);
        if pushes == 3 {
            let a = other.request(json!({"t": "trust", "trusted": false})).await;
            assert_eq!(a["t"], "ok", "{a}");
            start = Instant::now();
        }
        if pushes >= 3 {
            gone = http_get(s.addr, &old, &[]).await.0 == 404;
            restricted = c
                .pending
                .iter()
                .find(|m| {
                    m["t"] == "site-page" && m["html"].is_string() && m["frame"] != p["frame"]
                })
                .cloned();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let m = restricted.unwrap();
    let policy = served_policy(&s, &m).await.expect("the new page");
    assert!(!policy.contains("'unsafe-inline' https:;"), "{policy}");
}

#[tokio::test]
async fn a_change_of_trust_ends_the_capability() {
    let s = server().await;
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    let old = format!(
        "{}{}",
        p["frame"].as_str().unwrap_or_else(|| panic!("{p}")),
        p["url"].as_str().unwrap_or_else(|| panic!("{p}"))
    );
    let mut other = Client::connect(&s).await;
    other.trust().await;
    let p = page(&mut c).await;
    assert!(p["html"].is_string(), "{p}");
    let new = format!(
        "{}{}",
        p["frame"].as_str().unwrap_or_else(|| panic!("{p}")),
        p["url"].as_str().unwrap_or_else(|| panic!("{p}"))
    );
    assert_ne!(new, old);
    assert_eq!(http_get(s.addr, &old, &[]).await.0, 404);
    let (status, answer) = http_get(s.addr, &new, &[]).await;
    assert_eq!(status, 200);
    let (h, _) = parts(&answer);
    let csp = header(&h, "content-security-policy").unwrap();
    assert!(
        csp.contains("script-src") && csp.contains("'unsafe-inline' https:;"),
        "{csp}"
    );
    assert!(csp.starts_with("sandbox allow-scripts;"), "{csp}");
}

/// The bash script `text` as a filter in the site's `f/`: its path in the
/// site.
fn filter(library: &Path, name: &str, text: &str) -> String {
    let at = script(&library.join("blog/f").join(name), text);
    format!("f/{}", at.file_name().unwrap().to_str().unwrap())
}

/// A restricted library runs no filter of the site's; a trusted one runs
/// its external filters.
#[tokio::test]
async fn only_a_trusted_library_runs_the_sites_filters() {
    let s = server().await;
    let mark = tempfile::tempdir().unwrap();
    let ran = mark.path().join("ran");
    std::fs::create_dir(s.file("blog/f")).unwrap();
    let filter = filter(
        s.library.path(),
        "mark",
        &format!("#!/bin/sh\n: > '{}'\nexec cat\n", posix(&ran)),
    );
    std::fs::write(
        s.file("blog/parasite.toml"),
        format!("{CONFIG}\n[read]\nfilters = [{{ external = \"{filter}\" }}]\n"),
    )
    .unwrap();
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    assert!(p["html"].is_string(), "{p}");
    assert!(!ran.exists());
    c.trust().await;
    let p = page(&mut c).await;
    assert!(p["html"].is_string(), "{p}");
    assert!(ran.exists());
}

/// A trusted site's pixi environment (DESIGN, "The Site view", "A site's
/// environment"): the library's `pixi.toml` and a made-up installed
/// environment whose `bin` holds the filter the site names by its name
/// (`envfilter`, on no `PATH` of the test's), which runs `helper` beside it
/// and says `CONDA_PREFIX`. Trusted, the page has the filter's words with
/// no warning; restricted, the environment is not used (the filter is not
/// run at all); an environment not installed is said once, in words, and
/// the filter is then looked for on the worker's own `PATH` (not found:
/// the page's failure).
#[tokio::test]
async fn a_trusted_site_uses_its_pixi_environment() {
    let s = with_environment().await;
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/other.md").await;
    let p = page(&mut c).await;
    // restricted: the filter is left out (para's warning), the environment
    // not looked at
    let html = p["html"].as_str().unwrap();
    assert!(!html.contains("EnvWord"), "{p}");
    assert!(!p.to_string().contains("pixi"), "{p}");
    c.trust().await;
    let p = page(&mut c).await;
    let html = p["html"].as_str().unwrap_or_default();
    assert!(html.contains("EnvWord"), "{p}");
    assert!(p.get("warnings").is_none_or(|w| w == &json!([])), "{p}");

    // not installed: said once, in words, and the filter is not found
    let s = with_environment().await;
    std::fs::remove_file(s.file(".pixi/envs/default/conda-meta/pixi")).unwrap();
    let mut c = Client::connect(&s).await;
    c.trust().await;
    site_on(&mut c, "blog/posts/other.md").await;
    let p = page(&mut c).await;
    let warnings = p["warnings"].to_string();
    assert!(
        warnings.contains("not installed") && warnings.contains("pixi install"),
        "{p}"
    );
    assert!(
        p["failed"]
            .as_str()
            .is_some_and(|f| f.contains("envfilter")),
        "{p}"
    );
}

/// A server of the made-up site whose library has a `pixi.toml` and an
/// installed environment holding `envfilter`, which the site's read names.
async fn with_environment() -> Server {
    let s = server().await;
    std::fs::write(s.file("pixi.toml"), "[workspace]\nname = \"x\"\n").unwrap();
    // (conda's layout: on Windows programs are in the folder itself)
    let bin = match cfg!(windows) {
        true => s.file(".pixi/envs/default"),
        false => s.file(".pixi/envs/default/bin"),
    };
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::create_dir_all(s.file(".pixi/envs/default/conda-meta")).unwrap();
    std::fs::write(s.file(".pixi/envs/default/conda-meta/pixi"), "{}").unwrap();
    let scripts = [
        ("envfilter", "#!/bin/sh\nexec helper\n"),
        (
            "helper",
            "#!/bin/sh\ncase \"$CONDA_PREFIX\" in *[/\\\\].pixi[/\\\\]envs[/\\\\]default) w=EnvWord ;; *) w=NoPrefix ;; esac\n\
             exec sed \"s/\\\"Other\\\"/\\\"$w\\\"/\"\n",
        ),
    ];
    for (name, text) in scripts {
        script(&bin.join(name), text);
    }
    std::fs::write(
        s.file("blog/parasite.toml"),
        format!("{CONFIG}\n[read]\nfilters = [{{ external = \"envfilter\" }}]\n"),
    )
    .unwrap();
    s
}

#[tokio::test]
async fn saving_the_config_opens_the_site_again() {
    let s = server().await;
    let opened = fake(&s, vec![], Duration::ZERO);
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    page(&mut c).await;
    assert_eq!(*opened.lock().unwrap(), 1);
    // a note of the site saved: not opened again
    let len = NOTE.encode_utf16().count();
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": 0,
        "updates": [{"client": "test", "changes": insert(len, len, "x")}]}),
    )
    .await;
    page(&mut c).await;
    c.saved_after(0).await;
    // the config, through the editor
    let o = c
        .request(json!({"t": "open", "path": "blog/parasite.toml"}))
        .await;
    let clen = o["text"].as_str().unwrap().encode_utf16().count();
    let a = c
        .request(
            json!({"t": "push", "path": "blog/parasite.toml", "version": 0,
            "updates": [{"client": "test", "changes": insert(clen, clen, "#")}]}),
        )
        .await;
    assert_eq!(a["accepted"], true, "{a}");
    let p = page(&mut c).await;
    assert_eq!(p["warnings"], json!(["one thing left out"]), "{p}");
    assert_eq!(*opened.lock().unwrap(), 2);
}

/// Under a secret path (the applications' and `panda open`'s), the
/// frame's routes are answered outside it too: its address holds no
/// secret, and grants nothing else.
#[tokio::test]
async fn the_frame_needs_no_secret() {
    let secret = "s".repeat(32);
    let s = start_with_secret("k@x", &secret).await;
    make_site(s.library.path());
    s.state.sites.set_worker(worker());
    let login = [("Tailscale-User-Login", "k@x")];
    let ws = {
        let mut req =
            tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(
                format!("ws://{}/{secret}/ws", s.addr),
            )
            .unwrap();
        req.headers_mut()
            .insert("Origin", format!("http://{}", s.addr).parse().unwrap());
        req.headers_mut()
            .insert("Tailscale-User-Login", "k@x".parse().unwrap());
        tokio_tungstenite::connect_async(req).await.unwrap().0
    };
    let mut c = Client {
        ws,
        next: 1,
        pending: Default::default(),
    };
    c.request(json!({"t": "hello", "protocol": 0, "client": "t"}))
        .await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    let at = format!(
        "{}{}",
        p["frame"].as_str().unwrap(),
        p["url"].as_str().unwrap()
    );
    assert_eq!(http_get(s.addr, &at, &login).await.0, 200);
    assert_eq!(
        http_get(s.addr, &format!("/{secret}{at}"), &login).await.0,
        200
    );
    // nothing else outside the secret path
    for other in ["/library/a.md", "/ws", "/", "/healthz"] {
        assert_eq!(http_get(s.addr, other, &login).await.0, 404, "{other}");
    }
    // and the guard holds there: no Tailscale login, no answer
    assert_eq!(http_get(s.addr, &at, &[]).await.0, 403);
}

/// A trusted site's filter that never ends: its render stopped at the
/// limit, the worker and the filter killed (its process group), and the
/// next text's page made by a new worker. The site's build ends while that
/// filter is stuck (its other page's waits for it), which asks for the page
/// of the same text again: it is not made, or the next text would wait for
/// it to be stopped too.
#[cfg(any(target_os = "linux", windows))]
#[tokio::test]
async fn a_stuck_filter_is_stopped_with_its_worker() {
    let s = server().await;
    let pids = tempfile::tempdir().unwrap();
    std::fs::create_dir(s.file("blog/f")).unwrap();
    // (the process its shell starts; on Windows by the number Windows gives
    // it, once the shell's copy of itself has become it)
    let number = match cfg!(windows) {
        true => "sleep 0.5; cat /proc/$!/winpid",
        false => "echo $!",
    };
    let stuck = filter(
        s.library.path(),
        "stuck",
        &format!(
            "#!/bin/sh\nin=$(cat)\ncase \"$in\" in\n\
             *STUCK*) sleep 60 & {{ {number}; }} > '{0}/filter'; wait;;\n\
             *'\"Other.\"'*) i=0; while [ ! -s '{0}/filter' ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done;;\n\
             esac\nprintf '%s' \"$in\"\n",
            posix(pids.path())
        ),
    );
    std::fs::write(
        s.file("blog/parasite.toml"),
        format!("{CONFIG}\n[read]\nfilters = [{{ external = \"{stuck}\" }}]\n"),
    )
    .unwrap();
    // (time enough for the filter to write its number: Git's bash takes a
    // second or more to start on Windows)
    let limit = |render| {
        let minute = Duration::from_secs(60);
        s.state.sites.set_limits(render, minute, minute);
    };
    limit(Duration::from_secs(60));
    let mut c = Client::connect(&s).await;
    c.trust().await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    assert!(p["html"].is_string(), "{p}");
    limit(Duration::from_secs(if cfg!(windows) { 8 } else { 2 }));
    let worker = s.state.sites.worker_pids();
    assert_eq!(worker.len(), 1);
    let len = NOTE.encode_utf16().count();
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": 0,
        "updates": [{"client": "test", "changes": insert(len, len, "STUCK")}]}),
    )
    .await;
    let p = page(&mut c).await;
    assert_eq!(p["slow"], true, "{p}");
    assert!(p["failed"].as_str().unwrap().contains("stopped"), "{p}");
    assert!(ends(worker[0]).await, "the worker still runs");
    let filter: u32 = std::fs::read_to_string(pids.path().join("filter"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(ends(filter).await, "the filter still runs");
    // the next text: a new worker, a page (however slow the machine is)
    limit(Duration::from_secs(60));
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": 1,
        "updates": [{"client": "test", "changes": [len, [5, "fine"]]}]}),
    )
    .await;
    let p = page(&mut c).await;
    assert!(
        p["html"].as_str().is_some_and(|h| h.contains("fine")),
        "{p}"
    );
    assert_ne!(s.state.sites.worker_pids(), worker);
}

/// What is in `dir` now, whatever goes meanwhile: folders and files.
fn all_in(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        out.push(e.path());
        out.extend(all_in(&e.path()));
    }
    out
}

/// Waits until `done`.
async fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < PATIENCE, "never: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Waits until none of `made` is there; says what is left, and why.
async fn removed(what: &str, made: &[PathBuf]) {
    let start = Instant::now();
    while made.iter().any(|f| f.exists()) {
        if start.elapsed() > PATIENCE {
            let left: Vec<String> = made
                .iter()
                .rev()
                .filter(|f| f.exists())
                .map(|f| {
                    let how = match f.is_dir() {
                        true => std::fs::remove_dir(f),
                        false => std::fs::remove_file(f),
                    };
                    format!("{}: removed now: {how:?}", f.display())
                })
                .collect();
            panic!("{what} not removed:\n{}", left.join("\n"));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A `panda serve` whose system's temporary folder is `temp`.
fn server_with_temp(library: &Path, data: &Path, temp: &Path) -> (Running, std::net::SocketAddr) {
    let temp = temp.to_str().unwrap();
    let env = [("TMPDIR", temp), ("TMP", temp), ("TEMP", temp)];
    spawn_server_env(library, data, 0, &[], &env)
}

/// What a worker writes in the temporary folder (pandoc's copy of the
/// note's text, a filter's own files) is the person's alone, and goes with
/// the worker: with one stopped at the limit under a filter that never
/// ends, and with the server.
#[tokio::test]
async fn a_stopped_worker_leaves_no_temporary_file() {
    let [library, data, temp] = [(); 3].map(|()| tempfile::tempdir().unwrap());
    make_site(library.path());
    std::fs::create_dir(library.path().join("blog/f")).unwrap();
    let stuck = filter(
        library.path(),
        "stuck",
        "#!/bin/sh\nin=$(cat)\nmktemp > /dev/null\n\
         case \"$in\" in *STUCK*) sleep 600;; esac\nprintf '%s' \"$in\"\n",
    );
    std::fs::write(
        library.path().join("blog/parasite.toml"),
        format!("{CONFIG}\n[read]\nfilters = [{{ external = \"{stuck}\" }}]\n"),
    )
    .unwrap();
    let (server, addr) = server_with_temp(library.path(), data.path(), temp.path());
    let mut c = Client::connect_to(addr).await;
    c.trust().await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    assert!(p["html"].is_string(), "{p}");
    let len = NOTE.encode_utf16().count();
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": 0,
        "updates": [{"client": "test", "changes": insert(len, len, "STUCK")}]}),
    )
    .await;
    until("the note's text in the temporary folder", || {
        all_in(temp.path())
            .iter()
            .any(|f| std::fs::read(f).is_ok_and(|t| t.windows(5).any(|w| w == b"STUCK")))
    })
    .await;
    let made = all_in(temp.path());
    #[cfg(unix)]
    for e in std::fs::read_dir(temp.path()).unwrap() {
        use std::os::unix::fs::PermissionsExt;
        let mode = e.unwrap().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
    }
    let p = page(&mut c).await;
    assert!(
        p["failed"].as_str().is_some_and(|f| f.contains("stopped")),
        "{p}"
    );
    // (another worker may run by now, building the site as saved: what is
    // looked for is what the one stopped had)
    removed("the stopped worker's files", &made).await;
    // the server asked to stop: nothing is left once it has ended
    server.stop();
    assert_eq!(all_in(temp.path()), Vec::<PathBuf>::new());
}

/// The same for a restricted library, whose pandoc runs in a sandbox: the
/// worker ended (the library is trusted) while it makes a page, and the
/// server asked to stop while that worker's folder is being removed.
#[tokio::test]
async fn a_restricted_worker_leaves_no_temporary_file() {
    let [library, data, temp] = [(); 3].map(|()| tempfile::tempdir().unwrap());
    make_site(library.path());
    let (server, addr) = server_with_temp(library.path(), data.path(), temp.path());
    let mut c = Client::connect_to(addr).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    assert!(p["html"].is_string(), "{p}");
    // (long enough to be stopped while pandoc reads it)
    let len = NOTE.encode_utf16().count();
    let long = "\nSome *words* of a [long](x.md) note.\n".repeat(20_000);
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": 0,
        "updates": [{"client": "test", "changes": insert(len, len, &long)}]}),
    )
    .await;
    let sandbox = || {
        all_in(temp.path()).into_iter().find(|f| {
            f.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("libpandoc-sandbox-"))
        })
    };
    until("a sandbox's folder", || sandbox().is_some()).await;
    // (enough in it that its removal takes a moment)
    let more = sandbox().unwrap().parent().unwrap().join("more");
    std::fs::create_dir(&more).unwrap();
    for n in 0..1000 {
        std::fs::write(more.join(n.to_string()), "").unwrap();
    }
    c.trust().await;
    server.stop();
    assert_eq!(all_in(temp.path()), Vec::<PathBuf>::new());
}

/// The worker is a process of its own, one for the library's sites: it
/// ends when the trust changes, and when no site of the library has had a
/// view for the idle time.
#[cfg(any(target_os = "linux", windows))]
#[tokio::test]
async fn the_worker_ends_with_trust_and_idleness() {
    let s = server().await;
    s.state.sites.set_limits(
        Duration::from_secs(10),
        Duration::from_secs(120),
        Duration::from_millis(500),
    );
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    page(&mut c).await;
    let first = s.state.sites.worker_pids();
    assert_eq!(first.len(), 1);
    assert_ne!(first[0], std::process::id());
    // trust changed: that worker ends; another, trusted, makes the page
    c.trust().await;
    assert!(ends(first[0]).await, "the restricted worker still runs");
    let p = page(&mut c).await;
    assert!(p["html"].is_string(), "{p}");
    let second = s.state.sites.worker_pids();
    assert_eq!(second.len(), 1);
    // another site of the library: the same worker, as long as a view of
    // either lives
    std::fs::create_dir_all(s.file("journal/posts")).unwrap();
    std::fs::write(s.file("journal/parasite.toml"), CONFIG).unwrap();
    std::fs::write(s.file("journal/posts/day.md"), "# A day\n").unwrap();
    let mut d = Client::connect(&s).await;
    site_on(&mut d, "journal/posts/day.md").await;
    assert!(page(&mut d).await["html"].is_string());
    assert_eq!(s.state.sites.worker_pids(), second);
    d.request(json!({"t": "site", "path": "journal/posts/day.md", "on": false}))
        .await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert!(alive(second[0]));
    // the last view off: the worker stays a while, then ends
    c.request(json!({"t": "site", "path": "blog/posts/note.md", "on": false}))
        .await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(alive(second[0]));
    assert!(ends(second[0]).await, "the idle worker still runs");
    assert!(s.state.sites.worker_pids().is_empty());
    // a view again: a new one
    c.request(json!({"t": "site", "path": "blog/posts/note.md"}))
        .await;
    assert!(page(&mut c).await["html"].is_string());
    assert_eq!(s.state.sites.worker_pids().len(), 1);
}

/// No worker outlives its server: killed (SIGKILL, no chance to end it),
/// the server's end closes the worker's input, and the worker ends (on
/// Windows its job ends it).
#[cfg(any(target_os = "linux", windows))]
#[tokio::test]
async fn no_worker_outlives_its_server() {
    let library = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    // (killed, it cannot remove its worker's temporary folder)
    let temp = tempfile::tempdir().unwrap();
    make_site(library.path());
    let (mut server, addr) = server_with_temp(library.path(), data.path(), temp.path());
    let mut c = Client::connect_to(addr).await;
    c.request(json!({"t": "hello", "protocol": 0, "client": "t"}))
        .await;
    let a = site_on(&mut c, "blog/posts/note.md").await;
    assert_eq!(a["site"], "blog", "{a}");
    assert!(page(&mut c).await["html"].is_string());
    // the server's child named panda-site
    let parent = server.0.id();
    #[cfg(windows)]
    let worker: Vec<u32> = {
        let asked = format!(
            "(Get-CimInstance Win32_Process -Filter \"ParentProcessId={parent} AND \
             Name='panda-site.exe'\").ProcessId"
        );
        let said = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &asked])
            .output()
            .unwrap();
        String::from_utf8_lossy(&said.stdout)
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect()
    };
    #[cfg(target_os = "linux")]
    let worker: Vec<u32> = std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().to_str()?.parse::<u32>().ok())
        .filter(|pid| {
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
            let rest: Vec<&str> = stat
                .rsplit(')')
                .next()
                .unwrap_or("")
                .split_whitespace()
                .collect();
            stat.contains("(panda-site)") && rest.get(1) == Some(&parent.to_string().as_str())
        })
        .collect();
    assert_eq!(worker.len(), 1, "{worker:?}");
    server.kill();
    assert!(ends(worker[0]).await, "the worker outlived its server");
}

/// A restricted site's own files never run as scripts: asked for as one
/// (`Sec-Fetch-Dest`), refused; asked for otherwise, a script's type sent
/// as plain text (with `nosniff`); para's own (`Bytes`) whatever is asked.
/// Trusted, the site's file is a script as it is.
#[tokio::test]
async fn a_restricted_sites_own_scripts_never_run() {
    let s = server().await;
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    let frame = p["frame"].as_str().unwrap().to_string();
    let get = |u: &'static str, dest: &'static str| {
        let (addr, frame) = (s.addr, frame.clone());
        async move {
            let h: Vec<(&str, &str)> = if dest.is_empty() {
                vec![]
            } else {
                vec![("Sec-Fetch-Dest", dest)]
            };
            let (status, answer) = http_get(addr, &format!("{frame}{u}"), &h).await;
            let (h, _) = parts(&answer);
            (
                status,
                header(&h, "content-type").unwrap_or("").to_string(),
                header(&h, "x-content-type-options")
                    .unwrap_or("")
                    .to_string(),
            )
        }
    };
    for dest in [
        "script",
        "worker",
        "sharedworker",
        "serviceworker",
        "audioworklet",
        "paintworklet",
        "xslt",
    ] {
        assert_eq!(get("s.js", dest).await.0, 404, "{dest}");
        assert_eq!(get("f.txt", dest).await.0, 404, "{dest}");
    }
    for dest in ["", "image", "document", "empty"] {
        let (status, kind, nosniff) = get("s.js", dest).await;
        assert_eq!(status, 200, "{dest}");
        assert!(kind.starts_with("text/plain"), "{dest}: {kind}");
        assert_eq!(nosniff, "nosniff");
    }
    // para's own, as a script too
    assert_eq!(get("assets/para.css", "script").await.0, 200);
    // trusted: the site's script as it is
    c.trust().await;
    let p = page(&mut c).await;
    let frame = p["frame"].as_str().unwrap().to_string();
    let (status, answer) = http_get(
        s.addr,
        &format!("{frame}s.js"),
        &[("Sec-Fetch-Dest", "script")],
    )
    .await;
    assert_eq!(status, 200);
    let (h, _) = parts(&answer);
    assert!(header(&h, "content-type").unwrap().contains("javascript"));
}

/// What a trusted site's code writes never lands in a frame: a Lua
/// filter's `print` and `io.stdout`, and an external filter writing to
/// every descriptor it inherited (but its own result's, 1) and reading
/// from each (a while: one is a
/// pipe of libpandoc's own, left open to children and never written). The
/// page is made, and made again (the frames still in step).
#[tokio::test]
async fn a_sites_code_writing_anywhere_breaks_no_frame() {
    let s = server().await;
    std::fs::create_dir(s.file("blog/f")).unwrap();
    std::fs::write(
        s.file("blog/f/loud.lua"),
        "print('PRINTED-BY-LUA')\nio.stdout:write('WRITTEN-BY-LUA')\nio.stdout:flush()\n\
         function Pandoc(d) print('PRINTED-AGAIN') return d end\n",
    )
    .unwrap();
    let loud = filter(
        s.library.path(),
        "loud",
        // (bash: dash, Ubuntu's sh, takes no descriptor past 9 and ends;
        // `printf` the program: a Mac's old bash, writing by its own,
        // keeps the filter's output in descriptor 10 meanwhile)
        "#!/bin/bash\n\
         for fd in 0 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do\n\
         \x20 eval \"/usr/bin/printf 'GARBAGE-FROM-FILTER' >&$fd\" 2>/dev/null\n\
         done\n\
         in=$(cat)\n\
         for fd in 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do\n\
         \x20 eval \"timeout 0.2 head -c 64 <&$fd >/dev/null\" 2>/dev/null\n\
         done\n\
         printf '%s' \"$in\"\n",
    );
    std::fs::write(
        s.file("blog/parasite.toml"),
        format!(
            "{CONFIG}\n[read]\nfilters = [{{ lua = \"f/loud.lua\" }}, {{ external = \"{loud}\" }}]\n"
        ),
    )
    .unwrap();
    let mut c = Client::connect(&s).await;
    c.trust().await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    let html = p["html"].as_str().unwrap_or_else(|| panic!("{p}"));
    assert!(html.contains("A note"), "{html}");
    assert!(!html.contains("GARBAGE") && !html.contains("BY-LUA"));
    let worker = s.state.sites.worker_pids();
    for (version, text) in [(0, "one"), (1, "two")] {
        let len = NOTE.encode_utf16().count() + version * 3;
        c.request(
            json!({"t": "push", "path": "blog/posts/note.md", "version": version,
            "updates": [{"client": "test", "changes": insert(len, len, text)}]}),
        )
        .await;
        let p = page(&mut c).await;
        let html = p["html"].as_str().unwrap_or_else(|| panic!("{p}"));
        assert!(html.contains(text), "{html}");
    }
    // the same worker throughout
    assert_eq!(s.state.sites.worker_pids(), worker);
}

/// A worker that sends what is not a frame is ended, the person told in
/// words; the next text starts another.
#[tokio::test]
async fn a_worker_sending_garbage_is_ended_and_started_again() {
    let s = server().await;
    let dir = tempfile::tempdir().unwrap();
    let once = dir.path().join("once");
    let exe = script(
        &dir.path().join("panda-site"),
        &format!(
            "#!/bin/sh\nif [ -e '{0}' ] || [ \"$1\" = --prepare ]; then exec '{1}' \"$@\"; fi\n\
             printf '%s' \"$TMPDIR\" > '{0}'\n: > \"$TMPDIR/left\"\n\
             printf 'this is not a frame at all'\nexec cat > /dev/null\n",
            posix(&once),
            posix(&worker()),
        ),
    );
    s.state.sites.set_worker(exe);
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let p = page(&mut c).await;
    assert!(
        p["failed"].as_str().is_some_and(|f| f.contains("worker")),
        "{p}"
    );
    // (its temporary folder goes with it; Windows names it otherwise)
    #[cfg(unix)]
    {
        let temp = PathBuf::from(std::fs::read_to_string(&once).unwrap());
        assert!(temp.is_absolute() && temp != std::env::temp_dir());
        until("its temporary folder removed", || !temp.exists()).await;
    }
    let len = NOTE.encode_utf16().count();
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": 0,
        "updates": [{"client": "test", "changes": insert(len, len, "again")}]}),
    )
    .await;
    let p = page(&mut c).await;
    assert!(
        p["html"].as_str().is_some_and(|h| h.contains("again")),
        "{p}"
    );
}

/// A worker that starts a frame and stalls while opening the site is
/// stopped at the limit, in words, not waited for; the next text starts
/// another.
#[tokio::test]
async fn a_worker_stalling_while_opening_is_stopped() {
    let s = server().await;
    let dir = tempfile::tempdir().unwrap();
    let once = dir.path().join("once");
    let exe = script(
        &dir.path().join("panda-site"),
        &format!(
            "#!/bin/sh\nif [ -e '{0}' ] || [ \"$1\" = --prepare ]; then exec '{1}' \"$@\"; fi\n: > '{0}'\n\
             printf '\\000\\000\\000\\020'\nexec sleep 60\n",
            posix(&once),
            posix(&worker()),
        ),
    );
    s.state.sites.set_worker(exe);
    s.state.sites.set_limits(
        Duration::from_millis(300),
        Duration::from_secs(1),
        Duration::from_secs(60),
    );
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let start = Instant::now();
    let p = loop {
        let p = page(&mut c).await;
        if p["failed"].as_str().is_some_and(|f| f.contains("stopped")) {
            break p;
        }
        assert_eq!(p["slow"], true, "{p}");
    };
    assert!(
        cfg!(all(target_os = "macos", target_arch = "x86_64"))
            || start.elapsed() < Duration::from_secs(5),
        "{p}"
    );
    s.state.sites.set_limits(
        Duration::from_secs(10),
        Duration::from_secs(120),
        Duration::from_secs(60),
    );
    let len = NOTE.encode_utf16().count();
    c.request(
        json!({"t": "push", "path": "blog/posts/note.md", "version": 0,
        "updates": [{"client": "test", "changes": insert(len, len, "again")}]}),
    )
    .await;
    let p = page(&mut c).await;
    assert!(
        p["html"].as_str().is_some_and(|h| h.contains("again")),
        "{p}"
    );
}

/// A made-up site whose opener prepares first, once, taking `prepare`
/// (as libpandoc.wasm's compilation does for a restricted library).
struct SlowToPrepare {
    inner: Fake,
    prepare: Duration,
    prepared: Mutex<bool>,
    prepares: Arc<Mutex<u32>>,
}

impl Opener for SlowToPrepare {
    fn prepare(
        &self,
        trusted: bool,
        _limit: Duration,
        preparing: &dyn Fn(Option<u64>),
    ) -> Result<(), String> {
        let mut done = self.prepared.lock().unwrap();
        if trusted || *done {
            return Ok(());
        }
        preparing(None);
        std::thread::sleep(self.prepare);
        *self.prepares.lock().unwrap() += 1;
        *done = true;
        Ok(())
    }

    fn open(&self, root: &Path, trusted: bool, cache: &Path) -> Result<Arc<dyn Pages>, String> {
        self.inner.open(root, trusted, cache)
    }
}

/// A Site view that must be prepared first (a fake slow compile) says so,
/// and its time is not counted in the page's limits: no "slow" while it
/// prepares, the page when it is done; prepared once.
#[tokio::test]
async fn preparing_is_said_and_not_counted_as_slow() {
    let s = server().await;
    let prepares = Arc::new(Mutex::new(0));
    s.state.sites.set_opener(Arc::new(SlowToPrepare {
        inner: Fake {
            files: vec![],
            slow: Duration::ZERO,
            opened: Arc::default(),
        },
        prepare: Duration::from_secs(4),
        prepared: Mutex::new(false),
        prepares: prepares.clone(),
    }));
    s.state.sites.set_limits(
        // (less than the preparing; enough for the page on a slow machine)
        Duration::from_secs(3),
        Duration::from_millis(3500),
        Duration::from_secs(60),
    );
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let m = c.event("site-page").await;
    assert_eq!(m["preparing"], true, "{m}");
    let m = c.event("site-page").await;
    assert_eq!(m["opening"], true, "{m}");
    let p = c.event("site-page").await;
    assert!(p["html"].is_string(), "{p}");
    assert!(p.get("slow").is_none(), "{p}");
    // the next view, the next page: not prepared again
    let a = c
        .request(json!({"t": "site", "path": "blog/posts/note.md", "on": false}))
        .await;
    assert_eq!(a["t"], "ok");
    let a = site_on(&mut c, "blog/posts/other.md").await;
    assert_eq!(a["t"], "ok", "{a}");
    loop {
        let m = c.event("site-page").await;
        assert!(m.get("preparing").is_none(), "{m}");
        if m["html"].is_string() {
            break;
        }
    }
    assert_eq!(*prepares.lock().unwrap(), 1);
}

/// A made-up site whose opener has something to fetch, which fails the
/// first time (as the App Store build's pandoc with no network).
struct FailsOnce {
    inner: Fake,
    /// How many times it was fetched, and why the last failed.
    state: Arc<Mutex<(u32, Option<String>)>>,
}

impl Opener for FailsOnce {
    fn prepare(
        &self,
        _trusted: bool,
        _limit: Duration,
        preparing: &dyn Fn(Option<u64>),
    ) -> Result<(), String> {
        let mut s = self.state.lock().unwrap();
        if s.0 > 1 {
            return Ok(());
        }
        if let Some(why) = &s.1 {
            return Err(why.clone());
        }
        preparing(Some(16_000_000));
        s.0 += 1;
        if s.0 == 1 {
            s.1 = Some("No network.".into());
            return Err("No network.".into());
        }
        Ok(())
    }

    fn failed(&self) -> Option<String> {
        self.state.lock().unwrap().1.clone()
    }

    fn retry(&self) {
        self.state.lock().unwrap().1 = None;
    }

    fn open(&self, root: &Path, trusted: bool, cache: &Path) -> Result<Arc<dyn Pages>, String> {
        self.inner.open(root, trusted, cache)
    }
}

/// What could not be fetched is said, alone and with Retry; typing does not
/// try again, and asking for the Site view again does.
#[tokio::test]
async fn a_failed_fetch_is_tried_again_only_when_asked() {
    let s = server().await;
    let state = Arc::new(Mutex::new((0, None)));
    s.state.sites.set_opener(Arc::new(FailsOnce {
        inner: Fake {
            files: vec![],
            slow: Duration::ZERO,
            opened: Arc::default(),
        },
        state: state.clone(),
    }));
    let mut c = Client::connect(&s).await;
    site_on(&mut c, "blog/posts/note.md").await;
    let m = c.event("site-page").await;
    assert_eq!(
        (&m["preparing"], &m["fetching"]),
        (&json!(true), &json!(16_000_000)),
        "{m}"
    );
    let said = |m: &Value| {
        assert_eq!(m["failed"], "No network.", "{m}");
        assert_eq!(
            (&m["alone"], &m["retry"]),
            (&json!(true), &json!(true)),
            "{m}"
        );
    };
    let m = c.event("site-page").await;
    said(&m);
    let len = NOTE.encode_utf16().count();
    let a = c
        .request(
            json!({"t": "push", "path": "blog/posts/note.md", "version": m["version"],
            "updates": [{"client": "test", "changes": insert(len, len, "x")}]}),
        )
        .await;
    assert_eq!(a["accepted"], true, "{a}");
    said(&c.event("site-page").await);
    assert_eq!(state.lock().unwrap().0, 1);
    let a = c
        .request(json!({"t": "site", "path": "blog/posts/note.md"}))
        .await;
    assert_eq!(a["t"], "ok", "{a}");
    let p = page(&mut c).await;
    assert!(p["html"].is_string(), "{p}");
    assert_eq!(state.lock().unwrap().0, 2);
}

/// The worker's program prepares once (`panda-site --prepare`, here made
/// slow) before a restricted library's first worker: a second view
/// meanwhile, of another site, is told and waits for it, and does not
/// prepare again; neither is told "slow"; each gets its page.
#[tokio::test]
async fn one_prepare_for_the_library_the_second_view_waits() {
    let s = server().await;
    let site2 = s.file("notes");
    std::fs::create_dir_all(&site2).unwrap();
    std::fs::write(site2.join("parasite.toml"), "[site]\ntitle = \"Two\"\n").unwrap();
    std::fs::write(site2.join("n.md"), "---\ntitle: N\n---\n\nN.\n").unwrap();
    let dir = tempfile::tempdir().unwrap();
    let count = dir.path().join("count");
    let exe = script(
        &dir.path().join("panda-site"),
        &format!(
            "#!/bin/sh\nif [ \"$1\" = --prepare ]; then echo x >> '{0}'; echo preparing; \
             sleep 5; fi\nexec '{1}' \"$@\"\n",
            posix(&count),
            posix(&worker()),
        ),
    );
    s.state.sites.set_worker(exe);
    // (the page's limits shorter than preparing, which is not counted;
    // what follows it, the module mapped and the page made, well within,
    // on a busy machine too)
    s.state.sites.set_limits(
        Duration::from_secs(4),
        Duration::from_secs(60),
        Duration::from_secs(60),
    );
    let mut a = Client::connect(&s).await;
    let mut b = Client::connect(&s).await;
    site_on(&mut a, "blog/posts/note.md").await;
    let m = a.event("site-page").await;
    assert_eq!(m["preparing"], true, "{m}");
    site_on(&mut b, "notes/n.md").await;
    let m = b.event("site-page").await;
    assert_eq!(m["preparing"], true, "{m}");
    for c in [&mut a, &mut b] {
        let p = page(c).await;
        assert!(p["html"].is_string(), "{p}");
        assert!(
            !c.pending
                .iter()
                .any(|m| m["t"] == "site-page" && m.get("slow").is_some())
        );
    }
    let lines = std::fs::read_to_string(&count).unwrap();
    assert_eq!(lines.lines().count(), 1, "prepared more than once");
}

/// Preparing that is stopped at its limit is said in words, and no worker is
/// started, at this page or the next: it would compile the same over, in the
/// page's time, and be stopped too.
#[tokio::test]
async fn a_prepare_stopped_is_not_begun_again_by_the_worker() {
    let s = server().await;
    let dir = tempfile::tempdir().unwrap();
    let count = dir.path().join("count");
    let exe = script(
        &dir.path().join("panda-site"),
        &format!(
            "#!/bin/sh\necho \"$1\" >> '{0}'\nif [ \"$1\" = --prepare ]; then echo preparing; \
             sleep 60; fi\nexec '{1}' \"$@\"\n",
            posix(&count),
            posix(&worker()),
        ),
    );
    s.state.sites.set_worker(exe);
    s.state.sites.set_prepare_limit(Duration::from_secs(3));
    let mut c = Client::connect(&s).await;
    for path in ["blog/posts/note.md", "blog/posts/other.md"] {
        site_on(&mut c, path).await;
        let p = page(&mut c).await;
        let why = p["failed"].as_str().unwrap_or_default();
        assert!(why.contains("could not be compiled"), "{p}");
        assert!(why.contains("longer than 3 s"), "{p}");
    }
    let lines = std::fs::read_to_string(&count).unwrap();
    assert_eq!(lines, "--prepare\n");
}

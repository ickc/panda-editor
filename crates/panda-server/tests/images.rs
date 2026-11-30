//! Images pasted or dropped into a note (`POST /attach`; DESIGN, "Images
//! pasted or dropped"): the server decides where an image goes and its
//! name, takes only images of the kinds every browser draws (by their
//! bytes), up to a size, never over anything, never outside the library or
//! under `.panda`, and only from its own page. What it saves is in the
//! history and in the Git export.

mod common;

use std::path::Path;
use std::process::Command;

use common::*;
use panda_core::images::IMAGE_MAX;
use serde_json::Value;

/// A small PNG (its signature and a little after it: the server reads
/// the signature only).
fn png(tag: &str) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    b.extend_from_slice(tag.as_bytes());
    b
}

fn jpeg() -> Vec<u8> {
    b"\xff\xd8\xff\xe0\0\x10JFIF\0".to_vec()
}

/// `/attach?note=…&name=…`, each part encoded.
fn route(note: &str, name: Option<&str>) -> String {
    let enc = |s: &str| {
        s.bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                    char::from(b).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect::<String>()
    };
    match name {
        Some(n) => format!("/attach?note={}&name={}", enc(note), enc(n)),
        None => format!("/attach?note={}", enc(note)),
    }
}

/// Posts `bytes` as the page does (its own origin); the status and the
/// answer's JSON.
async fn attach(s: &Server, note: &str, name: Option<&str>, bytes: &[u8]) -> (u16, Value) {
    let origin = format!("http://{}", s.addr);
    let (status, text) = http_post(
        s.addr,
        &route(note, name),
        &[("Origin", &origin)],
        bytes,
        false,
    )
    .await;
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("");
    (status, serde_json::from_str(body).unwrap_or(Value::Null))
}

/// Every file of the library but `.panda`'s, as paths with `/`.
fn library_files(root: &Path) -> Vec<String> {
    files_under(root)
        .into_iter()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .filter(|p| !p.starts_with(".panda/"))
        .collect()
}

const BEFORE: [&str; 5] = ["a.md", "crlf.md", "img.svg", "latin1.md", "sub/b.md"];

#[tokio::test]
async fn an_image_is_saved_beside_its_note_under_a_free_name() {
    let s = start().await;
    // a pasted image (no name): named by the time, beside the note
    let (status, a) = attach(&s, "a.md", None, &png("1")).await;
    assert_eq!(status, 200, "{a}");
    let path = a["path"].as_str().unwrap().to_string();
    assert!(
        path.starts_with("image-") && path.ends_with(".png") && !path.contains('/'),
        "{path}"
    );
    assert_eq!(std::fs::read(s.file(&path)).unwrap(), png("1"));
    // a dropped file: its name, its extension from its bytes, in the
    // note's folder
    let (status, a) = attach(&s, "sub/b.md", Some("Lemon tart.jpeg"), &jpeg()).await;
    assert_eq!(
        (status, a["path"].as_str()),
        (200, Some("sub/Lemon tart.jpg"))
    );
    // a PNG that says it is a JPEG is a PNG
    let (_, a) = attach(&s, "sub/b.md", Some("photo.jpg"), &png("2")).await;
    assert_eq!(a["path"], "sub/photo.png");
    // never over anything: the next number, and the first is untouched
    let (_, a) = attach(&s, "sub/b.md", Some("photo.png"), &png("3")).await;
    assert_eq!(a["path"], "sub/photo-2.png");
    assert_eq!(std::fs::read(s.file("sub/photo.png")).unwrap(), png("2"));
    // a name that differs only by case is one name on macOS and Windows
    let (_, a) = attach(&s, "sub/b.md", Some("PHOTO.png"), &png("4")).await;
    assert_eq!(a["path"], "sub/PHOTO-3.png");
    // a note is no image
    std::fs::write(s.file("sub/c.png.md"), "x").unwrap();
    let (_, a) = attach(&s, "sub/b.md", Some("c.png.md"), &png("5")).await;
    assert_eq!(a["path"], "sub/c.png.png");
    std::fs::write(s.file("sub/taken.gif"), "not mine").unwrap();
    let (_, a) = attach(&s, "sub/b.md", Some("taken"), b"GIF89a....").await;
    assert_eq!(a["path"], "sub/taken-2.gif");
    assert_eq!(std::fs::read(s.file("sub/taken.gif")).unwrap(), b"not mine");
    let (_, a) = attach(&s, "a.md", Some("w"), b"RIFF\x10\0\0\0WEBPVP8 ").await;
    assert_eq!(a["path"], "w.webp");
}

#[tokio::test]
async fn hostile_names_give_a_name_beside_the_note() {
    let s = start().await;
    for (name, want) in [
        ("../../escape.png", "sub/escape.png"),
        ("/etc/passwd", "sub/passwd.png"),
        ("..\\..\\win.png", "sub/win.png"),
        (".panda/history.sqlite", "sub/history.png"),
        (".hidden.png", "sub/hidden.png"),
        ("a\nb\u{0}c.png", "sub/a-b-c.png"),
        ("what?:*|.png", "sub/what----.png"),
        ("trailing. .png", "sub/trailing.png"),
    ] {
        let (status, a) = attach(&s, "sub/b.md", Some(name), &png(name)).await;
        assert_eq!((status, a["path"].as_str()), (200, Some(want)), "{name:?}");
    }
    // names that leave nothing usable: named by the time
    for name in ["CON.png", "nul", "...", "/", " . "] {
        let (status, a) = attach(&s, "sub/b.md", Some(name), &png(name)).await;
        assert_eq!(status, 200, "{name:?}: {a}");
        assert!(
            a["path"].as_str().unwrap().starts_with("sub/image-"),
            "{name:?}: {a}"
        );
    }
    let long = format!("{}.png", "x".repeat(400));
    let (_, a) = attach(&s, "sub/b.md", Some(&long), &png("long")).await;
    assert_eq!(a["path"], format!("sub/{}.png", "x".repeat(100)));
    // nothing under .panda, nothing outside
    assert!(
        !s.library.path().join(".panda").exists()
            || files_under(&s.library.path().join(".panda"))
                .iter()
                .all(|p| !p.to_string_lossy().ends_with(".png"))
    );
}

#[tokio::test]
async fn only_a_note_of_the_library_takes_an_image() {
    let s = start().await;
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("o.md"), "o").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), s.file("out")).unwrap();
    std::fs::create_dir_all(s.file(".panda")).unwrap();
    std::fs::write(s.file(".panda/n.md"), "n").unwrap();
    for (note, code) in [
        ("../a.md", "bad-name"),
        ("sub/../a.md", "bad-name"),
        ("/a.md", "bad-name"),
        ("sub\\b.md", "outside-library"),
        (".panda/n.md", "bad-name"),
        (".git/x.md", "bad-name"),
        ("missing.md", "not-found"),
        ("A.md", "not-found"),
        ("sub", "not-markdown"),
        ("img.svg", "not-markdown"),
        ("", "bad-name"),
    ] {
        let (status, a) = attach(&s, note, Some("x.png"), &png(note)).await;
        assert!(status >= 400, "{note:?}: {status} {a}");
        assert_eq!(a["code"], code, "{note:?}: {a}");
    }
    #[cfg(unix)]
    {
        let (status, a) = attach(&s, "out/o.md", Some("x.png"), &png("out")).await;
        assert_eq!(
            (status, a["code"].as_str()),
            (403, Some("outside-library")),
            "{a}"
        );
        assert_eq!(files_under(outside.path()), vec![Path::new("o.md")]);
    }
    let (status, _) = http_post(
        s.addr,
        "/attach",
        &[("Origin", &format!("http://{}", s.addr))],
        &png("no note"),
        false,
    )
    .await;
    assert_eq!(status, 400);
    let mut files = library_files(s.library.path());
    files.retain(|f| !f.starts_with("out"));
    assert_eq!(files, BEFORE);
}

#[tokio::test]
async fn only_images_are_taken_by_their_bytes() {
    let s = start().await;
    for (bytes, name, why) in [
        (
            &b"<html><script>alert(1)</script>"[..],
            "page.png",
            "PNG, JPEG, GIF and WebP only",
        ),
        (
            b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>",
            "a.svg",
            "SVG",
        ),
        (b"\xef\xbb\xbf<?xml version='1.0'?><svg/>", "b.png", "SVG"),
        (
            b"\0\0\0\x18ftypheic\0\0\0\0mif1heic",
            "IMG_0001.HEIC",
            "HEIC",
        ),
        (b"%PDF-1.7\n", "doc.pdf", "PNG, JPEG, GIF and WebP only"),
        (b"\x89PNG", "short.png", "PNG, JPEG, GIF and WebP only"),
        (b"MZ\x90\0", "x.exe", "PNG, JPEG, GIF and WebP only"),
        (b"", "empty.png", "empty"),
    ] {
        let (status, a) = attach(&s, "a.md", Some(name), bytes).await;
        assert_eq!(
            (status, a["code"].as_str()),
            (400, Some("bad-request")),
            "{name}: {a}"
        );
        assert!(a["message"].as_str().unwrap().contains(why), "{name}: {a}");
    }
    assert_eq!(library_files(s.library.path()), BEFORE);
}

#[tokio::test]
async fn an_image_over_the_limit_is_refused_and_nothing_is_written() {
    let s = start().await;
    let origin = format!("http://{}", s.addr);
    let mut big = png("big");
    big.resize(IMAGE_MAX + 1, 0);
    // with its length said: refused before it is read
    let (status, text) = http_post(
        s.addr,
        &route("a.md", None),
        &[("Origin", &origin)],
        &big,
        false,
    )
    .await;
    assert_eq!(status, 413, "{text}");
    assert!(
        text.contains("at most") || text.contains("the most"),
        "{text}"
    );
    // in pieces with no length said: refused once the limit is passed
    let (status, text) = http_post(
        s.addr,
        &route("a.md", None),
        &[("Origin", &origin)],
        &big,
        true,
    )
    .await;
    assert_eq!(status, 413, "{text}");
    // the limit itself is taken
    big.truncate(IMAGE_MAX);
    let (status, a) = attach(&s, "a.md", Some("max"), &big).await;
    assert_eq!((status, a["path"].as_str()), (200, Some("max.png")));
    let mut files = library_files(s.library.path());
    files.retain(|f| f != "max.png");
    assert_eq!(files, BEFORE);
}

#[tokio::test]
async fn another_sites_page_cannot_post_an_image() {
    let s = start().await;
    for headers in [
        vec![("Origin", "http://evil.example")],
        vec![("Origin", "null")],
        vec![],
        vec![("Origin", "http://127.0.0.1:1")],
    ] {
        let (status, _) = http_post(
            s.addr,
            &route("a.md", Some("x.png")),
            &headers,
            &png("x"),
            false,
        )
        .await;
        assert_eq!(status, 403, "{headers:?}");
    }
    // only POST: a GET is the interface's (no such file)
    let (status, _) = http_get(s.addr, &route("a.md", None), &[]).await;
    assert_ne!(status, 200);
    assert_eq!(library_files(s.library.path()), BEFORE);
}

#[tokio::test]
async fn an_image_is_in_the_history_and_the_git_export() {
    let s = start().await;
    let bytes = png("exported\0\u{1}binary\n\r");
    let (_, a) = attach(&s, "sub/b.md", Some("shot.png"), &bytes).await;
    assert_eq!(a["path"], "sub/shot.png");
    let out = Command::new(env!("CARGO_BIN_EXE_panda"))
        .arg("export-git")
        .arg(s.library.path())
        .arg("--data")
        .arg(s.data.path())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut want = format!("M 100644 inline sub/shot.png\ndata {}\n", bytes.len()).into_bytes();
    want.extend_from_slice(&bytes);
    assert!(
        out.stdout.windows(want.len()).any(|w| w == want.as_slice()),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Saved sub/shot.png"));
}

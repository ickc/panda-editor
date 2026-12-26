//! A library's environment, on made-up channels and packages.

use panda_plugins::lock::{Index, Lock, offers, resolve};
use panda_plugins::manifest::{Manifest, with, without};
use panda_plugins::package::{self, Kind};
use panda_plugins::store::{Sha, Store};
use serde_json::{Value, json};
use std::io::Write;

const CHANNEL: &str = "https://prefix.dev/pandoc-forge";

/// `(name, version, build number, needs, bears with)`
type P<'a> = (&'a str, &'a str, u64, &'a [&'a str], &'a [&'a str]);

fn index(channel: &str, packages: &[P]) -> Index {
    let entries: serde_json::Map<String, Value> = packages
        .iter()
        .map(|(name, version, number, depends, constrains)| {
            let build = format!("b_{number}");
            let file = format!("{name}-{version}-{build}.conda");
            let sha = Sha::of(file.as_bytes());
            (
                file,
                json!({"name": name, "version": version, "build": build, "build_number": number,
                    "depends": depends, "constrains": constrains, "sha256": sha.as_str(),
                    "size": 1, "subdir": "noarch", "noarch": "generic"}),
            )
        })
        .collect();
    let json = json!({"info": {"subdir": "noarch"}, "packages": {}, "packages.conda": entries,
        "repodata_version": 1});
    Index::read(channel, &serde_json::to_vec(&json).unwrap()).unwrap()
}

fn forge() -> Index {
    index(
        CHANNEL,
        &[
            ("pandoc-api", "1.23", 0, &[], &[]),
            ("pandoc-api", "1.24", 0, &[], &[]),
            ("pandoc-wasm", "3.14", 0, &["pandoc-api 1.23.*"], &[]),
            ("pandoc-wasm", "3.15", 0, &["pandoc-api 1.24.*"], &[]),
            ("list-table", "1.0", 0, &["pandoc-api >=1.23,<1.25"], &[]),
            ("list-table", "1.1", 0, &["pandoc-api >=1.23,<1.25"], &[]),
            (
                "lua-one",
                "2.0",
                0,
                &["pandoc-api >=1.23,<1.25"],
                &["pandoc-wasm >=3.15"],
            ),
            ("old", "1.0", 0, &["pandoc-api 1.23.*"], &[]),
            (
                "in-python",
                "1.0",
                0,
                &["python >=3.11", "pandoc-api 1.24.*"],
                &[],
            ),
            ("no-filter", "1.0", 0, &[], &[]),
        ],
    )
}

fn names(lock: &Lock) -> Vec<String> {
    lock.packages()
        .iter()
        .map(|p| format!("{} {}", p.name, p.version))
        .collect()
}

#[test]
fn resolved_written_and_read_back() {
    let m = Manifest::read(&with(None, "list-table", "*").unwrap()).unwrap();
    let lock = resolve(&m, &[forge()], None, "1.24").unwrap();
    assert_eq!(names(&lock), ["list-table 1.1", "pandoc-api 1.24"]);
    let p = &lock.packages()[0];
    assert_eq!(p.url, format!("{CHANNEL}/noarch/list-table-1.1-b_0.conda"));
    assert_eq!(p.sha, Sha::of(b"list-table-1.1-b_0.conda"));
    lock.agrees(&m, "1.24").unwrap();

    let text = lock.write(&m).unwrap();
    let again = Lock::read(&text).unwrap();
    assert_eq!(again.packages(), lock.packages());
    assert_eq!(again.write(&m).unwrap(), text);
    again.agrees(&m, "1.24").unwrap();
}

#[test]
fn a_new_plugin_leaves_the_others_as_they_are() {
    let one = with(None, "list-table", "1.0").unwrap();
    let before = resolve(&Manifest::read(&one).unwrap(), &[forge()], None, "1.24").unwrap();
    let two = with(
        Some(&with(Some(&one), "list-table", "*").unwrap()),
        "lua-one",
        "*",
    )
    .unwrap();
    let two = Manifest::read(&two).unwrap();
    let kept = resolve(&two, &[forge()], Some(&before), "1.24").unwrap();
    assert_eq!(
        names(&kept),
        ["list-table 1.0", "lua-one 2.0", "pandoc-api 1.24"]
    );
    let raised = resolve(&two, &[forge()], None, "1.24").unwrap();
    assert_eq!(
        names(&raised),
        ["list-table 1.1", "lua-one 2.0", "pandoc-api 1.24"]
    );
}

#[test]
fn all_agree_with_pandas_own_documents() {
    let m = |name| Manifest::read(&with(None, name, "*").unwrap()).unwrap();
    // an older Panda, and one for which there is nothing
    let old = resolve(&m("list-table"), &[forge()], None, "1.23").unwrap();
    assert_eq!(names(&old), ["list-table 1.1", "pandoc-api 1.23"]);
    let e = resolve(&m("old"), &[forge()], None, "1.24").err().unwrap();
    assert!(e.contains("pandoc-api"), "{e}");
    // a lock file made for another
    let e = old.agrees(&m("list-table"), "1.24").unwrap_err();
    assert!(e.contains("version 1.23") && e.contains("1.24"), "{e}");
    // what needs a program, or a Python, cannot be had at all
    let e = resolve(&m("in-python"), &[forge()], None, "1.24")
        .err()
        .unwrap();
    assert!(e.contains("python"), "{e}");
}

#[test]
fn a_lock_file_that_is_not_the_manifests() {
    let one = with(None, "list-table", "1.0").unwrap();
    let read = |t: &str| Manifest::read(t).unwrap();
    let lock = resolve(&read(&one), &[forge()], None, "1.24").unwrap();
    let e = lock
        .agrees(&read(&with(Some(&one), "lua-one", "*").unwrap()), "1.24")
        .unwrap_err();
    assert!(e.contains("lua-one is not in pixi.lock"), "{e}");
    let e = lock
        .agrees(
            &read(&with(Some(&one), "list-table", ">=1.1").unwrap()),
            "1.24",
        )
        .unwrap_err();
    assert!(e.contains("asks for >=1.1"), "{e}");
    // something a package needs taken out by hand
    let lone = index(CHANNEL, &[("list-table", "1.0", 0, &[], &[])]);
    let text = resolve(&read(&one), &[lone], None, "1.24")
        .unwrap()
        .write(&read(&one))
        .unwrap();
    let doctored = text.replace("  size: 1", "  depends:\n  - pandoc-api 1.24.*\n  size: 1");
    assert_ne!(doctored, text);
    let e = Lock::read(&doctored)
        .unwrap()
        .agrees(&read(&one), "1.24")
        .unwrap_err();
    assert!(e.contains("needs pandoc-api"), "{e}");
    // one plugin removed: the rest of the lock file still does
    let none = read(&without(&one, "list-table").unwrap());
    lock.agrees(&none, "1.24").unwrap();
}

#[test]
fn a_lock_file_from_a_stranger() {
    let m = Manifest::read(&with(None, "list-table", "*").unwrap()).unwrap();
    let good = resolve(&m, &[forge()], None, "1.24")
        .unwrap()
        .write(&m)
        .unwrap();
    let sha = Sha::of(b"list-table-1.1-b_0.conda");
    for (what, text) in [
        (
            "http",
            good.replace("https://prefix.dev", "http://prefix.dev"),
        ),
        (
            "no sha256",
            good.replace(&format!("  sha256: {}\n", sha.as_str()), ""),
        ),
        ("another platform", good.replace("wasi-wasm32", "linux-64")),
        ("cut", good[..good.len() / 2].to_string()),
        ("empty", String::new()),
        ("nested", "[".repeat(100_000)),
        ("large", " ".repeat(2 << 20)),
        ("a bomb", {
            let mut t = String::from("a0: &a0 [x, x]\n");
            for i in 1..60 {
                t += &format!("a{i}: &a{i} [*a{p}, *a{p}]\n", p = i - 1);
            }
            t
        }),
    ] {
        assert!(Lock::read(&text).is_err(), "{what}");
    }
}

#[test]
fn what_a_library_can_add() {
    let found = offers(&[CHANNEL.into()], &[forge()], "1.24");
    let found: Vec<_> = found
        .iter()
        .map(|o| format!("{} {}", o.locked.name, o.locked.version))
        .collect();
    assert_eq!(found, ["list-table 1.1", "lua-one 2.0"]);
}

#[test]
fn the_first_channel_that_has_a_package_is_its_channel() {
    let mine = "https://example.org/mine";
    let text = with(None, "list-table", "*").unwrap().replace(
        "[\"https://prefix.dev/pandoc-forge\"]",
        "[\"https://example.org/mine\", \"https://prefix.dev/pandoc-forge\"]",
    );
    let m = Manifest::read(&text).unwrap();
    let own = index(
        mine,
        &[("list-table", "0.9", 0, &["pandoc-api 1.24.*"], &[])],
    );
    let lock = resolve(&m, &[own, forge()], None, "1.24").unwrap();
    assert_eq!(names(&lock), ["list-table 0.9", "pandoc-api 1.24"]);
    assert!(lock.packages()[0].url.starts_with(mine));
}

fn tar_zst(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for (name, bytes) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(bytes.len() as u64);
        h.set_mode(0o644);
        // (set by hand: the crate refuses the names of a hostile package)
        h.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
        h.set_cksum();
        tar.append(&h, *bytes).unwrap();
    }
    ruzstd::encoding::compress_to_vec(
        tar.into_inner().unwrap().as_slice(),
        ruzstd::encoding::CompressionLevel::Fastest,
    )
}

fn conda(files: &[(&str, &[u8])], about: &Value) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let plain =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("metadata.json", plain).unwrap();
    zip.write_all(b"{\"conda_pkg_format_version\": 2}").unwrap();
    zip.start_file("pkg-x-1.0-b_0.tar.zst", plain).unwrap();
    zip.write_all(&tar_zst(files)).unwrap();
    zip.start_file("info-x-1.0-b_0.tar.zst", plain).unwrap();
    let about = serde_json::to_vec(about).unwrap();
    zip.write_all(&tar_zst(&[("info/about.json", &about)]))
        .unwrap();
    zip.finish().unwrap().into_inner()
}

#[test]
fn the_filters_of_a_package() {
    let p = conda(
        &[
            ("share/pandoc/filters/both.lua", b"return {}"),
            ("share/pandoc/filters/both.wasm", b"\0asm1"),
            ("share/pandoc/filters/a.lua", b"-- a"),
            ("share/pandoc/filters/a.preview/x.js", b"no"),
            ("share/pandoc/filters/README", b"no"),
            ("share/pandoc/filters/../../../etc/x.lua", b"no"),
            ("/share/pandoc/filters/root.lua", b"no"),
            ("bin/both", b"no"),
        ],
        &json!({"summary": "Tables\u{7} from lists", "home": "javascript:alert(1)", "license": "MIT"}),
    );
    let found = package::filters(&p).unwrap();
    let said: Vec<_> = found
        .iter()
        .map(|f| (f.name.as_str(), f.kind, f.bytes.as_slice()))
        .collect();
    assert_eq!(
        said,
        [
            ("a", Kind::Lua, b"-- a".as_slice()),
            ("both", Kind::Wasm, b"\0asm1".as_slice())
        ]
    );
    let about = package::about(&p).unwrap();
    assert_eq!(about.summary, "Tables from lists");
    assert_eq!((about.home.as_str(), about.licence.as_str()), ("", "MIT"));
}

#[test]
fn a_package_that_is_none() {
    let no = json!({});
    let fake = conda(&[("share/pandoc/filters/a.wasm", b"MZ")], &no);
    assert!(
        package::filters(&fake)
            .unwrap_err()
            .contains("no WebAssembly")
    );
    assert!(package::filters(b"PK").is_err());
    let good = conda(&[("share/pandoc/filters/a.lua", b"x")], &no);
    for n in (0..good.len()).step_by(7) {
        let mut cut = good.clone();
        cut[n] ^= 0x55;
        // (any answer, but an answer)
        let _ = package::filters(&cut);
        let _ = package::about(&good[..n]);
    }
}

/// By hand, on the real channel's index and package, fetched before:
/// `PLUGINS_INDEX=noarch.json PLUGINS_PACKAGE=x.conda cargo test -p
/// panda-plugins -- --ignored --nocapture`
#[test]
#[ignore = "by hand: wants files of the real channel"]
fn the_real_channel() {
    let read = |v: &str| std::fs::read(std::env::var(v).unwrap()).unwrap();
    let index = Index::read(CHANNEL, &read("PLUGINS_INDEX")).unwrap();
    let start = std::time::Instant::now();
    for o in offers(&[CHANNEL.into()], &[index], "1.24") {
        println!(
            "{} {} {}",
            o.locked.name,
            o.locked.version,
            o.locked.sha.as_str()
        );
    }
    println!("offers: {:?}", start.elapsed());
    let package = read("PLUGINS_PACKAGE");
    let dir = tempfile::tempdir().unwrap();
    let store = Store::new(dir.path());
    let sha = Sha::of(&package);
    store.put(&sha, &package).unwrap();
    let start = std::time::Instant::now();
    for f in package::filters(&store.get(&sha).unwrap()).unwrap() {
        println!("{} {:?} {} bytes", f.name, f.kind, f.bytes.len());
    }
    println!(
        "{:?} in {:?}",
        package::about(&package).unwrap(),
        start.elapsed()
    );
}

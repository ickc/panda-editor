//! pandoc's wasm, fetched once (the `site-store` build; DESIGN, "The Site
//! view in the App Store build"). libpandoc is GPL, which the store's terms
//! do not allow to be distributed through it, so the application does not
//! hold it: the first Site view fetches one file, the conda package
//! [`PANDOC`] of pandoc-forge, whose address, size and SHA-256 are this
//! build's, and keeps the wasm in it in Panda's caches.
//!
//! What fails is said in words and not tried again until the person asks
//! ([`Fetcher::retry`]): not by the next key typed.
//!
//! Nothing in the package is run here: its one file is handed to the engine
//! page, which compiles it in the web view.

use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::hex;
use crate::https::{self, Kind, get};

/// One conda package that holds pandoc's wasm.
#[derive(Clone, Copy, Debug)]
pub struct Package {
    pub url: &'static str,
    /// The package's length, which is said to the person, and the most read.
    pub size: usize,
    pub sha256: &'static str,
    /// The wasm's path in the package, and its own SHA-256.
    pub file: &'static str,
    pub file_sha256: &'static str,
    /// Its name in Panda's caches: [`KEPT`], the version, `.wasm`.
    pub kept: &'static str,
}

/// The libpandoc that parasite is built against (scripts/libpandoc.sh has
/// the same release): the two change together.
pub const PANDOC: Package = Package {
    url: "https://prefix.dev/pandoc-forge/noarch/libpandoc-wasm-0.1.1-pandoc3_15_pandoc_forge_0.conda",
    // TODO: the released package's two, known once it is on the channel.
    // Until then every fetch fails, in words (`the_package_is_pinned`).
    size: 0,
    sha256: "",
    file: "share/libpandoc/libpandoc.wasm",
    file_sha256: "4e3b999ff885c28006dd8f3bfc6ad7a05ecd90f634b6cbefd90b788c0d5f567a",
    kept: "libpandoc-wasm-0.1.1.wasm",
};

/// What the names of the files kept begin with, whatever their version.
const KEPT: &str = "libpandoc-wasm-";

/// The most unpacked of the package's file (62 MB).
const FILE_MAX: u64 = 256 << 20;

/// Panda's caches: `~/Library/Caches/panda` on macOS (in the App Sandbox
/// the container's), else `$XDG_CACHE_HOME/panda` or `~/.cache/panda`.
fn cache_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return home.map(|h| h.join("Library/Caches/panda"));
    }
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".cache")))
        .map(|c| c.join("panda"))
}

/// Fetches a package, once however many ask.
pub struct Fetcher {
    package: Package,
    cache: PathBuf,
    /// Held while the file is checked or fetched: the others wait here.
    work: Mutex<()>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The file kept is the right one (its digest looked at once a
    /// process).
    checked: bool,
    /// Why there is none, until [`Fetcher::retry`].
    failed: Option<String>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Fetcher {
    /// The one of this process, whose windows (each a library, with a
    /// server of its own) fetch [`PANDOC`] once between them; `None` with
    /// no folder for caches.
    pub fn shared() -> Option<Arc<Fetcher>> {
        static SHARED: OnceLock<Option<Arc<Fetcher>>> = OnceLock::new();
        SHARED
            .get_or_init(|| cache_dir().map(|c| Arc::new(Fetcher::new(PANDOC, c))))
            .clone()
    }

    fn new(package: Package, cache: PathBuf) -> Fetcher {
        Fetcher {
            package,
            cache,
            work: Mutex::new(()),
            state: Mutex::default(),
        }
    }

    /// Where the file is kept (whether it is there or not).
    pub fn path(&self) -> PathBuf {
        self.cache.join(self.package.kept)
    }

    /// Why there is no file, if fetching it failed.
    pub fn failed(&self) -> Option<String> {
        lock(&self.state).failed.clone()
    }

    /// The person asks again: what failed may be tried. (Nothing while it
    /// is being fetched: that one's end is the answer.)
    pub fn retry(&self) {
        if let Ok(_work) = self.work.try_lock() {
            lock(&self.state).failed = None;
        }
    }

    /// The file in its place, fetched within `limit` if it is not there or
    /// is not the right one, `fetching` called first with the download's
    /// length. Another caller's fetch is waited for. Call it off the async
    /// threads.
    pub fn ready(&self, limit: Duration, fetching: &dyn Fn(u64)) -> Result<(), String> {
        let known = || {
            let s = lock(&self.state);
            match &s.failed {
                Some(why) => Some(Err(why.clone())),
                None => (s.checked && self.path().is_file()).then_some(Ok(())),
            }
        };
        if let Some(r) = known() {
            return r;
        }
        let size = self.package.size as u64;
        let _work = match self.work.try_lock() {
            Ok(w) => w,
            Err(_) => {
                fetching(size);
                lock(&self.work)
            }
        };
        if let Some(r) = known() {
            return r;
        }
        if !self.kept_is_right() {
            fetching(size);
            let began = std::time::Instant::now();
            if let Err(why) = self.fetch(limit) {
                eprintln!("panda: pandoc's wasm could not be fetched: {why}");
                lock(&self.state).failed = Some(why.clone());
                return Err(why);
            }
            eprintln!(
                "panda: pandoc's wasm fetched into {} in {:.1} s",
                self.path().display(),
                began.elapsed().as_secs_f64()
            );
        }
        self.tidy();
        lock(&self.state).checked = true;
        Ok(())
    }

    /// Whether the file kept is this build's: another build of the same
    /// version, or a file the disk damaged, would otherwise fail at every
    /// start with nothing the person could do. (62 MB read and hashed once
    /// a process: DESIGN has what it costs.)
    fn kept_is_right(&self) -> bool {
        std::fs::read(self.path()).is_ok_and(|b| digest(&b) == self.package.file_sha256)
    }

    fn fetch(&self, limit: Duration) -> Result<(), String> {
        let p = self.package;
        // (a runtime of its own: the server of the window that asked first
        // may end while others wait)
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| said(&e))?;
        let package = runtime
            .block_on(async {
                // (one limit, for its redirects too)
                tokio::time::timeout(limit, get(p.url, None, p.size, Duration::MAX))
                    .await
                    .ok()
            })
            .ok_or_else(|| {
                let minutes = limit.as_secs().div_ceil(60);
                said(&format!(
                    "it took longer than {minutes} minutes, and was stopped"
                ))
            })?
            .map_err(|e| not_got(&e))?;
        if digest(&package) != p.sha256 {
            return Err(said(&WRONG));
        }
        let wasm = unpack(&package, p.file).map_err(|e| said(&e))?;
        drop(package);
        if digest(&wasm) != p.file_sha256 {
            return Err(said(&WRONG));
        }
        let part = self
            .cache
            .join(format!(".{KEPT}{}.part", std::process::id()));
        let written = std::fs::create_dir_all(&self.cache)
            .and_then(|()| {
                let mut f = std::fs::File::create(&part)?;
                f.write_all(&wasm)?;
                f.sync_all()
            })
            .and_then(|()| std::fs::rename(&part, self.path()));
        written.map_err(|e| {
            let _ = std::fs::remove_file(&part);
            not_kept(&e, wasm.len())
        })
    }

    /// Removes the files of other versions, and what a crash left of one
    /// half written.
    fn tidy(&self) {
        let Ok(all) = std::fs::read_dir(&self.cache) else {
            return;
        };
        for f in all.flatten() {
            let name = f.file_name();
            let Some(name) = name.to_str().filter(|n| *n != self.package.kept) else {
                continue;
            };
            let version = name.starts_with(KEPT) && name.ends_with(".wasm");
            let part = (name.strip_prefix('.'))
                .is_some_and(|n| n.starts_with(KEPT) && n.ends_with(".part"));
            if version || part {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

const WRONG: &str = "what came is not the file this Panda was made with, and was thrown away";

/// What the person is told, `why` in it.
fn said(why: &dyn std::fmt::Display) -> String {
    format!("The Site view needs pandoc, which could not be fetched: {why}.")
}

/// Why the download failed, in words.
fn not_got(e: &https::Failed) -> String {
    match e.kind {
        Kind::Unreached => said(&format!(
            "its server could not be reached ({e}). Look whether this computer is connected to the \
             internet"
        )),
        Kind::Refused => said(&format!(
            "its server does not give the file ({e}). If it stays so, a newer Panda may know \
             where it is"
        )),
        Kind::Cut => said(&format!("the download broke off ({e})")),
        Kind::TooLarge => said(&WRONG),
    }
}

/// Why the file (`len` bytes) could not be kept, in words.
fn not_kept(e: &std::io::Error, len: usize) -> String {
    match e.kind() {
        ErrorKind::StorageFull | ErrorKind::QuotaExceeded => format!(
            "The Site view needs pandoc, which was fetched but not kept: the disk is full. It \
             takes {} MB.",
            len.div_ceil(1_000_000)
        ),
        _ => format!(
            "The Site view needs pandoc, which was fetched but could not be written to Panda’s \
             caches: {e}."
        ),
    }
}

fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The file `want` of a `.conda` package.
fn unpack(package: &[u8], want: &str) -> Result<Vec<u8>, String> {
    let bad = |e: &dyn std::fmt::Display| format!("the package: {e}");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(package)).map_err(|e| bad(&e))?;
    let name = zip
        .file_names()
        .filter_map(|n| n.ok())
        .find(|n| n.starts_with("pkg-") && n.ends_with(".tar.zst"))
        .map(String::from)
        .ok_or("the package holds no pkg-*.tar.zst")?;
    let entry = zip.by_name(&name).map_err(|e| bad(&e))?;
    let zst = ruzstd::decoding::StreamingDecoder::new(entry).map_err(|e| bad(&e))?;
    let mut tar = tar::Archive::new(zst);
    for f in tar.entries().map_err(|e| bad(&e))? {
        let f = f.map_err(|e| bad(&e))?;
        let path = f.path().map_err(|e| bad(&e))?.into_owned();
        if path == Path::new(want) {
            let mut out = Vec::new();
            f.take(FILE_MAX)
                .read_to_end(&mut out)
                .map_err(|e| bad(&e))?;
            if !out.starts_with(b"\0asm") {
                return Err(format!("{want} is no wasm module"));
            }
            return Ok(out);
        }
    }
    Err(format!("the package holds no {want}"))
}

#[cfg(test)]
#[path = "../../../panda-plugins/tests/made/mod.rs"]
mod made;

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::{SocketAddr, TcpListener};
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const WASM: &[u8] = b"\0asm\x01\0\0\0 a made-up pandoc";
    const LIMIT: Duration = Duration::from_secs(20);

    fn conda() -> Vec<u8> {
        made::conda(
            &[("share/a", b"a"), (PANDOC.file, WASM)],
            &serde_json::json!({}),
        )
    }

    fn leak(s: String) -> &'static str {
        Box::leak(s.into_boxed_str())
    }

    /// The package `bytes`, given at `at`.
    fn package(at: SocketAddr, bytes: &[u8]) -> Package {
        Package {
            url: leak(format!("http://{at}/p.conda")),
            size: bytes.len(),
            sha256: leak(digest(bytes)),
            file_sha256: leak(digest(WASM)),
            ..PANDOC
        }
    }

    /// Answers every request with `status` and `body`, its length said to
    /// be `length`, after `wait`; how many were asked.
    fn serve(
        listener: TcpListener,
        status: &'static str,
        body: Vec<u8>,
        length: usize,
        wait: Duration,
    ) -> Arc<AtomicUsize> {
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        std::thread::spawn(move || {
            for s in listener.incoming() {
                let mut s = s.unwrap();
                count.fetch_add(1, Ordering::SeqCst);
                let mut lines = BufReader::new(s.try_clone().unwrap()).lines();
                while lines.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
                std::thread::sleep(wait);
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\n\r\n");
                // (one that reads no further closes it)
                let _ = s
                    .write_all(head.as_bytes())
                    .and_then(|()| s.write_all(&body));
            }
        });
        asked
    }

    fn listener() -> (TcpListener, SocketAddr) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap();
        (l, at)
    }

    /// The names in the caches.
    fn names(dir: &Path) -> Vec<String> {
        let mut all: Vec<String> = std::fs::read_dir(dir)
            .map(|d| {
                d.map(|f| f.unwrap().file_name().into_string().unwrap())
                    .collect()
            })
            .unwrap_or_default();
        all.sort();
        all
    }

    /// Fetched once for two that ask at once, each told of it; what older
    /// versions and a crash left is removed, and nothing else; not fetched
    /// by the next process, unless the file is damaged.
    #[test]
    fn the_file_is_fetched_once_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("panda");
        std::fs::create_dir(&cache).unwrap();
        for old in [
            "libpandoc-wasm-0.1.0.wasm",
            ".libpandoc-wasm-77.part",
            "other",
        ] {
            std::fs::write(cache.join(old), "old").unwrap();
        }
        let (l, at) = listener();
        let bytes = conda();
        let p = package(at, &bytes);
        let n = bytes.len();
        let asked = serve(l, "200 OK", bytes, n, Duration::from_millis(300));
        let f = Fetcher::new(p, cache.clone());
        let told = AtomicUsize::new(0);
        std::thread::scope(|s| {
            for _ in 0..2 {
                s.spawn(|| {
                    f.ready(LIMIT, &|size| {
                        assert_eq!(size, n as u64);
                        told.fetch_add(1, Ordering::SeqCst);
                    })
                    .unwrap();
                });
            }
        });
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        assert_eq!(told.load(Ordering::SeqCst), 2);
        assert_eq!(std::fs::read(f.path()).unwrap(), WASM);
        assert_eq!(names(&cache), ["libpandoc-wasm-0.1.1.wasm", "other"]);

        let next = Fetcher::new(p, cache.clone());
        next.ready(LIMIT, &|_| panic!("fetched again")).unwrap();
        std::fs::write(f.path(), "damaged").unwrap();
        Fetcher::new(p, cache).ready(LIMIT, &|_| ()).unwrap();
        assert_eq!(asked.load(Ordering::SeqCst), 2);
        assert_eq!(std::fs::read(f.path()).unwrap(), WASM);
    }

    #[test]
    fn the_package_is_pinned() {
        let p = PANDOC;
        for sha in [p.sha256, p.file_sha256] {
            let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
            assert!(sha.len() == 64 && sha.bytes().all(hex), "{sha:?}");
        }
        assert!(p.size > 10_000_000, "{}", p.size);
    }

    /// The libpandoc fetched is the one the other builds carry.
    #[test]
    fn the_release_is_the_other_builds() {
        let script = include_str!("../../../../scripts/libpandoc.sh");
        let release = (script.lines())
            .find_map(|l| l.strip_prefix("libpandoc_release=v"))
            .unwrap();
        assert_eq!(PANDOC.kept, format!("{KEPT}{release}.wasm"));
        assert!(PANDOC.url.contains(&format!("/{KEPT}{release}-")));
    }

    /// What is not the whole of the right file is not kept, and each is
    /// said for what it is.
    #[test]
    fn what_is_not_the_file_is_refused_in_words() {
        let good = conda();
        let n = good.len();
        let mut other = good.clone();
        other[n / 2] ^= 1;
        let mut longer = good.clone();
        longer.push(0);
        let gone = b"gone".to_vec();
        for (status, body, length, words) in [
            ("200 OK", other, n, "is not the file this Panda"),
            ("200 OK", good[..n / 2].to_vec(), n, "broke off"),
            ("200 OK", longer, n + 1, "is not the file this Panda"),
            ("404 Not Found", gone, 4, "does not give the file"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (l, at) = listener();
            let asked = serve(l, status, body, length, Duration::ZERO);
            let f = Fetcher::new(package(at, &good), dir.path().join("panda"));
            let why = f.ready(LIMIT, &|_| ()).unwrap_err();
            assert!(why.contains(words), "{words}: {why}");
            assert_eq!(f.failed(), Some(why.clone()));
            // (not tried again by itself)
            assert_eq!(f.ready(LIMIT, &|_| panic!("again")), Err(why));
            assert_eq!(asked.load(Ordering::SeqCst), 1);
            assert!(names(&dir.path().join("panda")).is_empty());
        }
    }

    /// A package of the right digest whose wasm is not the one expected.
    #[test]
    fn the_wasm_has_a_digest_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let (l, at) = listener();
        let bytes = conda();
        let p = Package {
            file_sha256: PANDOC.file_sha256,
            ..package(at, &bytes)
        };
        let n = bytes.len();
        serve(l, "200 OK", bytes, n, Duration::ZERO);
        let f = Fetcher::new(p, dir.path().to_path_buf());
        let why = f.ready(LIMIT, &|_| ()).unwrap_err();
        assert!(why.contains("is not the file this Panda"), "{why}");
        assert!(names(dir.path()).is_empty());
    }

    #[test]
    fn no_connection_then_retry() {
        let dir = tempfile::tempdir().unwrap();
        let (l, at) = listener();
        drop(l);
        let bytes = conda();
        let f = Fetcher::new(package(at, &bytes), dir.path().to_path_buf());
        let why = f.ready(LIMIT, &|_| ()).unwrap_err();
        assert!(why.contains("could not be reached"), "{why}");
        let n = bytes.len();
        let asked = serve(
            TcpListener::bind(at).unwrap(),
            "200 OK",
            bytes,
            n,
            Duration::ZERO,
        );
        assert_eq!(f.ready(LIMIT, &|_| ()), Err(why));
        assert_eq!(asked.load(Ordering::SeqCst), 0);
        f.retry();
        assert_eq!(f.ready(LIMIT, &|_| ()), Ok(()));
        assert_eq!(f.failed(), None);
        assert_eq!(std::fs::read(f.path()).unwrap(), WASM);
    }

    #[test]
    fn a_server_that_never_answers_is_given_up() {
        let dir = tempfile::tempdir().unwrap();
        let (l, at) = listener();
        serve(l, "200 OK", Vec::new(), 1, Duration::from_secs(60));
        let f = Fetcher::new(package(at, &conda()), dir.path().to_path_buf());
        let why = f.ready(Duration::from_millis(300), &|_| ()).unwrap_err();
        assert!(why.contains("took longer than"), "{why}");
    }

    #[test]
    fn a_file_that_cannot_be_kept_is_said() {
        let full = not_kept(&ErrorKind::StorageFull.into(), 62_000_001);
        assert!(full.contains("the disk is full. It takes 63 MB"), "{full}");
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("panda");
        std::fs::write(&cache, "a file in the folder’s place").unwrap();
        let (l, at) = listener();
        let bytes = conda();
        let p = package(at, &bytes);
        let n = bytes.len();
        serve(l, "200 OK", bytes, n, Duration::ZERO);
        let why = Fetcher::new(p, cache).ready(LIMIT, &|_| ()).unwrap_err();
        assert!(why.contains("could not be written"), "{why}");
    }

    /// The real one, from the network, and what looking at its digest again
    /// costs: `cargo test --release -p panda-server --features site-store
    /// --lib site::fetch -- --ignored --nocapture`.
    #[test]
    #[ignore = "fetches the real package from the network"]
    fn the_real_package() {
        let dir = tempfile::tempdir().unwrap();
        let f = Fetcher::new(PANDOC, dir.path().to_path_buf());
        let began = std::time::Instant::now();
        f.ready(Duration::from_secs(600), &|size| println!("{size} bytes"))
            .unwrap();
        println!("fetched and kept in {:?}", began.elapsed());
        for _ in 0..3 {
            let began = std::time::Instant::now();
            assert!(f.kept_is_right());
            println!("read and hashed again in {:?}", began.elapsed());
        }
    }
}

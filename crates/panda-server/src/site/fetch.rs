//! pandoc's wasm fetched at run time (the `site-store` build; DESIGN, "The
//! Site view in the App Store build"): **switched off** ([`FETCHED`] is
//! `None`): the store build carries libpandoc.wasm in its bundle for now.
//! To be switched on for pandoc-forge's libpandoc-wasm package once it is
//! published (its name, version and file are not known yet: [`FETCHED`]
//! is the one constant to set), before the store build is
//! ever submitted to the App Store (libpandoc is GPL, which the store's
//! terms do not allow to be distributed through it).
//!
//! What it does (tried while it was on, with pandoc-forge's `pandoc-wasm`,
//! upstream's `pandoc.wasm`, 2026-12-11: 2.3 s for 14.8 MB): the
//! package of [`Package::name`] and [`Package::version`] from its prefix.dev
//! channel, the newest build, checked against the channel's sha256,
//! unpacked (a `.conda` is a zip holding `pkg-*.tar.zst`) into Panda's
//! caches, once. Nothing in the package is run here: its one file is
//! handed to the engine page, which compiles it in the web view.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use http_body_util::{BodyExt, Empty, Limited};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use sha2::{Digest, Sha256};

/// A conda package holding pandoc's wasm, on a prefix.dev channel.
#[derive(Clone, Copy, Debug)]
pub struct Package {
    /// The channel's `noarch` subdirectory, ending in `/`.
    pub channel: &'static str,
    pub name: &'static str,
    /// The pandoc para is built against (libpandoc-rs's pin).
    pub version: &'static str,
    /// The wasm's path in the package.
    pub file: &'static str,
}

/// What the store build fetches when its bundle has no libpandoc.wasm:
/// nothing yet. Once pandoc-forge publishes libpandoc-wasm, this becomes
/// (the names guessed: check them against the channel):
///
/// ```text
/// Some(Package {
///     channel: "https://prefix.dev/pandoc-forge/noarch/",
///     name: "libpandoc-wasm",
///     version: "3.14",
///     file: "share/libpandoc/libpandoc.wasm",
/// })
/// ```
///
/// and the bundle stops carrying libpandoc.wasm (panda-app's
/// `tauri.store.conf.json`, `site.sh stage-store`).
pub const FETCHED: Option<Package> = None;

/// The most read of the channel's index, of the package and of its file
/// (60 MB): bounds against a server sending without end.
const INDEX_MAX: usize = 64 << 20;
const PACKAGE_MAX: usize = 64 << 20;
const FILE_MAX: u64 = 256 << 20;

/// How long one request may take.
const REQUEST_TIME: Duration = Duration::from_secs(120);

/// Panda's caches: `~/Library/Caches/panda` on macOS (in the App Sandbox
/// the container's), else `$XDG_CACHE_HOME/panda` or `~/.cache/panda`.
pub fn cache_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if cfg!(target_os = "macos") {
        return home.map(|h| h.join("Library/Caches/panda"));
    }
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".cache")))
        .map(|c| c.join("panda"))
}

/// Where the fetched file is (whether it is there or not).
pub fn fetched(cache: &Path, p: &Package) -> PathBuf {
    cache.join(format!("{}-{}.wasm", p.name, p.version))
}

/// Fetches `p`'s wasm into `cache` (at [`fetched`]), unless it is there.
pub async fn fetch(cache: &Path, p: Package) -> Result<PathBuf, String> {
    let to = fetched(cache, &p);
    if to.is_file() {
        return Ok(to);
    }
    let index = get(&format!("{}repodata.json", p.channel), INDEX_MAX).await?;
    let index: serde_json::Value =
        serde_json::from_slice(&index).map_err(|e| format!("the channel’s index: {e}"))?;
    let (file, sha) = choose(&index, &p)
        .ok_or_else(|| format!("{} has no {} {}", p.channel, p.name, p.version))?;
    let package = get(&format!("{}{file}", p.channel), PACKAGE_MAX).await?;
    let got = hex(&Sha256::digest(&package));
    if got != sha {
        return Err(format!(
            "{file}: its sha256 is {got}, the channel says {sha}"
        ));
    }
    let wasm = tokio::task::spawn_blocking(move || unpack(&package, p.file))
        .await
        .map_err(|e| e.to_string())??;
    std::fs::create_dir_all(cache).map_err(|e| format!("{}: {e}", cache.display()))?;
    let tmp = cache.join(format!(".{}-{}.part", p.name, std::process::id()));
    std::fs::write(&tmp, &wasm).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &to).map_err(|e| format!("{}: {e}", to.display()))?;
    Ok(to)
}

/// The newest build of `p` in the index: its file name and sha256.
fn choose(index: &serde_json::Value, p: &Package) -> Option<(String, String)> {
    let mut best: Option<(u64, String, String)> = None;
    for key in ["packages.conda", "packages"] {
        let Some(map) = index.get(key).and_then(|m| m.as_object()) else {
            continue;
        };
        for (file, e) in map {
            if e["name"] != p.name || e["version"] != p.version {
                continue;
            }
            let (Some(sha), build) = (
                e["sha256"].as_str(),
                e["build_number"].as_u64().unwrap_or(0),
            ) else {
                continue;
            };
            if !file.ends_with(".conda") || file.contains('/') {
                continue;
            }
            if best.as_ref().is_none_or(|b| build > b.0) {
                best = Some((build, file.clone(), sha.to_lowercase()));
            }
        }
    }
    best.map(|(_, f, s)| (f, s))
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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An https GET, following up to five redirects (to https only), its body
/// up to `max` bytes.
async fn get(url: &str, max: usize) -> Result<Vec<u8>, String> {
    let mut url = url.to_string();
    for _ in 0..6 {
        let uri: hyper::Uri = url.parse().map_err(|_| format!("{url}: not an address"))?;
        if uri.scheme_str() != Some("https") {
            return Err(format!("{url}: not https"));
        }
        let host = uri
            .host()
            .ok_or_else(|| format!("{url}: no host"))?
            .to_string();
        let port = uri.port_u16().unwrap_or(443);
        let once = async {
            let tcp = tokio::net::TcpStream::connect((host.as_str(), port))
                .await
                .map_err(|e| format!("{host}: {e}"))?;
            let tls = native_tls::TlsConnector::builder()
                .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
                .build()
                .map_err(|e| format!("this system’s TLS: {e}"))?;
            let tls = tokio_native_tls::TlsConnector::from(tls)
                .connect(&host, tcp)
                .await
                .map_err(|e| format!("{host}: {e}"))?;
            let (mut sender, conn) =
                hyper::client::conn::http1::handshake::<_, Empty<Bytes>>(TokioIo::new(tls))
                    .await
                    .map_err(|e| format!("{host}: {e}"))?;
            tokio::spawn(async move {
                let _ = conn.await;
            });
            let path = uri.path_and_query().map_or("/", |p| p.as_str());
            let req = hyper::Request::get(path)
                .header(hyper::header::HOST, &host)
                .header(hyper::header::USER_AGENT, "Panda")
                .body(Empty::new())
                .map_err(|e| e.to_string())?;
            let res = sender
                .send_request(req)
                .await
                .map_err(|e| format!("{host}: {e}"))?;
            let status = res.status();
            if status.is_redirection() {
                let to = res
                    .headers()
                    .get(hyper::header::LOCATION)
                    .and_then(|l| l.to_str().ok())
                    .ok_or_else(|| format!("{url}: a redirect without an address"))?;
                return Ok(Err(to.to_string()));
            }
            if !status.is_success() {
                return Err(format!("{url}: {status}"));
            }
            let body = Limited::new(res.into_body(), max)
                .collect()
                .await
                .map_err(|e| format!("{url}: {e}"))?;
            Ok(Ok(body.to_bytes().to_vec()))
        };
        match tokio::time::timeout(REQUEST_TIME, once).await {
            Err(_) => return Err(format!("{url}: no answer in {} s", REQUEST_TIME.as_secs())),
            Ok(Err(e)) => return Err(e),
            Ok(Ok(Ok(body))) => return Ok(body),
            Ok(Ok(Err(to))) => {
                url = match to.starts_with('/') {
                    true => format!("https://{host}{to}"),
                    false => to,
                };
            }
        }
    }
    Err("too many redirects".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The package this was tried with while it was on (2026-12-11).
    const TRIED: Package = Package {
        channel: "https://prefix.dev/pandoc-forge/noarch/",
        name: "pandoc-wasm",
        version: "3.14",
        file: "share/pandoc-wasm/pandoc.wasm",
    };

    #[test]
    fn the_newest_build_of_the_version() {
        let index = serde_json::json!({"packages.conda": {
            "pandoc-wasm-3.14-pandoc_forge_0.conda": {"name": "pandoc-wasm", "version": "3.14", "build_number": 0, "sha256": "AA"},
            "pandoc-wasm-3.14-pandoc_forge_1.conda": {"name": "pandoc-wasm", "version": "3.14", "build_number": 1, "sha256": "BB"},
            "pandoc-wasm-3.13-pandoc_forge_9.conda": {"name": "pandoc-wasm", "version": "3.13", "build_number": 9, "sha256": "CC"},
            "../x.conda": {"name": "pandoc-wasm", "version": "3.14", "build_number": 7, "sha256": "DD"},
        }});
        assert_eq!(
            choose(&index, &TRIED),
            Some(("pandoc-wasm-3.14-pandoc_forge_1.conda".into(), "bb".into()))
        );
    }
}

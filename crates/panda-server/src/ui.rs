//! The interface's files, as a phone over a slow connection should get
//! them: compressed (gzip, once per file, kept in memory), with an `ETag`
//! so that a page reloaded gets a short "not modified", and the built
//! files, whose names carry a hash of their content (`assets/`), kept by
//! the browser for good. `index.html`, `preview.html` and every other file
//! without a hash in its name are checked each time (`no-cache`).

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use axum::body::Bytes;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

/// What was read of each file, by path, until its size or time changes
/// (a new build).
#[derive(Default)]
pub struct Cache(Mutex<HashMap<PathBuf, Arc<Cached>>>);

pub struct Cached {
    stamp: (u64, Option<SystemTime>),
    etag: String,
    raw: Bytes,
    gzip: Option<Bytes>,
}

/// Text compresses well; images and fonts are compressed already.
fn compressible(content_type: &str) -> bool {
    content_type.starts_with("text/")
        || content_type.starts_with("application/json")
        || content_type == "application/wasm"
        || content_type.starts_with("image/svg")
}

fn read(path: &Path, content_type: &str) -> std::io::Result<Cached> {
    let meta = std::fs::metadata(path)?;
    let raw = std::fs::read(path)?;
    let digest = panda_core::history::hash(&raw);
    let etag = format!(
        "\"{}\"",
        digest[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let gzip = (compressible(content_type) && raw.len() >= 1024)
        .then(|| {
            let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
            z.write_all(&raw).ok()?;
            z.finish().ok()
        })
        .flatten()
        .filter(|z| z.len() < raw.len())
        .map(Bytes::from);
    Ok(Cached {
        stamp: (meta.len(), meta.modified().ok()),
        etag,
        raw: Bytes::from(raw),
        gzip,
    })
}

impl Cache {
    async fn get(&self, path: PathBuf, content_type: &'static str) -> Option<Arc<Cached>> {
        let stamp = tokio::fs::metadata(&path)
            .await
            .ok()
            .map(|m| (m.len(), m.modified().ok()))?;
        if let Some(c) = self.0.lock().unwrap_or_else(|e| e.into_inner()).get(&path)
            && c.stamp == stamp
        {
            return Some(c.clone());
        }
        let p = path.clone();
        let cached = Arc::new(
            tokio::task::spawn_blocking(move || read(&p, content_type))
                .await
                .ok()?
                .ok()?,
        );
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path, cached.clone());
        Some(cached)
    }
}

/// `bytes` compressed, quickly rather than well.
pub fn gzipped(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::io::Write;
    let mut z = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    z.write_all(bytes)?;
    z.finish()
}

pub fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|part| {
            let mut it = part.split(';').map(str::trim);
            it.next() == Some("gzip") && !it.any(|p| p.replace(' ', "") == "q=0")
        })
}

/// The answer for the interface's file `path` (`rel` as asked).
pub async fn respond(
    cache: &Cache,
    path: PathBuf,
    rel: &str,
    content_type: &'static str,
    csp: Option<&'static str>,
    headers: &HeaderMap,
) -> Response {
    let Some(file) = cache.get(path, content_type).await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Vite names what it builds by its content: such a file never changes
    let cache_control = if rel.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let not_modified = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(',').any(|t| t.trim() == file.etag));
    let mut res = if not_modified {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        match (&file.gzip, accepts_gzip(headers)) {
            (Some(z), true) => {
                let mut r = z.clone().into_response();
                r.headers_mut()
                    .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
                r
            }
            _ => file.raw.clone().into_response(),
        }
    };
    let h = res.headers_mut();
    if !not_modified {
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    }
    if let Ok(etag) = HeaderValue::from_str(&file.etag) {
        h.insert(header::ETAG, etag);
    }
    h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    if let Some(csp) = csp {
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(csp),
        );
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gzip_is_asked_for() {
        let mut h = HeaderMap::new();
        assert!(!accepts_gzip(&h));
        h.insert(
            header::ACCEPT_ENCODING,
            HeaderValue::from_static("br, gzip, deflate"),
        );
        assert!(accepts_gzip(&h));
        h.insert(
            header::ACCEPT_ENCODING,
            HeaderValue::from_static("gzip;q=0, br"),
        );
        assert!(!accepts_gzip(&h));
        h.insert(header::ACCEPT_ENCODING, HeaderValue::from_static("x-gzip"));
        assert!(!accepts_gzip(&h));
    }
}

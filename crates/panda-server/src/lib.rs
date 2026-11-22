//! `panda serve`: the first carrier (DESIGN.md, "Architecture"). HTTP for
//! the interface's files and the vault's, a WebSocket for protocol 0; all
//! rules about files and text are panda-core's.

#![forbid(unsafe_code)]

pub mod docs;
mod ws;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::extract::{Path as UrlPath, Request, State, WebSocketUpgrade};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use panda_core::{PathError, Vault, vault};

use crate::docs::Docs;

/// How long after the last change a document is saved.
pub const DEBOUNCE: Duration = Duration::from_millis(300);

pub struct Config {
    pub vault: PathBuf,
    /// The built interface (`ui/dist`).
    pub ui: PathBuf,
    /// With Tailscale in front: every request must carry
    /// `Tailscale-User-Login` with this name.
    pub allow_login: Option<String>,
    pub debounce: Duration,
}

pub struct AppState {
    pub docs: Docs,
    ui: PathBuf,
    allow_login: Option<String>,
    /// This run of the server (protocol 0's `hello`): versions mean
    /// something only within one.
    instance: String,
}

impl AppState {
    pub fn new(config: Config) -> std::io::Result<Arc<AppState>> {
        let vault = Vault::open(&config.vault)?;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        Ok(Arc::new(AppState {
            docs: Docs::new(vault, config.debounce),
            // (missing is allowed: the WebSocket works without the
            // interface, and its files answer 404)
            ui: config.ui.canonicalize().unwrap_or(config.ui),
            allow_login: config.allow_login,
            instance: format!("{:x}-{:x}", nanos, std::process::id()),
        }))
    }
}

/// Serves on `listener` until the process ends.
pub async fn serve(listener: tokio::net::TcpListener, state: Arc<AppState>) -> std::io::Result<()> {
    use axum::serve::ListenerExt;
    // Small messages go at once: with Nagle's algorithm on, an event could
    // wait for the acknowledgement of the previous one (40 ms in Firefox).
    let listener = listener.tap_io(|tcp| {
        let _ = tcp.set_nodelay(true);
    });
    axum::serve(listener, router(state)).await
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok\n" }))
        .route("/ws", get(websocket))
        .route("/vault/{*path}", get(vault_file))
        .fallback(ui_file)
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

/// The interface's page: only its own scripts, and connections to this
/// server.
const PAGE_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; \
     img-src 'self' data:; connect-src 'self'; frame-src 'self'; object-src 'none'; \
     base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
/// The preview's frame (`preview.html`; DESIGN, decision 7): no script at
/// all, images and styles from this server only, no forms, no `<base>`.
/// The page fills its body; the frame's `sandbox` stops scripts as well.
const PREVIEW_CSP: &str = "default-src 'none'; img-src 'self'; style-src 'self' 'unsafe-inline'; \
     font-src 'self'; media-src 'self'; base-uri 'none'; form-action 'none'; \
     frame-ancestors 'self'";
/// A vault's file opened on its own: whatever it is (an SVG with a
/// script, an HTML file), it runs in a sandbox with no origin.
const VAULT_CSP: &str = "sandbox; default-src 'none'; img-src 'self'; style-src 'unsafe-inline'";

/// Every request: the Tailscale login when one is required, else a
/// loopback host name; and headers for every answer.
async fn guard(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    let allowed = match &state.allow_login {
        Some(login) => headers
            .get("tailscale-user-login")
            .is_some_and(|v| v.as_bytes() == login.as_bytes()),
        // Without Tailscale the browser must have asked for a loopback
        // name: another site's name pointed at 127.0.0.1 (DNS rebinding)
        // would otherwise pass the `Origin` check as same-origin.
        None => headers
            .get(header::HOST)
            .and_then(|h| h.to_str().ok())
            .is_some_and(is_loopback_host),
    };
    if !allowed {
        return (StatusCode::FORBIDDEN, "forbidden\n").into_response();
    }
    let mut res = next.run(req).await;
    let h = res.headers_mut();
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    res
}

fn is_loopback_host(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    matches!(name, "localhost" | "127.0.0.1" | "::1")
}

/// Accepted only from the page this server served: the `Origin`'s host
/// and port are the `Host` (DESIGN, "Security rules").
async fn websocket(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let text = |name| {
        headers
            .get(name)
            .and_then(|v: &HeaderValue| v.to_str().ok())
    };
    let same = match (text(header::ORIGIN), text(header::HOST)) {
        (Some(origin), Some(host)) => origin
            .strip_prefix("http://")
            .or_else(|| origin.strip_prefix("https://"))
            .is_some_and(|o| o.eq_ignore_ascii_case(host)),
        _ => false,
    };
    if !same {
        return (StatusCode::FORBIDDEN, "cross-origin WebSocket refused\n").into_response();
    }
    upgrade.on_upgrade(move |socket| ws::serve(socket, state))
}

fn content_type(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "md" | "markdown" | "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

async fn file_response(path: &Path, csp: Option<&'static str>) -> Response {
    match tokio::fs::read(path).await {
        Ok(bytes) => {
            let mut res = bytes.into_response();
            let h = res.headers_mut();
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(content_type(path)),
            );
            if let Some(csp) = csp {
                h.insert(
                    header::CONTENT_SECURITY_POLICY,
                    HeaderValue::from_static(csp),
                );
            }
            res
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

fn refusal(e: &PathError) -> Response {
    match e {
        PathError::Outside => StatusCode::FORBIDDEN.into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `GET /vault/PATH`: a file of the vault, read only, confined (rule 7).
async fn vault_file(
    State(state): State<Arc<AppState>>,
    UrlPath(path): UrlPath<String>,
) -> Response {
    match state.docs.vault().resolve(&path) {
        Ok(file) => file_response(&file, Some(VAULT_CSP)).await,
        Err(e) => refusal(&e),
    }
}

/// `GET /` and the interface's files.
async fn ui_file(State(state): State<Arc<AppState>>, method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let rel = match uri.path().trim_start_matches('/') {
        "" => "index.html",
        rel => rel,
    };
    let csp = match rel {
        "index.html" => Some(PAGE_CSP),
        "preview.html" => Some(PREVIEW_CSP),
        _ => None,
    };
    match vault::confine(&state.ui, rel) {
        Ok(file) => file_response(&file, csp).await,
        Err(e) => refusal(&e),
    }
}

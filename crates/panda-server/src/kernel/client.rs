//! A Jupyter server's interfaces, as a client (DESIGN, "Power mode: a
//! Jupyter server"): its REST answers (`/api/kernelspecs`, `/api/kernels`)
//! and a kernel's WebSocket (`/api/kernels/ID/channels`, Jupyter's
//! messages as JSON), over TCP, or TLS by the system's own library.
//!
//! The token is sent in the `Authorization` header, for the WebSocket too,
//! and nowhere else: never in an address, a log line or an error. Every
//! error is in words for the person, and has the token taken out (a server
//! could echo it). A redirect is never followed (it is an error that names
//! the other address's host). Every step has a time limit and every answer
//! a size limit.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper::{Method, StatusCode};
use hyper_util::rt::TokioIo;
use panda_core::protocol::Secret;
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;

/// How long a connection (TCP, then TLS) may take.
pub const CONNECT_TIME: Duration = Duration::from_secs(10);

/// How long an answer may take.
pub const ANSWER_TIME: Duration = Duration::from_secs(30);

/// How long starting or restarting a kernel may take (the server answers
/// when the kernel's process is up).
pub const START_TIME: Duration = Duration::from_secs(120);

/// The largest REST answer read.
pub const ANSWER_MAX: usize = 1 << 20;

/// The largest message (and frame) read from a kernel's WebSocket: an
/// output larger than this ends the connection, and the cell's outputs
/// say so.
pub const MESSAGE_MAX: usize = 16 << 20;

/// A Jupyter server's address, as the person typed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// `https`.
    pub secure: bool,
    /// A name, or an address (IPv6 without its brackets).
    pub host: String,
    pub port: u16,
    /// The path the server is under, beginning and ending with `/`.
    pub base: String,
    /// As typed (trimmed): what the pages are told.
    pub typed: String,
}

impl Address {
    /// The host and port, as an HTTP `Host` header has them.
    fn authority(&self) -> String {
        let host = match self.host.contains(':') {
            true => format!("[{}]", self.host),
            false => self.host.clone(),
        };
        let default = if self.secure { 443 } else { 80 };
        match self.port == default {
            true => host,
            false => format!("{host}:{}", self.port),
        }
    }
}

/// Reads a typed address: `http://` or `https://`, a host, an optional
/// port, an optional path (a server under one); no user, no query, no
/// fragment. Refused in words.
pub fn parse_address(typed: &str) -> Result<Address, String> {
    let typed = typed.trim();
    // (the address is not quoted: a token pasted into it would be)
    let bad = |why: &str| Err(format!("That is not an address Panda can use: {why}."));
    if typed.is_empty() {
        return Err("Type the Jupyter server's address (http://127.0.0.1:8888, say).".into());
    }
    if typed.len() > 2048 {
        return Err("The address is too long.".into());
    }
    let lower = typed.to_ascii_lowercase();
    let (secure, rest) = if lower.starts_with("https://") {
        (true, &typed[8..])
    } else if lower.starts_with("http://") {
        (false, &typed[7..])
    } else {
        return bad("it must begin with http:// or https://");
    };
    if rest.contains('?') || rest.contains('#') {
        return bad("it has a query or a fragment (`?…`, `#…`); the token goes in its own field");
    }
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    if authority.contains('@') {
        return bad("it names a user; the token goes in its own field");
    }
    let (host, port) = if let Some(v6) = authority.strip_prefix('[') {
        let Some((h, after)) = v6.split_once(']') else {
            return bad("its IPv6 address is not closed by `]`");
        };
        if h.parse::<std::net::Ipv6Addr>().is_err() {
            return bad("its IPv6 address is not one");
        }
        let port = match after {
            "" => None,
            p => match p.strip_prefix(':') {
                Some(p) => Some(p),
                None => return bad("something follows its IPv6 address"),
            },
        };
        (h.to_string(), port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), Some(p)),
            None => (authority.to_string(), None),
        }
    };
    if host.is_empty() {
        return bad("it has no host");
    }
    if !host.contains(':')
        && !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-' || b == b'_')
    {
        return bad("its host has characters a host name cannot have");
    }
    let port = match port {
        None => {
            if secure {
                443
            } else {
                80
            }
        }
        Some(p) => match p.parse::<u16>() {
            Ok(n) if n > 0 => n,
            _ => return bad("its port is not a number from 1 to 65535"),
        },
    };
    let ok_path = path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/-._~%!$&'()*+,;=:".contains(&b));
    if !ok_path || path.split('/').any(|seg| seg == "..") {
        return bad("its path has characters an address's path cannot have");
    }
    let mut base = path.to_string();
    if !base.ends_with('/') {
        base.push('/');
    }
    Ok(Address {
        secure,
        host: host.to_ascii_lowercase(),
        port,
        base,
        typed: typed.to_string(),
    })
}

/// A connection, plain or with TLS.
pub enum Stream {
    Plain(TcpStream),
    Tls(Box<tokio_native_tls::TlsStream<TcpStream>>),
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_flush(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Stream::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Stream::Tls(s) => Pin::new(s.as_mut()).poll_shutdown(cx),
        }
    }
}

/// A kernel's WebSocket.
pub type Channels = WebSocketStream<Stream>;

/// A Jupyter server and its token: what the core holds while a notebook
/// is connected, and drops (the token's bytes overwritten) when it is not.
pub struct Server {
    pub address: Address,
    token: Secret,
}

impl Server {
    /// The server at `address` (as typed) with `token`; refused in words
    /// when the address cannot be used or the token cannot be a header's
    /// value. An empty token is sent as none (a server without one).
    pub fn new(address: &str, token: Secret) -> Result<Server, String> {
        let address = parse_address(address)?;
        let t = token.expose();
        if t.len() > 4096 || !t.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(
                "The token has characters a Jupyter token cannot have (spaces, or letters \
                 beyond ASCII): copy it again from the server."
                    .into(),
            );
        }
        Ok(Server { address, token })
    }

    /// `s` with the token taken out, wherever it is (a server could echo
    /// it into an answer that an error quotes).
    pub fn words(&self, s: impl Into<String>) -> String {
        let s = s.into();
        let t = self.token.expose();
        match t.len() >= 4 {
            true => s.replace(t, "…"),
            false => s,
        }
    }

    fn where_(&self) -> String {
        self.address.typed.clone()
    }

    /// A connection to the server: TCP, then TLS for `https` (verified by
    /// the system: a certificate it does not trust is refused, and there
    /// is no way around that).
    async fn stream(&self) -> Result<Stream, String> {
        let a = &self.address;
        let tcp = match timeout(CONNECT_TIME, TcpStream::connect((a.host.as_str(), a.port))).await {
            Err(_) => {
                return Err(self.words(format!(
                    "The Jupyter server at {} did not answer within {} s.",
                    self.where_(),
                    CONNECT_TIME.as_secs()
                )));
            }
            Ok(Err(e)) => {
                return Err(self.words(format!(
                    "The Jupyter server at {} could not be reached ({e}). Is it running, at that address?",
                    self.where_()
                )));
            }
            Ok(Ok(s)) => s,
        };
        let _ = tcp.set_nodelay(true);
        if !a.secure {
            return Ok(Stream::Plain(tcp));
        }
        let connector = native_tls::TlsConnector::builder()
            .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
            .build()
            .map_err(|e| format!("This system's TLS could not be used ({e})."))?;
        let connector = tokio_native_tls::TlsConnector::from(connector);
        match timeout(CONNECT_TIME, connector.connect(&a.host, tcp)).await {
            Err(_) => Err(format!(
                "The secure connection to {} took longer than {} s.",
                self.where_(),
                CONNECT_TIME.as_secs()
            )),
            Ok(Err(e)) => Err(self.words(format!(
                "A secure connection to {} could not be made ({e}). Panda checks every \
                 certificate: one this system does not trust (a self-signed one, say) is \
                 refused until the system trusts it.",
                self.where_()
            ))),
            Ok(Ok(s)) => Ok(Stream::Tls(Box::new(s))),
        }
    }

    /// One request (`path` after the server's base) and its JSON answer;
    /// `None` for an answer with no body (204).
    pub async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        time: Duration,
    ) -> Result<Option<Value>, String> {
        let what = format!("{method} {}{path}", self.address.base);
        let stream = self.stream().await?;
        let (mut sender, conn) =
            hyper::client::conn::http1::handshake::<_, Full<Bytes>>(TokioIo::new(stream))
                .await
                .map_err(|e| {
                    self.words(format!(
                        "{} answered nothing HTTP can read ({e}).",
                        self.where_()
                    ))
                })?;
        let driver = tokio::spawn(async move {
            let _ = conn.await;
        });
        let mut req = hyper::Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.address.base))
            .header(hyper::header::HOST, self.address.authority())
            .header(hyper::header::USER_AGENT, "Panda")
            .header(hyper::header::ACCEPT, "application/json");
        if !self.token.expose().is_empty() {
            req = req.header(
                hyper::header::AUTHORIZATION,
                format!("token {}", self.token.expose()),
            );
        }
        let body = match body {
            Some(v) => {
                req = req.header(hyper::header::CONTENT_TYPE, "application/json");
                Bytes::from(v.to_string())
            }
            None => Bytes::new(),
        };
        let req = req.body(Full::new(body)).map_err(|_| {
            "The request could not be made (an address Panda could not use).".to_string()
        })?;
        let answer = async {
            let res = sender.send_request(req).await.map_err(|e| {
                self.words(format!("{} closed the connection ({e}).", self.where_()))
            })?;
            let status = res.status();
            if status.is_redirection() {
                let to = res
                    .headers()
                    .get(hyper::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .map(redirect_host)
                    .unwrap_or_default();
                return Err(self.redirected(&to));
            }
            if let Some(e) = self.refused(status, &what) {
                return Err(e);
            }
            let bytes = Limited::new(res.into_body(), ANSWER_MAX)
                .collect()
                .await
                .map_err(|_| {
                    format!(
                        "{} sent an answer larger than {} MB, or broke it off.",
                        self.where_(),
                        ANSWER_MAX >> 20
                    )
                })?
                .to_bytes();
            if status == StatusCode::NO_CONTENT || bytes.is_empty() {
                return Ok(None);
            }
            serde_json::from_slice(&bytes).map(Some).map_err(|_| {
                format!(
                    "{} answered {what} with something that is not JSON: is it a Jupyter server?",
                    self.where_()
                )
            })
        };
        let result = match timeout(time, answer).await {
            Ok(r) => r,
            Err(_) => Err(format!(
                "{} did not answer {what} within {} s.",
                self.where_(),
                time.as_secs()
            )),
        };
        driver.abort();
        result.map_err(|e| self.words(e))
    }

    /// The error for a redirect to `to` (its scheme and host only).
    fn redirected(&self, to: &str) -> String {
        self.words(format!(
            "{} answered with a redirect{}. Panda does not follow redirects (the token would go \
             with it): if you trust that address, type it instead.",
            self.where_(),
            match to.is_empty() {
                true => String::new(),
                false => format!(" to {to}"),
            }
        ))
    }

    /// The error for an answer that is not a success.
    fn refused(&self, status: StatusCode, what: &str) -> Option<String> {
        if status.is_success() {
            return None;
        }
        Some(match status.as_u16() {
            401 | 403 => format!(
                "The Jupyter server at {} refused the token (HTTP {}): check it, or copy it again \
                 from the address the server printed (after `?token=`).",
                self.where_(),
                status.as_u16()
            ),
            404 => format!(
                "No Jupyter server answers at {} ({what} was not found): check the address, and \
                 the path after the host if the server is under one.",
                self.where_()
            ),
            n => format!(
                "The Jupyter server at {} answered {what} with HTTP {n}.",
                self.where_()
            ),
        })
    }

    /// A kernel's WebSocket, with the token in its `Authorization` header
    /// (never in the address), Jupyter's JSON messages (no subprotocol
    /// asked for), messages bounded by [`MESSAGE_MAX`]. A session's
    /// `session_id` lets the server replay what the kernel said while a
    /// connection was being made again.
    pub async fn channels(&self, kernel: &str, session: &str) -> Result<Channels, String> {
        check_kernel_id(kernel)?;
        let a = &self.address;
        let url = format!(
            "{}://{}{}api/kernels/{kernel}/channels?session_id={session}",
            if a.secure { "wss" } else { "ws" },
            a.authority(),
            a.base
        );
        let mut req = url
            .into_client_request()
            .map_err(|_| "The kernel's address could not be made.".to_string())?;
        if !self.token.expose().is_empty() {
            let v = HeaderValue::from_str(&format!("token {}", self.token.expose()))
                .map_err(|_| "The token cannot be sent.".to_string())?;
            req.headers_mut().insert("authorization", v);
        }
        req.headers_mut()
            .insert("user-agent", HeaderValue::from_static("Panda"));
        let config = WebSocketConfig::default()
            .max_message_size(Some(MESSAGE_MAX))
            .max_frame_size(Some(MESSAGE_MAX));
        let stream = self.stream().await?;
        let handshake = tokio_tungstenite::client_async_with_config(req, stream, Some(config));
        match timeout(ANSWER_TIME, handshake).await {
            Err(_) => Err(format!(
                "The kernel's connection at {} took longer than {} s.",
                self.where_(),
                ANSWER_TIME.as_secs()
            )),
            Ok(Ok((ws, _))) => Ok(ws),
            Ok(Err(tokio_tungstenite::tungstenite::Error::Http(res))) => {
                let status = res.status();
                if status.is_redirection() {
                    let to = res
                        .headers()
                        .get("location")
                        .and_then(|v| v.to_str().ok())
                        .map(redirect_host)
                        .unwrap_or_default();
                    return Err(self.redirected(&to));
                }
                Err(self.words(
                    self.refused(status, "the kernel's connection")
                        .unwrap_or_else(|| {
                            format!("{} refused the kernel's connection.", self.where_())
                        }),
                ))
            }
            Ok(Err(e)) => Err(self.words(format!(
                "The kernel's connection at {} could not be made ({e}).",
                self.where_()
            ))),
        }
    }
}

/// A redirect's target as the person is told it: its scheme and host,
/// nothing after (a query could hold anything).
fn redirect_host(location: &str) -> String {
    let (scheme, rest) = match location.split_once("://") {
        Some((s, r)) => (s, r),
        None => return "another path".into(),
    };
    let host: String = rest
        .chars()
        .take_while(|c| !matches!(c, '/' | '?' | '#'))
        .filter(|c| c.is_ascii_graphic())
        .take(255)
        .collect();
    let host = host.rsplit('@').next().unwrap_or_default();
    format!(
        "{}://{host}",
        scheme
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .take(16)
            .collect::<String>()
    )
}

/// Refuses a kernel's id that is not 1 to 64 letters, digits and `-`
/// (Jupyter's are UUIDs): it goes into addresses, and comes from the
/// server. Checked before its first use.
pub fn check_kernel_id(kernel: &str) -> Result<(), String> {
    if kernel.is_empty()
        || kernel.len() > 64
        || !kernel
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err("The Jupyter server named a kernel Panda cannot use.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_read_or_refused_in_words() {
        let a = parse_address(" http://127.0.0.1:8888 ").unwrap();
        assert_eq!(
            (a.secure, a.host.as_str(), a.port, a.base.as_str()),
            (false, "127.0.0.1", 8888, "/")
        );
        let a = parse_address("HTTPS://Box.tail1.ts.net/user/k").unwrap();
        assert_eq!(
            (
                a.secure,
                a.host.as_str(),
                a.port,
                a.base.as_str(),
                a.authority().as_str()
            ),
            (
                true,
                "box.tail1.ts.net",
                443,
                "/user/k/",
                "box.tail1.ts.net"
            )
        );
        let a = parse_address("http://[::1]:9/").unwrap();
        assert_eq!(
            (a.host.as_str(), a.authority().as_str()),
            ("::1", "[::1]:9")
        );
        for bad in [
            "",
            "127.0.0.1:8888",
            "ftp://h",
            "http://h/lab?token=abc",
            "http://u:p@h",
            "http://h:0",
            "http://h:99999",
            "http://h/../x",
            "http://h a",
            "http://[::1",
            "http://",
            "javascript:alert(1)",
        ] {
            assert!(parse_address(bad).is_err(), "{bad}");
        }
        assert!(
            parse_address("http://h/lab?token=s3cret")
                .unwrap_err()
                .contains("token goes in its own field")
        );
    }

    #[test]
    fn the_token_is_taken_out_of_words() {
        let s = Server::new("http://h", Secret::new("s3cr3t-token")).unwrap();
        assert_eq!(s.words("a s3cr3t-token b"), "a … b");
        assert!(Server::new("http://h", Secret::new("a b")).is_err());
        assert!(Server::new("http://h", Secret::new("ü")).is_err());
        assert_eq!(
            redirect_host("https://u:p@evil.example:4/x?token=1"),
            "https://evil.example:4"
        );
        assert_eq!(redirect_host("/login?next=x"), "another path");
    }
}

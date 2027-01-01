//! A file from an https address: a channel's index, a package.

use std::time::Duration;

use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;

/// How long one request may take, but where the caller says another.
#[cfg(feature = "plugins")]
pub(crate) const REQUEST_TIME: Duration = Duration::from_secs(120);

/// Why a file did not come, for a caller that says more of it than the
/// words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// No connection to the host (none at all, no such name, its
    /// certificate not trusted).
    Unreached,
    /// The host answered that it has no such file, or nothing of use.
    Refused,
    /// The connection ended, or the time did, before the whole of it came.
    Cut,
    /// More came than `max`.
    TooLarge,
}

#[derive(Clone, Debug)]
pub(crate) struct Failed {
    #[cfg_attr(not(feature = "site-store"), allow(dead_code))]
    pub kind: Kind,
    why: String,
}

impl std::fmt::Display for Failed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

fn failed(kind: Kind, why: impl ToString) -> Failed {
    Failed {
        kind,
        why: why.to_string(),
    }
}

/// A connection, TLS's or (the tests') not.
trait Stream: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send> Stream for T {}

/// An https GET, or a POST of `json`, following up to five redirects (to
/// https only), its answer's body up to `max` bytes, each request within
/// `time`. (The unit tests' own server, on the loopback address, is asked
/// without TLS.)
pub(crate) async fn get(
    url: &str,
    json: Option<&str>,
    max: usize,
    time: Duration,
) -> Result<Vec<u8>, Failed> {
    let mut url = url.to_string();
    for _ in 0..6 {
        let uri: hyper::Uri =
            (url.parse()).map_err(|_| failed(Kind::Refused, format!("{url}: not an address")))?;
        let plain =
            cfg!(test) && uri.scheme_str() == Some("http") && uri.host() == Some("127.0.0.1");
        if uri.scheme_str() != Some("https") && !plain {
            return Err(failed(Kind::Refused, format!("{url}: not https")));
        }
        let host = uri
            .host()
            .ok_or_else(|| failed(Kind::Refused, format!("{url}: no host")))?
            .to_string();
        let port = uri.port_u16().unwrap_or(443);
        let unreached = |e: &dyn std::fmt::Display| failed(Kind::Unreached, format!("{host}: {e}"));
        let cut = |e: &dyn std::fmt::Display| failed(Kind::Cut, format!("{host}: {e}"));
        let once = async {
            let tcp = tokio::net::TcpStream::connect((host.as_str(), port))
                .await
                .map_err(|e| unreached(&e))?;
            let io: Box<dyn Stream> = if plain {
                Box::new(tcp)
            } else {
                let tls = native_tls::TlsConnector::builder()
                    .min_protocol_version(Some(native_tls::Protocol::Tlsv12))
                    .build()
                    .map_err(|e| unreached(&format!("this system’s TLS: {e}")))?;
                let tls = tokio_native_tls::TlsConnector::from(tls)
                    .connect(&host, tcp)
                    .await
                    .map_err(|e| unreached(&e))?;
                Box::new(tls)
            };
            let (mut sender, conn) =
                hyper::client::conn::http1::handshake::<_, Full<Bytes>>(TokioIo::new(io))
                    .await
                    .map_err(|e| cut(&e))?;
            tokio::spawn(async move {
                let _ = conn.await;
            });
            let path = uri.path_and_query().map_or("/", |p| p.as_str());
            let mut req = hyper::Request::get(path)
                .header(hyper::header::HOST, &host)
                .header(hyper::header::USER_AGENT, "Panda");
            if json.is_some() {
                req = req
                    .method(hyper::Method::POST)
                    .header(hyper::header::CONTENT_TYPE, "application/json");
            }
            let req = req
                .body(Full::from(json.unwrap_or_default().to_string()))
                .map_err(|e| failed(Kind::Refused, e))?;
            let res = sender.send_request(req).await.map_err(|e| cut(&e))?;
            let status = res.status();
            if status.is_redirection() {
                let to = res
                    .headers()
                    .get(hyper::header::LOCATION)
                    .and_then(|l| l.to_str().ok())
                    .ok_or_else(|| {
                        failed(
                            Kind::Refused,
                            format!("{url}: a redirect without an address"),
                        )
                    })?;
                return Ok(Err(to.to_string()));
            }
            if !status.is_success() {
                return Err(failed(Kind::Refused, format!("{url}: {status}")));
            }
            let body = Limited::new(res.into_body(), max)
                .collect()
                .await
                .map_err(|e| {
                    let kind = match e.is::<LengthLimitError>() {
                        true => Kind::TooLarge,
                        false => Kind::Cut,
                    };
                    failed(kind, format!("{url}: {e}"))
                })?;
            Ok(Ok(body.to_bytes().to_vec()))
        };
        match tokio::time::timeout(time, once).await {
            Err(_) => {
                return Err(failed(
                    Kind::Cut,
                    format!("{url}: not all of it in {} s", time.as_secs()),
                ));
            }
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
    Err(failed(Kind::Refused, "too many redirects"))
}

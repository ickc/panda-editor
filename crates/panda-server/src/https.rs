//! A file from an https address: a channel's index, a package.

use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;

/// How long one request may take.
const REQUEST_TIME: Duration = Duration::from_secs(120);

/// An https GET, or a POST of `json`, following up to five redirects (to
/// https only), its answer's body up to `max` bytes.
pub(crate) async fn get(url: &str, json: Option<&str>, max: usize) -> Result<Vec<u8>, String> {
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
                hyper::client::conn::http1::handshake::<_, Full<Bytes>>(TokioIo::new(tls))
                    .await
                    .map_err(|e| format!("{host}: {e}"))?;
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

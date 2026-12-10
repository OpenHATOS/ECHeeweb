//! Pure-Rust HTTP/1.1 + HTTP/2 + `rustls-rustcrypto` client and `blitz_traits::net::NetProvider`.

pub mod blocker;

use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use blitz_traits::net::{Body, NetHandler, NetProvider, Request};
use bytes::Bytes;
use echeeweb_core::{BrowserError, NetworkEvent, PrivacySettings};
use flate2::read::{DeflateDecoder, GzDecoder};
use http::header::{ACCEPT, ACCEPT_ENCODING, CONTENT_TYPE, LOCATION, USER_AGENT};
use http::{HeaderMap, Method, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::client::conn::{http1, http2};
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use url::Url;

use crate::blocker::TrackerBlocker;

const USER_AGENT_VALUE: &str = "Mozilla/5.0 (X11; Linux x86_64) ECHeeweb/0.1";
const MAX_REDIRECTS: usize = 10;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// Result of a completed HTTP/file fetch.
#[derive(Debug, Clone)]
pub struct FetchResponse {
    pub final_url: Url,
    pub status: u16,
    pub content_type: Option<String>,
    pub body: Bytes,
}

/// Pure-Rust HTTP/TLS client with default-on tracker blocking and strict TLS
/// certificate verification using `rustls` + `rustls-rustcrypto`.
#[derive(Clone)]
pub struct NetClient {
    runtime: tokio::runtime::Handle,
    tls_config: Arc<ClientConfig>,
    blocker: TrackerBlocker,
    block_trackers: Arc<AtomicBool>,
    blocked_count: Arc<AtomicUsize>,
    events: Arc<Mutex<Vec<NetworkEvent>>>,
}

impl NetClient {
    /// Create a new [`NetClient`] bound to the given Tokio runtime handle.
    pub fn new(
        runtime: tokio::runtime::Handle,
        settings: &PrivacySettings,
    ) -> Result<Self, BrowserError> {
        let mut root_store = RootCertStore::empty();
        root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());

        let provider = Arc::new(rustls_rustcrypto::provider());
        let mut tls_config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| BrowserError::Tls(e.to_string()))?
            .with_root_certificates(root_store)
            .with_no_client_auth();
        tls_config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];

        Ok(Self {
            runtime,
            tls_config: Arc::new(tls_config),
            blocker: TrackerBlocker::new(),
            block_trackers: Arc::new(AtomicBool::new(settings.block_trackers)),
            blocked_count: Arc::new(AtomicUsize::new(0)),
            events: Arc::new(Mutex::new(Vec::new())),
        })
    }

    /// Update tracker-blocking mode at runtime (e.g., from `echeeweb://settings`).
    pub fn set_block_trackers(&self, enabled: bool) {
        self.block_trackers.store(enabled, Ordering::Relaxed);
    }

    /// Number of tracking/advertising requests blocked so far.
    #[must_use]
    pub fn blocked_count(&self) -> usize {
        self.blocked_count.load(Ordering::Relaxed)
    }

    /// Reset the blocked request counter (e.g., on top-level page navigation).
    pub fn reset_blocked_count(&self) {
        self.blocked_count.store(0, Ordering::Relaxed);
    }

    /// Snapshot recent network events.
    #[must_use]
    pub fn recent_events(&self) -> Vec<NetworkEvent> {
        self.events.lock().map(|g| g.clone()).unwrap_or_default()
    }

    fn record_event(&self, event: NetworkEvent) {
        if let Ok(mut guard) = self.events.lock() {
            if guard.len() >= 256 {
                guard.drain(0..64);
            }
            guard.push(event);
        }
    }

    /// Fetch a URL asynchronously (supports `https://`, `http://`, and `file://`).
    pub async fn fetch_url(&self, url: Url) -> Result<FetchResponse, BrowserError> {
        self.fetch_request(Method::GET, url, HeaderMap::new(), Bytes::new(), false)
            .await
    }

    /// Execute an HTTP or file request with redirect following, pure-Rust
    /// decompression, and optional tracker filtering (for subresources).
    pub async fn fetch_request(
        &self,
        mut method: Method,
        mut url: Url,
        extra_headers: HeaderMap,
        mut body: Bytes,
        is_subresource: bool,
    ) -> Result<FetchResponse, BrowserError> {
        if is_subresource
            && self.block_trackers.load(Ordering::Relaxed)
            && self.blocker.is_blocked(&url)
        {
            self.blocked_count.fetch_add(1, Ordering::Relaxed);
            self.record_event(NetworkEvent {
                method: method.to_string(),
                url: url.to_string(),
                status: None,
                blocked: true,
                bytes: 0,
                error: Some("blocked tracker".to_string()),
            });
            return Err(BrowserError::Blocked(url.to_string()));
        }

        if url.scheme() == "file" {
            let path = url
                .to_file_path()
                .map_err(|()| BrowserError::Network(format!("invalid file URL: {url}")))?;
            let data = tokio::fs::read(&path).await?;
            return Ok(FetchResponse {
                final_url: url,
                status: 200,
                content_type: None,
                body: Bytes::from(data),
            });
        }

        for _ in 0..=MAX_REDIRECTS {
            let res = tokio::time::timeout(
                REQUEST_TIMEOUT,
                self.send_once(&method, &url, &extra_headers, body.clone()),
            )
            .await
            .map_err(|_| BrowserError::Network(format!("request timed out: {url}")))??;

            let status = res.status;
            let is_redirect = matches!(
                status,
                StatusCode::MOVED_PERMANENTLY
                    | StatusCode::FOUND
                    | StatusCode::SEE_OTHER
                    | StatusCode::TEMPORARY_REDIRECT
                    | StatusCode::PERMANENT_REDIRECT
            );
            if is_redirect && let Some(loc) = res.location {
                let next_url = url.join(&loc)?;
                if status == StatusCode::SEE_OTHER
                    || ((status == StatusCode::MOVED_PERMANENTLY || status == StatusCode::FOUND)
                        && method == Method::POST)
                {
                    method = Method::GET;
                    body = Bytes::new();
                }
                url = next_url;
                continue;
            }

            let decoded = decompress_body(&res.body, res.content_encoding.as_deref())?;
            self.record_event(NetworkEvent {
                method: method.to_string(),
                url: url.to_string(),
                status: Some(status.as_u16()),
                blocked: false,
                bytes: decoded.len(),
                error: None,
            });
            return Ok(FetchResponse {
                final_url: url,
                status: status.as_u16(),
                content_type: res.content_type,
                body: decoded,
            });
        }

        Err(BrowserError::Network(format!(
            "too many redirects for {url}"
        )))
    }

    async fn send_once(
        &self,
        method: &Method,
        url: &Url,
        extra_headers: &HeaderMap,
        body: Bytes,
    ) -> Result<RawHttpResponse, BrowserError> {
        let scheme = url.scheme();
        let is_https = match scheme {
            "https" => true,
            "http" => false,
            other => return Err(BrowserError::UnsupportedScheme(other.to_string())),
        };
        let host = url
            .host_str()
            .ok_or_else(|| BrowserError::Network(format!("missing host in {url}")))?;
        let port = url
            .port_or_known_default()
            .unwrap_or(if is_https { 443 } else { 80 });
        let authority = if (is_https && port == 443) || (!is_https && port == 80) {
            host.to_string()
        } else {
            format!("{host}:{port}")
        };
        let path_and_query = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_string(),
        };

        let mut req_builder = hyper::Request::builder()
            .method(method.clone())
            .uri(if path_and_query.is_empty() {
                "/".to_string()
            } else {
                path_and_query
            })
            .header(http::header::HOST, &authority)
            .header(USER_AGENT, USER_AGENT_VALUE)
            .header(ACCEPT, "*/*")
            .header(ACCEPT_ENCODING, "gzip, deflate, br, zstd");

        for (k, v) in extra_headers {
            if k != http::header::HOST && k != ACCEPT_ENCODING {
                req_builder = req_builder.header(k, v);
            }
        }

        let req = req_builder
            .body(Full::new(body))
            .map_err(|e| BrowserError::Network(e.to_string()))?;

        let tcp = TcpStream::connect((host, port))
            .await
            .map_err(|e| BrowserError::Network(format!("connect {host}:{port}: {e}")))?;

        let response = if is_https {
            let server_name = ServerName::try_from(host.to_string())
                .map_err(|e| BrowserError::Tls(format!("invalid server name {host}: {e}")))?;
            let connector = TlsConnector::from(self.tls_config.clone());
            let tls_stream = connector
                .connect(server_name, tcp)
                .await
                .map_err(|e| BrowserError::Tls(format!("{host}: {e}")))?;
            let is_h2 = tls_stream.get_ref().1.alpn_protocol() == Some(b"h2".as_slice());
            let io = TokioIo::new(tls_stream);
            if is_h2 {
                let (mut sender, conn) = http2::handshake(TokioExecutor::new(), io)
                    .await
                    .map_err(|e| BrowserError::Network(format!("h2 handshake {host}: {e}")))?;
                tokio::spawn(async move {
                    let _ = conn.await;
                });
                sender
                    .send_request(req)
                    .await
                    .map_err(|e| BrowserError::Network(format!("h2 request {url}: {e}")))?
            } else {
                let (mut sender, conn) = http1::handshake(io)
                    .await
                    .map_err(|e| BrowserError::Network(format!("h1 handshake {host}: {e}")))?;
                tokio::spawn(async move {
                    let _ = conn.await;
                });
                sender
                    .send_request(req)
                    .await
                    .map_err(|e| BrowserError::Network(format!("h1 request {url}: {e}")))?
            }
        } else {
            let io = TokioIo::new(tcp);
            let (mut sender, conn) = http1::handshake(io)
                .await
                .map_err(|e| BrowserError::Network(format!("h1 handshake {host}: {e}")))?;
            tokio::spawn(async move {
                let _ = conn.await;
            });
            sender
                .send_request(req)
                .await
                .map_err(|e| BrowserError::Network(format!("h1 request {url}: {e}")))?
        };

        let status = response.status();
        let headers = response.headers();
        let location = headers
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);
        let content_encoding = headers
            .get(http::header::CONTENT_ENCODING)
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);
        let content_type = headers
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(ToOwned::to_owned);

        let collected = response
            .into_body()
            .collect()
            .await
            .map_err(|e| BrowserError::Network(format!("read body {url}: {e}")))?;

        Ok(RawHttpResponse {
            status,
            location,
            content_encoding,
            content_type,
            body: collected.to_bytes(),
        })
    }
}

struct RawHttpResponse {
    status: StatusCode,
    location: Option<String>,
    content_encoding: Option<String>,
    content_type: Option<String>,
    body: Bytes,
}

/// Pure-Rust HTTP response decompression (`gzip`, `deflate`, `br`, `zstd`).
fn decompress_body(raw: &Bytes, encoding: Option<&str>) -> Result<Bytes, BrowserError> {
    let Some(enc) = encoding else {
        return Ok(raw.clone());
    };
    let enc = enc.trim().to_ascii_lowercase();
    if enc.is_empty() || enc == "identity" {
        return Ok(raw.clone());
    }
    match enc.as_str() {
        "gzip" | "x-gzip" => {
            let mut decoder = GzDecoder::new(raw.as_ref());
            let mut out = Vec::new();
            decoder.read_to_end(&mut out)?;
            Ok(Bytes::from(out))
        }
        "deflate" => {
            let mut decoder = DeflateDecoder::new(raw.as_ref());
            let mut out = Vec::new();
            decoder.read_to_end(&mut out)?;
            Ok(Bytes::from(out))
        }
        "br" => {
            let mut decoder = brotli::Decompressor::new(raw.as_ref(), 4096);
            let mut out = Vec::new();
            decoder.read_to_end(&mut out)?;
            Ok(Bytes::from(out))
        }
        "zstd" => {
            let mut decoder = ruzstd::decoding::StreamingDecoder::new(raw.as_ref())
                .map_err(|e| BrowserError::Network(format!("zstd decode init: {e}")))?;
            let mut out = Vec::new();
            decoder.read_to_end(&mut out)?;
            Ok(Bytes::from(out))
        }
        _ => Ok(raw.clone()),
    }
}

impl NetProvider for NetClient {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let client = self.clone();
        self.runtime.spawn(async move {
            if request.signal.as_ref().is_some_and(|s| s.aborted()) {
                handler.error(request.url.to_string(), "aborted".to_string());
                return;
            }
            let body = match request.body {
                Body::Bytes(b) => b,
                Body::Empty | Body::Form(_) => Bytes::new(),
            };
            let req_url = request.url.clone();
            match client
                .fetch_request(request.method, request.url, request.headers, body, true)
                .await
            {
                Ok(resp) if (200..400).contains(&resp.status) => {
                    handler.bytes(resp.final_url.to_string(), resp.body);
                }
                Ok(resp) => {
                    handler.error(
                        resp.final_url.to_string(),
                        format!("HTTP status {}", resp.status),
                    );
                }
                Err(err) => {
                    handler.error(req_url.to_string(), err.to_string());
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write;

    #[test]
    fn gzip_decompression_round_trip() {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(b"hello slashdot").unwrap();
        let compressed = Bytes::from(encoder.finish().unwrap());
        let plain = decompress_body(&compressed, Some("gzip")).unwrap();
        assert_eq!(plain.as_ref(), b"hello slashdot");
    }

    #[test]
    fn net_client_initializes_pure_rust_tls() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let client = NetClient::new(rt.handle().clone(), &PrivacySettings::default()).unwrap();
        assert_eq!(client.blocked_count(), 0);
    }

    #[test]
    #[ignore = "requires live network access"]
    fn live_fetch_slashdot() {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let client = NetClient::new(rt.handle().clone(), &PrivacySettings::default()).unwrap();
        let resp = rt
            .block_on(client.fetch_url(Url::parse("https://slashdot.org/").unwrap()))
            .expect("fetch slashdot.org with rustls-rustcrypto");
        assert_eq!(resp.status, 200);
        let html = String::from_utf8_lossy(&resp.body);
        assert!(html.contains("Slashdot"), "expected Slashdot in HTML");
    }
}

//! One request over one connection. TLS uses `rustls` with `rustls-rustcrypto`
//! and the Mozilla root certificates from `webpki-roots`. The server
//! certificate is always checked. HTTP/2 is used when the server selects it
//! in ALPN, and HTTP/1.1 otherwise.

use std::sync::Arc;

use bytes::Bytes;
use http::header::{HOST, HeaderValue};
use http::{HeaderMap, Request, StatusCode};
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use url::Url;

use crate::client::NetError;

pub(crate) const USER_AGENT: &str = "ECHeeweb/0.1";
pub(crate) const ACCEPT_ENCODING: &str = "gzip, deflate, br, zstd";

/// Builds the TLS client configuration. It offers `h2` and `http/1.1`.
pub(crate) fn tls_config() -> Result<Arc<ClientConfig>, NetError> {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    client_with_roots(roots)
}

fn client_with_roots(roots: RootCertStore) -> Result<Arc<ClientConfig>, NetError> {
    let mut config = ClientConfig::builder_with_provider(Arc::new(rustls_rustcrypto::provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| NetError::Tls(std::io::Error::other(e)))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

/// The status, headers and undecoded body of one response.
pub(crate) struct Raw {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

/// Sends one `GET` request to `url` and reads the whole body up to `max` bytes.
pub(crate) async fn get(
    tls: &Arc<ClientConfig>,
    url: &Url,
    cookie: Option<&str>,
    max: usize,
) -> Result<Raw, NetError> {
    let host = url
        .host_str()
        .ok_or_else(|| NetError::InvalidUrl("no host".into()))?;
    // IPv6 literals appear in brackets in the URL, but the socket API wants them bare.
    let bare_host = host.trim_start_matches('[').trim_end_matches(']');
    let port = url
        .port_or_known_default()
        .ok_or_else(|| NetError::InvalidUrl("no port".into()))?;
    let tcp = TcpStream::connect((bare_host, port))
        .await
        .map_err(NetError::Io)?;

    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::USER_AGENT,
        HeaderValue::from_static(USER_AGENT),
    );
    headers.insert(http::header::ACCEPT, HeaderValue::from_static("*/*"));
    headers.insert(
        http::header::ACCEPT_ENCODING,
        HeaderValue::from_static(ACCEPT_ENCODING),
    );
    if let Some(value) = cookie {
        let value =
            HeaderValue::from_str(value).map_err(|e| NetError::InvalidUrl(e.to_string()))?;
        headers.insert(http::header::COOKIE, value);
    }

    if url.scheme() == "https" {
        let name = ServerName::try_from(bare_host.to_owned())
            .map_err(|e| NetError::InvalidUrl(e.to_string()))?;
        // The fixture CA applies only to the numeric loopback host. Select
        // the verifier per connection, including after an HTTP redirect.
        #[cfg(feature = "compat-fixtures")]
        let fixture;
        #[cfg(feature = "compat-fixtures")]
        let tls = if bare_host == "127.0.0.1"
            && let Some(path) = std::env::var_os("ECHEEWEB_FIXTURE_CA")
        {
            let mut roots = RootCertStore::empty();
            let der = std::fs::read(path).map_err(NetError::Io)?;
            roots
                .add(der.into())
                .map_err(|e| NetError::Tls(std::io::Error::other(e)))?;
            fixture = client_with_roots(roots)?;
            &fixture
        } else {
            tls
        };
        let connector = TlsConnector::from(tls.clone());
        let stream = connector.connect(name, tcp).await.map_err(NetError::Tls)?;
        let h2 = stream.get_ref().1.alpn_protocol() == Some(b"h2");
        if h2 {
            let (mut sender, conn) =
                hyper::client::conn::http2::handshake(TokioExecutor::new(), TokioIo::new(stream))
                    .await
                    .map_err(NetError::Http)?;
            tokio::spawn(async move {
                let _ = conn.await;
            });
            // HTTP/2 takes the full URL. The authority replaces the Host header.
            let request = build(url.as_str(), headers)?;
            let response = sender.send_request(request).await.map_err(NetError::Http)?;
            return read(response, max).await;
        }
        return over_http1(TokioIo::new(stream), url, headers, max).await;
    }
    over_http1(TokioIo::new(tcp), url, headers, max).await
}

async fn over_http1<T>(
    io: TokioIo<T>,
    url: &Url,
    mut headers: HeaderMap,
    max: usize,
) -> Result<Raw, NetError>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let host = url.host_str().unwrap_or_default();
    let authority = match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    };
    headers.insert(
        HOST,
        HeaderValue::from_str(&authority).map_err(|e| NetError::InvalidUrl(e.to_string()))?,
    );
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(NetError::Http)?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    // HTTP/1.1 takes the path and query only (origin form).
    let target = match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    };
    let mut request = Request::builder()
        .method("GET")
        .uri(target)
        .body(Empty::<Bytes>::new())
        .map_err(|e| NetError::InvalidUrl(e.to_string()))?;
    *request.headers_mut() = headers;
    let response = sender.send_request(request).await.map_err(NetError::Http)?;
    read(response, max).await
}

fn build(target: &str, headers: HeaderMap) -> Result<Request<Empty<Bytes>>, NetError> {
    let mut request = Request::builder()
        .method("GET")
        .uri(target)
        .body(Empty::<Bytes>::new())
        .map_err(|e| NetError::InvalidUrl(e.to_string()))?;
    *request.headers_mut() = headers;
    Ok(request)
}

async fn read(response: http::Response<Incoming>, max: usize) -> Result<Raw, NetError> {
    let (parts, mut body) = response.into_parts();
    let mut out = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(NetError::Http)?;
        if let Some(data) = frame.data_ref() {
            if out.len().saturating_add(data.len()) > max {
                return Err(NetError::BodyTooLarge);
            }
            out.extend_from_slice(data);
        }
    }
    Ok(Raw {
        status: parts.status,
        headers: parts.headers,
        body: out,
    })
}

//! The public client: redirects, the cookie jar, the limits and the errors.

use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use cookie_store::{CookieStore, RawCookie};
use http::header::{LOCATION, SET_COOKIE};
use http::{HeaderMap, StatusCode};
use url::Url;

use crate::blocklist;
use crate::decode::decode;
use crate::transport::{get, tls_config};

/// The limits of one fetch. The defaults suit a page load.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The most redirects that one fetch follows.
    pub max_redirects: u8,
    /// The most bytes of one decoded response body.
    pub max_body_bytes: usize,
    /// The time limit for each request, from connect to the end of the body.
    pub timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_redirects: 20,
            max_body_bytes: 32 * 1024 * 1024,
            timeout: Duration::from_secs(30),
        }
    }
}

/// The result of a fetch. `url` is the final URL after redirects.
#[derive(Debug, Clone)]
pub struct Response {
    pub url: Url,
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
    /// The number of redirects that the fetch followed.
    pub redirects: u8,
}

impl Response {
    /// Returns the value of a header, when it is valid text.
    pub fn header(&self, name: http::header::HeaderName) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
}

/// An error of the network stack.
#[derive(Debug)]
pub enum NetError {
    /// The URL is not valid for a request.
    InvalidUrl(String),
    /// The URL uses a scheme that this client does not load.
    UnsupportedScheme(String),
    /// A connect or read failed.
    Io(std::io::Error),
    /// The TLS handshake failed. This includes a certificate that does not verify.
    Tls(std::io::Error),
    /// The HTTP exchange failed.
    Http(hyper::Error),
    /// The request did not finish within the time limit.
    Timeout,
    /// The host is on the tracker blocklist, so no request was sent.
    Blocked(String),
    /// The fetch followed more redirects than the limit.
    TooManyRedirects,
    /// A redirect has no valid `Location` header.
    BadRedirect,
    /// The body is larger than the limit, after decoding.
    BodyTooLarge,
    /// The server uses a content coding that this client does not decode.
    UnsupportedEncoding(String),
    /// The body could not be decoded.
    Decode(std::io::Error),
}

impl fmt::Display for NetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(why) => write!(f, "invalid URL: {why}"),
            Self::UnsupportedScheme(s) => write!(f, "unsupported URL scheme: {s}"),
            Self::Io(e) => write!(f, "connection failed: {e}"),
            Self::Tls(e) => write!(f, "TLS failed: {e}"),
            Self::Http(e) => write!(f, "HTTP failed: {e}"),
            Self::Timeout => f.write_str("request timed out"),
            Self::Blocked(host) => write!(f, "blocked by the tracker blocklist: {host}"),
            Self::TooManyRedirects => f.write_str("too many redirects"),
            Self::BadRedirect => f.write_str("redirect without a valid Location header"),
            Self::BodyTooLarge => f.write_str("response body is too large"),
            Self::UnsupportedEncoding(c) => write!(f, "unsupported content coding: {c}"),
            Self::Decode(e) => write!(f, "body decoding failed: {e}"),
        }
    }
}

impl std::error::Error for NetError {}

/// The network client. Share one `Client` for a browsing session so that the
/// cookie jar is shared too.
pub struct Client {
    tls: Arc<rustls::ClientConfig>,
    cookies: Mutex<CookieStore>,
    limits: Limits,
    block_trackers: bool,
}

/// The settings of a client. The defaults block trackers (PRD-0001-R2).
#[derive(Debug, Clone, Copy)]
pub struct Options {
    pub limits: Limits,
    /// When `true`, a request to a tracker domain is not sent. Set it to
    /// `false` only when the user turns the blocklist off.
    pub block_trackers: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            limits: Limits::default(),
            block_trackers: true,
        }
    }
}

impl Client {
    /// Creates a client with the default limits and an empty cookie jar.
    pub fn new() -> Result<Self, NetError> {
        Self::with_options(Options::default())
    }

    /// Creates a client with the given limits and an empty cookie jar.
    pub fn with_limits(limits: Limits) -> Result<Self, NetError> {
        Self::with_options(Options {
            limits,
            ..Options::default()
        })
    }

    /// Creates a client with the given options and an empty cookie jar.
    pub fn with_options(options: Options) -> Result<Self, NetError> {
        Ok(Self {
            tls: tls_config()?,
            cookies: Mutex::new(CookieStore::default()),
            limits: options.limits,
            block_trackers: options.block_trackers,
        })
    }

    /// Fetches `url` with `GET`. It follows redirects, stores the cookies that
    /// the server sends and sends the stored cookies that match each URL.
    pub async fn get(&self, url: Url) -> Result<Response, NetError> {
        self.get_with_cookies(url, true).await
    }

    /// Fetch a subresource without reading or changing the session cookie jar.
    pub async fn get_anonymous(&self, url: Url) -> Result<Response, NetError> {
        self.get_with_cookies(url, false).await
    }

    async fn get_with_cookies(&self, url: Url, use_cookies: bool) -> Result<Response, NetError> {
        let mut url = url;
        // The fragment stays in the browser. It is never sent to the server.
        url.set_fragment(None);
        let mut redirects: u8 = 0;
        loop {
            if url.scheme() != "http" && url.scheme() != "https" {
                return Err(NetError::UnsupportedScheme(url.scheme().to_owned()));
            }
            // The check runs before each request, so a redirect to a tracker is blocked too.
            if let Some(host) = url
                .host_str()
                .filter(|h| self.block_trackers && blocklist::is_blocked(h))
            {
                return Err(NetError::Blocked(host.to_owned()));
            }
            let cookie = use_cookies.then(|| self.cookie_header(&url)).flatten();
            let raw = tokio::time::timeout(
                self.limits.timeout,
                get(
                    &self.tls,
                    &url,
                    cookie.as_deref(),
                    self.limits.max_body_bytes,
                ),
            )
            .await
            .map_err(|_| NetError::Timeout)??;

            if use_cookies {
                self.store_cookies(&url, &raw.headers);
            }

            if let Some(location) = raw
                .headers
                .get(LOCATION)
                .filter(|_| is_redirect(raw.status))
            {
                if redirects >= self.limits.max_redirects {
                    return Err(NetError::TooManyRedirects);
                }
                let text = location.to_str().map_err(|_| NetError::BadRedirect)?;
                url = url.join(text).map_err(|_| NetError::BadRedirect)?;
                url.set_fragment(None);
                redirects += 1;
                continue;
            }

            let encodings = content_encodings(&raw.headers);
            let body = decode(raw.body, &encodings, self.limits.max_body_bytes)?;
            return Ok(Response {
                url,
                status: raw.status,
                headers: raw.headers,
                body: Bytes::from(body),
                redirects,
            });
        }
    }

    /// Returns the `Cookie` header value for `url`, or `None` when no cookie matches.
    fn cookie_header(&self, url: &Url) -> Option<String> {
        let store = self.cookies.lock().unwrap_or_else(|e| e.into_inner());
        let pairs: Vec<String> = store
            .get_request_values(url)
            .map(|(n, v)| format!("{n}={v}"))
            .collect();
        (!pairs.is_empty()).then(|| pairs.join("; "))
    }

    /// Stores the `Set-Cookie` headers of one response. A cookie that the
    /// store rejects, for example for a foreign domain, is dropped.
    fn store_cookies(&self, url: &Url, headers: &HeaderMap) {
        let cookies: Vec<RawCookie<'static>> = headers
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(|s| RawCookie::parse(s.to_owned()).ok())
            .collect();
        if cookies.is_empty() {
            return;
        }
        let mut store = self.cookies.lock().unwrap_or_else(|e| e.into_inner());
        store.store_response_cookies(cookies.into_iter(), url);
    }
}

fn is_redirect(status: StatusCode) -> bool {
    matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308)
}

/// The content codings of a response, in the order they were applied.
fn content_encodings(headers: &HeaderMap) -> Vec<String> {
    headers
        .get_all(http::header::CONTENT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(','))
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

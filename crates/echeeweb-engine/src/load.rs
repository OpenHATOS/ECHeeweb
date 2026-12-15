//! Document navigation and subresource loading shared by each frontend.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use blitz_dom::DocumentConfig;
use blitz_html::HtmlDocument;
use blitz_traits::net::{NetHandler, NetProvider, Request};
use echeeweb_net::{Client, NetError, Options};
use parley::FontContext;
use tokio::{runtime::Handle, sync::Notify};
use url::Url;

use crate::WebPage;

#[derive(Debug, Clone)]
pub struct Document {
    pub url: Url,
    html: String,
    #[cfg(feature = "compat-fixtures")]
    status: u16,
}

#[derive(Clone)]
pub struct Session {
    pub(crate) runtime: Handle,
    client: Arc<Client>,
    blocked: Arc<AtomicUsize>,
    block_trackers: bool,
    javascript: bool,
}

impl Session {
    pub fn new(runtime: Handle, block_trackers: bool) -> Result<Self, NetError> {
        Ok(Self {
            runtime,
            client: Arc::new(Client::with_options(Options {
                block_trackers,
                ..Options::default()
            })?),
            blocked: Arc::default(),
            block_trackers,
            javascript: false,
        })
    }

    pub fn with_javascript(mut self, enabled: bool) -> Self {
        self.javascript = enabled;
        self
    }

    pub fn blocked_count(&self) -> usize {
        self.blocked.load(Ordering::Relaxed)
    }

    fn count_blocked(&self, error: &NetError) {
        if matches!(error, NetError::Blocked(_)) {
            self.blocked.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub async fn load(&self, url: Url) -> Result<Document, NetError> {
        if url.scheme() == "echeeweb" {
            let body = match url.host_str() {
                Some("settings") if self.block_trackers => {
                    "<h1>Privacy</h1><p>Tracker blocking is on. Cookies stay in memory. Subresource requests use no cookies.</p>"
                }
                Some("settings") => {
                    "<h1>Privacy</h1><p>Tracker blocking is off. Cookies stay in memory. Subresource requests use no cookies.</p>"
                }
                _ => "<h1>ECHeeweb</h1><p>Enter an address to open a page.</p>",
            };
            return Ok(Document {
                #[cfg(feature = "compat-fixtures")]
                status: 0,
                url,
                html: format!("<!doctype html><title>ECHeeweb</title>{body}"),
            });
        }
        let mut url = url;
        for remaining in (0..=10).rev() {
            let response = self
                .client
                .get(url.clone())
                .await
                .inspect_err(|err| self.count_blocked(err))?;
            #[cfg(feature = "compat-fixtures")]
            if response.status.as_u16() == 429
                && std::env::var_os("ECHEEWEB_FIXTURE_LAYOUT").is_some()
                && let Some(dir) = std::env::var_os("ECHEEWEB_FIXTURE_CAPTURE")
            {
                let _ = std::fs::write(std::path::Path::new(&dir).join("rate-limit"), b"429");
                return Ok(Document {
                    status: 429,
                    url: response.url,
                    html: String::from("<title>Too many requests</title>"),
                });
            }
            let content_type = response
                .header(http::header::CONTENT_TYPE)
                .unwrap_or_default();
            let charset = content_type
                .split(';')
                .skip(1)
                .find_map(|part| part.trim().strip_prefix("charset="));
            let html = match charset
                .map(|name| name.trim_matches('"').to_ascii_lowercase())
                .as_deref()
            {
                Some("iso-8859-1" | "latin1" | "windows-1252") => {
                    response.body.iter().map(|&byte| char::from(byte)).collect()
                }
                _ => String::from_utf8_lossy(&response.body).into_owned(),
            };
            if let Some(target) = immediate_refresh(&html, &response.url, self.javascript) {
                if remaining == 0 || target == response.url {
                    return Err(NetError::TooManyRedirects);
                }
                url = target;
                continue;
            }
            return Ok(Document {
                #[cfg(feature = "compat-fixtures")]
                status: response.status.as_u16(),
                url: response.url,
                html,
            });
        }
        Err(NetError::TooManyRedirects)
    }

    pub(crate) async fn script_source(&self, url: Url) -> Result<String, String> {
        let response = self
            .client
            .get_anonymous(url)
            .await
            .inspect_err(|error| self.count_blocked(error))
            .map_err(|error| error.to_string())?;
        if !response.status.is_success() || response.body.len() > 128 * 1024 {
            return Err("Cannot load script or script exceeds 128 KiB".into());
        }
        Ok(String::from_utf8_lossy(&response.body).into_owned())
    }

    pub async fn load_for_window(&self, url: Url) -> Document {
        let result = tokio::time::timeout(Duration::from_secs(30), self.load(url.clone()))
            .await
            .unwrap_or(Err(NetError::Timeout));
        match result {
            Ok(doc) => doc,
            Err(error) => {
                let error = error
                    .to_string()
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;");
                Document {
                    #[cfg(feature = "compat-fixtures")]
                    status: 0,
                    url,
                    html: format!(
                        "<!doctype html><title>Cannot load page</title><h1>Cannot load page</h1><p>{error}</p>"
                    ),
                }
            }
        }
    }
}

// Detect immediate refreshes before the page starts any subresource loads.
fn immediate_refresh(html: &str, url: &Url, javascript: bool) -> Option<Url> {
    if !html
        .as_bytes()
        .windows(7)
        .any(|bytes| bytes.eq_ignore_ascii_case(b"refresh"))
    {
        return None;
    }
    let document = HtmlDocument::from_html(html, DocumentConfig::default());
    let selector = if javascript {
        "meta[http-equiv='refresh' i]:not(noscript *)"
    } else {
        "meta[http-equiv='refresh' i]"
    };
    for id in document.query_selector_all(selector).ok()? {
        let Some(content) = document
            .get_node(id)
            .and_then(|node| node.element_data())
            .and_then(|element| element.attr(blitz_dom::local_name!("content")))
        else {
            continue;
        };
        let Some((delay, directive)) = content.split_once(';') else {
            continue;
        };
        if delay.trim().parse::<u32>() != Ok(0) {
            continue;
        }
        let Some((name, target)) = directive.split_once('=') else {
            continue;
        };
        if !name.trim().eq_ignore_ascii_case("url") {
            continue;
        }
        let target = target.trim().trim_matches(['\'', '"']);
        if target.is_empty() {
            continue;
        }
        if let Ok(target) = url.join(target)
            && matches!(target.scheme(), "http" | "https")
        {
            return Some(target);
        }
    }
    None
}

#[cfg(test)]
mod refresh_tests {
    use super::*;

    #[test]
    fn follows_noscript_refresh_only_when_scripts_are_off() {
        let url = Url::parse("https://example.test/start").unwrap();
        let html = r#"<noscript><meta content="0; URL='/next?a=1&amp;b=2'" http-equiv="REFRESH"></noscript>"#;
        assert_eq!(
            immediate_refresh(html, &url, false).unwrap().as_str(),
            "https://example.test/next?a=1&b=2"
        );
        assert!(immediate_refresh(html, &url, true).is_none());
    }

    #[test]
    fn ignores_delayed_refreshes_and_non_web_targets() {
        let url = Url::parse("https://example.test/start").unwrap();
        for content in ["5;url=/next", "0;url=file:///tmp/test"] {
            let html = format!(r#"<meta http-equiv="refresh" content="{content}">"#);
            assert!(immediate_refresh(&html, &url, false).is_none());
        }
    }
}

#[derive(Default)]
pub(crate) struct Resources {
    pending: AtomicUsize,
    completed: AtomicUsize,
    changed: Notify,
    closed: AtomicBool,
    cancel: Notify,
}

impl Resources {
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.cancel.notify_waiters();
    }

    pub(crate) fn is_pending(&self) -> bool {
        self.pending.load(Ordering::Acquire) != 0
    }
}

struct Pending(Arc<Resources>);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.completed.fetch_add(1, Ordering::Release);
        self.0.pending.fetch_sub(1, Ordering::Release);
        self.0.changed.notify_one();
    }
}

struct Subresources {
    session: Session,
    state: Arc<Resources>,
}

impl NetProvider for Subresources {
    fn fetch(&self, _doc_id: usize, request: Request, handler: Box<dyn NetHandler>) {
        let url = request.url;
        if request.method != http::Method::GET {
            handler.error(
                url.to_string(),
                "Unsupported resource request method".into(),
            );
            return;
        }
        if self
            .state
            .pending
            .try_update(Ordering::AcqRel, Ordering::Acquire, |pending| {
                (pending < 32).then_some(pending + 1)
            })
            .is_err()
        {
            handler.error(url.to_string(), "Too many pending resources".into());
            return;
        }
        let pending = Pending(self.state.clone());
        let session = self.session.clone();
        self.session.runtime.spawn(async move {
            let cancelled = pending.0.cancel.notified();
            if pending.0.closed.load(Ordering::Acquire) {
                return;
            }
            if request
                .signal
                .as_ref()
                .is_some_and(|signal| signal.aborted())
            {
                handler.error(url.to_string(), "Resource request cancelled".into());
                return;
            }
            let response = tokio::select! {
                _ = cancelled => return,
                response = session.client.get_anonymous(url.clone()) => response,
            };
            match response {
                Ok(response) if response.status.is_success() => {
                    handler.bytes(response.url.to_string(), response.body)
                }
                Ok(response) => handler.error(url.to_string(), format!("HTTP {}", response.status)),
                Err(error) => {
                    session.count_blocked(&error);
                    handler.error(url.to_string(), error.to_string());
                }
            }
        });
    }
}

pub async fn build_page(
    doc: &Document,
    session: &Session,
    fonts: FontContext,
    width: u32,
    height: u32,
    scale: f32,
) -> WebPage {
    let state = Arc::new(Resources::default());
    let provider = Arc::new(Subresources {
        session: session.clone(),
        state: state.clone(),
    });
    let mut page = WebPage::from_html(
        doc.url.clone(),
        &doc.html,
        width,
        height,
        scale,
        provider,
        fonts,
        session.javascript,
    );
    #[cfg(feature = "compat-fixtures")]
    {
        page.fixture_status = doc.status;
    }
    page.resources = state;
    if session.javascript {
        page.start_scripts(session).await;
    }
    page
}

pub async fn settle(
    page: &mut WebPage,
    timeout: Duration,
) -> Result<(), tokio::time::error::Elapsed> {
    let state = page.resources.clone();
    tokio::time::timeout(timeout, async {
        loop {
            let changed = state.changed.notified();
            let completed = state.completed.load(Ordering::Acquire);
            page.poll_and_resolve();
            if state.is_pending() {
                changed.await;
            } else if completed == state.completed.load(Ordering::Acquire) {
                break;
            }
        }
    })
    .await
}

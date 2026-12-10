//! Document navigation and subresource loading shared by each frontend.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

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
                url,
                html: format!("<!doctype html><title>ECHeeweb</title>{body}"),
            });
        }
        let response = self
            .client
            .get(url)
            .await
            .inspect_err(|err| self.count_blocked(err))?;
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
        Ok(Document {
            url: response.url,
            html,
        })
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
                    url,
                    html: format!(
                        "<!doctype html><title>Cannot load page</title><h1>Cannot load page</h1><p>{error}</p>"
                    ),
                }
            }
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
    );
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

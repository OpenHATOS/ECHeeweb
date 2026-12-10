//! Page loading: fetch the main document (a `Send` step that runs on the async
//! runtime) and build a [`WebPage`] from it (a sync step for the UI thread).

use std::sync::Arc;
use std::time::{Duration, Instant};

use echeeweb_core::{BrowserError, PrivacySettings};
use echeeweb_engine::WebPage;
use echeeweb_net::NetClient;
use parley::FontContext;
use url::Url;

/// A fetched main document, ready to turn into a page.
#[derive(Debug, Clone)]
pub struct Document {
    pub url: Url,
    pub html: String,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn shell_page(title: &str, accent: &str, body: &str) -> String {
    format!(
        "<!doctype html><html><head><title>{title}</title>\
         <style>body{{font-family:sans-serif;margin:48px auto;max-width:720px;color:#1f2937}}\
         h1{{color:{accent}}}</style></head><body>{body}</body></html>"
    )
}

/// Built-in `echeeweb://` pages, served from memory with no network request.
#[must_use]
pub fn internal_page(url: &Url, settings: &PrivacySettings) -> Option<Document> {
    if url.scheme() != "echeeweb" {
        return None;
    }
    let onoff = |b: bool| if b { "On" } else { "Off" };
    let body = match url.host_str().unwrap_or("") {
        "settings" => format!(
            "<h1>Settings</h1>\
             <p>Privacy and security settings. Each setting is on by default.</p>\
             <ul>\
             <li><b>Block trackers: {}.</b> Blocks known advertising and tracking domains before the request leaves this computer.</li>\
             <li><b>Block third-party cookies: {}.</b> Stops sites that you did not visit from storing cookies.</li>\
             <li><b>JavaScript: {}.</b> Lets web pages run scripts.</li>\
             <li><b>Strict referrer: {}.</b> Sends only the origin to other sites.</li>\
             </ul>",
            onoff(settings.block_trackers),
            onoff(settings.block_third_party_cookies),
            onoff(settings.javascript_enabled),
            onoff(settings.strict_referrer),
        ),
        "about" => format!(
            "<h1>ECHeeweb {}</h1><p>A free, open-source, private web browser written in Rust.</p>",
            env!("CARGO_PKG_VERSION")
        ),
        _ => "<h1>ECHeeweb</h1>\
              <p>A private web browser. This page makes no network request.</p>\
              <p>Type an address in the bar above and press Enter.</p>"
            .to_string(),
    };
    Some(Document {
        url: url.clone(),
        html: shell_page("ECHeeweb", "#1e3a5f", &body),
    })
}

fn error_document(url: &Url, err: &BrowserError) -> Document {
    let body = format!(
        "<h1>Cannot load this page</h1><p>{}</p><p><code>{}</code></p>",
        escape(&err.to_string()),
        escape(url.as_str())
    );
    Document {
        url: url.clone(),
        html: shell_page("Cannot load page", "#b91c1c", &body),
    }
}

fn decode_html(body: &[u8], content_type: Option<&str>) -> String {
    let charset = content_type
        .and_then(|ct| {
            ct.split(';')
                .skip(1)
                .find_map(|p| p.trim().strip_prefix("charset="))
        })
        .map(|c| c.trim_matches('"').to_ascii_lowercase());
    match charset.as_deref() {
        Some("iso-8859-1" | "latin1" | "windows-1252") => {
            body.iter().map(|&b| char::from(b)).collect()
        }
        _ => String::from_utf8_lossy(body).into_owned(),
    }
}

/// Fetch the main document for `url`. Errors become an in-page error document,
/// so the user always sees a result.
pub async fn fetch_document(client: NetClient, settings: PrivacySettings, url: Url) -> Document {
    if let Some(doc) = internal_page(&url, &settings) {
        return doc;
    }
    client.reset_blocked_count();
    match client.fetch_url(url.clone()).await {
        Ok(resp) => Document {
            url: resp.final_url.clone(),
            html: decode_html(&resp.body, resp.content_type.as_deref()),
        },
        Err(err) => error_document(&url, &err),
    }
}

/// Build a laid-out page from a fetched document.
#[must_use]
pub fn build_page(
    doc: &Document,
    client: &NetClient,
    settings: &PrivacySettings,
    font_ctx: FontContext,
    width: u32,
    height: u32,
    scale: f32,
) -> WebPage {
    WebPage::from_html(
        doc.url.clone(),
        &doc.html,
        width,
        height,
        scale,
        Arc::new(client.clone()),
        font_ctx,
        settings.javascript_enabled,
    )
}

/// Poll the page until its critical resources arrive or `timeout` passes.
pub async fn settle(page: &mut WebPage, timeout: Duration) {
    let start = Instant::now();
    loop {
        page.poll_and_resolve();
        if !page.has_pending_critical_resources() || start.elapsed() > timeout {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Let late images land, then settle once more.
    for _ in 0..10 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        page.poll_and_resolve();
        if start.elapsed() > timeout {
            break;
        }
    }
}

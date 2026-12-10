//! Core types, privacy settings, navigation history, and URL helpers for ECHeeweb.

use thiserror::Error;
use url::Url;

/// User-visible privacy and security settings.
///
/// Defaults follow `PRD-0001-R1` through `PRD-0001-R5`: private and secure by
/// default, with every toggle visible and explained in `echeeweb://settings`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivacySettings {
    /// Block known advertising and tracking domains before sending requests.
    pub block_trackers: bool,
    /// Block third-party cookies on subresource requests.
    pub block_third_party_cookies: bool,
    /// Allow web pages to execute JavaScript.
    pub javascript_enabled: bool,
    /// Send only the origin on cross-origin requests and never downgrade HTTPS.
    pub strict_referrer: bool,
}

impl Default for PrivacySettings {
    fn default() -> Self {
        Self {
            block_trackers: true,
            block_third_party_cookies: true,
            javascript_enabled: true,
            strict_referrer: true,
        }
    }
}

/// A recorded network request or blocked attempt (used by the chrome badge and
/// future DevTools Network panel).
#[derive(Debug, Clone)]
pub struct NetworkEvent {
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub blocked: bool,
    pub bytes: usize,
    pub error: Option<String>,
}

/// Shared error type across ECHeeweb crates.
#[derive(Debug, Error)]
pub enum BrowserError {
    #[error("invalid URL: {0}")]
    InvalidUrl(#[from] url::ParseError),
    #[error("network error: {0}")]
    Network(String),
    #[error("TLS certificate or handshake error: {0}")]
    Tls(String),
    #[error("blocked by privacy filter: {0}")]
    Blocked(String),
    #[error("unsupported URL scheme: {0}")]
    UnsupportedScheme(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// One entry in a tab's navigation history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryEntry {
    pub url: Url,
    pub title: String,
}

/// Back/forward navigation history stack for a browser tab.
#[derive(Debug, Clone, Default)]
pub struct HistoryStack {
    entries: Vec<HistoryEntry>,
    index: Option<usize>,
}

impl HistoryStack {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Push a new navigation target, truncating any forward entries.
    pub fn push(&mut self, url: Url, title: impl Into<String>) {
        let title = title.into();
        if let Some(idx) = self.index {
            self.entries.truncate(idx + 1);
        }
        self.entries.push(HistoryEntry { url, title });
        self.index = Some(self.entries.len() - 1);
    }

    /// Update the title of the current entry.
    pub fn set_current_title(&mut self, title: impl Into<String>) {
        if let Some(entry) = self.current_mut() {
            entry.title = title.into();
        }
    }

    #[must_use]
    pub fn current(&self) -> Option<&HistoryEntry> {
        self.index.and_then(|i| self.entries.get(i))
    }

    fn current_mut(&mut self) -> Option<&mut HistoryEntry> {
        self.index.and_then(|i| self.entries.get_mut(i))
    }

    #[must_use]
    pub fn can_go_back(&self) -> bool {
        self.index.is_some_and(|i| i > 0)
    }

    #[must_use]
    pub fn can_go_forward(&self) -> bool {
        self.index.is_some_and(|i| i + 1 < self.entries.len())
    }

    pub fn go_back(&mut self) -> Option<&HistoryEntry> {
        if self.can_go_back() {
            if let Some(i) = &mut self.index {
                *i -= 1;
            }
            self.current()
        } else {
            None
        }
    }

    pub fn go_forward(&mut self) -> Option<&HistoryEntry> {
        if self.can_go_forward() {
            if let Some(i) = &mut self.index {
                *i += 1;
            }
            self.current()
        } else {
            None
        }
    }
}

/// Normalize user address-bar input into a valid [`Url`].
///
/// - Recognizes `echeeweb://`, `about:`, `file://`, `http://`, and `https://`.
/// - Upgrades protocol-relative `//host/path` to `https://host/path`.
/// - Prepends `https://` to bare hostnames such as `slashdot.org`.
pub fn normalize_url_input(raw: &str) -> Result<Url, url::ParseError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "about:blank" {
        return Url::parse("echeeweb://newtab");
    }
    if let Some(rest) = trimmed.strip_prefix("//") {
        return Url::parse(&format!("https://{rest}"));
    }
    if trimmed.contains("://") || trimmed.starts_with("about:") || trimmed.starts_with("data:") {
        return Url::parse(trimmed);
    }
    Url::parse(&format!("https://{trimmed}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_defaults_are_strict() {
        let s = PrivacySettings::default();
        assert!(s.block_trackers);
        assert!(s.block_third_party_cookies);
        assert!(s.strict_referrer);
    }

    #[test]
    fn normalize_bare_domain_adds_https() {
        let u = normalize_url_input("slashdot.org").unwrap();
        assert_eq!(u.as_str(), "https://slashdot.org/");
    }

    #[test]
    fn normalize_protocol_relative_adds_https() {
        let u = normalize_url_input("//a.fsdn.com/sd/classic.css").unwrap();
        assert_eq!(u.as_str(), "https://a.fsdn.com/sd/classic.css");
    }

    #[test]
    fn history_back_forward_and_truncate() {
        let mut h = HistoryStack::new();
        assert!(!h.can_go_back());
        assert!(!h.can_go_forward());

        h.push(Url::parse("https://example.com/1").unwrap(), "One");
        h.push(Url::parse("https://example.com/2").unwrap(), "Two");
        h.push(Url::parse("https://example.com/3").unwrap(), "Three");

        assert!(h.can_go_back());
        assert!(!h.can_go_forward());
        assert_eq!(h.go_back().unwrap().title, "Two");
        assert!(h.can_go_forward());
        h.push(Url::parse("https://example.com/4").unwrap(), "Four");
        assert!(!h.can_go_forward());
        assert_eq!(h.current().unwrap().title, "Four");
    }
}

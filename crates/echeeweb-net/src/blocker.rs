//! Default-on pure-Rust tracker and advertising request blocker (`PRD-0001-R2`).

use url::Url;

/// Built-in list of well-known tracking and advertising domains blocked by
/// default. Subdomains of each listed domain are also blocked.
const DEFAULT_BLOCKED_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "google-analytics.com",
    "googletagmanager.com",
    "googleadservices.com",
    "googletagservices.com",
    "adtrafficquality.google",
    "adnxs.com",
    "adnxs-simple.com",
    "amazon-adsystem.com",
    "criteo.com",
    "criteo.net",
    "pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "openxcdn.net",
    "moatads.com",
    "adsafeprotected.com",
    "doubleverify.com",
    "taboola.com",
    "outbrain.com",
    "scorecardresearch.com",
    "quantserve.com",
    "cloudflareinsights.com",
    "lijit.com",
    "btloader.com",
    "btmessage.com",
    "crsspxl.com",
    "pro-market.net",
    "indexww.com",
    "smartadserver.com",
    "tapad.com",
    "sharethrough.com",
    "sharethru.com",
    "pghub.io",
    "33across.com",
    "permutive.app",
    "id5-sync.com",
    "uidapi.com",
    "euid.eu",
    "im-apps.net",
    "creativecdn.com",
    "crwdcntrl.net",
    "trustarc.com",
    "truste.com",
    "consentmanager.net",
    "4dex.io",
    "s-onetag.com",
    "2mdn.net",
    "ml314.com",
    "stack-sonar.com",
    "6sc.co",
    "adrta.com",
    "ybp.yahoo.com",
    "bing.com",
    "licdn.com",
    "inmobi.com",
    "inmobicdn.net",
    "html-load.com",
    "content-loader.com",
    "css-load.com",
    "07c225f3.online",
    "error-report.com",
    "report-uri.com",
];

/// Pure-Rust request filter that matches known tracker/ad domains.
#[derive(Debug, Clone, Default)]
pub struct TrackerBlocker;

impl TrackerBlocker {
    #[must_use]
    pub fn new() -> Self {
        Self
    }

    /// Returns `true` when `url` matches a blocked tracking/advertising domain.
    #[must_use]
    pub fn is_blocked(&self, url: &Url) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        DEFAULT_BLOCKED_DOMAINS
            .iter()
            .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_known_trackers_and_subdomains() {
        let blocker = TrackerBlocker::new();
        assert!(blocker.is_blocked(
            &Url::parse("https://securepubads.g.doubleclick.net/tag/js/gpt.js").unwrap()
        ));
        assert!(
            blocker
                .is_blocked(&Url::parse("https://www.google-analytics.com/analytics.js").unwrap())
        );
        assert!(blocker.is_blocked(
            &Url::parse("https://static.cloudflareinsights.com/beacon.min.js").unwrap()
        ));
    }

    #[test]
    fn allows_first_party_and_content_cdns() {
        let blocker = TrackerBlocker::new();
        assert!(!blocker.is_blocked(&Url::parse("https://slashdot.org/").unwrap()));
        assert!(!blocker.is_blocked(&Url::parse("https://a.fsdn.com/sd/classic.css").unwrap()));
        assert!(
            !blocker.is_blocked(&Url::parse("https://a.fsdn.com/sd/topics/ai_64.png").unwrap())
        );
    }
}

//! The built-in tracker blocklist (PRD-0001-R2, RFC-0001-R7).
//!
//! **Source and license.** The list is written for ECHeeweb. It holds the
//! public domain names of well-known tracking, analytics and advertising
//! services. It is a list of facts and it copies no other list. It is
//! licensed MIT OR Apache-2.0, like the rest of the code. A larger list from
//! a permissive source is planned after the MVP. Its source and license must
//! be recorded here when it is added.
//!
//! A domain on the list also blocks its subdomains. Only whole labels match,
//! so `notdoubleclick.net` is not blocked.

/// The blocked domains. Each entry blocks the domain and its subdomains.
const TRACKERS: &[&str] = &[
    "2mdn.net",
    "adnxs.com",
    "adservice.google.com",
    "amplitude.com",
    "bat.bing.com",
    "bluekai.com",
    "chartbeat.com",
    "clarity.ms",
    "connect.facebook.net",
    "criteo.com",
    "crazyegg.com",
    "demdex.net",
    "doubleclick.net",
    "fullstory.com",
    "googleadservices.com",
    "google-analytics.com",
    "googlesyndication.com",
    "googletagmanager.com",
    "googletagservices.com",
    "hotjar.com",
    "mixpanel.com",
    "mouseflow.com",
    "omtrdc.net",
    "openx.net",
    "outbrain.com",
    "pubmatic.com",
    "quantserve.com",
    "rubiconproject.com",
    "scorecardresearch.com",
    "segment.com",
    "segment.io",
    "taboola.com",
];

/// Returns `true` when `host` is a blocked domain or a subdomain of one.
///
/// The comparison ignores case and a trailing dot in the host.
pub fn is_blocked(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    TRACKERS.iter().any(|domain| {
        host == *domain
            || (host.len() > domain.len()
                && host.ends_with(domain)
                && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
    })
}

#[cfg(test)]
mod tests {
    use super::is_blocked;

    #[test]
    fn exact_domain_is_blocked() {
        assert!(is_blocked("doubleclick.net"));
    }

    #[test]
    fn subdomain_is_blocked() {
        assert!(is_blocked("ad.doubleclick.net"));
        assert!(is_blocked("a.b.google-analytics.com"));
    }

    #[test]
    fn case_and_trailing_dot_are_ignored() {
        assert!(is_blocked("AD.DoubleClick.NET."));
    }

    #[test]
    fn partial_label_is_not_blocked() {
        assert!(!is_blocked("notdoubleclick.net"));
        assert!(!is_blocked("doubleclick.net.example.org"));
    }

    #[test]
    fn unrelated_host_is_not_blocked() {
        assert!(!is_blocked("example.com"));
        assert!(!is_blocked("localhost"));
    }
}

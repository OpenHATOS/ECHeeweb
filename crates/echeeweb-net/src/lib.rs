//! The network stack of ECHeeweb. All network requests of the browser go
//! through this crate (RFC-0001-R6): HTTP, TLS with `rustls` and the
//! `rustls-rustcrypto` provider, redirects, cookies and the blocklist.
//!
//! The API is empty. RFC-0001 (headless engine architecture) gives the design,
//! and plan milestones M1 to M4 add the code.

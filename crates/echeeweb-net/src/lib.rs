//! The network stack of ECHeeweb. All network requests of the browser go
//! through this crate (RFC-0001-R6): HTTP, TLS with `rustls` and the
//! `rustls-rustcrypto` provider, redirects, compression and the cookie jar.
//!
//! The MVP client sends `GET` requests only, because the engine needs page
//! and subresource loads. It opens one connection for each request and does
//! not keep a pool. The blocklist (RFC-0001-R7) is added in M1.3.
//!
//! Certificate checks are always on (RFC-0001-R8). The client has no option
//! that turns them off.

mod client;
mod decode;
mod transport;

pub use client::{Client, Limits, NetError, Response};

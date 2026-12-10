# Changelog

All notable changes to ECHeeweb are recorded in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- MVP browser window (`cargo run -p echeeweb`) with tabs, an address bar, back,
  forward, reload, scrolling and link clicks. It loads `https://slashdot.org/`.
- `echeeweb --screenshot URL OUT.png` renders a page without a window.
- `scripts/window-screenshot.sh` captures the real window in a private
  headless Weston compositor.
- `justfile` with recipes for the CI checks, including ShellCheck.
- ShellCheck job in continuous integration.
- Crates `echeeweb-core`, `echeeweb-net`, `echeeweb-engine` and `echeeweb-js`.
- Pure-Rust HTTP/1.1 and HTTP/2 client with `rustls` and `rustls-rustcrypto`,
  and gzip, deflate, Brotli and zstd decoding.
- Default-on tracker request blocker, and the `echeeweb://newtab`,
  `echeeweb://settings` and `echeeweb://about` pages.
- Page engine built from Servo and Blitz parts: `html5ever`, `stylo`, `taffy`,
  `parley` and a `vello_cpu` renderer.
- `JsEngine` trait with a `boa_engine` backend.
- Cargo workspace with the `xtask` helper.
- `cargo xtask native-check`, which compares `native-exceptions.toml` with the
  dependency graph of eight targets.
- `cargo xtask native-report`, which writes the native-code register page.
- Continuous integration for formatting, clippy, tests, cargo-deny and the
  native-code checks, on Linux, Windows and macOS, and a HATOS musl build.
- Documentation website, built with Astro Starlight.
- Contributing guide, Code of Conduct and security policy.

### Changed

- The code license changed from GPL-2.0 to MIT OR Apache-2.0.
- `cargo xtask native-check` ignores optional dependency edges that no active
  feature turns on.
- `deny.toml` allows the BSL-1.0 and CDLA-Permissive-2.0 licenses, and lists
  two temporary advisory exceptions for unmaintained crates (`paste`,
  `ttf-parser`).

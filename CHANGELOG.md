# Changelog

All notable changes to ECHeeweb are recorded in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- Cargo workspace with a placeholder `echeeweb` binary, and the `xtask` helper.
- `cargo xtask native-check`, which compares `native-exceptions.toml` with the
  dependency graph of eight targets.
- `cargo xtask native-report`, which writes the native-code register page.
- Continuous integration for formatting, clippy, tests, cargo-deny and the
  native-code checks, on Linux, Windows and macOS, and a HATOS musl build.
- Documentation website, built with Astro Starlight.
- Contributing guide, Code of Conduct and security policy.

### Changed

- The code license changed from GPL-2.0 to MIT OR Apache-2.0.

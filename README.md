# ECHeeweb

A combat helmet for the internet.

ECHeeweb is a free, open-source, cross-platform web browser written in Rust.
It protects privacy and security by default. It gives website developers
advanced tools, and it offers optional API and MCP servers for automation and
testing. Its headless mode supports CI/CD, and it is compatible with
Playwright. ECHeeweb works alone. When it runs on the same system as
[Zorva](https://github.com/OpenHATOS/zorva), it can use extra functions.

HATOS is the first-class platform for ECHeeweb. Linux, Windows and macOS are
also supported.

- [Mission](docs/MISSION.md): why ECHeeweb exists and how design decisions are made.
- [AGENTS.md](AGENTS.md): rules for contributors and AI agents.
- [Design documents (wiki)](https://github.com/OpenHATOS/ECHeeweb/wiki): PRDs, ADRs, RFCs and research.

## Layout

| Path | Contents |
|------|----------|
| `crates/` | Rust crates of the browser (one Cargo workspace) |
| `xtask/` | Build and check tasks, such as `cargo xtask native-check` |
| `web/` | Documentation website, made with Astro Starlight |
| `docs/` | Project documents that stay in this repository, and templates |
| `native-exceptions.toml` | Register of native (non-Rust) code in the shipped binaries |

## License

ECHeeweb code is licensed under either of

- [Apache License, Version 2.0](LICENSE-APACHE)
- [MIT license](LICENSE-MIT)

at your option.

The documentation content in `web/src/content/` is licensed under
[CC BY 4.0](web/LICENSE-CC-BY-4.0). The website code in `web/` is licensed
under the MIT license.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/header-dark.svg">
  <img src="assets/header.svg" alt="ECHeeweb banner: a combat helmet for the internet" width="100%">
</picture>

[![CI](https://github.com/OpenHATOS/ECHeeweb/actions/workflows/ci.yml/badge.svg)](https://github.com/OpenHATOS/ECHeeweb/actions/workflows/ci.yml) [![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-2563EB.svg)](#-license) [![Documentation](https://img.shields.io/badge/docs-website-06B6D4.svg)](https://openhatos.github.io/ECHeeweb/) [![Rust 1.100.0](https://img.shields.io/badge/rust-1.100.0-1E3A5F.svg)](rust-toolchain.toml)

ECHeeweb is a free, open-source, private web browser written in Rust.

ECHeeweb protects your privacy by default. It gives developers and test engineers useful tools. It does not need a server of its own.

> **Status: early MVP.** The browser opens a window, loads secure web pages and renders them on the CPU, for example `https://slashdot.org/`. Many web features are not ready yet. See the [browsing guide](https://openhatos.github.io/ECHeeweb/browsing/overview/).

## ✨ Features

- 🔒 **Privacy by default** (planned). No telemetry. Each optional feature has a visible setting.
- 🧑‍💻 **Developer tools** (planned). Inspect pages, network requests, storage and scripts.
- 🤖 **Optional automation** (planned). An API server, an MCP server and headless mode. All are off until you turn them on.
- 🧪 **Playwright compatibility** (planned) for browser tests in CI.
- 🦀 **Pure Rust, checked.** Native code is listed in a register. CI fails when the list and the dependencies do not match.
- 🧩 **Optional Zorva integration.** Extra functions appear when Zorva runs on the same system. ECHeeweb never needs Zorva.

## 🚀 Quick Start

```bash
git clone https://github.com/OpenHATOS/ECHeeweb.git
cd ECHeeweb
cargo run -p echeeweb --release -- https://slashdot.org/
cargo test --workspace
cargo xtask native-check
```

The first command builds the browser and opens a window at the address. The build takes several minutes the first time.

## 📋 Table of Contents

- [Features](#-features)
- [Quick Start](#-quick-start)
- [Why ECHeeweb?](#-why-echeeweb)
- [Installation](#-installation)
- [Usage](#-usage)
- [API Reference](#-api-reference)
- [Contributing](#-contributing)
- [License](#-license)
- [Acknowledgements](#-acknowledgements)

## 💡 Why ECHeeweb?

Many free browsers earn money from your data or from ads. Many browser tools also rely on one vendor's private protocol. ECHeeweb works another way.

- Privacy settings are on by default, and you can see each one.
- Automation uses open standards, such as WebDriver BiDi.
- The code is Rust. Each piece of native code is listed and tracked.

HATOS is the first platform for ECHeeweb. Linux, Windows and macOS also work.

## 📦 Installation

### Prerequisites

- **Rust** from [rustup](https://rustup.rs/). The file `rust-toolchain.toml` pins Rust 1.100.0. rustup installs it the first time you use it.
- **Python 3**, for the build script of the `stylo` crate. It runs at build time only.
- **cargo-deny** for the license and advisory check: `cargo install cargo-deny`.
- **Node.js 24** for the documentation website only.

### Build the workspace

```bash
cargo build --workspace
```

<details>
<summary>Platform notes</summary>

- **Linux, Windows and macOS:** use the same commands. CI runs the tests on all three.
- **HATOS (x86-64, musl):** add the target, then build the shipped crates:

  ```bash
  rustup target add x86_64-unknown-linux-musl
  cargo build --workspace --exclude xtask --target x86_64-unknown-linux-musl
  ```

</details>

### Build the documentation website

```bash
cd web
npm ci
npm run build
```

## 🔧 Usage

Check the native code, and keep the generated page up to date:

```bash
cargo xtask native-check
cargo xtask native-report
cargo xtask native-report --check
```

| Command | What it does |
|---------|--------------|
| `cargo xtask native-check` | Compares `native-exceptions.toml` with the dependencies for eight targets |
| `cargo xtask native-report` | Writes `web/src/content/docs/reference/native-code.md` |
| `cargo xtask native-report --check` | Fails when that page is out of date |
| `cargo test --workspace` | Runs the unit and integration tests |
| `cargo clippy --workspace --all-targets -- -D warnings` | Lints the code and treats warnings as errors |

## 📚 API Reference

There is no browser or automation API reference yet. The [documentation website](https://openhatos.github.io/ECHeeweb/) has a reference section for the planned content. The design documents, with the requirements and decisions, are in the [wiki](https://github.com/OpenHATOS/ECHeeweb/wiki).

## 🤝 Contributing

We are glad you are here. Welcome, and thank you for your interest in ECHeeweb. Read [CONTRIBUTING.md](CONTRIBUTING.md) before you change the code. It lists the checks to run and the rules for native code and documentation.

### 💬 Get support

Ask questions and share ideas in [GitHub Discussions](https://github.com/OpenHATOS/ECHeeweb/discussions). Report problems in a [GitHub issue](https://github.com/OpenHATOS/ECHeeweb/issues), and say what you tried and what happened. Please also follow the [Code of Conduct](CODE_OF_CONDUCT.md).

### 🔐 Report a security problem

Report security problems privately, through the [advisory form](https://github.com/OpenHATOS/ECHeeweb/security/advisories/new). The full policy is in [SECURITY.md](SECURITY.md).

## 📄 License

ECHeeweb code is licensed under either [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your option.

The documentation in `web/src/content/` is licensed under [CC BY 4.0](web/LICENSE-CC-BY-4.0). The website code in `web/` is licensed under the MIT license.

## 🙏 Acknowledgements

- The [Servo](https://servo.org/) project. ECHeeweb reuses parts of its engine, as [ADR-0004](https://github.com/OpenHATOS/ECHeeweb/wiki/ADR-0004-Engine-Built-From-Servo-Components) describes.
- The [iced](https://iced.rs/) project, which provides the user interface toolkit.
- [HATOS](https://github.com/OpenHATOS/hatos), the platform that ECHeeweb targets first.
- The [Contributor Covenant](https://www.contributor-covenant.org/), whose text the Code of Conduct adapts.

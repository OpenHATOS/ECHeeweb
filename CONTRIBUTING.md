# Contributing to ECHeeweb

Thank you for your interest in ECHeeweb. This guide describes how to build
and check the code, and how to propose changes.

Read these two documents first:

- [docs/MISSION.md](docs/MISSION.md): the purpose of ECHeeweb and the order
  of its design principles.
- [AGENTS.md](AGENTS.md): the rules that apply to every change, for people
  and for AI agents.

## Rules that apply to every change

- **Pure Rust.** Shipped code is Rust. Native code needs an entry in
  `native-exceptions.toml` and a `native-exception` issue, in the same commit.
- **Private by default.** Do not add telemetry, crash reports or update
  checks that are on by default.
- **Automation is off by default.** Automation endpoints bind to loopback and
  need a token or a socket permission.
- **Zorva is optional.** No feature may require Zorva.
- **HATOS first.** A feature must work on HATOS, on x86-64, without a GPU.
- **License.** New code is MIT OR Apache-2.0. Check each new dependency against
  `deny.toml`.

## Set up your environment

1. Install [rustup](https://rustup.rs/). The file `rust-toolchain.toml` pins
   Rust 1.100.0, and rustup installs it the first time you run a Cargo command.
2. Clone the repository and change to its folder.
3. Install Python 3. The build script of the `stylo` crate uses it to
   generate code. It runs at build time only.
4. For the documentation website only, install Node.js 24.
5. For the license and advisory check, install cargo-deny:
   `cargo install cargo-deny`.

## Run the checks

Run these commands before you commit. CI runs the same checks.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cargo xtask native-check
cargo xtask native-report --check
git ls-files -z '*.sh' | xargs -0 shellcheck
```

If you have [just](https://just.systems/) installed, `just check` runs all of
these checks. Run `just` to list the other recipes. The shell script check
needs [ShellCheck](https://www.shellcheck.net/): `sudo dnf install ShellCheck`.

If you change the documentation website, also run:

```bash
cd web
npm ci
npm run build
```

## Check the browser window

To see the real window, capture it with `scripts/window-screenshot.sh`. The
script starts a private headless Weston compositor, runs the browser in it,
and saves a PNG. It does not touch your desktop session. Mutter (GNOME) does
not let other programs read the screen, so tools such as `grim` do not work
there.

```bash
cargo build -p echeeweb --release
scripts/window-screenshot.sh https://slashdot.org/ slashdot.png 10
```

The arguments are the address, the output file, the seconds to wait, and an
optional width and height. You need `weston` (version 15 or later) installed.
To render a page without a window, use `echeeweb --screenshot URL OUT.png`.

## Add a native dependency

1. Add a register entry to `native-exceptions.toml`. Give it an `NX-` id, the
   crate name, the versions, the kind, the platforms, the reason, and the
   planned replacement.
2. Open a [native-exception issue](https://github.com/OpenHATOS/ECHeeweb/issues/new/choose).
   Put its URL in the register entry.
3. Run `cargo xtask native-report` and commit the regenerated page with the
   dependency.

`cargo xtask native-check` fails when the register and the dependency graph
do not agree. Read its output to find the missing or stale entry.

## Update the documentation

- **Website (`web/`).** Update the pages when a change affects what a user
  or a developer sees or does.
- **Wiki.** Design documents (PRDs, ADRs, RFCs and research) live in the
  [wiki](https://github.com/OpenHATOS/ECHeeweb/wiki), not in this repository.
  Follow the wiki conventions in AGENTS.md.

## How to propose a change

- **Bugs and feature ideas.** Open a [GitHub issue](https://github.com/OpenHATOS/ECHeeweb/issues).
  Describe what you expected, what happened, and how to reproduce it.
- **Code.** While the temporary git workflow in AGENTS.md applies, commit
  directly on `main`. Do not create feature branches. There are no pull
  requests during this phase, so contributors without commit access should
  open an issue with the proposed change.

## Conduct and security

- Follow the [Code of Conduct](CODE_OF_CONDUCT.md).
- Report security problems privately, as described in [SECURITY.md](SECURITY.md).

### JavaScript engine source references

V8 and SpiderMonkey are optional source references. Regular ECHeeweb
builds and tests do not need these submodules.

Use the pinned V8 source in `references/v8`.

```sh
git submodule update --init --depth 1 -- references/v8
```

Use the pinned SpiderMonkey source in `references/firefox/js/src`.
Mozilla publishes this source in the Firefox repository.

```sh
git submodule update --init --depth 1 --filter=blob:none -- references/firefox
git -C references/firefox sparse-checkout set js/src
```

The sparse checkout limits the files on disk after initialization. The
Firefox submodule still points to the complete upstream repository.

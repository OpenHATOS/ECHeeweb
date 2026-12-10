# Task runner for ECHeeweb. Run `just` to list the recipes.
# The recipes run the same checks as CI. See CONTRIBUTING.md.

set shell := ["bash", "-euo", "pipefail", "-c"]

# List the recipes.
default:
    @just --list

# Run every check that CI runs, except the cross-platform test matrix.
check: fmt clippy test deny native shellcheck

# Check the Rust formatting.
fmt:
    cargo fmt --all --check

# Lint the Rust code. Warnings are errors.
clippy:
    cargo clippy --workspace --all-targets -- -D warnings

# Run the unit and integration tests.
test:
    cargo test --workspace

# Check licenses, advisories, bans and sources.
deny:
    cargo deny check

# Check the native-code register and its generated page.
native:
    cargo xtask native-check
    cargo xtask native-report --check

# Lint the shell scripts with ShellCheck.
shellcheck:
    git ls-files -z '*.sh' | xargs -0 --no-run-if-empty shellcheck

# Build the shipped crates for HATOS.
hatos:
    cargo build --workspace --exclude xtask --target x86_64-unknown-linux-musl

# Capture the real browser window in a private headless Weston compositor.
window-screenshot url out="window.png" wait="8":
    scripts/window-screenshot.sh {{ url }} {{ out }} {{ wait }}

# Third-party sources and ECHeeweb forks

This folder holds third-party sources and the two Boa forks that ECHeeweb maintains.
The wiki page ADR-0010 gives the rules for vendored crates
(<https://github.com/OpenHATOS/ECHeeweb/wiki/ADR-0010-Vendored-Crates-With-Changes>).

- Vendor a crate only when a change is necessary and the published crate
  cannot be used.
- Use the package name `echeeweb-<original crate name>` for vendored copies.
  See the fork names below. Keep the original library name for code and macros.
- Keep the license of the original crate and its license files. Set
  `publish = false`.
- Each folder has a `VENDORED.md` file: the source, the version, the SHA-256
  of the `.crate` file, the reason, and the full diff of the changes.
- Depend on a vendored crate with an exact version and a path, and rename
  it to the original name. `cargo deny` treats a path without a version as
  a wildcard. See the Boa engine dependency example below.
- Change as little as possible. Prefer a change to `Cargo.toml` only.
- These crates are not workspace members (`exclude = ["vendor"]`), so
  `cargo fmt` and `cargo clippy` do not change or check them. `cargo deny`
  and `cargo xtask native-check` check them as dependencies.
- Renovate does not update path dependencies. Look at each vendored crate
  when its upstream makes a new release.

## ECHeeweb's Boa forks

| Package | Upstream crate | Provenance |
|---|---|---|
| `echeeweb_engine` | `boa_engine` 0.22.0 | [Engine source and changes](echeeweb_engine/VENDORED.md) |
| `echeeweb_parser` | `boa_parser` 0.22.0 | [Parser source and changes](echeeweb_parser/VENDORED.md) |

The [Boa project](https://github.com/boa-dev/boa) and its contributors wrote
the original engine and parser. ECHeeweb maintains these two forks in this
repository. Each fork keeps the upstream license and source attribution.

The fork package names identify ECHeeweb's versions in Cargo. The Rust
library names remain `boa_engine` and `boa_parser` for compatibility with
Boa's code and macros. The engine fork uses the parser fork by path.

```toml
boa_engine = { package = "echeeweb_engine", version = "=0.22.0", path = "../../vendor/echeeweb_engine" }
```

Review upstream releases and security fixes for both forks together. Record
the upstream revision and local changes when either fork changes.

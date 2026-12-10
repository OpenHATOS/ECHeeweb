# Vendored third-party crates

This folder holds copies of third-party crates that ECHeeweb must change.
The wiki page ADR-0010 gives the rule
(<https://github.com/OpenHATOS/ECHeeweb/wiki/ADR-0010-Vendored-Crates-With-Changes>).

- Vendor a crate only when a change is necessary and the published crate
  cannot be used.
- Name the package `echeeweb-<original crate name>`, for example
  `echeeweb-boa_engine`. Keep the library name of the original crate, so
  that code and macros use the same paths.
- Keep the license of the original crate and its license files. Set
  `publish = false`.
- Each folder has a `VENDORED.md` file: the source, the version, the SHA-256
  of the `.crate` file, the reason, and the full diff of the changes.
- Depend on a vendored crate with an exact version and a path, and rename
  it to the original name. `cargo deny` treats a path without a version as
  a wildcard. For example:
  `boa_engine = { package = "echeeweb-boa_engine", version = "=0.22.0", path = "../../vendor/echeeweb-boa_engine" }`
- Change as little as possible. Prefer a change to `Cargo.toml` only.
- These crates are not workspace members (`exclude = ["vendor"]`), so
  `cargo fmt` and `cargo clippy` do not change or check them. `cargo deny`
  and `cargo xtask native-check` check them as dependencies.
- Renovate does not update path dependencies. Look at each vendored crate
  when its upstream makes a new release.

| Package | Original | Reason |
|---|---|---|
| `echeeweb-boa_engine` | `boa_engine` 0.22.0 | ICU4X pin `~2.3` conflicts with Parley 0.14 (`^2.4`) |
| `echeeweb-boa_parser` | `boa_parser` 0.22.0 | ICU4X pin `~2.3` conflicts with Parley 0.14 (`^2.4`) |

# echeeweb_parser: ECHeeweb fork of boa_parser

ECHeeweb maintains this fork of `boa_parser` 0.22.0.
The [Boa project](https://github.com/boa-dev/boa) and its contributors
wrote the original code. The fork retains the original license
(`Unlicense OR MIT`) and the upstream license files.

| Item | Value |
|---|---|
| Original crate | `boa_parser` 0.22.0, <https://crates.io/crates/boa_parser/0.22.0> |
| Source repository | <https://github.com/boa-dev/boa>, commit `337a3668a0dc86dd401ea20906e782249a64a228` (see `.cargo_vcs_info.json`) |
| SHA-256 of the `.crate` file | `641e81b3c8cbb7a2140547fb3ea534e9edf210b4e8c920b5fa864a919e11fbcf` (the same as the crates.io index) |
| Vendored | 2026-12-10 |
| Package name | `echeeweb_parser`. The library name stays `boa_parser`, so code and the Boa macros use the same paths. |

## Why

Boa 0.22.0 pins its ICU4X dependencies with `~2.3`. This copy relaxes the `icu_properties` pin to `^2.3`. Parley 0.14, which
Blitz uses, needs ICU4X `^2.4`. Thus the published crates cannot go in one
build. See the wiki page ADR-0010 and spike M0.6
(<https://github.com/OpenHATOS/ECHeeweb/wiki/Research-Spike-M0-6-Boa-DOM-Bindings>).

## Changes

Only `Cargo.toml` changes. The source files are the same as the published
crate. `Cargo.lock` and `Cargo.toml.orig` of the package are removed, and
the license files and this file are added.

```diff
@@ -12,8 +12,9 @@
 [package]
 edition = "2024"
 rust-version = "1.91.0"
-name = "boa_parser"
+name = "echeeweb_parser"
 version = "0.22.0"
+publish = false
 authors = ["boa-dev"]
 build = false
 autolib = false
@@ -63,7 +64,7 @@
 version = "0.2.4"
 
 [dependencies.icu_properties]
-version = "~2.3.0"
+version = "^2.3.0"
 default-features = true
 
 [dependencies.num-bigint]
```

## How to update

1. Download the new `.crate` file and check its SHA-256 against the crates.io index.
2. Unpack it into this folder in place of the old files.
3. Make the changes again, or remove the vendored copy if upstream no
   longer needs them. Update this file.

## Syntax nesting limit

ECHeeweb counts nested assignment expressions and statements in the parser cursor.
These grammar entry points report a parse error when they reach the nesting limit.
SpiderMonkey's frontend recursion checks informed this change. See [Firefox Source Docs](https://source.firefox.dev/docs/js/) and [Mozilla bug 2093679](https://bugzilla.mozilla.org/show_bug.cgi?id=2093679).

# echeeweb-boa_engine: vendored copy of boa_engine 0.22.0

This folder is a copy of the crate `boa_engine` 0.22.0 from crates.io, with a
small change. It is not ECHeeweb code. It keeps its own license:
`Unlicense OR MIT` (see `LICENSE-MIT` and `LICENSE-UNLICENSE`, from the
Boa repository at the release commit).

| Item | Value |
|---|---|
| Original crate | `boa_engine` 0.22.0, <https://crates.io/crates/boa_engine/0.22.0> |
| Source repository | <https://github.com/boa-dev/boa>, commit `337a3668a0dc86dd401ea20906e782249a64a228` (see `.cargo_vcs_info.json`) |
| SHA-256 of the `.crate` file | `5d6aaf7fdc4299df68adb67e1a5440a51d34630a1f5271b9698fd74bc97b60d9` (the same as the crates.io index) |
| Vendored | 2026-12-10 |
| Package name | `echeeweb-boa_engine`. The library name stays `boa_engine`, so code and the Boa macros use the same paths. |

## Why

Boa 0.22.0 pins its ICU4X dependencies with `~2.3`. This copy relaxes all ten ICU4X pins to `^2.3`, and uses `echeeweb-boa_parser` in place of `boa_parser`. It also builds only the `lib` crate type, not `cdylib`. Parley 0.14, which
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
-name = "boa_engine"
+name = "echeeweb-boa_engine"
 version = "0.22.0"
+publish = false
 authors = ["boa-dev"]
 build = false
 autolib = false
@@ -117,10 +118,7 @@
 
 [lib]
 name = "boa_engine"
-crate-type = [
-    "cdylib",
-    "lib",
-]
+crate-type = ["lib"]
 path = "src/lib.rs"
 bench = false
 
@@ -180,7 +178,9 @@
 version = "~0.22.0"
 
 [dependencies.boa_parser]
-version = "~0.22.0"
+package = "echeeweb-boa_parser"
+path = "../echeeweb-boa_parser"
+version = "=0.22.0"
 
 [dependencies.boa_string]
 version = "~0.22.0"
@@ -233,30 +233,30 @@
 optional = true
 
 [dependencies.icu_calendar]
-version = "~2.3.0"
+version = "^2.3.0"
 optional = true
 default-features = false
 
 [dependencies.icu_casemap]
-version = "~2.3.0"
+version = "^2.3.0"
 features = ["serde"]
 optional = true
 default-features = false
 
 [dependencies.icu_collator]
-version = "~2.3.1"
+version = "^2.3.1"
 features = ["serde"]
 optional = true
 default-features = false
 
 [dependencies.icu_datetime]
-version = "~2.3.0"
+version = "^2.3.0"
 features = ["serde"]
 optional = true
 default-features = false
 
 [dependencies.icu_decimal]
-version = "~2.3.0"
+version = "^2.3.0"
 features = [
     "serde",
     "unstable",
@@ -265,7 +265,7 @@
 default-features = false
 
 [dependencies.icu_list]
-version = "~2.3.0"
+version = "^2.3.0"
 features = [
     "serde",
     "alloc",
@@ -274,13 +274,13 @@
 default-features = false
 
 [dependencies.icu_locale]
-version = "~2.3.0"
+version = "^2.3.0"
 features = ["serde"]
 optional = true
 default-features = false
 
 [dependencies.icu_normalizer]
-version = "~2.3.0"
+version = "^2.3.0"
 features = [
     "compiled_data",
     "utf16_iter",
@@ -288,7 +288,7 @@
 default-features = false
 
 [dependencies.icu_plurals]
-version = "~2.3.0"
+version = "^2.3.0"
 features = [
     "serde",
     "unstable",
@@ -302,7 +302,7 @@
 default-features = false
 
 [dependencies.icu_segmenter]
-version = "~2.3.0"
+version = "^2.3.0"
 features = [
     "auto",
     "serde",
@@ -311,7 +311,7 @@
 default-features = false
 
 [dependencies.icu_time]
-version = "~2.3.0"
+version = "^2.3.0"
 features = ["serde"]
 optional = true
 default-features = false
```

## How to update

1. Download the new `.crate` file and check its SHA-256 against the crates.io index.
2. Unpack it into this folder in place of the old files.
3. Make the changes again, or remove the vendored copy if upstream no
   longer needs them. Update this file.

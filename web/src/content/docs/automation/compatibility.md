---
title: Compatibility test contract
---

Issue #80 defines the offline data contract. The runner, corpus execution,
reference acquisition, result publication and CI integration are not yet
implemented. Normal builds and the pin check do not access the network.

`xtask/compat/pins.toml` pins the release references and corpus revisions.
Run `cargo xtask compat-pins --check` to validate the embedded manifest offline.
It validates its structure, required IDs, revisions and hash policies; it does
not verify remote artifacts, signatures, source revisions or licenses.
`cargo xtask compat-validate FILE` checks JSONL ordering, record shape, schema
version, repetition, digest syntax, case IDs and artifact paths offline. It
does not recalculate digests, check counts, inspect observations, enforce
redaction or validate semantic expectations. The
reading submodules are independent of the release pins and stay unchanged.

Test262 selects untagged tests and tests whose **every** feature tag appears
in `test262_features`. Each entry needs a name and a reason, including a spec
section for standardized features or an explicit proposal justification.
Unknown tags are excluded, even if they are standard. An empty list therefore
selects only untagged tests. Record the selected list and exclusions in the
input configuration; do not count excluded cases as passes.

Firefox and jsshell come from the same 162.0 release. Verify Mozilla's
[SHA256SUMS](https://archive.mozilla.org/pub/firefox/releases/162.0/SHA256SUMS)
with its detached signature and the independently verified primary fingerprint
`14F26682D0916CDD81E37B6D61B7B526D98F0353` before comparing the pinned
hashes. A valid signing subkey must chain to that primary key. Chrome for
Testing publishes no vendor hash in this manifest. The Chrome archive hash in
the manifest is a local observation, independently matched by another download.
Compare future downloads with a reviewed observation before trusting them. Do
the same for its matching driver. A hash alone does not authenticate the first
download.

The d8 recipe pins V8 revision, depot_tools revision and GN arguments in the
manifest. A future operator syncs V8 at that revision and its DEPS, disables
depot_tools self-update, uses the DEPS-selected build tools and Clang, applies
those GN arguments, and builds `d8` on x86-64 Linux. Record the exact host,
build image, synced dependency revisions, compiler version, GN version,
commands and output SHA-256 with each build. The resulting hash and toolchain
are observations, not a universal hash or proof of reproducibility. No build
or publication is required to use a local cache. Cached artifacts must match
the observation selected for the run.

## Future runner contract

The following is a contract for subsequent work, not an implemented command.
References run on x86-64 glibc; candidates may run on glibc or musl. Record
libc and version for each run. A musl candidate can compare with recorded
glibc reference oracles only when the case and environment are compatible;
mark an absent or incompatible oracle `unavailable`, never pass. Run each
runner and case three times under the same inputs. Each repetition has one
JSONL file: one `run`, zero or more `case` records, then one `summary`. A
separate aggregate identifies all three run IDs and their input digests,
counts each outcome by runner and feature, and lists unstable cases and stale
expected failures. Missing repetitions make the aggregate incomplete. A case
is unstable if its outcome or canonical observation digest differs across
repetitions. Do not approve an incomplete or unstable baseline.

A `run` uses schema `echeeweb.compat.run/1`, a unique ID, runner ID, exact
version, source revision, binary SHA-256, toolchain observation, flags and
version probe, mode, repetition (1–3), seed, candidate revision and dirty
state, command, allowlisted environment, host and UTC start/end times. Host
includes OS, kernel, CPU, architecture, libc/version, display, viewport, DPR,
color scheme and fixture-font hash. Use fixed UTC, locale, viewport, scale,
fonts and seed where applicable; record deviations. The input SHA-256 covers
the canonical JSON configuration containing the manifest, corpus revisions,
case selection, feature allowlist, fixture hashes, flags, environment,
limits, normalization and comparison rules. Canonical JSON uses UTF-8,
lexicographically sorted object keys, no insignificant whitespace and no
non-finite JSON numbers. Hash the exact bytes, with no trailing newline.

A case ID is corpus plus path and variant. Shell variants specify script or
module, strictness and flags. Browser variants name their scenario and contain
parameters such as viewport, input and navigation mode. Expectations specify
phase, optional error type and browser assertion; the observed phase is
separate. Preserve Test262 negative phase and harness metadata. Browser phases
include fetch, HTML parse, script parse/runtime, event dispatch, navigation,
paint and interaction. Store fixture SHA-256, features, outcome, duration,
observation, observation digest, ordered trace and artifact references.
Record exit category, code or signal in `detail` until a later schema version
provides structured exit data. Artifacts use relative paths and SHA-256.

Normalize observations as tagged values: undefined, null, boolean, canonical
ECMAScript number strings (including `-0`, `NaN`, `Infinity`, `-Infinity`),
decimal BigInt strings, UTF-16 code-unit hex strings, symbols, object
references and thrown completions. Assign object and symbol IDs by first
encounter; retain property order, descriptors, prototypes and identity in an
object table. Keep lone surrogates as code units. Canonical observation digest
is SHA-256 of canonical JSON of the normalized graph, excluding display-only
previews and timing. Trace order is significant. Do not compare duration.

Outcomes distinguish pass, incorrect result, unsupported feature, expected
failure, crash, timeout, fixture failure and unavailable. Fixture failure
includes harness, hash, include, server and unresolved-oracle errors;
unavailable covers missing reference, platform or resource. Neither is a
pass. Do not infer unsupported features from every syntax or reference error.
Expected failures need a linked issue, owner, affected revisions and reason;
passing entries are stale. Compare references first; record reviewed and
spec-linked allowances or differences. Never silently tolerate a mismatch.

Set explicit per-case time, output-byte, trace-entry, graph-depth, object,
property and artifact-size limits in the input configuration. Record which
limit was reached and classify it as timeout, fixture failure or unavailable
as appropriate; never silently truncate an observation into a pass. Paths must
remain inside the artifact directory. Do not follow untrusted artifact links.

Only capture explicitly allowed environment variables. Redact credentials,
cookies, authorization headers, query tokens, local user paths and secrets in
commands, logs, traces and artifacts before persistence, hashing or display.
Omit content that cannot be safely redacted. Do not serialize the full process
environment or rely on a blacklist alone. Record redaction markers consistently
so digests remain meaningful. Live-site data is subject to the same rules.

Version 1 readers reject unknown record kinds, fields and enum values. Writers
must not change field meaning or silently add fields within version 1. Any
incompatible field, encoding, canonicalization or digest change needs a new
major schema ID and migration guidance. Readers reject unknown major versions.

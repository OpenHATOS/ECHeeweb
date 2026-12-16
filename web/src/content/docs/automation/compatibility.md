---
title: Compatibility test contract
sidebar:
  order: 5
---

Issue #80 defines the offline data contract. Issue #81 adds the shell suite.
The Boacam baseline workflow acquires the reference tools and publishes the results as a CI artifact.
Normal builds and the pin check do not access the network.

The experimental `compat-boa-shell` package can execute one local script or module.
Build it with `cargo build --offline -p compat-boa-shell`.
Use `compat-boa-shell [--module] [--async] SCRIPT [PRELUDE]`.
The host reports the parse, module resolution, evaluation and job stages.
The runner prepares the Test262 harness files and writes the records.
The Boa module loader accepts relative paths inside the directory of the entry file.
It rejects import attributes.
The package is tooling and does not ship with the browser.

A bounded shell run needs a pinned Test262 checkout and an explicit shell path.
The output directory must not exist before the command starts.

```sh
cargo xtask compat-run shell --runner boa --binary target/debug/compat-boa-shell \
  --test262 /path/to/test262 --select "built-ins/Array/prototype/map/**" \
  --max-cases 10 --out /path/to/new-output
```

The runner accepts `boa`, `spidermonkey`, or `d8`.
It checks the full shell version and the Test262 revision.
It records three repetitions and limits each process to ten seconds.
The runner checks the shell before each repetition.
It records the probe results and the hashes of bounded output in `capabilities.json`.

| Check | What the probe tests | Result if the check fails |
| --- | --- | --- |
| `prelude_delivery_calibrated` | The test can read a variable and a lexical declaration from the prelude. | All cases get `fixture_failure`. |
| `script_semantics_calibrated` | A strict script creates a global property for `var`. A script cannot delete a global `var` property. A conflicting declaration gives a syntax error. | All cases get `fixture_failure`. |
| `script_phase_calibrated` | The shell can distinguish a parse error from a runtime exception of the same type. | Negative script cases get `fixture_failure`. |
| `module` | A module can import a value from a local file. | Module cases get `fixture_failure`. |
| `module_phase_calibrated` | Parse, resolution and evaluation errors have separate stages. | Negative module cases get `fixture_failure`. |
| `async` | The shell accepts one completion and rejects a failure, no completion or two completions. | Async cases get `fixture_failure`. |

For classic scripts, the d8 driver uses `d8.file.execute` twice in the same realm.
The prelude and the test each run as a separate script.
For modules, d8 uses `import()`.
The combined `parse-or-evaluate` stage can show a declaration conflict.
It cannot identify the error phase. The phase check stays false for d8.

The selection must match at least one test and yield at least one case.
The case limit counts variants and never splits a strict and sloppy pair.
The input configuration records matched and excluded paths and exact omitted path and variant counts.
Test and harness files must match tracked blobs at the pinned revision.
Failure details retain hashes of bounded stdout and stderr, not their contents.
The runner can copy sibling `*_FIXTURE.js` files for literal relative imports.
It keeps the entry name for module cycles.
The scan for fixture names uses quoted text. It cannot resolve computed paths.
Async tests use `doneprintHandle.js` and must call `$DONE()` once without an error.
An early completion in the prelude or its promise jobs gives a fixture failure.
Raw scripts have no harness or strict prefix.
The runner records the flags, feature tags and host requirements in `input.json` under `paths`.
It checks selected harness files and test sources for `$262`, agents and realms.
Cases that need `$262` or a specified `CanBlock` value get `fixture_failure`.
The metadata parser accepts only part of the Test262 format.
An unsupported metadata form has the outcome `fixture_failure`.
Use the [baseline collector](#check-the-boacam-baseline) to compare the fixed suite across runners.

## Run the shell suite

The suite in `xtask/compat/shell.toml` uses Test262, two upstream regression tests and a local test for garbage collection.
The local test checks that a promise callback retains a cyclic object across two collections.
Use trusted inputs only. The reference shells have file access.

1. Check out the Test262 revision in `xtask/compat/pins.toml`.
2. Copy the three files below to one cache directory. Use the file names without the directory names.
3. Build the local shell with `cargo build --locked -p compat-boa-shell`.
4. Run the command below for each shell. Use a new output directory each time.

| File | Source at the revision in `pins.toml` |
| --- | --- |
| `regress-array-pop-nonconfigurable.js` | [V8 array regression](https://raw.githubusercontent.com/v8/v8/f2f87d7723b08e31fde6cca9148937ce907309cf/test/mjsunit/regress/regress-array-pop-nonconfigurable.js) |
| `closure-plusplus.js` | [SpiderMonkey closure regression](https://raw.githubusercontent.com/mozilla-firefox/firefox/e1faf9f52600559fe0ac1366c4f05c58cf746cd7/js/src/jit-test/tests/closures/closure-plusplus.js) |
| `mpl.html` | [Mozilla license](https://raw.githubusercontent.com/mozilla-firefox/firefox/e1faf9f52600559fe0ac1366c4f05c58cf746cd7/toolkit/content/licenses/mpl.html) |

```sh
cargo xtask compat-run shell --runner boa --binary target/debug/compat-boa-shell \
  --test262 /path/to/test262 --suite /path/to/cache \
  --max-cases 32 --out /path/to/new-output
```

For each reference, set `--runner` to `spidermonkey` or `d8` and set `--binary` to the shell path.
Use either `--suite` or one or more `--select` options.
The suite stops if the case limit excludes a variant or a file hash differs.
The runner keeps the source files and notices in `inputs/`, `NOTICE.md` and `LICENSE-Test262`.
The upstream scripts use local helpers for their assertions.

## How to read a shell run

:::caution
Discard old d8 results that used indirect `eval`.
Run the cases again to check global declarations.
See [issue #106](https://github.com/OpenHATOS/ECHeeweb/issues/106) for the two regression tests.
:::

1. Open `input.json`.
2. Compare `matched_paths`, `excluded` and `omitted_paths` with the scope of your test.
3. Count the entries in `cases` to get the number of selected variants.
4. Check the probes for each repetition in `capabilities.json`.
5. Compare each case ID and outcome in `rep-1.jsonl`, `rep-2.jsonl` and `rep-3.jsonl`.

One file can supply two variants. The three repetitions use the same cases.
Each tag must occur in `test262_features`. Check `unknown_features` for exclusions.
A pass rate for this selection does not measure full Test262 coverage.

## Version 2 records

The shell runner writes `echeeweb.compat.shell-input/2` and `echeeweb.compat.run/2`.
The SHA-256 of the exact bytes in `input.json` identifies the configuration.
The run header and the configuration contain the same runner, command, seed and host data.

- `command` gives the base command. Each case in `input.json` gives the command for its mode. The runner replaces local paths with `$BINARY`, `$DRIVER`, `$TEST` and `$PRELUDE`.
- `runner.artifact_sha256` identifies the executable. The version probe uses `--version`.
- The Boa shell also reports the Rust compiler, target, profile and optimization level with `--build-info`.
  Rebuild the shell if this probe fails.
- `candidate_rev` identifies the project checkout at test time.
  The Boa shell can come from a different checkout. Its `source_rev` is `unknown`.
  The reference revisions come from the manifest. A version match alone cannot verify the source.
- The reference shells have a null `toolchain` when the runner has no compiler information.
  The host record uses `unknown` for missing system data. Display parameters do not apply to shell tests.
- The runner sets `TZ=UTC`, `LC_ALL=C.UTF-8` and a temporary home directory for each test.
  The record uses `$TMP` for this directory.

For d8, `{"mode":"configured","value":1}` records the option `--random-seed=1`.
The runner adds `--expose-gc` after the seed for the collection test. The validator also accepts older records with the seed alone.
Use the validator from PR #111 or a later revision for logs with `--expose-gc`.
Older validators reject this option. Keep the original log.
For an uncontrolled d8 run, omit all options.
On Linux, the host library field uses the result of `getconf GNU_LIBC_VERSION`.
If this check fails, the field contains `unknown`.
For Boa and SpiderMonkey, `{"mode":"uncontrolled"}` means that the runner does not set a seed.
A test can give different results with the same seed.

### How to use older records

Keep version 1 logs with their original input files.
The validator accepts the numeric seed in version 1. A zero can be a placeholder.
Do not change the schema ID on an old log.
Run the tests again to get version 2 evidence.
The input format now puts the binary hash in `runner.artifact_sha256` and the runner name in `runner.id`.

The shell reports protocol events and a Boolean completion flag.
The observation and its digest stay null if the protocol fails or the runner cannot execute the case.
The suite checks script assertions. It does not capture arbitrary return values.

### Typed observations

An observation has a root value and two tables. This example keeps a lone UTF-16 surrogate.

```json
{"root":{"kind":"string","value":"d800"},"objects":[],"symbols":[]}
```

| `kind` | Other fields |
| --- | --- |
| `undefined`, `null` | None |
| `boolean` | Boolean `value` |
| `number` | ECMAScript number text in `value`. Keep `-0`, `NaN`, `Infinity` and `-Infinity`. |
| `bigint` | Decimal text in `value`, without a suffix or extra zeros at the start |
| `string` | Four lowercase hex digits per UTF-16 code unit in `value` |
| `object`, `symbol` | Zero-based table index in `id` |
| `throw` | Root only. Use `value`, `error_type` (name or null) and `phase`. Match `observed_phase` on the case. |

Assign IDs in each table from zero, in the sequence of first use.
Read the root first. Read objects in table order.
Each object has a `prototype` (object reference or tagged null) and an array of `properties`.
Read the prototype before the properties.
Each property has a `key` (string or symbol) and a `descriptor`.
Read the key first. Preserve property order.
A reference can point back to an object that the reader already knows.

Each descriptor has boolean `enumerable` and `configurable` fields.
A `data` descriptor also has a tagged `value` and a boolean `writable` field.
An `accessor` descriptor has `get` and `set`, in that order.
Each is an object reference or tagged undefined. Use `kind` for the descriptor type.
Each symbol has a `description` field with UTF-16 hex text or JSON null.
Two symbols can have the same description and different IDs.

Hash only the observation graph for `observation_sha256`.
Sort JSON object keys recursively. Keep array order.
Use compact UTF-8 JSON without a final line break.
Use JSON null for both fields if the test gives no observation.

## Check the browser after a script exception

Run `cargo test -p echeeweb --test local_preview exception_does_not_delay_promise`.
The test serves `crates/echeeweb/tests/fixtures/checkpoint.html` on a loopback address.
The first script schedules a promise callback and throws an exception.
The browser reports the exception and runs the callback before the next script.
The paragraph shows `start-throw-job-next`. The test also checks the error message.

## Check the JavaScript interface

Run `cargo test --locked -p echeeweb-js` to check the adapter without a window.
The page thread creates a `Realm` for the document.
Use `evaluate_script` for a classic script and `evaluate_rooted` to keep a result for an identity check.
Use each handle only in its original realm.
A handle does not keep the document alive.
The module method reports an unsupported operation. It does not execute the source as a classic script.

A local Rust test can use `set_debug_hook` to observe script and checkpoint events.
The checkpoint runs after a return or an exception.
If the script and the checkpoint each report an error, the caller gets the script error.
Boacam starts its checkpoint timer after the debug hook returns.
The script and checkpoint share the instruction and allocation limits.
The hook does not start a server.

## Run the browser fixtures

[Issue #82](https://github.com/OpenHATOS/ECHeeweb/issues/82) adds 15 local cases.
The runner tests ECHeeweb, Chrome and Firefox in separate headed and headless runs.
It makes three repetitions with a new profile and new loopback servers for each repetition.
The runner uses HTTP, a second HTTP origin for the publisher, and HTTPS.
The servers delay the result page by 50 ms.

:::caution
Use a separate X11 test display for headed runs. The test sends keyboard and mouse input.
Do not use your desktop session or a personal browser profile.
Use the `compat-fixtures` feature only for local tests. Do not distribute this build.
:::

### Prepare the test system

Use an x86-64 Linux workstation with Python 3.11 or later, OpenSSL, NSS `certutil`, Fontconfig, Xvfb and `xdotool`.
The Python packages and browser drivers are test tools only.
Use the same fonts for each reference run.

1. Get the [pinned WPT files](https://github.com/web-platform-tests/wpt/tree/9d6f54afc511a3561cef32a36e1d5a7438699853).
2. Keep the paths in the `WPT` table in `xtask/compat/browser/fixtures.py`.
   The runner checks each SHA-256 digest before it starts a browser.
3. Get Chrome for Testing and Firefox from `xtask/compat/pins.toml`.
4. Check each archive against its pin.
5. Get the matching ChromeDriver and geckodriver. The initial test used ChromeDriver 159.0.8154.59 and geckodriver 0.37.1.
6. Set `WPT` to the WPT directory.
7. Set `OUT` to an empty directory outside the repository.
8. Set `CHROME`, `FIREFOX`, `CHROMEDRIVER` and `GECKODRIVER` to the executable paths.
9. Run these commands from the repository root.

```sh
python3 -m venv "$OUT/env"
. "$OUT/env/bin/activate"
python -m pip install -r xtask/compat/browser/requirements.txt
cargo build --locked -p xtask -p echeeweb --features echeeweb/compat-fixtures
ECHEEWEB_TEST_BINARY="$PWD/target/debug/echeeweb" python -B -m unittest discover -s xtask/compat/browser
```

### Collect the six runs

Use an isolated Xvfb display of at least 1600 × 1100 pixels.
The example uses Bash and the `xvfb-run` helper.
The runner sets the viewport to 1280 × 900 pixels at scale 1.
It sets the time zone to UTC and the locale to `C.UTF-8`.

```bash
set -e
for mode in headless headed; do
  display=()
  if [[ $mode == headed ]]; then
    display=(xvfb-run -a -s "-screen 0 1600x1100x24 -nolisten tcp")
  fi
  for runner in echeeweb chrome firefox; do
    case $runner in
      echeeweb) opts=(--backend boa --binary target/debug/echeeweb) ;;
      chrome) opts=(--binary "$CHROME" --driver "$CHROMEDRIVER") ;;
      firefox) opts=(--binary "$FIREFOX" --driver "$GECKODRIVER") ;;
    esac
    "${display[@]}" python -B xtask/compat/browser/run.py \
      --runner "$runner" --mode "$mode" "${opts[@]}" \
      --wpt "$WPT" --validator target/debug/xtask --out "$OUT/$runner-$mode"
  done
done
```

The ECHeeweb runner uses `--backend boa` by default in both modes.
It passes `--compat-backend boa` to the fixture build and records the selection in each case command.
The runner checks the backend before the first case.
If you select `--backend boacam`, the probe fails because Boacam cannot run browser scripts yet.
Do not specify a backend for Chrome or Firefox.
The standard browser build has no backend switch.

The fixture build uses `ECHEEWEB_FIXTURE_CA` only for HTTPS to `127.0.0.1`.
The runner creates a temporary CA and a certificate for this IP address.
Certificate checks stay on. The reference profiles trust the CA only for the test.
The runner does not change the system trust store.

In the ECHeeweb window, F8 saves the active page in `ECHEEWEB_FIXTURE_CAPTURE`.
In headless mode, the runner uses BiDi for input and screenshots.
The Back tests use MCP because the preview has no BiDi history command.
Both paths save the DOM, URL, tab count and page pixels from the same page.
The default build has no fixture capture or fixture CA option.

### Read the browser results

Each output directory contains `input.json`, three version 2 logs, source files, the WPT license and per-case artifacts.
The runner checks each log with `compat-validate`.
A test difference gives `incorrect_result`. Check the counts even if the command succeeds.
A fixture failure or timeout gives a nonzero exit status.
The fixture hash covers the case, input files and server code. Ports change between repetitions.
Use the origin names in the event trace to compare destinations.
The DOM files can contain temporary loopback ports.

- Check the exception text and the mutation sequence for `checkpoint`.
- Compare the form query, destination, tab count and request order for navigation cases.
  Each redirect and fallback case also checks Back.
- Compare the red box and white border with a tolerance of two units per RGB channel.
- Check the WPT harness status and subtest codes for the DOM cases.
  The HTML case compares the test and reference PNGs in the same browser.
  Two blank images cannot pass.

## Run the live browser checks

[Issue #83](https://github.com/OpenHATOS/ECHeeweb/issues/83) adds five public site tests.
These tests send requests to the sites and their page resources.
The tests use new profiles without a sign-in.
They use the public query `Rust programming language` and do not accept personal input.

Use the Linux test system and Python environment from the browser fixture procedure.
Install `curl`, `unzip`, `tar`, `xauth` and `xvfb-run`.
Use an isolated test account without private data.
Do not use your desktop display.

```sh
work=$(mktemp -d)
bash xtask/compat/browser/references.sh "$work/refs"
cargo build --locked -p echeeweb --features compat-fixtures
xvfb-run -a -s "-screen 0 1600x1100x24" \
  python xtask/compat/browser/live.py --live \
  --references "$work/refs" --binary target/debug/echeeweb --out "$work/redacted"
```

The download script checks four archive digests before extraction.
The runner uses the usual TLS checks. It does not install the loopback certificate.
The test build adds viewport data, a wheel action, Enter, Escape and one Back operation for the tests.

| Site | Evidence for a pass |
| --- | --- |
| Google | Search results, a Rust site heading after a click and the results again after Back |
| Slashdot | A story link to a publisher on the test list, the expected tab count, publisher host, title and article text |
| Wikipedia | A new fragment and scroll position, an internal article heading and the Rust article after Back |
| MDN | The Promise heading, an example and the Promise.all() method page after a click |
| GitHub | The Code menu, its dismissal with Escape and README.md contents after a click |

The runner tests each site once per browser and mode.
It waits at least 30 seconds between tests of the same site.
A rate limit stops subsequent tests of that site.
An HTTP 5xx response gives an inconclusive outage result.
A key can start a sequence of requests.
If the sequence stops at an error or limit, the test discards the profile.
The browser cannot cancel requests that it already sent.
If you use the test protocol directly, check the current page after an error.
Do not repeat the key sequence.
Do not try to pass an access challenge or accept a consent request.

Read `redacted/summary.json` after the run.
The separate `boacam-live/1` report lists the action, observed host sequence, tab counts, script error flag and DOM tag counts.
A PNG shows coarse gray blocks from the last available frame.
The report removes paths, queries, fragments, external host names, page text and exception messages.
It cannot show redirects between two observations.
Delete the temporary directory after review.

A comparison needs a pass from all three browsers in the same mode.
A challenge, consent page, outage, timeout or missing control gives an inconclusive test.
If both references pass, examine each unexpected ECHeeweb page or absent control in `difference_needs_review`.
Reproduce a difference with a small loopback fixture before attribution to the engine.
The command returns a nonzero exit code for any incomplete comparison or difference.

The **Compatibility (live sites)** workflow accepts a manual request on the default branch.
Set the repository variable `BOACAM_LIVE_ENABLED` to `true` to permit runs on the first and fifteenth of each month.
The workflow keeps only the redacted report and images for five days.
It does not run on pull requests.

### Check the contents link on loopback

Use this test to isolate the Wikipedia contents step without a public request.

```sh
xvfb-run -a -s "-screen 0 1600x1100x24" \
  python xtask/compat/browser/fragment.py --binary target/debug/echeeweb
```

The test clicks a link to a heading below the viewport in both modes.
It checks for scroll movement, a visible heading and the URL fragment `#History`.
The preview scrolls to the heading but does not report the fragment.
The command returns a nonzero exit code for this difference.
See [issue #93](https://github.com/OpenHATOS/ECHeeweb/issues/93).

## Check the Boacam baseline

The **Boacam baseline** workflow runs on pull requests, pushes to `main` and manual requests.
It checks the deterministic sample from [issue #84](https://github.com/OpenHATOS/ECHeeweb/issues/84).
It does not test full ECMAScript conformance.

Use a clean Linux x86-64 checkout.
Install the tools from the browser fixture procedure and the live test procedure.
Use a new temporary directory outside the checkout.

```sh
work=$(mktemp -d)
python3 -m venv "$work/env"
. "$work/env/bin/activate"
python -m pip install -r xtask/compat/browser/requirements.txt
python -B xtask/compat/acquire.py "$work/inputs"
xvfb-run -a -s "-screen 0 1600x1100x24" \
  bash xtask/compat/collect.sh "$work/inputs" "$work/results"
```

The acquisition command downloads the pinned test sources, reference browsers, drivers and SpiderMonkey.
The collector builds Boa, ECHeeweb and the validator from the checkout.
It runs each shell and each browser mode three times.
It uses local pages only.

### Select the d8 evidence

CI uses three recorded d8 repetitions in `xtask/compat/testdata/d8/`.
The report marks these as `recorded`.
CI does not download or execute a d8 binary.
For a new run, [build the pinned d8 shell](#check-a-local-d8-build).
Set `ECHEEWEB_D8` to its absolute path before you start the collector.
Use a new output directory for each run.
A failed d8 run does not switch to recorded evidence.

Check the [d8 build record](https://github.com/OpenHATOS/ECHeeweb/issues/106#issuecomment-7716000082) and the binary hash in `input.json`.
The recorded input includes the suite, pins, calibration scripts, flags and seed.
The gate checks the file digests, the driver digest and the fixture identities.
If those inputs change, make three new d8 repetitions.
Review the changes to the logs and digests before you replace the test data.

### Read the results

1. Open `summary.md` or the workflow summary.
2. Check the per-feature outcomes, calibration failures and binary hashes in `baseline.json`.
3. Compare the case records and events in each runner's three logs.
4. Check `measure.json` for the workload, build settings and each Boa sample.

The pass rate divides passes by all selected variants for one repetition.
The denominator includes fixture failures. A variant can have more than one feature.
The sample has 12 Test262 paths, 18 Test262 variants and three additional cases.
Each browser mode has 15 cases.
The CI artifact keeps reports, input records, calibration results and logs for 30 days.
Use the local output directory for fixture files and screenshots.

The gate checks case order, fixture identity, typed observations, phases, outcomes, details and event order.
A shell Boolean records whether the protocol reached `@@DONE`.
It does not represent the return value of a script.
A throw event records the stage and a digest of the constructor name if available.
Browser observations use UTF-16 strings.
The gate ignores duration and image encoding.
The two WPT harness requests can arrive in either order after the document request.
The logs keep the actual order.

The reviewed digests in `xtask/compat/testdata/baseline.json` include known gaps.
A changed result needs review even if a test starts to pass.
Five d8 negative variants have no reliable phase.
They remain fixture failures.
[Issue #93](https://github.com/OpenHATOS/ECHeeweb/issues/93) tracks browser gaps.
These results do not authorize release exceptions.

The live section cites [the last separate site tests](https://github.com/OpenHATOS/ECHeeweb/issues/83#issuecomment-7722402152).
It has no effect on the deterministic gate.
Update `testdata/live.json` only from a reviewed live report.

The Boa measurement starts three new processes with one fixed script.
Elapsed time includes process startup, script execution and exit.
Linux `wait4` supplies the peak resident memory in KiB for each process.
Compare the medians only with the same workload, machine and build settings.
Delete the temporary directory after review.

## Offline checks and reference pins

`xtask/compat/pins.toml` pins the release references and corpus revisions.
Run `cargo xtask compat-pins --check` to validate the embedded manifest offline.
It validates its structure, required IDs, revisions and hash policies; it does
not verify remote artifacts, signatures, source revisions or licenses.
`cargo xtask compat-validate FILE` checks JSONL ordering, record shape, schema
version, repetition, digest syntax, case IDs and artifact paths offline.
For version 2, it also checks typed observations, their SHA-256 digests and the exact counts of outcomes.
Omit outcomes with zero cases from the summary.
The validator does not check external files, redaction or the expected semantics.
The source submodules for code study are independent of the release pins.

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

### Check the Boacam frontend

Use a clean Test262 checkout at the revision in `xtask/compat/pins.toml`.
Set the output path to a new file.

```sh
ECHEEWEB_TEST262=/path/to/test262 BOACAM_REPORT="$PWD/frontend.tsv" \
  cargo test --locked -p xtask boacam_test262 -- --ignored --nocapture
```

The baseline workflow saves `frontend.tsv` with the CI artifact.
The report lists each excluded path with the first unsupported tag.
For each selected variant, it gives the result, path, goal, strict flag, expected parse failure and diagnostic.
The last row gives the revision, variant totals and instruction count.
The current pin selects 24,470 paths and excludes 29,523.
The 45,776 variants include 3,824 expected syntax errors.
The other 41,952 variants require verified bytecode.
This includes tests that expect a module resolution error or a runtime error.
The report gives separate results for syntax errors, compiler errors and verification failures.
A resource limit always fails the check.

The Rust module `echeeweb_js::boacam` uses the Oxc lexer, parser and semantic checks.
It records scopes, bindings, declaration sites, references and token spans in UTF-16 code units.
Each declaration site identifies its binding, even if several declarations share one binding.
Use the original source units for literal values that contain isolated surrogates.
The parser sees a replacement character for each isolated surrogate.
The frontend records legacy call targets for a runtime error in non-strict scripts.
It does not execute code or load modules. The browser still uses Boa.

The frontend accepts up to 4,194,304 UTF-16 code units.
It checks raw delimiter depth and work before it calls the parser.
Text in a comment or a literal can also reach a limit.
The browser script limit stays the same.

#### Inspect the bytecode

Call `echeeweb_js::boacam::compile` with a source and a script or module goal.
Use `parse` for syntax and scope checks only.
A successful compilation returns a read-only `Bytecode` value.
It owns the original UTF-16 text, instructions, spans, names, constants and scope data.
Closures share this copy of the source. The last reference to a compilation unit keeps its source in memory.
Block zero is the entry point.
Each block gives its scope and peak stack depth.
A jump uses an instruction index in the same block.
A `Resolve` instruction produces a name reference.
An `Eval` instruction runs a child block and reads the value of a reference.
A `Forward` instruction keeps a reference across parentheses.
The `UpdateEmpty` operation keeps the previous result if a statement gives an empty completion.
A `Closure` instruction passes a child block to an operation for later use.
For example, a loop can use the same body on each iteration.
The verifier checks operands, jumps, stack depth at each branch, and links between blocks.
It rejects unreachable instructions and cycles between blocks.

The compiler permits 524,288 blocks, 512 levels below the root and 2,097,152 instructions per input.
The maximum operand stack depth is 65,536 per block.
Verification checks the structure of the bytecode. It does not prove JavaScript runtime behavior.
Run the unit tests for valid and invalid code with this command.

```sh
cargo test --locked -p echeeweb-js boacam::
```

### Check the Boacam interpreter

The experimental Rust interpreter runs classic scripts in a separate realm.
The browser continues to use Boa.
To run the semantic tests, use the same Test262 checkout as for the frontend.
Specify a new report file.

```sh
cargo test --locked -p echeeweb-js boacam::runtime
ECHEEWEB_TEST262=/path/to/test262 BOACAM_RUNTIME_REPORT="$PWD/interpreter.tsv" \
  cargo test --locked -p xtask boacam_interpreter -- --ignored --nocapture
```

The Rust tests compare script results with expected values and Boa.
They also check callbacks, cancellation, resource limits and the lifetime of handles.
The baseline workflow saves a separate `interpreter.tsv` file.
The interpreter suites check the Test262 revision before they create a report.
They read the harness and test scripts from Git blobs at that revision.
Local edits, Git replacement refs and line ending conversion have no effect on these inputs.
The list in `xtask/src/compat_run/interpreter.rs` selects 202 scripts.
The list includes 105 scripts for the arguments object and two tests of parameter scope.
It includes all 43 mapped and five unmapped cases in the two Test262 subdirectories under `language/arguments-object`.
The list also includes 70 scripts for synchronous `using` declarations and loop headers.
The interpreter runs 172 scripts with normal and stress collection. Flags restrict 64 of these scripts to one strictness mode.
Each of the 560 runs uses a new realm with the original `sta.js` and `assert.js` files.
The report gives the revision, result, path, modes, step count and collection count.
Any harness error, unsupported operation or uncaught exception fails this check.
The compiler checks 30 more scripts for syntax errors. Two of these scripts specify one strictness mode.
The 58 rows with `phase=parse` require a syntax error and do not run the script.
These 618 checks cover part of the language. They give no evidence of browser compatibility.

### Audit Boacam coverage by built-in

Download the baseline and conformance artifacts from one successful Boacam baseline run.
Extract them into a new directory. Keep each artifact in a separate subdirectory.
Use the baseline Test262 checkout with the command below. The audit needs Python 3.11 or later and Git.

```sh
python3 xtask/compat/boacam_coverage.py /path/to/test262 /path/to/reports /path/to/output
```

The audit expects one copy of each built-in and locale report.
It checks the Test262 revision in each report and the required strictness and collection modes for each script.
The date-time report uses the separate revision in the locale instructions.
The reports do not identify the engine commit. Do not combine artifacts from different builds for a release decision.

Use `coverage.tsv` to compare default runtime checks, parse-only checks, proposal-only checks and missing scripts by directory.
The audit counts a script under `proposal_only` if every complete report for it requires a proposal.
A complete default run takes precedence over a proposal run.
Each script counts once, even if several reports include it.
The audit excludes direct Rust tests of Unicode tables and `_FIXTURE.js` files that supply input modules for other tests.
Use `missing.txt` for the list of scripts without a report.
A missing script can require an unavailable host feature. The audit gives no approval for a difference.

### Check calls between realms

Each realm has a separate global object, lexical environment and set of built-in objects.
Realms in one runtime share the heap, resource limits, well-known symbols and symbol registry.
The collector keeps active realms and realms that live objects still reference.
It can reclaim an unused realm and its built-in objects.
The initial set of built-in objects has a separate allocation allowance.
Each additional realm uses the live cell budget.

Only the test runner calls `Runtime::install_test262_realms()` to add `$262.createRealm()` and `$262.evalScript()`.
The browser does not expose these methods.
The intrinsics job runs the following checks separately from the single-realm suites.

```sh
ECHEEWEB_TEST262=/path/to/test262 BOACAM_REALM_REPORT="$PWD/realms.tsv" \
  BOACAM_REALM_INTL_REPORT="$PWD/realms-intl.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_cross_realm -- --ignored --nocapture --test-threads=1
```

The `realms.tsv` report covers 161 built-in scripts in 642 checks.
The `realms-intl.tsv` report covers 11 locale scripts in 44 checks.
These reports exclude `ShadowRealm`, promises, asynchronous disposal and `Array.fromAsync`.
The `async-iteration.tsv` report includes the cross-realm script that calls `next()` on an async generator.

### Check ShadowRealm

In the experimental interpreter, `new ShadowRealm()` creates a separate global environment.
Use `evaluate(source)` to run a string in that environment.
Primitive values can cross the boundary. Each function gets a new wrapper in the destination realm.
The wrapper does not copy custom properties. Other objects cause a `TypeError`.
Invalid syntax causes a `SyntaxError` in the caller. An exception from the inner script causes a `TypeError`.
The runtime still stops at a resource limit. Do not use this feature for process isolation.

```sh
ECHEEWEB_TEST262=/path/to/test262 BOACAM_SHADOW_REPORT="$PWD/shadow.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_shadow_realm -- --ignored --nocapture
```

The intrinsics task checks 60 of 64 scripts in 240 runs.
Two scripts call async functions through wrappers. The other four scripts need module imports.
The interpreter checks the receiver and arguments of `importValue()`. It reports a valid import request as unsupported.

### Check the Boacam built-ins with Test262

Use the same checkout and a new report file.
Use compiler optimization for the JavaScript crate to keep the stress tests within the script time limit.

```sh
ECHEEWEB_TEST262=/path/to/test262 BOACAM_BUILTINS_REPORT="$PWD/builtins.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_builtins -- --ignored --nocapture
```

The baseline workflow saves `builtins.tsv` with the other reports.
The report contains 5,400 checks for 1,370 scripts. The interpreter runs 1,349 scripts with normal and stress collection.
It uses strict and non-strict mode unless the script specifies one mode.
Two replacement scripts, eight iterator scripts and nine function scripts each specify one mode.
The synchronous harness provides a silent `print` function. This function is only available in the test runner.
The runner loads the original Test262 helpers that each script specifies.
The runner accepts `wellKnownIntrinsicObjects.js`, `compareArray.js`, `compareIterator.js`, `deepEqual.js`, `regExpUtils.js`, `proxyTrapsHelper.js`, `isConstructor.js`, `propertyHelper.js`, `testAtomics.js`, `testTypedArray.js` and `nans.js`.
The main agent cannot block. The runner accepts the Test262 flag `CanBlockIsFalse`.
The 5,358 runs cover selected JSON, date, Math, function, string, regular expression and array operations.
They also check collections, symbols, objects, proxies, errors, BigInt and buffers.
All ten scripts for `Math.sumPrecise` run. Boacam adds the finite terms as exact multiples of the smallest positive double. It rounds the sum once.
The runner checks 19 of the 20 scripts for `RegExp.escape`. One script needs a second realm.
The regular expression tests include all 114 generated Unicode set scripts and seven positive scripts for properties of strings.
The compiler checks 21 more scripts for invalid properties of strings in both strictness modes.
Each of these 42 rows has `phase=parse`. Only a syntax error passes this check. The runner does not execute these scripts.

All 54 scripts for the four legacy accessor methods on `Object.prototype` run.
These methods are `__defineGetter__`, `__defineSetter__`, `__lookupGetter__` and `__lookupSetter__`.
For a fractional number, `Number.prototype.toString(radix)` accepts each integer base from 2 through 36.
For bases other than 10, the interpreter uses the shortest fraction that rounds back to the input.
It calculates the rounding interval with integer arithmetic. This includes subnormal values and powers of two.
A [reference comparison](https://github.com/OpenHATOS/ECHeeweb/issues/96#issuecomment-7781449652) records nine differences between Chrome and SpiderMonkey in bases 3 and 5.
Boacam matched SpiderMonkey on all 55 examples. The release review remains open.

The suite includes all 48 scripts for `Number.prototype.toFixed`, `toExponential` and `toPrecision`.
It includes 64 of 65 scripts for `ArrayBuffer.prototype.slice` and `SharedArrayBuffer.prototype.slice`.
The immutable buffer suite includes the other script.

The suite includes 87 of 93 `DisposableStack` scripts and all six `Iterator.prototype[Symbol.dispose]` scripts.
The async disposal report includes five more stack scripts. One script needs a second realm.
The Rust tests check invalid receivers, error identity and nested errors directly.

The suite includes 249 of the 389 pinned Atomics scripts.
The immutable buffer suite includes nine more Atomics scripts.
The `waits.tsv` report checks 19 scripts in 76 runs. Seven scripts require a worker that can block.
The `agents.tsv` report checks 112 scripts in 448 runs with the Test262 agent API.
The runner starts each test in a dedicated worker thread. The `test262-agents` feature is a test dependency of `xtask`.
The browser does not install these hooks.

```sh
ECHEEWEB_TEST262=/path/to/test262 BOACAM_AGENT_REPORT="$PWD/agents.tsv" \
  BOACAM_WAIT_REPORT="$PWD/waits.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask -- --ignored --nocapture --test-threads=1 boacam_atomic_agents boacam_atomic_waits
```

Some scripts use `assert.throws` to check the constructor of the exception.

The `object.tsv` report covers 3,410 of 3,411 `Object` scripts and 17 of 18 `AsyncFunction` scripts in 13,668 checks.
It checks property descriptors, primitive conversions, array length changes and the effects of resizable buffers on typed arrays.
The async function checks cover construction, prototypes and function attributes. Async functions use the queue for promise reactions.
Two scripts need another realm. The report includes the two `Object` scripts that use promises.

The `prototypes.tsv` report covers 49 scripts in 196 checks.
These include all 15 `Object.prototype.__proto__` scripts, 21 function prototype scripts and 13 of the 14 `ThrowTypeError` scripts.
One script needs a second realm.
The prototype of `Object.prototype` stays null.
The restricted properties `caller` and `arguments` share one frozen function per realm.

The `intrinsics` job saves the object, prototype, function source, `eval`, primitive, date, instant, duration, utility and numeric reports for 30 days.

The `functions.tsv` report checks 416 scripts in 1,414 runs. It excludes 13 scripts that need another realm and 80 source text scripts.
It covers function creation, calls, construction, bound functions and `Symbol.hasInstance`.
Only ordinary non-strict functions have the legacy `caller` accessor. It does not expose a strict caller.

The `function-source.tsv` report checks 59 of 80 scripts for `Function.prototype.toString`.
It runs 236 checks with the Test262 helper `nativeFunctionMatcher.js` where specified.
The `async-functions.tsv` report checks the other 21 scripts for async functions and generators.
For JavaScript functions, the method preserves source comments, spacing, line endings and Unicode escapes.
For callable proxies and bound functions, it returns native function syntax without a property lookup.

The `async-functions.tsv` report covers 42 scripts in 168 checks.
In addition to source text, it checks 15 `AsyncGeneratorFunction` scripts, two generator prototype scripts and four `Symbol.asyncIterator` scripts.
The async iteration report covers seven more constructor scripts. The cross-realm report covers the last script.
An async generator call initializes the parameters and creates a suspended generator.
The interpreter keeps its frame alive across collections. Synchronous generator methods reject that receiver.
The methods `next`, `return` and `throw` add requests to the queue of that generator.
The generator processes requests in sequence.

#### Check promises and async iteration

Each agent has one queue for promise jobs. All realms of that agent share the queue.
At the checkpoint after a script, Boacam runs the jobs in sequence. This includes jobs that other jobs add.
A `WeakRef` keeps its target alive from creation or a successful `deref()` through the last promise reaction in that checkpoint.
The monitor counts jobs and rejections without a handler at the checkpoint.
It also counts these rejections when a script adds the first handler after the checkpoint.
If a promise handler throws, the derived promise normally rejects.
A custom `Symbol.species` constructor can supply a resolve or reject function that throws.
In that case, Boacam runs the remaining jobs and reports the first such exception at the checkpoint.
A fatal error, such as a resource limit, stops the queue immediately.
Use `cargo test --locked -p echeeweb-js --lib async_tests` to check the sequence and the release of references.

Compare the same job sequence with the pinned d8 and SpiderMonkey shells.
The script checks thenable resolution, exception handling and two requests to an async generator.

```sh
"$ECHEEWEB_D8" xtask/compat/testdata/async-order.js
"$SPIDERMONKEY" xtask/compat/testdata/async-order.js
cargo test --locked -p xtask boacam_job_order_matches_reference_shells
```

Each shell prints `generator, get, sync, assimilate, caught reason, finally, resolved 3, yield 1, return 2`.
The Rust test checks this sequence in both collection modes.

The `iterators` CI task saves these reports for the pinned Test262 revision.

| Report | Scripts | Checks | Scope |
| --- | ---: | ---: | --- |
| `promise.tsv` | 643 | 2,560 | Promise construction, resolution, thenables, reactions and static methods |
| `promise-proposals.tsv` | 89 | 356 | The `await-dictionary` proposal only |
| `async-iteration.tsv` | 100 | 400 | Async generators, synchronous iterator adapters and async iterator disposal |
| `from-async.tsv` | 95 | 372 | `Array.fromAsync` with iterators, array-like objects and mapper functions |
| `async-disposal.tsv` | 109 | 436 | All 104 `AsyncDisposableStack` scripts and five `DisposableStack` receiver checks |
| `async-language.tsv` | 5,988 | 21,416 | Async functions, arrows, methods, generators, `await`, `for await` and `await using` |

The language report selects scripts with the `async` flag or with `async` or `await` in the path.
It excludes fixtures, scripts with the `module` flag, and the `import/`, `module-code/` and `expressions/dynamic-import/` directories.
Of the 21,416 checks, 1,922 check for a syntax error without execution.
The default interpreter excludes `Promise.allKeyed` and `Promise.allSettledKeyed`.
The proposal tests use `Runtime::with_await_dictionary_proposal` to install these methods in each realm of the test agent.
For a script with the `async` flag, the test requires one success signal from the Test262 `$DONE` function.
The test fails if the function reports an error or if the number of signals is incorrect.

```sh
ECHEEWEB_TEST262=/path/to/test262 BOACAM_PROMISE_REPORT="$PWD/promise.tsv" \
  BOACAM_PROMISE_PROPOSAL_REPORT="$PWD/promise-proposals.tsv" \
  BOACAM_FROM_ASYNC_REPORT="$PWD/from-async.tsv" \
  BOACAM_ASYNC_LANGUAGE_REPORT="$PWD/async-language.tsv" \
  BOACAM_ASYNC_DISPOSAL_REPORT="$PWD/async-disposal.tsv" \
  BOACAM_ASYNC_ITERATION_REPORT="$PWD/async-iteration.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask -- --ignored --nocapture --test-threads=1 boacam_promise boacam_async_iteration boacam_from_async boacam_async_disposal boacam_async_language
```

#### Check eval and primitive values

The `eval.tsv` report covers all 10 scripts for the global `eval` function in 40 checks.
The `eval-code.tsv` report covers 294 of 347 scripts in 800 checks.
The other scripts need asynchronous execution, modules or a second realm.
A direct call can read local variables. An indirect call uses the global scope.
Strict code keeps its declarations in a separate scope.
For a runtime syntax error, the outer script must compile first.
A thrown string does not satisfy the check.

The `primitive.tsv` report covers 859 of 893 scripts in 3,406 checks.
It tests `Boolean`, `Number`, `BigInt`, `Symbol`, the global object, global constants, `isFinite` and `isNaN`.
It also tests the error constructors, `ThrowTypeError` and the `stack` accessor.
The other 34 scripts need another realm.

The `date.tsv` report covers 607 of 610 scripts for `Date` in 2,428 checks.
The local time zone in Boacam is UTC.
Three scripts test the constructor with a prototype from another realm.

The `instant.tsv` report covers all 467 scripts under `test/built-ins/Temporal/Instant` in 1,868 checks.
It tests constructors, epoch values, comparisons, rounding, ISO text, JSON and conversion to a zoned date and time.
It also checks `add`, `subtract`, `since`, `until` and `toLocaleString`. The separate `intl402` tests have their own reports.

The `duration.tsv` report covers all 545 scripts under `test/built-ins/Temporal/Duration` in 2,180 checks.
It tests property access order, calendar arithmetic, time zone transitions, totals and rounding.

The `temporal` job saves the `plain-date.tsv` report. It covers 656 scripts under `test/built-ins/Temporal/PlainDate` in 2,624 checks.
The large arithmetic tests for `since` and `until` allow 90 seconds each when the collector runs at each allocation.
The interpreter keeps its usual instruction and heap limits.

The same job checks all 493 `Temporal.PlainTime` scripts in 1,972 checks in `plain-time.tsv`.
It saves the 48 checks for 12 locale scripts in `time-intl.tsv`.
The `now.tsv` report has 284 checks for the 66 `Temporal.Now` scripts and five scripts for the `Temporal` object.
The `now-intl.tsv` report adds 12 checks for three time zone scripts.

The `plain-datetime.tsv` report covers 779 scripts for `Temporal.PlainDateTime` in 3,116 checks.
The `zoned-datetime.tsv` report covers 906 scripts for `Temporal.ZonedDateTime` in 3,624 checks.
The two equal-epoch tests for `since` and `until` check 660 combinations each.
Each test has a limit of four million instructions and 90 seconds.
These reports cover the built-ins directory. The locale tests run separately.

The `partial-date.tsv` report covers 199 `Temporal.PlainMonthDay` scripts and 511 `Temporal.PlainYearMonth` scripts in 2,840 checks.
It tests reference fields, leap years and conversions to full dates.

The `utility.tsv` report covers 917 of 957 scripts in 3,642 checks.
It includes all 327 scripts for `Math` and all 153 for `Reflect`.
It also covers 164 of 166 scripts for `JSON` and 273 of 311 for `Proxy`.
Of the other scripts, 39 need another realm and one needs a module namespace.

The `numeric.tsv` report covers 112 scripts in 448 checks.
Boacam uses the same functions for the global `parseInt` and `parseFloat` names and their `Number` properties.
One script checks that `BigInt` has no `parseInt` property.
Two scripts use `decimalToHexString.js` and test every UTF-16 code unit after a number.

The URI job writes `uri.tsv` and keeps it for 30 days.
It checks all 173 scripts for `encodeURI`, `decodeURI`, `encodeURIComponent` and `decodeURIComponent`.
It runs 692 checks. Two scripts test each of the 1,048,576 supplementary Unicode code points.
The test runner gives these two scripts a larger time and instruction budget.

The buffer job saves five reports in a separate artifact for 30 days.
Each suite runs scripts with normal and stress collection.
The runner uses up to six threads. Each script variant has its own realm.
The `buffer.tsv` report covers 1,048 scripts in 4,132 checks.
It includes 191 `ArrayBuffer` scripts, 103 `SharedArrayBuffer` scripts, 712 `TypedArrayConstructors` scripts and 42 `TypedArray` scripts outside the prototype directory.
The immutable suite checks 37 more scripts in these groups. Another 26 scripts need a second realm.

The `dataview.tsv` report covers 558 of 560 `DataView` scripts in 2,232 checks. Two scripts need a second realm.
For a detached or out-of-bounds view, `byteLength` and `byteOffset` return zero.
Reads and writes on that view throw a `TypeError`.
If the buffer grows to include the view again, both properties return their current values.

The `typed.tsv` report covers all 1,411 scripts in `test/built-ins/TypedArray/prototype`.
Sixteen scripts specify one strictness mode. The suite runs 5,612 checks.
The runner loads `resizableArrayBufferUtils.js` and `byteConversionValues.js` for scripts that specify these helpers.
The test limits allow for repeated checks across element types, buffer modes and large arrays.

The `immutable.tsv` report covers all 67 built-in scripts with the feature `immutable-arraybuffer` at the pinned revision.
It runs 260 checks. Four scripts specify one strictness mode.
For scripts that include `detachArrayBuffer.js`, the test host supplies `$262.detachArrayBuffer`.
The runner increases the limits for two scripts that test combinations of slice bounds and index descriptors.
The `codec.tsv` report covers 280 checks for all 70 built-in scripts with the feature `uint8array-base64`.
Both suites include the two scripts for decoder writes to immutable storage.
The path in each row identifies the Test262 case under `test/built-ins`.
The report includes the text budget and the cumulative use of UTF-16 units.

The `intrinsics` job saves two reports for strings and tagged templates.
The `string.tsv` report covers 1,220 of 1,223 `String` scripts and all seven `StringIteratorPrototype` scripts in 4,902 checks. Three scripts need another realm.
The `tagged-template.tsv` report covers 24 of 27 language scripts in 88 checks.
One needs another realm. Two need tail call optimization.
A tag receives the same frozen array each time the interpreter reaches the same template in a compiled script.
Its `raw` array preserves escape sequences. An invalid escape gives `undefined` for the corresponding element of the first array.

The `String/prototype/repeat/repeat-string-n-times.js` script constructs its expected result with 10,000 concatenations.
This loop alone allocates 50,005,000 units. The runner gives this case a budget of 67,108,864 units.
The default budget remains 4,194,304 units.

### Run the other Boacam Test262 suites

Use a new file for each report.

```sh
ECHEEWEB_TEST262=/path/to/test262 BOACAM_STRING_REPORT="$PWD/string.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_string -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_TAG_REPORT="$PWD/tagged-template.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_tagged_templates -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_OBJECT_REPORT="$PWD/object.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_object -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_PROTOTYPE_REPORT="$PWD/prototypes.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_prototypes -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_FUNCTION_REPORT="$PWD/functions.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_function_objects -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_ASYNC_SHAPE_REPORT="$PWD/async-functions.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_async_function_objects -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_SOURCE_TEXT_REPORT="$PWD/function-source.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_function_source -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_EVAL_REPORT="$PWD/eval-code.tsv" BOACAM_EVAL_FN_REPORT="$PWD/eval.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_eval -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_PRIMITIVE_REPORT="$PWD/primitive.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_primitive -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_DATE_REPORT="$PWD/date.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_date_operations -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_INSTANT_REPORT="$PWD/instant.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_instant -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_DURATION_REPORT="$PWD/duration.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_duration -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_PLAIN_DATE_REPORT="$PWD/plain-date.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_plain_date_operations -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_PARTIAL_DATE_REPORT="$PWD/partial-date.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_partial_date -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_PLAIN_DATETIME_REPORT="$PWD/plain-datetime.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_plain_datetime -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_ZONED_DATETIME_REPORT="$PWD/zoned-datetime.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_zoned_datetime -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_PLAIN_TIME_REPORT="$PWD/plain-time.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_plain_time -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_TIME_INTL_REPORT="$PWD/time-intl.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_time_intl -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_NOW_REPORT="$PWD/now.tsv" BOACAM_NOW_INTL_REPORT="$PWD/now-intl.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_now -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_UTILITY_REPORT="$PWD/utility.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_utility -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_URI_REPORT="$PWD/uri.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_uri -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_NUMERIC_REPORT="$PWD/numeric.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_numeric_parsers -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_BUFFER_REPORT="$PWD/buffer.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_buffer_constructors -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_DATAVIEW_REPORT="$PWD/dataview.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_dataview -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_TYPED_REPORT="$PWD/typed.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_typed -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_IMMUTABLE_REPORT="$PWD/immutable.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_immutable -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_CODEC_REPORT="$PWD/codec.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_codec -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_KEYED_REPORT="$PWD/keyed.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_keyed -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_GENERATOR_REPORT="$PWD/generator.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_generators -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_GENFN_REPORT="$PWD/genfn.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_genfn -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_YIELD_REPORT="$PWD/yield.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_yield -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_CLASS_REPORT="$PWD/classes.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_classes -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_ELEMENT_REPORT="$PWD/elements.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_elements -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_ITERATOR_REPORT="$PWD/iterator.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_iterator -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_PATTERN_REPORT="$PWD/patterns.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_patterns -- --ignored --nocapture
```

The baseline workflow saves the reports with the test revision and the number of steps for each runtime check.
The `keyed.tsv` report covers 919 of 925 scripts in 3,664 checks.
It covers `Map`, `Set`, their iterators, `WeakMap`, `WeakSet`, `WeakRef` and `FinalizationRegistry`.
Six constructor scripts need another realm.
It tests `Object.groupBy`, `Map.groupBy`, the `Map` and `Set` species getters and seven set operations.
It also covers `getOrInsert` and `getOrInsertComputed` on `Map` and `WeakMap`.

The `generator.tsv` report covers 82 of 84 scripts for `GeneratorFunction` and `GeneratorPrototype` in 328 checks.
Two scripts need a second realm.
The `genfn.tsv` report covers 563 of 564 generator declaration and expression scripts.
It contains 1,830 runtime checks and 155 syntax checks. One script needs a second realm.
The `yield.tsv` report covers all 63 scripts in `language/expressions/yield` with 234 runtime checks and six syntax checks.

The class report covers 310 of 318 scripts in 11 directories under `test/language/statements/class`.
The report includes 1,070 runtime checks and 74 syntax checks.
It covers class definitions, method names, accessors, parameters, strict mode, `super` and subclasses of built-in constructors.
The other eight scripts require asynchronous execution.

The element report covers 2,352 of 3,082 scripts.
It uses `expressions/class/elements`, `statements/class/elements` and the `private-field-*` files under `expressions/in` in `test/language`.
It runs 1,622 scripts in 6,468 runtime checks. The compiler checks 730 invalid scripts in 1,444 syntax checks.
The other 730 scripts need asynchronous execution or modules.
The class and element reports use separate sets of files.

A separate Linux job saves `iterator.tsv` for 30 days.
The iterator report covers 677 scripts under `test/built-ins/Iterator` and all 25 scripts under `test/built-ins/Object/fromEntries`.
The 2,808 runtime checks use both strictness modes with normal and stress collection.
They check the constructor, prototype, lazy helpers, joint iteration, consumers and property creation.
One iterator script needs another realm. Three scripts use the property observers in `temporalHelpers.js`.
Six scripts use `iteratorZipUtils.js` to check combinations of input lengths. The runner allows 100 million steps for each of these scripts.
The separate built-in report covers iterator disposal.

The pattern report covers all 1,606 scripts in eight directories under `test/language`.
The assignment directories are `expressions/assignment/destructuring` and `expressions/assignment/dstr`.
The other directories are the `dstr` subdirectories of `statements/let`, `statements/const`, `statements/variable`, `statements/try`, `statements/for` and `statements/for-of`.
A generator can suspend in a default expression, a computed key or an assignment target.
The interpreter runs 1,427 scripts in 5,512 checks. The compiler checks 179 invalid scripts in 316 parse checks.
The report contains 5,828 checks in total.

### Check Boacam arrays with Test262

Use the pinned Test262 checkout and a new report file.

```sh
ECHEEWEB_TEST262=/path/to/test262 BOACAM_ARRAY_REPORT="$PWD/array.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_array_operations -- --ignored --nocapture
```

The `arrays` job checks 3,006 scripts under `Array` and `ArrayIteratorPrototype`.
It runs 11,918 checks with normal and stress collection. The report excludes 16 scripts that need another realm and 95 scripts for `Array.fromAsync`.
Two typed array concatenation scripts have a larger instruction budget. The stress tests allow extra time for the stable sort of 2,048 records.

`Array.from` and `Array.of` use the constructor you supply.
Methods such as `map` and `slice` use `Symbol.species` to select the result constructor.
For sparse arrays, Boacam can skip absent indices on ordinary prototype chains.
It checks for changes after callbacks and preserves individual property checks on proxies.

### Check Boacam regular expressions with Test262

Use the pinned Test262 checkout and two new report files.

```sh
ECHEEWEB_TEST262=/path/to/test262 BOACAM_REGEXP_REPORT="$PWD/regexp.tsv" \
  BOACAM_REGEXP_SET_REPORT="$PWD/regexp-sets.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask -- \
  --ignored --nocapture --test-threads=1 boacam_regexp_operations boacam_regexp_sets
```

The `regexp` job saves two reports. They cover 1,431 of 1,896 scripts in `RegExp` and `RegExpStringIteratorPrototype`.

| Report | Scripts | Checks | Parse checks within the total |
| --- | ---: | ---: | ---: |
| `regexp.tsv` | 1,289 | 4,810 | 342 |
| `regexp-sets.tsv` | 142 | 526 | 42 |

The second report covers generated Unicode sets and properties of strings.
These reports exclude 441 generated code point property scripts and 12 character class escape scripts.
Another 12 scripts need a second realm.

The same job checks the matcher predicates for 3,527 patterns from the 453 range scripts.
This separate test does not execute the JavaScript harness.
The generator checks the SHA-256 digest of each [Unicode Character Database](https://www.unicode.org/ucd/) archive ([Unicode License v3](https://www.unicode.org/license.txt)).
It compares the 441 property fixtures with Unicode 17 before it generates the expected sets for Unicode 18.
The two versions differ in 90 of these sets. The 12 character class fixtures use the original Test262 ranges.

```sh
for v in 17 18; do
  curl -fsSL --retry 3 "https://www.unicode.org/Public/$v.0.0/ucd/UCD.zip" -o "ucd$v.zip"
done
python3 tools/unicode_escapes.py /path/to/test262 . > unicode-tables.tsv
BOACAM_ESCAPE_TABLES="$PWD/unicode-tables.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p echeeweb-js --lib unicode_escape_tables -- --ignored --nocapture
```

### Check Boacam locale operations with Test262

Use the pinned Test262 checkout and a new file for the report.

```sh
ECHEEWEB_TEST262=/path/to/test262 BOACAM_LOCALE_METHOD_REPORT="$PWD/locale-method.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_locale_methods -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 BOACAM_INTL_REPORT="$PWD/intl.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_intl -- --ignored --nocapture
ECHEEWEB_TEST262=/path/to/test262 \
  BOACAM_TEMPORAL_INTL_REPORT="$PWD/temporal-intl.tsv" \
  BOACAM_PARTIAL_INTL_REPORT="$PWD/partial-intl.tsv" \
  BOACAM_DTF_TEMPORAL_REPORT="$PWD/dtf-temporal.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask -- \
  --ignored --nocapture --test-threads=1 boacam_temporal_intl boacam_partial_intl boacam_dtf_temporal
```

For `datetime-locales`, use a separate checkout at [Test262 revision 61dc4de](https://github.com/tc39/test262/commit/61dc4de40b466df629a796773055b825e7a9e8fe).
This revision corrects the four US time zone identifiers in `Temporal/ZonedDateTime/links.js` for IANA 2026d.
The other locale scripts and the harness are identical to the baseline. Each report records its revision.

```sh
git -C /path/to/test262 fetch origin 61dc4de40b466df629a796773055b825e7a9e8fe
git -C /path/to/test262 worktree add --detach /path/to/test262-datetime 61dc4de40b466df629a796773055b825e7a9e8fe
ECHEEWEB_TEST262=/path/to/test262-datetime BOACAM_DATETIME_INTL_REPORT="$PWD/datetime-intl.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_datetime_intl -- --ignored --nocapture
```

The locales job saves `intl.tsv`, `number.tsv` and `locale-method.tsv` for 30 days.
The three reports cover 1,279 different scripts under `test/intl402`.
The temporal job adds 15 locale scripts for `PlainTime` and `Now`.
Two jobs check 2,116 more scripts in both strictness modes with normal and stress collection.
The `realms-intl.tsv` report adds 11 scripts. Together, the reports cover 3,417 default scripts and four proposal-only scripts.

| Job | Report | Scripts | Scope |
| --- | --- | ---: | --- |
| `temporal-locales` | `temporal-intl.tsv` | 543 | Duration, Instant and PlainDate |
| `temporal-locales` | `partial-intl.tsv` | 422 | PlainYearMonth and PlainMonthDay |
| `datetime-locales` | `datetime-intl.tsv` | 1,086 | PlainDateTime and ZonedDateTime |
| `temporal-locales` | `dtf-temporal.tsv` | 65 | DateTimeFormat with Temporal values |

The zone identity test compares each pair of the 445 primary identifiers.
This test has a limit of 64 million instructions and 1,200 seconds per run.
The range checks compare text and the source of each part.
Plain values keep their local date and time. An instant uses the time zone of the formatter.
Two large calendar comparisons in `formatToParts` have limits of 64 million instructions and 1,200 seconds per run.

The `locale-method.tsv` report adds 288 checks for 72 scripts.
It covers all 22 scripts at the top level and locale methods on arrays, typed arrays, strings, numbers and BigInts.
It also checks locale identifiers, the order of option reads, date ranges and duration parts.
Three scripts use `getLocaleSupportInfo` to test 640 combinations of languages, scripts and regions per constructor.
The runner gives these scripts up to 64 million instructions and 900 seconds per run.
The other stress checks in this report have a 90-second time limit.

The following counts apply to `intl.tsv`.
The suite runs 957 scripts in both strictness modes with normal and stress collection, for 3,828 runs.
It loads the original `testIntl.js` helper when a script requires it.
The suite includes the `Intl` object, all pinned `getCanonicalLocales` cases and selected `Intl.Locale` cases.
The locale method report includes two more `Intl.Locale` scripts for Unicode extension values.
The suite includes all 22 pinned scripts for `getTextInfo` and `getWeekInfo`.
It also includes all 18 scripts for `getCalendars` and `getHourCycles` and eight of ten scripts for `getNumberingSystems`.
The number format suite includes the other two scripts. They require `Intl.NumberFormat.supportedLocalesOf()`.
All six time zone list scripts and all 13 collation list scripts run.
The suite includes 174 of 246 `Intl.DateTimeFormat` scripts, 12 `Date` scripts and the fallback symbol description.
The locale method report adds six date format scripts. Of the other scripts, 65 need Temporal and one needs another realm.
The suite includes 64 of 65 `Intl.Collator` scripts and all ten `String.prototype.localeCompare` scripts.
One collator script requires another realm.
The Rust tests check that a call to `Intl.Collator` ignores the receiver.
The suite includes all 25 `Intl.supportedValuesOf` scripts.
The currency name script checks all 17,576 three-letter codes. Its limits are 18 million instructions, 524,288 entries and 180 seconds.
The suite includes 56 of 57 `Intl.DisplayNames` scripts. The other script needs a second realm.
The Rust tests check invalid receivers directly.
It includes 100 of 110 `Intl.DurationFormat` scripts. The locale method report adds the other ten scripts.
Rust tests also check positive duration parts, the length property and option order.
The suite includes 80 of 81 `Intl.ListFormat` scripts and 79 of 80 `Intl.RelativeTimeFormat` scripts.
For each formatter, one script requires another realm.
The suite includes 77 of 79 `Intl.Segmenter` scripts. Two scripts need a separate realm.
Three multilingual scripts use up to six million instructions and 120 seconds per run.
These are `containing/iswordlike.js`, `containing/word-iswordlike.js` and `segment-grapheme-iterable.js` under `Segmenter/prototype/segment`.
The other interpreter limits stay at their defaults for these scripts.
The suite includes 51 of 53 `Intl.PluralRules` scripts.
The locale method report adds one script. One needs another realm.
Rust tests check constructor calls without `new` and the option read order directly.

### Check Boacam number formats with Test262

Use a new file for each run.

```sh
ECHEEWEB_TEST262=/path/to/test262 BOACAM_NUMBER_REPORT="$PWD/number.tsv" \
  cargo test --config profile.test.package.echeeweb-js.opt-level=2 --locked -p xtask boacam_number_format -- --ignored --nocapture
```

The baseline workflow saves `number.tsv`. It runs 248 of 251 pinned `Intl.NumberFormat` scripts and two `getNumberingSystems` scripts.
Each script runs in both strictness modes with normal and stress collection. The report contains 1,000 checks.
The tests cover options, locale selection, decimal, currency, unit and percent output, rounding, signs, exponents and parts.
The selection includes all 21 range tests and three tests for the optional legacy constructor behavior.
The range tests include a generator for comparisons. Rust tests check the part values, sources, prototypes and property attributes directly.
The locale suite runs `NumberFormat/this-value-ignored.js`. The locale method report checks option read order. One script needs a second realm.
A Rust test uses a proxy to check the option read order without the Temporal helper.
The exhaustive unit tests and the significant digit carry test use up to four million instructions each.
The mixed rounding priority test uses up to 16 million instructions and 16 nested callbacks.
These larger limits apply only to the test harness.

### Use the Boacam interpreter from Rust

Create a runtime before you create the realm.

```rust
use echeeweb_js::boacam::runtime::{Limits, Response, Runtime};

let mut runtime = Runtime::new(Limits::default()).unwrap();
let monitor = runtime.monitor();
let stop = runtime.cancellation();
runtime.register("keep", |callback| {
    callback.collect();
    Response::Argument(0)
}).unwrap();
let mut realm = runtime.into_realm();
let handle = realm.evaluate_rooted("keep({answer: 42})").unwrap();
assert_eq!(realm.rooted_count(), 1);
drop(handle);
assert!(monitor.stats().collections > 0);
stop.cancel();
```

The collector traces the active frames, environments, callback arguments and live handles.
A synchronous generator retains its suspended frames until it resumes or becomes unreachable.
The methods `next()`, `throw()` and `return()` resume the same interpreter stack.
A `finally` block can yield another value before a pending return completes.
Use `Response::Argument` or `Response::Throw` to preserve the identity of an argument.
A snapshot of an object does not keep the object alive.
A snapshot does not use a root slot in Boacam.
If the root table is full, Boacam rejects a request for a handle before the script starts.
A host callback cannot start another script on the same thread, even with a different backend.
The collector runs after each script and at heap thresholds.
Set `Limits::stress_gc` to collect before each interpreter step.
The collector skips permanent objects whose references lead only to other permanent objects.
It resumes checks for an object when the runtime requests mutable access to it.
For other objects, the collector can skip the public property values until a write adds a heap reference or an accessor.
The collector checks prototypes, symbol keys, private fields and internal slots separately.

| Resource | Default limit |
| --- | --- |
| Script size through the realm | 128 KiB |
| Steps per runtime | 1,000,000 |
| Nested script calls | 64 |
| Active block frames | 2,048 |
| Operand values | 65,536 |
| Iterations per loop | 10,000 |
| Live heap cells, except the initial built-in objects | 16,384 |
| Nested calls through built-ins, accessors and proxy operations | 12 |
| Buffer allocations per runtime, including growth | 16 MiB |
| BigInt magnitude | 262,144 bits |
| Root handles | 4,096 |
| Text units per runtime | 4,194,304 |
| Binding and property slots per runtime | 131,072 |
| Time per script | 10 seconds |

Set `Limits::nested_callbacks` to change the depth limit for calls through built-ins. The maximum is 16.
The interpreter checks cancellation and time between steps and after a host callback.
A callback must return promptly. A callback can use `cancelled()` to check for a stop request.
Cancellation applies to all realms in the runtime. A script cannot catch a limit error.
These limits do not set a memory limit for the browser process.

The interpreter supports ordinary, default and rest parameters, closures, data properties, loops, `switch` and exception handlers.
It supports synchronous `for…of`, `for…in` and object patterns in parameters and declarations.
Use `Function('a', 'return a + 1')` to compile an ordinary function from source in the experimental interpreter.
The function uses the global environment of its realm. It cannot read local variables from the caller.
The interpreter checks the generated parameter and body boundaries and verifies the bytecode before use.
The source counts toward the runtime text budget. The normal parser limits apply.
Browser policy checks for dynamic code are part of [host integration](https://github.com/OpenHATOS/ECHeeweb/issues/92).
Use `Function.prototype.bind` to set a receiver and initial arguments.
Global object properties support descriptors. Top-level `let` and `const` bindings stay separate.
The object model and built-ins are incomplete.
Ordinary functions expose `arguments`. Arrow functions use the enclosing binding.
In a non-strict function with simple parameters, an argument index and its parameter share a value.
For repeated parameter names, only the last occurrence can share a value.
Deletion, conversion to an accessor or removal of write access breaks this link.
Strict functions and functions with default, rest or destructured parameters keep separate values.
Default expressions can read earlier parameters. A closure in a default expression cannot see declarations in the function body.
Array patterns support names, skipped elements and a final rest name.
Declarations and synchronous `for…of` loops can use nested array and object patterns.
An element or property can specify a default expression.
Boacam can construct regular expressions and read their source and flags.
Boacam removes simple outer groups before the recursive parse. It restores each capture when a match succeeds.
This step applies only to plain capture groups and `(?:…)` groups around the entire pattern.
The inner pattern must have no groups, character classes or escapes.
The recursive parser limits group and character class nesting to 32 levels.
With the `v` flag, the parser counts all opening parentheses and brackets toward this limit, including escaped characters.
Use `exec`, `test`, `match`, `matchAll`, `search`, `replace`, `replaceAll` and `split` with supported patterns.
Replacement templates can refer to numbered and named captures.
The matcher counts steps against the script budget.
The operand limit also bounds the pattern length in UTF-16 units, saved alternatives, captures and pending operations.
Each parse costs one step per pattern unit.
The `matchAll` iterator copies the initial `lastIndex` and searches for each match on demand.
A regular expression argument to `String.prototype.matchAll` needs the global flag.
Boacam supports scoped `i`, `m` and `s` flags and Unicode properties of individual code points.
The `v` flag permits union, intersection and subtraction of nested sets with code points and strings.
For example, `/[\q{a|abc|ab}]/v.exec("abc")[0]` returns `"abc"`.
The matcher tries the longest string first. It can retry a shorter string if the rest of the pattern fails.
Lookbehind uses the same rule in reverse. An empty alternative can match at the end of the input.
The operand limit bounds saved alternatives. Each comparison consumes part of the script budget.

The seven emoji string properties use Unicode Emoji 17.0, the version in the pinned Test262 scripts.
The `emojis` 0.9.0 catalog and nine individual components supply 3,953 distinct strings.
These properties include basic emoji, keycaps, flags, modifiers, tag sequences, zero-width joiner sequences and their union, `RGI_Emoji`.
Only fully qualified sequences and the individual components match. The code point properties use the separate ICU4X data described below.

#### Classes and inheritance

The interpreter supports class declarations, class expressions, public fields, methods, accessors and static blocks.
Use `extends` to inherit from another class. A derived constructor can use `this` after `super()` returns.
An arrow function in the constructor shares this binding.
The interpreter evaluates computed keys once per class. It creates instance fields for each new object.
For a computed assignment such as `obj[key] += 1`, the interpreter converts the key once and reuses it for the write.
The [reference comparison](https://github.com/OpenHATOS/ECHeeweb/issues/96#issuecomment-7784001797) records differences between Chrome and SpiderMonkey.
For example, `class Counter extends Iterator { n = 0; next() { return { value: this.n++ }; } }` defines an infinite iterator.
The expression `new Counter().take(3).toArray()` returns `[0, 1, 2]`.

A class can declare private fields, methods and accessors.
For example, `class Box { #value = 1; read() { return this.#value; } static has(o) { return #value in o; } }` declares a private field.
`Box.has(new Box())` returns `true`. An object that inherits from the instance does not have the private field.
A public property named `"#value"` is separate from the private field.
By default, a class can add private elements after `Object.preventExtensions()`.
The [TC39 proposal](https://tc39.es/proposal-nonextensible-applies-to-private/) changes this operation to throw a `TypeError`.
The Test262 runner calls `Runtime::enable_private_extensibility_proposal()` for scripts with the corresponding feature tag.
The report identifies these rows with `proposal=nonextensible-applies-to-private`.
Neither `Reflect.ownKeys()` nor the legacy accessor methods expose private elements.
An auto-accessor such as `accessor size = 1` uses a private slot for each instance.

A direct `eval` in a class method can use the private names in its scope.
A field initializer can use `super.x` in a direct call to `eval`.
It cannot use `arguments` or call `super()` in that code.

The `Error.prototype.stack` getter returns a string for an error object.
Boacam records up to 32 source offsets in UTF-16 code units.
The trace excludes host file paths and local variables.
The setter accepts only strings. It can create an own property that hides the trace.

Boacam does not have full support for decorators, async resource management or modules.
The interpreter does not send unsupported scripts to Boa.

#### Exact times

Use `new Date(-1).toTemporalInstant()` to convert a date to an instant.
Its `epochNanoseconds` value is `-1000000n`. The ISO string is `1969-12-31T23:59:59.999Z`.
For instants before the epoch, `epochMilliseconds` rounds down.
For example, `new Temporal.Instant(-1n).epochMilliseconds` returns `-1`.

Use `Temporal.Instant.from("2024-03-10T07:00Z").toZonedDateTimeISO("America/New_York")` to apply the local time zone rules.
The result has hour 3 and offset `-04:00`.
The interpreter uses the same IANA data as `Intl`.
It uses [temporal_rs 0.2.6](https://docs.rs/temporal_rs/0.2.6/temporal_rs/) for calendar arithmetic with default features off.
Boacam supplies the JavaScript objects, type conversions and time zone provider.
Use `instant.add({seconds: 1})` to get an instant one second later.
The methods `since` and `until` return a `Temporal.Duration`.
For example, `new Temporal.Instant(0n).until(new Temporal.Instant(1500000000n)).toString()` returns `PT1.5S`.
Duration fields use JavaScript number precision. The formatter reads these fields directly from a duration object.

Use `Temporal.Duration.from("PT1H30M").round("hour")` to get a duration of two hours.
The `with` method returns a new duration and keeps the original value.
For calendar units, supply a reference date.
For example, `Temporal.Duration.from("P1M").total({unit: "days", relativeTo: "2024-02-01"})` returns 29.
A time zone can change the length of a day.
For example, `Temporal.Duration.from("P1D").total({unit: "hours", relativeTo: "2024-03-10[America/New_York]"})` returns 23.

Use `Temporal.PlainDate` for a date without a time or time zone.
For example, `Temporal.PlainDate.from("2024-01-31").add({months: 1}).toString()` returns `2024-02-29`.
The default overflow rule limits the day to the last day of February.
Pass `{overflow: "reject"}` as the second argument to `add` to get a `RangeError` instead.
Use `date.toZonedDateTime({timeZone: "America/New_York", plainTime: "02:30"})` to apply a time zone.
On March 10, 2024, this returns 03:30 because the clock skips one hour.

Use `Temporal.PlainTime` for a time without a date.
For example, `Temporal.PlainTime.from("23:59:59.999999999").add({nanoseconds: 1}).toString()` returns `00:00:00`.
Use `Temporal.Now.instant()` for the current instant. It uses the same millisecond clock as `Date.now()`.
The default time zone is UTC. Use `Temporal.Now.zonedDateTimeISO("Asia/Tokyo")` to select a different zone.
A formatter uses its time zone for an instant. A plain date or time keeps its original fields.

Use `Temporal.PlainDateTime` for a calendar date and a clock time without a time zone.
Use `Temporal.ZonedDateTime` to include the zone rules in date arithmetic.
For example, create a value with `let z = Temporal.ZonedDateTime.from("2024-03-10T00:00[America/New_York]")`.
The value of `z.hoursInDay` is 23 because the clock moves forward one hour.
The expression `z.add({days: 1})` gives midnight on March 11.
The expression `z.add({hours: 24})` gives 01:00 on March 11.
Use `z.getTimeZoneTransition("next")` to get the next change in the UTC offset.
This method skips changes to the abbreviation alone. It returns `null` if the zone has no further changes.
IANA 2026d restored separate rules for `EST5EDT`, `CST6CDT`, `MST7MDT` and `PST8PDT`.
For example, `EST5EDT` and `America/New_York` have different UTC offsets in July 1966.

Use `Temporal.PlainMonthDay` for a date that repeats each year.
For example, `Temporal.PlainMonthDay.from("02-29").toPlainDate({year: 2023})` gives February 28, 2023.
Use `Temporal.PlainYearMonth` when the day is unknown.
For example, `Temporal.PlainYearMonth.from("2024-01").add({months: 2}).toString()` returns `2024-03`.
Tests of calendar and locale support are still in progress.

#### Iterator methods and patterns

Use `Iterator.from(source)` to read a string, an iterable object or an object with a `next` method.
For example, `Iterator.from("a😀b").toArray()` returns `["a", "😀", "b"]`.
A wrapper saves the original `next` method. It looks up `return` when you close it.
Use `every`, `some`, `find`, `forEach`, `reduce`, `includes`, `join` or `toArray` on the iterator.
An early result or a callback exception closes the iterator. A failed iterator step does not call `return`.

Use `map`, `filter`, `flatMap`, `take` and `drop` to process values on demand.
For example, `Iterator.from([1, 2, 3]).drop(1).map(x => x * 2).toArray()` returns `[4, 6]`.
Use `chunks(2)` for separate groups and `windows(2)` for pairs that overlap.
Use `windows(2, "allow-partial")` to get a single group if the source has only one value.

`Iterator.concat(a, b)` reads each source in sequence.
`Iterator.zip([a, b])` returns a pair at each step until one source ends.
Use `{ mode: "strict" }` to reject unequal lengths or `{ mode: "longest", padding: [0, 0] }` to fill absent values.
`Iterator.zipKeyed({ a, b })` returns objects with a null prototype. Its padding uses the same property keys.
`Object.fromEntries(pairs)` creates an ordinary object from key and value pairs. Each pair can specify a string or symbol key.

Array and object patterns support nested assignments, computed property names, default values and rest elements.
For example, `let x, rest; ({a:x, ...rest} = {a:1, b:2})` sets `x` to 1 and `rest` to `{b:2}`.
Object rest copies enumerable own properties, including symbol keys.
A `catch` parameter can use a pattern. If the pattern throws, the interpreter skips the handler body and still runs `finally`.
In non-strict scripts, `with` checks `Symbol.unscopables` before it selects a property as a binding.

#### Synchronous resource disposal

Use `new DisposableStack()` to collect resources for an explicit call to `dispose()`.
Use `stack.use(resource)` for an object with a `Symbol.dispose` method.
Use `stack.adopt(value, callback)` to pass a value to a callback at disposal.
Use `stack.defer(callback)` to register a callback without arguments.

```js
const stack = new DisposableStack();
const order = [];
stack.defer(() => order.push("first"));
stack.adopt("last", value => order.push(value));
stack.dispose();
order.join(","); // "last,first"
```

The stack sets `disposed` to `true` before the first callback. A second call to `dispose()` has no effect.
A call to `move()` transfers the resources to a new stack and marks the old stack as disposed.
If a callback throws, the stack calls the remaining callbacks in reverse order.
A single exception keeps its identity. Each subsequent exception becomes the `error` of a new `SuppressedError`.
The `suppressed` property holds the previous exception.
The iterator disposal method calls `return` if available and discards the result.

Use a `using` declaration in a block or function for automatic disposal.

```js
const events = [];
{
  using stack = new DisposableStack();
  stack.defer(() => events.push("closed"));
  events.push("open");
}
events.join(","); // "open,closed"
```

Each binding is read-only. A value of `null` or `undefined` needs no disposal method.
The interpreter saves the method when it initializes the binding.
A return or an exception also causes disposal. A host interruption stops script execution immediately.
In `for (using x of items)`, each iteration disposes its own resource before the next iteration.
A resource in the initializer of a three-part `for` statement lasts until the loop ends.
In an async function, use `await using` for a resource with a `Symbol.asyncDispose` method.
If this method is absent, Boacam uses `Symbol.dispose`.
For explicit disposal, use `new AsyncDisposableStack()` and `await stack.disposeAsync()`.
Boacam waits for each async method before it disposes the preceding resource.
If two methods throw errors, a `SuppressedError` retains both errors.

#### JSON

`JSON.parse` reads UTF-16 input. The reviver receives a context object as its third argument.
For an unchanged primitive value, `context.source` contains the original JSON token.
Use `JSON.rawJSON` with a valid primitive token to preserve its spelling in `JSON.stringify`.
For example, a replacer can return `JSON.rawJSON(String(value))` for a BigInt.
`JSON.isRawJSON` checks the internal mark on a raw JSON object.

The parser, reviver and serializer use explicit stacks. The frame limit bounds their depth.
The operand limit bounds array traversal and the number of pending property names.
The text budget includes escaped output and indentation.
The `realms.tsv` report covers the two JSON scripts that require a second realm.

#### Dates and numbers

The experimental interpreter uses UTC for local and UTC date operations.
`Date.now()` uses the system clock in milliseconds.
The date parser accepts ISO calendar dates and timestamps with optional offsets.
It also accepts the UTC and local strings that this interpreter produces for whole seconds.
The parser does not cover all implementation-specific date formats.

Math functions use Rust floating-point operations.
`Math.random()` uses a separate keyed hash for each runtime. Do not use it for cryptography.
The fixed Test262 cases do not depend on the current time or a random value.

#### Check object and built-in behavior

Use the test names below with `cargo test --locked -p echeeweb-js`.
Each script runs with normal collection and stress collection.
The table lists the scope of the checks. A pass does not prove support for the complete built-in.

| API | Test name | Checks |
| --- | --- | --- |
| `Object`, `Reflect` | `descriptors_prototypes_and_reflection` | Descriptor flags, accessors, inheritance, key order, freeze and seal |
| `Reflect.get`, `Reflect.set` | `explicit_reflect_receivers`, `utility.tsv` | Accessors, inherited properties, receiver attributes and explicit undefined values |
| `String`, `Boolean`, `Number` | `string_code_units_and_conversion` | UTF-16 indices, iteration, search, replacement, wrappers and conversion |
| `RegExp` | `regexp_construction` | Source, flags, `lastIndex`, syntax errors and string method restrictions |
| RegExp nesting | `regexp_nesting_limit` | Nested groups, escaped delimiters, character classes and adjacent groups |
| RegExp execution | `regexp_execution`, `regexp_work_limits` | Captures, indices, backreferences, lookaround, sticky and global matches, and work limits |
| RegExp iteration | `regexp_match_all` | Lazy evaluation, iterator lifetime, species constructors and UTF-16 offsets |
| `Intl.getCanonicalLocales`, `Intl.Locale` | `locale_lists_and_options`, `intl::tag::tests` | Aliases, duplicate subtags, locale lists, option values, likely subtags, case conversion, text direction, week data, calendars, collations, hour cycles and number systems |
| Unicode string sets | `regexp_string_sets`, `emoji_17_sequence_inventory` | Set operations, longest match, backtracking, lookbehind, UTF-16 offsets, empty strings and emoji sequence counts |
| `Intl.Segmenter` | `segment_boundaries_and_independent_cursors` | Combining marks, emoji, isolated surrogates, word types, sentence boundaries and independent iterators |
| `Intl.DisplayNames` | `display_names_localization_and_fallback`, `all_cldr_display_names_are_searchable` | Localized names, fallback, dialects, code validation and lookup of generated data |
| `Intl.DurationFormat` | `duration_clock_and_exact_subseconds` | Digital time, fractions, signs, input limits, part units, property order and duration strings |
| `Intl.supportedValuesOf` | 22 pinned Test262 scripts | Keys, sorted arrays, required values and agreement with other formatters |
| `Intl.ListFormat` | `list_patterns_and_iterator_close` | Spanish and Hebrew separators, Māori suffixes, UTF-16 strings, option order and iterator errors |
| `Intl.RelativeTimeFormat` | `relative_time_direction_digits_and_coercion` | Negative zero, exact offsets, Arabic patterns, rounded values, unit parts and option order |
| `Intl.PluralRules` | `plural_selection_and_option_order`, `cldr_plural_examples` | Cardinal and ordinal categories, ranges, visible digits, compact exponents and CLDR examples |
| `Intl.NumberFormat`, `Number` and `BigInt` locale methods | `number_format_precision_locales_and_receivers`, `localized_units_follow_rounded_values`, `compact_notation_scales_and_carries`, `number_range_conversion_parts_and_legacy_receivers`, `localized_currency_names` | Exact digits, rounding, grouping, parts, signs, receiver checks and locale data |
| `Intl.Collator`, `String.prototype.localeCompare` | `collator_comparison_and_options` | Locale lookup, extension overrides, option order, comparison functions, numeric order and accents |
| Unicode patterns | `regexp_unicode_and_modifiers` | Script extensions, categories, binary properties, case closure, set operations and scoped flags |
| `using` declarations | `using_declarations_unwind_on_scope_exit` | Block and function exits, loop order, exceptions and read-only bindings |
| `DisposableStack` and iterator disposal | `disposable_stack_roots_reentry_and_suppression` | Callback order, nested disposal, moves, receivers and errors |
| `Intl.DateTimeFormat` and `Date` locale methods | `localized_dates_preserve_offsets_fields_and_range_sources`, `timezone_identifiers_and_transitions` | Zone names, offsets, clock changes, field widths and range sources |
| Buffer subclasses | `buffer_species_can_change_the_source` | Source resize, detachment, shared storage and custom constructors |
| Number formatting | `number_digit_rounding_and_receivers`, `nondecimal_fractional_numbers` | Fractional radix conversion, decimal ties, exponent changes, subnormal values, precision and receiver checks |
| Private elements | `private_names_and_receiver_identity` | Class identity, field order, methods, getters, setters, auto-accessors, proxy receivers and private membership |
| Classes | `class_construction_and_method_receivers` | Lexical names, inheritance, field order, accessors, method receivers, derived constructors and static blocks |
| Lazy iterator helpers | `lazy_iterator_state_and_close_order` | Callback reentry, nested cleanup, joint iteration, padding, partial groups and symbol keys |
| Iterator methods | `iterator_consumers_cache_next_and_close_on_early_exit` | Wrapper identity, lookup order, callbacks, reductions and early exits |
| Assignment patterns | `assignment_pattern_references_and_object_rest` | Target evaluation, symbol keys, default names, nested assignments and exceptions |
| Iterator prototypes | `iterator_prototype_identity`, `array_iterator_reentrant_getters` | Shared parent, receiver checks, nested calls, exceptions and buffer size changes |
| String pattern methods | `regexp_match_and_search` | Custom symbol methods, empty matches, UTF-16 positions and restoration of `lastIndex` |
| Nested array and object patterns | `nested_pattern_iteration` | Rest elements, default values, skipped elements, iterator close order and exceptions |
| Mapped arguments | `mapped_arguments` | Writes in both directions, duplicate names, deletion, descriptors, receivers and escaped closures |
| Parameter scope | `parameter_initialization`, `default_parameter_var_environment` | Default expressions, iterator close, parameter visibility and body declarations |
| `arguments` | `function_arguments` | Indexed values, length, iteration, arrow functions, parameter shadowing and strict access restrictions |
| RegExp replacement and split | `regexp_replace_and_split`, `regexp_dynamic_pattern_limits` | Capture templates, callback order, custom constructors, empty matches and quotas |
| `Date` | `date_calendar_and_time_clip` | UTC calendar, boundary values, offsets, conversions and date changes |
| `Math` | `math_numbers_and_conversions`, `utility.tsv` | Signed zero, powers, rounding, integer multiplication and conversion order |
| Spread and rest syntax | `spread_and_rest_iteration` | Array and object literals, argument lists, rest arrays and custom string methods |
| Unicode string methods | `unicode_transformations_in_scripts`, `boacam::runtime::unicode` | All four normalization forms, surrogate pairs, lone surrogates, case conversion and output limits |
| `Temporal.PlainTime`, `Temporal.Now` | `temporal_instants_and_calendar_fields`, `plain-time.tsv`, `now.tsv`, `time-intl.tsv`, `now-intl.tsv` | Clock precision, midnight, time zones and locale options |
| `Temporal.PlainMonthDay`, `Temporal.PlainYearMonth` | `temporal_instants_and_calendar_fields`, `partial-date.tsv` | Reference dates, leap years and arithmetic |
| `Temporal.PlainDateTime`, `Temporal.ZonedDateTime` | `temporal_instants_and_calendar_fields`, `plain-datetime.tsv`, `zoned-datetime.tsv` | Calendar fields, time intervals and offset transitions |
| `Temporal.PlainDate` | `temporal_instants_and_calendar_fields`, `plain-date.tsv` | Date arithmetic, calendars, format and conversion to a zoned time |
| `Temporal.Duration` | `temporal_instants_and_calendar_fields`, `duration.tsv` | Field changes, calendar units, time zones and rounding |
| `Date`, `Temporal.Instant` | `temporal_instants_and_calendar_fields`, `date.tsv`, `instant.tsv` | Time limits, epoch conversion, rounding and time zones |
| `Error` and native error types | `javascript_error_objects`, `primitive.tsv` | Constructor identity, messages, causes, aggregate errors and explicit throw values |
| `Proxy` | `proxy_traps_and_invariants`, `proxy_descriptor_presence_and_new_target`, `utility.tsv` | Trap results, target restrictions, descriptor fields and constructor arguments |
| `Proxy.revocable` | `proxy_lifetime_and_recursion` | Revocation during trap access, collection and the recursion limit |
| `JSON` | `json_structures_and_callbacks`, `json_resource_limits`, `json::lexer`, `utility.tsv` | Syntax, UTF-16, source text, callbacks, raw tokens, cycles and quotas |
| Control flow | `iteration_and_switch` | Per-iteration bindings, iterator close, inherited properties, case selection and fallthrough |
| `Function` constructor | `dynamic_functions_use_global_scope_and_validate_delimiters` and 50 Test262 scripts | Global scope, parameter conversion, syntax errors, name, length and custom prototypes |
| `Object.prototype.__proto__`, `Function.prototype` | `immutable_root_and_function_metadata`, `prototypes.tsv` | Prototype changes, restricted accessors and property order |
| `Function.prototype.toString` | `function_source_spans_and_initial_names`, `function-source.tsv` | Original source, callable proxies and native functions |
| `RegExp.escape`, `Math.sumPrecise` | `regexp_escape_preserves_utf16`, `exact_sum_rounds_after_cancellation`, `builtins.tsv` | Lone surrogates, syntax characters, cancellation, signed zero and iterator closure |
| Calls between realms | `realms.tsv`, `realms-intl.tsv`, `cross_realm_globals_callbacks_and_errors_survive_collection` | Prototype selection, symbols, callbacks, error objects and global names |
| `ShadowRealm` | `shadow.tsv`, `shadow_realm_keeps_globals_and_callers_private`, `shadow_realm_cannot_catch_resource_limits` | Function wrappers, object rejection, caller privacy and shared limits |
| `eval` | `eval_realm_strictness_and_bindings`, `eval.tsv`, `eval-code.tsv` | Direct calls, indirect calls, strict mode and declaration conflicts |
| Numeric parsers and URI functions | `numeric_prefix_parsers`, `uri_utf8_and_reserved_characters`, `numeric.tsv`, `uri.tsv` | Prefixes, radix conversion, UTF-8 and reserved characters |
| `Function.prototype.bind` | `bound_calls_and_construction` | Receiver, arguments, name, length, construction and `new.target` |
| Global object | `global_property_descriptors` | Property attributes, accessors, declarations and lexical scope |
| `Function` | `descriptors_prototypes_and_reflection` | Constructor receiver, `new.target`, `call` and `Reflect.apply` |
| `Array` | `descriptors_prototypes_and_reflection` | Length changes, holes and index order |
| `Array` | `array_operations`, `array_species_and_sparse_observation_order`, `array.tsv` | Sparse arrays, callbacks, iterators, cyclic joins and element order |
| `Array` | `array_copy_sort_and_splice` | Overlap, stable order, holes, iterator access and changes to array length |
| Synchronous generators | `generator_resume_and_delegation` | Suspension, `yield*`, reentry, `throw`, `return` and cleanup |
| Keyed collections | `grouping_insertion_and_set_like_operands` | Callback order, duplicate keys, changes to the receiver and iterator close |
| `Symbol`, `Map`, `Set` | `keyed_collections_and_iteration`, `live_set_cursor_survives_clear` | Symbol keys, equality and changes during iteration |
| `WeakMap`, `WeakSet`, `WeakRef`, `FinalizationRegistry` | `weak_keys_and_finalizers_across_jobs` | Key lifetime, cycles, callback timing and cancellation |
| `BigInt` | `bigint_semantics` | Arithmetic, conversions, signed and unsigned truncation, errors |
| `ArrayBuffer`, `DataView`, typed arrays | `typed_arrays_and_data_views`, `data_view_metadata_tracks_bounds`, `buffer_constructor_order_and_allocation_bounds`, `dataview.tsv`, `buffer.tsv` | Byte order, alignment, shared storage, copies, overlap and bounds |
| `Atomics` | `atomic_operations_revalidate_after_callbacks_and_wrap_at_element_width` | Changes to buffers during conversion, integer overflow, offsets, nested updates and immediate wait results |
| Typed array constructors and `fill` | `typed_array_sources_and_object_bindings` | Custom iterators, input types, buffer size changes, object patterns and numeric conversion |
| Typed array indices | `typed_index_descriptors` | Property flags, key order, invalid indices, inherited writes and changes to buffer size |
| Object conversion | `primitive_conversion_order` | Conversion order for operators, keys and template strings |
| Typed array methods | `typed_array_copies_callbacks_and_search` | Overlap, changes to buffer size, callback order, search and copies |
| Immutable buffers and typed arrays | `immutable_storage_and_typed_array_results` | Transfer, indexed writes, species constructors, numeric sort and byte codecs |
| Resizable and shared buffers | `buffer_growth_detachment_and_limits` | Growth, transfer, view lengths and the byte limit |

String indices count UTF-16 code units. The string iterator combines a valid surrogate pair into one code point.
Normalization and case conversion preserve lone surrogates. The `toWellFormed()` method replaces them with U+FFFD.
The locked ICU4X 2.4.0 normalization, case, locale, calendar, segmentation and property data use Unicode 18.0.0 and CLDR 49.0.0.
Case conversion uses the first requested language tag or the root locale (`und`) by default.
Use `Intl.getCanonicalLocales` to validate locale identifiers and remove duplicates in input order.
Use `new Intl.Locale(tag, options)` to apply language, script, region, variant and Unicode keyword options.
The `maximize` and `minimize` methods preserve extensions.
Use `locale.getTextInfo().direction` for the text direction. It returns `ltr`, `rtl` or `undefined` for an unknown direction.
Use `locale.getWeekInfo()` for the first day of the week and the weekend days.
The result uses 1 for Monday through 7 for Sunday. The weekend array uses ascending order.
For example, `new Intl.Locale('en-US', {firstDayOfWeek: 'wed'}).getWeekInfo()` returns `{firstDay: 3, weekend: [6, 7]}`.
Boacam preserves language subtags of five to eight letters without an inference of script or region.
Use `getCalendars()`, `getHourCycles()` and `getNumberingSystems()` for lists in preference order.
The corresponding Unicode extension keys are `ca`, `hc` and `nu`. An explicit value gives a list with one entry.
For example, `new Intl.Locale('fr-CA').getHourCycles()[0]` returns `h23`.
Use `getCollations()` for a sorted list of CLDR collation identifiers.
For example, `new Intl.Locale('de-AT').getCollations()` returns `['emoji', 'eor', 'phonebk']`.
An explicit `co` value gives a list with only that value, even for an unknown identifier.
The default lists exclude Lingala `phonetic` and Korean `searchjl`. ICU4X 2.4.0 has no data for these two choices.
Use `Intl.Collator.supportedLocalesOf(tags)` to filter a locale list.
Both locale matchers use prefix lookup in the local CLDR data. The default locale for comparisons is `en-US`.
Use `new Intl.Collator('en', {numeric: true}).compare('10', '2')` to compare the numbers in two strings.
This example returns a positive value. The same options apply to `'10'.localeCompare('2', 'en', {numeric: true})`.
The `compare` function retains its options when you pass it to `Array.prototype.sort`.
Use `resolvedOptions()` to inspect the locale, usage, sensitivity, punctuation, collation, numeric order and case order.
ICU4X 2.4.0 supplies sort data. For German search, Boacam uses the phonebook rules that CLDR specifies.
Other search requests use the locale sort data. The compiled ICU4X data lacks dedicated search rules.

Use `Intl.supportedValuesOf('numberingSystem')` to list the 78 decimal digit sets.
The other keys are `calendar`, `collation`, `currency`, `timeZone` and `unit`. Each call returns a new sorted array.
The lists use 16 calendar identifiers, ten collations, 306 default locale currency codes and 45 simple units.
The 450 primary time zone names include IANA zones, country links from `zone.tab` and `UTC`.
Temporal and Intl use the same IANA names and transition data. The `temporal_accepts_every_advertised_zone` test checks all 450 identifiers.
`DateTimeFormat.resolvedOptions()` returns the [primary identifier](https://tc39.es/ecma402/#sec-createdatetimeformat).
For example, `Asia/Calcutta` resolves to `Asia/Kolkata`. Temporal preserves the supplied link.
The runner enables link preservation for DateTimeFormat scripts tagged `canonical-tz`.
Rows with `proposal=canonical-tz` check that proposal separately from the default behavior.

Use `new Intl.DateTimeFormat('en-US', {timeZone:'-03:30'}).format(0)` to get `12/31/1969`.
The default time zone is UTC. For a named zone, use an identifier such as `America/New_York`.
Jiff 1.1.1 uses the IANA 2026f data in `jiff-tzdb` 1.0.0. The interpreter does not read the system time zone.
For dates before the Jiff time range, the interpreter uses the earliest offset.
For later dates, it applies the zone rules for an equivalent year in the 400-year Gregorian cycle.
ICU4X 2.4 and CLDR 49 supply calendar patterns and local names.
Use `formatToParts` for individual fields. For a date range, use `formatRange` or `formatRangeToParts`.
The source of a range part is `startRange`, `endRange` or `shared`.
The same formatter supplies `Date.prototype.toLocaleString`, `toLocaleDateString` and `toLocaleTimeString`.
The tests do not cover all combinations of calendar, field width, time zone name and range pattern.
The formatter accepts `Temporal.Instant` and the five plain Temporal types when the calendar and field options agree.
For a `Temporal.ZonedDateTime` value, call its `toLocaleString()` method.
If you pass that value directly to `Intl.DateTimeFormat.prototype.format`, the method throws a `TypeError`.

Use `new Intl.DisplayNames('fr', {type:'region'}).of('DE')` to get `Allemagne`.
The other types are `language`, `script`, `currency`, `calendar` and `dateTimeField`.
For languages, choose `languageDisplay:'standard'` to show the regional name separately.
The default is `dialect`. For example, the English name for `en-US` is `American English`.
Use `fallback:'none'` to get `undefined` for a missing name. The default fallback uses the code.
The default currency list includes codes with English names. CLDR also has a Chuvash name for `XAD`.
Short and narrow styles can use the same localized name when CLDR has no separate form.

Use `new Intl.DurationFormat('en', {style:'digital'}).format('PT1.5H')` to get `1:30:00`.
You can also pass an object such as `{hours:1, minutes:30}`.
Use integral values with the same sign. Each of `years`, `months` and `weeks` must have a magnitude below 2³².
The combined time from days through nanoseconds must have a magnitude below 2⁵³ seconds.
Boacam checks that limit with integer nanoseconds. The `fractionalDigits` option selects zero through nine digits and truncates excess digits.
Use `formatToParts()` to get the unit for each number or unit label. Clock and list separators have no unit.
The default style is `short`. CLDR 49 supplies the unit patterns, list separators and digital clock patterns.

Use `new Intl.Segmenter('en').segment('a😀b').containing(2)` to find the grapheme at UTF-16 index 2.
The result has `segment` equal to `😀` and `index` equal to 1. Both code units belong to the same grapheme.
Set `granularity` to `word` or `sentence` for larger units. Word results also have an `isWordLike` flag.
Each iterator has its own position. A call to `containing()` leaves all iterators at their current positions.
Boacam uses ICU4X 2.4.0 to compute the boundaries when you call `segment()`.
The text budget includes the input length for each set of boundaries.

Use `new Intl.ListFormat('en').format(['a', 'b', 'c'])` to get `a, b, and c`.
Use `formatToParts()` to separate each element from the literal text.
The formatter accepts an iterable of strings and preserves each UTF-16 code unit.
If an element has a different type, the formatter closes the iterator and throws a `TypeError`.
CLDR 49 supplies long, short and narrow patterns for conjunctions, disjunctions and units.
Boacam checks the first characters of the next word for some Spanish and Hebrew separators.
These checks do not cover all pronunciations.

Use `new Intl.RelativeTimeFormat('en', {numeric:'auto'}).format(-1, 'day')` to get `yesterday`.
The default `numeric` option is `always`. It gives `1 day ago` for the same offset.
Use units from seconds through years, including weeks and quarters. You can use singular or plural names.
Negative zero selects the past. Positive zero selects the future.
The formatter uses CLDR 49 date fields. Some patterns have no number.
In `formatToParts()`, only the number parts have a `unit` property.

Use `new Intl.PluralRules('en', {type:'ordinal'}).select(22)` to get `two`.
The default type is `cardinal`. For example, `new Intl.PluralRules('gv').select(20)` returns `few` for Manx.
Use `selectRange(start, end)` to choose a category for an interval.
The two methods share the digit limits, rounding and notation options of the number formatter.
Visible fraction digits can change the category. For example, English distinguishes `1` from `1.0` with one required fraction digit.
Use `resolvedOptions().pluralCategories` to get the list of categories for a locale.
The generator reads 225 cardinal, 109 ordinal and 92 range rule sets from CLDR 49.
The Rust test checks 7,444 examples, including the endpoints of sample intervals.

Use `new Intl.NumberFormat('de').format(1234.5)` to get `1.234,5`.
Use `formatToParts()` to get a list of type and value pairs for the same output.
The bound `format` function retains the options of the formatter.
The locale methods on numbers and BigInts use the same formatter. The default locale is `en-US`.
CLDR 49 supplies the digits, signs, separators and group sizes. The Rust crate `fixed_decimal` 0.7.3 rounds the decimal digits.
Boacam supports standard, scientific and engineering notation for decimal and percent output.
The percent style multiplies the value by 100. The percent unit leaves the value unchanged.
For currency amounts, select a three-letter code and a display option of `symbol`, `narrowSymbol`, `code` or `name`.
For example, `Intl.NumberFormat('en-US', {style:'currency', currency:'USD', currencySign:'accounting'}).format(-1)` returns `($1.00)`.
Set `currencyDisplay` to `name` for a localized currency name.
For example, `Intl.NumberFormat('en', {style:'currency', currency:'USD', currencyDisplay:'name'}).format(2)` returns `2.00 US dollars`.
The formatter uses the plural category of the rounded number. An unknown currency uses the three-letter code.
Use `Intl.NumberFormat('en', {style:'unit', unit:'kilometer-per-hour', unitDisplay:'long'}).format(2)` to get `2 kilometers per hour`.
Boacam supports long, short and narrow forms for 45 simple units and pairs of those units.
CLDR 49 supplies unit patterns for 657 locales. Boacam selects a plural category after it rounds the value.
For a compound unit, Boacam first checks for a dedicated pattern. Otherwise it combines the two unit patterns.
The generic compound form can differ from locale conventions for grammatical case.
Use `Intl.NumberFormat('en', {notation:'compact'}).format(9876)` to get `9.9K`.
The locale sets the scale. For example, Japanese uses `万` for ten thousand.
Boacam checks the scale again when rounding adds a digit. The parts list identifies compact labels with `compact`.
Compact currency output uses decimal abbreviations with the standard currency pattern.

Use `formatRange(start, end)` for a localized interval.
For example, `Intl.NumberFormat('en', {maximumFractionDigits:0}).formatRange(2.9, 3.1)` returns `~3`.
The approximation sign indicates that both endpoints have the same display value.
Use `formatRangeToParts()` to inspect each part. Its `source` is `startRange`, `endRange` or `shared`.
CLDR supplies separators and approximation patterns. The choice of shared signs and labels can differ between engines.
An undefined endpoint causes a `TypeError`. A value that converts to `NaN` causes a `RangeError`.

When you call `Intl.NumberFormat` on an object that inherits from its prototype, the legacy constructor can return that object.
The `format` getter and `resolvedOptions()` can use the formatter that the constructor stores under a private symbol.
Use a direct formatter instance for the parts and range methods.

Use `getTimeZones()` to list the time zones for an explicit region in alphabetical order.
For example, `new Intl.Locale('en-GB').getTimeZones()` returns `['Europe/London']`.
The method returns `undefined` without a region and an empty array for a region with no entries.
The list uses 418 entries for 247 regions from the IANA 2026f `zone.tab` file.
This list does not change the UTC clock behavior of `Date`.
The locale tests do not establish full `Intl` conformance.

Boacam uses local CLDR 49.0.0 and IANA 2026f tables for these lists.
To reproduce the tables, run these commands from the repository root with Python 3, npm, curl and rustfmt.
The npm and curl commands download the data archives. The generator checks all eight SHA-256 hashes.
It verifies prefix lookup for all 657 number data files before it writes the Rust source.

```sh
archive_dir=$(mktemp -d)
npm pack --ignore-scripts --pack-destination "$archive_dir" cldr-core@49.0.0 cldr-numbers-full@49.0.0 cldr-units-full@49.0.0 cldr-misc-full@49.0.0 cldr-dates-full@49.0.0 cldr-localenames-full@49.0.0
curl -fSL https://unicode.org/Public/cldr/49/core.zip -o "$archive_dir/core.zip"
curl -fSL https://data.iana.org/time-zones/releases/tzdata2026f.tar.gz -o "$archive_dir/tzdata2026f.tar.gz"
python3 tools/locale_tables.py "$archive_dir"
git diff --exit-code -- crates/echeeweb-js/src/boacam/runtime/intl/data.rs
```

Boacam rejects a buffer length or maximum of 2⁴⁷ bytes or more with a `RangeError`.
This implementation limit applies to each buffer. The host also limits the total number of bytes that the interpreter can allocate.
A typed array constructor converts each array-like element before it reads the next element.

Boacam supports `Atomics` operations on integer typed arrays.
These operations exclude `Uint8ClampedArray`. The interpreter checks the buffer again after argument conversion before it reads or writes an element.
Each agent has a separate heap. Test workers can share the bytes of a `SharedArrayBuffer`.
The main agent rejects `Atomics.wait` with a `TypeError`.
The `Atomics.waitAsync` method returns an immediate result for a value mismatch or an expired timeout.
Otherwise, the result contains a promise.
The interpreter checks for notifications and timeouts at job checkpoints.
The `Atomics.notify` method selects waiters by byte offset and returns the number of notifications.
For a wait in the same agent, Boacam queues the reaction during `notify`.
The [reference shells differ on this order](https://github.com/OpenHATOS/ECHeeweb/issues/96#issuecomment-7787771914).
When the test host stops, it cancels the workers and waits for each thread to stop.
A worker error or panic fails the test even if the script did not read the error report.

Use `ArrayBuffer.prototype.sliceToImmutable()` to copy a range without a call to a custom constructor.
Use `transferToImmutable()` to detach the source and create a fixed buffer.
The `immutable` getter identifies these buffers. Their typed array indices are read-only and nonconfigurable.
By default, a typed array subarray shares the source buffer and a slice has a separate copy.
A custom `Symbol.species` constructor can change the result of `subarray`, `slice`, `map` and `filter`.

Use `Uint8Array.fromHex()` or `Uint8Array.fromBase64()` to decode text.
The methods `setFromHex()` and `setFromBase64()` write into an existing view and return the counts `read` and `written`.
A syntax error can leave complete chunks in the destination.
Use `toHex()` and `toBase64()` to encode the bytes of the view.

For `ArrayBuffer` and `SharedArrayBuffer`, `slice()` uses the constructor from `Symbol.species`.
A subclass can override this constructor. The interpreter checks the source and destination again before it copies bytes.
The collector keeps the buffer alive while a live view refers to it.
The byte limit counts new allocations and growth. A shrink does not restore this budget.
The monitor includes the fixed built-in objects in its live cell count.
A limit error can occur after a script changes state. Use a new runtime before a retry.

### Check a local d8 build

Use the V8 and depot_tools revisions in `xtask/compat/pins.toml` on x86-64 Linux.
Set `DEPOT_TOOLS_UPDATE=0` before you sync the V8 dependencies.
Use the build tools and Clang from the V8 dependency list.
Put each GN argument from `d8_build.gn_args` on a separate line in `out/boacam/args.gn`.
Build the `d8` target in this directory.

From the ECHeeweb root, run the six probes without a Test262 checkout.

```sh
ECHEEWEB_D8=/path/to/v8/out/boacam/d8 cargo test -p xtask pinned_d8_classic_scripts -- --ignored --nocapture
```

The test checks the V8 revision, version header, build arguments and shell version.
It prints the stage for each probe.
The two global variable probes and the prelude probe must print `Done`.
The other three probes must report `SyntaxError` at `parse-or-evaluate`.

Record the host, build image, dependency revisions, compiler and GN versions, commands and executable SHA-256 for each build.
The hash identifies one build. It does not prove that all builds give the same result.
If you use a local cache, compare the executable hash with the record for that build.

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

A `run` uses schema `echeeweb.compat.run/2`, a unique ID, runner ID, exact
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

Readers reject unknown record kinds, fields and enum values. Keep each version stable. Any
incompatible field, encoding, canonicalization or digest change needs a new
major schema ID and migration guidance. Readers reject unknown major versions.

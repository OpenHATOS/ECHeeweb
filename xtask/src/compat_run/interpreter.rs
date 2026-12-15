//! A fixed suite of classic scripts with synchronous Test262 assertions.
//! Any unsupported operation, failed harness load or exception fails the gate.
use super::{compat, git, metadata, test_source, variants};
use echeeweb_js::boacam::runtime::{Limits, Runtime};
use std::{env, fs, io::Write, path::PathBuf};

const CASES: &[&str] = &[
    "expressions/arrow-function/empty-function-body-returns-undefined.js",
    "expressions/function/S10.1.1_A1_T2.js",
    "expressions/logical-and/S11.11.1_A2.1_T4.js",
    "expressions/strict-equals/S11.9.4_A2.4_T1.js",
    "statements/block/scope-lex-close.js",
    "statements/block/scope-var-none.js",
    "statements/break/12.8-1.js",
    "statements/break/S12.8_A3.js",
    "statements/continue/12.7-1.js",
    "statements/continue/S12.7_A9_T1.js",
    "statements/continue/S12.7_A9_T2.js",
    "statements/for/12.6.3_2-3-a-ii-1.js",
    "statements/for/12.6.3_2-3-a-ii-11.js",
    "statements/for/12.6.3_2-3-a-ii-12.js",
    "statements/return/12.9-1.js",
    "statements/return/S12.9_A3.js",
    "statements/throw/S12.13_A1.js",
    "statements/throw/S12.13_A2_T1.js",
    "statements/throw/S12.13_A2_T2.js",
    "statements/try/12.14-10.js",
    "statements/try/12.14-11.js",
    "statements/try/12.14-12.js",
    "statements/while/S12.6.2_A1.js",
    "statements/while/S12.6.2_A10.js",
    "statements/while/S12.6.2_A11.js",
];

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_interpreter() -> Result<(), String> {
    run_suite("language", CASES, "BOACAM_RUNTIME_REPORT", 100)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_builtins() -> Result<(), String> {
    let cases = &[
        "AggregateError/errors-iterabletolist-failures.js",
        "AggregateError/errors-iterabletolist.js",
        "Array/from/elements-added-after.js",
        "Array/from/elements-deleted-after.js",
        "Array/prototype/flat/empty-array-elements.js",
        "Array/prototype/flat/null-undefined-elements.js",
        "Array/prototype/includes/fromIndex-infinity.js",
        "Array/prototype/includes/no-arg.js",
        "Array/prototype/join/number-elements.js",
        "Array/prototype/reverse/get_if_present_with_delete.js",
        "Array/prototype/toSorted/comparefn-controls-sort.js",
        "Array/prototype/toSorted/comparefn-default.js",
        "Array/prototype/toSorted/holes-not-preserved.js",
        "Array/prototype/toSpliced/discarded-element-not-read.js",
        "Array/prototype/toSpliced/holes-not-preserved.js",
        "Array/prototype/with/holes-not-preserved.js",
        "ArrayBuffer/negative-length-throws.js",
        "ArrayBuffer/prototype/byteLength/invoked-as-accessor.js",
        "ArrayBuffer/prototype/byteLength/invoked-as-func.js",
        "ArrayBuffer/prototype/byteLength/return-bytelength.js",
        "BigInt/asIntN/arithmetic.js",
        "DataView/prototype/byteLength/invoked-as-accessor.js",
        "DataView/prototype/byteLength/invoked-as-func.js",
        "DataView/prototype/byteLength/return-bytelength.js",
        "DataView/prototype/getUint8/return-abrupt-from-tonumber-byteoffset.js",
        "DataView/prototype/getUint8/return-value-clean-arraybuffer.js",
        "Error/cause_abrupt.js",
        "Error/error-message-tostring-symbol.js",
        "Error/error-message-tostring-toprimitive.js",
        "Error/isError/errors.js",
        "Error/isError/fake-errors.js",
        "Error/prototype/toString/invalid-receiver.js",
        "Error/prototype/toString/tostring-get-throws.js",
        "Error/prototype/toString/tostring-message-throws-symbol.js",
        "Map/prototype/get/returns-value-different-key-types.js",
        "Map/prototype/set/append-new-values.js",
        "Object/keys/return-order.js",
        "Proxy/apply/call-result.js",
        "Proxy/construct/call-parameters-new-target.js",
        "Proxy/construct/call-result.js",
        "Proxy/defineProperty/call-parameters.js",
        "Proxy/deleteProperty/boolean-trap-result-boolean-true.js",
        "Proxy/get/accessor-get-is-undefined-throws.js",
        "Proxy/get/not-same-value-configurable-false-writable-false-throws.js",
        "Proxy/get/return-trap-result.js",
        "Proxy/getOwnPropertyDescriptor/resultdesc-return-configurable.js",
        "Proxy/getPrototypeOf/extensible-target-return-handlerproto.js",
        "Proxy/has/call-in-prototype-index.js",
        "Proxy/isExtensible/return-same-result-from-target.js",
        "Proxy/ownKeys/extensible-return-trap-result.js",
        "Proxy/ownKeys/not-extensible-missing-keys-throws.js",
        "Proxy/ownKeys/return-duplicate-entries-throws.js",
        "Proxy/ownKeys/return-duplicate-symbol-entries-throws.js",
        "Proxy/preventExtensions/return-false.js",
        "Proxy/revocable/proxy.js",
        "Proxy/set/boolean-trap-result-is-false-boolean-return-false.js",
        "Proxy/setPrototypeOf/toboolean-trap-result-true-target-is-extensible.js",
        "Reflect/get/return-abrupt-from-property-key.js",
        "Reflect/get/return-value-from-receiver.js",
        "Reflect/get/return-value-from-symbol-key.js",
        "Reflect/set/different-property-descriptors.js",
        "Reflect/set/receiver-is-not-object.js",
        "Reflect/set/return-abrupt-from-property-key.js",
        "Reflect/set/return-false-if-receiver-is-not-writable.js",
        "RegExp/duplicate-flags.js",
        "RegExp/from-regexp-like-get-flags-err.js",
        "RegExp/prototype/Symbol.match/builtin-coerce-lastindex.js",
        "RegExp/prototype/Symbol.match/builtin-failure-g-set-lastindex-err.js",
        "RegExp/prototype/Symbol.match/builtin-failure-g-set-lastindex.js",
        "RegExp/prototype/Symbol.match/builtin-failure-return-val.js",
        "RegExp/prototype/Symbol.match/builtin-failure-y-return-val.js",
        "RegExp/prototype/Symbol.match/builtin-failure-y-set-lastindex-err.js",
        "RegExp/prototype/Symbol.match/builtin-failure-y-set-lastindex.js",
        "RegExp/prototype/Symbol.match/builtin-infer-unicode.js",
        "RegExp/prototype/Symbol.match/builtin-success-g-set-lastindex-err.js",
        "RegExp/prototype/Symbol.match/builtin-success-g-set-lastindex.js",
        "RegExp/prototype/Symbol.match/builtin-success-return-val-groups.js",
        "RegExp/prototype/Symbol.match/builtin-success-return-val.js",
        "RegExp/prototype/Symbol.match/builtin-success-u-return-val-groups.js",
        "RegExp/prototype/Symbol.match/builtin-success-y-set-lastindex-err.js",
        "RegExp/prototype/Symbol.match/builtin-success-y-set-lastindex.js",
        "RegExp/prototype/Symbol.match/builtin-y-coerce-lastindex-err.js",
        "RegExp/prototype/Symbol.match/coerce-arg-err.js",
        "RegExp/prototype/Symbol.match/coerce-arg.js",
        "RegExp/prototype/Symbol.match/coerce-global.js",
        "RegExp/prototype/Symbol.match/exec-err.js",
        "RegExp/prototype/Symbol.match/exec-invocation.js",
        "RegExp/prototype/Symbol.match/exec-return-type-invalid.js",
        "RegExp/prototype/Symbol.match/exec-return-type-valid.js",
        "RegExp/prototype/Symbol.match/flags-tostring-error.js",
        "RegExp/prototype/Symbol.match/g-coerce-result-err.js",
        "RegExp/prototype/Symbol.match/g-get-exec-err.js",
        "RegExp/prototype/Symbol.match/g-get-result-err.js",
        "RegExp/prototype/Symbol.match/g-init-lastindex-err.js",
        "RegExp/prototype/Symbol.match/g-init-lastindex.js",
        "RegExp/prototype/Symbol.match/g-match-empty-advance-lastindex.js",
        "RegExp/prototype/Symbol.match/g-match-empty-coerce-lastindex-err.js",
        "RegExp/prototype/Symbol.match/g-match-empty-set-lastindex-err.js",
        "RegExp/prototype/Symbol.match/g-match-no-coerce-lastindex.js",
        "RegExp/prototype/Symbol.match/g-match-no-set-lastindex.js",
        "RegExp/prototype/Symbol.match/g-success-return-val.js",
        "RegExp/prototype/Symbol.match/g-zero-matches.js",
        "RegExp/prototype/Symbol.match/get-exec-err.js",
        "RegExp/prototype/Symbol.match/get-flags-err.js",
        "RegExp/prototype/Symbol.match/get-global-err.js",
        "RegExp/prototype/Symbol.match/get-unicode-error.js",
        "RegExp/prototype/Symbol.match/this-val-non-obj.js",
        "RegExp/prototype/Symbol.match/this-val-non-regexp.js",
        "RegExp/prototype/Symbol.match/u-advance-after-empty.js",
        "RegExp/prototype/Symbol.match/y-fail-global-return.js",
        "RegExp/prototype/Symbol.match/y-fail-lastindex-no-write.js",
        "RegExp/prototype/Symbol.match/y-fail-lastindex.js",
        "RegExp/prototype/Symbol.match/y-fail-return.js",
        "RegExp/prototype/Symbol.match/y-init-lastindex.js",
        "RegExp/prototype/Symbol.match/y-set-lastindex.js",
        "RegExp/prototype/Symbol.search/coerce-string-err.js",
        "RegExp/prototype/Symbol.search/coerce-string.js",
        "RegExp/prototype/Symbol.search/cstm-exec-return-index.js",
        "RegExp/prototype/Symbol.search/cstm-exec-return-invalid.js",
        "RegExp/prototype/Symbol.search/failure-return-val.js",
        "RegExp/prototype/Symbol.search/get-lastindex-err.js",
        "RegExp/prototype/Symbol.search/lastindex-no-restore.js",
        "RegExp/prototype/Symbol.search/match-err.js",
        "RegExp/prototype/Symbol.search/set-lastindex-init-err.js",
        "RegExp/prototype/Symbol.search/set-lastindex-init-samevalue.js",
        "RegExp/prototype/Symbol.search/set-lastindex-init.js",
        "RegExp/prototype/Symbol.search/set-lastindex-restore-err.js",
        "RegExp/prototype/Symbol.search/set-lastindex-restore-samevalue.js",
        "RegExp/prototype/Symbol.search/set-lastindex-restore.js",
        "RegExp/prototype/Symbol.search/success-get-index-err.js",
        "RegExp/prototype/Symbol.search/success-return-val.js",
        "RegExp/prototype/Symbol.search/this-val-non-obj.js",
        "RegExp/prototype/Symbol.search/u-lastindex-advance.js",
        "RegExp/prototype/Symbol.search/y-fail-return.js",
        "RegExp/prototype/exec/failure-g-lastindex-reset.js",
        "RegExp/prototype/exec/failure-lastindex-access.js",
        "RegExp/prototype/exec/failure-lastindex-set.js",
        "RegExp/prototype/exec/success-g-lastindex-no-access.js",
        "RegExp/prototype/exec/success-lastindex-access.js",
        "RegExp/prototype/exec/u-captured-value.js",
        "RegExp/prototype/exec/u-lastindex-adv.js",
        "RegExp/prototype/exec/u-lastindex-value.js",
        "RegExp/prototype/exec/y-fail-lastindex-no-write.js",
        "RegExp/prototype/exec/y-fail-lastindex.js",
        "RegExp/prototype/exec/y-fail-return.js",
        "RegExp/prototype/exec/y-init-lastindex.js",
        "RegExp/prototype/exec/y-set-lastindex.js",
        "RegExp/prototype/flags/get-order.js",
        "RegExp/prototype/flags/return-order.js",
        "RegExp/prototype/flags/this-val-regexp.js",
        "RegExp/prototype/test/y-fail-lastindex-no-write.js",
        "RegExp/prototype/test/y-fail-lastindex.js",
        "RegExp/prototype/test/y-fail-return.js",
        "RegExp/prototype/test/y-init-lastindex.js",
        "RegExp/prototype/test/y-set-lastindex.js",
        "Set/prototype/forEach/iterates-values-deleted-then-readded.js",
        "Set/prototype/values/values-iteration-mutable.js",
        "String/fromCodePoint/argument-is-not-integer.js",
        "String/fromCodePoint/number-is-out-of-range.js",
        "String/fromCodePoint/return-string-value.js",
        "String/prototype/at/returns-code-unit.js",
        "String/prototype/at/returns-item-relative-index.js",
        "String/prototype/codePointAt/return-utf16-decode.js",
        "String/prototype/isWellFormed/returns-boolean.js",
        "String/prototype/normalize/form-is-not-valid-throws.js",
        "String/prototype/normalize/return-normalized-string-from-coerced-form.js",
        "String/prototype/normalize/return-normalized-string-using-default-parameter.js",
        "String/prototype/normalize/return-normalized-string.js",
        "String/prototype/padStart/fill-string-non-strings.js",
        "String/prototype/repeat/count-is-infinity-throws.js",
        "String/prototype/repeat/repeat-string-n-times.js",
        "String/prototype/replaceAll/cstm-replaceall-on-string-primitive.js",
        "String/prototype/replaceAll/getSubstitution-0x0024-0x0024.js",
        "String/prototype/replaceAll/getSubstitution-0x0024-0x0026.js",
        "String/prototype/replaceAll/getSubstitution-0x0024-0x0027.js",
        "String/prototype/replaceAll/replaceValue-call-matching-empty.js",
        "String/prototype/replaceAll/searchValue-flags-no-g-throws.js",
        "String/prototype/replaceAll/searchValue-flags-null-undefined-throws.js",
        "String/prototype/split/cstm-split-is-null.js",
        "String/prototype/toLowerCase/special_casing_conditional.js",
        "String/prototype/toUpperCase/special_casing.js",
        "String/prototype/toWellFormed/returns-well-formed-string.js",
        "SuppressedError/newtarget-proto-custom.js",
        "Symbol/for/retrieve-value.js",
        "TypedArrayConstructors/internals/Set/key-is-in-bounds-receiver-is-not-typed-array.js",
        "TypedArrayConstructors/internals/Set/key-is-out-of-bounds-receiver-is-not-object.js",
        "TypedArrayConstructors/internals/Set/key-is-out-of-bounds-receiver-is-not-typed-array.js",
        "TypedArrayConstructors/internals/Set/key-is-out-of-bounds-receiver-is-proto.js",
        "TypedArrayConstructors/internals/Set/resized-out-of-bounds-to-in-bounds-index.js",
        "WeakMap/prototype/get/returns-value-with-symbol-key.js",
        "WeakMap/prototype/set/throw-if-key-cannot-be-held-weakly.js",
    ];
    run_suite("built-ins", cases, "BOACAM_BUILTINS_REPORT", 764)
}

fn run_suite(
    directory: &str,
    cases: &[&str],
    report_var: &str,
    expected: usize,
) -> Result<(), String> {
    let pins = compat::pins()?;
    let revision = &pins
        .corpus
        .iter()
        .find(|c| c.id == "test262")
        .unwrap()
        .revision;
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    assert_eq!(git(&repo, &["rev-parse", "HEAD"])?, *revision);
    let mut report =
        fs::File::create_new(env::var_os(report_var).ok_or_else(|| format!("set {report_var}"))?)
            .map_err(super::err)?;
    writeln!(report, "revision\t{revision}").map_err(super::err)?;
    let read = |path: &str| {
        String::from_utf8(super::tracked_input(&repo, path.as_ref())?).map_err(super::err)
    };
    let sta = read("harness/sta.js")?;
    let assert_js = read("harness/assert.js")?;
    let mut count = 0;
    let mut failures = 0;
    for path in cases {
        let source = read(&format!("test/{directory}/{path}"))?;
        let meta = metadata(&source)?;
        assert!(
            meta.negative.is_none()
                && meta
                    .includes
                    .iter()
                    .all(|f| matches!(f.as_str(), "compareArray.js" | "proxyTrapsHelper.js"))
                && meta
                    .flags
                    .iter()
                    .all(|f| matches!(f.as_str(), "onlyStrict" | "noStrict")),
            "unsupported metadata for {path}"
        );
        let mut scripts = vec![("sta", sta.as_str()), ("assert", assert_js.as_str())];
        let includes = meta
            .includes
            .iter()
            .map(|name| read(&format!("harness/{name}")))
            .collect::<Result<Vec<_>, _>>()?;
        for (name, source) in meta.includes.iter().zip(&includes) {
            scripts.push((name.as_str(), source.as_str()));
        }
        for strict in variants(&meta.flags) {
            let input = test_source(&source, strict, false);
            for stress_gc in [false, true] {
                let mut limits = Limits {
                    stress_gc,
                    ..Limits::default()
                };
                // The reference loop appends one unit 10,000 times. It
                // allocates 50,005,000 units before calling repeat.
                if *path == "String/prototype/repeat/repeat-string-n-times.js" {
                    limits.text_units = 64 * 1024 * 1024;
                }
                let runtime = Runtime::new(limits).unwrap();
                let monitor = runtime.monitor();
                let mut realm = runtime.into_realm();
                let mut status = "pass";
                for (phase, script) in scripts.iter().copied().chain([("runtime", input.as_str())])
                {
                    if let Err(e) = realm.evaluate_script(script) {
                        eprintln!("{path} {phase} strict={strict} stress={stress_gc}: {e:?}");
                        failures += 1;
                        status = phase;
                        break;
                    }
                }
                let stats = monitor.stats();
                writeln!(report,"{status}\t{path}\tstrict={strict}\tstress={stress_gc}\tsteps={}\tcollections={}\ttext_limit={}\ttext_units={}",stats.steps,stats.collections,limits.text_units,stats.text_units).map_err(super::err)?;
                count += 1;
            }
        }
    }
    println!(
        "Test262 {directory}: {} scripts, {count} runs, {failures} failures",
        cases.len()
    );
    assert_eq!(count, expected);
    assert_eq!(failures, 0);
    Ok(())
}

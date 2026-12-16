//! A fixed suite of classic scripts with Test262 assertions and async completion checks.
//! Any unsupported operation, failed harness load or exception fails the gate.
use super::{compat, git, metadata, test_source, variants};
use echeeweb_js::{
    ScriptValue,
    boacam::{
        Error, Goal, Source, compile,
        runtime::{Limits, Response, Runtime},
    },
};
use std::{env, fs, io::Write, path::PathBuf};

const CASES: &[&str] = &[
    "arguments-object/10.5-7-b-2-s.js",
    "arguments-object/10.5-7-b-3-s.js",
    "arguments-object/10.5-7-b-4-s.js",
    "arguments-object/10.6-10-c-ii-1-s.js",
    "arguments-object/10.6-10-c-ii-1.js",
    "arguments-object/10.6-10-c-ii-2.js",
    "arguments-object/10.6-11-b-1.js",
    "arguments-object/10.6-12-1.js",
    "arguments-object/10.6-12-2.js",
    "arguments-object/10.6-13-a-1.js",
    "arguments-object/10.6-13-a-2.js",
    "arguments-object/10.6-13-a-3.js",
    "arguments-object/10.6-13-c-1-s.js",
    "arguments-object/10.6-13-c-2-s.js",
    "arguments-object/10.6-13-c-3-s.js",
    "arguments-object/10.6-14-c-1-s.js",
    "arguments-object/10.6-14-c-4-s.js",
    "arguments-object/10.6-2gs.js",
    "arguments-object/10.6-5-1.js",
    "arguments-object/10.6-6-1.js",
    "arguments-object/10.6-6-2.js",
    "arguments-object/10.6-6-3-s.js",
    "arguments-object/10.6-6-3.js",
    "arguments-object/10.6-6-4-s.js",
    "arguments-object/10.6-6-4.js",
    "arguments-object/10.6-7-1.js",
    "arguments-object/S10.1.6_A1_T2.js",
    "arguments-object/S10.6_A1.js",
    "arguments-object/S10.6_A2.js",
    "arguments-object/S10.6_A3_T1.js",
    "arguments-object/S10.6_A3_T2.js",
    "arguments-object/S10.6_A3_T3.js",
    "arguments-object/S10.6_A3_T4.js",
    "arguments-object/S10.6_A4.js",
    "arguments-object/S10.6_A5_T1.js",
    "arguments-object/S10.6_A5_T2.js",
    "arguments-object/S10.6_A5_T3.js",
    "arguments-object/S10.6_A5_T4.js",
    "arguments-object/S10.6_A6.js",
    "arguments-object/S10.6_A7.js",
    "arguments-object/arguments-caller.js",
    "arguments-object/func-decl-args-trailing-comma-multiple.js",
    "arguments-object/func-decl-args-trailing-comma-null.js",
    "arguments-object/func-decl-args-trailing-comma-single-args.js",
    "arguments-object/func-decl-args-trailing-comma-spread-operator.js",
    "arguments-object/func-decl-args-trailing-comma-undefined.js",
    "arguments-object/func-expr-args-trailing-comma-multiple.js",
    "arguments-object/func-expr-args-trailing-comma-null.js",
    "arguments-object/func-expr-args-trailing-comma-single-args.js",
    "arguments-object/func-expr-args-trailing-comma-spread-operator.js",
    "arguments-object/func-expr-args-trailing-comma-undefined.js",
    "arguments-object/mapped/Symbol.iterator.js",
    "arguments-object/mapped/enumerable-configurable-accessor-descriptor.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-1.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-2.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-3.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-4.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-delete-1.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-delete-2.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-delete-3.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-delete-4.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-nonwritable-1.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-nonwritable-2.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-nonwritable-3.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-nonwritable-4.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-nonwritable-5.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-strict-delete-1.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-strict-delete-2.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-strict-delete-3.js",
    "arguments-object/mapped/mapped-arguments-nonconfigurable-strict-delete-4.js",
    "arguments-object/mapped/mapped-arguments-nonwritable-nonconfigurable-1.js",
    "arguments-object/mapped/mapped-arguments-nonwritable-nonconfigurable-2.js",
    "arguments-object/mapped/mapped-arguments-nonwritable-nonconfigurable-3.js",
    "arguments-object/mapped/mapped-arguments-nonwritable-nonconfigurable-4.js",
    "arguments-object/mapped/nonconfigurable-descriptors-basic.js",
    "arguments-object/mapped/nonconfigurable-descriptors-define-failure.js",
    "arguments-object/mapped/nonconfigurable-descriptors-set-value-by-arguments.js",
    "arguments-object/mapped/nonconfigurable-descriptors-set-value-with-define-property.js",
    "arguments-object/mapped/nonconfigurable-descriptors-with-param-assign.js",
    "arguments-object/mapped/nonconfigurable-nonenumerable-nonwritable-descriptors-basic.js",
    "arguments-object/mapped/nonconfigurable-nonenumerable-nonwritable-descriptors-set-by-arguments.js",
    "arguments-object/mapped/nonconfigurable-nonenumerable-nonwritable-descriptors-set-by-param.js",
    "arguments-object/mapped/nonconfigurable-nonwritable-descriptors-basic.js",
    "arguments-object/mapped/nonconfigurable-nonwritable-descriptors-define-property-consecutive.js",
    "arguments-object/mapped/nonconfigurable-nonwritable-descriptors-set-by-arguments.js",
    "arguments-object/mapped/nonconfigurable-nonwritable-descriptors-set-by-param.js",
    "arguments-object/mapped/nonwritable-nonconfigurable-descriptors-basic.js",
    "arguments-object/mapped/nonwritable-nonconfigurable-descriptors-set-by-arguments.js",
    "arguments-object/mapped/nonwritable-nonconfigurable-descriptors-set-by-param.js",
    "arguments-object/mapped/nonwritable-nonenumerable-nonconfigurable-descriptors-basic.js",
    "arguments-object/mapped/nonwritable-nonenumerable-nonconfigurable-descriptors-set-by-arguments.js",
    "arguments-object/mapped/nonwritable-nonenumerable-nonconfigurable-descriptors-set-by-define-property.js",
    "arguments-object/mapped/nonwritable-nonenumerable-nonconfigurable-descriptors-set-by-param.js",
    "arguments-object/mapped/writable-enumerable-configurable-descriptor.js",
    "arguments-object/meth-args-trailing-comma-multiple.js",
    "arguments-object/meth-args-trailing-comma-null.js",
    "arguments-object/meth-args-trailing-comma-single-args.js",
    "arguments-object/meth-args-trailing-comma-spread-operator.js",
    "arguments-object/meth-args-trailing-comma-undefined.js",
    "arguments-object/non-strict-arguments-object-is-immutable.js",
    "arguments-object/unmapped/Symbol.iterator.js",
    "arguments-object/unmapped/via-params-dflt.js",
    "arguments-object/unmapped/via-params-dstr.js",
    "arguments-object/unmapped/via-params-rest.js",
    "arguments-object/unmapped/via-strict.js",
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
    "statements/function/scope-paramsbody-var-close.js",
    "statements/function/scope-paramsbody-var-open.js",
    "statements/return/12.9-1.js",
    "statements/return/S12.9_A3.js",
    "statements/throw/S12.13_A1.js",
    "statements/throw/S12.13_A2_T1.js",
    "statements/throw/S12.13_A2_T2.js",
    "statements/try/12.14-10.js",
    "statements/try/12.14-11.js",
    "statements/try/12.14-12.js",
    "statements/for-of/head-using-bound-names-fordecl-tdz.js",
    "statements/for-of/head-using-bound-names-in-stmt.js",
    "statements/for-of/head-using-bound-names-let.js",
    "statements/for-of/head-using-fresh-binding-per-iteration.js",
    "statements/for-of/head-using-init.js",
    "statements/using/Symbol.dispose-getter.js",
    "statements/using/Symbol.dispose-method-called-with-correct-this.js",
    "statements/using/block-local-closure-get-before-initialization.js",
    "statements/using/block-local-use-before-initialization-in-declaration-statement.js",
    "statements/using/block-local-use-before-initialization-in-prior-statement.js",
    "statements/using/fn-name-arrow.js",
    "statements/using/fn-name-class.js",
    "statements/using/fn-name-cover.js",
    "statements/using/fn-name-fn.js",
    "statements/using/function-local-closure-get-before-initialization.js",
    "statements/using/function-local-use-before-initialization-in-declaration-statement.js",
    "statements/using/function-local-use-before-initialization-in-prior-statement.js",
    "statements/using/gets-initializer-Symbol.dispose-property-once.js",
    "statements/using/global-closure-get-before-initialization.js",
    "statements/using/initializer-disposed-at-end-of-block.js",
    "statements/using/initializer-disposed-at-end-of-forstatement.js",
    "statements/using/initializer-disposed-at-end-of-functionbody.js",
    "statements/using/initializer-disposed-if-subsequent-initializer-throws-in-forstatement-head.js",
    "statements/using/initializer-disposed-if-subsequent-initializer-throws.js",
    "statements/using/multiple-resources-disposed-in-reverse-order.js",
    "statements/using/puts-initializer-on-top-of-disposableresourcestack-multiple-bindings.js",
    "statements/using/puts-initializer-on-top-of-disposableresourcestack-subsequent-usings.js",
    "statements/using/redeclaration-error-from-within-strict-mode-function-using.js",
    "statements/using/static-init-await-binding-invalid.js",
    "statements/using/syntax/block-scope-syntax-using-declarations-mixed-with-without-initializer.js",
    "statements/using/syntax/block-scope-syntax-using-declarations-mixed-without-with-initializer.js",
    "statements/using/syntax/block-scope-syntax-using-declarations-without-initializer.js",
    "statements/using/syntax/using-allows-bindingidentifier.js",
    "statements/using/syntax/using-allows-multiple-bindings.js",
    "statements/using/syntax/using-declaring-let-split-across-two-lines.js",
    "statements/using/syntax/using-for-statement.js",
    "statements/using/syntax/using-for-using-of-of.js",
    "statements/using/syntax/using-invalid-arraybindingpattern-after-bindingidentifier.js",
    "statements/using/syntax/using-invalid-arraybindingpattern-does-not-break-element-access.js",
    "statements/using/syntax/using-invalid-arraybindingpattern.js",
    "statements/using/syntax/using-invalid-assignment-next-expression-for.js",
    "statements/using/syntax/using-invalid-assignment-statement-body-for-of.js",
    "statements/using/syntax/using-invalid-for-in.js",
    "statements/using/syntax/using-invalid-objectbindingpattern-after-bindingidentifier.js",
    "statements/using/syntax/using-invalid-objectbindingpattern.js",
    "statements/using/syntax/using-invalid-switchstatement-caseclause.js",
    "statements/using/syntax/using-invalid-switchstatement-defaultclause.js",
    "statements/using/syntax/using-not-allowed-at-top-level-of-script.js",
    "statements/using/syntax/using-outer-inner-using-bindings.js",
    "statements/using/syntax/with-initializer-case-expression-statement-list.js",
    "statements/using/syntax/with-initializer-default-statement-list.js",
    "statements/using/syntax/with-initializer-do-statement-while-expression.js",
    "statements/using/syntax/with-initializer-for-statement.js",
    "statements/using/syntax/with-initializer-if-expression-statement-else-statement.js",
    "statements/using/syntax/with-initializer-if-expression-statement.js",
    "statements/using/syntax/with-initializer-label-statement.js",
    "statements/using/syntax/with-initializer-while-expression-statement.js",
    "statements/using/syntax/without-initializer-do-statement-while-expression.js",
    "statements/using/syntax/without-initializer-for-statement.js",
    "statements/using/syntax/without-initializer-if-expression-statement-else-statement.js",
    "statements/using/syntax/without-initializer-if-expression-statement.js",
    "statements/using/syntax/without-initializer-label-statement.js",
    "statements/using/syntax/without-initializer-while-expression-statement.js",
    "statements/using/throws-if-initializer-Symbol.dispose-property-is-null.js",
    "statements/using/throws-if-initializer-Symbol.dispose-property-is-undefined.js",
    "statements/using/throws-if-initializer-Symbol.dispose-property-not-callable.js",
    "statements/using/throws-if-initializer-missing-Symbol.dispose.js",
    "statements/using/throws-if-initializer-not-object.js",
    "statements/using/using-allows-null-initializer.js",
    "statements/using/using-allows-undefined-initializer.js",
    "statements/while/S12.6.2_A1.js",
    "statements/while/S12.6.2_A10.js",
    "statements/while/S12.6.2_A11.js",
];

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_interpreter() -> Result<(), String> {
    run_suite("language", CASES, "BOACAM_RUNTIME_REPORT", 618)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_builtins() -> Result<(), String> {
    let cases = &[
        "Object/prototype/__defineGetter__/define-abrupt.js",
        "Object/prototype/__defineGetter__/define-existing.js",
        "Object/prototype/__defineGetter__/define-new.js",
        "Object/prototype/__defineGetter__/define-non-configurable.js",
        "Object/prototype/__defineGetter__/define-non-extensible.js",
        "Object/prototype/__defineGetter__/getter-non-callable.js",
        "Object/prototype/__defineGetter__/key-invalid.js",
        "Object/prototype/__defineGetter__/length.js",
        "Object/prototype/__defineGetter__/name.js",
        "Object/prototype/__defineGetter__/prop-desc.js",
        "Object/prototype/__defineGetter__/this-non-obj.js",
        "Object/prototype/__defineSetter__/define-abrupt.js",
        "Object/prototype/__defineSetter__/define-existing.js",
        "Object/prototype/__defineSetter__/define-new.js",
        "Object/prototype/__defineSetter__/define-non-configurable.js",
        "Object/prototype/__defineSetter__/define-non-extensible.js",
        "Object/prototype/__defineSetter__/key-invalid.js",
        "Object/prototype/__defineSetter__/length.js",
        "Object/prototype/__defineSetter__/name.js",
        "Object/prototype/__defineSetter__/prop-desc.js",
        "Object/prototype/__defineSetter__/setter-non-callable.js",
        "Object/prototype/__defineSetter__/this-non-obj.js",
        "Object/prototype/__lookupGetter__/key-invalid.js",
        "Object/prototype/__lookupGetter__/length.js",
        "Object/prototype/__lookupGetter__/lookup-not-found.js",
        "Object/prototype/__lookupGetter__/lookup-own-acsr-w-getter.js",
        "Object/prototype/__lookupGetter__/lookup-own-acsr-wo-getter.js",
        "Object/prototype/__lookupGetter__/lookup-own-data.js",
        "Object/prototype/__lookupGetter__/lookup-own-get-err.js",
        "Object/prototype/__lookupGetter__/lookup-own-proto-err.js",
        "Object/prototype/__lookupGetter__/lookup-proto-acsr-w-getter.js",
        "Object/prototype/__lookupGetter__/lookup-proto-acsr-wo-getter.js",
        "Object/prototype/__lookupGetter__/lookup-proto-data.js",
        "Object/prototype/__lookupGetter__/lookup-proto-get-err.js",
        "Object/prototype/__lookupGetter__/lookup-proto-proto-err.js",
        "Object/prototype/__lookupGetter__/name.js",
        "Object/prototype/__lookupGetter__/prop-desc.js",
        "Object/prototype/__lookupGetter__/this-non-obj.js",
        "Object/prototype/__lookupSetter__/key-invalid.js",
        "Object/prototype/__lookupSetter__/length.js",
        "Object/prototype/__lookupSetter__/lookup-not-found.js",
        "Object/prototype/__lookupSetter__/lookup-own-acsr-w-setter.js",
        "Object/prototype/__lookupSetter__/lookup-own-acsr-wo-setter.js",
        "Object/prototype/__lookupSetter__/lookup-own-data.js",
        "Object/prototype/__lookupSetter__/lookup-own-get-err.js",
        "Object/prototype/__lookupSetter__/lookup-own-proto-err.js",
        "Object/prototype/__lookupSetter__/lookup-proto-acsr-w-setter.js",
        "Object/prototype/__lookupSetter__/lookup-proto-acsr-wo-setter.js",
        "Object/prototype/__lookupSetter__/lookup-proto-data.js",
        "Object/prototype/__lookupSetter__/lookup-proto-get-err.js",
        "Object/prototype/__lookupSetter__/lookup-proto-proto-err.js",
        "Object/prototype/__lookupSetter__/name.js",
        "Object/prototype/__lookupSetter__/prop-desc.js",
        "Object/prototype/__lookupSetter__/this-non-obj.js",
        // The remaining ArrayBuffer slice case requires immutable storage.
        "ArrayBuffer/prototype/slice/context-is-not-arraybuffer-object.js",
        "ArrayBuffer/prototype/slice/context-is-not-object.js",
        "ArrayBuffer/prototype/slice/descriptor.js",
        "ArrayBuffer/prototype/slice/end-default-if-absent.js",
        "ArrayBuffer/prototype/slice/end-default-if-undefined.js",
        "ArrayBuffer/prototype/slice/end-exceeds-length.js",
        "ArrayBuffer/prototype/slice/extensible.js",
        "ArrayBuffer/prototype/slice/length.js",
        "ArrayBuffer/prototype/slice/name.js",
        "ArrayBuffer/prototype/slice/negative-end.js",
        "ArrayBuffer/prototype/slice/negative-start.js",
        "ArrayBuffer/prototype/slice/nonconstructor.js",
        "ArrayBuffer/prototype/slice/not-a-constructor.js",
        "ArrayBuffer/prototype/slice/number-conversion.js",
        "ArrayBuffer/prototype/slice/species-constructor-is-not-object.js",
        "ArrayBuffer/prototype/slice/species-constructor-is-undefined.js",
        "ArrayBuffer/prototype/slice/species-is-not-constructor.js",
        "ArrayBuffer/prototype/slice/species-is-not-object.js",
        "ArrayBuffer/prototype/slice/species-is-null.js",
        "ArrayBuffer/prototype/slice/species-is-undefined.js",
        "ArrayBuffer/prototype/slice/species-returns-larger-arraybuffer.js",
        "ArrayBuffer/prototype/slice/species-returns-not-arraybuffer.js",
        "ArrayBuffer/prototype/slice/species-returns-same-arraybuffer.js",
        "ArrayBuffer/prototype/slice/species-returns-smaller-arraybuffer.js",
        "ArrayBuffer/prototype/slice/species.js",
        "ArrayBuffer/prototype/slice/start-default-if-absent.js",
        "ArrayBuffer/prototype/slice/start-default-if-undefined.js",
        "ArrayBuffer/prototype/slice/start-exceeds-end.js",
        "ArrayBuffer/prototype/slice/start-exceeds-length.js",
        "ArrayBuffer/prototype/slice/this-is-sharedarraybuffer.js",
        "ArrayBuffer/prototype/slice/tointeger-conversion-end.js",
        "ArrayBuffer/prototype/slice/tointeger-conversion-start.js",
        "SharedArrayBuffer/prototype/slice/context-is-not-arraybuffer-object.js",
        "SharedArrayBuffer/prototype/slice/context-is-not-object.js",
        "SharedArrayBuffer/prototype/slice/descriptor.js",
        "SharedArrayBuffer/prototype/slice/end-default-if-absent.js",
        "SharedArrayBuffer/prototype/slice/end-default-if-undefined.js",
        "SharedArrayBuffer/prototype/slice/end-exceeds-length.js",
        "SharedArrayBuffer/prototype/slice/extensible.js",
        "SharedArrayBuffer/prototype/slice/length.js",
        "SharedArrayBuffer/prototype/slice/name.js",
        "SharedArrayBuffer/prototype/slice/negative-end.js",
        "SharedArrayBuffer/prototype/slice/negative-start.js",
        "SharedArrayBuffer/prototype/slice/nonconstructor.js",
        "SharedArrayBuffer/prototype/slice/not-a-constructor.js",
        "SharedArrayBuffer/prototype/slice/number-conversion.js",
        "SharedArrayBuffer/prototype/slice/species-constructor-is-not-object.js",
        "SharedArrayBuffer/prototype/slice/species-constructor-is-undefined.js",
        "SharedArrayBuffer/prototype/slice/species-is-not-constructor.js",
        "SharedArrayBuffer/prototype/slice/species-is-not-object.js",
        "SharedArrayBuffer/prototype/slice/species-is-null.js",
        "SharedArrayBuffer/prototype/slice/species-is-undefined.js",
        "SharedArrayBuffer/prototype/slice/species-returns-larger-arraybuffer.js",
        "SharedArrayBuffer/prototype/slice/species-returns-not-arraybuffer.js",
        "SharedArrayBuffer/prototype/slice/species-returns-same-arraybuffer.js",
        "SharedArrayBuffer/prototype/slice/species-returns-smaller-arraybuffer.js",
        "SharedArrayBuffer/prototype/slice/species.js",
        "SharedArrayBuffer/prototype/slice/start-default-if-absent.js",
        "SharedArrayBuffer/prototype/slice/start-default-if-undefined.js",
        "SharedArrayBuffer/prototype/slice/start-exceeds-end.js",
        "SharedArrayBuffer/prototype/slice/start-exceeds-length.js",
        "SharedArrayBuffer/prototype/slice/this-is-arraybuffer.js",
        "SharedArrayBuffer/prototype/slice/tointeger-conversion-end.js",
        "SharedArrayBuffer/prototype/slice/tointeger-conversion-start.js",
        "Number/prototype/toFixed/S15.7.4.5_A1.1_T01.js",
        "Number/prototype/toFixed/S15.7.4.5_A1.1_T02.js",
        "Number/prototype/toFixed/S15.7.4.5_A1.3_T01.js",
        "Number/prototype/toFixed/S15.7.4.5_A1.3_T02.js",
        "Number/prototype/toFixed/S15.7.4.5_A1.4_T01.js",
        "Number/prototype/toFixed/S15.7.4.5_A2_T01.js",
        "Number/prototype/toFixed/exactness.js",
        "Number/prototype/toFixed/length.js",
        "Number/prototype/toFixed/name.js",
        "Number/prototype/toFixed/not-a-constructor.js",
        "Number/prototype/toFixed/prop-desc.js",
        "Number/prototype/toFixed/range.js",
        "Number/prototype/toFixed/return-type.js",
        "Number/prototype/toFixed/toFixed-tonumber-throws-typeerror-bigint.js",
        "Number/prototype/toFixed/toFixed-tonumber-throws-typeerror-symbol.js",
        "Number/prototype/toFixed/toFixed-tonumber-throws-typeerror-toprimitive.js",
        "Number/prototype/toExponential/infinity.js",
        "Number/prototype/toExponential/length.js",
        "Number/prototype/toExponential/name.js",
        "Number/prototype/toExponential/nan.js",
        "Number/prototype/toExponential/not-a-constructor.js",
        "Number/prototype/toExponential/prop-desc.js",
        "Number/prototype/toExponential/range.js",
        "Number/prototype/toExponential/return-abrupt-tointeger-fractiondigits-symbol.js",
        "Number/prototype/toExponential/return-abrupt-tointeger-fractiondigits.js",
        "Number/prototype/toExponential/return-values.js",
        "Number/prototype/toExponential/this-is-0-fractiondigits-is-0.js",
        "Number/prototype/toExponential/this-is-0-fractiondigits-is-not-0.js",
        "Number/prototype/toExponential/this-type-not-number-or-number-object.js",
        "Number/prototype/toExponential/tointeger-fractiondigits.js",
        "Number/prototype/toExponential/undefined-fractiondigits.js",
        "Number/prototype/toPrecision/exponential.js",
        "Number/prototype/toPrecision/infinity.js",
        "Number/prototype/toPrecision/length.js",
        "Number/prototype/toPrecision/name.js",
        "Number/prototype/toPrecision/nan.js",
        "Number/prototype/toPrecision/not-a-constructor.js",
        "Number/prototype/toPrecision/precision-cannot-be-coerced-to-a-number-in-range.js",
        "Number/prototype/toPrecision/prop-desc.js",
        "Number/prototype/toPrecision/range.js",
        "Number/prototype/toPrecision/return-abrupt-tointeger-precision-symbol.js",
        "Number/prototype/toPrecision/return-abrupt-tointeger-precision.js",
        "Number/prototype/toPrecision/return-values.js",
        "Number/prototype/toPrecision/this-is-0-precision-is-1.js",
        "Number/prototype/toPrecision/this-is-0-precision-is-gter-than-1.js",
        "Number/prototype/toPrecision/this-type-not-number-or-number-object.js",
        "Number/prototype/toPrecision/tointeger-precision.js",
        "Number/prototype/toPrecision/undefined-precision-arg.js",
        "AggregateError/errors-iterabletolist-failures.js",
        "AggregateError/errors-iterabletolist.js",
        "Array/from/elements-added-after.js",
        "Array/from/elements-deleted-after.js",
        "Array/prototype/Symbol.unscopables/array-find-from-last.js",
        "Array/prototype/Symbol.unscopables/at.js",
        "Array/prototype/Symbol.unscopables/change-array-by-copy.js",
        "Array/prototype/Symbol.unscopables/prop-desc.js",
        "Array/prototype/Symbol.unscopables/value.js",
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
        "ArrayIteratorPrototype/Symbol.toStringTag/value-direct.js",
        "ArrayIteratorPrototype/Symbol.toStringTag/value-from-to-string.js",
        "ArrayIteratorPrototype/next/Float32Array.js",
        "ArrayIteratorPrototype/next/Float64Array.js",
        "ArrayIteratorPrototype/next/Int16Array.js",
        "ArrayIteratorPrototype/next/Int32Array.js",
        "ArrayIteratorPrototype/next/Int8Array.js",
        "ArrayIteratorPrototype/next/Uint16Array.js",
        "ArrayIteratorPrototype/next/Uint32Array.js",
        "ArrayIteratorPrototype/next/Uint8Array.js",
        "ArrayIteratorPrototype/next/Uint8ClampedArray.js",
        "ArrayIteratorPrototype/next/args-mapped-expansion-after-exhaustion.js",
        "ArrayIteratorPrototype/next/args-mapped-expansion-before-exhaustion.js",
        "ArrayIteratorPrototype/next/args-mapped-iteration.js",
        "ArrayIteratorPrototype/next/args-mapped-truncation-before-exhaustion.js",
        "ArrayIteratorPrototype/next/args-unmapped-expansion-after-exhaustion.js",
        "ArrayIteratorPrototype/next/args-unmapped-expansion-before-exhaustion.js",
        "ArrayIteratorPrototype/next/args-unmapped-iteration.js",
        "ArrayIteratorPrototype/next/args-unmapped-truncation-before-exhaustion.js",
        "ArrayIteratorPrototype/next/iteration-mutable.js",
        "ArrayIteratorPrototype/next/iteration.js",
        "ArrayIteratorPrototype/next/next-reads-index-before-length.js",
        "ArrayIteratorPrototype/next/non-own-slots.js",
        "Atomics/Symbol.toStringTag.js",
        "Atomics/add/bad-range.js",
        "Atomics/add/bigint/bad-range.js",
        "Atomics/add/bigint/good-views.js",
        "Atomics/add/bigint/non-shared-bufferdata.js",
        "Atomics/add/descriptor.js",
        "Atomics/add/expected-return-value.js",
        "Atomics/add/good-views.js",
        "Atomics/add/length.js",
        "Atomics/add/name.js",
        "Atomics/add/non-shared-bufferdata.js",
        "Atomics/add/non-shared-int-views-throws.js",
        "Atomics/add/non-views.js",
        "Atomics/add/not-a-constructor.js",
        "Atomics/add/validate-arraytype-before-index-coercion.js",
        "Atomics/add/validate-arraytype-before-value-coercion.js",
        "Atomics/and/bad-range.js",
        "Atomics/and/bigint/bad-range.js",
        "Atomics/and/bigint/good-views.js",
        "Atomics/and/bigint/non-shared-bufferdata.js",
        "Atomics/and/descriptor.js",
        "Atomics/and/expected-return-value.js",
        "Atomics/and/good-views.js",
        "Atomics/and/length.js",
        "Atomics/and/name.js",
        "Atomics/and/non-shared-bufferdata.js",
        "Atomics/and/non-shared-int-views-throws.js",
        "Atomics/and/non-views.js",
        "Atomics/and/not-a-constructor.js",
        "Atomics/and/validate-arraytype-before-index-coercion.js",
        "Atomics/and/validate-arraytype-before-value-coercion.js",
        "Atomics/compareExchange/bad-range.js",
        "Atomics/compareExchange/bigint/bad-range.js",
        "Atomics/compareExchange/bigint/good-views.js",
        "Atomics/compareExchange/bigint/non-shared-bufferdata.js",
        "Atomics/compareExchange/descriptor.js",
        "Atomics/compareExchange/expected-return-value.js",
        "Atomics/compareExchange/good-views.js",
        "Atomics/compareExchange/length.js",
        "Atomics/compareExchange/name.js",
        "Atomics/compareExchange/non-shared-bufferdata.js",
        "Atomics/compareExchange/non-shared-int-views-throws.js",
        "Atomics/compareExchange/non-views.js",
        "Atomics/compareExchange/not-a-constructor.js",
        "Atomics/compareExchange/validate-arraytype-before-expectedValue-coercion.js",
        "Atomics/compareExchange/validate-arraytype-before-index-coercion.js",
        "Atomics/compareExchange/validate-arraytype-before-replacementValue-coercion.js",
        "Atomics/exchange/bad-range.js",
        "Atomics/exchange/bigint/bad-range.js",
        "Atomics/exchange/bigint/good-views.js",
        "Atomics/exchange/bigint/non-shared-bufferdata.js",
        "Atomics/exchange/descriptor.js",
        "Atomics/exchange/expected-return-value.js",
        "Atomics/exchange/good-views.js",
        "Atomics/exchange/length.js",
        "Atomics/exchange/name.js",
        "Atomics/exchange/non-shared-bufferdata.js",
        "Atomics/exchange/non-shared-int-views-throws.js",
        "Atomics/exchange/non-views.js",
        "Atomics/exchange/not-a-constructor.js",
        "Atomics/exchange/validate-arraytype-before-index-coercion.js",
        "Atomics/exchange/validate-arraytype-before-value-coercion.js",
        "Atomics/isLockFree/bigint/expected-return-value.js",
        "Atomics/isLockFree/corner-cases.js",
        "Atomics/isLockFree/descriptor.js",
        "Atomics/isLockFree/expected-return-value.js",
        "Atomics/isLockFree/length.js",
        "Atomics/isLockFree/name.js",
        "Atomics/isLockFree/not-a-constructor.js",
        "Atomics/load/bad-range.js",
        "Atomics/load/bigint/bad-range.js",
        "Atomics/load/bigint/good-views.js",
        "Atomics/load/bigint/non-shared-bufferdata.js",
        "Atomics/load/descriptor.js",
        "Atomics/load/expected-return-value.js",
        "Atomics/load/good-views.js",
        "Atomics/load/length.js",
        "Atomics/load/name.js",
        "Atomics/load/non-shared-bufferdata.js",
        "Atomics/load/non-shared-int-views-throws.js",
        "Atomics/load/non-views.js",
        "Atomics/load/not-a-constructor.js",
        "Atomics/load/validate-arraytype-before-index-coercion.js",
        "Atomics/notify/bad-range.js",
        "Atomics/notify/bigint/bad-range.js",
        "Atomics/notify/bigint/non-bigint64-typedarray-throws.js",
        "Atomics/notify/bigint/non-shared-bufferdata-count-evaluation-throws.js",
        "Atomics/notify/bigint/non-shared-bufferdata-index-evaluation-throws.js",
        "Atomics/notify/bigint/non-shared-bufferdata-non-shared-int-views-throws.js",
        "Atomics/notify/bigint/non-shared-bufferdata-returns-0.js",
        "Atomics/notify/bigint/null-bufferdata-throws.js",
        "Atomics/notify/count-boundary-cases.js",
        "Atomics/notify/count-from-nans.js",
        "Atomics/notify/count-symbol-throws.js",
        "Atomics/notify/count-tointeger-throws-then-wake-throws.js",
        "Atomics/notify/descriptor.js",
        "Atomics/notify/length.js",
        "Atomics/notify/name.js",
        "Atomics/notify/negative-index-throws.js",
        "Atomics/notify/non-int32-typedarray-throws.js",
        "Atomics/notify/non-shared-bufferdata-count-evaluation-throws.js",
        "Atomics/notify/non-shared-bufferdata-index-evaluation-throws.js",
        "Atomics/notify/non-shared-bufferdata-non-shared-int-views-throws.js",
        "Atomics/notify/non-shared-bufferdata-returns-0.js",
        "Atomics/notify/non-shared-int-views.js",
        "Atomics/notify/non-views.js",
        "Atomics/notify/not-a-constructor.js",
        "Atomics/notify/not-a-typedarray-throws.js",
        "Atomics/notify/not-an-object-throws.js",
        "Atomics/notify/null-bufferdata-throws.js",
        "Atomics/notify/out-of-range-index-throws.js",
        "Atomics/notify/retrieve-length-before-index-coercion-non-shared-detached.js",
        "Atomics/notify/retrieve-length-before-index-coercion-non-shared-resize-to-zero.js",
        "Atomics/notify/retrieve-length-before-index-coercion-non-shared.js",
        "Atomics/notify/retrieve-length-before-index-coercion.js",
        "Atomics/notify/symbol-for-index-throws.js",
        "Atomics/notify/validate-arraytype-before-count-coercion.js",
        "Atomics/notify/validate-arraytype-before-index-coercion.js",
        "Atomics/or/bad-range.js",
        "Atomics/or/bigint/bad-range.js",
        "Atomics/or/bigint/good-views.js",
        "Atomics/or/bigint/non-shared-bufferdata.js",
        "Atomics/or/descriptor.js",
        "Atomics/or/expected-return-value.js",
        "Atomics/or/good-views.js",
        "Atomics/or/length.js",
        "Atomics/or/name.js",
        "Atomics/or/non-shared-bufferdata.js",
        "Atomics/or/non-shared-int-views-throws.js",
        "Atomics/or/non-views.js",
        "Atomics/or/not-a-constructor.js",
        "Atomics/or/validate-arraytype-before-index-coercion.js",
        "Atomics/or/validate-arraytype-before-value-coercion.js",
        "Atomics/pause/descriptor.js",
        "Atomics/pause/length.js",
        "Atomics/pause/name.js",
        "Atomics/pause/not-a-constructor.js",
        "Atomics/pause/returns-undefined.js",
        "Atomics/prop-desc.js",
        "Atomics/proto.js",
        "Atomics/store/bad-range.js",
        "Atomics/store/bigint/bad-range.js",
        "Atomics/store/bigint/good-views.js",
        "Atomics/store/bigint/non-shared-bufferdata.js",
        "Atomics/store/descriptor.js",
        "Atomics/store/expected-return-value-negative-zero.js",
        "Atomics/store/expected-return-value.js",
        "Atomics/store/good-views.js",
        "Atomics/store/length.js",
        "Atomics/store/name.js",
        "Atomics/store/non-shared-bufferdata.js",
        "Atomics/store/non-shared-int-views-throws.js",
        "Atomics/store/non-views.js",
        "Atomics/store/not-a-constructor.js",
        "Atomics/store/validate-arraytype-before-index-coercion.js",
        "Atomics/store/validate-arraytype-before-value-coercion.js",
        "Atomics/sub/bad-range.js",
        "Atomics/sub/bigint/bad-range.js",
        "Atomics/sub/bigint/good-views.js",
        "Atomics/sub/bigint/non-shared-bufferdata.js",
        "Atomics/sub/descriptor.js",
        "Atomics/sub/expected-return-value.js",
        "Atomics/sub/good-views.js",
        "Atomics/sub/length.js",
        "Atomics/sub/name.js",
        "Atomics/sub/non-shared-bufferdata.js",
        "Atomics/sub/non-shared-int-views-throws.js",
        "Atomics/sub/non-views.js",
        "Atomics/sub/not-a-constructor.js",
        "Atomics/sub/validate-arraytype-before-index-coercion.js",
        "Atomics/sub/validate-arraytype-before-value-coercion.js",
        "Atomics/wait/bad-range.js",
        "Atomics/wait/bigint/bad-range.js",
        "Atomics/wait/bigint/cannot-suspend-throws.js",
        "Atomics/wait/bigint/negative-index-throws.js",
        "Atomics/wait/bigint/non-bigint64-typedarray-throws.js",
        "Atomics/wait/bigint/non-shared-bufferdata-throws.js",
        "Atomics/wait/bigint/null-bufferdata-throws.js",
        "Atomics/wait/bigint/out-of-range-index-throws.js",
        "Atomics/wait/cannot-suspend-throws.js",
        "Atomics/wait/descriptor.js",
        "Atomics/wait/length.js",
        "Atomics/wait/name.js",
        "Atomics/wait/negative-index-throws.js",
        "Atomics/wait/non-int32-typedarray-throws.js",
        "Atomics/wait/non-shared-bufferdata-throws.js",
        "Atomics/wait/not-a-typedarray-throws.js",
        "Atomics/wait/not-an-object-throws.js",
        "Atomics/wait/null-bufferdata-throws.js",
        "Atomics/wait/out-of-range-index-throws.js",
        "Atomics/wait/poisoned-object-for-timeout-throws.js",
        "Atomics/wait/retrieve-length-before-index-coercion.js",
        "Atomics/wait/symbol-for-index-throws.js",
        "Atomics/wait/symbol-for-timeout-throws.js",
        "Atomics/wait/symbol-for-value-throws.js",
        "Atomics/wait/validate-arraytype-before-index-coercion.js",
        "Atomics/wait/validate-arraytype-before-timeout-coercion.js",
        "Atomics/wait/validate-arraytype-before-value-coercion.js",
        "Atomics/waitAsync/bad-range.js",
        "Atomics/waitAsync/bigint/bad-range.js",
        "Atomics/waitAsync/bigint/negative-index-throws.js",
        "Atomics/waitAsync/bigint/non-bigint64-typedarray-throws.js",
        "Atomics/waitAsync/bigint/non-shared-bufferdata-throws.js",
        "Atomics/waitAsync/bigint/not-a-typedarray-throws.js",
        "Atomics/waitAsync/bigint/not-an-object-throws.js",
        "Atomics/waitAsync/bigint/null-bufferdata-throws.js",
        "Atomics/waitAsync/bigint/null-for-timeout.js",
        "Atomics/waitAsync/bigint/out-of-range-index-throws.js",
        "Atomics/waitAsync/bigint/poisoned-object-for-timeout-throws.js",
        "Atomics/waitAsync/bigint/symbol-for-index-throws.js",
        "Atomics/waitAsync/bigint/symbol-for-timeout-throws.js",
        "Atomics/waitAsync/bigint/symbol-for-value-throws.js",
        "Atomics/waitAsync/descriptor.js",
        "Atomics/waitAsync/is-function.js",
        "Atomics/waitAsync/length.js",
        "Atomics/waitAsync/name.js",
        "Atomics/waitAsync/negative-index-throws.js",
        "Atomics/waitAsync/non-int32-typedarray-throws.js",
        "Atomics/waitAsync/non-shared-bufferdata-throws.js",
        "Atomics/waitAsync/not-a-typedarray-throws.js",
        "Atomics/waitAsync/not-an-object-throws.js",
        "Atomics/waitAsync/null-bufferdata-throws.js",
        "Atomics/waitAsync/null-for-timeout.js",
        "Atomics/waitAsync/out-of-range-index-throws.js",
        "Atomics/waitAsync/poisoned-object-for-timeout-throws.js",
        "Atomics/waitAsync/retrieve-length-before-index-coercion.js",
        "Atomics/waitAsync/returns-result-object-value-is-string-not-equal.js",
        "Atomics/waitAsync/returns-result-object-value-is-string-timed-out.js",
        "Atomics/waitAsync/symbol-for-index-throws.js",
        "Atomics/waitAsync/symbol-for-timeout-throws.js",
        "Atomics/waitAsync/symbol-for-value-throws.js",
        "Atomics/waitAsync/validate-arraytype-before-index-coercion.js",
        "Atomics/waitAsync/validate-arraytype-before-timeout-coercion.js",
        "Atomics/waitAsync/validate-arraytype-before-value-coercion.js",
        "Atomics/xor/bad-range.js",
        "Atomics/xor/bigint/bad-range.js",
        "Atomics/xor/bigint/good-views.js",
        "Atomics/xor/bigint/non-shared-bufferdata.js",
        "Atomics/xor/descriptor.js",
        "Atomics/xor/expected-return-value.js",
        "Atomics/xor/good-views.js",
        "Atomics/xor/length.js",
        "Atomics/xor/name.js",
        "Atomics/xor/non-shared-bufferdata.js",
        "Atomics/xor/non-shared-int-views-throws.js",
        "Atomics/xor/non-views.js",
        "Atomics/xor/not-a-constructor.js",
        "Atomics/xor/validate-arraytype-before-index-coercion.js",
        "Atomics/xor/validate-arraytype-before-value-coercion.js",
        "BigInt/asIntN/arithmetic.js",
        "DataView/prototype/byteLength/invoked-as-accessor.js",
        "DataView/prototype/byteLength/invoked-as-func.js",
        "DataView/prototype/byteLength/return-bytelength.js",
        "DataView/prototype/getUint8/return-abrupt-from-tonumber-byteoffset.js",
        "DataView/prototype/getUint8/return-value-clean-arraybuffer.js",
        "Date/UTC/coercion-errors.js",
        "Date/UTC/coercion-order.js",
        "Date/UTC/fp-evaluation-order.js",
        "Date/UTC/infinity-make-day.js",
        "Date/UTC/infinity-make-time.js",
        "Date/UTC/nans.js",
        "Date/UTC/no-arg.js",
        "Date/UTC/non-integer-values.js",
        "Date/UTC/overflow-make-day.js",
        "Date/UTC/overflow-make-time.js",
        "Date/UTC/return-value.js",
        "Date/UTC/time-clip.js",
        "Date/UTC/year-offset.js",
        // The async disposal suite checks five receivers. One script needs a second realm.
        "DisposableStack/prototype/dispose/throws-error-as-is-if-only-one-error-during-disposal.js",
        "DisposableStack/prototype/dispose/throws-suppressederror-if-multiple-errors-during-disposal.js",
        "DisposableStack/prototype/move/still-returns-new-disposablestack-when-subclassed.js",
        "DisposableStack/constructor.js",
        "DisposableStack/instance-extensible.js",
        "DisposableStack/is-a-constructor.js",
        "DisposableStack/length.js",
        "DisposableStack/name.js",
        "DisposableStack/newtarget-prototype-is-not-object.js",
        "DisposableStack/prop-desc.js",
        "DisposableStack/proto.js",
        "DisposableStack/prototype-from-newtarget-abrupt.js",
        "DisposableStack/prototype-from-newtarget-custom.js",
        "DisposableStack/prototype-from-newtarget.js",
        "DisposableStack/prototype/Symbol.dispose.js",
        "DisposableStack/prototype/Symbol.toStringTag.js",
        "DisposableStack/prototype/adopt/adds-value-onDispose.js",
        "DisposableStack/prototype/adopt/allows-any-value.js",
        "DisposableStack/prototype/adopt/length.js",
        "DisposableStack/prototype/adopt/name.js",
        "DisposableStack/prototype/adopt/not-a-constructor.js",
        "DisposableStack/prototype/adopt/prop-desc.js",
        "DisposableStack/prototype/adopt/puts-value-onDispose-on-top-of-stack.js",
        "DisposableStack/prototype/adopt/returns-value.js",
        "DisposableStack/prototype/adopt/this-not-object-throws.js",
        "DisposableStack/prototype/adopt/throws-if-disposed.js",
        "DisposableStack/prototype/adopt/throws-if-onDispose-not-callable.js",
        "DisposableStack/prototype/constructor.js",
        "DisposableStack/prototype/defer/adds-onDispose.js",
        "DisposableStack/prototype/defer/length.js",
        "DisposableStack/prototype/defer/name.js",
        "DisposableStack/prototype/defer/not-a-constructor.js",
        "DisposableStack/prototype/defer/prop-desc.js",
        "DisposableStack/prototype/defer/puts-onDispose-on-top-of-stack.js",
        "DisposableStack/prototype/defer/returns-undefined.js",
        "DisposableStack/prototype/defer/this-not-object-throws.js",
        "DisposableStack/prototype/defer/throws-if-disposed.js",
        "DisposableStack/prototype/defer/throws-if-onDispose-not-callable.js",
        "DisposableStack/prototype/dispose/disposes-resources-in-reverse-order.js",
        "DisposableStack/prototype/dispose/does-not-reinvoke-disposers-if-already-disposed.js",
        "DisposableStack/prototype/dispose/does-not-throw-if-already-disposed.js",
        "DisposableStack/prototype/dispose/length.js",
        "DisposableStack/prototype/dispose/name.js",
        "DisposableStack/prototype/dispose/not-a-constructor.js",
        "DisposableStack/prototype/dispose/prop-desc.js",
        "DisposableStack/prototype/dispose/returns-undefined.js",
        "DisposableStack/prototype/dispose/sets-state-to-disposed.js",
        "DisposableStack/prototype/dispose/this-not-object-throws.js",
        "DisposableStack/prototype/disposed/does-not-have-disposablestate-internal-slot.js",
        "DisposableStack/prototype/disposed/getter.js",
        "DisposableStack/prototype/disposed/length.js",
        "DisposableStack/prototype/disposed/name.js",
        "DisposableStack/prototype/disposed/returns-false-when-not-disposed.js",
        "DisposableStack/prototype/disposed/returns-true-when-disposed.js",
        "DisposableStack/prototype/disposed/this-not-object-throw.js",
        "DisposableStack/prototype/move/does-not-dispose-resources.js",
        "DisposableStack/prototype/move/length.js",
        "DisposableStack/prototype/move/name.js",
        "DisposableStack/prototype/move/not-a-constructor.js",
        "DisposableStack/prototype/move/prop-desc.js",
        "DisposableStack/prototype/move/returns-new-disposablestack-that-contains-moved-resources.js",
        "DisposableStack/prototype/move/returns-new-disposablestack-that-is-still-pending.js",
        "DisposableStack/prototype/move/returns-new-disposablestack.js",
        "DisposableStack/prototype/move/sets-state-to-disposed.js",
        "DisposableStack/prototype/move/this-not-object-throws.js",
        "DisposableStack/prototype/move/throws-if-disposed.js",
        "DisposableStack/prototype/prop-desc.js",
        "DisposableStack/prototype/proto.js",
        "DisposableStack/prototype/use/Symbol.dispose-getter.js",
        "DisposableStack/prototype/use/adds-value.js",
        "DisposableStack/prototype/use/allows-null-value.js",
        "DisposableStack/prototype/use/allows-undefined-value.js",
        "DisposableStack/prototype/use/gets-value-Symbol.dispose-property-once.js",
        "DisposableStack/prototype/use/length.js",
        "DisposableStack/prototype/use/name.js",
        "DisposableStack/prototype/use/not-a-constructor.js",
        "DisposableStack/prototype/use/prop-desc.js",
        "DisposableStack/prototype/use/puts-value-on-top-of-stack.js",
        "DisposableStack/prototype/use/returns-value.js",
        "DisposableStack/prototype/use/this-not-object-throws.js",
        "DisposableStack/prototype/use/throws-if-disposed.js",
        "DisposableStack/prototype/use/throws-if-value-Symbol.dispose-property-is-null.js",
        "DisposableStack/prototype/use/throws-if-value-Symbol.dispose-property-is-undefined.js",
        "DisposableStack/prototype/use/throws-if-value-Symbol.dispose-property-not-callable.js",
        "DisposableStack/prototype/use/throws-if-value-missing-Symbol.dispose.js",
        "DisposableStack/prototype/use/throws-if-value-not-object.js",
        "DisposableStack/undefined-newtarget-throws.js",
        "Error/cause_abrupt.js",
        "Error/error-message-tostring-symbol.js",
        "Error/error-message-tostring-toprimitive.js",
        "Error/isError/errors.js",
        "Error/isError/fake-errors.js",
        "Error/prototype/toString/invalid-receiver.js",
        "Error/prototype/toString/tostring-get-throws.js",
        "Error/prototype/toString/tostring-message-throws-symbol.js",
        "Function/15.3.2.1-10-6gs.js",
        "Function/15.3.2.1-11-1-s.js",
        "Function/15.3.2.1-11-1.js",
        "Function/15.3.2.1-11-2-s.js",
        "Function/15.3.2.1-11-3-s.js",
        "Function/15.3.2.1-11-3.js",
        "Function/15.3.2.1-11-4-s.js",
        "Function/15.3.2.1-11-5-s.js",
        "Function/15.3.2.1-11-5.js",
        "Function/15.3.2.1-11-6-s.js",
        "Function/15.3.2.1-11-7-s.js",
        "Function/15.3.2.1-11-8-s.js",
        "Function/15.3.2.1-11-9-s.js",
        "Function/S15.3.1_A1_T1.js",
        "Function/S15.3.2.1_A1_T1.js",
        "Function/S15.3.2.1_A1_T10.js",
        "Function/S15.3.2.1_A1_T11.js",
        "Function/S15.3.2.1_A1_T12.js",
        "Function/S15.3.2.1_A1_T13.js",
        "Function/S15.3.2.1_A1_T2.js",
        "Function/S15.3.2.1_A1_T3.js",
        "Function/S15.3.2.1_A1_T4.js",
        "Function/S15.3.2.1_A1_T5.js",
        "Function/S15.3.2.1_A1_T6.js",
        "Function/S15.3.2.1_A1_T7.js",
        "Function/S15.3.2.1_A1_T8.js",
        "Function/S15.3.2.1_A1_T9.js",
        "Function/S15.3.2.1_A2_T1.js",
        "Function/S15.3.2.1_A2_T2.js",
        "Function/S15.3.2.1_A2_T3.js",
        "Function/S15.3.2.1_A2_T4.js",
        "Function/S15.3.2.1_A2_T5.js",
        "Function/S15.3.2.1_A2_T6.js",
        "Function/S15.3.2.1_A3_T1.js",
        "Function/S15.3.2.1_A3_T10.js",
        "Function/S15.3.2.1_A3_T11.js",
        "Function/S15.3.2.1_A3_T12.js",
        "Function/S15.3.2.1_A3_T13.js",
        "Function/S15.3.2.1_A3_T14.js",
        "Function/S15.3.2.1_A3_T15.js",
        "Function/S15.3.2.1_A3_T2.js",
        "Function/S15.3.2.1_A3_T3.js",
        "Function/S15.3.2.1_A3_T4.js",
        "Function/S15.3.2.1_A3_T5.js",
        "Function/S15.3.2.1_A3_T6.js",
        "Function/S15.3.2.1_A3_T7.js",
        "Function/S15.3.2.1_A3_T8.js",
        "Function/S15.3.2.1_A3_T9.js",
        "Function/S15.3.2_A1.js",
        "Function/instance-name.js",
        "Function/prototype/bind/instance-construct-newtarget-boundtarget-bound.js",
        "Function/prototype/bind/instance-construct-newtarget-boundtarget.js",
        "Function/prototype/bind/instance-construct-newtarget-self-new.js",
        "Function/prototype/bind/instance-construct-newtarget-self-reflect.js",
        "Function/prototype/bind/instance-length-default-value.js",
        "Function/prototype/bind/instance-length-exceeds-int32.js",
        "Function/prototype/bind/instance-length-prop-desc.js",
        "Function/prototype/bind/instance-length-remaining-args.js",
        "Function/prototype/bind/instance-length-tointeger.js",
        "Function/prototype/bind/instance-name-chained.js",
        "Function/prototype/bind/instance-name-error.js",
        "Function/prototype/bind/instance-name-non-string.js",
        "Function/prototype/bind/instance-name.js",
        "Iterator/prototype/Symbol.dispose/invokes-return.js",
        "Iterator/prototype/Symbol.dispose/is-function.js",
        "Iterator/prototype/Symbol.dispose/length.js",
        "Iterator/prototype/Symbol.dispose/name.js",
        "Iterator/prototype/Symbol.dispose/prop-desc.js",
        "Iterator/prototype/Symbol.dispose/return-val.js",
        "JSON/15.12-0-1.js",
        "JSON/15.12-0-2.js",
        "JSON/15.12-0-3.js",
        "JSON/15.12-0-4.js",
        "JSON/Symbol.toStringTag.js",
        "JSON/isRawJSON/basic.js",
        "JSON/isRawJSON/builtin.js",
        "JSON/isRawJSON/length.js",
        "JSON/isRawJSON/name.js",
        "JSON/isRawJSON/not-a-constructor.js",
        "JSON/isRawJSON/prop-desc.js",
        "JSON/parse/15.12.1.1-0-1.js",
        "JSON/parse/15.12.1.1-0-2.js",
        "JSON/parse/15.12.1.1-0-3.js",
        "JSON/parse/15.12.1.1-0-4.js",
        "JSON/parse/15.12.1.1-0-5.js",
        "JSON/parse/15.12.1.1-0-6.js",
        "JSON/parse/15.12.1.1-0-8.js",
        "JSON/parse/15.12.1.1-0-9.js",
        "JSON/parse/15.12.1.1-g1-1.js",
        "JSON/parse/15.12.1.1-g1-2.js",
        "JSON/parse/15.12.1.1-g1-3.js",
        "JSON/parse/15.12.1.1-g1-4.js",
        "JSON/parse/15.12.1.1-g2-1.js",
        "JSON/parse/15.12.1.1-g2-2.js",
        "JSON/parse/15.12.1.1-g2-3.js",
        "JSON/parse/15.12.1.1-g2-4.js",
        "JSON/parse/15.12.1.1-g2-5.js",
        "JSON/parse/15.12.1.1-g4-1.js",
        "JSON/parse/15.12.1.1-g4-2.js",
        "JSON/parse/15.12.1.1-g4-3.js",
        "JSON/parse/15.12.1.1-g4-4.js",
        "JSON/parse/15.12.1.1-g5-1.js",
        "JSON/parse/15.12.1.1-g5-2.js",
        "JSON/parse/15.12.1.1-g5-3.js",
        "JSON/parse/15.12.1.1-g6-1.js",
        "JSON/parse/15.12.1.1-g6-2.js",
        "JSON/parse/15.12.1.1-g6-3.js",
        "JSON/parse/15.12.1.1-g6-4.js",
        "JSON/parse/15.12.1.1-g6-5.js",
        "JSON/parse/15.12.1.1-g6-6.js",
        "JSON/parse/15.12.1.1-g6-7.js",
        "JSON/parse/15.12.2-2-1.js",
        "JSON/parse/15.12.2-2-10.js",
        "JSON/parse/15.12.2-2-2.js",
        "JSON/parse/15.12.2-2-3.js",
        "JSON/parse/15.12.2-2-4.js",
        "JSON/parse/15.12.2-2-5.js",
        "JSON/parse/15.12.2-2-6.js",
        "JSON/parse/15.12.2-2-7.js",
        "JSON/parse/15.12.2-2-8.js",
        "JSON/parse/15.12.2-2-9.js",
        "JSON/parse/S15.12.2_A1.js",
        "JSON/parse/builtin.js",
        "JSON/parse/duplicate-proto.js",
        "JSON/parse/invalid-whitespace.js",
        "JSON/parse/length.js",
        "JSON/parse/name.js",
        "JSON/parse/not-a-constructor.js",
        "JSON/parse/prop-desc.js",
        "JSON/parse/revived-proxy-revoked.js",
        "JSON/parse/revived-proxy.js",
        "JSON/parse/reviver-array-define-prop-err.js",
        "JSON/parse/reviver-array-delete-err.js",
        "JSON/parse/reviver-array-get-prop-from-prototype.js",
        "JSON/parse/reviver-array-length-coerce-err.js",
        "JSON/parse/reviver-array-length-get-err.js",
        "JSON/parse/reviver-array-non-configurable-prop-create.js",
        "JSON/parse/reviver-array-non-configurable-prop-delete.js",
        "JSON/parse/reviver-call-args-after-forward-modification.js",
        "JSON/parse/reviver-call-err.js",
        "JSON/parse/reviver-call-order.js",
        "JSON/parse/reviver-context-source-array-literal.js",
        "JSON/parse/reviver-context-source-object-literal.js",
        "JSON/parse/reviver-context-source-primitive-literal.js",
        "JSON/parse/reviver-forward-modifies-object.js",
        "JSON/parse/reviver-get-name-err.js",
        "JSON/parse/reviver-object-define-prop-err.js",
        "JSON/parse/reviver-object-delete-err.js",
        "JSON/parse/reviver-object-get-prop-from-prototype.js",
        "JSON/parse/reviver-object-non-configurable-prop-create.js",
        "JSON/parse/reviver-object-non-configurable-prop-delete.js",
        "JSON/parse/reviver-object-own-keys-err.js",
        "JSON/parse/reviver-wrapper.js",
        "JSON/parse/text-negative-zero.js",
        "JSON/parse/text-non-string-primitive.js",
        "JSON/parse/text-object-abrupt.js",
        "JSON/parse/text-object.js",
        "JSON/prop-desc.js",
        "JSON/rawJSON/basic.js",
        "JSON/rawJSON/bigint-raw-json-can-be-stringified.js",
        "JSON/rawJSON/builtin.js",
        "JSON/rawJSON/illegal-empty-and-start-end-chars.js",
        "JSON/rawJSON/invalid-JSON-text.js",
        "JSON/rawJSON/length.js",
        "JSON/rawJSON/name.js",
        "JSON/rawJSON/not-a-constructor.js",
        "JSON/rawJSON/prop-desc.js",
        "JSON/rawJSON/returns-expected-object.js",
        "JSON/stringify/builtin.js",
        "JSON/stringify/length.js",
        "JSON/stringify/name.js",
        "JSON/stringify/not-a-constructor.js",
        "JSON/stringify/prop-desc.js",
        "JSON/stringify/property-order.js",
        "JSON/stringify/replacer-array-abrupt.js",
        "JSON/stringify/replacer-array-duplicates.js",
        "JSON/stringify/replacer-array-empty.js",
        "JSON/stringify/replacer-array-number-object.js",
        "JSON/stringify/replacer-array-number.js",
        "JSON/stringify/replacer-array-order.js",
        "JSON/stringify/replacer-array-proxy-revoked.js",
        "JSON/stringify/replacer-array-proxy.js",
        "JSON/stringify/replacer-array-string-object.js",
        "JSON/stringify/replacer-array-undefined.js",
        "JSON/stringify/replacer-array-wrong-type.js",
        "JSON/stringify/replacer-function-abrupt.js",
        "JSON/stringify/replacer-function-arguments.js",
        "JSON/stringify/replacer-function-array-circular.js",
        "JSON/stringify/replacer-function-object-circular.js",
        "JSON/stringify/replacer-function-object-deleted-property.js",
        "JSON/stringify/replacer-function-result-undefined.js",
        "JSON/stringify/replacer-function-result.js",
        "JSON/stringify/replacer-function-tojson.js",
        "JSON/stringify/replacer-function-wrapper.js",
        "JSON/stringify/replacer-wrong-type.js",
        "JSON/stringify/space-number-float.js",
        "JSON/stringify/space-number-object.js",
        "JSON/stringify/space-number-range.js",
        "JSON/stringify/space-number.js",
        "JSON/stringify/space-string-object.js",
        "JSON/stringify/space-string-range.js",
        "JSON/stringify/space-string.js",
        "JSON/stringify/space-wrong-type.js",
        "JSON/stringify/value-array-abrupt.js",
        "JSON/stringify/value-array-circular.js",
        "JSON/stringify/value-array-proxy-revoked.js",
        "JSON/stringify/value-array-proxy.js",
        "JSON/stringify/value-bigint-order.js",
        "JSON/stringify/value-bigint-replacer.js",
        "JSON/stringify/value-bigint-tojson-receiver.js",
        "JSON/stringify/value-bigint-tojson.js",
        "JSON/stringify/value-bigint.js",
        "JSON/stringify/value-boolean-object.js",
        "JSON/stringify/value-function.js",
        "JSON/stringify/value-number-negative-zero.js",
        "JSON/stringify/value-number-non-finite.js",
        "JSON/stringify/value-number-object.js",
        "JSON/stringify/value-number.js",
        "JSON/stringify/value-object-abrupt.js",
        "JSON/stringify/value-object-circular.js",
        "JSON/stringify/value-object-proxy-revoked.js",
        "JSON/stringify/value-object-proxy.js",
        "JSON/stringify/value-primitive-top-level.js",
        "JSON/stringify/value-string-escape-ascii.js",
        "JSON/stringify/value-string-escape-unicode.js",
        "JSON/stringify/value-string-object.js",
        "JSON/stringify/value-symbol.js",
        "JSON/stringify/value-tojson-abrupt.js",
        "JSON/stringify/value-tojson-arguments.js",
        "JSON/stringify/value-tojson-array-circular.js",
        "JSON/stringify/value-tojson-not-function.js",
        "JSON/stringify/value-tojson-object-circular.js",
        "JSON/stringify/value-tojson-result.js",
        "Map/prototype/get/returns-value-different-key-types.js",
        "Map/prototype/set/append-new-values.js",
        "MapIteratorPrototype/next/does-not-have-mapiterator-internal-slots-map.js",
        "MapIteratorPrototype/next/does-not-have-mapiterator-internal-slots.js",
        "MapIteratorPrototype/next/iteration-mutable.js",
        "MapIteratorPrototype/next/iteration.js",
        "MapIteratorPrototype/next/this-not-object-throw-entries.js",
        "MapIteratorPrototype/next/this-not-object-throw-keys.js",
        "MapIteratorPrototype/next/this-not-object-throw-prototype-iterator.js",
        "MapIteratorPrototype/next/this-not-object-throw-values.js",
        "Math/imul/results.js",
        "Math/pow/applying-the-exp-operator_A1.js",
        "Math/pow/applying-the-exp-operator_A10.js",
        "Math/pow/applying-the-exp-operator_A11.js",
        "Math/pow/applying-the-exp-operator_A12.js",
        "Math/pow/applying-the-exp-operator_A13.js",
        "Math/pow/applying-the-exp-operator_A14.js",
        "Math/pow/applying-the-exp-operator_A15.js",
        "Math/pow/applying-the-exp-operator_A16.js",
        "Math/pow/applying-the-exp-operator_A17.js",
        "Math/pow/applying-the-exp-operator_A18.js",
        "Math/pow/applying-the-exp-operator_A19.js",
        "Math/pow/applying-the-exp-operator_A2.js",
        "Math/pow/applying-the-exp-operator_A20.js",
        "Math/pow/applying-the-exp-operator_A21.js",
        "Math/pow/applying-the-exp-operator_A22.js",
        "Math/pow/applying-the-exp-operator_A23.js",
        "Math/pow/applying-the-exp-operator_A3.js",
        "Math/pow/applying-the-exp-operator_A4.js",
        "Math/pow/applying-the-exp-operator_A5.js",
        "Math/pow/applying-the-exp-operator_A6.js",
        "Math/pow/applying-the-exp-operator_A7.js",
        "Math/pow/applying-the-exp-operator_A8.js",
        "Math/pow/applying-the-exp-operator_A9.js",
        "Math/pow/int32_min-exponent.js",
        "Math/round/S15.8.2.15_A1.js",
        "Math/round/S15.8.2.15_A2.js",
        "Math/round/S15.8.2.15_A3.js",
        "Math/round/S15.8.2.15_A4.js",
        "Math/round/S15.8.2.15_A5.js",
        "Math/round/S15.8.2.15_A6.js",
        "Math/round/S15.8.2.15_A7.js",
        "Math/sumPrecise/length.js",
        "Math/sumPrecise/name.js",
        "Math/sumPrecise/not-a-constructor.js",
        "Math/sumPrecise/prop-desc.js",
        "Math/sumPrecise/sum-is-NaN.js",
        "Math/sumPrecise/sum-is-infinite.js",
        "Math/sumPrecise/sum-is-minus-zero.js",
        "Math/sumPrecise/sum.js",
        "Math/sumPrecise/takes-iterable.js",
        "Math/sumPrecise/throws-on-non-number.js",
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
        "RegExp/escape/escaped-control-characters.js",
        "RegExp/escape/escaped-lineterminator.js",
        "RegExp/escape/escaped-otherpunctuators.js",
        "RegExp/escape/escaped-solidus-character-mixed.js",
        "RegExp/escape/escaped-solidus-character-simple.js",
        "RegExp/escape/escaped-surrogates.js",
        "RegExp/escape/escaped-syntax-characters-mixed.js",
        "RegExp/escape/escaped-syntax-characters-simple.js",
        "RegExp/escape/escaped-utf16encodecodepoint.js",
        "RegExp/escape/escaped-whitespace.js",
        "RegExp/escape/initial-char-escape.js",
        "RegExp/escape/is-function.js",
        "RegExp/escape/length.js",
        "RegExp/escape/name.js",
        "RegExp/escape/non-string-inputs.js",
        "RegExp/escape/not-a-constructor.js",
        "RegExp/escape/not-escaped-underscore.js",
        "RegExp/escape/not-escaped.js",
        "RegExp/escape/prop-desc.js",
        "RegExp/from-regexp-like-get-flags-err.js",
        "RegExp/property-escapes/generated/strings/Basic_Emoji-negative-CharacterClass.js",
        "RegExp/property-escapes/generated/strings/Basic_Emoji-negative-P.js",
        "RegExp/property-escapes/generated/strings/Basic_Emoji-negative-u.js",
        "RegExp/property-escapes/generated/strings/Basic_Emoji.js",
        "RegExp/property-escapes/generated/strings/Emoji_Keycap_Sequence-negative-CharacterClass.js",
        "RegExp/property-escapes/generated/strings/Emoji_Keycap_Sequence-negative-P.js",
        "RegExp/property-escapes/generated/strings/Emoji_Keycap_Sequence-negative-u.js",
        "RegExp/property-escapes/generated/strings/Emoji_Keycap_Sequence.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji-negative-CharacterClass.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji-negative-P.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji-negative-u.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Flag_Sequence-negative-CharacterClass.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Flag_Sequence-negative-P.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Flag_Sequence-negative-u.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Flag_Sequence.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Modifier_Sequence-negative-CharacterClass.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Modifier_Sequence-negative-P.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Modifier_Sequence-negative-u.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Modifier_Sequence.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Tag_Sequence-negative-CharacterClass.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Tag_Sequence-negative-P.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Tag_Sequence-negative-u.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_Tag_Sequence.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_ZWJ_Sequence-negative-CharacterClass.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_ZWJ_Sequence-negative-P.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_ZWJ_Sequence-negative-u.js",
        "RegExp/property-escapes/generated/strings/RGI_Emoji_ZWJ_Sequence.js",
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
        "RegExp/prototype/Symbol.matchAll/isregexp-called-once.js",
        "RegExp/prototype/Symbol.matchAll/isregexp-this-throws.js",
        "RegExp/prototype/Symbol.matchAll/regexpcreate-this-throws.js",
        "RegExp/prototype/Symbol.matchAll/species-constructor-get-constructor-throws.js",
        "RegExp/prototype/Symbol.matchAll/species-constructor-get-species-throws.js",
        "RegExp/prototype/Symbol.matchAll/species-constructor-is-not-object-throws.js",
        "RegExp/prototype/Symbol.matchAll/species-constructor-is-undefined.js",
        "RegExp/prototype/Symbol.matchAll/species-constructor-species-is-not-constructor.js",
        "RegExp/prototype/Symbol.matchAll/species-constructor-species-is-null-or-undefined.js",
        "RegExp/prototype/Symbol.matchAll/species-constructor-species-throws.js",
        "RegExp/prototype/Symbol.matchAll/species-constructor.js",
        "RegExp/prototype/Symbol.matchAll/species-regexp-get-global-throws.js",
        "RegExp/prototype/Symbol.matchAll/species-regexp-get-unicode-throws.js",
        "RegExp/prototype/Symbol.matchAll/string-tostring-throws.js",
        "RegExp/prototype/Symbol.matchAll/string-tostring.js",
        "RegExp/prototype/Symbol.matchAll/this-get-flags-throws.js",
        "RegExp/prototype/Symbol.matchAll/this-get-flags.js",
        "RegExp/prototype/Symbol.matchAll/this-lastindex-cached.js",
        "RegExp/prototype/Symbol.matchAll/this-not-object-throws.js",
        "RegExp/prototype/Symbol.matchAll/this-tolength-lastindex-throws.js",
        "RegExp/prototype/Symbol.matchAll/this-tostring-flags-throws.js",
        "RegExp/prototype/Symbol.matchAll/this-tostring-flags.js",
        "RegExp/prototype/Symbol.replace/arg-1-coerce-err.js",
        "RegExp/prototype/Symbol.replace/arg-1-coerce.js",
        "RegExp/prototype/Symbol.replace/arg-2-coerce-err.js",
        "RegExp/prototype/Symbol.replace/arg-2-coerce.js",
        "RegExp/prototype/Symbol.replace/coerce-global.js",
        "RegExp/prototype/Symbol.replace/coerce-lastindex-err.js",
        "RegExp/prototype/Symbol.replace/coerce-lastindex.js",
        "RegExp/prototype/Symbol.replace/coerce-unicode.js",
        "RegExp/prototype/Symbol.replace/exec-err.js",
        "RegExp/prototype/Symbol.replace/exec-invocation.js",
        "RegExp/prototype/Symbol.replace/flags-tostring-error.js",
        "RegExp/prototype/Symbol.replace/fn-coerce-replacement-err.js",
        "RegExp/prototype/Symbol.replace/fn-coerce-replacement.js",
        "RegExp/prototype/Symbol.replace/fn-err.js",
        "RegExp/prototype/Symbol.replace/fn-invoke-args-empty-result.js",
        "RegExp/prototype/Symbol.replace/fn-invoke-args.js",
        "RegExp/prototype/Symbol.replace/fn-invoke-this-no-strict.js",
        "RegExp/prototype/Symbol.replace/fn-invoke-this-strict.js",
        "RegExp/prototype/Symbol.replace/g-init-lastindex-err.js",
        "RegExp/prototype/Symbol.replace/g-init-lastindex.js",
        "RegExp/prototype/Symbol.replace/g-pos-decrement.js",
        "RegExp/prototype/Symbol.replace/g-pos-increment.js",
        "RegExp/prototype/Symbol.replace/get-exec-err.js",
        "RegExp/prototype/Symbol.replace/get-flags-err.js",
        "RegExp/prototype/Symbol.replace/get-global-err.js",
        "RegExp/prototype/Symbol.replace/get-unicode-error.js",
        "RegExp/prototype/Symbol.replace/match-failure.js",
        "RegExp/prototype/Symbol.replace/named-groups-fn.js",
        "RegExp/prototype/Symbol.replace/named-groups.js",
        "RegExp/prototype/Symbol.replace/poisoned-stdlib.js",
        "RegExp/prototype/Symbol.replace/replace-with-trailing.js",
        "RegExp/prototype/Symbol.replace/replace-without-trailing.js",
        "RegExp/prototype/Symbol.replace/result-coerce-capture-err.js",
        "RegExp/prototype/Symbol.replace/result-coerce-capture.js",
        "RegExp/prototype/Symbol.replace/result-coerce-groups-err.js",
        "RegExp/prototype/Symbol.replace/result-coerce-groups-prop-err.js",
        "RegExp/prototype/Symbol.replace/result-coerce-groups-prop.js",
        "RegExp/prototype/Symbol.replace/result-coerce-groups.js",
        "RegExp/prototype/Symbol.replace/result-coerce-index-err.js",
        "RegExp/prototype/Symbol.replace/result-coerce-index-undefined.js",
        "RegExp/prototype/Symbol.replace/result-coerce-index.js",
        "RegExp/prototype/Symbol.replace/result-coerce-length-err.js",
        "RegExp/prototype/Symbol.replace/result-coerce-length.js",
        "RegExp/prototype/Symbol.replace/result-coerce-matched-err.js",
        "RegExp/prototype/Symbol.replace/result-coerce-matched-global.js",
        "RegExp/prototype/Symbol.replace/result-coerce-matched.js",
        "RegExp/prototype/Symbol.replace/result-get-capture-err.js",
        "RegExp/prototype/Symbol.replace/result-get-groups-err.js",
        "RegExp/prototype/Symbol.replace/result-get-groups-prop-err.js",
        "RegExp/prototype/Symbol.replace/result-get-index-err.js",
        "RegExp/prototype/Symbol.replace/result-get-length-err.js",
        "RegExp/prototype/Symbol.replace/result-get-matched-err.js",
        "RegExp/prototype/Symbol.replace/subst-after.js",
        "RegExp/prototype/Symbol.replace/subst-before.js",
        "RegExp/prototype/Symbol.replace/subst-capture-idx-1.js",
        "RegExp/prototype/Symbol.replace/subst-capture-idx-2.js",
        "RegExp/prototype/Symbol.replace/subst-dollar.js",
        "RegExp/prototype/Symbol.replace/subst-matched.js",
        "RegExp/prototype/Symbol.replace/this-val-non-obj.js",
        "RegExp/prototype/Symbol.replace/u-advance-after-empty.js",
        "RegExp/prototype/Symbol.replace/y-fail-global-return.js",
        "RegExp/prototype/Symbol.replace/y-fail-lastindex-no-write.js",
        "RegExp/prototype/Symbol.replace/y-fail-lastindex.js",
        "RegExp/prototype/Symbol.replace/y-fail-return.js",
        "RegExp/prototype/Symbol.replace/y-init-lastindex.js",
        "RegExp/prototype/Symbol.replace/y-set-lastindex.js",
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
        "RegExp/prototype/Symbol.split/coerce-flags-err.js",
        "RegExp/prototype/Symbol.split/coerce-flags.js",
        "RegExp/prototype/Symbol.split/coerce-limit-err.js",
        "RegExp/prototype/Symbol.split/coerce-limit.js",
        "RegExp/prototype/Symbol.split/coerce-string-err.js",
        "RegExp/prototype/Symbol.split/coerce-string.js",
        "RegExp/prototype/Symbol.split/get-flags-err.js",
        "RegExp/prototype/Symbol.split/last-index-exceeds-str-size.js",
        "RegExp/prototype/Symbol.split/limit-0-bail.js",
        "RegExp/prototype/Symbol.split/species-ctor-ctor-get-err.js",
        "RegExp/prototype/Symbol.split/species-ctor-ctor-non-obj.js",
        "RegExp/prototype/Symbol.split/species-ctor-ctor-undef.js",
        "RegExp/prototype/Symbol.split/species-ctor-err.js",
        "RegExp/prototype/Symbol.split/species-ctor-species-get-err.js",
        "RegExp/prototype/Symbol.split/species-ctor-species-non-ctor.js",
        "RegExp/prototype/Symbol.split/species-ctor-species-undef.js",
        "RegExp/prototype/Symbol.split/species-ctor-y.js",
        "RegExp/prototype/Symbol.split/species-ctor.js",
        "RegExp/prototype/Symbol.split/str-adv-thru-empty-match.js",
        "RegExp/prototype/Symbol.split/str-coerce-lastindex-err.js",
        "RegExp/prototype/Symbol.split/str-coerce-lastindex.js",
        "RegExp/prototype/Symbol.split/str-empty-match-err.js",
        "RegExp/prototype/Symbol.split/str-empty-match.js",
        "RegExp/prototype/Symbol.split/str-empty-no-match.js",
        "RegExp/prototype/Symbol.split/str-get-lastindex-err.js",
        "RegExp/prototype/Symbol.split/str-limit-capturing.js",
        "RegExp/prototype/Symbol.split/str-limit.js",
        "RegExp/prototype/Symbol.split/str-match-err.js",
        "RegExp/prototype/Symbol.split/str-result-coerce-length-err.js",
        "RegExp/prototype/Symbol.split/str-result-coerce-length.js",
        "RegExp/prototype/Symbol.split/str-result-get-capture-err.js",
        "RegExp/prototype/Symbol.split/str-result-get-length-err.js",
        "RegExp/prototype/Symbol.split/str-set-lastindex-err.js",
        "RegExp/prototype/Symbol.split/str-set-lastindex-match.js",
        "RegExp/prototype/Symbol.split/str-set-lastindex-no-match.js",
        "RegExp/prototype/Symbol.split/str-trailing-chars.js",
        "RegExp/prototype/Symbol.split/this-val-non-obj.js",
        "RegExp/prototype/Symbol.split/u-lastindex-adv-thru-failure.js",
        "RegExp/prototype/Symbol.split/u-lastindex-adv-thru-match.js",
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
        "RegExp/unicodeSets/generated/character-class-difference-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-class-difference-character-class.js",
        "RegExp/unicodeSets/generated/character-class-difference-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-class-difference-character.js",
        "RegExp/unicodeSets/generated/character-class-difference-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-class-difference-string-literal.js",
        "RegExp/unicodeSets/generated/character-class-escape-difference-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-class-escape-difference-character-class.js",
        "RegExp/unicodeSets/generated/character-class-escape-difference-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-class-escape-difference-character.js",
        "RegExp/unicodeSets/generated/character-class-escape-difference-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-class-escape-difference-string-literal.js",
        "RegExp/unicodeSets/generated/character-class-escape-intersection-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-class-escape-intersection-character-class.js",
        "RegExp/unicodeSets/generated/character-class-escape-intersection-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-class-escape-intersection-character.js",
        "RegExp/unicodeSets/generated/character-class-escape-intersection-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-class-escape-intersection-string-literal.js",
        "RegExp/unicodeSets/generated/character-class-escape-union-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-class-escape-union-character-class.js",
        "RegExp/unicodeSets/generated/character-class-escape-union-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-class-escape-union-character.js",
        "RegExp/unicodeSets/generated/character-class-escape-union-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-class-escape-union-string-literal.js",
        "RegExp/unicodeSets/generated/character-class-intersection-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-class-intersection-character-class.js",
        "RegExp/unicodeSets/generated/character-class-intersection-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-class-intersection-character.js",
        "RegExp/unicodeSets/generated/character-class-intersection-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-class-intersection-string-literal.js",
        "RegExp/unicodeSets/generated/character-class-union-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-class-union-character-class.js",
        "RegExp/unicodeSets/generated/character-class-union-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-class-union-character.js",
        "RegExp/unicodeSets/generated/character-class-union-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-class-union-string-literal.js",
        "RegExp/unicodeSets/generated/character-difference-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-difference-character-class.js",
        "RegExp/unicodeSets/generated/character-difference-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-difference-character.js",
        "RegExp/unicodeSets/generated/character-difference-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-difference-string-literal.js",
        "RegExp/unicodeSets/generated/character-intersection-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-intersection-character-class.js",
        "RegExp/unicodeSets/generated/character-intersection-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-intersection-character.js",
        "RegExp/unicodeSets/generated/character-intersection-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-intersection-string-literal.js",
        "RegExp/unicodeSets/generated/character-property-escape-difference-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-property-escape-difference-character-class.js",
        "RegExp/unicodeSets/generated/character-property-escape-difference-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-property-escape-difference-character.js",
        "RegExp/unicodeSets/generated/character-property-escape-difference-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-property-escape-difference-string-literal.js",
        "RegExp/unicodeSets/generated/character-property-escape-intersection-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-property-escape-intersection-character-class.js",
        "RegExp/unicodeSets/generated/character-property-escape-intersection-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-property-escape-intersection-character.js",
        "RegExp/unicodeSets/generated/character-property-escape-intersection-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-property-escape-intersection-string-literal.js",
        "RegExp/unicodeSets/generated/character-property-escape-union-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-property-escape-union-character-class.js",
        "RegExp/unicodeSets/generated/character-property-escape-union-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-property-escape-union-character.js",
        "RegExp/unicodeSets/generated/character-property-escape-union-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-property-escape-union-string-literal.js",
        "RegExp/unicodeSets/generated/character-union-character-class-escape.js",
        "RegExp/unicodeSets/generated/character-union-character-class.js",
        "RegExp/unicodeSets/generated/character-union-character-property-escape.js",
        "RegExp/unicodeSets/generated/character-union-character.js",
        "RegExp/unicodeSets/generated/character-union-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/character-union-string-literal.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-difference-character-class-escape.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-difference-character-class.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-difference-character-property-escape.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-difference-character.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-difference-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-difference-string-literal.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-intersection-character-class-escape.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-intersection-character-class.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-intersection-character-property-escape.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-intersection-character.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-intersection-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-intersection-string-literal.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-union-character-class-escape.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-union-character-class.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-union-character-property-escape.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-union-character.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-union-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/property-of-strings-escape-union-string-literal.js",
        "RegExp/unicodeSets/generated/rgi-emoji-13.1.js",
        "RegExp/unicodeSets/generated/rgi-emoji-14.0.js",
        "RegExp/unicodeSets/generated/rgi-emoji-15.0.js",
        "RegExp/unicodeSets/generated/rgi-emoji-15.1.js",
        "RegExp/unicodeSets/generated/rgi-emoji-16.0.js",
        "RegExp/unicodeSets/generated/rgi-emoji-17.0.js",
        "RegExp/unicodeSets/generated/string-literal-difference-character-class-escape.js",
        "RegExp/unicodeSets/generated/string-literal-difference-character-class.js",
        "RegExp/unicodeSets/generated/string-literal-difference-character-property-escape.js",
        "RegExp/unicodeSets/generated/string-literal-difference-character.js",
        "RegExp/unicodeSets/generated/string-literal-difference-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/string-literal-difference-string-literal.js",
        "RegExp/unicodeSets/generated/string-literal-intersection-character-class-escape.js",
        "RegExp/unicodeSets/generated/string-literal-intersection-character-class.js",
        "RegExp/unicodeSets/generated/string-literal-intersection-character-property-escape.js",
        "RegExp/unicodeSets/generated/string-literal-intersection-character.js",
        "RegExp/unicodeSets/generated/string-literal-intersection-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/string-literal-intersection-string-literal.js",
        "RegExp/unicodeSets/generated/string-literal-union-character-class-escape.js",
        "RegExp/unicodeSets/generated/string-literal-union-character-class.js",
        "RegExp/unicodeSets/generated/string-literal-union-character-property-escape.js",
        "RegExp/unicodeSets/generated/string-literal-union-character.js",
        "RegExp/unicodeSets/generated/string-literal-union-property-of-strings-escape.js",
        "RegExp/unicodeSets/generated/string-literal-union-string-literal.js",
        "RegExpStringIteratorPrototype/ancestry.js",
        "RegExpStringIteratorPrototype/next/custom-regexpexec-call-throws.js",
        "RegExpStringIteratorPrototype/next/custom-regexpexec-get-throws.js",
        "RegExpStringIteratorPrototype/next/custom-regexpexec-match-get-0-throws.js",
        "RegExpStringIteratorPrototype/next/custom-regexpexec-match-get-0-tostring-throws.js",
        "RegExpStringIteratorPrototype/next/custom-regexpexec-match-get-0-tostring.js",
        "RegExpStringIteratorPrototype/next/custom-regexpexec-not-callable.js",
        "RegExpStringIteratorPrototype/next/custom-regexpexec.js",
        "RegExpStringIteratorPrototype/next/next-iteration-global.js",
        "RegExpStringIteratorPrototype/next/next-iteration.js",
        "RegExpStringIteratorPrototype/next/next-missing-internal-slots.js",
        "RegExpStringIteratorPrototype/next/regexp-tolength-lastindex-throws.js",
        "RegExpStringIteratorPrototype/next/this-is-not-object-throws.js",
        "Set/prototype/forEach/iterates-values-deleted-then-readded.js",
        "Set/prototype/values/values-iteration-mutable.js",
        "SetIteratorPrototype/next/does-not-have-mapiterator-internal-slots-set.js",
        "SetIteratorPrototype/next/does-not-have-mapiterator-internal-slots.js",
        "SetIteratorPrototype/next/iteration-mutable.js",
        "SetIteratorPrototype/next/iteration.js",
        "SetIteratorPrototype/next/this-not-object-throw-entries.js",
        "SetIteratorPrototype/next/this-not-object-throw-keys.js",
        "SetIteratorPrototype/next/this-not-object-throw-prototype-iterator.js",
        "SetIteratorPrototype/next/this-not-object-throw-values.js",
        "String/fromCodePoint/argument-is-not-integer.js",
        "String/fromCodePoint/number-is-out-of-range.js",
        "String/fromCodePoint/return-string-value.js",
        "String/prototype/at/returns-code-unit.js",
        "String/prototype/at/returns-item-relative-index.js",
        "String/prototype/codePointAt/return-utf16-decode.js",
        "String/prototype/isWellFormed/returns-boolean.js",
        "String/prototype/match/cstm-matcher-on-bigint-primitive.js",
        "String/prototype/match/cstm-matcher-on-boolean-primitive.js",
        "String/prototype/match/cstm-matcher-on-number-primitive.js",
        "String/prototype/match/cstm-matcher-on-string-primitive.js",
        "String/prototype/matchAll/cstm-matchall-on-bigint-primitive.js",
        "String/prototype/matchAll/cstm-matchall-on-boolean-primitive.js",
        "String/prototype/matchAll/cstm-matchall-on-number-primitive.js",
        "String/prototype/matchAll/cstm-matchall-on-string-primitive.js",
        "String/prototype/matchAll/flags-nonglobal-throws.js",
        "String/prototype/matchAll/flags-undefined-throws.js",
        "String/prototype/matchAll/regexp-get-matchAll-throws.js",
        "String/prototype/matchAll/regexp-is-null.js",
        "String/prototype/matchAll/regexp-is-undefined-or-null-invokes-matchAll.js",
        "String/prototype/matchAll/regexp-is-undefined.js",
        "String/prototype/matchAll/regexp-matchAll-invocation.js",
        "String/prototype/matchAll/regexp-matchAll-is-undefined-or-null.js",
        "String/prototype/matchAll/regexp-matchAll-not-callable.js",
        "String/prototype/matchAll/regexp-matchAll-throws.js",
        "String/prototype/matchAll/regexp-prototype-get-matchAll-throws.js",
        "String/prototype/matchAll/regexp-prototype-has-no-matchAll.js",
        "String/prototype/matchAll/regexp-prototype-matchAll-invocation.js",
        "String/prototype/matchAll/regexp-prototype-matchAll-throws.js",
        "String/prototype/matchAll/regexp-prototype-matchAll-v-u-flag.js",
        "String/prototype/matchAll/this-val-non-obj-coercible.js",
        "String/prototype/matchAll/toString-this-val.js",
        "String/prototype/normalize/form-is-not-valid-throws.js",
        "String/prototype/normalize/return-normalized-string-from-coerced-form.js",
        "String/prototype/normalize/return-normalized-string-using-default-parameter.js",
        "String/prototype/normalize/return-normalized-string.js",
        "String/prototype/padStart/fill-string-non-strings.js",
        "String/prototype/repeat/count-is-infinity-throws.js",
        "String/prototype/repeat/repeat-string-n-times.js",
        "String/prototype/replace/cstm-replace-on-bigint-primitive.js",
        "String/prototype/replace/cstm-replace-on-boolean-primitive.js",
        "String/prototype/replace/cstm-replace-on-number-primitive.js",
        "String/prototype/replace/cstm-replace-on-string-primitive.js",
        "String/prototype/replaceAll/cstm-replaceall-on-bigint-primitive.js",
        "String/prototype/replaceAll/cstm-replaceall-on-boolean-primitive.js",
        "String/prototype/replaceAll/cstm-replaceall-on-number-primitive.js",
        "String/prototype/replaceAll/cstm-replaceall-on-string-primitive.js",
        "String/prototype/replaceAll/getSubstitution-0x0024-0x0024.js",
        "String/prototype/replaceAll/getSubstitution-0x0024-0x0026.js",
        "String/prototype/replaceAll/getSubstitution-0x0024-0x0027.js",
        "String/prototype/replaceAll/replaceValue-call-matching-empty.js",
        "String/prototype/replaceAll/searchValue-flags-no-g-throws.js",
        "String/prototype/replaceAll/searchValue-flags-null-undefined-throws.js",
        "String/prototype/search/cstm-search-on-bigint-primitive.js",
        "String/prototype/search/cstm-search-on-boolean-primitive.js",
        "String/prototype/search/cstm-search-on-number-primitive.js",
        "String/prototype/search/cstm-search-on-string-primitive.js",
        "String/prototype/split/cstm-split-is-null.js",
        "String/prototype/split/cstm-split-on-bigint-primitive.js",
        "String/prototype/split/cstm-split-on-boolean-primitive.js",
        "String/prototype/split/cstm-split-on-number-primitive.js",
        "String/prototype/split/cstm-split-on-string-primitive.js",
        "String/prototype/toLowerCase/special_casing_conditional.js",
        "String/prototype/toUpperCase/special_casing.js",
        "String/prototype/toWellFormed/returns-well-formed-string.js",
        "StringIteratorPrototype/ancestry.js",
        "StringIteratorPrototype/next/next-iteration-surrogate-pairs.js",
        "StringIteratorPrototype/next/next-iteration.js",
        "StringIteratorPrototype/next/next-missing-internal-slots.js",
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
    run_suite("built-ins", cases, "BOACAM_BUILTINS_REPORT", 5400)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_intl() -> Result<(), String> {
    let cases = &[
        "Collator/builtin.js",
        "Collator/constructor-options-throwing-getters.js",
        "Collator/default-options-object-prototype.js",
        "Collator/ignore-invalid-unicode-ext-values.js",
        "Collator/instance-proto-and-extensible.js",
        "Collator/legacy-regexp-statics-not-modified.js",
        "Collator/length.js",
        "Collator/missing-unicode-ext-value-defaults-to-true.js",
        "Collator/name.js",
        "Collator/numeric-and-caseFirst.js",
        "Collator/prop-desc.js",
        "Collator/prototype/builtin.js",
        "Collator/prototype/compare/bound-to-collator-instance.js",
        "Collator/prototype/compare/builtin.js",
        "Collator/prototype/compare/canonically-equivalent-strings.js",
        "Collator/prototype/compare/compare-function-builtin.js",
        "Collator/prototype/compare/compare-function-length.js",
        "Collator/prototype/compare/compare-function-name.js",
        "Collator/prototype/compare/compare-function-property-order.js",
        "Collator/prototype/compare/ignorePunctuation.js",
        "Collator/prototype/compare/length.js",
        "Collator/prototype/compare/name.js",
        "Collator/prototype/compare/non-normative-basic.js",
        "Collator/prototype/compare/non-normative-phonebook.js",
        "Collator/prototype/compare/non-normative-sensitivity.js",
        "Collator/prototype/compare/prop-desc.js",
        "Collator/prototype/constructor/prop-desc.js",
        "Collator/prototype/constructor/value.js",
        "Collator/prototype/prop-desc.js",
        "Collator/prototype/resolvedOptions/basic.js",
        "Collator/prototype/resolvedOptions/builtin.js",
        "Collator/prototype/resolvedOptions/ignorePunctuation-default.js",
        "Collator/prototype/resolvedOptions/ignorePunctuation-not-default.js",
        "Collator/prototype/resolvedOptions/length.js",
        "Collator/prototype/resolvedOptions/name.js",
        "Collator/prototype/resolvedOptions/order.js",
        "Collator/prototype/resolvedOptions/prop-desc.js",
        "Collator/prototype/resolvedOptions/resolved-case-first-unicode-extensions-and-options.js",
        "Collator/prototype/resolvedOptions/resolved-collation-unicode-extensions-and-options.js",
        "Collator/prototype/resolvedOptions/resolved-numeric-unicode-extensions-and-options.js",
        "Collator/prototype/this-value-collator-prototype.js",
        "Collator/prototype/this-value-not-collator.js",
        "Collator/prototype/toStringTag/toString-changed-tag.js",
        "Collator/prototype/toStringTag/toString-removed-tag.js",
        "Collator/prototype/toStringTag/toString.js",
        "Collator/prototype/toStringTag/toStringTag.js",
        "Collator/subclassing.js",
        "Collator/supportedLocalesOf/basic.js",
        "Collator/supportedLocalesOf/builtin.js",
        "Collator/supportedLocalesOf/length.js",
        "Collator/supportedLocalesOf/name.js",
        "Collator/supportedLocalesOf/prop-desc.js",
        "Collator/supportedLocalesOf/taint-Object-prototype.js",
        "Collator/taint-Object-prototype.js",
        "Collator/test-option-ignorePunctuation.js",
        "Collator/test-option-localeMatcher.js",
        "Collator/test-option-numeric-and-caseFirst.js",
        "Collator/test-option-sensitivity.js",
        "Collator/test-option-usage.js",
        "Collator/this-value-ignored.js",
        "Collator/unicode-ext-seq-in-private-tag.js",
        "Collator/unicode-ext-seq-with-attribute.js",
        "Collator/unicode-ext-value-collation.js",
        "Collator/usage-de.js",
        "Date/prototype/returns-same-results-as-DateTimeFormat.js",
        "Date/prototype/taint-Intl-DateTimeFormat.js",
        "Date/prototype/this-value-invalid-date.js",
        "Date/prototype/this-value-non-date.js",
        "Date/prototype/throws-same-exceptions-as-DateTimeFormat.js",
        "Date/prototype/toLocaleDateString/builtin.js",
        "Date/prototype/toLocaleDateString/length.js",
        "Date/prototype/toLocaleString/builtin.js",
        "Date/prototype/toLocaleString/default-options-object-prototype.js",
        "Date/prototype/toLocaleString/length.js",
        "Date/prototype/toLocaleTimeString/builtin.js",
        "Date/prototype/toLocaleTimeString/length.js",
        "DateTimeFormat/builtin.js",
        "DateTimeFormat/canonicalize-calendar.js",
        "DateTimeFormat/canonicalize-timezone.js",
        "DateTimeFormat/canonicalize-utc-timezone.js",
        "DateTimeFormat/casing-numbering-system-calendar-options.js",
        "DateTimeFormat/constructor-calendar-numberingSystem-order.js",
        "DateTimeFormat/constructor-default-value.js",
        "DateTimeFormat/constructor-invalid-offset-timezone.js",
        "DateTimeFormat/constructor-no-instanceof.js",
        "DateTimeFormat/constructor-options-calendar-invalid.js",
        "DateTimeFormat/constructor-options-calendar-islamic-fallback.js",
        "DateTimeFormat/constructor-options-dateStyle-invalid.js",
        "DateTimeFormat/constructor-options-dateStyle-valid.js",
        "DateTimeFormat/constructor-options-dayPeriod-invalid.js",
        "DateTimeFormat/constructor-options-dayPeriod-valid.js",
        "DateTimeFormat/constructor-options-fractionalSecondDigits-invalid.js",
        "DateTimeFormat/constructor-options-fractionalSecondDigits-valid.js",
        "DateTimeFormat/constructor-options-invalid-explicit-components.js",
        "DateTimeFormat/constructor-options-numberingSystem-invalid.js",
        "DateTimeFormat/constructor-options-style-conflict.js",
        "DateTimeFormat/constructor-options-throwing-getters.js",
        "DateTimeFormat/constructor-options-timeStyle-invalid.js",
        "DateTimeFormat/constructor-options-timeStyle-valid.js",
        "DateTimeFormat/constructor-options-timeZoneName-invalid.js",
        "DateTimeFormat/constructor-options-timeZoneName-valid.js",
        "DateTimeFormat/constructor-options-toobject.js",
        "DateTimeFormat/date-time-options.js",
        "DateTimeFormat/default-options-object-prototype.js",
        "DateTimeFormat/ignore-invalid-unicode-ext-values.js",
        "DateTimeFormat/instance-proto-and-extensible.js",
        "DateTimeFormat/intl-legacy-constructed-symbol-on-unwrap.js",
        "DateTimeFormat/intl-legacy-constructed-symbol-property.js",
        "DateTimeFormat/intl-legacy-constructed-symbol.js",
        "DateTimeFormat/legacy-regexp-statics-not-modified.js",
        "DateTimeFormat/length.js",
        "DateTimeFormat/name.js",
        "DateTimeFormat/numbering-system-calendar-options.js",
        "DateTimeFormat/offset-timezone-no-unicode-minus-sign.js",
        "DateTimeFormat/prop-desc.js",
        "DateTimeFormat/prototype/builtin.js",
        "DateTimeFormat/prototype/constructor/prop-desc.js",
        "DateTimeFormat/prototype/constructor/value.js",
        "DateTimeFormat/prototype/format/bound-to-datetimeformat-instance.js",
        "DateTimeFormat/prototype/format/builtin.js",
        "DateTimeFormat/prototype/format/date-constructor-not-called.js",
        "DateTimeFormat/prototype/format/dayPeriod-long-en.js",
        "DateTimeFormat/prototype/format/dayPeriod-narrow-en.js",
        "DateTimeFormat/prototype/format/dayPeriod-short-en.js",
        "DateTimeFormat/prototype/format/exotic-options.js",
        "DateTimeFormat/prototype/format/format-function-builtin.js",
        "DateTimeFormat/prototype/format/format-function-length.js",
        "DateTimeFormat/prototype/format/format-function-name.js",
        "DateTimeFormat/prototype/format/format-function-property-order.js",
        "DateTimeFormat/prototype/format/fractionalSecondDigits.js",
        "DateTimeFormat/prototype/format/german-weekday-no-year.js",
        "DateTimeFormat/prototype/format/length.js",
        "DateTimeFormat/prototype/format/name.js",
        "DateTimeFormat/prototype/format/no-instanceof.js",
        "DateTimeFormat/prototype/format/numbering-system.js",
        "DateTimeFormat/prototype/format/offset-timezone-gmt-same.js",
        "DateTimeFormat/prototype/format/proleptic-gregorian-calendar.js",
        "DateTimeFormat/prototype/format/prop-desc.js",
        "DateTimeFormat/prototype/format/related-year-zh.js",
        "DateTimeFormat/prototype/format/taint-Object-prototype.js",
        "DateTimeFormat/prototype/format/throws-value-non-finite.js",
        "DateTimeFormat/prototype/format/time-clip-near-time-boundaries.js",
        "DateTimeFormat/prototype/format/time-clip-to-integer.js",
        "DateTimeFormat/prototype/format/timedatestyle-en.js",
        "DateTimeFormat/prototype/formatRange/argument-date-string.js",
        "DateTimeFormat/prototype/formatRange/argument-near-time-boundaries.js",
        "DateTimeFormat/prototype/formatRange/argument-to-integer.js",
        "DateTimeFormat/prototype/formatRange/argument-tonumber-throws.js",
        "DateTimeFormat/prototype/formatRange/builtin.js",
        "DateTimeFormat/prototype/formatRange/date-is-infinity-throws.js",
        "DateTimeFormat/prototype/formatRange/date-is-nan-throws.js",
        "DateTimeFormat/prototype/formatRange/date-same-returns-single-date.js",
        "DateTimeFormat/prototype/formatRange/date-undefined-throws.js",
        "DateTimeFormat/prototype/formatRange/date-x-greater-than-y-not-throws.js",
        "DateTimeFormat/prototype/formatRange/en-US.js",
        "DateTimeFormat/prototype/formatRange/fractionalSecondDigits.js",
        "DateTimeFormat/prototype/formatRange/length.js",
        "DateTimeFormat/prototype/formatRange/name.js",
        "DateTimeFormat/prototype/formatRange/prop-desc.js",
        "DateTimeFormat/prototype/formatRange/this-bad-object.js",
        "DateTimeFormat/prototype/formatRange/this-is-not-object-throws.js",
        "DateTimeFormat/prototype/formatRangeToParts/argument-date-string.js",
        "DateTimeFormat/prototype/formatRangeToParts/argument-near-time-boundaries.js",
        "DateTimeFormat/prototype/formatRangeToParts/argument-tonumber-throws.js",
        "DateTimeFormat/prototype/formatRangeToParts/builtin.js",
        "DateTimeFormat/prototype/formatRangeToParts/chinese-calendar-dates.js",
        "DateTimeFormat/prototype/formatRangeToParts/dangi-calendar-dates.js",
        "DateTimeFormat/prototype/formatRangeToParts/date-is-infinity-throws.js",
        "DateTimeFormat/prototype/formatRangeToParts/date-is-nan-throws.js",
        "DateTimeFormat/prototype/formatRangeToParts/date-undefined-throws.js",
        "DateTimeFormat/prototype/formatRangeToParts/date-x-greater-than-y-not-throws.js",
        "DateTimeFormat/prototype/formatRangeToParts/length.js",
        "DateTimeFormat/prototype/formatRangeToParts/name.js",
        "DateTimeFormat/prototype/formatRangeToParts/pattern-on-calendar.js",
        "DateTimeFormat/prototype/formatRangeToParts/prop-desc.js",
        "DateTimeFormat/prototype/formatRangeToParts/this-bad-object.js",
        "DateTimeFormat/prototype/formatRangeToParts/this-is-not-object-throws.js",
        "DateTimeFormat/prototype/formatToParts/chinese-calendar-dates.js",
        "DateTimeFormat/prototype/formatToParts/date-constructor-not-called.js",
        "DateTimeFormat/prototype/formatToParts/date-is-infinity-throws.js",
        "DateTimeFormat/prototype/formatToParts/date-is-nan-throws.js",
        "DateTimeFormat/prototype/formatToParts/dayPeriod-long-en.js",
        "DateTimeFormat/prototype/formatToParts/dayPeriod-narrow-en.js",
        "DateTimeFormat/prototype/formatToParts/dayPeriod-short-en.js",
        "DateTimeFormat/prototype/formatToParts/era.js",
        "DateTimeFormat/prototype/formatToParts/formatToParts.js",
        "DateTimeFormat/prototype/formatToParts/fractionalSecondDigits.js",
        "DateTimeFormat/prototype/formatToParts/length.js",
        "DateTimeFormat/prototype/formatToParts/lunisolar-leap-months.js",
        "DateTimeFormat/prototype/formatToParts/main.js",
        "DateTimeFormat/prototype/formatToParts/name.js",
        "DateTimeFormat/prototype/formatToParts/offset-timezone-correct.js",
        "DateTimeFormat/prototype/formatToParts/pattern-on-calendar.js",
        "DateTimeFormat/prototype/formatToParts/related-year-zh.js",
        "DateTimeFormat/prototype/formatToParts/related-year.js",
        "DateTimeFormat/prototype/formatToParts/return-abrupt-tonumber-date.js",
        "DateTimeFormat/prototype/formatToParts/this-has-not-internal-throws.js",
        "DateTimeFormat/prototype/formatToParts/this-is-not-object-throws.js",
        "DateTimeFormat/prototype/formatToParts/time-clip-near-time-boundaries.js",
        "DateTimeFormat/prototype/formatToParts/time-clip-to-integer.js",
        "DateTimeFormat/prototype/prop-desc.js",
        "DateTimeFormat/prototype/resolvedOptions/basic.js",
        "DateTimeFormat/prototype/resolvedOptions/builtin.js",
        "DateTimeFormat/prototype/resolvedOptions/calendar.js",
        "DateTimeFormat/prototype/resolvedOptions/hourCycle-dateStyle.js",
        "DateTimeFormat/prototype/resolvedOptions/hourCycle-default.js",
        "DateTimeFormat/prototype/resolvedOptions/hourCycle-timeStyle.js",
        "DateTimeFormat/prototype/resolvedOptions/hourCycle.js",
        "DateTimeFormat/prototype/resolvedOptions/length.js",
        "DateTimeFormat/prototype/resolvedOptions/name.js",
        "DateTimeFormat/prototype/resolvedOptions/no-instanceof.js",
        "DateTimeFormat/prototype/resolvedOptions/offset-timezone-basic.js",
        "DateTimeFormat/prototype/resolvedOptions/offset-timezone-change.js",
        "DateTimeFormat/prototype/resolvedOptions/order-dayPeriod.js",
        "DateTimeFormat/prototype/resolvedOptions/order-fractionalSecondDigits.js",
        "DateTimeFormat/prototype/resolvedOptions/order-style.js",
        "DateTimeFormat/prototype/resolvedOptions/order.js",
        "DateTimeFormat/prototype/resolvedOptions/prop-desc.js",
        "DateTimeFormat/prototype/resolvedOptions/resolved-calendar-unicode-extensions-and-options.js",
        "DateTimeFormat/prototype/resolvedOptions/resolved-hour-cycle-unicode-extensions-and-options.js",
        "DateTimeFormat/prototype/resolvedOptions/resolved-locale-with-hc-unicode.js",
        "DateTimeFormat/prototype/resolvedOptions/resolved-numbering-system-unicode-extensions-and-options.js",
        "DateTimeFormat/prototype/this-value-datetimeformat-prototype.js",
        "DateTimeFormat/prototype/this-value-not-datetimeformat.js",
        "DateTimeFormat/prototype/toStringTag/toString-changed-tag.js",
        "DateTimeFormat/prototype/toStringTag/toString-removed-tag.js",
        "DateTimeFormat/prototype/toStringTag/toString.js",
        "DateTimeFormat/prototype/toStringTag/toStringTag.js",
        "DateTimeFormat/required-date-time-formats.js",
        "DateTimeFormat/subclassing.js",
        "DateTimeFormat/supportedLocalesOf/basic.js",
        "DateTimeFormat/supportedLocalesOf/builtin.js",
        "DateTimeFormat/supportedLocalesOf/length.js",
        "DateTimeFormat/supportedLocalesOf/name.js",
        "DateTimeFormat/supportedLocalesOf/prop-desc.js",
        "DateTimeFormat/supportedLocalesOf/taint-Object-prototype.js",
        "DateTimeFormat/taint-Object-prototype-date-time-components.js",
        "DateTimeFormat/taint-Object-prototype-dayPeriod.js",
        "DateTimeFormat/taint-Object-prototype-fractionalSecondDigits.js",
        "DateTimeFormat/taint-Object-prototype.js",
        "DateTimeFormat/test-option-date-time-components.js",
        "DateTimeFormat/test-option-formatMatcher.js",
        "DateTimeFormat/test-option-hour12.js",
        "DateTimeFormat/test-option-localeMatcher.js",
        "DateTimeFormat/this-value-ignored.js",
        "DateTimeFormat/timezone-case-insensitive.js",
        "DateTimeFormat/timezone-invalid.js",
        "DateTimeFormat/timezone-legacy-non-iana.js",
        "DateTimeFormat/timezone-not-canonicalized.js",
        "DateTimeFormat/timezone-utc.js",
        "DisplayNames/ctor-custom-get-prototype-poison-throws.js",
        "DisplayNames/ctor-custom-prototype.js",
        "DisplayNames/ctor-default-prototype.js",
        "DisplayNames/instance-extensible.js",
        "DisplayNames/length.js",
        "DisplayNames/locales-invalid-throws.js",
        "DisplayNames/locales-length-poison-throws.js",
        "DisplayNames/locales-length-tolength-throws.js",
        "DisplayNames/locales-symbol-length.js",
        "DisplayNames/name.js",
        "DisplayNames/options-fallback-abrupt-throws.js",
        "DisplayNames/options-fallback-invalid-throws.js",
        "DisplayNames/options-fallback-toString-abrupt-throws.js",
        "DisplayNames/options-fallback-valid.js",
        "DisplayNames/options-getoptionsobject.js",
        "DisplayNames/options-languagedisplay-abrupt-throws.js",
        "DisplayNames/options-languagedisplay-invalid-throws.js",
        "DisplayNames/options-languagedisplay-toString-abrupt-throws.js",
        "DisplayNames/options-languagedisplay-valid.js",
        "DisplayNames/options-localeMatcher-abrupt-throws.js",
        "DisplayNames/options-localeMatcher-invalid-throws.js",
        "DisplayNames/options-localeMatcher-toString-abrupt-throws.js",
        "DisplayNames/options-localeMatcher-valid.js",
        "DisplayNames/options-null-throws.js",
        "DisplayNames/options-random-properties-unchecked.js",
        "DisplayNames/options-style-abrupt-throws.js",
        "DisplayNames/options-style-invalid-throws.js",
        "DisplayNames/options-style-toString-abrupt-throws.js",
        "DisplayNames/options-style-valid.js",
        "DisplayNames/options-type-abrupt-throws.js",
        "DisplayNames/options-type-invalid-throws.js",
        "DisplayNames/options-type-toString-abrupt-throws.js",
        "DisplayNames/options-type-valid.js",
        "DisplayNames/prop-desc.js",
        "DisplayNames/proto.js",
        "DisplayNames/prototype/Symbol.toStringTag.js",
        "DisplayNames/prototype/of/type-calendar-invalid.js",
        "DisplayNames/prototype/of/type-calendar-valid.js",
        "DisplayNames/prototype/of/type-datetimefield-invalid.js",
        "DisplayNames/prototype/of/type-datetimefield-valid.js",
        "DisplayNames/prototype/of/type-language-invalid.js",
        "DisplayNames/prototype/of/type-language-valid.js",
        "DisplayNames/prototype/of/type-region-invalid.js",
        "DisplayNames/prototype/prop-desc.js",
        "DisplayNames/prototype/resolvedOptions/default-option-values.js",
        "DisplayNames/prototype/resolvedOptions/length.js",
        "DisplayNames/prototype/resolvedOptions/name.js",
        "DisplayNames/prototype/resolvedOptions/option-fallback.js",
        "DisplayNames/prototype/resolvedOptions/option-languagedisplay.js",
        "DisplayNames/prototype/resolvedOptions/option-style.js",
        "DisplayNames/prototype/resolvedOptions/option-type.js",
        "DisplayNames/prototype/resolvedOptions/prop-desc.js",
        "DisplayNames/prototype/resolvedOptions/return-object.js",
        "DisplayNames/prototype/resolvedOptions/this-not-object-throws.js",
        "DisplayNames/prototype/resolvedOptions/this-object-lacks-internal-throws.js",
        "DisplayNames/undefined-newtarget-throws.js",
        "DurationFormat/constructor-locales-invalid.js",
        "DurationFormat/constructor-locales-valid.js",
        "DurationFormat/constructor-options-defaults.js",
        "DurationFormat/constructor-options-fractionalDigits-invalid.js",
        "DurationFormat/constructor-options-fractionalDigits-valid.js",
        "DurationFormat/constructor-options-invalid.js",
        "DurationFormat/constructor-options-localeMatcher-invalid.js",
        "DurationFormat/constructor-options-localeMatcher-valid.js",
        "DurationFormat/constructor-options-numberingSystem-invalid.js",
        "DurationFormat/constructor-options-numberingSystem-valid.js",
        "DurationFormat/constructor-options-style-conflict.js",
        "DurationFormat/constructor-options-style-invalid.js",
        "DurationFormat/constructor-options-style-valid.js",
        "DurationFormat/constructor-unit-style-defaults.js",
        "DurationFormat/extensibility.js",
        "DurationFormat/length.js",
        "DurationFormat/name.js",
        "DurationFormat/newtarget-undefined.js",
        "DurationFormat/prop-desc.js",
        "DurationFormat/prototype.js",
        "DurationFormat/prototype/constructor/prop-desc.js",
        "DurationFormat/prototype/constructor/value.js",
        "DurationFormat/prototype/format/branding.js",
        "DurationFormat/prototype/format/digital-style-with-hours-display-auto-with-zero-hour.js",
        "DurationFormat/prototype/format/duration-out-of-range-1.js",
        "DurationFormat/prototype/format/duration-out-of-range-2.js",
        "DurationFormat/prototype/format/duration-out-of-range-3.js",
        "DurationFormat/prototype/format/duration-out-of-range-4.js",
        "DurationFormat/prototype/format/fractions-of-subsecond-units-en.js",
        "DurationFormat/prototype/format/invalid-arguments-throws.js",
        "DurationFormat/prototype/format/invalid-negative-duration-throws.js",
        "DurationFormat/prototype/format/length.js",
        "DurationFormat/prototype/format/mixed-non-numeric-styles-es.js",
        "DurationFormat/prototype/format/mixed-short-and-numeric.js",
        "DurationFormat/prototype/format/name.js",
        "DurationFormat/prototype/format/negative-duration-style-default-en.js",
        "DurationFormat/prototype/format/negative-duration-style-short-en.js",
        "DurationFormat/prototype/format/negative-duration-with-leading-zero-style-default-en.js",
        "DurationFormat/prototype/format/negative-duration-with-leading-zero-style-digital-en.js",
        "DurationFormat/prototype/format/negative-duration-with-leading-zero-style-long-en.js",
        "DurationFormat/prototype/format/negative-duration-with-leading-zero-style-narrow-en.js",
        "DurationFormat/prototype/format/negative-duration-with-leading-zero-style-short-en.js",
        "DurationFormat/prototype/format/negative-durationstyle-digital-en.js",
        "DurationFormat/prototype/format/negative-durationstyle-long-en.js",
        "DurationFormat/prototype/format/negative-durationstyle-narrow-en.js",
        "DurationFormat/prototype/format/negative-zero.js",
        "DurationFormat/prototype/format/not-a-constructor.js",
        "DurationFormat/prototype/format/numeric-hour-with-zero-minutes-and-non-zero-seconds-with-auto-display-and-zero-fractional.js",
        "DurationFormat/prototype/format/numeric-hour-with-zero-minutes-and-non-zero-seconds-with-auto-display.js",
        "DurationFormat/prototype/format/numeric-hour-with-zero-minutes-and-non-zero-seconds.js",
        "DurationFormat/prototype/format/precision-exact-mathematical-values.js",
        "DurationFormat/prototype/format/prop-desc.js",
        "DurationFormat/prototype/format/rounding-mode-trunc-for-seconds.js",
        "DurationFormat/prototype/format/style-default-en.js",
        "DurationFormat/prototype/format/style-digital-en.js",
        "DurationFormat/prototype/format/style-digital-fractionalDigits-en.js",
        "DurationFormat/prototype/format/style-digital-fractionalDigits-undefined-en.js",
        "DurationFormat/prototype/format/style-digital-large-hms-values.js",
        "DurationFormat/prototype/format/style-digital-largenumber-en.js",
        "DurationFormat/prototype/format/style-long-en.js",
        "DurationFormat/prototype/format/style-narrow-en.js",
        "DurationFormat/prototype/format/style-short-en.js",
        "DurationFormat/prototype/format/temporal-duration-string-arg.js",
        "DurationFormat/prototype/format/throw-invoked-as-func.js",
        "DurationFormat/prototype/formatToParts/branding.js",
        "DurationFormat/prototype/formatToParts/invalid-arguments-throws.js",
        "DurationFormat/prototype/formatToParts/invalid-negative-duration-throws.js",
        "DurationFormat/prototype/formatToParts/length.js",
        "DurationFormat/prototype/formatToParts/name.js",
        "DurationFormat/prototype/formatToParts/negative-duration-formatToParts-style-default-en.js",
        "DurationFormat/prototype/formatToParts/negative-duration-formatToParts-style-digital-en.js",
        "DurationFormat/prototype/formatToParts/negative-duration-formatToParts-style-long-en.js",
        "DurationFormat/prototype/formatToParts/negative-duration-formatToParts-style-narrow-en.js",
        "DurationFormat/prototype/formatToParts/negative-duration-formatToParts-style-short-en.js",
        "DurationFormat/prototype/formatToParts/negative-duration-with-leading-zero-style-default-en.js",
        "DurationFormat/prototype/formatToParts/negative-duration-with-leading-zero-style-digital-en.js",
        "DurationFormat/prototype/formatToParts/negative-duration-with-leading-zero-style-long-en.js",
        "DurationFormat/prototype/formatToParts/negative-duration-with-leading-zero-style-narrow-en.js",
        "DurationFormat/prototype/formatToParts/negative-duration-with-leading-zero-style-short-en.js",
        "DurationFormat/prototype/formatToParts/not-a-constructor.js",
        "DurationFormat/prototype/formatToParts/prop-desc.js",
        "DurationFormat/prototype/formatToParts/temporal-duration-string-arg.js",
        "DurationFormat/prototype/formatToParts/throw-invoked-as-func.js",
        "DurationFormat/prototype/prototype_attributes.js",
        "DurationFormat/prototype/resolvedOptions/length.js",
        "DurationFormat/prototype/resolvedOptions/name.js",
        "DurationFormat/prototype/resolvedOptions/prop-desc.js",
        "DurationFormat/prototype/resolvedOptions/resolved-numbering-system-unicode-extensions-and-options.js",
        "DurationFormat/prototype/resolvedOptions/return-keys-order-default.js",
        "DurationFormat/prototype/resolvedOptions/throw-invoked-as-func.js",
        "DurationFormat/prototype/toStringTag/toString.js",
        "DurationFormat/prototype/toStringTag/toStringTag.js",
        "DurationFormat/supportedLocalesOf/basic.js",
        "DurationFormat/supportedLocalesOf/branding.js",
        "DurationFormat/supportedLocalesOf/length.js",
        "DurationFormat/supportedLocalesOf/locales-empty.js",
        "DurationFormat/supportedLocalesOf/locales-invalid.js",
        "DurationFormat/supportedLocalesOf/locales-specific.js",
        "DurationFormat/supportedLocalesOf/name.js",
        "DurationFormat/supportedLocalesOf/prop-desc.js",
        "FallbackSymbol/description.js",
        "Intl/builtin.js",
        "Intl/getCanonicalLocales/Locale-object.js",
        "Intl/getCanonicalLocales/canonicalized-tags.js",
        "Intl/getCanonicalLocales/canonicalized-unicode-ext-seq.js",
        "Intl/getCanonicalLocales/complex-language-subtag-replacement.js",
        "Intl/getCanonicalLocales/complex-region-subtag-replacement.js",
        "Intl/getCanonicalLocales/descriptor.js",
        "Intl/getCanonicalLocales/duplicates.js",
        "Intl/getCanonicalLocales/elements-not-reordered.js",
        "Intl/getCanonicalLocales/error-cases.js",
        "Intl/getCanonicalLocales/get-locale.js",
        "Intl/getCanonicalLocales/getCanonicalLocales.js",
        "Intl/getCanonicalLocales/grandfathered.js",
        "Intl/getCanonicalLocales/has-property.js",
        "Intl/getCanonicalLocales/invalid-tags.js",
        "Intl/getCanonicalLocales/length.js",
        "Intl/getCanonicalLocales/locales-is-not-a-string.js",
        "Intl/getCanonicalLocales/main.js",
        "Intl/getCanonicalLocales/name.js",
        "Intl/getCanonicalLocales/non-iana-canon.js",
        "Intl/getCanonicalLocales/overriden-arg-length.js",
        "Intl/getCanonicalLocales/overriden-push.js",
        "Intl/getCanonicalLocales/preferred-grandfathered.js",
        "Intl/getCanonicalLocales/preferred-variant.js",
        "Intl/getCanonicalLocales/returned-object-is-an-array.js",
        "Intl/getCanonicalLocales/returned-object-is-mutable.js",
        "Intl/getCanonicalLocales/to-string.js",
        "Intl/getCanonicalLocales/transformed-ext-canonical.js",
        "Intl/getCanonicalLocales/transformed-ext-invalid.js",
        "Intl/getCanonicalLocales/transformed-ext-valid.js",
        "Intl/getCanonicalLocales/unicode-ext-canonicalize-calendar.js",
        "Intl/getCanonicalLocales/unicode-ext-canonicalize-col-strength.js",
        "Intl/getCanonicalLocales/unicode-ext-canonicalize-measurement-system.js",
        "Intl/getCanonicalLocales/unicode-ext-canonicalize-region.js",
        "Intl/getCanonicalLocales/unicode-ext-canonicalize-subdivision.js",
        "Intl/getCanonicalLocales/unicode-ext-canonicalize-timezone.js",
        "Intl/getCanonicalLocales/unicode-ext-canonicalize-yes-to-true.js",
        "Intl/getCanonicalLocales/unicode-ext-key-with-digit.js",
        "Intl/getCanonicalLocales/weird-cases.js",
        "Intl/supportedValuesOf/builtin.js",
        "Intl/supportedValuesOf/calendars-accepted-by-DateTimeFormat.js",
        "Intl/supportedValuesOf/calendars-accepted-by-DisplayNames.js",
        "Intl/supportedValuesOf/calendars-required-by-intl-era-monthcode.js",
        "Intl/supportedValuesOf/calendars.js",
        "Intl/supportedValuesOf/coerced-to-string.js",
        "Intl/supportedValuesOf/collations-accepted-by-Collator.js",
        "Intl/supportedValuesOf/collations.js",
        "Intl/supportedValuesOf/currencies-accepted-by-DisplayNames.js",
        "Intl/supportedValuesOf/currencies-accepted-by-NumberFormat.js",
        "Intl/supportedValuesOf/currencies.js",
        "Intl/supportedValuesOf/invalid-key.js",
        "Intl/supportedValuesOf/length.js",
        "Intl/supportedValuesOf/name.js",
        "Intl/supportedValuesOf/numberingSystems-accepted-by-DateTimeFormat.js",
        "Intl/supportedValuesOf/numberingSystems-accepted-by-NumberFormat.js",
        "Intl/supportedValuesOf/numberingSystems-accepted-by-RelativeTimeFormat.js",
        "Intl/supportedValuesOf/numberingSystems-with-simple-digit-mappings.js",
        "Intl/supportedValuesOf/numberingSystems.js",
        "Intl/supportedValuesOf/prop-desc.js",
        "Intl/supportedValuesOf/timeZones-accepted-by-DateTimeFormat.js",
        "Intl/supportedValuesOf/timeZones-include-non-continental.js",
        "Intl/supportedValuesOf/timeZones.js",
        "Intl/supportedValuesOf/units-accepted-by-NumberFormat.js",
        "Intl/supportedValuesOf/units.js",
        "Intl/toStringTag/toString.js",
        "Intl/toStringTag/toStringTag.js",
        "ListFormat/constructor/constructor/locales-invalid.js",
        "ListFormat/constructor/constructor/locales-valid.js",
        "ListFormat/constructor/constructor/newtarget-undefined.js",
        "ListFormat/constructor/constructor/options-getoptionsobject.js",
        "ListFormat/constructor/constructor/options-invalid.js",
        "ListFormat/constructor/constructor/options-localeMatcher-invalid.js",
        "ListFormat/constructor/constructor/options-order.js",
        "ListFormat/constructor/constructor/options-style-invalid.js",
        "ListFormat/constructor/constructor/options-style-valid.js",
        "ListFormat/constructor/constructor/options-throwing-getters.js",
        "ListFormat/constructor/constructor/options-type-invalid.js",
        "ListFormat/constructor/constructor/options-type-valid.js",
        "ListFormat/constructor/constructor/options-undefined.js",
        "ListFormat/constructor/constructor/subclassing.js",
        "ListFormat/constructor/length.js",
        "ListFormat/constructor/name.js",
        "ListFormat/constructor/prop-desc.js",
        "ListFormat/constructor/prototype.js",
        "ListFormat/constructor/supportedLocalesOf/basic.js",
        "ListFormat/constructor/supportedLocalesOf/branding.js",
        "ListFormat/constructor/supportedLocalesOf/length.js",
        "ListFormat/constructor/supportedLocalesOf/locales-invalid.js",
        "ListFormat/constructor/supportedLocalesOf/name.js",
        "ListFormat/constructor/supportedLocalesOf/options-localeMatcher-invalid.js",
        "ListFormat/constructor/supportedLocalesOf/options-null.js",
        "ListFormat/constructor/supportedLocalesOf/options-toobject.js",
        "ListFormat/constructor/supportedLocalesOf/options-undefined.js",
        "ListFormat/constructor/supportedLocalesOf/prop-desc.js",
        "ListFormat/constructor/supportedLocalesOf/result-type.js",
        "ListFormat/instance/extensibility.js",
        "ListFormat/instance/prototype.js",
        "ListFormat/prototype/constructor/prop-desc.js",
        "ListFormat/prototype/format/branding.js",
        "ListFormat/prototype/format/en-us-default.js",
        "ListFormat/prototype/format/en-us-disjunction.js",
        "ListFormat/prototype/format/en-us-narrow.js",
        "ListFormat/prototype/format/en-us-short.js",
        "ListFormat/prototype/format/en-us-unit.js",
        "ListFormat/prototype/format/es-es-long.js",
        "ListFormat/prototype/format/es-es-narrow.js",
        "ListFormat/prototype/format/es-es-short.js",
        "ListFormat/prototype/format/iterable-getiterator-throw.js",
        "ListFormat/prototype/format/iterable-invalid.js",
        "ListFormat/prototype/format/iterable-iteratorclose.js",
        "ListFormat/prototype/format/iterable-iteratorstep-throw.js",
        "ListFormat/prototype/format/iterable-iteratorvalue-throw.js",
        "ListFormat/prototype/format/iterable-undefined.js",
        "ListFormat/prototype/format/iterable.js",
        "ListFormat/prototype/format/length.js",
        "ListFormat/prototype/format/name.js",
        "ListFormat/prototype/format/prop-desc.js",
        "ListFormat/prototype/formatToParts/branding.js",
        "ListFormat/prototype/formatToParts/en-us-default.js",
        "ListFormat/prototype/formatToParts/en-us-disjunction.js",
        "ListFormat/prototype/formatToParts/en-us-narrow.js",
        "ListFormat/prototype/formatToParts/en-us-short.js",
        "ListFormat/prototype/formatToParts/en-us-unit.js",
        "ListFormat/prototype/formatToParts/es-es-long.js",
        "ListFormat/prototype/formatToParts/es-es-narrow.js",
        "ListFormat/prototype/formatToParts/es-es-short.js",
        "ListFormat/prototype/formatToParts/iterable-getiterator-throw.js",
        "ListFormat/prototype/formatToParts/iterable-invalid.js",
        "ListFormat/prototype/formatToParts/iterable-iteratorclose.js",
        "ListFormat/prototype/formatToParts/iterable-iteratorstep-throw.js",
        "ListFormat/prototype/formatToParts/iterable-iteratorvalue-throw.js",
        "ListFormat/prototype/formatToParts/iterable-undefined.js",
        "ListFormat/prototype/formatToParts/iterable.js",
        "ListFormat/prototype/formatToParts/length.js",
        "ListFormat/prototype/formatToParts/name.js",
        "ListFormat/prototype/formatToParts/prop-desc.js",
        "ListFormat/prototype/prop-desc.js",
        "ListFormat/prototype/resolvedOptions/branding.js",
        "ListFormat/prototype/resolvedOptions/caching.js",
        "ListFormat/prototype/resolvedOptions/length.js",
        "ListFormat/prototype/resolvedOptions/name.js",
        "ListFormat/prototype/resolvedOptions/order.js",
        "ListFormat/prototype/resolvedOptions/prop-desc.js",
        "ListFormat/prototype/resolvedOptions/type.js",
        "ListFormat/prototype/toStringTag/toString.js",
        "ListFormat/prototype/toStringTag/toStringTag.js",
        "Locale/canonicalize-locale-list-take-locale.js",
        "Locale/constructor-apply-options-canonicalizes-twice.js",
        "Locale/constructor-getter-order.js",
        "Locale/constructor-locale-object.js",
        "Locale/constructor-newtarget-undefined.js",
        "Locale/constructor-non-iana-canon.js",
        "Locale/constructor-options-calendar-invalid.js",
        "Locale/constructor-options-calendar-valid.js",
        "Locale/constructor-options-canonicalized.js",
        "Locale/constructor-options-casefirst-invalid.js",
        "Locale/constructor-options-casefirst-valid.js",
        "Locale/constructor-options-collation-invalid.js",
        "Locale/constructor-options-collation-valid.js",
        "Locale/constructor-options-firstDayOfWeek-invalid.js",
        "Locale/constructor-options-firstDayOfWeek-valid.js",
        "Locale/constructor-options-hourcycle-invalid.js",
        "Locale/constructor-options-hourcycle-valid.js",
        "Locale/constructor-options-language-grandfathered.js",
        "Locale/constructor-options-language-invalid.js",
        "Locale/constructor-options-language-valid-undefined.js",
        "Locale/constructor-options-language-valid.js",
        "Locale/constructor-options-numberingsystem-invalid.js",
        "Locale/constructor-options-numberingsystem-valid.js",
        "Locale/constructor-options-numeric-undefined.js",
        "Locale/constructor-options-numeric-valid.js",
        "Locale/constructor-options-region-invalid.js",
        "Locale/constructor-options-region-valid.js",
        "Locale/constructor-options-script-invalid.js",
        "Locale/constructor-options-script-valid-undefined.js",
        "Locale/constructor-options-script-valid.js",
        "Locale/constructor-options-throwing-getters.js",
        "Locale/constructor-options-variants-invalid.js",
        "Locale/constructor-options-variants-valid.js",
        "Locale/constructor-parse-twice.js",
        "Locale/constructor-tag-tostring.js",
        "Locale/constructor-tag.js",
        "Locale/constructor-unicode-ext-invalid.js",
        "Locale/constructor-unicode-ext-valid.js",
        "Locale/extensions-grandfathered.js",
        "Locale/extensions-private.js",
        "Locale/function-prototype.js",
        "Locale/getters-grandfathered.js",
        "Locale/getters-missing.js",
        "Locale/getters.js",
        "Locale/instance-extensibility.js",
        "Locale/instance.js",
        "Locale/invalid-tag-throws-boolean.js",
        "Locale/invalid-tag-throws-null.js",
        "Locale/invalid-tag-throws-number.js",
        "Locale/invalid-tag-throws-symbol.js",
        "Locale/invalid-tag-throws-undefined.js",
        "Locale/invalid-tag-throws.js",
        "Locale/length.js",
        "Locale/likely-subtags-grandfathered.js",
        "Locale/likely-subtags.js",
        "Locale/name.js",
        "Locale/prop-desc.js",
        "Locale/prototype/baseName/branding.js",
        "Locale/prototype/baseName/name.js",
        "Locale/prototype/baseName/prop-desc.js",
        "Locale/prototype/calendar/branding.js",
        "Locale/prototype/calendar/canonicalize-case.js",
        "Locale/prototype/calendar/canonicalize.js",
        "Locale/prototype/calendar/name.js",
        "Locale/prototype/calendar/prop-desc.js",
        "Locale/prototype/caseFirst/branding.js",
        "Locale/prototype/caseFirst/name.js",
        "Locale/prototype/caseFirst/prop-desc.js",
        "Locale/prototype/collation/branding.js",
        "Locale/prototype/collation/canonicalize-case.js",
        "Locale/prototype/collation/name.js",
        "Locale/prototype/collation/prop-desc.js",
        "Locale/prototype/constructor/prop-desc.js",
        "Locale/prototype/firstDayOfWeek/branding.js",
        "Locale/prototype/firstDayOfWeek/name.js",
        "Locale/prototype/firstDayOfWeek/prop-desc.js",
        "Locale/prototype/firstDayOfWeek/valid-id.js",
        "Locale/prototype/firstDayOfWeek/valid-options.js",
        "Locale/prototype/getCalendars/branding.js",
        "Locale/prototype/getCalendars/likely-subtags-region.js",
        "Locale/prototype/getCalendars/name.js",
        "Locale/prototype/getCalendars/output-array.js",
        "Locale/prototype/getCalendars/prop-desc.js",
        "Locale/prototype/getCalendars/region-override.js",
        "Locale/prototype/getCalendars/region-priority.js",
        "Locale/prototype/getCalendars/subdivision-region.js",
        "Locale/prototype/getCollations/branding.js",
        "Locale/prototype/getCollations/collation-keyword.js",
        "Locale/prototype/getCollations/collations-supported-by-collator.js",
        "Locale/prototype/getCollations/language-subtag-with-more-than-three-letters.js",
        "Locale/prototype/getCollations/name.js",
        "Locale/prototype/getCollations/output-array-is-sorted.js",
        "Locale/prototype/getCollations/output-array-sorted.js",
        "Locale/prototype/getCollations/output-array-values.js",
        "Locale/prototype/getCollations/output-array.js",
        "Locale/prototype/getCollations/preferred-from-unicode-extension-true-empty.js",
        "Locale/prototype/getCollations/preferred-from-unicode-extension.js",
        "Locale/prototype/getCollations/prop-desc.js",
        "Locale/prototype/getCollations/und-language.js",
        "Locale/prototype/getHourCycles/branding.js",
        "Locale/prototype/getHourCycles/language-priority.js",
        "Locale/prototype/getHourCycles/likely-subtags-region.js",
        "Locale/prototype/getHourCycles/name.js",
        "Locale/prototype/getHourCycles/output-array-values.js",
        "Locale/prototype/getHourCycles/output-array.js",
        "Locale/prototype/getHourCycles/prop-desc.js",
        "Locale/prototype/getHourCycles/region-override.js",
        "Locale/prototype/getHourCycles/region-priority.js",
        "Locale/prototype/getHourCycles/subdivision-region.js",
        "Locale/prototype/getNumberingSystems/branding.js",
        "Locale/prototype/getNumberingSystems/language-subtag-with-more-than-three-letters.js",
        "Locale/prototype/getNumberingSystems/name.js",
        "Locale/prototype/getNumberingSystems/output-array.js",
        "Locale/prototype/getNumberingSystems/preferred-from-unicode-extension-true-empty.js",
        "Locale/prototype/getNumberingSystems/preferred-from-unicode-extension.js",
        "Locale/prototype/getNumberingSystems/prop-desc.js",
        "Locale/prototype/getNumberingSystems/selected-outputs.js",
        "Locale/prototype/getTextInfo/branding.js",
        "Locale/prototype/getTextInfo/language-subtag-with-more-than-three-letters.js",
        "Locale/prototype/getTextInfo/name.js",
        "Locale/prototype/getTextInfo/output-object-keys.js",
        "Locale/prototype/getTextInfo/output-object.js",
        "Locale/prototype/getTextInfo/prop-desc.js",
        "Locale/prototype/getTextInfo/script-metadata-rtl-is-unknown.js",
        "Locale/prototype/getTextInfo/script-metadata-unlisted-language-script-is-rtl.js",
        "Locale/prototype/getTextInfo/script-subtag-missing.js",
        "Locale/prototype/getTextInfo/script-subtag-present.js",
        "Locale/prototype/getTextInfo/script-unregistered-or-privateuse.js",
        "Locale/prototype/getTimeZones/branding.js",
        "Locale/prototype/getTimeZones/name.js",
        "Locale/prototype/getTimeZones/output-array-sorted.js",
        "Locale/prototype/getTimeZones/output-array-undefined.js",
        "Locale/prototype/getTimeZones/output-array.js",
        "Locale/prototype/getTimeZones/prop-desc.js",
        "Locale/prototype/getWeekInfo/branding.js",
        "Locale/prototype/getWeekInfo/firstDay-by-id.js",
        "Locale/prototype/getWeekInfo/firstDay-by-option.js",
        "Locale/prototype/getWeekInfo/likely-subtags-region.js",
        "Locale/prototype/getWeekInfo/name.js",
        "Locale/prototype/getWeekInfo/output-object-keys.js",
        "Locale/prototype/getWeekInfo/output-object.js",
        "Locale/prototype/getWeekInfo/prop-desc.js",
        "Locale/prototype/getWeekInfo/region-override.js",
        "Locale/prototype/getWeekInfo/region-priority.js",
        "Locale/prototype/getWeekInfo/subdivision-region.js",
        "Locale/prototype/hourCycle/branding.js",
        "Locale/prototype/hourCycle/name.js",
        "Locale/prototype/hourCycle/prop-desc.js",
        "Locale/prototype/language/branding.js",
        "Locale/prototype/language/name.js",
        "Locale/prototype/language/prop-desc.js",
        "Locale/prototype/maximize/branding.js",
        "Locale/prototype/maximize/language-subtag-with-more-than-three-letters.js",
        "Locale/prototype/maximize/length.js",
        "Locale/prototype/maximize/name.js",
        "Locale/prototype/maximize/prop-desc.js",
        "Locale/prototype/minimize/branding.js",
        "Locale/prototype/minimize/length.js",
        "Locale/prototype/minimize/name.js",
        "Locale/prototype/minimize/prop-desc.js",
        "Locale/prototype/minimize/removing-likely-subtags-first-adds-likely-subtags.js",
        "Locale/prototype/numberingSystem/branding.js",
        "Locale/prototype/numberingSystem/canonicalize-case.js",
        "Locale/prototype/numberingSystem/name.js",
        "Locale/prototype/numberingSystem/prop-desc.js",
        "Locale/prototype/numeric/branding.js",
        "Locale/prototype/numeric/name.js",
        "Locale/prototype/numeric/prop-desc.js",
        "Locale/prototype/prop-desc.js",
        "Locale/prototype/region/branding.js",
        "Locale/prototype/region/name.js",
        "Locale/prototype/region/prop-desc.js",
        "Locale/prototype/script/branding.js",
        "Locale/prototype/script/name.js",
        "Locale/prototype/script/prop-desc.js",
        "Locale/prototype/toString/branding.js",
        "Locale/prototype/toString/prop-desc.js",
        "Locale/prototype/toStringTag/toString-removed-tag.js",
        "Locale/prototype/toStringTag/toString.js",
        "Locale/prototype/toStringTag/toStringTag.js",
        "Locale/prototype/variants/branding.js",
        "Locale/prototype/variants/name.js",
        "Locale/prototype/variants/prop-desc.js",
        "Locale/reject-duplicate-variants-in-tlang.js",
        "Locale/reject-duplicate-variants.js",
        "Locale/subclassing.js",
        "NumberFormat/this-value-ignored.js",
        "PluralRules/builtin.js",
        "PluralRules/can-be-subclassed.js",
        "PluralRules/compactDisplay-undefined-unless-notation-compact.js",
        "PluralRules/constructor-options-throwing-getters.js",
        "PluralRules/default-options-object-prototype.js",
        "PluralRules/internals.js",
        "PluralRules/length.js",
        "PluralRules/name.js",
        "PluralRules/notation.js",
        "PluralRules/prop-desc.js",
        "PluralRules/prototype/bind.js",
        "PluralRules/prototype/builtins.js",
        "PluralRules/prototype/constructor/main.js",
        "PluralRules/prototype/constructor/prop-desc.js",
        "PluralRules/prototype/properties.js",
        "PluralRules/prototype/prototype.js",
        "PluralRules/prototype/resolvedOptions/builtins.js",
        "PluralRules/prototype/resolvedOptions/length.js",
        "PluralRules/prototype/resolvedOptions/name.js",
        "PluralRules/prototype/resolvedOptions/order.js",
        "PluralRules/prototype/resolvedOptions/plural-categories-order.js",
        "PluralRules/prototype/resolvedOptions/pluralCategories.js",
        "PluralRules/prototype/resolvedOptions/prop-desc.js",
        "PluralRules/prototype/resolvedOptions/properties.js",
        "PluralRules/prototype/resolvedOptions/return-keys-order-default.js",
        "PluralRules/prototype/select/length.js",
        "PluralRules/prototype/select/name.js",
        "PluralRules/prototype/select/non-finite.js",
        "PluralRules/prototype/select/notation.js",
        "PluralRules/prototype/select/prop-desc.js",
        "PluralRules/prototype/select/tainting.js",
        "PluralRules/prototype/selectRange/argument-tonumber-throws.js",
        "PluralRules/prototype/selectRange/default-en-us.js",
        "PluralRules/prototype/selectRange/invoked-as-func.js",
        "PluralRules/prototype/selectRange/length.js",
        "PluralRules/prototype/selectRange/name.js",
        "PluralRules/prototype/selectRange/nan-arguments-throws.js",
        "PluralRules/prototype/selectRange/prop-desc.js",
        "PluralRules/prototype/selectRange/undefined-arguments-throws.js",
        "PluralRules/prototype/selectRange/x-greater-than-y-not-throws.js",
        "PluralRules/prototype/toStringTag/toString-changed-tag.js",
        "PluralRules/prototype/toStringTag/toString-removed-tag.js",
        "PluralRules/prototype/toStringTag/toString.js",
        "PluralRules/prototype/toStringTag/toStringTag.js",
        "PluralRules/supportedLocalesOf/arguments.js",
        "PluralRules/supportedLocalesOf/length.js",
        "PluralRules/supportedLocalesOf/main.js",
        "PluralRules/supportedLocalesOf/name.js",
        "PluralRules/supportedLocalesOf/prop-desc.js",
        "PluralRules/supportedLocalesOf/supportedLocalesOf.js",
        "PluralRules/undefined-newtarget-throws.js",
        "RelativeTimeFormat/constructor/constructor/locales-invalid.js",
        "RelativeTimeFormat/constructor/constructor/locales-valid.js",
        "RelativeTimeFormat/constructor/constructor/newtarget-undefined.js",
        "RelativeTimeFormat/constructor/constructor/options-invalid.js",
        "RelativeTimeFormat/constructor/constructor/options-localeMatcher-invalid.js",
        "RelativeTimeFormat/constructor/constructor/options-numberingSystem-invalid.js",
        "RelativeTimeFormat/constructor/constructor/options-numberingSystem-valid.js",
        "RelativeTimeFormat/constructor/constructor/options-numeric-invalid.js",
        "RelativeTimeFormat/constructor/constructor/options-numeric-valid.js",
        "RelativeTimeFormat/constructor/constructor/options-order.js",
        "RelativeTimeFormat/constructor/constructor/options-proto.js",
        "RelativeTimeFormat/constructor/constructor/options-style-invalid.js",
        "RelativeTimeFormat/constructor/constructor/options-style-valid.js",
        "RelativeTimeFormat/constructor/constructor/options-throwing-getters.js",
        "RelativeTimeFormat/constructor/constructor/options-toobject-prototype.js",
        "RelativeTimeFormat/constructor/constructor/options-toobject.js",
        "RelativeTimeFormat/constructor/constructor/options-undefined.js",
        "RelativeTimeFormat/constructor/constructor/subclassing.js",
        "RelativeTimeFormat/constructor/length.js",
        "RelativeTimeFormat/constructor/name.js",
        "RelativeTimeFormat/constructor/prop-desc.js",
        "RelativeTimeFormat/constructor/prototype.js",
        "RelativeTimeFormat/constructor/supportedLocalesOf/basic.js",
        "RelativeTimeFormat/constructor/supportedLocalesOf/branding.js",
        "RelativeTimeFormat/constructor/supportedLocalesOf/length.js",
        "RelativeTimeFormat/constructor/supportedLocalesOf/locales-invalid.js",
        "RelativeTimeFormat/constructor/supportedLocalesOf/name.js",
        "RelativeTimeFormat/constructor/supportedLocalesOf/options-localeMatcher-invalid.js",
        "RelativeTimeFormat/constructor/supportedLocalesOf/options-null.js",
        "RelativeTimeFormat/constructor/supportedLocalesOf/options-toobject.js",
        "RelativeTimeFormat/constructor/supportedLocalesOf/options-undefined.js",
        "RelativeTimeFormat/constructor/supportedLocalesOf/prop-desc.js",
        "RelativeTimeFormat/constructor/supportedLocalesOf/result-type.js",
        "RelativeTimeFormat/instance/extensibility.js",
        "RelativeTimeFormat/instance/prototype.js",
        "RelativeTimeFormat/prototype/constructor/prop-desc.js",
        "RelativeTimeFormat/prototype/format/branding.js",
        "RelativeTimeFormat/prototype/format/en-us-numbering-systems.js",
        "RelativeTimeFormat/prototype/format/en-us-numeric-always.js",
        "RelativeTimeFormat/prototype/format/en-us-numeric-auto.js",
        "RelativeTimeFormat/prototype/format/en-us-style-short.js",
        "RelativeTimeFormat/prototype/format/length.js",
        "RelativeTimeFormat/prototype/format/name.js",
        "RelativeTimeFormat/prototype/format/pl-pl-style-long.js",
        "RelativeTimeFormat/prototype/format/pl-pl-style-narrow.js",
        "RelativeTimeFormat/prototype/format/pl-pl-style-short.js",
        "RelativeTimeFormat/prototype/format/prop-desc.js",
        "RelativeTimeFormat/prototype/format/unit-invalid.js",
        "RelativeTimeFormat/prototype/format/unit-plural.js",
        "RelativeTimeFormat/prototype/format/value-non-finite.js",
        "RelativeTimeFormat/prototype/format/value-symbol.js",
        "RelativeTimeFormat/prototype/format/value-tonumber.js",
        "RelativeTimeFormat/prototype/formatToParts/branding.js",
        "RelativeTimeFormat/prototype/formatToParts/en-us-numeric-always.js",
        "RelativeTimeFormat/prototype/formatToParts/en-us-numeric-auto.js",
        "RelativeTimeFormat/prototype/formatToParts/en-us-style-short.js",
        "RelativeTimeFormat/prototype/formatToParts/length.js",
        "RelativeTimeFormat/prototype/formatToParts/name.js",
        "RelativeTimeFormat/prototype/formatToParts/pl-pl-style-long.js",
        "RelativeTimeFormat/prototype/formatToParts/pl-pl-style-narrow.js",
        "RelativeTimeFormat/prototype/formatToParts/pl-pl-style-short.js",
        "RelativeTimeFormat/prototype/formatToParts/prop-desc.js",
        "RelativeTimeFormat/prototype/formatToParts/result-type.js",
        "RelativeTimeFormat/prototype/formatToParts/unit-invalid.js",
        "RelativeTimeFormat/prototype/formatToParts/unit-plural.js",
        "RelativeTimeFormat/prototype/formatToParts/value-non-finite.js",
        "RelativeTimeFormat/prototype/formatToParts/value-symbol.js",
        "RelativeTimeFormat/prototype/formatToParts/value-tonumber.js",
        "RelativeTimeFormat/prototype/prop-desc.js",
        "RelativeTimeFormat/prototype/resolvedOptions/branding.js",
        "RelativeTimeFormat/prototype/resolvedOptions/caching.js",
        "RelativeTimeFormat/prototype/resolvedOptions/length.js",
        "RelativeTimeFormat/prototype/resolvedOptions/name.js",
        "RelativeTimeFormat/prototype/resolvedOptions/order.js",
        "RelativeTimeFormat/prototype/resolvedOptions/prop-desc.js",
        "RelativeTimeFormat/prototype/resolvedOptions/resolved-numbering-system-unicode-extensions-and-options.js",
        "RelativeTimeFormat/prototype/resolvedOptions/type.js",
        "RelativeTimeFormat/prototype/toStringTag/toString.js",
        "RelativeTimeFormat/prototype/toStringTag/toStringTag.js",
        "Segmenter/constructor/constructor/locales-invalid.js",
        "Segmenter/constructor/constructor/locales-valid.js",
        "Segmenter/constructor/constructor/newtarget-undefined.js",
        "Segmenter/constructor/constructor/options-getoptionsobject.js",
        "Segmenter/constructor/constructor/options-granularity-abrupt-throws.js",
        "Segmenter/constructor/constructor/options-granularity-invalid.js",
        "Segmenter/constructor/constructor/options-granularity-toString-abrupt-throws.js",
        "Segmenter/constructor/constructor/options-granularity-valid.js",
        "Segmenter/constructor/constructor/options-invalid.js",
        "Segmenter/constructor/constructor/options-localeMatcher-abrupt-throws.js",
        "Segmenter/constructor/constructor/options-localeMatcher-invalid.js",
        "Segmenter/constructor/constructor/options-localeMatcher-toString-abrupt-throws.js",
        "Segmenter/constructor/constructor/options-localeMatcher-valid.js",
        "Segmenter/constructor/constructor/options-null.js",
        "Segmenter/constructor/constructor/options-order.js",
        "Segmenter/constructor/constructor/options-throwing-getters.js",
        "Segmenter/constructor/constructor/options-undefined.js",
        "Segmenter/constructor/constructor/options-valid-combinations.js",
        "Segmenter/constructor/constructor/subclassing.js",
        "Segmenter/constructor/length.js",
        "Segmenter/constructor/name.js",
        "Segmenter/constructor/prop-desc.js",
        "Segmenter/constructor/prototype.js",
        "Segmenter/constructor/supportedLocalesOf/basic.js",
        "Segmenter/constructor/supportedLocalesOf/branding.js",
        "Segmenter/constructor/supportedLocalesOf/length.js",
        "Segmenter/constructor/supportedLocalesOf/locales-empty.js",
        "Segmenter/constructor/supportedLocalesOf/locales-invalid.js",
        "Segmenter/constructor/supportedLocalesOf/locales-specific.js",
        "Segmenter/constructor/supportedLocalesOf/name.js",
        "Segmenter/constructor/supportedLocalesOf/options-localeMatcher-invalid.js",
        "Segmenter/constructor/supportedLocalesOf/options-null.js",
        "Segmenter/constructor/supportedLocalesOf/options-toobject.js",
        "Segmenter/constructor/supportedLocalesOf/options-undefined.js",
        "Segmenter/constructor/supportedLocalesOf/prop-desc.js",
        "Segmenter/constructor/supportedLocalesOf/result-type.js",
        "Segmenter/ctor-custom-get-prototype-poison-throws.js",
        "Segmenter/ctor-custom-prototype.js",
        "Segmenter/ctor-default-prototype.js",
        "Segmenter/instance/extensibility.js",
        "Segmenter/instance/prototype.js",
        "Segmenter/prototype/Symbol.toStringTag.js",
        "Segmenter/prototype/constructor/prop-desc.js",
        "Segmenter/prototype/prop-desc.js",
        "Segmenter/prototype/resolvedOptions/branding.js",
        "Segmenter/prototype/resolvedOptions/caching.js",
        "Segmenter/prototype/resolvedOptions/length.js",
        "Segmenter/prototype/resolvedOptions/name.js",
        "Segmenter/prototype/resolvedOptions/order.js",
        "Segmenter/prototype/resolvedOptions/prop-desc.js",
        "Segmenter/prototype/resolvedOptions/type-without-lbs.js",
        "Segmenter/prototype/segment/branding.js",
        "Segmenter/prototype/segment/containing/branding.js",
        "Segmenter/prototype/segment/containing/breakable-input.js",
        "Segmenter/prototype/segment/containing/index-throws.js",
        "Segmenter/prototype/segment/containing/iswordlike.js",
        "Segmenter/prototype/segment/containing/length.js",
        "Segmenter/prototype/segment/containing/name.js",
        "Segmenter/prototype/segment/containing/one-index.js",
        "Segmenter/prototype/segment/containing/out-of-bound-index.js",
        "Segmenter/prototype/segment/containing/prop-desc.js",
        "Segmenter/prototype/segment/containing/unbreakable-input.js",
        "Segmenter/prototype/segment/containing/word-iswordlike.js",
        "Segmenter/prototype/segment/containing/zero-index.js",
        "Segmenter/prototype/segment/length.js",
        "Segmenter/prototype/segment/name.js",
        "Segmenter/prototype/segment/name_of_symbol_iterator.js",
        "Segmenter/prototype/segment/nested-next.js",
        "Segmenter/prototype/segment/next-inside-next.js",
        "Segmenter/prototype/segment/next-mix-with-containing.js",
        "Segmenter/prototype/segment/prop-desc.js",
        "Segmenter/prototype/segment/segment-grapheme-iterable.js",
        "Segmenter/prototype/segment/segment-sentence-iterable.js",
        "Segmenter/prototype/segment/segment-tostring.js",
        "Segmenter/prototype/segment/segment-word-iterable.js",
        "Segmenter/prototype/toStringTag/toString.js",
        "Segmenter/prototype/toStringTag/toStringTag.js",
        "String/prototype/localeCompare/builtin.js",
        "String/prototype/localeCompare/default-options-object-prototype.js",
        "String/prototype/localeCompare/length.js",
        "String/prototype/localeCompare/missing-arguments-coerced-to-undefined.js",
        "String/prototype/localeCompare/return-abrupt-this-value.js",
        "String/prototype/localeCompare/returns-same-results-as-Collator.js",
        "String/prototype/localeCompare/taint-Intl-Collator.js",
        "String/prototype/localeCompare/that-arg-coerced-to-string.js",
        "String/prototype/localeCompare/this-value-coerced-to-string.js",
        "String/prototype/localeCompare/throws-same-exceptions-as-Collator.js",
    ];
    run_suite("intl402", cases, "BOACAM_INTL_REPORT", 3828)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_number_format() -> Result<(), String> {
    let cases = &[
        "NumberFormat/builtin.js",
        "NumberFormat/casing-numbering-system-options.js",
        "NumberFormat/constructor-compactDisplay-compact.js",
        "NumberFormat/constructor-compactDisplay-no-compact.js",
        "NumberFormat/constructor-default-value.js",
        "NumberFormat/constructor-locales-arraylike.js",
        "NumberFormat/constructor-locales-get-tostring.js",
        "NumberFormat/constructor-locales-hasproperty.js",
        "NumberFormat/constructor-locales-string.js",
        "NumberFormat/constructor-locales-toobject.js",
        "NumberFormat/constructor-no-instanceof.js",
        "NumberFormat/constructor-notation.js",
        "NumberFormat/constructor-options-numberingSystem-invalid.js",
        "NumberFormat/constructor-options-roundingMode-invalid.js",
        "NumberFormat/constructor-options-throwing-getters.js",
        "NumberFormat/constructor-options-toobject.js",
        "NumberFormat/constructor-order.js",
        "NumberFormat/constructor-roundingIncrement-invalid.js",
        "NumberFormat/constructor-roundingIncrement.js",
        "NumberFormat/constructor-signDisplay-negative.js",
        "NumberFormat/constructor-signDisplay.js",
        "NumberFormat/constructor-trailingZeroDisplay-invalid.js",
        "NumberFormat/constructor-trailingZeroDisplay.js",
        "NumberFormat/constructor-unit.js",
        "NumberFormat/constructor-unitDisplay.js",
        "NumberFormat/currency-code-invalid.js",
        "NumberFormat/currency-code-well-formed.js",
        "NumberFormat/currency-digits-nonstandard-notation.js",
        "NumberFormat/currency-digits.js",
        "NumberFormat/currencyDisplay-unit.js",
        "NumberFormat/default-minimum-singificant-digits.js",
        "NumberFormat/default-options-object-prototype.js",
        "NumberFormat/dft-currency-mnfd-range-check-mxfd.js",
        "NumberFormat/fraction-digit-options-read-once.js",
        "NumberFormat/ignore-invalid-unicode-ext-values.js",
        "NumberFormat/instance-proto-and-extensible.js",
        "NumberFormat/intl-legacy-constructed-symbol-on-unwrap.js",
        "NumberFormat/intl-legacy-constructed-symbol-property.js",
        "NumberFormat/intl-legacy-constructed-symbol.js",
        "NumberFormat/legacy-regexp-statics-not-modified.js",
        "NumberFormat/length.js",
        "NumberFormat/name.js",
        "NumberFormat/numbering-system-options.js",
        "NumberFormat/prop-desc.js",
        "NumberFormat/prototype/builtin.js",
        "NumberFormat/prototype/constructor/prop-desc.js",
        "NumberFormat/prototype/constructor/value.js",
        "NumberFormat/prototype/format/bound-to-numberformat-instance.js",
        "NumberFormat/prototype/format/builtin.js",
        "NumberFormat/prototype/format/default-value.js",
        "NumberFormat/prototype/format/engineering-scientific-de-DE.js",
        "NumberFormat/prototype/format/engineering-scientific-en-US.js",
        "NumberFormat/prototype/format/engineering-scientific-ja-JP.js",
        "NumberFormat/prototype/format/engineering-scientific-ko-KR.js",
        "NumberFormat/prototype/format/engineering-scientific-zh-TW.js",
        "NumberFormat/prototype/format/format-fraction-digits-precision.js",
        "NumberFormat/prototype/format/format-fraction-digits.js",
        "NumberFormat/prototype/format/format-function-builtin.js",
        "NumberFormat/prototype/format/format-function-length.js",
        "NumberFormat/prototype/format/format-function-name.js",
        "NumberFormat/prototype/format/format-function-property-order.js",
        "NumberFormat/prototype/format/format-max-min-fraction-significant-digits.js",
        "NumberFormat/prototype/format/format-negative-numbers.js",
        "NumberFormat/prototype/format/format-non-finite-numbers.js",
        "NumberFormat/prototype/format/format-rounding-increment-1.js",
        "NumberFormat/prototype/format/format-rounding-increment-10.js",
        "NumberFormat/prototype/format/format-rounding-increment-100.js",
        "NumberFormat/prototype/format/format-rounding-increment-1000.js",
        "NumberFormat/prototype/format/format-rounding-increment-2.js",
        "NumberFormat/prototype/format/format-rounding-increment-20.js",
        "NumberFormat/prototype/format/format-rounding-increment-200.js",
        "NumberFormat/prototype/format/format-rounding-increment-2000.js",
        "NumberFormat/prototype/format/format-rounding-increment-25.js",
        "NumberFormat/prototype/format/format-rounding-increment-250.js",
        "NumberFormat/prototype/format/format-rounding-increment-2500.js",
        "NumberFormat/prototype/format/format-rounding-increment-5.js",
        "NumberFormat/prototype/format/format-rounding-increment-50.js",
        "NumberFormat/prototype/format/format-rounding-increment-500.js",
        "NumberFormat/prototype/format/format-rounding-increment-5000.js",
        "NumberFormat/prototype/format/format-rounding-mode-ceil.js",
        "NumberFormat/prototype/format/format-rounding-mode-expand.js",
        "NumberFormat/prototype/format/format-rounding-mode-floor.js",
        "NumberFormat/prototype/format/format-rounding-mode-half-ceil.js",
        "NumberFormat/prototype/format/format-rounding-mode-half-even.js",
        "NumberFormat/prototype/format/format-rounding-mode-half-expand.js",
        "NumberFormat/prototype/format/format-rounding-mode-half-floor.js",
        "NumberFormat/prototype/format/format-rounding-mode-half-trunc.js",
        "NumberFormat/prototype/format/format-rounding-mode-trunc.js",
        "NumberFormat/prototype/format/format-rounding-priority-auto.js",
        "NumberFormat/prototype/format/format-rounding-priority-less-precision.js",
        "NumberFormat/prototype/format/format-rounding-priority-more-precision.js",
        "NumberFormat/prototype/format/format-significant-digits-precision.js",
        "NumberFormat/prototype/format/format-significant-digits-rounding-magnitude.js",
        "NumberFormat/prototype/format/format-significant-digits.js",
        "NumberFormat/prototype/format/length.js",
        "NumberFormat/prototype/format/name.js",
        "NumberFormat/prototype/format/no-instanceof.js",
        "NumberFormat/prototype/format/notation-compact-de-DE.js",
        "NumberFormat/prototype/format/notation-compact-en-US.js",
        "NumberFormat/prototype/format/notation-compact-ja-JP.js",
        "NumberFormat/prototype/format/notation-compact-ko-KR.js",
        "NumberFormat/prototype/format/notation-compact-zh-TW.js",
        "NumberFormat/prototype/format/numbering-systems.js",
        "NumberFormat/prototype/format/percent-formatter.js",
        "NumberFormat/prototype/format/prop-desc.js",
        "NumberFormat/prototype/format/signDisplay-currency-de-DE.js",
        "NumberFormat/prototype/format/signDisplay-currency-en-US.js",
        "NumberFormat/prototype/format/signDisplay-currency-ja-JP.js",
        "NumberFormat/prototype/format/signDisplay-currency-ko-KR.js",
        "NumberFormat/prototype/format/signDisplay-currency-zh-TW.js",
        "NumberFormat/prototype/format/signDisplay-de-DE.js",
        "NumberFormat/prototype/format/signDisplay-en-US.js",
        "NumberFormat/prototype/format/signDisplay-ja-JP.js",
        "NumberFormat/prototype/format/signDisplay-ko-KR.js",
        "NumberFormat/prototype/format/signDisplay-negative-currency-de-DE.js",
        "NumberFormat/prototype/format/signDisplay-negative-currency-en-US.js",
        "NumberFormat/prototype/format/signDisplay-negative-currency-ja-JP.js",
        "NumberFormat/prototype/format/signDisplay-negative-currency-ko-KR.js",
        "NumberFormat/prototype/format/signDisplay-negative-currency-zh-TW.js",
        "NumberFormat/prototype/format/signDisplay-negative-de-DE.js",
        "NumberFormat/prototype/format/signDisplay-negative-en-US.js",
        "NumberFormat/prototype/format/signDisplay-negative-ja-JP.js",
        "NumberFormat/prototype/format/signDisplay-negative-ko-KR.js",
        "NumberFormat/prototype/format/signDisplay-negative-zh-TW.js",
        "NumberFormat/prototype/format/signDisplay-rounding.js",
        "NumberFormat/prototype/format/signDisplay-zh-TW.js",
        "NumberFormat/prototype/format/this-value-not-numberformat.js",
        "NumberFormat/prototype/format/unit-de-DE.js",
        "NumberFormat/prototype/format/unit-en-US.js",
        "NumberFormat/prototype/format/unit-ja-JP.js",
        "NumberFormat/prototype/format/unit-ko-KR.js",
        "NumberFormat/prototype/format/unit-zh-TW.js",
        "NumberFormat/prototype/format/units-invalid.js",
        "NumberFormat/prototype/format/units.js",
        "NumberFormat/prototype/format/useGrouping-de-DE.js",
        "NumberFormat/prototype/format/useGrouping-en-IN.js",
        "NumberFormat/prototype/format/useGrouping-en-US.js",
        "NumberFormat/prototype/format/useGrouping-extended-de-DE.js",
        "NumberFormat/prototype/format/useGrouping-extended-en-IN.js",
        "NumberFormat/prototype/format/useGrouping-extended-en-US.js",
        "NumberFormat/prototype/format/value-arg-coerced-to-number.js",
        "NumberFormat/prototype/format/value-decimal-string.js",
        "NumberFormat/prototype/format/value-tonumber.js",
        "NumberFormat/prototype/formatRange/argument-to-Intlmathematicalvalue-throws.js",
        "NumberFormat/prototype/formatRange/builtin.js",
        "NumberFormat/prototype/formatRange/en-US.js",
        "NumberFormat/prototype/formatRange/invoked-as-func.js",
        "NumberFormat/prototype/formatRange/length.js",
        "NumberFormat/prototype/formatRange/name.js",
        "NumberFormat/prototype/formatRange/nan-arguments-throws.js",
        "NumberFormat/prototype/formatRange/prop-desc.js",
        "NumberFormat/prototype/formatRange/pt-PT.js",
        "NumberFormat/prototype/formatRange/undefined-arguments-throws.js",
        "NumberFormat/prototype/formatRange/x-greater-than-y-not-throws.js",
        "NumberFormat/prototype/formatRangeToParts/argument-to-Intlmathematicalvalue-throws.js",
        "NumberFormat/prototype/formatRangeToParts/builtin.js",
        "NumberFormat/prototype/formatRangeToParts/en-US.js",
        "NumberFormat/prototype/formatRangeToParts/invoked-as-func.js",
        "NumberFormat/prototype/formatRangeToParts/length.js",
        "NumberFormat/prototype/formatRangeToParts/name.js",
        "NumberFormat/prototype/formatRangeToParts/nan-arguments-throws.js",
        "NumberFormat/prototype/formatRangeToParts/prop-desc.js",
        "NumberFormat/prototype/formatRangeToParts/undefined-arguments-throws.js",
        "NumberFormat/prototype/formatRangeToParts/x-greater-than-y-not-throws.js",
        "NumberFormat/prototype/formatToParts/default-parameter.js",
        "NumberFormat/prototype/formatToParts/engineering-scientific-de-DE.js",
        "NumberFormat/prototype/formatToParts/engineering-scientific-en-US.js",
        "NumberFormat/prototype/formatToParts/engineering-scientific-ja-JP.js",
        "NumberFormat/prototype/formatToParts/engineering-scientific-ko-KR.js",
        "NumberFormat/prototype/formatToParts/engineering-scientific-zh-TW.js",
        "NumberFormat/prototype/formatToParts/length.js",
        "NumberFormat/prototype/formatToParts/main.js",
        "NumberFormat/prototype/formatToParts/name.js",
        "NumberFormat/prototype/formatToParts/notation-compact-de-DE.js",
        "NumberFormat/prototype/formatToParts/notation-compact-en-US.js",
        "NumberFormat/prototype/formatToParts/notation-compact-ja-JP.js",
        "NumberFormat/prototype/formatToParts/notation-compact-ko-KR.js",
        "NumberFormat/prototype/formatToParts/notation-compact-zh-TW.js",
        "NumberFormat/prototype/formatToParts/percent-en-US.js",
        "NumberFormat/prototype/formatToParts/prop-desc.js",
        "NumberFormat/prototype/formatToParts/signDisplay-currency-de-DE.js",
        "NumberFormat/prototype/formatToParts/signDisplay-currency-en-US.js",
        "NumberFormat/prototype/formatToParts/signDisplay-currency-ja-JP.js",
        "NumberFormat/prototype/formatToParts/signDisplay-currency-ko-KR.js",
        "NumberFormat/prototype/formatToParts/signDisplay-currency-zh-TW.js",
        "NumberFormat/prototype/formatToParts/signDisplay-de-DE.js",
        "NumberFormat/prototype/formatToParts/signDisplay-en-US.js",
        "NumberFormat/prototype/formatToParts/signDisplay-ja-JP.js",
        "NumberFormat/prototype/formatToParts/signDisplay-ko-KR.js",
        "NumberFormat/prototype/formatToParts/signDisplay-negative-currency-de-DE.js",
        "NumberFormat/prototype/formatToParts/signDisplay-negative-currency-en-US.js",
        "NumberFormat/prototype/formatToParts/signDisplay-negative-currency-ja-JP.js",
        "NumberFormat/prototype/formatToParts/signDisplay-negative-currency-ko-KR.js",
        "NumberFormat/prototype/formatToParts/signDisplay-negative-currency-zh-TW.js",
        "NumberFormat/prototype/formatToParts/signDisplay-negative-de-DE.js",
        "NumberFormat/prototype/formatToParts/signDisplay-negative-en-US.js",
        "NumberFormat/prototype/formatToParts/signDisplay-negative-ja-JP.js",
        "NumberFormat/prototype/formatToParts/signDisplay-negative-ko-KR.js",
        "NumberFormat/prototype/formatToParts/signDisplay-negative-zh-TW.js",
        "NumberFormat/prototype/formatToParts/signDisplay-zh-TW.js",
        "NumberFormat/prototype/formatToParts/significant-digits-rounding-magnitude-en-US.js",
        "NumberFormat/prototype/formatToParts/this-value-not-numberformat.js",
        "NumberFormat/prototype/formatToParts/unit-de-DE.js",
        "NumberFormat/prototype/formatToParts/unit-en-US.js",
        "NumberFormat/prototype/formatToParts/unit-ja-JP.js",
        "NumberFormat/prototype/formatToParts/unit-ko-KR.js",
        "NumberFormat/prototype/formatToParts/unit-zh-TW.js",
        "NumberFormat/prototype/formatToParts/unit.js",
        "NumberFormat/prototype/formatToParts/value-tonumber.js",
        "NumberFormat/prototype/prop-desc.js",
        "NumberFormat/prototype/resolvedOptions/basic.js",
        "NumberFormat/prototype/resolvedOptions/builtin.js",
        "NumberFormat/prototype/resolvedOptions/compactDisplay.js",
        "NumberFormat/prototype/resolvedOptions/length.js",
        "NumberFormat/prototype/resolvedOptions/name.js",
        "NumberFormat/prototype/resolvedOptions/no-instanceof.js",
        "NumberFormat/prototype/resolvedOptions/order.js",
        "NumberFormat/prototype/resolvedOptions/prop-desc.js",
        "NumberFormat/prototype/resolvedOptions/resolved-numbering-system-unicode-extensions-and-options.js",
        "NumberFormat/prototype/resolvedOptions/return-keys-order-default.js",
        "NumberFormat/prototype/resolvedOptions/roundingMode.js",
        "NumberFormat/prototype/resolvedOptions/this-value-not-numberformat.js",
        "NumberFormat/prototype/this-value-numberformat-prototype.js",
        "NumberFormat/prototype/toStringTag/configurable.js",
        "NumberFormat/prototype/toStringTag/prop-desc.js",
        "NumberFormat/significant-digits-options-get-sequence.js",
        "NumberFormat/style-unit.js",
        "NumberFormat/subclassing.js",
        "NumberFormat/supportedLocalesOf/basic.js",
        "NumberFormat/supportedLocalesOf/builtin.js",
        "NumberFormat/supportedLocalesOf/length.js",
        "NumberFormat/supportedLocalesOf/name.js",
        "NumberFormat/supportedLocalesOf/prop-desc.js",
        "NumberFormat/supportedLocalesOf/taint-Object-prototype.js",
        "NumberFormat/taint-Object-prototype.js",
        "NumberFormat/test-option-currency.js",
        "NumberFormat/test-option-currencyDisplay.js",
        "NumberFormat/test-option-localeMatcher.js",
        "NumberFormat/test-option-roundingPriority-mixed-options.js",
        "NumberFormat/test-option-roundingPriority.js",
        "NumberFormat/test-option-style.js",
        "NumberFormat/test-option-useGrouping-extended.js",
        "NumberFormat/test-option-useGrouping.js",
        "NumberFormat/throws-for-currency-style-without-currency-option.js",
        "NumberFormat/throws-for-maximumFractionDigits-over-limit.js",
        "NumberFormat/throws-for-maximumFractionDigits-under-limit.js",
        "NumberFormat/throws-for-minimumFractionDigits-over-limit.js",
        "NumberFormat/throws-for-minimumFractionDigits-under-limit.js",
        "Locale/prototype/getNumberingSystems/lookup-locale-by-prefix.js",
        "Locale/prototype/getNumberingSystems/unsupported-defaults-to-latn.js",
    ];
    run_suite("intl402", cases, "BOACAM_NUMBER_REPORT", 1000)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_iterator() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Iterator",
            "test/built-ins/Object/fromEntries",
        ],
    )?;
    // The built-in suite already runs the disposal tests. The remaining
    // constructor case requires a second realm.
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter(|p| p.ends_with(".js"))
        .map(|p| p.strip_prefix("test/built-ins/").unwrap())
        .filter(|p| {
            !p.starts_with("Iterator/prototype/Symbol.dispose/")
                && *p != "Iterator/proto-from-ctor-realm.js"
        })
        .collect();
    assert_eq!(cases.len(), 702);
    run_suite("built-ins", &cases, "BOACAM_ITERATOR_REPORT", 2808)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_genfn() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/language/expressions/generators",
            "test/language/statements/generators",
        ],
    )?;
    // One script constructs a generator in a second realm.
    let omitted = ["expressions/generators/eval-body-proto-realm.js"];
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter(|p| p.ends_with(".js"))
        .map(|p| p.strip_prefix("test/language/").unwrap())
        .filter(|p| !omitted.contains(p))
        .collect();
    assert_eq!(cases.len(), 563);
    run_suite("language", &cases, "BOACAM_GENFN_REPORT", 1985)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_generators() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/GeneratorFunction",
            "test/built-ins/GeneratorPrototype",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter(|p| p.ends_with(".js"))
        .map(|p| p.strip_prefix("test/built-ins/").unwrap())
        .filter(|p| {
            !matches!(
                *p,
                "GeneratorFunction/proto-from-ctor-realm.js"
                    | "GeneratorFunction/proto-from-ctor-realm-prototype.js"
            )
        })
        .collect();
    assert_eq!(cases.len(), 82);
    run_suite("built-ins", &cases, "BOACAM_GENERATOR_REPORT", 328)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_yield() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/language/expressions/yield",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter(|p| p.ends_with(".js"))
        .map(|p| p.strip_prefix("test/language/").unwrap())
        .collect();
    assert_eq!(cases.len(), 63);
    run_suite("language", &cases, "BOACAM_YIELD_REPORT", 240)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_instant() -> Result<(), String> {
    temporal_suite("Instant", "BOACAM_INSTANT_REPORT", 467)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_duration() -> Result<(), String> {
    temporal_suite("Duration", "BOACAM_DURATION_REPORT", 545)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_now() -> Result<(), String> {
    temporal_cases(
        "built-ins",
        &[
            "Now",
            "getOwnPropertyNames.js",
            "keys.js",
            "prop-desc.js",
            "toStringTag",
        ],
        "BOACAM_NOW_REPORT",
        71,
    )?;
    temporal_cases("intl402", &["Now"], "BOACAM_NOW_INTL_REPORT", 3)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_time_intl() -> Result<(), String> {
    temporal_cases("intl402", &["PlainTime"], "BOACAM_TIME_INTL_REPORT", 12)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_plain_time() -> Result<(), String> {
    temporal_suite("PlainTime", "BOACAM_PLAIN_TIME_REPORT", 493)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_partial_intl() -> Result<(), String> {
    temporal_cases(
        "intl402",
        &["PlainMonthDay", "PlainYearMonth"],
        "BOACAM_PARTIAL_INTL_REPORT",
        422,
    )
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_partial_date() -> Result<(), String> {
    temporal_cases(
        "built-ins",
        &["PlainMonthDay", "PlainYearMonth"],
        "BOACAM_PARTIAL_DATE_REPORT",
        710,
    )
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_zoned_datetime() -> Result<(), String> {
    temporal_suite("ZonedDateTime", "BOACAM_ZONED_DATETIME_REPORT", 906)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_plain_datetime() -> Result<(), String> {
    temporal_suite("PlainDateTime", "BOACAM_PLAIN_DATETIME_REPORT", 779)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_plain_date_operations() -> Result<(), String> {
    temporal_suite("PlainDate", "BOACAM_PLAIN_DATE_REPORT", 656)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_dtf_temporal() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "grep",
            "-lz",
            "features:.*Temporal",
            revision.as_str(),
            "--",
            "test/intl402/DateTimeFormat",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix(&format!("{revision}:test/intl402/")))
        .collect();
    assert_eq!(cases.len(), 65);
    run_suite("intl402", &cases, "BOACAM_DTF_TEMPORAL_REPORT", 260)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_datetime_intl() -> Result<(), String> {
    temporal_cases(
        "intl402",
        &["PlainDateTime", "ZonedDateTime"],
        "BOACAM_DATETIME_INTL_REPORT",
        1086,
    )
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_temporal_intl() -> Result<(), String> {
    temporal_cases(
        "intl402",
        &["Duration", "Instant", "PlainDate"],
        "BOACAM_TEMPORAL_INTL_REPORT",
        543,
    )
}

fn temporal_suite(name: &str, report: &str, count: usize) -> Result<(), String> {
    temporal_cases("built-ins", &[name], report, count)
}
fn temporal_cases(root: &str, types: &[&str], report: &str, count: usize) -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = suite_revision(report)?;
    let prefix = format!("test/{root}/");
    let paths: Vec<_> = types
        .iter()
        .map(|name| format!("{prefix}Temporal/{name}"))
        .collect();
    let mut args = vec!["ls-tree", "-rz", "--name-only", revision.as_str()];
    args.extend(paths.iter().map(String::as_str));
    let names = git(&repo, &args)?;
    let cases: Vec<_> = names
        .split('\0')
        .filter_map(|p| p.strip_prefix(&prefix))
        .filter(|p| p.ends_with(".js"))
        .collect();
    assert_eq!(cases.len(), count);
    run_suite(root, &cases, report, count * 4)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_date_operations() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Date",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js"))
        .collect();
    assert_eq!(cases.len(), 610);
    let selected: Vec<_> = cases
        .into_iter()
        .filter(|p| !p.starts_with("Date/proto-from-ctor-realm-"))
        .collect();
    assert_eq!(selected.len(), 607);
    run_suite("built-ins", &selected, "BOACAM_DATE_REPORT", 2428)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_object() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Object",
            "test/built-ins/AsyncFunction",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js"))
        // Two cases require another realm.
        .filter(|p| {
            !matches!(
                *p,
                "Object/proto-from-ctor-realm.js" | "AsyncFunction/proto-from-ctor-realm.js"
            )
        })
        .collect();
    assert_eq!(cases.len(), 3427);
    run_suite("built-ins", &cases, "BOACAM_OBJECT_REPORT", 13668)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_utility() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Math",
            "test/built-ins/JSON",
            "test/built-ins/Proxy",
            "test/built-ins/Reflect",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js"))
        .collect();
    assert_eq!(cases.len(), 957);
    // The omitted scripts need a second realm or a module namespace.
    let selected: Vec<_> = cases
        .into_iter()
        .filter(|p| {
            !p.ends_with("realm.js")
                && !matches!(
                    *p,
                    "Proxy/get-fn-realm-recursive.js"
                        | "Proxy/construct/trap-is-undefined-proto-from-cross-realm-newtarget.js"
                        | "Proxy/preventExtensions/trap-is-undefined-target-is-proxy.js"
                )
        })
        .collect();
    assert_eq!(selected.len(), 917);
    run_suite("built-ins", &selected, "BOACAM_UTILITY_REPORT", 3642)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_primitive() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Boolean",
            "test/built-ins/Infinity",
            "test/built-ins/NaN",
            "test/built-ins/undefined",
            "test/built-ins/isFinite",
            "test/built-ins/isNaN",
            "test/built-ins/ThrowTypeError",
            "test/built-ins/global",
            "test/built-ins/Error",
            "test/built-ins/NativeErrors",
            "test/built-ins/AggregateError",
            "test/built-ins/SuppressedError",
            "test/built-ins/Symbol",
            "test/built-ins/BigInt",
            "test/built-ins/Number",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js"))
        .collect();
    assert_eq!(cases.len(), 893);
    // Realm identity requires a second realm.
    let selected: Vec<_> = cases
        .into_iter()
        .filter(|p| !p.ends_with("realm.js"))
        .collect();
    assert_eq!(selected.len(), 859);
    run_suite("built-ins", &selected, "BOACAM_PRIMITIVE_REPORT", 3406)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_eval_builtin() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/eval",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js"))
        .collect();
    assert_eq!(cases.len(), 10);
    run_suite("built-ins", &cases, "BOACAM_EVAL_FN_REPORT", 40)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_eval_code() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/language/eval-code",
        ],
    )?;
    let mut cases = Vec::new();
    for path in names.split_terminator('\0').filter(|p| p.ends_with(".js")) {
        let source = pinned_input(&repo, &revision, path)?;
        let meta = metadata(&source)?;
        if path.ends_with("/indirect/realm.js")
            || meta
                .flags
                .iter()
                .any(|flag| matches!(flag.as_str(), "async" | "module"))
        {
            continue;
        }
        cases.push(path.strip_prefix("test/language/").unwrap());
    }
    assert_eq!(cases.len(), 294);
    run_suite("language", &cases, "BOACAM_EVAL_REPORT", 800)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_locale_methods() -> Result<(), String> {
    let cases = &[
        "Array/prototype/toLocaleString/calls-toLocaleString-number-elements.js",
        "Array/prototype/toLocaleString/invoke-element-tolocalestring.js",
        "BigInt/prototype/toLocaleString/builtin.js",
        "BigInt/prototype/toLocaleString/de-DE.js",
        "BigInt/prototype/toLocaleString/default-options-object-prototype.js",
        "BigInt/prototype/toLocaleString/en-US.js",
        "BigInt/prototype/toLocaleString/length.js",
        "BigInt/prototype/toLocaleString/name.js",
        "BigInt/prototype/toLocaleString/prop-desc.js",
        "BigInt/prototype/toLocaleString/returns-same-results-as-NumberFormat.js",
        "BigInt/prototype/toLocaleString/taint-Intl-NumberFormat.js",
        "BigInt/prototype/toLocaleString/this-value-invalid.js",
        "BigInt/prototype/toLocaleString/throws-same-exceptions-as-NumberFormat.js",
        "DateTimeFormat/constructor-options-calendar-future-fallback.js",
        "DateTimeFormat/constructor-options-order.js",
        "DateTimeFormat/prototype/formatRangeToParts/argument-to-integer.js",
        "DateTimeFormat/prototype/formatRangeToParts/date-same-returns-single-date.js",
        "DateTimeFormat/prototype/formatRangeToParts/en-US.js",
        "DateTimeFormat/prototype/formatRangeToParts/fractionalSecondDigits.js",
        "DurationFormat/constructor-options-order.js",
        "DurationFormat/prototype/format/taint-temporal-duration-prototype.js",
        "DurationFormat/prototype/format/temporal-duration-object-arg.js",
        "DurationFormat/prototype/formatToParts/taint-temporal-duration-prototype.js",
        "DurationFormat/prototype/formatToParts/temporal-duration-object-arg.js",
        "DurationFormat/prototype/formatToParts/formatToParts-style-default-en.js",
        "DurationFormat/prototype/formatToParts/formatToParts-style-digital-en.js",
        "DurationFormat/prototype/formatToParts/formatToParts-style-long-en.js",
        "DurationFormat/prototype/formatToParts/formatToParts-style-narrow-en.js",
        "DurationFormat/prototype/formatToParts/formatToParts-style-short-en.js",
        "Locale/constructor-unicode-extension-uvalue-true.js",
        "Locale/constructor-unicode-extension-uvalue-yes.js",
        "Number/prototype/toLocaleString/builtin.js",
        "Number/prototype/toLocaleString/default-options-object-prototype.js",
        "Number/prototype/toLocaleString/length.js",
        "Number/prototype/toLocaleString/returns-same-results-as-NumberFormat.js",
        "Number/prototype/toLocaleString/taint-Intl-NumberFormat.js",
        "Number/prototype/toLocaleString/this-number-value.js",
        "Number/prototype/toLocaleString/throws-same-exceptions-as-NumberFormat.js",
        "NumberFormat/constructor-option-read-order.js",
        "PluralRules/constructor-option-read-order.js",
        "String/prototype/toLocaleLowerCase/capital_I_with_dot.js",
        "String/prototype/toLocaleLowerCase/special_casing_Azeri.js",
        "String/prototype/toLocaleLowerCase/special_casing_Lithuanian.js",
        "String/prototype/toLocaleLowerCase/special_casing_Turkish.js",
        "String/prototype/toLocaleLowerCase/validates-all-locale-identifiers.js",
        "String/prototype/toLocaleUpperCase/special_casing_Azeri.js",
        "String/prototype/toLocaleUpperCase/special_casing_Lithuanian.js",
        "String/prototype/toLocaleUpperCase/special_casing_Turkish.js",
        "String/prototype/toLocaleUpperCase/validates-all-locale-identifiers.js",
        "TypedArray/prototype/toLocaleString/calls-toLocaleString-number-elements.js",
        "constructors-string-and-single-element-array.js",
        "constructors-taint-Object-prototype-2.js",
        "constructors-taint-Object-prototype.js",
        "default-locale-is-canonicalized.js",
        "default-locale-is-supported.js",
        "fallback-locales-are-supported.js",
        "language-tags-canonicalized.js",
        "language-tags-invalid.js",
        "language-tags-valid.js",
        "language-tags-with-underscore.js",
        "supportedLocalesOf-consistent-with-resolvedOptions.js",
        "supportedLocalesOf-default-locale-and-zxx-locale.js",
        "supportedLocalesOf-duplicate-elements-removed.js",
        "supportedLocalesOf-empty-and-undefined.js",
        "supportedLocalesOf-locales-arg-coered-to-object.js",
        "supportedLocalesOf-locales-arg-empty-array.js",
        "supportedLocalesOf-returned-array-elements-are-not-frozen.js",
        "supportedLocalesOf-taint-Array-2.js",
        "supportedLocalesOf-taint-Array.js",
        "supportedLocalesOf-test-option-localeMatcher.js",
        "supportedLocalesOf-throws-if-element-not-string-or-object.js",
        "supportedLocalesOf-unicode-extensions-ignored.js",
    ];
    run_suite("intl402", cases, "BOACAM_LOCALE_METHOD_REPORT", 288)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_tagged_templates() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/language/expressions/tagged-template",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/language/"))
        .filter(|p| p.ends_with(".js") && !p.ends_with("/cache-realm.js") && !p.contains("/tco-"))
        .collect();
    assert_eq!(cases.len(), 24);
    run_suite("language", &cases, "BOACAM_TAG_REPORT", 88)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_regexp_sets() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/RegExp/unicodeSets/generated",
            "test/built-ins/RegExp/property-escapes/generated/strings",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js"))
        .collect();
    assert_eq!(cases.len(), 142);
    run_suite("built-ins", &cases, "BOACAM_REGEXP_SET_REPORT", 526)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_regexp_operations() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/RegExp",
            "test/built-ins/RegExpStringIteratorPrototype",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        // The generated property and character-class tables need a
        // separate budget for exhaustive Unicode ranges.
        .filter(|p| {
            p.ends_with(".js")
                && !p.ends_with("-realm.js")
                && !p.contains("/generated/")
                && !p.contains("/CharacterClassEscapes/")
        })
        .collect();
    assert_eq!(cases.len(), 1289);
    run_suite("built-ins", &cases, "BOACAM_REGEXP_REPORT", 4810)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_array_operations() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Array",
            "test/built-ins/ArrayIteratorPrototype",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| {
            p.ends_with(".js") && !p.contains("-realm") && !p.starts_with("Array/fromAsync/")
        })
        .collect();
    assert_eq!(cases.len(), 3006);
    run_suite("built-ins", &cases, "BOACAM_ARRAY_REPORT", 11918)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_dataview() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/DataView",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js") && !p.starts_with("DataView/proto-from-ctor-realm"))
        .collect();
    assert_eq!(cases.len(), 558);
    run_suite("built-ins", &cases, "BOACAM_DATAVIEW_REPORT", 2232)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_string() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/String",
            "test/built-ins/StringIteratorPrototype",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js") && !p.ends_with("-realm.js"))
        .collect();
    assert_eq!(cases.len(), 1227);
    run_suite("built-ins", &cases, "BOACAM_STRING_REPORT", 4902)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_function_objects() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Function",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        // The separate source report checks toString. Thirteen scripts
        // require the Test262 host to create another realm.
        .filter(|p| {
            p.ends_with(".js")
                && !p.starts_with("Function/prototype/toString/")
                && !p.contains("-realm")
        })
        .collect();
    assert_eq!(cases.len(), 416);
    run_suite("built-ins", &cases, "BOACAM_FUNCTION_REPORT", 1414)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_shadow_realm() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/ShadowRealm",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|name| name.strip_prefix("test/built-ins/"))
        .filter(|name| name.ends_with(".js") && !name.ends_with("_FIXTURE.js"))
        // Four tests require module imports (#91).
        .filter(|name| {
            !matches!(
                name.rsplit('/').next(),
                Some(
                    "import-value.js"
                        | "throws-if-import-value-does-not-exist.js"
                        | "throws-typeerror-import-syntax-error.js"
                        | "throws-typeerror-import-throws.js"
                )
            )
        })
        .collect();
    assert_eq!(cases.len(), 60);
    run_suite("built-ins", &cases, "BOACAM_SHADOW_REPORT", 240)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_cross_realm() -> Result<(), String> {
    realm_suite("built-ins", 161, "BOACAM_REALM_REPORT", 642)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_cross_realm_intl() -> Result<(), String> {
    realm_suite("intl402", 11, "BOACAM_REALM_INTL_REPORT", 44)
}

fn realm_suite(directory: &str, scripts: usize, report: &str, checks: usize) -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let prefix = format!("{revision}:test/{directory}/");
    let names = git(
        &repo,
        &[
            "grep",
            "-lzF",
            "$262.createRealm",
            revision.as_str(),
            "--",
            &format!("test/{directory}/*.js"),
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix(&prefix))
        .filter(|p| {
            !p.starts_with("ShadowRealm/")
                && !p.starts_with("Promise/")
                && !p.starts_with("AsyncDisposableStack/")
                && !p.starts_with("Array/fromAsync/")
                // This fixture also resumes the generator via next() (#90).
                && *p != "AsyncGeneratorFunction/proto-from-ctor-realm-prototype.js"
        })
        .collect();
    assert_eq!(cases.len(), scripts);
    run_suite(directory, &cases, report, checks)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_async_function_objects() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Function/prototype/toString",
            "test/built-ins/AsyncGeneratorFunction",
            "test/built-ins/AsyncGeneratorPrototype/constructor.js",
            "test/built-ins/AsyncGeneratorPrototype/Symbol.toStringTag.js",
            "test/built-ins/AsyncIteratorPrototype/Symbol.asyncIterator",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        // Six constructor tests await jobs. Two use the second-realm hook.
        .filter(|p| p.ends_with(".js") && !p.contains("-realm"))
        .filter(|p| !p.starts_with("Function/") || p.to_ascii_lowercase().contains("async"))
        .filter(|p| {
            !p.starts_with("AsyncGeneratorFunction/invoked-as-")
                && !matches!(
                    *p,
                    "AsyncGeneratorFunction/instance-await-expr-in-param.js"
                        | "AsyncGeneratorFunction/instance-yield-expr-in-param.js"
                )
        })
        .collect();
    assert_eq!(cases.len(), 42);
    run_suite("built-ins", &cases, "BOACAM_ASYNC_SHAPE_REPORT", 168)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_atomic_agents() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "grep",
            "-lzF",
            "atomicsHelper.js",
            revision.as_str(),
            "--",
            "test/built-ins/Atomics/*.js",
        ],
    )?;
    let prefix = format!("{revision}:test/built-ins/");
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|name| name.strip_prefix(&prefix))
        .collect();
    assert_eq!(cases.len(), 112);
    run_suite("built-ins", &cases, "BOACAM_AGENT_REPORT", 448)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_atomic_waits() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Atomics/wait",
            "test/built-ins/Atomics/waitAsync",
        ],
    )?;
    let mut cases = Vec::new();
    for path in names.split_terminator('\0').filter(|p| p.ends_with(".js")) {
        let meta = metadata(&pinned_input(&repo, &revision, path)?)?;
        if meta
            .flags
            .iter()
            .any(|flag| matches!(flag.as_str(), "CanBlockIsTrue" | "async"))
            && !meta.includes.iter().any(|f| f == "atomicsHelper.js")
        {
            cases.push(
                path.strip_prefix("test/built-ins/")
                    .ok_or("invalid Atomics path")?,
            );
        }
    }
    assert_eq!(cases.len(), 19);
    run_suite("built-ins", &cases, "BOACAM_WAIT_REPORT", 76)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_async_language() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &["ls-tree", "-rz", "--name-only", &revision, "test/language"],
    )?;
    let prefix = format!("{revision}:");
    let flagged = |pattern: &str| -> Result<std::collections::HashSet<String>, String> {
        let files = git(
            &repo,
            &[
                "grep",
                "-lzE",
                pattern,
                &revision,
                "--",
                "test/language/*.js",
            ],
        )?;
        Ok(files
            .split_terminator('\0')
            .filter_map(|path| path.strip_prefix(&prefix))
            .map(str::to_owned)
            .collect())
    };
    let asynchronous = flagged("^flags:.*async")?;
    let modules = flagged("^flags:.*module")?;
    // Module evaluation, dynamic import and their fixtures require #91.
    // Include syntax tests without an async flag as well as scripts that
    // signal completion via $DONE but do not mention async in the path.
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter(|path| path.ends_with(".js") && !path.ends_with("_FIXTURE.js"))
        .filter(|path| {
            !modules.contains(*path)
                && (path.contains("async")
                    || path.contains("await")
                    || asynchronous.contains(*path))
        })
        .filter_map(|path| path.strip_prefix("test/language/"))
        .filter(|name| {
            !name.starts_with("import/")
                && !name.starts_with("module-code/")
                && !name.starts_with("expressions/dynamic-import/")
        })
        .collect();
    assert_eq!(cases.len(), 5988);
    run_suite("language", &cases, "BOACAM_ASYNC_LANGUAGE_REPORT", 21416)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_async_disposal() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/AsyncDisposableStack",
            "test/built-ins/DisposableStack",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| {
            p.ends_with(".js")
                && (p.starts_with("AsyncDisposableStack/")
                    || p.ends_with("this-does-not-have-internal-disposablestate-throws.js"))
        })
        .collect();
    assert_eq!(cases.len(), 109);
    run_suite("built-ins", &cases, "BOACAM_ASYNC_DISPOSAL_REPORT", 436)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_from_async() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Array/fromAsync",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js"))
        .collect();
    assert_eq!(cases.len(), 95);
    run_suite("built-ins", &cases, "BOACAM_FROM_ASYNC_REPORT", 372)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_async_iteration() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/AsyncGeneratorFunction",
            "test/built-ins/AsyncGeneratorPrototype",
            "test/built-ins/AsyncFromSyncIteratorPrototype",
            "test/built-ins/AsyncIteratorPrototype/Symbol.asyncDispose",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js"))
        .filter(|p| {
            !matches!(
                *p,
                "AsyncGeneratorPrototype/constructor.js"
                    | "AsyncGeneratorPrototype/Symbol.toStringTag.js"
            )
        })
        .filter(|p| {
            !p.starts_with("AsyncGeneratorFunction/")
                || p.starts_with("AsyncGeneratorFunction/invoked-as-")
                || matches!(
                    *p,
                    "AsyncGeneratorFunction/instance-await-expr-in-param.js"
                        | "AsyncGeneratorFunction/instance-yield-expr-in-param.js"
                        | "AsyncGeneratorFunction/proto-from-ctor-realm-prototype.js"
                )
        })
        .collect();
    assert_eq!(cases.len(), 100);
    run_suite("built-ins", &cases, "BOACAM_ASYNC_ITERATION_REPORT", 400)
}

/// Promise tests whose feature is still a proposal at this pin. They have their
/// own report, so their failures do not change the standard Promise gate.
fn is_promise_proposal(features: &[String]) -> bool {
    features.iter().any(|f| f == "await-dictionary")
}

/// Splits every Promise test at the pin into the standard and proposal sets.
fn promise_partition() -> Result<(Vec<String>, Vec<String>, usize), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Promise",
        ],
    )?;
    let (mut standard, mut proposal) = (Vec::new(), Vec::new());
    let mut total = 0;
    for path in names.split_terminator('\0').filter(|p| p.ends_with(".js")) {
        total += 1;
        let source = pinned_input(&repo, &revision, path)?;
        let name = path
            .strip_prefix("test/built-ins/")
            .ok_or_else(|| format!("unexpected Promise path {path}"))?
            .to_owned();
        if is_promise_proposal(&metadata(&source)?.features) {
            proposal.push(name);
        } else {
            standard.push(name);
        }
    }
    Ok((standard, proposal, total))
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_promise() -> Result<(), String> {
    let (standard, _, total) = promise_partition()?;
    assert_eq!(total, 732);
    assert_eq!(standard.len(), 643);
    let cases: Vec<&str> = standard.iter().map(String::as_str).collect();
    run_suite("built-ins", &cases, "BOACAM_PROMISE_REPORT", 2560)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_promise_proposals() -> Result<(), String> {
    let (_, proposal, total) = promise_partition()?;
    assert_eq!(total, 732);
    assert_eq!(proposal.len(), 89);
    let cases: Vec<&str> = proposal.iter().map(String::as_str).collect();
    run_suite("built-ins", &cases, "BOACAM_PROMISE_PROPOSAL_REPORT", 356)
}

/// Test262 reports an async outcome through print. A failure line carries the
/// error. Exactly one completion line and no failure line count as success.
fn async_completion(lines: &[String]) -> Result<(), String> {
    if let Some(failure) = lines
        .iter()
        .find(|l| l.starts_with("Test262:AsyncTestFailure:"))
    {
        return Err(failure.clone());
    }
    match lines
        .iter()
        .filter(|l| l.as_str() == "Test262:AsyncTestComplete")
        .count()
    {
        1 => Ok(()),
        // A rejection without a handler also ends here, because $DONE never runs.
        0 => Err("no $DONE completion after the checkpoint".into()),
        n => Err(format!("$DONE completed {n} times")),
    }
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_function_source() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Function/prototype/toString",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js") && !p.to_ascii_lowercase().contains("async"))
        .collect();
    assert_eq!(cases.len(), 59);
    run_suite("built-ins", &cases, "BOACAM_SOURCE_TEXT_REPORT", 236)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_prototypes() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/Object/prototype/__proto__",
            "test/built-ins/ThrowTypeError",
            "test/built-ins/Function/prototype",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js") && *p != "ThrowTypeError/distinct-cross-realm.js")
        .filter(|p| {
            p.strip_prefix("Function/prototype/").is_none_or(|name| {
                name.split_once('/').is_none_or(|(dir, _)| {
                    matches!(
                        dir,
                        "arguments" | "caller" | "caller-arguments" | "constructor"
                    )
                })
            })
        })
        .collect();
    assert_eq!(cases.len(), 49);
    run_suite("built-ins", &cases, "BOACAM_PROTOTYPE_REPORT", 196)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_uri() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/encodeURI",
            "test/built-ins/encodeURIComponent",
            "test/built-ins/decodeURI",
            "test/built-ins/decodeURIComponent",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js"))
        .collect();
    assert_eq!(cases.len(), 173);
    run_suite("built-ins", &cases, "BOACAM_URI_REPORT", 692)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_numeric_parsers() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/parseInt",
            "test/built-ins/parseFloat",
            "test/built-ins/Number/parseInt",
            "test/built-ins/Number/parseFloat",
            "test/built-ins/BigInt/parseInt",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter_map(|p| p.strip_prefix("test/built-ins/"))
        .filter(|p| p.ends_with(".js"))
        .collect();
    assert_eq!(cases.len(), 112);
    run_suite("built-ins", &cases, "BOACAM_NUMERIC_REPORT", 448)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_keyed() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let paths = [
        "Map",
        "Set",
        "MapIteratorPrototype",
        "SetIteratorPrototype",
        "WeakMap",
        "WeakSet",
        "WeakRef",
        "FinalizationRegistry",
        "Object/groupBy",
    ]
    .map(|p| format!("test/built-ins/{p}"));
    let mut args = vec!["ls-tree", "-rz", "--name-only", revision.as_str()];
    args.extend(paths.iter().map(String::as_str));
    let names = git(&repo, &args)?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter(|p| p.ends_with(".js"))
        .map(|p| p.strip_prefix("test/built-ins/").unwrap())
        .collect();
    assert_eq!(cases.len(), 925);
    // Constructor prototype fallback in these six cases requires a second realm.
    let selected: Vec<_> = cases
        .into_iter()
        .filter(|p| !p.ends_with("/proto-from-ctor-realm.js"))
        .collect();
    assert_eq!(selected.len(), 919);
    run_suite("built-ins", &selected, "BOACAM_KEYED_REPORT", 3664)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_buffer_constructors() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/TypedArray",
            "test/built-ins/TypedArrayConstructors",
            "test/built-ins/ArrayBuffer",
            "test/built-ins/SharedArrayBuffer",
        ],
    )?;
    // The immutable buffer and typed array prototype suites run separately.
    let immutable = git(
        &repo,
        &[
            "grep",
            "-lzF",
            "immutable-arraybuffer",
            revision.as_str(),
            "--",
            "test/built-ins/*.js",
        ],
    )?;
    let covered: std::collections::HashSet<_> = immutable
        .split_terminator('\0')
        .filter_map(|path| path.strip_prefix(&format!("{revision}:")))
        .collect();
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter(|path| {
            path.ends_with(".js")
                && !path.contains("-realm")
                && !path.starts_with("test/built-ins/TypedArray/prototype/")
                && !covered.contains(path)
        })
        .map(|path| path.strip_prefix("test/built-ins/").unwrap())
        .collect();
    assert_eq!(cases.len(), 1048);
    run_suite("built-ins", &cases, "BOACAM_BUFFER_REPORT", 4132)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_typed() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/built-ins/TypedArray/prototype",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .filter(|path| path.ends_with(".js"))
        .map(|path| path.strip_prefix("test/built-ins/").unwrap())
        .collect();
    assert_eq!(cases.len(), 1411);
    run_suite("built-ins", &cases, "BOACAM_TYPED_REPORT", 5612)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_codec() -> Result<(), String> {
    feature_suite("uint8array-base64", 70, "BOACAM_CODEC_REPORT", 280)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_immutable() -> Result<(), String> {
    feature_suite("immutable-arraybuffer", 67, "BOACAM_IMMUTABLE_REPORT", 260)
}

fn feature_suite(feature: &str, scripts: usize, report: &str, checks: usize) -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "grep",
            "-lzF",
            feature,
            revision.as_str(),
            "--",
            "test/built-ins/*.js",
        ],
    )?;
    let cases: Vec<_> = names
        .split_terminator('\0')
        .map(|path| {
            path.strip_prefix(&format!("{revision}:test/built-ins/"))
                .unwrap()
        })
        .collect();
    assert_eq!(cases.len(), scripts);
    run_suite("built-ins", &cases, report, checks)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_classes() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/language/statements/class/accessor-name-inst",
            "test/language/statements/class/accessor-name-static",
            "test/language/statements/class/arguments",
            "test/language/statements/class/definition",
            "test/language/statements/class/method",
            "test/language/statements/class/method-static",
            "test/language/statements/class/name-binding",
            "test/language/statements/class/strict-mode",
            "test/language/statements/class/subclass",
            "test/language/statements/class/subclass-builtins",
            "test/language/statements/class/super",
        ],
    )?;
    let omitted = &[
        "definition/class-method-returns-promise.js",
        "definition/methods-async-super-call-body.js",
        "definition/methods-async-super-call-param.js",
        "subclass/builtin-objects/Promise/regular-subclassing.js",
        "subclass/builtin-objects/Promise/super-must-be-called.js",
        "subclass/superclass-async-function.js",
        "subclass/superclass-async-generator-function.js",
        "subclass-builtins/subclass-Promise.js",
    ];
    let cases: Vec<_> = names
        .split('\0')
        .filter_map(|p| p.strip_prefix("test/language/"))
        .filter(|p| {
            p.ends_with(".js") && !omitted.contains(&p.trim_start_matches("statements/class/"))
        })
        .collect();
    assert_eq!(cases.len(), 310);
    run_suite("language", &cases, "BOACAM_CLASS_REPORT", 1144)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_elements() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/language/statements/class/elements",
            "test/language/expressions/class/elements",
            "test/language/expressions/in",
        ],
    )?;
    let cases: Vec<_> = names
        .split('\0')
        .filter_map(|p| p.strip_prefix("test/language/"))
        .filter(|p| {
            p.ends_with(".js")
                && (!p.starts_with("expressions/in/")
                    || p.starts_with("expressions/in/private-field-"))
        })
        .collect();
    assert_eq!(cases.len(), 3082);
    let mut selected = Vec::new();
    for path in cases {
        let source = pinned_input(&repo, &revision, &format!("test/language/{path}"))?;
        let meta = metadata(&source)?;
        // Preserve syntax checks even when the corresponding execution
        // feature is pending.
        if meta.negative.is_none()
            && (meta
                .flags
                .iter()
                .any(|v| matches!(v.as_str(), "async" | "module"))
                || meta
                    .features
                    .iter()
                    .any(|v| v.contains("async") || v.contains("Promise")))
        {
            continue;
        }
        selected.push(path);
    }
    assert_eq!(selected.len(), 2352);
    run_suite("language", &selected, "BOACAM_ELEMENT_REPORT", 7912)
}

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_patterns() -> Result<(), String> {
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    let revision = baseline_revision()?;
    let names = git(
        &repo,
        &[
            "ls-tree",
            "-rz",
            "--name-only",
            revision.as_str(),
            "test/language/expressions/assignment/destructuring",
            "test/language/expressions/assignment/dstr",
            "test/language/statements/let/dstr",
            "test/language/statements/const/dstr",
            "test/language/statements/variable/dstr",
            "test/language/statements/try/dstr",
            "test/language/statements/for/dstr",
            "test/language/statements/for-of/dstr",
        ],
    )?;
    let cases: Vec<_> = names
        .split('\0')
        .filter_map(|path| path.strip_prefix("test/language/"))
        .filter(|path| path.ends_with(".js"))
        .collect();
    assert_eq!(cases.len(), 1606);
    run_suite("language", &cases, "BOACAM_PATTERN_REPORT", 5828)
}

fn locale_combinations(path: &str) -> bool {
    matches!(
        path,
        "fallback-locales-are-supported.js"
            | "supportedLocalesOf-consistent-with-resolvedOptions.js"
            | "supportedLocalesOf-unicode-extensions-ignored.js"
    )
}

fn supplementary_uri_test(path: &str) -> bool {
    matches!(
        path,
        "decodeURI/S15.1.3.1_A2.5_T1.js" | "decodeURIComponent/S15.1.3.2_A2.5_T1.js"
    )
}

fn exhaustive_buffer_test(path: &str) -> bool {
    matches!(
        path,
        "TypedArrayConstructors/internals/DefineOwnProperty/immutable-buffer.js"
            | "ArrayBuffer/prototype/sliceToImmutable/argument-coercion.js"
            | "TypedArray/prototype/copyWithin/coerced-values-end-detached.js"
            | "TypedArray/prototype/copyWithin/coerced-values-end-detached-prototype.js"
            | "TypedArray/prototype/copyWithin/coerced-values-start-detached.js"
    )
}

fn baseline_revision() -> Result<String, String> {
    Ok(compat::pins()?
        .corpus
        .into_iter()
        .find(|c| c.id == "test262")
        .ok_or("missing Test262 pin")?
        .revision)
}

fn suite_revision(report_var: &str) -> Result<String, String> {
    if report_var == "BOACAM_DATETIME_INTL_REPORT" {
        // This revision corrects links.js without changing the harness.
        Ok("61dc4de40b466df629a796773055b825e7a9e8fe".into())
    } else {
        baseline_revision()
    }
}

// Read exact blob bytes. Git checkout filters can change line terminators,
// and a concurrent checkout can change HEAD after the report starts.
pub(super) fn pinned_input(
    repo: &std::path::Path,
    revision: &str,
    path: &str,
) -> Result<String, String> {
    let blob = std::process::Command::new("git")
        .arg("--no-replace-objects")
        .arg("-C")
        .arg(repo)
        .args(["cat-file", "blob", &format!("{revision}:{path}")])
        .output()
        .map_err(super::err)?;
    if !blob.status.success() {
        return Err(format!("cannot read Test262 {revision}:{path}"));
    }
    String::from_utf8(blob.stdout).map_err(super::err)
}

fn run_suite(
    directory: &str,
    cases: &[&str],
    report_var: &str,
    expected: usize,
) -> Result<(), String> {
    let revision = suite_revision(report_var)?;
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    assert_eq!(git(&repo, &["rev-parse", "HEAD"])?, revision);
    let mut report =
        fs::File::create_new(env::var_os(report_var).ok_or_else(|| format!("set {report_var}"))?)
            .map_err(super::err)?;
    writeln!(report, "revision\t{revision}").map_err(super::err)?;
    let read = |path: &str| pinned_input(&repo, &revision, path);
    let sta = read("harness/sta.js")?;
    let assert_js = read("harness/assert.js")?;
    // All variants use independent realms. Keep the report in corpus
    // order even when a later script finishes first.
    // Only job-aware suites accept the async flag. Their outcome is read
    // from print. One Promise test also needs a second realm.
    let async_suite = matches!(
        report_var,
        "BOACAM_PROMISE_REPORT"
            | "BOACAM_PROMISE_PROPOSAL_REPORT"
            | "BOACAM_ASYNC_ITERATION_REPORT"
            | "BOACAM_FROM_ASYNC_REPORT"
            | "BOACAM_ASYNC_DISPOSAL_REPORT"
            | "BOACAM_ASYNC_LANGUAGE_REPORT"
            | "BOACAM_WAIT_REPORT"
            | "BOACAM_AGENT_REPORT"
    );
    let cross_realm = async_suite
        || matches!(
            report_var,
            "BOACAM_REALM_REPORT" | "BOACAM_REALM_INTL_REPORT" | "BOACAM_SHADOW_REPORT"
        );
    let parallel = cross_realm
        || matches!(
            report_var,
            "BOACAM_IMMUTABLE_REPORT"
                | "BOACAM_REGEXP_REPORT"
                | "BOACAM_REGEXP_SET_REPORT"
                | "BOACAM_ARRAY_REPORT"
                | "BOACAM_STRING_REPORT"
                | "BOACAM_OBJECT_REPORT"
                | "BOACAM_DATETIME_INTL_REPORT"
                | "BOACAM_DATAVIEW_REPORT"
                | "BOACAM_BUFFER_REPORT"
                | "BOACAM_TYPED_REPORT"
                | "BOACAM_ITERATOR_REPORT"
                | "BOACAM_NUMERIC_REPORT"
                | "BOACAM_URI_REPORT"
                | "BOACAM_LOCALE_METHOD_REPORT"
        );
    let threads = if parallel {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(6))
    } else {
        1
    };
    let mut tasks = Vec::new();
    for path in cases {
        if matches!(
            *path,
            "parseFloat/S15.1.2.3_A6.js" | "parseInt/S15.1.2.2_A8.js"
        ) || locale_combinations(path)
            || supplementary_uri_test(path)
            || exhaustive_buffer_test(path)
            || matches!(
                *path,
                "Iterator/zip/basic-longest.js" | "Iterator/zipKeyed/basic-longest.js"
            )
        {
            tasks.extend([(path, Some(false)), (path, Some(true))]);
        } else {
            tasks.push((path, None));
        }
    }
    let run = |(path, mode): (&&str, Option<bool>)| -> Result<_, String> {
        let mut report = Vec::new();
        let mut count = 0;
        let mut failures = 0;
        let mut parse_cases = 0;
        let source = read(&format!("test/{directory}/{path}"))?;
        let meta = metadata(&source)?;
        let negative_runtime = meta.negative.as_ref().and_then(|(stage, error)| {
            match (report_var, stage.as_str(), error.as_str()) {
                ("BOACAM_EVAL_REPORT", "runtime", "SyntaxError")
                | ("BOACAM_ASYNC_LANGUAGE_REPORT", "runtime", "ReferenceError") => {
                    Some(error.as_str())
                }
                _ => None,
            }
        });
        assert!(
            (negative_runtime.is_some()
                || meta
                    .negative
                    .as_ref()
                    .is_none_or(|(stage, error)| stage == "parse"
                        && error == "SyntaxError"
                        && meta.includes.is_empty()))
                && meta.includes.iter().all(|f| matches!(
                    f.as_str(),
                    "compareArray.js"
                        | "proxyTrapsHelper.js"
                        | "compareIterator.js"
                        | "regExpUtils.js"
                        | "propertyHelper.js"
                        | "isConstructor.js"
                        | "testIntl.js"
                        | "testIntlNumberFormat.js"
                        | "dateConstants.js"
                        | "assertRelativeDateMs.js"
                        | "decimalToHexString.js"
                        | "deepEqual.js"
                        | "wellKnownIntrinsicObjects.js"
                        | "nativeFunctionMatcher.js"
                        | "testAtomics.js"
                        | "testTypedArray.js"
                        | "iteratorZipUtils.js"
                        | "temporalHelpers.js"
                        | "resizableArrayBufferUtils.js"
                        | "byteConversionValues.js"
                        | "detachArrayBuffer.js"
                        | "nativeErrors.js"
                        | "promiseHelper.js"
                        | "nans.js"
                ) || (async_suite
                    && f.as_str() == "asyncHelpers.js")
                    || (report_var == "BOACAM_AGENT_REPORT" && f == "atomicsHelper.js"))
                && meta.flags.iter().all(|f| matches!(
                    f.as_str(),
                    "onlyStrict" | "noStrict" | "CanBlockIsFalse" | "generated"
                ) || (async_suite && f.as_str() == "async")
                    || (report_var == "BOACAM_WAIT_REPORT" && f == "CanBlockIsTrue")),
            "unsupported metadata for {path}"
        );
        let mut scripts = vec![("sta", sta.as_str()), ("assert", assert_js.as_str())];
        if meta
            .includes
            .iter()
            .any(|file| file == "detachArrayBuffer.js")
        {
            scripts.push((
                "host",
                if cross_realm {
                    "$262.detachArrayBuffer=detachArrayBuffer;"
                } else {
                    "var $262 = {detachArrayBuffer: detachArrayBuffer};"
                },
            ));
        }
        // Test262 loads doneprintHandle.js before the includes of an async test.
        let is_async = meta.flags.iter().any(|f| f.as_str() == "async");
        let done_print = if is_async {
            Some(read("harness/doneprintHandle.js")?)
        } else {
            None
        };
        if let Some(done) = &done_print {
            scripts.push(("doneprintHandle", done.as_str()));
        }
        let includes = meta
            .includes
            .iter()
            .map(|name| read(&format!("harness/{name}")))
            .collect::<Result<Vec<_>, _>>()?;
        for (name, source) in meta.includes.iter().zip(&includes) {
            scripts.push((name.as_str(), source.as_str()));
        }
        for strict in variants(&meta.flags) {
            if mode.is_some_and(|m| m != strict) {
                continue;
            }
            let input = test_source(&source, strict, false);
            if meta.negative.is_some() && negative_runtime.is_none() {
                // Compile only. A harness or runtime exception cannot satisfy
                // a negative test for a syntax error in the input itself.
                let source =
                    Source::from_utf8(input.as_bytes()).map_err(|e| format!("{path}: {e}"))?;
                let status = match compile(&source, Goal::Script) {
                    Err(Error::Syntax { .. }) => "pass",
                    Err(error) => {
                        eprintln!("{path} strict={strict}: {error:?}");
                        failures += 1;
                        "compiler-error"
                    }
                    Ok(_) => {
                        failures += 1;
                        "accepted-invalid"
                    }
                };
                writeln!(
                    report,
                    "{status}\t{path}\tstrict={strict}\tphase=parse\texpected=SyntaxError"
                )
                .map_err(super::err)?;
                count += 1;
                parse_cases += 1;
                continue;
            }
            for stress_gc in [false, true] {
                let mut limits = Limits {
                    stress_gc,
                    ..Limits::default()
                };
                if matches!(
                    *path,
                    "Array/prototype/concat/Array.prototype.concat_large-typed-array.js"
                        | "Array/prototype/concat/Array.prototype.concat_small-typed-array.js"
                ) {
                    // Compare spread and unspread results across up to six
                    // typed constructors with 4,000 entries per result.
                    limits.instructions = 16_000_000;
                    limits.entries = 1_000_000;
                    limits.timeout = std::time::Duration::from_secs(300);
                }
                if stress_gc && *path == "Array/prototype/sort/stability-2048-elements.js" {
                    // Keep the 2,048 records live through every comparison.
                    limits.timeout = std::time::Duration::from_secs(240);
                }
                if *path == "RegExp/character-class-escape-non-whitespace.js" {
                    // The script runs one replacement for every UTF-16 unit.
                    limits.instructions = 64_000_000;
                    limits.entries = 4_000_000;
                    limits.text_units = 64 * 1024 * 1024;
                    limits.loop_iterations = 1_000_000;
                    limits.timeout = std::time::Duration::from_secs(1200);
                }
                if *path == "RegExp/S15.10.2_A1_T1.js" {
                    // Match the XML sample against every component pattern.
                    limits.instructions = 64_000_000;
                    limits.timeout = std::time::Duration::from_secs(120);
                }
                // The reference loop appends one unit 10,000 times. It
                // allocates 50,005,000 units before calling repeat.
                if *path == "String/prototype/repeat/repeat-string-n-times.js" {
                    limits.text_units = 64 * 1024 * 1024;
                }
                // Exhaustive compound units and the cross-locale rounding
                // matrix each exceed the default script instruction budget.
                if matches!(
                    *path,
                    "NumberFormat/constructor-unit.js"
                        | "NumberFormat/prototype/format/units.js"
                        | "NumberFormat/prototype/format/format-significant-digits-rounding-magnitude.js"
                ) {
                    limits.instructions = 4_000_000;
                    limits.entries = 524_288;
                    limits.timeout = std::time::Duration::from_secs(60);
                }
                // Enumerate all 26^3 currency codes and check membership
                // in the sorted array for each code.
                if *path == "Intl/supportedValuesOf/currencies-accepted-by-DisplayNames.js" {
                    limits.instructions = 18_000_000;
                    limits.entries = 524_288;
                    limits.timeout = std::time::Duration::from_secs(180);
                }
                // These scripts inspect each UTF-16 index in multilingual
                // strings and run the assertion helpers for each result.
                if matches!(
                    *path,
                    "Segmenter/prototype/segment/containing/iswordlike.js"
                        | "Segmenter/prototype/segment/containing/word-iswordlike.js"
                        | "Segmenter/prototype/segment/segment-grapheme-iterable.js"
                ) {
                    limits.instructions = 6_000_000;
                    limits.timeout = std::time::Duration::from_secs(120);
                }
                // testIntl.js nests five forEach loops and a replacement
                // callback for 42 option combinations and 20 locale pairs.
                if *path == "NumberFormat/test-option-roundingPriority-mixed-options.js" {
                    limits.instructions = 16_000_000;
                    limits.nested_callbacks = 16;
                    limits.loop_iterations = 200_000;
                    limits.entries = 2_000_000;
                    limits.text_units = 32 * 1024 * 1024;
                    limits.timeout = std::time::Duration::from_secs(240);
                }
                if matches!(
                    report_var,
                    "BOACAM_DATETIME_INTL_REPORT" | "BOACAM_PARTIAL_INTL_REPORT"
                ) && stress_gc
                {
                    // Date-time arithmetic tables cover every calendar and
                    // exercise the same forced collections as PlainDate.
                    limits.timeout = std::time::Duration::from_secs(90);
                }
                if matches!(
                    report_var,
                    "BOACAM_TEMPORAL_INTL_REPORT" | "BOACAM_DATETIME_INTL_REPORT"
                ) {
                    // Enumerate 2,101 Hebrew years or each day of a year for
                    // every non-ISO calendar in the pinned data.
                    if matches!(
                        *path,
                        "Temporal/PlainDate/from/hebrew-keviah.js"
                            | "Temporal/PlainDate/prototype/dayOfYear/non-iso-calendar-basic.js"
                            | "Temporal/PlainDateTime/prototype/dayOfYear/non-iso-calendar-basic.js"
                            | "Temporal/ZonedDateTime/prototype/dayOfYear/non-iso-calendar-basic.js"
                    ) {
                        limits.instructions = 8_000_000;
                        limits.timeout = std::time::Duration::from_secs(240);
                    } else if stress_gc
                        && (*path == "Temporal/PlainDate/from/persian-new-year-dates.js"
                            || path.starts_with("Temporal/PlainDate/prototype/since/basic-")
                            || path.starts_with("Temporal/PlainDate/prototype/until/basic-"))
                    {
                        limits.timeout = std::time::Duration::from_secs(90);
                    }
                }
                if *path == "Temporal/ZonedDateTime/prototype/equals/canonical-not-equal.js" {
                    // Compare each distinct pair of primary time zone identifiers.
                    limits.instructions = 64_000_000;
                    limits.entries = 4_000_000;
                    limits.text_units = 64 * 1024 * 1024;
                    limits.loop_iterations = 1_000_000;
                    limits.timeout = std::time::Duration::from_secs(1200);
                }
                if stress_gc
                    && matches!(
                        *path,
                        "DateTimeFormat/prototype/formatRangeToParts/temporal-objects-resolved-time-zone.js"
                            | "DateTimeFormat/prototype/formatToParts/temporal-objects-resolved-time-zone.js"
                    )
                {
                    // Deep part comparisons force over 400,000 collections per run.
                    limits.timeout = std::time::Duration::from_secs(90);
                }
                // Compare every month from 1950 through 2050 across
                // multiple calendars, including leap months.
                if matches!(
                    *path,
                    "DateTimeFormat/prototype/formatToParts/compare-to-temporal-lunisolar.js"
                        | "DateTimeFormat/prototype/formatToParts/compare-to-temporal.js"
                ) {
                    limits.instructions = 64_000_000;
                    limits.entries = 2_000_000;
                    limits.text_units = 64 * 1024 * 1024;
                    limits.timeout = std::time::Duration::from_secs(1200);
                }
                // Both equal-epoch tests check all 55 unit pairs at three
                // instants in four zones, including all ten duration fields.
                if matches!(
                    *path,
                    "Temporal/ZonedDateTime/prototype/since/same-epoch-nanoseconds.js"
                        | "Temporal/ZonedDateTime/prototype/until/same-epoch-nanoseconds.js"
                ) {
                    limits.instructions = 4_000_000;
                    limits.timeout = std::time::Duration::from_secs(90);
                }
                // The date arithmetic tables trigger over 300,000 collections
                // per stress run. Keep the normal instruction and heap limits.
                if stress_gc
                    && matches!(
                        *path,
                        "Temporal/PlainDate/prototype/since/basic-arithmetic.js"
                            | "Temporal/PlainDate/prototype/until/basic-arithmetic.js"
                    )
                {
                    limits.timeout = std::time::Duration::from_secs(90);
                }
                // Concurrent stress runs share CPU time. Keep the same
                // instruction budget for the immutable buffer checks.
                if report_var == "BOACAM_IMMUTABLE_REPORT" && stress_gc {
                    limits.timeout = std::time::Duration::from_secs(90);
                }
                if stress_gc
                    && matches!(
                        *path,
                        "Object/defineProperties/typedarray-backed-by-resizable-buffer.js"
                            | "Object/defineProperty/typedarray-backed-by-resizable-buffer.js"
                    )
                {
                    // Each script forces more than half a million collections.
                    limits.timeout = std::time::Duration::from_secs(90);
                }
                if matches!(report_var, "BOACAM_TYPED_REPORT" | "BOACAM_BUFFER_REPORT") {
                    // Test262 repeats cases across element types and buffer modes.
                    limits.instructions = 16_000_000;
                    limits.entries = 2_000_000;
                    limits.text_units = 32 * 1024 * 1024;
                    limits.loop_iterations = 200_000;
                    limits.timeout = std::time::Duration::from_secs(300);
                }
                if *path == "Math/sqrt/results.js" && stress_gc {
                    // The test retains 1,000 pairs through over 200,000 collections.
                    limits.timeout = std::time::Duration::from_secs(120);
                }
                if stress_gc
                    && (report_var == "BOACAM_LOCALE_METHOD_REPORT"
                        || *path == "Intl/getCanonicalLocales/invalid-tags.js")
                {
                    // Permit CPU contention during parallel language tag checks.
                    limits.timeout = std::time::Duration::from_secs(90);
                }
                if locale_combinations(path) {
                    // getLocaleSupportInfo constructs each formatter for
                    // 640 language, script and region combinations.
                    limits.instructions = 64_000_000;
                    limits.entries = 4_000_000;
                    limits.text_units = 64 * 1024 * 1024;
                    limits.loop_iterations = 1_000_000;
                    limits.timeout = std::time::Duration::from_secs(900);
                }
                if *path == "Function/prototype/toString/built-in-function-object.js" {
                    // Recursively visit the realm's intrinsic objects. The
                    // matcher checks each name against Unicode regexps.
                    limits.instructions = 800_000_000;
                    limits.entries = 4_000_000;
                    limits.nested_callbacks = 16;
                    limits.loop_iterations = 1_000_000;
                    limits.text_units = 128 * 1024 * 1024;
                    limits.timeout = std::time::Duration::from_secs(1800);
                }
                if report_var == "BOACAM_URI_REPORT" {
                    // The largest UTF-8 tests iterate over every scalar in
                    // the supplementary planes. Each invokes the JS harness.
                    let large = supplementary_uri_test(path);
                    limits.instructions = if large { 1_000_000_000 } else { 80_000_000 };
                    limits.loop_iterations = if large { 8_000_000 } else { 500_000 };
                    limits.text_units = if large {
                        512 * 1024 * 1024
                    } else {
                        64 * 1024 * 1024
                    };
                    limits.entries = if large { 32_000_000 } else { 4_000_000 };
                    limits.timeout =
                        std::time::Duration::from_secs(if large { 10800 } else { 1800 });
                }
                if report_var == "BOACAM_NUMERIC_REPORT"
                    && meta.includes.iter().any(|n| n == "decimalToHexString.js")
                {
                    // Exhaustive suffix checks iterate over all 65,536 UTF-16 units.
                    limits.instructions = 32_000_000;
                    limits.loop_iterations = 100_000;
                    limits.text_units = 16 * 1024 * 1024;
                    limits.timeout = std::time::Duration::from_secs(600);
                }
                // The zip helper generates every prefix combination of
                // three four-element inputs for several modes and paddings.
                if meta.includes.iter().any(|n| n == "iteratorZipUtils.js") {
                    limits.instructions = 100_000_000;
                    limits.entries = 4_000_000;
                    limits.text_units = 64 * 1024 * 1024;
                    limits.nested_callbacks = 16;
                    limits.timeout = std::time::Duration::from_secs(1800);
                }
                // Exhaustive descriptor combinations, pairwise slice bounds
                // and 10,000-element sources across buffer modes.
                if exhaustive_buffer_test(path) {
                    limits.instructions = 100_000_000;
                    limits.entries = 8_000_000;
                    limits.text_units = 128 * 1024 * 1024;
                    limits.loop_iterations = 2_000_000;
                    limits.timeout = std::time::Duration::from_secs(1200);
                }
                let keyed = async_suite && is_promise_proposal(&meta.features);
                let agents = report_var == "BOACAM_AGENT_REPORT";
                if agents {
                    // The helper polls the coordination index while worker threads start.
                    limits.timeout = std::time::Duration::from_secs(20);
                    limits.loop_iterations = 1_000_000;
                    limits.instructions = 32_000_000;
                }
                let mut runtime = if agents
                    || report_var == "BOACAM_WAIT_REPORT"
                        && meta.flags.iter().any(|flag| flag == "CanBlockIsTrue")
                {
                    Runtime::test262_worker(limits)
                } else if keyed {
                    Runtime::with_await_dictionary_proposal(limits)
                } else {
                    Runtime::new(limits)
                }
                .unwrap();
                let proposal = if meta
                    .features
                    .iter()
                    .any(|f| f == "nonextensible-applies-to-private")
                {
                    runtime.enable_private_extensibility_proposal();
                    "\tproposal=nonextensible-applies-to-private"
                } else if meta.features.iter().any(|f| f == "canonical-tz")
                    && path.starts_with("DateTimeFormat/")
                {
                    runtime.enable_zone_link_preservation_proposal();
                    "\tproposal=canonical-tz"
                } else if keyed {
                    "\tproposal=await-dictionary"
                } else {
                    ""
                };
                if cross_realm {
                    runtime.install_test262_realms().unwrap();
                }
                let worker_failure = agents.then(|| runtime.install_test262_agents().unwrap());
                if meta
                    .includes
                    .iter()
                    .any(|name| name == "detachArrayBuffer.js")
                {
                    runtime
                        .register("detachArrayBuffer", |cb| {
                            if cb.detach_array_buffer(0) {
                                Response::Primitive(ScriptValue::Undefined)
                            } else {
                                Response::Throw(0)
                            }
                        })
                        .unwrap();
                }
                // Synchronous Test262 scripts can refer to the shell print
                // function. Assertions and exceptions determine success.
                // Async scripts report their outcome through the same function.
                let printed = std::rc::Rc::new(std::cell::RefCell::new(Vec::<String>::new()));
                let sink = printed.clone();
                runtime
                    .register("print", move |cb| {
                        if is_async
                            && let Some(ScriptValue::String(line)) = cb.argument(0)
                            && line.starts_with("Test262:AsyncTest")
                        {
                            sink.borrow_mut().push(line);
                        }
                        Response::Primitive(ScriptValue::Undefined)
                    })
                    .unwrap();
                let monitor = runtime.monitor();
                let mut realm = runtime.into_realm();
                let mut status = "pass";
                for (phase, script) in scripts.iter().copied().chain([("runtime", input.as_str())])
                {
                    let outcome = realm.evaluate_script(script);
                    if phase == "runtime"
                        && let Some(expected_error) = negative_runtime
                    {
                        if outcome.is_err()
                            && monitor.stats().uncaught_native == Some(expected_error)
                        {
                            continue;
                        }
                        eprintln!("{path} expected runtime {expected_error}, got {outcome:?}");
                        failures += 1;
                        status = phase;
                        break;
                    }
                    if let Err(e) = outcome {
                        eprintln!("{path} {phase} strict={strict} stress={stress_gc}: {e:?}");
                        failures += 1;
                        status = phase;
                        break;
                    }
                }
                // Join workers before accepting a successful main script.
                drop(realm);
                if status == "pass"
                    && let Some(reason) = worker_failure.as_ref().and_then(|cell| cell.get())
                {
                    eprintln!("{path} worker strict={strict} stress={stress_gc}: {reason}");
                    failures += 1;
                    status = "worker";
                }
                // evaluate_script already performed the checkpoint for this turn.
                if status == "pass"
                    && is_async
                    && let Err(reason) = async_completion(&printed.borrow())
                {
                    eprintln!(
                        "{path} async strict={strict} stress={stress_gc}: {reason} (unhandled rejections: {})",
                        monitor.stats().unhandled_rejections
                    );
                    failures += 1;
                    status = "async";
                }
                let stats = monitor.stats();
                writeln!(report,"{status}\t{path}\tstrict={strict}\tstress={stress_gc}\tsteps={}\tcollections={}\ttext_limit={}\ttext_units={}{proposal}",stats.steps,stats.collections,limits.text_units,stats.text_units).map_err(super::err)?;
                count += 1;
            }
        }
        Ok((report, count, failures, parse_cases))
    };
    let mut count = 0;
    let mut failures = 0;
    let mut parse_cases = 0;
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut rows = std::collections::BTreeMap::new();
    let worker = |sender: std::sync::mpsc::Sender<_>| {
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(&task) = tasks.get(i) else { break };
            if sender.send((i, run(task))).is_err() {
                break;
            }
        }
    };
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let tx = sender.clone();
            let worker = &worker;
            scope.spawn(move || worker(tx));
        }
        drop(sender);
        let mut cursor = 0;
        for (i, row) in receiver {
            rows.insert(i, row);
            while let Some(result) = rows.remove(&cursor) {
                let (bytes, n, failed, parsed) = result?;
                report.write_all(&bytes).map_err(super::err)?;
                count += n;
                failures += failed;
                parse_cases += parsed;
                cursor += 1;
            }
        }
        Ok::<_, String>(())
    })?;
    println!(
        "Test262 {directory}: {} scripts, {count} checks ({parse_cases} parse only), {failures} failures",
        cases.len()
    );
    assert_eq!(count, expected);
    assert_eq!(failures, 0);
    Ok(())
}

#[test]
fn boacam_job_order_matches_reference_shells() {
    let source = include_str!("../../compat/testdata/async-order.js");
    let expected =
        "generator, get, sync, assimilate, caught reason, finally, resolved 3, yield 1, return 2";
    for stress_gc in [false, true] {
        let mut rt = Runtime::new(Limits {
            stress_gc,
            ..Limits::default()
        })
        .unwrap();
        let lines = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let output = lines.clone();
        rt.register("print", move |cb| {
            output.borrow_mut().push(cb.argument(0));
            Response::Primitive(ScriptValue::Undefined)
        })
        .unwrap();
        let monitor = rt.monitor();
        rt.into_realm().evaluate_script(source).unwrap();
        assert_eq!(
            *lines.borrow(),
            vec![Some(ScriptValue::String(expected.into()))]
        );
        assert_eq!(monitor.stats().unhandled_rejections, 0);
        assert_eq!(monitor.stats().pending_jobs, 0);
    }
}

#[test]
fn require_one_async_completion_and_no_failure() {
    let success = "Test262:AsyncTestComplete".to_owned();
    let error = "Test262:AsyncTestFailure:Test262Error: failed".to_owned();
    assert!(async_completion(&[]).is_err());
    assert!(async_completion(std::slice::from_ref(&success)).is_ok());
    assert!(async_completion(&[success.clone(), success.clone()]).is_err());
    assert_eq!(
        async_completion(&[success, error.clone()]).unwrap_err(),
        error
    );
}

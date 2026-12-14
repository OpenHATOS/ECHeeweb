//! Regression tests for `observation::validate`. Each test names the rule it guards.
use super::Phase;
use super::observation::validate;
use serde_json::{Value, json};

fn accepts(graph: Value) {
    assert_eq!(validate(&graph, &Phase::None), Ok(()), "{graph}");
}

fn rejects(graph: Value) {
    assert!(validate(&graph, &Phase::None).is_err(), "{graph}");
}

fn table(root: Value, objects: Value, symbols: Value) -> Value {
    json!({"root": root, "objects": objects, "symbols": symbols})
}

fn root(value: Value) -> Value {
    table(value, json!([]), json!([]))
}

fn text(kind: &str, value: &str) -> Value {
    json!({"kind": kind, "value": value})
}

fn string(value: &str) -> Value {
    text("string", value)
}

fn undefined() -> Value {
    json!({"kind": "undefined"})
}

fn symbol(id: usize) -> Value {
    json!({"kind": "symbol", "id": id})
}

fn obj(id: usize) -> Value {
    json!({"kind": "object", "id": id})
}

fn prop(key: Value, value: Value) -> Value {
    json!({"key": key, "descriptor": {
        "kind": "data", "value": value,
        "writable": true, "enumerable": true, "configurable": true
    }})
}

fn accessor(key: Value, get: Value, set: Value) -> Value {
    json!({"key": key, "descriptor": {
        "kind": "accessor", "get": get, "set": set,
        "enumerable": false, "configurable": true
    }})
}

fn plain(properties: Vec<Value>) -> Value {
    json!({"prototype": {"kind": "null"}, "properties": properties})
}

fn object_graph(properties: Vec<Value>, symbols: Value) -> Value {
    table(obj(0), json!([plain(properties)]), symbols)
}

#[test]
fn numbers_use_the_ecmascript_spelling() {
    for s in [
        "-0",
        "0",
        "1",
        "1.5",
        "0.1",
        "1e+21",
        "NaN",
        "Infinity",
        "-Infinity",
    ] {
        accepts(root(text("number", s)));
    }
    for s in [
        "", "1.0", "+1", "01", ".5", "1e21", "1E3", "nan", "0x10", " 1",
    ] {
        rejects(root(text("number", s)));
    }
    rejects(root(json!({"kind": "number", "value": 1})));
}

#[test]
fn bigints_are_canonical_decimal_without_a_size_limit() {
    for s in ["0", "-1", "123456789012345678901234567890"] {
        accepts(root(text("bigint", s)));
    }
    for s in ["", "-", "-0", "00", "01", "+1", "1.0", "1e3", "0x1f", " 1"] {
        rejects(root(text("bigint", s)));
    }
}

#[test]
fn strings_are_lowercase_utf16_hex_units() {
    for s in ["", "0041", "d800", "dc00d800"] {
        accepts(root(string(s)));
    }
    for s in ["41", "004", "00411", "D800", "00g1", "é00"] {
        rejects(root(string(s)));
    }
}

#[test]
fn symbols_with_identical_descriptions_are_distinct_by_id() {
    let same = json!([{"description": "0078"}, {"description": "0078"}]);
    accepts(object_graph(
        vec![prop(symbol(0), undefined()), prop(symbol(1), undefined())],
        same.clone(),
    ));
    rejects(object_graph(
        vec![prop(symbol(0), undefined()), prop(symbol(0), undefined())],
        same,
    ));
}

#[test]
fn symbol_descriptions_must_be_null_or_utf16() {
    accepts(table(symbol(0), json!([]), json!([{"description": null}])));
    accepts(table(
        symbol(0),
        json!([]),
        json!([{"description": "0041"}]),
    ));
    rejects(table(symbol(0), json!([]), json!([{"description": "41"}])));
}

#[test]
fn dangling_references_are_rejected() {
    rejects(root(obj(1)));
    rejects(root(symbol(0)));
    rejects(table(symbol(1), json!([]), json!([{"description": null}])));
    rejects(table(
        obj(0),
        json!([{"prototype": obj(5), "properties": []}]),
        json!([]),
    ));
    rejects(table(
        json!({"kind": "null"}),
        json!([]),
        json!([{"description": null}]),
    ));
    rejects(table(undefined(), json!([plain(vec![])]), json!([])));
}

#[test]
fn reachable_reference_cycles_are_accepted() {
    accepts(table(
        obj(0),
        json!([
            plain(vec![prop(string("0061"), obj(1))]),
            plain(vec![prop(string("0062"), obj(0))]),
        ]),
        json!([]),
    ));
}

#[test]
fn unreachable_reference_cycles_are_rejected() {
    rejects(table(
        json!({"kind": "null"}),
        json!([
            plain(vec![prop(string("0061"), obj(1))]),
            plain(vec![prop(string("0062"), obj(0))]),
        ]),
        json!([]),
    ));
}

#[test]
fn long_reference_chains_are_checked_without_recursion() {
    const N: usize = 4096;
    let objects: Vec<Value> = (0..N)
        .map(|i| {
            let next = if i + 1 < N { obj(i + 1) } else { undefined() };
            plain(vec![prop(string("0061"), next)])
        })
        .collect();
    accepts(table(obj(0), Value::Array(objects), json!([])));
}

#[test]
fn thrown_root_must_match_the_observed_phase() {
    let thrown = |phase: &str, error_type: Value| {
        table(
            json!({"kind": "throw", "phase": phase, "error_type": error_type, "value": undefined()}),
            json!([]),
            json!([]),
        )
    };
    assert_eq!(
        validate(&thrown("runtime", json!("TypeError")), &Phase::Runtime),
        Ok(())
    );
    assert_eq!(
        validate(&thrown("runtime", json!(null)), &Phase::Runtime),
        Ok(())
    );
    assert!(validate(&thrown("runtime", json!("TypeError")), &Phase::Parse).is_err());
    assert!(validate(&thrown("none", json!(null)), &Phase::None).is_err());
    assert!(validate(&thrown("runtime", json!("")), &Phase::Runtime).is_err());
    let nested =
        json!({"kind": "throw", "phase": "runtime", "error_type": null, "value": undefined()});
    rejects(table(
        obj(0),
        json!([plain(vec![prop(string("0061"), nested)])]),
        json!([]),
    ));
}

#[test]
fn property_keys_accessors_and_prototypes_are_checked() {
    rejects(object_graph(
        vec![prop(text("number", "1"), undefined())],
        json!([]),
    ));
    rejects(object_graph(
        vec![
            prop(string("0061"), undefined()),
            prop(string("0061"), undefined()),
        ],
        json!([]),
    ));
    accepts(object_graph(
        vec![accessor(string("0061"), obj(0), undefined())],
        json!([]),
    ));
    rejects(object_graph(
        vec![accessor(string("0061"), string("0061"), undefined())],
        json!([]),
    ));
    rejects(table(
        obj(0),
        json!([{"prototype": undefined(), "properties": []}]),
        json!([]),
    ));
}

#[test]
fn shape_must_be_canonical() {
    // A missing optional field is not the same as null.
    rejects(table(symbol(0), json!([]), json!([{}])));
    rejects(table(
        json!({"kind": "undefined", "extra": 1}),
        json!([]),
        json!([]),
    ));
    rejects(json!({"root": undefined(), "objects": [], "symbols": [], "extra": 1}));
    rejects(table(
        json!({"kind": "throw", "phase": "runtime", "value": undefined()}),
        json!([]),
        json!([]),
    ));
}

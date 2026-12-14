//! Lossless JavaScript observations. The tables use zero-based IDs in discovery
//! order. Check references iteratively so cycles never require a recursive walk.
use super::Phase;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Graph {
    root: Value,
    objects: Vec<Object>,
    symbols: Vec<Symbol>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Value {
    Undefined {},
    Null {},
    Boolean {
        value: bool,
    },
    Number {
        value: String,
    },
    Bigint {
        value: String,
    },
    String {
        value: String,
    },
    Symbol {
        id: usize,
    },
    Object {
        id: usize,
    },
    Throw {
        phase: Phase,
        error_type: Option<String>,
        value: Box<Value>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Symbol {
    description: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Object {
    prototype: Value,
    properties: Vec<Property>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Property {
    key: Value,
    descriptor: Descriptor,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Descriptor {
    Data {
        value: Value,
        writable: bool,
        enumerable: bool,
        configurable: bool,
    },
    Accessor {
        get: Value,
        set: Value,
        enumerable: bool,
        configurable: bool,
    },
}

fn utf16(s: &str) -> bool {
    s.len().is_multiple_of(4) && super::hex(s, s.len())
}

fn number(s: &str) -> bool {
    if s == "-0" {
        return true;
    }
    s.parse::<f64>()
        .is_ok_and(|n| ryu_js::Buffer::new().format(n) == s)
}

fn bigint(s: &str) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    s == "0"
        || (!digits.is_empty()
            && !digits.starts_with('0')
            && digits.bytes().all(|b| b.is_ascii_digit()))
}

#[derive(Default)]
struct Seen {
    objects: usize,
    symbols: usize,
}

impl Seen {
    fn reference(next: &mut usize, id: usize) -> bool {
        if id > *next {
            return false;
        }
        if id == *next {
            *next += 1;
        }
        true
    }

    fn visit(&mut self, value: &Value) -> Result<(), String> {
        let valid = match value {
            Value::Null {} | Value::Undefined {} | Value::Boolean { .. } => true,
            Value::Number { value } => number(value),
            Value::Bigint { value } => bigint(value),
            Value::String { value } => utf16(value),
            Value::Symbol { id } => Self::reference(&mut self.symbols, *id),
            Value::Object { id } => Self::reference(&mut self.objects, *id),
            Value::Throw { .. } => false,
        };
        if !valid {
            return Err("invalid observation value or reference order".into());
        }
        Ok(())
    }

    fn object(&mut self, object: &Object) -> Result<(), String> {
        if !matches!(object.prototype, Value::Null {} | Value::Object { .. }) {
            return Err("invalid prototype".into());
        }
        self.visit(&object.prototype)?;
        let mut strings = BTreeSet::new();
        let mut symbols = BTreeSet::new();
        for property in &object.properties {
            match &property.key {
                Value::String { value } if strings.insert(value) => (),
                Value::Symbol { id } if symbols.insert(*id) => (),
                _ => return Err("invalid or duplicate property key".into()),
            }
            self.visit(&property.key)?;
            match &property.descriptor {
                Descriptor::Data { value, .. } => self.visit(value)?,
                Descriptor::Accessor { get, set, .. } => {
                    for function in [get, set] {
                        if !matches!(function, Value::Undefined {} | Value::Object { .. }) {
                            return Err("invalid accessor".into());
                        }
                        self.visit(function)?;
                    }
                }
            }
        }
        Ok(())
    }
}

pub(super) fn validate(raw: &serde_json::Value, phase: &Phase) -> Result<(), String> {
    let graph: Graph = Graph::deserialize(raw).map_err(|e| e.to_string())?;
    // Missing nullable fields would otherwise acquire a different digest on export.
    if serde_json::to_value(&graph).map_err(|e| e.to_string())? != *raw {
        return Err("noncanonical observation shape".into());
    }
    let mut seen = Seen::default();
    match &graph.root {
        Value::Throw {
            phase: actual,
            error_type,
            value,
        } => {
            if actual != phase
                || matches!(actual, Phase::None)
                || error_type.as_deref().is_some_and(str::is_empty)
            {
                return Err("invalid thrown completion".into());
            }
            seen.visit(value)?;
        }
        value => seen.visit(value)?,
    }
    for (id, object) in graph.objects.iter().enumerate() {
        if id >= seen.objects {
            return Err("unreachable object".into());
        }
        seen.object(object)?;
    }
    if seen.objects != graph.objects.len() || seen.symbols != graph.symbols.len() {
        return Err("invalid observation table length".into());
    }
    for symbol in &graph.symbols {
        if !symbol.description.as_deref().is_none_or(utf16) {
            return Err("invalid symbol description".into());
        }
    }
    Ok(())
}

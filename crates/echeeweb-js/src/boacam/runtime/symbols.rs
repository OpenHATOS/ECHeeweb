//! The symbol registry belongs to the agent. Only registered and well-known
//! symbols have permanent roots. An ordinary symbol lives through its users.
use super::*;
use builtin::arg;
use object::Kind;

#[derive(Default)]
pub(super) struct Symbols {
    names: HashMap<Rc<str>, Key>,
    registry: HashMap<Rc<[u16]>, Key>,
    well_known: HashMap<&'static str, Key>,
}

impl Symbols {
    pub(super) fn well_known_count(&self) -> usize {
        self.well_known.len()
    }
    pub fn roots(&self, roots: &mut Vec<Key>) {
        roots.extend(self.registry.values().copied());
    }
    pub fn prune(&mut self, heap: &Arena<Cell>) {
        self.names.retain(|_, key| heap.get(*key).is_some());
    }
    pub fn resolve(&self, name: &str) -> Option<Key> {
        self.names.get(name).copied()
    }
    pub fn well_known(&self, name: &str) -> Js<Key> {
        self.well_known.get(name).copied().ok_or(Fault::Internal)
    }
}

impl Runtime {
    pub(super) fn install_symbols(&mut self) -> Js<()> {
        // ECMA-402's per-realm fallback symbol is shared by chained
        // constructors. Unlike Symbol.iterator it has no public static key.
        let fallback = "IntlLegacyConstructedSymbol";
        let obj = JsObject::new(
            None,
            Kind::Symbol {
                description: V::text(fallback),
                registered: false,
            },
        );
        let key = self
            .heap
            .intrinsic(Cell::Object(obj))
            .ok_or(Fault::Limit("intrinsics"))?;
        self.symbols.names.insert(key.symbol_name().into(), key);
        self.intrinsics.insert(fallback, key);
        let constructor = self.intrinsic("Symbol")?;
        for name in [
            "iterator",
            "asyncIterator",
            "hasInstance",
            "isConcatSpreadable",
            "match",
            "matchAll",
            "replace",
            "search",
            "species",
            "split",
            "toPrimitive",
            "toStringTag",
            "unscopables",
            "dispose",
            "asyncDispose",
        ] {
            if let Some(&key) = self.symbols.well_known.get(name) {
                self.object_mut(constructor)?
                    .insert(name.into(), Property::fixed(V::Symbol(key)));
                continue;
            }
            let obj = JsObject::new(
                None,
                Kind::Symbol {
                    description: V::text(&format!("Symbol.{name}")),
                    registered: false,
                },
            );
            let key = self
                .heap
                .intrinsic(Cell::Object(obj))
                .ok_or(Fault::Limit("intrinsics"))?;
            self.symbols.names.insert(key.symbol_name().into(), key);
            self.symbols.well_known.insert(name, key);
            self.object_mut(constructor)?
                .insert(name.into(), Property::fixed(V::Symbol(key)));
        }
        Ok(())
    }
    pub(super) fn symbol_builtin(&mut self, id: &str, this: V, args: &[V]) -> Js<V> {
        let first = arg(args, 0);
        if matches!(id, "Symbol" | "Symbol.for") {
            let registered = id == "Symbol.for";
            let description = match first {
                V::Undefined if !registered => V::Undefined,
                _ => self.text_value(first)?,
            };
            if registered
                && let V::String(s) = &description
                && let Some(k) = self.symbols.registry.get(s)
            {
                return Ok(V::Symbol(*k));
            }
            let obj = JsObject::new(
                None,
                Kind::Symbol {
                    description: description.clone(),
                    registered,
                },
            );
            let key = self.alloc(Cell::Object(obj))?;
            // Symbols do not capture an environment. The shared registry
            // must not keep a discarded realm alive.
            self.heap.set_realm(key, 0);
            self.symbols.names.insert(key.symbol_name().into(), key);
            if registered && let V::String(s) = description {
                self.symbols.registry.insert(s, key);
            }
            return Ok(V::Symbol(key));
        }
        let value = if id == "Symbol.keyFor" {
            first
        } else {
            match this {
                V::Object(k) => match &self.object(k)?.kind {
                    Kind::Boxed(v) => v.clone(),
                    _ => this,
                },
                _ => this,
            }
        };
        let V::Symbol(key) = value else {
            return Err(Fault::Native(NativeError::Type, "Expected symbol"));
        };
        let Kind::Symbol {
            description,
            registered,
        } = &self.object(key)?.kind
        else {
            return Err(Fault::Internal);
        };
        match id {
            "Symbol.keyFor" if !registered => Ok(V::Undefined),
            "Symbol.keyFor" | "Symbol.prototype.description" => Ok(description.clone()),
            "Symbol.prototype.valueOf" | "Symbol.primitive" => Ok(value),
            "Symbol.prototype.toString" => {
                let d = description.clone();
                if d == V::Undefined {
                    return Ok(V::text("Symbol()"));
                }
                let s = self.concat(&V::text("Symbol("), &d)?;
                self.concat(&s, &V::text(")"))
            }
            _ => Err(Fault::Internal),
        }
    }

    pub(super) fn weak_key(&self, v: &V) -> Option<Key> {
        match v {
            V::Object(k) => Some(*k),
            V::Symbol(k)
                if matches!(
                    self.object(*k).ok()?.kind,
                    Kind::Symbol {
                        registered: false,
                        ..
                    }
                ) =>
            {
                Some(*k)
            }
            _ => None,
        }
    }
    pub(super) fn weak_value(&self, k: Key) -> V {
        match self.heap.get(k) {
            Some(Cell::Object(JsObject {
                kind: Kind::Symbol { .. },
                ..
            })) => V::Symbol(k),
            Some(_) => V::Object(k),
            None => V::Undefined,
        }
    }
    pub(super) fn key_value(&self, name: &str) -> Js<V> {
        if let Some(key) = self.symbols.resolve(name) {
            return Ok(V::Symbol(key));
        }
        if !name.contains('\0') {
            return Ok(V::text(name));
        }
        let mut out = Vec::new();
        let mut chars = name.chars();
        while let Some(c) = chars.next() {
            if c != '\0' {
                out.extend_from_slice(c.encode_utf16(&mut [0; 2]));
                continue;
            }
            let next = chars.next().ok_or(Fault::Internal)?;
            if next == '\0' {
                out.push(0);
                continue;
            }
            let mut n = next.to_digit(16).ok_or(Fault::Internal)?;
            for _ in 0..3 {
                n = n * 16
                    + chars
                        .next()
                        .and_then(|c| c.to_digit(16))
                        .ok_or(Fault::Internal)?
            }
            out.push(n as u16);
        }
        Ok(V::String(out.into()))
    }
}

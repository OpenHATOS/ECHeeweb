//! Realm-local intrinsics. A constructor and its prototype are permanent
//! roots even when script code replaces the corresponding global property.
use super::*;

const CONSTRUCTORS: &[(&str, &str, usize)] = &[
    ("Object", "Object.prototype", 1),
    ("Function", "Function.prototype", 1),
    ("Array", "Array.prototype", 1),
    ("BigInt", "BigInt.prototype", 1),
    ("ArrayBuffer", "ArrayBuffer.prototype", 1),
    ("SharedArrayBuffer", "SharedArrayBuffer.prototype", 1),
    ("DataView", "DataView.prototype", 1),
    ("Int8Array", "Int8Array.prototype", 3),
    ("Uint8Array", "Uint8Array.prototype", 3),
    ("Uint8ClampedArray", "Uint8ClampedArray.prototype", 3),
    ("Int16Array", "Int16Array.prototype", 3),
    ("Uint16Array", "Uint16Array.prototype", 3),
    ("Int32Array", "Int32Array.prototype", 3),
    ("Uint32Array", "Uint32Array.prototype", 3),
    ("Float16Array", "Float16Array.prototype", 3),
    ("Float32Array", "Float32Array.prototype", 3),
    ("Float64Array", "Float64Array.prototype", 3),
    ("BigInt64Array", "BigInt64Array.prototype", 3),
    ("BigUint64Array", "BigUint64Array.prototype", 3),
];
const NAMESPACES: &[&str] = &["Reflect"];
const METHODS: &[(&str, usize)] = &[
    ("BigInt.asUintN", 2),
    ("BigInt.asIntN", 2),
    ("BigInt.prototype.valueOf", 0),
    ("BigInt.prototype.toString", 1),
    ("ArrayBuffer.isView", 1),
    ("ArrayBuffer.prototype.resize", 1),
    ("ArrayBuffer.prototype.transfer", 0),
    ("ArrayBuffer.prototype.transferToFixedLength", 0),
    ("ArrayBuffer.prototype.slice", 2),
    ("SharedArrayBuffer.prototype.grow", 1),
    ("SharedArrayBuffer.prototype.slice", 2),
    ("TypedArray.prototype.set", 1),
    ("TypedArray.prototype.subarray", 2),
    ("TypedArray.prototype.slice", 2),
    ("TypedArray.prototype.at", 1),
    ("DataView.prototype.getInt8", 1),
    ("DataView.prototype.setInt8", 2),
    ("DataView.prototype.getUint8", 1),
    ("DataView.prototype.setUint8", 2),
    ("DataView.prototype.getInt16", 1),
    ("DataView.prototype.setInt16", 2),
    ("DataView.prototype.getUint16", 1),
    ("DataView.prototype.setUint16", 2),
    ("DataView.prototype.getInt32", 1),
    ("DataView.prototype.setInt32", 2),
    ("DataView.prototype.getUint32", 1),
    ("DataView.prototype.setUint32", 2),
    ("DataView.prototype.getFloat16", 1),
    ("DataView.prototype.setFloat16", 2),
    ("DataView.prototype.getFloat32", 1),
    ("DataView.prototype.setFloat32", 2),
    ("DataView.prototype.getFloat64", 1),
    ("DataView.prototype.setFloat64", 2),
    ("DataView.prototype.getBigInt64", 1),
    ("DataView.prototype.setBigInt64", 2),
    ("DataView.prototype.getBigUint64", 1),
    ("DataView.prototype.setBigUint64", 2),
    ("Object.create", 2),
    ("Object.keys", 1),
    ("Object.entries", 1),
    ("Object.values", 1),
    ("Object.defineProperty", 3),
    ("Object.defineProperties", 2),
    ("Object.is", 2),
    ("Object.getOwnPropertyDescriptor", 2),
    ("Object.getOwnPropertyDescriptors", 1),
    ("Object.getOwnPropertyNames", 1),
    ("Object.hasOwn", 2),
    ("Object.assign", 2),
    ("Object.getPrototypeOf", 1),
    ("Object.setPrototypeOf", 2),
    ("Object.preventExtensions", 1),
    ("Object.isExtensible", 1),
    ("Object.freeze", 1),
    ("Object.isFrozen", 1),
    ("Object.seal", 1),
    ("Object.isSealed", 1),
    ("Object.prototype.hasOwnProperty", 1),
    ("Object.prototype.propertyIsEnumerable", 1),
    ("Object.prototype.isPrototypeOf", 1),
    ("Object.prototype.toString", 0),
    ("Object.prototype.valueOf", 0),
    ("Function.prototype.call", 1),
    ("Function.prototype.apply", 2),
    ("Reflect.ownKeys", 1),
    ("Reflect.get", 2),
    ("Reflect.set", 3),
    ("Reflect.has", 2),
    ("Reflect.defineProperty", 3),
    ("Reflect.getOwnPropertyDescriptor", 2),
    ("Reflect.deleteProperty", 2),
    ("Reflect.getPrototypeOf", 1),
    ("Reflect.setPrototypeOf", 2),
    ("Reflect.isExtensible", 1),
    ("Reflect.preventExtensions", 1),
    ("Reflect.apply", 3),
    ("Reflect.construct", 2),
    ("Array.isArray", 1),
    ("Array.of", 0),
];

pub(super) fn arg(args: &[V], index: usize) -> V {
    args.get(index).cloned().unwrap_or(V::Undefined)
}
impl Runtime {
    pub(super) fn intrinsic(&self, id: &str) -> Js<Key> {
        self.intrinsics.get(id).copied().ok_or(Fault::Internal)
    }
    fn install_cell(&mut self, id: &'static str, object: JsObject) -> Js<Key> {
        let k = self
            .heap
            .intrinsic(Cell::Object(object))
            .ok_or(Fault::Limit("intrinsics"))?;
        self.intrinsics.insert(id, k);
        Ok(k)
    }
    fn install_global(&mut self, id: &'static str, key: Key) -> Js<()> {
        self.env_mut(self.global)?.slots.insert(
            id.into(),
            Slot {
                value: V::Object(key),
                mutable: true,
                lexical: false,
                configurable: true,
            },
        );
        Ok(())
    }
    fn install_function(&mut self, id: &'static str, name: &str, length: usize) -> Js<Key> {
        let proto = self.intrinsic("Function.prototype")?;
        let mut obj = JsObject::new(Some(proto), ObjectKind::Builtin(id));
        obj.insert(
            "name".into(),
            Property {
                configurable: true,
                ..Property::fixed(V::text(name))
            },
        );
        obj.insert(
            "length".into(),
            Property {
                configurable: true,
                ..Property::fixed(V::Number(length as f64))
            },
        );
        self.install_cell(id, obj)
    }
    pub(super) fn install(&mut self) -> Js<()> {
        let root = self.install_cell(
            "Object.prototype",
            JsObject::new(None, ObjectKind::Ordinary),
        )?;
        self.install_cell(
            "Function.prototype",
            JsObject::new(Some(root), ObjectKind::Builtin("Function.prototype")),
        )?;
        let typed = self.install_cell(
            "TypedArray.prototype",
            JsObject::new(Some(root), ObjectKind::Ordinary),
        )?;
        for &(name, prototype, length) in CONSTRUCTORS {
            let proto = if let Some(k) = self.intrinsics.get(prototype) {
                *k
            } else {
                let kind = if name == "Array" {
                    ObjectKind::Array
                } else {
                    ObjectKind::Ordinary
                };
                self.install_cell(prototype, JsObject::new(Some(root), kind))?
            };
            let k = self.install_function(name, name, length)?;
            self.object_mut(k)?
                .insert("prototype".into(), Property::fixed(V::Object(proto)));
            self.object_mut(proto)?
                .insert("constructor".into(), Property::hidden(V::Object(k)));
            if let Some(e) = views::element(name) {
                self.object_mut(proto)?.proto = Some(typed);
                for owner in [proto, k] {
                    self.object_mut(owner)?.insert(
                        "BYTES_PER_ELEMENT".into(),
                        Property::fixed(V::Number(e.width() as f64)),
                    );
                }
            }
            self.install_global(name, k)?;
        }
        for &name in NAMESPACES {
            let k = self.install_cell(name, JsObject::new(Some(root), ObjectKind::Ordinary))?;
            self.install_global(name, k)?;
        }
        for &(id, length) in METHODS {
            let (base, name) = id.rsplit_once('.').ok_or(Fault::Internal)?;
            let target = self.intrinsic(base)?;
            let func = self.install_function(id, name, length)?;
            self.object_mut(target)?
                .insert(name.into(), Property::hidden(V::Object(func)));
        }
        Ok(())
    }
    pub(super) fn builtin(
        &mut self,
        id: &'static str,
        this: V,
        args: &[V],
        construct: bool,
    ) -> Js<V> {
        if construct && (id == "BigInt" || !CONSTRUCTORS.iter().any(|(name, _, _)| *name == id)) {
            return Err(Fault::error("TypeError: Not a constructor"));
        }
        if matches!(
            id.split('.').next(),
            Some("TypedArray" | "ArrayBuffer" | "DataView" | "SharedArrayBuffer")
        ) || views::element(id).is_some()
        {
            return self.buffer_builtin(id, this, args, construct);
        }
        if id.starts_with("BigInt") {
            let this = match this {
                V::Object(k) => match &self.object(k)?.kind {
                    ObjectKind::Boxed(value) => value.clone(),
                    _ => this,
                },
                _ => this,
            };
            return bigint::builtin(id, this, args);
        }
        let first = arg(args, 0);
        match id {
            "Function.prototype" => Ok(V::Undefined),
            "Object" if first.nullish() => Ok(V::Object(self.plain()?)),
            "Object" if matches!(first, V::Object(_)) => Ok(first),
            "Object" => Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
                Some(self.intrinsic("Object.prototype")?),
                ObjectKind::Boxed(first),
            )))?)),
            "Array" if matches!(args, [V::Number(_)]) => {
                let k = self.array()?;
                self.set(k, "length".into(), first)?;
                Ok(V::Object(k))
            }
            "Array" | "Array.of" => self.array_of(args.iter().cloned()),
            "Array.isArray" => Ok(V::Bool(
                matches!(first,V::Object(k) if self.object(k).is_ok_and(|o|matches!(o.kind,ObjectKind::Array))),
            )),
            "Function.prototype.call" => {
                self.invoke(this, first, args.get(1..).unwrap_or_default(), false)
            }
            "Function.prototype.apply" | "Reflect.apply" | "Reflect.construct" => {
                let (callee, receiver, list) = match id {
                    "Reflect.apply" => (first, arg(args, 1), arg(args, 2)),
                    "Reflect.construct" => (first, V::Undefined, arg(args, 1)),
                    _ => (this, first, arg(args, 1)),
                };
                let values = if list.nullish() && id == "Function.prototype.apply" {
                    vec![]
                } else {
                    self.list(list.key()?)?
                };
                self.invoke(callee, receiver, &values, id == "Reflect.construct")
            }
            _ if id.starts_with("Object.") || id.starts_with("Reflect.") => {
                self.object_builtin(id, this, args)
            }
            _ => Err(Fault::Unsupported("built-in function")),
        }
    }
    pub(super) fn list(&mut self, k: Key) -> Js<Vec<V>> {
        let n = self.get(k, "length")?.number()? as usize;
        if n > self.limits.operands {
            return Err(Fault::Limit("argument list"));
        }
        (0..n).map(|i| self.get(k, &i.to_string())).collect()
    }
}

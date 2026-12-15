//! Object and Reflect operations share the same descriptor checks.
use super::*;
use builtin::arg;

impl Runtime {
    fn descriptor(&mut self, source: Key, base: Option<Property>) -> Js<Property> {
        let mut desc = base.unwrap_or_else(|| Property::fixed(V::Undefined));
        let mut data = false;
        let mut accessor = false;
        for name in [
            "enumerable",
            "configurable",
            "value",
            "writable",
            "get",
            "set",
        ] {
            if self.lookup(source, name)?.is_none() {
                continue;
            }
            let v = self.get(source, name)?;
            match name {
                "enumerable" => desc.enumerable = v.truth(),
                "configurable" => desc.configurable = v.truth(),
                "value" | "writable" => {
                    data = true;
                    desc.access = None;
                    if name == "value" {
                        desc.value = v
                    } else {
                        desc.writable = v.truth()
                    }
                }
                _ => {
                    if data || (v != V::Undefined && !self.callable(&v)) {
                        return Err(Fault::error("TypeError: Invalid descriptor"));
                    }
                    accessor = true;
                    let pair = desc.access.get_or_insert((V::Undefined, V::Undefined));
                    if name == "get" {
                        pair.0 = v
                    } else {
                        pair.1 = v
                    }
                }
            }
        }
        if accessor {
            desc.value = V::Undefined;
            desc.writable = false
        }
        Ok(desc)
    }
    fn describe(&mut self, p: Property) -> Js<V> {
        let result = self.plain()?;
        if let Some((get, set)) = p.access {
            self.property(result, "get".into(), get)?;
            self.property(result, "set".into(), set)?;
        } else {
            self.property(result, "value".into(), p.value)?;
            self.property(result, "writable".into(), V::Bool(p.writable))?;
        }
        self.property(result, "enumerable".into(), V::Bool(p.enumerable))?;
        self.property(result, "configurable".into(), V::Bool(p.configurable))?;
        Ok(V::Object(result))
    }
    fn define_many(&mut self, k: Key, props: Key) -> Js<()> {
        let mut pending = Vec::new();
        for name in self.object(props)?.keys() {
            if !self.enumerable(props, &name)? {
                continue;
            }
            let d = self.get(props, &name)?.key()?;
            let desc = self.descriptor(d, self.object(k)?.fields.get(&name).cloned())?;
            pending.push((name, desc));
        }
        for (name, desc) in pending {
            if !self.define_own(k, name, desc)? {
                return Err(Fault::error("TypeError: Cannot define property"));
            }
        }
        Ok(())
    }
    fn enumerable(&self, k: Key, name: &str) -> Js<bool> {
        Ok(self
            .object(k)?
            .fields
            .get(name)
            .is_some_and(|p| p.enumerable))
    }
    pub(super) fn inherits(&mut self, mut k: Key, proto: Key) -> Js<bool> {
        while let Some(parent) = self.object(k)?.proto {
            self.tick()?;
            if parent == proto {
                return Ok(true);
            }
            k = parent;
        }
        Ok(false)
    }
    fn set_proto(&mut self, k: Key, proto: Option<Key>) -> Js<bool> {
        if self.object(k)?.proto == proto {
            return Ok(true);
        }
        if !self.object(k)?.extensible {
            return Ok(false);
        }
        if let Some(parent) = proto
            && (parent == k || self.inherits(parent, k)?)
        {
            return Ok(false);
        }
        self.object_mut(k)?.proto = proto;
        Ok(true)
    }
    pub(super) fn object_builtin(&mut self, id: &str, this: V, args: &[V]) -> Js<V> {
        let target = arg(args, 0);
        let second = arg(args, 1);
        if id == "Object.is" {
            return Ok(V::Bool(object::same(&target, &second)));
        }
        if id == "Object.create" {
            let proto = if target == V::Null {
                None
            } else {
                Some(target.key()?)
            };
            let k = self.ordinary(proto)?;
            if second != V::Undefined {
                self.define_many(k, second.key()?)?
            }
            return Ok(V::Object(k));
        }
        if id.starts_with("Object.prototype.") {
            let k = this.key()?;
            return match id {
                "Object.prototype.hasOwnProperty" => Ok(V::Bool(
                    self.object(k)?
                        .fields
                        .contains_key(target.property_key()?.as_str()),
                )),
                "Object.prototype.propertyIsEnumerable" => {
                    Ok(V::Bool(self.enumerable(k, &target.property_key()?)?))
                }
                "Object.prototype.isPrototypeOf" => Ok(V::Bool(if let V::Object(child) = target {
                    self.inherits(child, k)?
                } else {
                    false
                })),
                "Object.prototype.toString" => Ok(V::text(match self.object(k)?.kind {
                    ObjectKind::Array => "[object Array]",
                    _ if self.callable(&this) => "[object Function]",
                    _ => "[object Object]",
                })),
                "Object.prototype.valueOf" => Ok(this),
                _ => Err(Fault::Unsupported("Object.prototype method")),
            };
        }
        let reflect = id.starts_with("Reflect.");
        let method = id.split_once('.').ok_or(Fault::Internal)?.1;
        let k = match target {
            V::Object(k) => k,
            _ if !reflect => {
                return match method {
                    "isExtensible" => Ok(V::Bool(false)),
                    "isFrozen" | "isSealed" => Ok(V::Bool(true)),
                    "preventExtensions" | "freeze" | "seal" => Ok(target),
                    _ => Err(Fault::error("TypeError: Expected object")),
                };
            }
            _ => return Err(Fault::error("TypeError: Expected object")),
        };
        let outcome = |ok| {
            if reflect {
                Ok(V::Bool(ok))
            } else if ok {
                Ok(target.clone())
            } else {
                Err(Fault::error("TypeError: Object modification failed"))
            }
        };
        match method {
            "getPrototypeOf" => Ok(self.object(k)?.proto.map(V::Object).unwrap_or(V::Null)),
            "setPrototypeOf" => outcome(self.set_proto(
                k,
                if second == V::Null {
                    None
                } else {
                    Some(second.key()?)
                },
            )?),
            "isExtensible" => Ok(V::Bool(self.object(k)?.extensible)),
            "preventExtensions" => {
                self.object_mut(k)?.extensible = false;
                outcome(true)
            }
            "isFrozen" | "isSealed" => {
                let o = self.object(k)?;
                Ok(V::Bool(
                    !o.extensible
                        && o.fields
                            .values()
                            .all(|p| !p.configurable && (method == "isSealed" || !p.writable)),
                ))
            }
            "freeze" | "seal" => {
                let o = self.object_mut(k)?;
                o.extensible = false;
                for p in o.fields.values_mut() {
                    p.configurable = false;
                    if method == "freeze" {
                        p.writable = false
                    }
                }
                Ok(target)
            }
            "defineProperty" => {
                let name = second.property_key()?;
                let base = self.object(k)?.fields.get(&*name).cloned();
                let desc = self.descriptor(arg(args, 2).key()?, base)?;
                outcome(self.define_own(k, name.into(), desc)?)
            }
            "defineProperties" => {
                self.define_many(k, second.key()?)?;
                Ok(target)
            }
            "getOwnPropertyDescriptor" => match self
                .object(k)?
                .fields
                .get(&*second.property_key()?)
                .cloned()
            {
                Some(p) => self.describe(p),
                None => Ok(V::Undefined),
            },
            "getOwnPropertyDescriptors" => {
                let out = self.plain()?;
                for name in self.object(k)?.keys() {
                    let p = self.object(k)?.fields[&name].clone();
                    let d = self.describe(p)?;
                    self.property(out, name, d)?;
                }
                Ok(V::Object(out))
            }
            "deleteProperty" => Ok(V::Bool(self.object_mut(k)?.delete(&second.property_key()?))),
            "hasOwn" => Ok(V::Bool(
                self.object(k)?
                    .fields
                    .contains_key(&*second.property_key()?),
            )),
            "has" => Ok(V::Bool(self.lookup(k, &second.property_key()?)?.is_some())),
            "get" => self.get_with_receiver(
                k,
                &second.property_key()?,
                args.get(2).cloned().unwrap_or(target),
            ),
            "set" => outcome(self.set_with_receiver(
                k,
                second.property_key()?.into(),
                arg(args, 2),
                args.get(3).cloned().unwrap_or_else(|| target.clone()),
            )?),
            "assign" => {
                for source in args.iter().skip(1).filter(|v| !v.nullish()) {
                    let from = source.key()?;
                    for name in self.object(from)?.keys() {
                        if self.enumerable(from, &name)? {
                            let v = self.get(from, &name)?;
                            if !self.set(k, name, v)? {
                                return outcome(false);
                            }
                        }
                    }
                }
                Ok(target)
            }
            "keys"
            | "entries"
            | "values"
            | "ownKeys"
            | "getOwnPropertyNames"
            | "getOwnPropertySymbols" => {
                let mut values = Vec::new();
                for name in self.object(k)?.keys() {
                    let symbol = self.symbols.resolve(&name).is_some();
                    if method != "ownKeys" && symbol != (method == "getOwnPropertySymbols") {
                        continue;
                    }
                    if !matches!(
                        method,
                        "ownKeys" | "getOwnPropertyNames" | "getOwnPropertySymbols"
                    ) && !self.enumerable(k, &name)?
                    {
                        continue;
                    }
                    values.push(match method {
                        "entries" => {
                            let value = self.get(k, &name)?;
                            self.array_of([self.key_value(&name)?, value])?
                        }
                        "values" => self.get(k, &name)?,
                        _ => self.key_value(&name)?,
                    });
                }
                self.array_of(values)
            }
            _ => Err(Fault::Unsupported("Object method")),
        }
    }
}

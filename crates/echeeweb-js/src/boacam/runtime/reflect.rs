//! Object and Reflect operations share the same descriptor checks.
use super::*;
use builtin::arg;

// Missing fields are observable by defineProperty traps. Keep them absent
// until the operation reaches an ordinary object.
#[derive(Default)]
pub(super) struct Descriptor {
    pub value: Option<V>,
    pub writable: Option<bool>,
    pub get: Option<V>,
    pub set: Option<V>,
    pub enumerable: Option<bool>,
    pub configurable: Option<bool>,
}
impl From<Property> for Descriptor {
    fn from(p: Property) -> Self {
        let mut d = Self {
            enumerable: Some(p.enumerable),
            configurable: Some(p.configurable),
            ..Self::default()
        };
        if let Some((get, set)) = p.access {
            d.get = Some(get);
            d.set = Some(set)
        } else {
            d.value = Some(p.value);
            d.writable = Some(p.writable)
        }
        d
    }
}
impl Descriptor {
    pub fn complete(self, base: Option<Property>) -> Property {
        let mut p = base.unwrap_or_else(|| Property::fixed(V::Undefined));
        if let Some(flag) = self.configurable {
            p.configurable = flag
        }
        if let Some(flag) = self.enumerable {
            p.enumerable = flag
        }
        if self.get.is_some() || self.set.is_some() {
            let (get, set) = p.access.unwrap_or((V::Undefined, V::Undefined));
            p.access = Some((self.get.unwrap_or(get), self.set.unwrap_or(set)));
            p.value = V::Undefined;
            p.writable = false;
        } else if self.value.is_some() || self.writable.is_some() {
            p.access = None;
            if let Some(v) = self.value {
                p.value = v
            }
            if let Some(w) = self.writable {
                p.writable = w
            }
        }
        p
    }
}
impl Runtime {
    pub(super) fn descriptor(&mut self, source: Key) -> Js<Descriptor> {
        let mut d = Descriptor::default();
        for name in [
            "enumerable",
            "configurable",
            "value",
            "writable",
            "get",
            "set",
        ] {
            if !self.has(source, name)? {
                continue;
            }
            let v = self.get(source, name)?;
            v.trace(&mut |k| self.temporary.push(k));
            match name {
                "enumerable" => d.enumerable = Some(v.truth()),
                "configurable" => d.configurable = Some(v.truth()),
                "value" => d.value = Some(v),
                "writable" => d.writable = Some(v.truth()),
                _ => {
                    if v != V::Undefined && !self.callable(&v) {
                        return Err(Fault::Native(NativeError::Type, "Invalid accessor"));
                    }
                    if name == "get" {
                        d.get = Some(v)
                    } else {
                        d.set = Some(v)
                    }
                }
            }
        }
        if (d.value.is_some() || d.writable.is_some()) && (d.get.is_some() || d.set.is_some()) {
            return Err(Fault::Native(NativeError::Type, "Invalid descriptor"));
        }
        Ok(d)
    }
    pub(super) fn describe(&mut self, d: &Descriptor) -> Js<V> {
        let result = self.plain()?;
        for (name, value) in [
            ("value", d.value.clone()),
            ("writable", d.writable.map(V::Bool)),
            ("get", d.get.clone()),
            ("set", d.set.clone()),
            ("enumerable", d.enumerable.map(V::Bool)),
            ("configurable", d.configurable.map(V::Bool)),
        ] {
            if let Some(v) = value {
                self.property(result, name.into(), v)?
            }
        }
        Ok(V::Object(result))
    }
    pub(super) fn define_descriptor(
        &mut self,
        k: Key,
        name: Rc<str>,
        mut d: Descriptor,
    ) -> Js<bool> {
        if self.is_proxy(k) {
            return self.proxy_define(k, name, d);
        }
        if let Some((view, i)) = self.typed_index(k, &name)? {
            if self.immutable_view(view)? {
                let Some(current) = self.element_value(view, i)? else {
                    return Ok(false);
                };
                return Ok(d.get.is_none()
                    && d.set.is_none()
                    && d.configurable != Some(true)
                    && d.enumerable != Some(false)
                    && d.writable != Some(true)
                    && d.value.as_ref().is_none_or(|v| object::same(v, &current)));
            }
            if i >= self.element_count(view)?
                || d.get.is_some()
                || d.set.is_some()
                || d.configurable == Some(false)
                || d.enumerable == Some(false)
                || d.writable == Some(false)
            {
                return Ok(false);
            }
            // An omitted value must not rewrite a NaN payload in the buffer.
            if let Some(value) = d.value {
                self.view_write(view, i, &value)?;
            }
            return Ok(true);
        }
        if &*name == "length"
            && matches!(self.object(k)?.kind, ObjectKind::Array)
            && let Some(input) = d.value.take()
        {
            // ArraySetLength calls ToUint32 and ToNumber separately. Either
            // conversion can change the array before we read its descriptor.
            let size = value::int32(self.primitive(input.clone(), "number")?.number()?) as u32;
            if f64::from(size) != self.primitive(input, "number")?.number()? {
                return Err(Fault::Native(NativeError::Range, "Invalid array length"));
            }
            d.value = Some(V::Number(f64::from(size)));
        }
        let p = d.complete(self.own(k, &name)?);
        self.define_own(k, name, p)
    }
    fn define_many(&mut self, k: Key, props: V) -> Js<()> {
        let props = self.box_value(props)?;
        let mut pending = Vec::new();
        for name in self.own_keys(props)? {
            if !self.enumerable(props, &name)? {
                continue;
            }
            let d = self.get(props, &name)?.key()?;
            let desc = self.descriptor(d)?;
            pending.push((name, desc));
        }
        for (name, desc) in pending {
            if !self.define_descriptor(k, name, desc)? {
                return Err(Fault::Native(NativeError::Type, "Cannot define property"));
            }
        }
        Ok(())
    }
    pub(super) fn enumerable(&mut self, k: Key, name: &str) -> Js<bool> {
        Ok(self.own(k, name)?.is_some_and(|p| p.enumerable))
    }
    pub(super) fn inherits(&mut self, mut k: Key, proto: Key) -> Js<bool> {
        while let Some(parent) = self.prototype(k)? {
            self.tick()?;
            if parent == proto {
                return Ok(true);
            }
            k = parent;
        }
        Ok(false)
    }
    pub(super) fn set_proto(&mut self, k: Key, proto: Option<Key>) -> Js<bool> {
        if self.is_proxy(k) {
            return self.proxy_set_proto(k, proto);
        }
        if self.object(k)?.proto == proto {
            return Ok(true);
        }
        if k == self.intrinsic("Object.prototype")? || !self.object(k)?.extensible {
            return Ok(false);
        }
        let mut next = proto;
        while let Some(parent) = next {
            self.tick()?;
            if parent == k {
                return Ok(false);
            }
            if self.is_proxy(parent) {
                break;
            }
            next = self.object(parent)?.proto;
        }
        self.object_mut(k)?.proto = proto;
        Ok(true)
    }
    fn object_from_entries(&mut self, input: V) -> Js<V> {
        let obj = self.plain()?;
        let iter = self.iterator(input)?;
        iter.1.trace(&mut |k| self.temporary.push(k));
        let roots = self.temporary.len();
        loop {
            self.temporary.truncate(roots);
            let Some(entry) = self.advance(&iter)? else {
                return Ok(V::Object(obj));
            };
            // AddEntriesFromIterable reads both fields before key conversion.
            // Only errors after a successful step close the iterator.
            let add = (|| {
                let pair = entry.key()?;
                self.temporary.push(pair);
                let key = self.get(pair, "0")?;
                key.trace(&mut |k| self.temporary.push(k));
                let value = self.get(pair, "1")?;
                value.trace(&mut |k| self.temporary.push(k));
                let name = self.primitive(key, "string")?.property_key()?;
                self.property(obj, name.into(), value)
            })();
            add.map_err(|e| self.close_throw(&iter, e))?;
        }
    }
    // Annex B accessors use only ordinary property descriptors. Lookup
    // stops at the first own descriptor, even when it is a data property.
    fn legacy_accessor(&mut self, id: &str, k: Key, key: V, callback: V) -> Js<V> {
        let getter = id.ends_with("Getter__");
        let define = id.starts_with("Object.prototype.__define");
        if define && !self.callable(&callback) {
            return Err(Fault::Native(
                NativeError::Type,
                "Expected accessor function",
            ));
        }
        let name = self.primitive(key, "string")?.property_key()?;
        if define {
            let mut desc = Descriptor {
                enumerable: Some(true),
                configurable: Some(true),
                ..Descriptor::default()
            };
            if getter {
                desc.get = Some(callback)
            } else {
                desc.set = Some(callback)
            }
            if !self.define_descriptor(k, name.into(), desc)? {
                return Err(Fault::Native(NativeError::Type, "Cannot define accessor"));
            }
        } else {
            let mut cursor = Some(k);
            while let Some(obj) = cursor {
                self.tick()?;
                if let Some(p) = self.own(obj, &name)? {
                    return Ok(match p.access {
                        Some((get, set)) => {
                            if getter {
                                get
                            } else {
                                set
                            }
                        }
                        None => V::Undefined,
                    });
                }
                cursor = self.prototype(obj)?;
            }
        }
        Ok(V::Undefined)
    }
    pub(super) fn object_builtin(&mut self, id: &str, this: V, args: &[V]) -> Js<V> {
        let target = arg(args, 0);
        let second = arg(args, 1);
        if id == "Object.fromEntries" {
            return self.object_from_entries(target);
        }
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
                self.define_many(k, second)?
            }
            return Ok(V::Object(k));
        }
        if id.starts_with("Object.prototype.") {
            if id == "Object.prototype.toLocaleString" {
                let k = self.box_value(this.clone())?;
                let method = self.get_with_receiver(k, "toString", this.clone())?;
                return self.invoke(method, this, &[], false);
            }
            if id == "Object.prototype.toString" && this.nullish() {
                return Ok(V::text(if this == V::Null {
                    "[object Null]"
                } else {
                    "[object Undefined]"
                }));
            }
            if id == "Object.prototype.isPrototypeOf" && !matches!(target, V::Object(_)) {
                return Ok(V::Bool(false));
            }
            // ToPropertyKey precedes ToObject for both own-property checks.
            let target = if matches!(
                id,
                "Object.prototype.hasOwnProperty" | "Object.prototype.propertyIsEnumerable"
            ) {
                self.primitive(target, "string")?
            } else {
                target
            };
            let k = self.box_value(this)?;
            if matches!(
                id,
                "Object.prototype.__defineGetter__"
                    | "Object.prototype.__defineSetter__"
                    | "Object.prototype.__lookupGetter__"
                    | "Object.prototype.__lookupSetter__"
            ) {
                return self.legacy_accessor(id, k, target, second);
            }
            let this = V::Object(k);
            return match id {
                "Object.prototype.hasOwnProperty" => {
                    Ok(V::Bool(self.own(k, &target.property_key()?)?.is_some()))
                }
                "Object.prototype.propertyIsEnumerable" => {
                    Ok(V::Bool(self.enumerable(k, &target.property_key()?)?))
                }
                "Object.prototype.isPrototypeOf" => Ok(V::Bool(if let V::Object(child) = target {
                    self.inherits(child, k)?
                } else {
                    false
                })),
                "Object.prototype.toString" => {
                    let tag = if self.is_array(&this)? {
                        "Array"
                    } else if self.callable(&this) {
                        "Function"
                    } else if matches!(self.object(k)?.kind, ObjectKind::Error(_)) {
                        "Error"
                    } else {
                        match self.object(k)?.kind {
                            ObjectKind::Arguments(_) => "Arguments",
                            ObjectKind::RegExp(_) => "RegExp",
                            ObjectKind::Date(_) => "Date",
                            ObjectKind::Boxed(V::String(_)) => "String",
                            ObjectKind::Boxed(V::Number(_)) => "Number",
                            ObjectKind::Boxed(V::Bool(_)) => "Boolean",
                            _ => "Object",
                        }
                    };
                    let custom =
                        self.get(k, &self.symbols.well_known("toStringTag")?.symbol_name())?;
                    if matches!(custom, V::String(_)) {
                        let prefix = self.concat(&V::text("[object "), &custom)?;
                        self.concat(&prefix, &V::text("]"))
                    } else {
                        Ok(V::text(&format!("[object {tag}]")))
                    }
                }
                "Object.prototype.valueOf" => Ok(this),
                _ => Err(Fault::Unsupported("Object.prototype method")),
            };
        }
        let reflect = id.starts_with("Reflect.");
        let method = id.split_once('.').ok_or(Fault::Internal)?.1;
        let target = if !reflect && !matches!(target, V::Object(_)) {
            match method {
                "isExtensible" => return Ok(V::Bool(false)),
                "isFrozen" | "isSealed" => return Ok(V::Bool(true)),
                "preventExtensions" | "freeze" | "seal" => return Ok(target),
                "setPrototypeOf"
                    if !target.nullish()
                        && (second == V::Null || matches!(second, V::Object(_))) =>
                {
                    return Ok(target);
                }
                "defineProperty" | "defineProperties" | "setPrototypeOf" => {
                    return Err(Fault::Native(NativeError::Type, "Expected object"));
                }
                _ => V::Object(self.box_value(target)?),
            }
        } else {
            target
        };
        let k = target.key()?;
        let second = if matches!(
            method,
            "defineProperty"
                | "getOwnPropertyDescriptor"
                | "deleteProperty"
                | "hasOwn"
                | "has"
                | "get"
                | "set"
        ) {
            self.primitive(second, "string")?
        } else {
            second
        };
        let outcome = |ok| {
            if reflect {
                Ok(V::Bool(ok))
            } else if ok {
                Ok(target.clone())
            } else {
                Err(Fault::Native(
                    NativeError::Type,
                    "Object modification failed",
                ))
            }
        };
        match method {
            "getPrototypeOf" => Ok(self.prototype(k)?.map(V::Object).unwrap_or(V::Null)),
            "setPrototypeOf" => outcome(self.set_proto(
                k,
                if second == V::Null {
                    None
                } else {
                    Some(second.key()?)
                },
            )?),
            "isExtensible" => Ok(V::Bool(self.extensible(k)?)),
            "preventExtensions" => outcome(self.prevent_extensions(k)?),
            "isFrozen" | "isSealed" => {
                if self.extensible(k)? {
                    return Ok(V::Bool(false));
                }
                for name in self.own_keys(k)? {
                    if let Some(p) = self.own(k, &name)?
                        && (p.configurable || method == "isFrozen" && p.writable)
                    {
                        return Ok(V::Bool(false));
                    }
                }
                Ok(V::Bool(true))
            }
            "freeze" | "seal" => {
                if !self.prevent_extensions(k)? {
                    return outcome(false);
                }
                for name in self.own_keys(k)? {
                    let mut d = Descriptor {
                        configurable: Some(false),
                        ..Descriptor::default()
                    };
                    if method == "freeze" {
                        let Some(p) = self.own(k, &name)? else {
                            continue;
                        };
                        if p.access.is_none() {
                            d.writable = Some(false)
                        }
                    }
                    if !self.define_descriptor(k, name, d)? {
                        return outcome(false);
                    }
                }
                Ok(target)
            }
            "defineProperty" => {
                let name = second.property_key()?;
                let desc = self.descriptor(arg(args, 2).key()?)?;
                outcome(self.define_descriptor(k, name.into(), desc)?)
            }
            "defineProperties" => {
                self.define_many(k, second)?;
                Ok(target)
            }
            "getOwnPropertyDescriptor" => match self.own(k, &second.property_key()?)? {
                Some(p) => self.describe(&p.into()),
                None => Ok(V::Undefined),
            },
            "getOwnPropertyDescriptors" => {
                let out = self.plain()?;
                for name in self.own_keys(k)? {
                    let Some(p) = self.own(k, &name)? else {
                        continue;
                    };
                    let d = self.describe(&p.into())?;
                    self.property(out, name, d)?;
                }
                Ok(V::Object(out))
            }
            "deleteProperty" => Ok(V::Bool(self.delete_property(k, &second.property_key()?)?)),
            "hasOwn" => Ok(V::Bool(self.own(k, &second.property_key()?)?.is_some())),
            "has" => Ok(V::Bool(self.has(k, &second.property_key()?)?)),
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
                    let from = self.box_value(source.clone())?;
                    for name in self.own_keys(from)? {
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
                for name in self.own_keys(k)? {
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
                    let selected = match method {
                        "entries" => {
                            let value = self.get(k, &name)?;
                            self.array_of([self.key_value(&name)?, value])?
                        }
                        "values" => self.get(k, &name)?,
                        _ => self.key_value(&name)?,
                    };
                    selected.trace(&mut |k| self.temporary.push(k));
                    values.push(selected);
                }
                self.array_of(values)
            }
            _ => Err(Fault::Unsupported("Object method")),
        }
    }
}

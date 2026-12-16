//! Proxy internal methods. A trap can mutate its target or revoke the
//! proxy, so check invariants against the target after the trap returns.
use super::*;
use builtin::arg;
use object::{Kind, same};

fn invalid() -> Fault {
    Fault::Native(NativeError::Type, "Invalid proxy operation")
}
fn require(ok: bool) -> Js<()> {
    if ok { Ok(()) } else { Err(invalid()) }
}

impl Runtime {
    pub(super) fn is_proxy(&self, k: Key) -> bool {
        matches!(
            self.object(k),
            Ok(JsObject {
                kind: Kind::Proxy { .. },
                ..
            })
        )
    }
    pub(super) fn constructor(&self, k: Key) -> bool {
        match self.heap.get(k) {
            Some(Cell::Function {
                receiver,
                properties,
                ..
            }) => {
                receiver.is_none()
                    && !matches!(
                        properties.kind,
                        Kind::Method | Kind::GeneratorFunction { .. } | Kind::AsyncFunction
                    )
            }
            Some(Cell::Object(o)) => match o.kind {
                Kind::Builtin(id, _) => {
                    matches!(
                        id,
                        "Proxy"
                            | "TypedArray"
                            | "GeneratorFunction"
                            | "AsyncFunction"
                            | "AsyncGeneratorFunction"
                    ) || builtin::CONSTRUCTORS.iter().any(|c| c.0 == id)
                }
                Kind::Proxy { constructor, .. } | Kind::Bound { constructor, .. } => constructor,
                _ => false,
            },
            _ => false,
        }
    }
    pub(super) fn new_proxy(&mut self, args: &[V], revocable: bool) -> Js<V> {
        let target = arg(args, 0).key()?;
        let handler = arg(args, 1).key()?;
        let kind = Kind::Proxy {
            pair: Some((target, handler)),
            callable: self.callable(&V::Object(target)),
            constructor: self.constructor(target),
        };
        let proxy = self.alloc(Cell::Object(JsObject::new(None, kind)))?;
        if !revocable {
            return Ok(V::Object(proxy));
        }
        let mut revoke = JsObject::new(
            Some(self.intrinsic("Function.prototype")?),
            Kind::Revoker(Some(proxy)),
        );
        for (name, value) in [("length", V::Number(0.)), ("name", V::text(""))] {
            revoke.insert(
                name.into(),
                Property {
                    configurable: true,
                    ..Property::fixed(value)
                },
            );
        }
        let revoke = self.alloc(Cell::Object(revoke))?;
        let result = self.plain()?;
        self.property(result, "proxy".into(), V::Object(proxy))?;
        self.property(result, "revoke".into(), V::Object(revoke))?;
        Ok(V::Object(result))
    }
    pub(super) fn revoke(&mut self, k: Key) -> Js<V> {
        let Kind::Revoker(slot) = &mut self.object_mut(k)?.kind else {
            return Err(Fault::Internal);
        };
        if let Some(proxy) = slot.take() {
            let Kind::Proxy { pair, .. } = &mut self.object_mut(proxy)?.kind else {
                return Err(Fault::Internal);
            };
            *pair = None;
        }
        Ok(V::Undefined)
    }
    // GetFunctionRealm still visits proxies in a single realm. A prototype
    // getter may revoke a proxy before construction falls back to a default.
    pub(super) fn function_realm(&mut self, mut key: Key) -> Js<usize> {
        loop {
            self.tick()?;
            key = match self.object(key)?.kind {
                Kind::Proxy { pair, .. } => pair.ok_or_else(invalid)?.0,
                Kind::Bound { target, .. } => target,
                _ => return self.heap.realm_of(key).ok_or(Fault::Internal),
            };
        }
    }
    pub(super) fn is_array(&mut self, v: &V) -> Js<bool> {
        let V::Object(mut k) = *v else {
            return Ok(false);
        };
        loop {
            self.tick()?;
            if k == self.global {
                return Ok(false);
            }
            match self.object(k)?.kind {
                Kind::Array => return Ok(true),
                Kind::Proxy { pair, .. } => k = pair.ok_or_else(invalid)?.0,
                _ => return Ok(false),
            }
        }
    }

    // This guard also bounds recursive trap lookup and transparent chains,
    // which do not necessarily enter a JavaScript frame.
    fn with_proxy<T>(
        &mut self,
        k: Key,
        op: &str,
        run: impl FnOnce(&mut Self, Key, V, V) -> Js<T>,
    ) -> Js<T> {
        self.tick()?;
        if self.nested >= self.limits.nested_callbacks.min(16) {
            return Err(Fault::Limit("nested callbacks"));
        }
        let Kind::Proxy { pair, .. } = self.object(k)?.kind else {
            return Err(Fault::Internal);
        };
        let (target, handler) = pair.ok_or_else(invalid)?;
        self.temporary.extend([k, target, handler]);
        self.nested += 1;
        let result = self.get(handler, op).and_then(|trap| {
            require(trap.nullish() || self.callable(&trap))?;
            run(self, target, V::Object(handler), trap)
        });
        self.nested -= 1;
        result
    }

    pub(super) fn proxy_call(
        &mut self,
        k: Key,
        receiver: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        let construct = new_target.is_some();
        require(if construct {
            self.constructor(k)
        } else {
            self.callable(&V::Object(k))
        })?;
        self.with_proxy(
            k,
            if construct { "construct" } else { "apply" },
            |rt, t, h, f| {
                if f.nullish() {
                    return rt.invoke_target(V::Object(t), receiver, args, new_target);
                }
                let list = rt.array_of(args.iter().cloned())?;
                let params = if let Some(new) = new_target {
                    [V::Object(t), list, V::Object(new)]
                } else {
                    [V::Object(t), receiver, list]
                };
                let result = rt.invoke(f, h, &params, false)?;
                require(!construct || matches!(result, V::Object(_)))?;
                Ok(result)
            },
        )
    }
    pub(super) fn proxy_get(&mut self, k: Key, name: &str, receiver: V) -> Js<V> {
        self.with_proxy(k, "get", |rt, t, h, f| {
            if f.nullish() {
                return rt.get_with_receiver(t, name, receiver);
            }
            let result = rt.invoke(f, h, &[V::Object(t), rt.key_value(name)?, receiver], false)?;
            if let Some(p) = rt.own(t, name)?
                && !p.configurable
            {
                match p.access {
                    None if !p.writable => require(same(&p.value, &result))?,
                    Some((V::Undefined, _)) => require(result == V::Undefined)?,
                    _ => {}
                }
            }
            Ok(result)
        })
    }
    pub(super) fn proxy_set(&mut self, k: Key, name: Rc<str>, value: V, receiver: V) -> Js<bool> {
        self.with_proxy(k, "set", |rt, t, h, f| {
            if f.nullish() {
                return rt.set_with_receiver(t, name, value, receiver);
            }
            let ok = rt
                .invoke(
                    f,
                    h,
                    &[V::Object(t), rt.key_value(&name)?, value.clone(), receiver],
                    false,
                )?
                .truth();
            if ok
                && let Some(p) = rt.own(t, &name)?
                && !p.configurable
            {
                match p.access {
                    None if !p.writable => require(same(&p.value, &value))?,
                    Some((_, V::Undefined)) => return Err(invalid()),
                    _ => {}
                }
            }
            Ok(ok)
        })
    }
    fn can_hide(&mut self, k: Key, name: &str) -> Js<()> {
        if let Some(p) = self.own(k, name)? {
            require(p.configurable && self.extensible(k)?)?
        }
        Ok(())
    }
    pub(super) fn proxy_has(&mut self, k: Key, name: &str) -> Js<bool> {
        self.with_proxy(k, "has", |rt, t, h, f| {
            if f.nullish() {
                return rt.has(t, name);
            }
            let ok = rt
                .invoke(f, h, &[V::Object(t), rt.key_value(name)?], false)?
                .truth();
            if !ok {
                rt.can_hide(t, name)?
            }
            Ok(ok)
        })
    }
    pub(super) fn delete_property(&mut self, k: Key, name: &str) -> Js<bool> {
        if !self.is_proxy(k) {
            if let Some((view, i)) = self.typed_index(k, name)? {
                return Ok(i >= self.element_count(view)?);
            }
            return Ok(self.object_mut(k)?.delete(name));
        }
        self.with_proxy(k, "deleteProperty", |rt, t, h, f| {
            if f.nullish() {
                return rt.delete_property(t, name);
            }
            let ok = rt
                .invoke(f, h, &[V::Object(t), rt.key_value(name)?], false)?
                .truth();
            if ok {
                rt.can_hide(t, name)?
            }
            Ok(ok)
        })
    }
    pub(super) fn own(&mut self, k: Key, name: &str) -> Js<Option<Property>> {
        if !self.is_proxy(k) {
            if let Some((view, i)) = self.typed_index(k, name)? {
                let immutable = self.immutable_view(view)?;
                return Ok(self.element_value(view, i)?.map(|v| {
                    let mut p = Property::data(v);
                    p.writable = !immutable;
                    p.configurable = !immutable;
                    p
                }));
            }
            if let Some(unit) = self.object(k)?.string_unit(name) {
                return Ok(Some(Property {
                    enumerable: true,
                    ..Property::fixed(V::String([unit].into()))
                }));
            }
            let obj = self.object(k)?;
            let mut property = obj.fields().get(name).cloned();
            if let Some((env, param)) = obj.mapped_parameter(name) {
                let slot = self
                    .environment(*env)?
                    .slots
                    .get(param)
                    .ok_or(Fault::Internal)?;
                property.as_mut().ok_or(Fault::Internal)?.value = slot.value.clone();
            }
            return Ok(property);
        }
        self.with_proxy(k, "getOwnPropertyDescriptor", |rt, t, h, f| {
            if f.nullish() {
                return rt.own(t, name);
            }
            let result = rt.invoke(f, h, &[V::Object(t), rt.key_value(name)?], false)?;
            if result == V::Undefined {
                rt.can_hide(t, name)?;
                return Ok(None);
            }
            let source = result.key()?;
            let current = rt.own(t, name)?;
            let extensible = rt.extensible(t)?;
            let p = rt.descriptor(source)?.complete(None);
            check_descriptor(current.as_ref(), &p, extensible)?;
            Ok(Some(p))
        })
    }
    pub(super) fn proxy_define(
        &mut self,
        k: Key,
        name: Rc<str>,
        desc: reflect::Descriptor,
    ) -> Js<bool> {
        self.with_proxy(k, "defineProperty", |rt, t, h, f| {
            if f.nullish() {
                return rt.define_descriptor(t, name, desc);
            }
            let d = rt.describe(&desc)?;
            let ok = rt
                .invoke(f, h, &[V::Object(t), rt.key_value(&name)?, d], false)?
                .truth();
            if ok {
                let current = rt.own(t, &name)?;
                let extensible = rt.extensible(t)?;
                if let Some(old) = current {
                    if desc.configurable == Some(false) {
                        require(!old.configurable)?
                    }
                    if !old.configurable && old.writable {
                        require(desc.writable != Some(false))?
                    }
                    require(old.compatible(&desc.complete(Some(old.clone()))))?;
                } else {
                    require(extensible && desc.configurable != Some(false))?;
                }
            }
            Ok(ok)
        })
    }
    pub(super) fn extensible(&mut self, k: Key) -> Js<bool> {
        if !self.is_proxy(k) {
            return Ok(self.object(k)?.extensible);
        }
        self.with_proxy(k, "isExtensible", |rt, t, h, f| {
            if f.nullish() {
                return rt.extensible(t);
            }
            let result = rt.invoke(f, h, &[V::Object(t)], false)?.truth();
            require(result == rt.extensible(t)?)?;
            Ok(result)
        })
    }
    pub(super) fn prevent_extensions(&mut self, k: Key) -> Js<bool> {
        if !self.is_proxy(k) {
            if let Kind::View(v) = self.object(k)?.kind
                && v.element.is_some()
                && !self.fixed_typed_array(v)?
            {
                return Ok(false);
            }
            self.object_mut(k)?.extensible = false;
            return Ok(true);
        }
        self.with_proxy(k, "preventExtensions", |rt, t, h, f| {
            if f.nullish() {
                return rt.prevent_extensions(t);
            }
            let ok = rt.invoke(f, h, &[V::Object(t)], false)?.truth();
            require(!ok || !rt.extensible(t)?)?;
            Ok(ok)
        })
    }
    pub(super) fn prototype(&mut self, k: Key) -> Js<Option<Key>> {
        if !self.is_proxy(k) {
            return Ok(self.object(k)?.proto);
        }
        self.with_proxy(k, "getPrototypeOf", |rt, t, h, f| {
            if f.nullish() {
                return rt.prototype(t);
            }
            let v = rt.invoke(f, h, &[V::Object(t)], false)?;
            let proto = if v == V::Null { None } else { Some(v.key()?) };
            require(rt.extensible(t)? || proto == rt.prototype(t)?)?;
            Ok(proto)
        })
    }
    pub(super) fn proxy_set_proto(&mut self, k: Key, proto: Option<Key>) -> Js<bool> {
        self.with_proxy(k, "setPrototypeOf", |rt, t, h, f| {
            if f.nullish() {
                return rt.set_proto(t, proto);
            }
            let ok = rt
                .invoke(
                    f,
                    h,
                    &[V::Object(t), proto.map(V::Object).unwrap_or(V::Null)],
                    false,
                )?
                .truth();
            require(!ok || rt.extensible(t)? || proto == rt.prototype(t)?)?;
            Ok(ok)
        })
    }
    pub(super) fn own_keys(&mut self, k: Key) -> Js<Vec<Rc<str>>> {
        if !self.is_proxy(k) {
            let keys = self.object(k)?.keys();
            let len = match &self.object(k)?.kind {
                Kind::View(view) if view.element.is_some() => self.element_count(*view)?,
                Kind::Boxed(V::String(s)) => s.len(),
                _ => 0,
            };
            if len != 0 {
                if len > self.limits.operands.saturating_sub(keys.len()) {
                    return Err(Fault::Limit("indexed property keys"));
                }
                let mut out = Vec::with_capacity(len + keys.len());
                for i in 0..len {
                    self.tick()?;
                    out.push(i.to_string().into())
                }
                out.extend(keys);
                return Ok(out);
            }
            return Ok(keys);
        }
        self.with_proxy(k, "ownKeys", |rt, t, h, f| {
            if f.nullish() {
                return rt.own_keys(t);
            }
            let result = rt.invoke(f, h, &[V::Object(t)], false)?.key()?;
            let mut names = Vec::new();
            let mut seen = std::collections::HashSet::new();
            for item in rt.list(result)? {
                require(matches!(item, V::String(_) | V::Symbol(_)))?;
                item.trace(&mut |k| rt.temporary.push(k));
                let name: Rc<str> = item.property_key()?.into();
                require(seen.insert(name.clone()))?;
                names.push(name);
            }
            let extensible = rt.extensible(t)?;
            let keys = rt.own_keys(t)?;
            for key in &keys {
                let desc = rt.own(t, key)?;
                if !extensible || desc.is_some_and(|d| !d.configurable) {
                    require(seen.contains(key))?
                }
            }
            require(extensible || keys.len() == names.len())?;
            Ok(names)
        })
    }
}

fn check_descriptor(old: Option<&Property>, new: &Property, extensible: bool) -> Js<()> {
    match old {
        None => require(extensible && new.configurable),
        Some(p) => {
            require(p.compatible(new))?;
            if !new.configurable {
                require(!p.configurable)?;
                require(!p.writable || new.writable)?;
            }
            Ok(())
        }
    }
}

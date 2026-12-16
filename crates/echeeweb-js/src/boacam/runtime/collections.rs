//! Ordered keyed collections and weak references. Iterator positions are
//! stable across deletion. Reinsertion always appends a new record.
use super::*;
mod operations;
use builtin::arg;
use object::Kind;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone)]
struct SameValueZero(V);
impl PartialEq for SameValueZero {
    fn eq(&self, rhs: &Self) -> bool {
        self.0 == rhs.0
            || matches!((&self.0,&rhs.0),(V::Number(a),V::Number(b)) if a.is_nan() && b.is_nan())
    }
}
impl Eq for SameValueZero {}
impl Hash for SameValueZero {
    fn hash<H: Hasher>(&self, h: &mut H) {
        std::mem::discriminant(&self.0).hash(h);
        match &self.0 {
            V::Number(n) => {
                let normalized = if n.is_nan() {
                    f64::NAN
                } else if *n == 0. {
                    0.
                } else {
                    *n
                };
                normalized.to_bits().hash(h)
            }
            V::String(s) => s.hash(h),
            V::Big(n) => n.hash(h),
            V::Object(k) | V::Symbol(k) => k.hash(h),
            V::Bool(b) => b.hash(h),
            _ => {}
        }
    }
}

#[derive(Debug)]
pub(super) struct Table {
    class: &'static str,
    weak: bool,
    map: bool,
    positions: HashMap<SameValueZero, usize>,
    rows: Vec<Option<(V, V)>>,
}

fn identity(v: &V) -> Option<Key> {
    match v {
        V::Symbol(k) | V::Object(k) => Some(*k),
        _ => None,
    }
}

impl Table {
    fn new(class: &'static str) -> Self {
        Self {
            class,
            weak: class.starts_with("Weak"),
            map: class.ends_with("Map"),
            positions: HashMap::new(),
            rows: Vec::new(),
        }
    }
    fn position(&self, key: &V) -> Option<usize> {
        self.positions.get(&SameValueZero(key.clone())).copied()
    }
    fn remove(&mut self, key: &V) -> bool {
        if let Some(pos) = self.positions.remove(&SameValueZero(key.clone())) {
            self.rows[pos] = None;
            true
        } else {
            false
        }
    }
    fn next(&self, pos: usize) -> Option<(usize, V, V)> {
        self.rows
            .iter()
            .enumerate()
            .skip(pos)
            .find_map(|(i, item)| item.as_ref().map(|(k, v)| (i + 1, k.clone(), v.clone())))
    }
}

#[derive(Debug)]
pub(super) struct Cursor {
    class: &'static str,
    source: Option<Key>,
    index: usize,
    method: &'static str,
}

#[derive(Debug)]
struct Registration {
    target: Option<Key>,
    held: V,
    token: Option<Key>,
}
#[derive(Debug)]
pub(super) struct Registry {
    callback: V,
    records: Vec<Registration>,
}

impl Trace for Kind {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        match self {
            Kind::Proxy {
                pair: Some((target, handler)),
                ..
            } => {
                visit(*target);
                visit(*handler)
            }
            Kind::Arguments(map) => {
                // All mapped parameters belong to the same call.
                if let Some((env, _)) = map.values().next() {
                    visit(*env)
                }
            }
            Kind::Collator(_, Some(compare))
            | Kind::NumberFormat(_, Some(compare))
            | Kind::DateTimeFormat(_, Some(compare)) => visit(*compare),
            Kind::ShadowRealm { lexical, .. } => visit(*lexical),
            Kind::DisposableStack(Some(resources))
            | Kind::AsyncDisposableStack(Some(resources)) => resources.trace(visit),
            Kind::Matches(Some(iter)) => visit(iter.matcher),
            Kind::Bound {
                target,
                receiver,
                arguments,
                ..
            } => {
                visit(*target);
                receiver.trace(visit);
                for v in arguments {
                    v.trace(visit)
                }
            }
            Kind::AsyncFromSync(iter, next) => {
                iter.trace(visit);
                next.trace(visit);
            }
            Kind::Generator(state) => state.trace(visit),
            Kind::AsyncGenerator(state) => state.trace(visit),
            Kind::Promise(p) => p.trace(visit),
            Kind::PromiseFunction(f) => f.trace(visit),
            Kind::Class(c) => c.trace(visit),
            Kind::Arrow(v, _) => v.trace(visit),
            Kind::AutoAccessor { token, .. } => visit(*token),
            Kind::Helper(state) => state.trace(visit),
            Kind::WrappedIterator(iter, next) => {
                iter.trace(visit);
                next.trace(visit);
            }
            Kind::WrappedFunction(target) | Kind::Revoker(Some(target)) => visit(*target),
            Kind::Collection(t) if !t.weak => {
                for (key, value) in t.rows.iter().flatten() {
                    key.trace(visit);
                    value.trace(visit);
                }
            }
            Kind::Cursor(Cursor {
                source: Some(k), ..
            }) => visit(*k),
            Kind::Registry(r) => {
                r.callback.trace(visit);
                for record in &r.records {
                    record.held.trace(visit)
                }
            }
            Kind::Symbol { description, .. } => description.trace(visit),
            _ => {}
        }
    }
    fn has_weak_edges(&self) -> bool {
        matches!(
            self,
            Kind::WeakRef(Some(_)) | Kind::Registry(_) | Kind::Collection(Table { weak: true, .. })
        )
    }
    fn ephemerons(&self, visit: &mut dyn FnMut(Key, Key)) {
        if let Kind::Collection(t) = self
            && t.weak
            && t.map
        {
            for (k, v) in t.rows.iter().flatten() {
                if let (Some(key), Some(value)) = (identity(k), identity(v)) {
                    visit(key, value)
                }
            }
        }
    }
    fn clear_dead(&mut self, live: &dyn Fn(Key) -> bool) {
        match self {
            Kind::Collection(t) if t.weak => {
                t.positions.retain(|k, i| {
                    if identity(&k.0).is_some_and(live) {
                        true
                    } else {
                        t.rows[*i] = None;
                        false
                    }
                });
            }
            Kind::WeakRef(target) => *target = target.filter(|k| live(*k)),
            Kind::Registry(r) => {
                for record in &mut r.records {
                    record.target = record.target.filter(|k| live(*k));
                    record.token = record.token.filter(|k| live(*k));
                }
            }
            _ => {}
        }
    }
}
fn invalid() -> Fault {
    Fault::Native(NativeError::Type, "Incompatible collection receiver")
}
fn bad_key() -> Fault {
    Fault::Native(NativeError::Type, "Invalid weak key")
}

impl Runtime {
    fn table(&self, k: Key) -> Js<&Table> {
        match &self.object(k)?.kind {
            Kind::Collection(t) => Ok(t),
            _ => Err(invalid()),
        }
    }
    fn table_mut(&mut self, k: Key) -> Js<&mut Table> {
        match &mut self.object_mut(k)?.kind {
            Kind::Collection(t) => Ok(t),
            _ => Err(invalid()),
        }
    }
    fn put(&mut self, k: Key, mut key: V, value: V) -> Js<()> {
        let table = self.table(k)?;
        if table.weak && self.weak_key(&key).is_none() {
            return Err(bad_key());
        }
        if let Some(index) = table.position(&key) {
            if table.map {
                self.table_mut(k)?.rows[index]
                    .as_mut()
                    .ok_or(Fault::Internal)?
                    .1 = value;
            }
            return Ok(());
        }
        if matches!(key,V::Number(n) if n==0.) {
            key = V::Number(0.)
        }
        self.charge_slot("")?;
        let t = self.table_mut(k)?;
        t.positions.insert(SameValueZero(key.clone()), t.rows.len());
        let value = if t.map { value } else { key.clone() };
        t.rows.push(Some((key, value)));
        Ok(())
    }
    fn instance(&mut self, class: &str, kind: Kind) -> Js<Key> {
        let proto = self.intrinsic(&format!("{class}.prototype"))?;
        self.alloc(Cell::Object(JsObject::new(Some(proto), kind)))
    }
    fn collection_instance(&mut self, class: &str, new: Key, kind: Kind) -> Js<Key> {
        let proto = self.constructor_prototype(new, class)?;
        self.alloc(Cell::Object(JsObject::new(Some(proto), kind)))
    }
    fn collection_new(&mut self, class: &'static str, first: V, new: Key) -> Js<V> {
        match class {
            "WeakRef" => {
                let key = self.weak_key(&first).ok_or_else(bad_key)?;
                self.kept.insert(key);
                Ok(V::Object(self.collection_instance(
                    class,
                    new,
                    Kind::WeakRef(Some(key)),
                )?))
            }
            "FinalizationRegistry" => {
                if !self.callable(&first) {
                    return Err(invalid());
                }
                let k = self.collection_instance(
                    class,
                    new,
                    Kind::Registry(Registry {
                        callback: first,
                        records: Vec::new(),
                    }),
                )?;
                self.registries.push(k);
                Ok(V::Object(k))
            }
            _ => {
                let table = Table::new(class);
                let map = table.map;
                let k = self.collection_instance(class, new, Kind::Collection(table))?;
                if !first.nullish() {
                    let adder = self.get(k, if map { "set" } else { "add" })?;
                    if !self.callable(&adder) {
                        return Err(invalid());
                    }
                    adder.trace(&mut |key| self.temporary.push(key));
                    let iterator = self.iterator(first)?;
                    let mark = self.temporary.len();
                    while let Some(item) = self.advance(&iterator)? {
                        let result = (|| {
                            if map {
                                let entry = item.key()?;
                                self.temporary.push(entry);
                                let key = self.get(entry, "0")?;
                                key.trace(&mut |key| self.temporary.push(key));
                                let pair = [key, self.get(entry, "1")?];
                                self.invoke(adder.clone(), V::Object(k), &pair, false)
                            } else {
                                self.invoke(adder.clone(), V::Object(k), &[item], false)
                            }
                        })();
                        if let Err(e) = result {
                            return Err(self.close_throw(&iterator, e));
                        }
                        self.finish_iteration(mark);
                    }
                }
                Ok(V::Object(k))
            }
        }
    }

    pub(super) fn collection_builtin(
        &mut self,
        id: &'static str,
        this: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        let first = arg(args, 0);
        if matches!(id, "Set.species" | "Map.species") {
            return Ok(this);
        }
        if id == "Map.groupBy" {
            return self.group_by(args, true);
        }
        let Some((class, method)) = id.split_once(".prototype.") else {
            let new =
                new_target.ok_or(Fault::Native(NativeError::Type, "Constructor requires new"))?;
            return self.collection_new(id, first, new);
        };
        let k = if class == "Array" {
            self.box_value(this.clone())?
        } else {
            this.key()?
        };
        if class == "TypedArray" && self.iterator_view_length(k)?.is_none() {
            return Err(invalid());
        }
        match class {
            "WeakRef" => {
                let Kind::WeakRef(target) = self.object(k)?.kind else {
                    return Err(invalid());
                };
                if let Some(key) = target {
                    self.kept.insert(key);
                    return Ok(self.weak_value(key));
                }
                return Ok(V::Undefined);
            }
            "FinalizationRegistry" => return self.registry_method(k, method, args),
            "ArrayIterator" | "MapIterator" | "SetIterator" | "StringIterator" => {
                return self.cursor_next(k, class);
            }
            "Array" | "TypedArray" => return self.cursor(k, method, "ArrayIterator"),
            _ => {}
        }
        let t = self.table(k)?;
        if t.class != class {
            return Err(invalid());
        }
        match method {
            "size" => Ok(V::Number(t.positions.len() as f64)),
            "getOrInsert" | "getOrInsertComputed" => {
                self.map_insert(k, first, arg(args, 1), method == "getOrInsertComputed")
            }
            "difference"
            | "intersection"
            | "union"
            | "symmetricDifference"
            | "isSubsetOf"
            | "isSupersetOf"
            | "isDisjointFrom" => self.set_operation(k, method, first),
            "get" => Ok(t
                .position(&first)
                .and_then(|i| t.rows[i].as_ref())
                .map_or(V::Undefined, |(_, v)| v.clone())),
            "has" => Ok(V::Bool(t.position(&first).is_some())),
            "add" | "set" => {
                self.put(k, first, arg(args, 1))?;
                Ok(this)
            }
            "delete" => Ok(V::Bool(self.table_mut(k)?.remove(&first))),
            "clear" => {
                let t = self.table_mut(k)?;
                for (_, i) in t.positions.drain() {
                    t.rows[i] = None
                }
                Ok(V::Undefined)
            }
            "keys" | "values" | "entries" => self.cursor(
                k,
                method,
                if class == "Map" {
                    "MapIterator"
                } else {
                    "SetIterator"
                },
            ),
            "forEach" => {
                if !self.callable(&first) {
                    return Err(invalid());
                }
                let receiver = arg(args, 1);
                let mut pos = 0;
                while let Some((next, key, value)) = self.table(k)?.next(pos) {
                    self.tick()?;
                    self.invoke(
                        first.clone(),
                        receiver.clone(),
                        &[value, key, this.clone()],
                        false,
                    )?;
                    pos = next;
                }
                Ok(V::Undefined)
            }
            _ => Err(Fault::Internal),
        }
    }

    fn registry_method(&mut self, k: Key, method: &str, args: &[V]) -> Js<V> {
        if !matches!(self.object(k)?.kind, Kind::Registry(_)) {
            return Err(invalid());
        }
        let key = self.weak_key(&arg(args, 0)).ok_or_else(bad_key)?;
        if method == "unregister" {
            let Kind::Registry(r) = &mut self.object_mut(k)?.kind else {
                return Err(invalid());
            };
            let before = r.records.len();
            r.records.retain(|rec| rec.token != Some(key));
            return Ok(V::Bool(before != r.records.len()));
        }
        let held = arg(args, 1);
        if identity(&held) == Some(key) {
            return Err(bad_key());
        }
        let token = match arg(args, 2) {
            V::Undefined => None,
            v => Some(self.weak_key(&v).ok_or_else(bad_key)?),
        };
        self.charge_slot("")?;
        let Kind::Registry(r) = &mut self.object_mut(k)?.kind else {
            return Err(invalid());
        };
        r.records.push(Registration {
            target: Some(key),
            held,
            token,
        });
        Ok(V::Undefined)
    }

    // Never call script code from mark or sweep. A cleanup callback can
    // unregister later entries, allocate and even request another collection.
    pub(super) fn cleanup_registries(&mut self) -> Js<()> {
        let mut result = Ok(());
        for key in self.registries.clone() {
            while let Some(Cell::Object(JsObject {
                kind: Kind::Registry(r),
                ..
            })) = self.heap.get(key)
            {
                let Some(index) = r.records.iter().position(|rec| rec.target.is_none()) else {
                    break;
                };
                if let Err(e) = self.admit_callback() {
                    result = Err(e);
                    break;
                }
                let Kind::Registry(r) = &mut self.object_mut(key)?.kind else {
                    return Err(Fault::Internal);
                };
                let held = r.records.swap_remove(index).held;
                let callback = r.callback.clone();
                self.temporary.push(key);
                let outcome = self.invoke_admitted(callback, V::Undefined, &[held], None);
                self.temporary.clear();
                self.kept.clear();
                if let Err(e) = outcome {
                    if e.fatal() {
                        result = Err(e)
                    }
                    break;
                }
            }
            if result.is_err() {
                break;
            }
        }
        self.publish();
        result
    }

    pub(super) fn cursor(
        &mut self,
        source: Key,
        method: &'static str,
        class: &'static str,
    ) -> Js<V> {
        let cursor = Cursor {
            class,
            source: Some(source),
            index: 0,
            method,
        };
        Ok(V::Object(self.instance(class, Kind::Cursor(cursor))?))
    }
    fn cursor_next(&mut self, k: Key, expected: &str) -> Js<V> {
        let Kind::Cursor(Cursor {
            class,
            source,
            index,
            method,
        }) = self.object(k)?.kind
        else {
            return Err(invalid());
        };
        if class != expected {
            return Err(invalid());
        }
        let item = if let Some(key) = source {
            if matches!(class, "MapIterator" | "SetIterator")
                && let Kind::Collection(t) = &self.object(key)?.kind
            {
                t.next(index)
            } else if method == "string"
                && let Kind::Boxed(V::String(units)) = &self.object(key)?.kind
            {
                units.get(index).map(|c| {
                    let pair = (0xd800..=0xdbff).contains(c)
                        && units
                            .get(index + 1)
                            .is_some_and(|d| (0xdc00..=0xdfff).contains(d));
                    let end = index + 1 + usize::from(pair);
                    (
                        end,
                        V::Number(index as f64),
                        V::String(units[index..end].into()),
                    )
                })
            } else {
                self.temporary.push(key);
                let length = if let Some(n) = self.iterator_view_length(key)? {
                    n
                } else {
                    let v = self.get(key, "length")?;
                    self.primitive(v, "number")?.number()? as usize
                };
                if index >= length {
                    None
                } else {
                    // A getter for this index can advance the iterator again
                    // or throw. Both paths observe the increment.
                    let Kind::Cursor(cursor) = &mut self.object_mut(k)?.kind else {
                        return Err(invalid());
                    };
                    cursor.index = index + 1;
                    let value = if method == "keys" {
                        V::Undefined
                    } else {
                        self.get(key, &index.to_string())?
                    };
                    Some((index + 1, V::Number(index as f64), value))
                }
            }
        } else {
            None
        };
        let Kind::Cursor(cursor) = &mut self.object_mut(k)?.kind else {
            return Err(invalid());
        };
        let done = item.is_none();
        let value = if let Some((next, key, value)) = item {
            if class != "ArrayIterator" {
                cursor.index = next;
            }
            match method {
                "keys" => key,
                "entries" => self.array_of([key, value])?,
                _ => value,
            }
        } else {
            cursor.source = None;
            V::Undefined
        };
        self.iter_result(value, done)
    }

    pub(super) fn iter_result(&mut self, value: V, done: bool) -> Js<V> {
        let result = self.plain()?;
        self.property(result, "value".into(), value)?;
        self.property(result, "done".into(), V::Bool(done))?;
        Ok(V::Object(result))
    }
    pub(super) fn iterator(&mut self, input: V) -> Js<(V, V)> {
        self.optional_iterator(input)?
            .ok_or(Fault::Native(NativeError::Type, "Value is not iterable"))
    }

    // Array.from also accepts array-like objects. Read the iterator getter
    // only once, even if it changes the receiver or returns a new function.
    pub(super) fn optional_iterator(&mut self, input: V) -> Js<Option<(V, V)>> {
        let key = self.box_value(input.clone())?;
        let method = self.get_with_receiver(
            key,
            &self.symbols.well_known("iterator")?.symbol_name(),
            input.clone(),
        )?;
        if method.nullish() {
            return Ok(None);
        }
        let iter = self.invoke(method, input, &[], false)?;
        self.iterator_record(iter).map(Some)
    }
    pub(super) fn iterator_record(&mut self, iter: V) -> Js<(V, V)> {
        let key = iter.key()?;
        self.temporary.push(key);
        let next = self.get(key, "next")?;
        next.trace(&mut |k| self.temporary.push(k));
        Ok((iter, next))
    }
    pub(super) fn advance(&mut self, iter: &(V, V)) -> Js<Option<V>> {
        let result = self
            .invoke(iter.1.clone(), iter.0.clone(), &[], false)?
            .key()?;
        if self.get(result, "done")?.truth() {
            Ok(None)
        } else {
            Ok(Some(self.get(result, "value")?))
        }
    }
    pub(super) fn close_iterator(&mut self, iter: &(V, V)) -> Js<()> {
        let method = self.get(iter.0.key()?, "return")?;
        if !method.nullish() {
            self.invoke(method, iter.0.clone(), &[], false)?.key()?;
        }
        Ok(())
    }
}

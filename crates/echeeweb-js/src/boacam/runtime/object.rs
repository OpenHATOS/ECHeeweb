//! Ordinary objects, property descriptors and prototype traversal.
use super::*;

#[derive(Debug)]
pub(super) enum Kind {
    Ordinary,
    // A mapped index has one source of truth: the parameter slot. Its
    // property stores only the attributes until the mapping is removed.
    Arguments(HashMap<u32, (Key, Rc<str>)>),
    Class(Rc<classes::Class>),
    Method,
    GeneratorFunction {
        asynchronous: bool,
    },
    AsyncFunction,
    AsyncFromSync(V, V),
    Promise(Box<promise::State>),
    PromiseFunction(Rc<promise::Function>),
    SloppyFunction,
    Generator(generator::State),
    AsyncGenerator(Box<promise::AsyncGenerator>),
    AutoAccessor {
        token: Key,
        set: bool,
    },
    Arrow(V, bool),
    Error(Rc<[u16]>),
    DisposableStack(Option<disposable::Resources>),
    AsyncDisposableStack(Option<disposable::Resources>),
    Date(f64),
    Instant(temporal_rs::Instant),
    Duration(Rc<temporal_rs::Duration>),
    PlainTime(Rc<temporal_rs::PlainTime>),
    PlainMonthDay(Rc<temporal_rs::PlainMonthDay>),
    PlainYearMonth(Rc<temporal_rs::PlainYearMonth>),
    PlainDate(Rc<temporal_rs::PlainDate>),
    PlainDateTime(Rc<temporal_rs::PlainDateTime>),
    ZonedDateTime(Rc<temporal_rs::ZonedDateTime>),

    Locale(Rc<str>),
    Collator(Rc<intl::Collation>, Option<Key>),
    Compare(Rc<intl::Collation>),
    RelativeTimeFormat(Rc<intl::RelativeTime>),
    Segmenter(Rc<intl::Segmenter>),
    Segments(Rc<intl::Segments>),
    SegmentIterator(Rc<intl::Segments>, usize),
    DurationFormat(Rc<intl::DurationFormat>),
    DisplayNames(Rc<intl::DisplayNames>),
    ListFormat(Rc<intl::ListFormat>),
    PluralRules(Rc<intl::PluralState>),
    DateTimeFormat(Rc<intl::DateTimeFormat>, Option<Key>),
    FormatDate(Rc<intl::DateTimeFormat>),
    NumberFormat(Rc<intl::NumberFormat>, Option<Key>),
    FormatNumber(Rc<intl::NumberFormat>),
    RawJson(Rc<[u16]>),
    RegExp(regexp::Pattern),
    Matches(Option<regexp::Matches>),
    Proxy {
        pair: Option<(Key, Key)>,
        callable: bool,
        constructor: bool,
    },
    ShadowRealm {
        id: usize,
        lexical: Key,
    },
    WrappedFunction(Key),
    Revoker(Option<Key>),
    Array,
    Collection(collections::Table),
    Cursor(collections::Cursor),
    Helper(iterator::HelperState),
    WrappedIterator(V, V),
    WeakRef(Option<Key>),
    Registry(collections::Registry),
    Symbol {
        description: V,
        registered: bool,
    },
    Storage(views::Storage),
    View(views::View),
    Bound {
        target: Key,
        receiver: V,
        arguments: Vec<V>,
        constructor: bool,
    },
    Builtin(&'static str, Rc<str>),
    Boxed(V),
}

#[derive(Clone, Debug)]
pub(super) struct Property {
    pub value: V,
    pub access: Option<(V, V)>,
    pub writable: bool,
    pub enumerable: bool,
    pub configurable: bool,
}

impl Property {
    pub fn data(value: V) -> Self {
        Self {
            value,
            access: None,
            writable: true,
            enumerable: true,
            configurable: true,
        }
    }
    pub fn hidden(value: V) -> Self {
        Self {
            enumerable: false,
            ..Self::data(value)
        }
    }
    pub fn fixed(value: V) -> Self {
        Self {
            writable: false,
            configurable: false,
            ..Self::hidden(value)
        }
    }
    pub fn accessor(get: V, set: V) -> Self {
        Self {
            access: Some((get, set)),
            writable: false,
            ..Self::data(V::Undefined)
        }
    }
    pub fn compatible(&self, new: &Self) -> bool {
        if self.configurable {
            return true;
        }
        if new.configurable || new.enumerable != self.enumerable {
            return false;
        }
        match (&self.access, &new.access) {
            (Some((a, b)), Some((x, y))) => a == x && b == y,
            (None, None) => self.writable || (!new.writable && same(&self.value, &new.value)),
            _ => false,
        }
    }
}

pub(super) fn same(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::Number(x), V::Number(y)) => x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan()),
        _ => a == b,
    }
}

pub(super) fn index(name: &str) -> Option<u32> {
    if name.starts_with('+') || name.len() > 1 && name.starts_with('0') {
        return None;
    }
    name.parse::<u32>().ok().filter(|n| *n != u32::MAX)
}

pub(super) struct Object {
    pub kind: Kind,
    pub proto: Option<Key>,
    pub extensible: bool,
    fields: HashMap<Rc<str>, Property>,
    // False proves that no public property holds a heap key. Once a key
    // is stored, keep tracing even after deletion or replacement.
    trace_fields: bool,
    // Never query this table through the object's public internal methods.
    pub private: HashMap<Key, Property>,
    order: Vec<Rc<str>>,
    pub symbols: HashMap<Rc<str>, Key>,
}

impl Object {
    pub fn new(proto: Option<Key>, kind: Kind) -> Self {
        let mut obj = Self {
            kind,
            proto,
            extensible: true,
            fields: HashMap::new(),
            trace_fields: false,
            private: HashMap::new(),
            order: Vec::new(),
            symbols: HashMap::new(),
        };
        if let Kind::Boxed(V::String(s)) = &obj.kind {
            obj.insert("length".into(), Property::fixed(V::Number(s.len() as f64)));
        }
        if matches!(obj.kind, Kind::Array) {
            obj.insert(
                "length".into(),
                Property {
                    writable: true,
                    ..Property::fixed(V::Number(0.))
                },
            );
        }
        obj
    }
    pub fn fields(&self) -> &HashMap<Rc<str>, Property> {
        &self.fields
    }

    pub fn insert(&mut self, name: Rc<str>, desc: Property) {
        if !self.trace_fields {
            self.trace_fields = desc.access.is_some();
            desc.value.trace(&mut |_| self.trace_fields = true);
        }
        if !self.fields.contains_key(&name) {
            self.order.push(name.clone());
        }
        self.fields.insert(name, desc);
    }
    pub fn string_unit(&self, name: &str) -> Option<u16> {
        let Kind::Boxed(V::String(s)) = &self.kind else {
            return None;
        };
        s.get(index(name)? as usize).copied()
    }
    pub fn mapped_parameter(&self, name: &str) -> Option<&(Key, Rc<str>)> {
        let Kind::Arguments(map) = &self.kind else {
            return None;
        };
        map.get(&index(name)?)
    }
    pub fn delete(&mut self, name: &str) -> bool {
        if self.string_unit(name).is_some() {
            return false;
        }
        if self.fields.get(name).is_some_and(|p| !p.configurable) {
            return false;
        }
        if self.fields.remove(name).is_some() {
            if let Kind::Arguments(map) = &mut self.kind
                && let Some(i) = index(name)
            {
                map.remove(&i);
            }
            self.symbols.remove(name);
            self.order.retain(|n| &**n != name);
        }
        true
    }
    pub fn keys(&self) -> Vec<Rc<str>> {
        let mut keys = self.order.clone();
        // Stable sort preserves insertion order for the non-index keys.
        keys.sort_by_key(|k| (self.symbols.contains_key(k), index(k).unwrap_or(u32::MAX)));
        keys
    }
}

impl Trace for Object {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        for key in self.symbols.values() {
            visit(*key)
        }
        self.kind.trace(visit);
        if let Some(proto) = self.proto {
            visit(proto)
        }
        if let Kind::View(v) = self.kind {
            visit(v.buffer)
        }
        if let Kind::Boxed(v) = &self.kind {
            v.trace(visit)
        }
        for k in self.private.keys() {
            visit(*k)
        }
        // A large numeric array can survive many collections between writes.
        // Symbols, private properties, prototypes and internal slots have
        // independent edges and must still be visited.
        let public = self
            .trace_fields
            .then(|| self.fields.values())
            .into_iter()
            .flatten();
        for p in public.chain(self.private.values()) {
            p.value.trace(visit);
            if let Some((get, set)) = &p.access {
                get.trace(visit);
                set.trace(visit)
            }
        }
    }
}

impl Runtime {
    pub(super) fn object(&self, k: Key) -> Js<&Object> {
        match self.heap.get(k) {
            Some(Cell::Object(o) | Cell::Function { properties: o, .. } | Cell::Native(_, o)) => {
                Ok(o)
            }
            _ => Err(Fault::Native(NativeError::Type, "Expected an object")),
        }
    }
    pub(super) fn object_mut(&mut self, k: Key) -> Js<&mut Object> {
        match self.heap.get_mut(k) {
            Some(Cell::Object(o) | Cell::Function { properties: o, .. } | Cell::Native(_, o)) => {
                Ok(o)
            }
            _ => Err(Fault::Native(NativeError::Type, "Expected an object")),
        }
    }
    pub(super) fn ordinary(&mut self, proto: Option<Key>) -> Js<Key> {
        self.alloc(Cell::Object(Object::new(proto, Kind::Ordinary)))
    }
    pub(super) fn creation_prototype(&mut self, target: Option<Key>, class: &str) -> Js<Key> {
        match target {
            Some(key) => self.constructor_prototype(key, class),
            None => self.intrinsic(&format!("{class}.prototype")),
        }
    }
    pub(super) fn constructor_prototype(&mut self, new: Key, class: &str) -> Js<Key> {
        match self.get(new, "prototype")? {
            V::Object(k) => Ok(k),
            _ => {
                let owner = self.function_realm(new)?;
                self.realm_intrinsic(owner, &format!("{class}.prototype"))
            }
        }
    }
    pub(super) fn plain(&mut self) -> Js<Key> {
        self.ordinary(Some(self.intrinsic("Object.prototype")?))
    }
    pub(super) fn array(&mut self) -> Js<Key> {
        self.alloc(Cell::Object(Object::new(
            Some(self.intrinsic("Array.prototype")?),
            Kind::Array,
        )))
    }
    pub(super) fn array_of(&mut self, items: impl IntoIterator<Item = V>) -> Js<V> {
        let k = self.array()?;
        for (i, v) in items.into_iter().enumerate() {
            self.property(k, i.to_string().into(), v)?;
        }
        Ok(V::Object(k))
    }
    pub(super) fn callable(&self, value: &V) -> bool {
        matches!(value,V::Object(k) if matches!(self.heap.get(*k),Some(Cell::Native(..)|Cell::Function{..}|Cell::Object(Object{kind:Kind::PromiseFunction(_)|Kind::Builtin(..)|Kind::AutoAccessor{..}|Kind::Compare(_)|Kind::FormatDate(_)|Kind::FormatNumber(_)|Kind::Bound{..}|Kind::WrappedFunction(_)|Kind::Revoker(_)|Kind::Proxy{callable:true,..},..}))))
    }
    fn property_owner(&mut self, k: Key, name: &str) -> Js<Option<Key>> {
        let mut cursor = Some(k);
        while let Some(owner) = cursor {
            self.tick()?;
            let o = self.object(owner)?;
            if matches!(o.kind, Kind::Proxy { .. })
                || o.fields.contains_key(name)
                || o.string_unit(name).is_some()
                || self.typed_index(owner, name)?.is_some()
            {
                return Ok(Some(owner));
            }
            cursor = o.proto;
        }
        Ok(None)
    }
    pub(super) fn has(&mut self, k: Key, name: &str) -> Js<bool> {
        if let Some(owner) = self.property_owner(k, name)? {
            if self.is_proxy(owner) {
                return self.proxy_has(owner, name);
            }
            if let Some((view, i)) = self.typed_index(owner, name)? {
                return Ok(i < self.element_count(view)?);
            }
            return Ok(true);
        }
        Ok(false)
    }
    pub(super) fn get(&mut self, k: Key, name: &str) -> Js<V> {
        self.get_with_receiver(k, name, V::Object(k))
    }
    pub(super) fn get_with_receiver(&mut self, k: Key, name: &str, receiver: V) -> Js<V> {
        let Some(owner) = self.property_owner(k, name)? else {
            return Ok(V::Undefined);
        };
        if self.is_proxy(owner) {
            return self.proxy_get(owner, name, receiver);
        }
        if let Some((view, i)) = self.typed_index(owner, name)? {
            return Ok(self.element_value(view, i)?.unwrap_or(V::Undefined));
        }
        let p = self.own(owner, name)?.ok_or(Fault::Internal)?;
        match p.access {
            None => Ok(p.value),
            Some((V::Undefined, _)) => Ok(V::Undefined),
            Some((getter, _)) => self.invoke(getter, receiver, &[], false),
        }
    }
    pub(super) fn set(&mut self, k: Key, name: Rc<str>, value: V) -> Js<bool> {
        self.set_with_receiver(k, name, value, V::Object(k))
    }
    pub(super) fn set_with_receiver(
        &mut self,
        k: Key,
        name: Rc<str>,
        value: V,
        receiver: V,
    ) -> Js<bool> {
        if let Some(owner) = self.property_owner(k, &name)? {
            if self.is_proxy(owner) {
                return self.proxy_set(owner, name, value, receiver);
            }
            if let Some((view, i)) = self.typed_index(owner, &name)? {
                if self.immutable_view(view)? {
                    return Ok(false);
                }
                if receiver == V::Object(owner) {
                    self.view_write(view, i, &value)?;
                    return Ok(true);
                }
                if i >= self.element_count(view)? {
                    return Ok(true);
                }
            }
            let p = self.own(owner, &name)?.ok_or(Fault::Internal)?;
            if let Some((_, set)) = p.access {
                if set == V::Undefined {
                    return Ok(false);
                }
                self.invoke(set, receiver, &[value], false)?;
                return Ok(true);
            }
            if !p.writable {
                return Ok(false);
            }
        }
        // A writable data property on the target permits a write to the
        // receiver. Never call an accessor found only on the receiver.
        let V::Object(dest) = receiver else {
            return Ok(false);
        };
        if let Some(own) = self.own(dest, &name)? {
            if own.access.is_some() || !own.writable {
                return Ok(false);
            }
            return self.define_descriptor(
                dest,
                name,
                reflect::Descriptor {
                    value: Some(value),
                    ..Default::default()
                },
            );
        }
        self.define_own(dest, name, Property::data(value))
    }
    pub(super) fn property(&mut self, k: Key, name: Rc<str>, value: V) -> Js<()> {
        if !self.define_own(k, name, Property::data(value))? {
            return Err(Fault::Native(NativeError::Type, "Cannot create property"));
        }
        Ok(())
    }
    pub(super) fn define_own(&mut self, k: Key, name: Rc<str>, mut desc: Property) -> Js<bool> {
        if self.is_proxy(k) {
            return self.proxy_define(k, name, desc.into());
        }
        if let Some((view, i)) = self.typed_index(k, &name)? {
            if self.immutable_view(view)? {
                return self.define_descriptor(k, name, desc.into());
            }
            if desc.access.is_some()
                || !desc.writable
                || !desc.configurable
                || !desc.enumerable
                || i >= self.element_count(view)?
            {
                return Ok(false);
            }
            return self.view_write(view, i, &desc.value);
        }
        let o = self.object(k)?;
        if o.string_unit(&name).is_some() {
            return Ok(self
                .own(k, &name)?
                .ok_or(Fault::Internal)?
                .compatible(&desc));
        }
        let previous = o.fields.get(&name);
        if previous.map_or(!o.extensible, |p| !p.compatible(&desc)) {
            return Ok(false);
        }
        let fresh = previous.is_none();
        let mut grow = None;
        if matches!(o.kind, Kind::Array) {
            let length = o.fields.get("length").ok_or(Fault::Internal)?;
            let old = length.value.number()? as u32;
            if &*name == "length" {
                let size = desc.value.number()?;
                let n = size as u32;
                if n as f64 != size {
                    return Err(Fault::Native(NativeError::Range, "Invalid array length"));
                }
                desc.value = V::Number(n as f64);
                if n < old {
                    let blocked = o
                        .fields
                        .iter()
                        .filter(|(_, p)| !p.configurable)
                        .filter_map(|(key, _)| index(key))
                        .filter(|i| *i >= n)
                        .max();
                    let keep = blocked.map_or(n, |i| i + 1);
                    let o = self.object_mut(k)?;
                    o.order.retain(|key| index(key).is_none_or(|i| i < keep));
                    o.fields
                        .retain(|key, _| index(key).is_none_or(|i| i < keep));
                    if blocked.is_some() {
                        desc.value = V::Number(keep as f64);
                        o.insert(name, desc);
                        return Ok(false);
                    }
                }
            } else if let Some(i) = index(&name)
                && i >= old
            {
                if !length.writable {
                    return Ok(false);
                }
                grow = Some(i + 1);
            }
        }
        if fresh {
            self.charge_slot(&name)?
        }
        if let Some((env, param)) = self.object(k)?.mapped_parameter(&name).cloned() {
            if desc.access.is_none() {
                let slot = self
                    .env_mut(env)?
                    .slots
                    .get_mut(&param)
                    .ok_or(Fault::Internal)?;
                slot.value = desc.value.clone();
            }
            if desc.writable && desc.access.is_none() {
                desc.value = V::Undefined;
            } else if let Kind::Arguments(map) = &mut self.object_mut(k)?.kind {
                map.remove(&index(&name).ok_or(Fault::Internal)?);
            }
        }
        let symbol = self.symbols.resolve(&name);
        let obj = self.object_mut(k)?;
        if let Some(sym) = symbol {
            obj.symbols.insert(name.clone(), sym);
        }
        obj.insert(name, desc);
        if let Some(n) = grow {
            obj.fields.get_mut("length").ok_or(Fault::Internal)?.value = V::Number(n as f64);
        }
        Ok(true)
    }
}

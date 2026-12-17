//! ArrayBuffer storage belongs to a traced object. Views keep a heap key,
//! never a borrowed slice that can outlive a resize or a collection.
use super::*;
use buffer::{Element, Numeric};
use builtin::arg;
use object::Kind;
mod atomics;
mod shared;
use shared::Bytes;
pub(super) use shared::Waiter;
mod codec;
mod typed;

impl Callback<'_> {
    /// Detach a non-shared, mutable ArrayBuffer argument. Detachment is
    /// idempotent. Return false for an invalid argument or immutable storage.
    pub fn detach_array_buffer(&mut self, index: usize) -> bool {
        let Some(V::Object(key)) = self.args.get(index) else {
            return false;
        };
        let Some(Cell::Object(JsObject {
            kind: Kind::Storage(store),
            ..
        })) = self.heap.get_mut(*key)
        else {
            return false;
        };
        if store.bytes.shared() || store.immutable {
            return false;
        }
        store.bytes = Bytes::Private(Vec::new());
        store.detached = true;
        true
    }
}

#[derive(Debug)]
pub(super) struct Storage {
    bytes: Bytes,
    maximum: Option<usize>,
    detached: bool,
    immutable: bool,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct View {
    pub buffer: Key,
    start: usize,
    bytes: Option<usize>,
    pub element: Option<Element>,
}
impl View {
    fn width(self) -> usize {
        self.element.map_or(1, Element::width)
    }
    fn span(self, store: &Storage) -> Option<usize> {
        if store.detached {
            return None;
        }
        let available = store.bytes.len().checked_sub(self.start)?;
        match self.bytes {
            Some(n) => (n <= available).then_some(n),
            None => Some(available - available % self.width()),
        }
    }
}

fn range() -> Fault {
    Fault::Native(NativeError::Range, "Invalid buffer offset or length")
}
fn incompatible() -> Fault {
    Fault::Native(NativeError::Type, "Incompatible or detached buffer")
}
fn index(v: &V) -> Js<usize> {
    let n = v.number()?.trunc();
    if n < 0. || n > 9007199254740991. {
        return Err(range());
    }
    Ok(n as usize)
}
fn relative(v: &V, len: usize) -> Js<usize> {
    let n = v.number()?.trunc();
    Ok(if n < 0. {
        len.saturating_sub((-n) as usize)
    } else {
        (n as usize).min(len)
    })
}

pub(super) fn element(s: &str) -> Option<Element> {
    use Element::*;
    Some(match s.strip_suffix("Array").unwrap_or(s) {
        "Int8" => Int8,
        "Uint8" => Uint8,
        "Uint8Clamped" => Uint8Clamped,
        "Int16" => Int16,
        "Uint16" => Uint16,
        "Int32" => Int32,
        "Uint32" => Uint32,
        "Float16" => Float16,
        "Float32" => Float32,
        "Float64" => Float64,
        "BigInt64" => BigInt64,
        "BigUint64" => BigUint64,
        _ => return None,
    })
}
fn numeric(element: Element, v: &V) -> Js<Numeric> {
    if matches!(element, Element::BigInt64 | Element::BigUint64) {
        let bits = bigint::truncate(v.to_big(false)?, 64, false)?;
        return Ok(Numeric::BigUint(
            u64::try_from(bits).map_err(|_| Fault::Internal)?,
        ));
    }
    Ok(Numeric::Number(v.number()?))
}
impl From<Numeric> for V {
    fn from(n: Numeric) -> Self {
        match n {
            Numeric::Number(x) => V::Number(x),
            Numeric::BigInt(x) => V::big(x.into()),
            Numeric::BigUint(x) => V::big(x.into()),
        }
    }
}
impl Runtime {
    fn storage(&self, key: Key) -> Js<&Storage> {
        let Kind::Storage(s) = &self.object(key)?.kind else {
            return Err(incompatible());
        };
        Ok(s)
    }
    fn storage_mut(&mut self, key: Key) -> Js<&mut Storage> {
        let Kind::Storage(s) = &mut self.object_mut(key)?.kind else {
            return Err(incompatible());
        };
        Ok(s)
    }
    fn view(&self, key: Key) -> Js<View> {
        let Kind::View(v) = self.object(key)?.kind else {
            return Err(incompatible());
        };
        Ok(v)
    }
    pub(super) fn fixed_typed_array(&self, v: View) -> Js<bool> {
        let store = self.storage(v.buffer)?;
        // A fixed view of growable shared storage cannot lose indices.
        // Resizable non-shared storage can shrink even a fixed view.
        Ok(store.maximum.is_none() || (store.bytes.shared() && v.bytes.is_some()))
    }
    fn reserve_bytes(&mut self, n: usize) -> Js<()> {
        if n > self
            .limits
            .buffer_bytes
            .saturating_sub(self.stats.buffer_bytes)
        {
            return Err(Fault::Limit("buffer bytes"));
        }
        self.stats.buffer_bytes += n;
        Ok(())
    }
    fn allocate_buffer(&mut self, len: usize, maximum: Option<usize>, shared: bool) -> Js<Key> {
        // A contiguous buffer must fit inside the lower 47-bit user
        // address range of baseline x86-64. This per-object RangeError
        // is independent of the host's cumulative allocation limit.
        if maximum.is_some_and(|max| max < len) || maximum.unwrap_or(len) as u64 >= 1u64 << 47 {
            return Err(range());
        }
        self.reserve_bytes(len)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(len)
            .map_err(|_| Fault::Limit("buffer allocation"))?;
        bytes.resize(len, 0);
        let proto = self.intrinsic(if shared {
            "SharedArrayBuffer.prototype"
        } else {
            "ArrayBuffer.prototype"
        })?;
        self.alloc(Cell::Object(JsObject::new(
            Some(proto),
            Kind::Storage(Storage {
                bytes: Bytes::new(bytes, shared),
                maximum,
                detached: false,
                immutable: false,
            }),
        )))
    }
    fn attach(&mut self, id: &str, buffer: Key, start: usize, count: Option<usize>) -> Js<Key> {
        let element = element(id);
        let width = element.map_or(1, Element::width);
        let s = self.storage(buffer)?;
        if s.detached {
            return Err(incompatible());
        }
        let remaining = s.bytes.len().checked_sub(start).ok_or_else(range)?;
        if !start.is_multiple_of(width) {
            return Err(range());
        }
        let bytes = match count {
            Some(n) => Some(
                n.checked_mul(width)
                    .filter(|&n| n <= remaining)
                    .ok_or_else(range)?,
            ),
            None if s.maximum.is_some() => None,
            None if remaining.is_multiple_of(width) => Some(remaining),
            _ => return Err(range()),
        };
        let proto = self.intrinsic(&format!("{id}.prototype"))?;
        self.alloc(Cell::Object(JsObject::new(
            Some(proto),
            Kind::View(View {
                buffer,
                start,
                bytes,
                element,
            }),
        )))
    }
    // Canonical numeric keys stop prototype lookup even when the index is
    // invalid. No view can reach usize::MAX under the buffer byte quota.
    pub(super) fn typed_index(&self, k: Key, name: &str) -> Js<Option<(View, usize)>> {
        let Kind::View(v) = self.object(k)?.kind else {
            return Ok(None);
        };
        if v.element.is_none() {
            return Ok(None);
        }
        let i = if let Some(i) = object::index(name) {
            i as usize
        } else if name == "-0"
            || name
                .parse::<f64>()
                .is_ok_and(|n| ryu_js::Buffer::new().format(n) == name)
        {
            usize::MAX
        } else {
            return Ok(None);
        };
        Ok(Some((v, i)))
    }
    pub(super) fn iterator_view_length(&self, key: Key) -> Js<Option<usize>> {
        let Kind::View(v) = self.object(key)?.kind else {
            return Ok(None);
        };
        if v.element.is_none() {
            return Ok(None);
        }
        Ok(Some(
            v.span(self.storage(v.buffer)?).ok_or_else(incompatible)? / v.width(),
        ))
    }
    pub(super) fn element_count(&self, v: View) -> Js<usize> {
        Ok(v.span(self.storage(v.buffer)?).unwrap_or(0) / v.width())
    }
    pub(super) fn element_value(&self, v: View, i: usize) -> Js<Option<V>> {
        if i >= self.element_count(v)? {
            return Ok(None);
        }
        let e = v.element.ok_or_else(incompatible)?;
        Ok(Some(
            e.read(
                &self.storage(v.buffer)?.bytes.read(),
                v.start + i * e.width(),
                true,
            )
            .ok_or(Fault::Internal)?
            .into(),
        ))
    }
    fn buffer_getter(&self, k: Key, class: &str, name: &str) -> Js<V> {
        match &self.object(k)?.kind {
            Kind::Storage(s)
                if class
                    == if s.bytes.shared() {
                        "SharedArrayBuffer"
                    } else {
                        "ArrayBuffer"
                    } =>
            {
                match name {
                    "byteLength" => Ok(V::Number(s.bytes.len() as f64)),
                    "maxByteLength" => Ok(V::Number(if s.detached {
                        0.
                    } else {
                        s.maximum.unwrap_or(s.bytes.len()) as f64
                    })),
                    "resizable" | "growable" => Ok(V::Bool(s.maximum.is_some())),
                    "immutable" => Ok(V::Bool(s.immutable)),
                    "detached" => Ok(V::Bool(s.detached)),
                    _ => Err(incompatible()),
                }
            }
            Kind::View(v)
                if class
                    == if v.element.is_some() {
                        "TypedArray"
                    } else {
                        "DataView"
                    } =>
            {
                if name == "buffer" {
                    return Ok(V::Object(v.buffer));
                }
                let size = v.span(self.storage(v.buffer)?);
                let bytes = size.unwrap_or(0);
                Ok(V::Number(match name {
                    "length" => bytes / v.width(),
                    "byteLength" => bytes,
                    "byteOffset" => {
                        if size.is_some() {
                            v.start
                        } else {
                            0
                        }
                    }
                    _ => return Err(incompatible()),
                } as f64))
            }
            _ => Err(incompatible()),
        }
    }
    pub(super) fn immutable_view(&self, v: View) -> Js<bool> {
        Ok(self.storage(v.buffer)?.immutable)
    }
    pub(super) fn view_write(&mut self, v: View, i: usize, value: &V) -> Js<bool> {
        let e = v.element.ok_or_else(incompatible)?;
        if self.immutable_view(v)? {
            return Err(incompatible());
        }
        let primitive = self.primitive(value.clone(), "number")?;
        let n = numeric(e, &primitive)?;
        let s = self.storage_mut(v.buffer)?;
        if i >= v.span(s).unwrap_or(0) / e.width() {
            return Ok(false);
        }
        e.write(&mut s.bytes.write(), v.start + i * e.width(), true, n)
            .ok_or(Fault::Internal)?;
        Ok(true)
    }
    fn construct_view(&mut self, id: &str, args: &[V], new: Key) -> Js<V> {
        let first = arg(args, 0);
        let object_input = matches!(first, V::Object(_));
        let length = if object_input {
            0
        } else if id == "DataView" {
            return Err(incompatible());
        } else {
            index(&first)?
        };
        let proto = if id == "DataView" {
            None
        } else {
            Some(self.constructor_prototype(new, id)?)
        };
        if let V::Object(k) = first
            && matches!(
                self.heap.get(k),
                Some(Cell::Object(JsObject {
                    kind: Kind::Storage(_),
                    ..
                }))
            )
        {
            let start = index(&self.primitive(arg(args, 1), "number")?)?;
            if let Some(e) = element(id)
                && !start.is_multiple_of(e.width())
            {
                return Err(range());
            }
            if id == "DataView" {
                let store = self.storage(k)?;
                if store.detached {
                    return Err(incompatible());
                }
                if start > store.bytes.len() {
                    return Err(range());
                }
            }
            let count = args
                .get(2)
                .filter(|v| **v != V::Undefined)
                .map(|v| index(&self.primitive(v.clone(), "number")?))
                .transpose()?;
            let proto = match proto {
                Some(p) => p,
                None => {
                    let store = self.storage(k)?;
                    if store.detached {
                        return Err(incompatible());
                    }
                    let available = store.bytes.len().checked_sub(start).ok_or_else(range)?;
                    if count.is_some_and(|n| n > available) {
                        return Err(range());
                    }
                    self.constructor_prototype(new, id)?
                }
            };
            let view = self.attach(id, k, start, count)?;
            self.object_mut(view)?.proto = Some(proto);
            return Ok(V::Object(view));
        }
        let e = element(id).ok_or_else(incompatible)?;
        let values = if let V::Object(key) = first {
            if self.view(key).is_ok_and(|v| v.element.is_some()) {
                let n = self.iterator_view_length(key)?.ok_or_else(incompatible)?;
                let buffer =
                    self.allocate_buffer(n.checked_mul(e.width()).ok_or_else(range)?, None, false)?;
                let dest = self.attach(id, buffer, 0, Some(n))?;
                self.object_mut(dest)?.proto = proto;
                self.set_elements(self.view(dest)?, first, V::Undefined)?;
                return Ok(V::Object(dest));
            } else if let Some(iter) = self.optional_iterator(first.clone())? {
                let mut items = Vec::new();
                while let Some(item) = self.advance(&iter)? {
                    self.tick()?;
                    if items.len() >= self.limits.operands {
                        return Err(Fault::Limit("typed array items"));
                    }
                    item.trace(&mut |key| self.temporary.push(key));
                    items.push(item);
                }
                Some(items)
            } else {
                // Array-like input allocates before the first indexed Get.
                // Convert each item before reading the next observable property.
                let n = self.array_like_length(key)?;
                let bytes = n.checked_mul(e.width()).ok_or_else(range)?;
                let buffer = self.allocate_buffer(bytes, None, false)?;
                let dest = self.attach(id, buffer, 0, Some(n))?;
                self.object_mut(dest)?.proto = proto;
                let view = self.view(dest)?;
                for i in 0..n {
                    self.tick()?;
                    let item = self.get(key, &i.to_string())?;
                    self.view_write(view, i, &item)?;
                }
                return Ok(V::Object(dest));
            }
        } else {
            None
        };
        let len = match &values {
            Some(items) => items.len(),
            None => length,
        };
        let bytes = len.checked_mul(e.width()).ok_or_else(range)?;
        let buffer = self.allocate_buffer(bytes, None, false)?;
        let key = self.attach(id, buffer, 0, Some(len))?;
        self.object_mut(key)?.proto = proto;
        if let Some(items) = values {
            let v = self.view(key)?;
            for (i, item) in items.iter().enumerate() {
                self.tick()?;
                self.view_write(v, i, item)?;
            }
        }
        Ok(V::Object(key))
    }
    fn data_view(&mut self, key: Key, method: &str, args: &[V]) -> Js<V> {
        let view = self.view(key)?;
        if view.element.is_some() {
            return Err(incompatible());
        }
        let write = method.starts_with("set");
        if write && self.immutable_view(view)? {
            return Err(incompatible());
        }
        let e = element(method.get(3..).ok_or(Fault::Internal)?).ok_or(Fault::Internal)?;
        let offset = index(&self.primitive(arg(args, 0), "number")?)?;
        // A conversion can resize or detach the backing buffer. Do not
        // borrow its storage or compute bounds until conversion finishes.
        let input = if write {
            Some(numeric(e, &self.primitive(arg(args, 1), "number")?)?)
        } else {
            None
        };
        let little = arg(args, if write { 2 } else { 1 }).truth();
        let s = self.storage_mut(view.buffer)?;
        let size = view.span(s).ok_or_else(incompatible)?;
        if offset.checked_add(e.width()).is_none_or(|n| n > size) {
            return Err(range());
        }
        let address = view.start + offset;
        if let Some(value) = input {
            e.write(&mut s.bytes.write(), address, little, value)
                .ok_or_else(range)?;
            Ok(V::Undefined)
        } else {
            Ok(e.read(&s.bytes.read(), address, little)
                .ok_or_else(range)?
                .into())
        }
    }
    pub(super) fn buffer_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        let first = arg(args, 0);
        let second = arg(args, 1);
        if id == "TypedArray" {
            return Err(incompatible());
        }
        if matches!(id, "TypedArray.of" | "TypedArray.from") {
            return self.typed_static(id, this, args);
        }
        if matches!(
            id,
            "TypedArray.species" | "ArrayBuffer.species" | "SharedArrayBuffer.species"
        ) {
            return Ok(this);
        }
        if id == "TypedArray.tag" {
            if let V::Object(k) = this
                && let Kind::View(view) = self.object(k)?.kind
                && let Some(e) = view.element
            {
                return Ok(V::text(&format!("{e:?}Array")));
            }
            return Ok(V::Undefined);
        }
        if id == "ArrayBuffer.isView" {
            return Ok(V::Bool(
                matches!(first,V::Object(k) if self.object(k).is_ok_and(|o|matches!(o.kind,Kind::View(_)))),
            ));
        }
        let Some((class, method)) = id.split_once(".prototype.") else {
            let new =
                new_target.ok_or(Fault::Native(NativeError::Type, "Constructor requires new"))?;
            if matches!(id, "ArrayBuffer" | "SharedArrayBuffer") {
                let initial = index(&self.primitive(first, "number")?)?;
                let maximum = if let V::Object(options) = second {
                    let max = self.get(options, "maxByteLength")?;
                    if max == V::Undefined {
                        None
                    } else {
                        Some(index(&self.primitive(max, "number")?)?)
                    }
                } else {
                    None
                };
                if maximum.is_some_and(|max| max < initial) {
                    return Err(range());
                }
                let proto = self.constructor_prototype(new, id)?;
                let k = self.allocate_buffer(initial, maximum, id == "SharedArrayBuffer")?;
                self.object_mut(k)?.proto = Some(proto);
                return Ok(V::Object(k));
            }
            return self.construct_view(id, args, new);
        };
        let key = this.key()?;
        if is_getter(method) {
            return self.buffer_getter(key, class, method);
        }
        if class == "DataView" {
            return self.data_view(key, method, args);
        }
        if class == "TypedArray" {
            let view = self.view(key)?;
            let e = view.element.ok_or_else(incompatible)?;
            if matches!(method, "fill" | "set" | "copyWithin" | "reverse" | "sort")
                && self.immutable_view(view)?
            {
                return Err(incompatible());
            }
            if method == "set" {
                return self.set_elements(view, first, second);
            }
            let count = if method == "subarray" {
                self.element_count(view)?
            } else {
                view.span(self.storage(view.buffer)?)
                    .ok_or_else(incompatible)?
                    / e.width()
            };
            return match method {
                "fill" => {
                    let value = numeric(e, &self.primitive(first, "number")?)?;
                    let start = relative(&self.primitive(second, "number")?, count)?;
                    let end = match arg(args, 2) {
                        V::Undefined => count,
                        v => relative(&self.primitive(v, "number")?, count)?,
                    };
                    let current = view
                        .span(self.storage(view.buffer)?)
                        .ok_or_else(incompatible)?
                        / e.width();
                    for i in start..end.min(current) {
                        self.tick()?;
                        e.write(
                            &mut self.storage_mut(view.buffer)?.bytes.write(),
                            view.start + i * e.width(),
                            true,
                            value,
                        )
                        .ok_or(Fault::Internal)?;
                    }
                    Ok(this)
                }
                "every" | "find" | "findIndex" | "findLast" | "findLastIndex" | "forEach"
                | "includes" | "indexOf" | "join" | "lastIndexOf" | "reduce" | "reduceRight"
                | "some" | "toLocaleString" => self.read_elements(method, key, count, args),
                "toReversed" | "toSorted" | "with" | "subarray" | "slice" | "map" | "filter"
                | "sort" | "reverse" | "copyWithin" => {
                    self.typed_method(key, view, count, method, args)
                }
                "at" => {
                    let n = self.primitive(first, "number")?.number()?.trunc() as i64;
                    let i = if n < 0 { count as i64 + n } else { n };
                    if i < 0 || i as usize >= count {
                        Ok(V::Undefined)
                    } else {
                        self.get(key, &i.to_string())
                    }
                }
                _ => Err(Fault::Unsupported("typed array method")),
            };
        }
        let store = self.storage(key)?;
        if store.bytes.shared() != (class == "SharedArrayBuffer")
            || (store.detached && method != "resize" && !method.starts_with("transfer"))
        {
            return Err(incompatible());
        }
        let old = store.bytes.len();
        let shared = store.bytes.shared();
        match method {
            "grow" | "resize" => {
                let maximum = store.maximum.ok_or_else(incompatible)?;
                let n = index(&self.primitive(first, "number")?)?;
                let store = self.storage(key)?;
                if store.detached {
                    return Err(incompatible());
                }
                let old = store.bytes.len();
                if n > maximum || (shared && n < old) {
                    return Err(range());
                }
                self.reserve_bytes(n.saturating_sub(old))?;
                let mut bytes = self.storage_mut(key)?.bytes.write();
                // A different agent can grow the block after the initial length check.
                if shared && n < bytes.len() {
                    return Err(range());
                }
                bytes
                    .try_reserve(n.saturating_sub(old))
                    .map_err(|_| Fault::Limit("buffer growth"))?;
                bytes.resize(n, 0);
                Ok(V::Undefined)
            }
            "slice" | "sliceToImmutable" => {
                let start = relative(&self.primitive(first, "number")?, old)?;
                let end = if second == V::Undefined {
                    old
                } else {
                    relative(&self.primitive(second, "number")?, old)?
                };
                let len = end.saturating_sub(start);
                if method == "sliceToImmutable" {
                    // Coercion can change the length. The original indices still apply.
                    let source = self.storage(key)?;
                    if source.detached {
                        return Err(incompatible());
                    }
                    if end > source.bytes.len() {
                        return Err(range());
                    }
                    let out = self.allocate_buffer(len, None, false)?;
                    let copy = self.storage(key)?.bytes.read()[start.min(end)..end].to_vec();
                    let dest = self.storage_mut(out)?;
                    dest.bytes.write().copy_from_slice(&copy);
                    dest.immutable = true;
                    return Ok(V::Object(out));
                }
                let ctor = self.get(key, "constructor")?;
                let species = if ctor == V::Undefined {
                    V::Undefined
                } else {
                    self.get(
                        ctor.key()?,
                        &self.symbols.well_known("species")?.symbol_name(),
                    )?
                };
                let out = if species.nullish() {
                    self.allocate_buffer(len, None, shared)?
                } else {
                    if !self.constructor(species.key()?) {
                        return Err(incompatible());
                    }
                    self.invoke(species, V::Undefined, &[V::Number(len as f64)], true)?
                        .key()?
                };
                // Species construction can detach or shrink the source.
                // Copy only the bytes still available, preserving any extra
                // bytes initialized by the constructor in a larger result.
                let dest = self.storage(out)?;
                if out == key
                    || dest.bytes.same_block(&self.storage(key)?.bytes)
                    || dest.immutable
                    || dest.detached
                    || dest.bytes.shared() != shared
                    || dest.bytes.len() < len
                {
                    return Err(incompatible());
                }
                let source = self.storage(key)?;
                if source.detached {
                    return Err(incompatible());
                }
                let count = len.min(source.bytes.len().saturating_sub(start));
                if count != 0 {
                    let copy = source.bytes.read()[start..start + count].to_vec();
                    self.storage_mut(out)?.bytes.write()[..count].copy_from_slice(&copy);
                }
                Ok(V::Object(out))
            }
            "transfer" | "transferToFixedLength" | "transferToImmutable" => {
                let n = if first == V::Undefined {
                    old
                } else {
                    index(&self.primitive(first, "number")?)?
                };
                let store = self.storage(key)?;
                if store.detached || store.immutable {
                    return Err(incompatible());
                }
                let max = if method == "transfer" {
                    store.maximum
                } else {
                    None
                };
                let out = self.allocate_buffer(n, max, false)?;
                let source = self.storage_mut(key)?;
                source.detached = true;
                let bytes = std::mem::take(&mut *source.bytes.write());
                let len = bytes.len().min(n);
                let dest = self.storage_mut(out)?;
                dest.immutable = method == "transferToImmutable";
                dest.bytes.write()[..len].copy_from_slice(&bytes[..len]);
                Ok(V::Object(out))
            }
            _ => Err(Fault::Internal),
        }
    }
}

pub(super) fn is_getter(name: &str) -> bool {
    matches!(
        name,
        "byteLength"
            | "maxByteLength"
            | "resizable"
            | "growable"
            | "immutable"
            | "detached"
            | "byteOffset"
            | "buffer"
            | "length"
    )
}

#[cfg(any(test, feature = "test262-agents"))]
#[derive(Clone)]
pub(super) struct Broadcast {
    block: Arc<std::sync::Mutex<shared::Block>>,
    maximum: Option<usize>,
}

#[cfg(any(test, feature = "test262-agents"))]
impl Runtime {
    pub(super) fn export_shared(&self, k: Key) -> Js<Broadcast> {
        let storage = self.storage(k)?;
        let Bytes::Shared(block) = &storage.bytes else {
            return Err(incompatible());
        };
        Ok(Broadcast {
            block: block.clone(),
            maximum: storage.maximum,
        })
    }
    pub(super) fn import_shared(&mut self, message: Broadcast) -> Js<V> {
        let bytes = Bytes::Shared(message.block);
        self.reserve_bytes(bytes.len())?;
        let proto = self.intrinsic("SharedArrayBuffer.prototype")?;
        self.alloc(Cell::Object(JsObject::new(
            Some(proto),
            Kind::Storage(Storage {
                bytes,
                maximum: message.maximum,
                detached: false,
                immutable: false,
            }),
        )))
        .map(V::Object)
    }
}

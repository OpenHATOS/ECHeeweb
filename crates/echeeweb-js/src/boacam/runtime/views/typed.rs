//! Typed array construction and methods that can call user code.
use super::*;

fn big(e: Element) -> bool {
    matches!(e, Element::BigInt64 | Element::BigUint64)
}
fn number(i: usize) -> V {
    V::Number(i as f64)
}

impl Runtime {
    fn typed_result(&mut self, ctor: V, args: &[V], minimum: Option<usize>) -> Js<(Key, View)> {
        if !self.constructor(ctor.key()?) {
            return Err(incompatible());
        }
        let k = self.invoke(ctor, V::Undefined, args, true)?.key()?;
        let v = self.view(k)?;
        let count = self.iterator_view_length(k)?.ok_or_else(incompatible)?;
        if let Some(n) = minimum
            && (count < n || self.immutable_view(v)?)
        {
            return Err(incompatible());
        }
        Ok((k, v))
    }

    fn species_view(
        &mut self,
        key: Key,
        e: Element,
        args: &[V],
        minimum: Option<usize>,
    ) -> Js<(Key, View)> {
        let ctor = self.get(key, "constructor")?;
        let species = if ctor == V::Undefined {
            V::Undefined
        } else {
            self.get(
                ctor.key()?,
                &self.symbols.well_known("species")?.symbol_name(),
            )?
        };
        let ctor = if species.nullish() {
            V::Object(self.intrinsic(&format!("{e:?}Array"))?)
        } else {
            species
        };
        let (out, view) = self.typed_result(ctor, args, minimum)?;
        if big(e) != big(view.element.ok_or_else(incompatible)?) {
            return Err(incompatible());
        }
        Ok((out, view))
    }

    pub(super) fn typed_static(&mut self, id: &str, ctor: V, args: &[V]) -> Js<V> {
        if !self.constructor(ctor.key()?) {
            return Err(incompatible());
        }
        let mut values = Vec::new();
        let mut source = None;
        let mut mapper = V::Undefined;
        let n = if id == "TypedArray.of" {
            args.len()
        } else {
            mapper = arg(args, 1);
            if mapper != V::Undefined && !self.callable(&mapper) {
                return Err(incompatible());
            }
            let input = arg(args, 0);
            if let Some(iter) = self.optional_iterator(input.clone())? {
                while let Some(item) = self.advance(&iter)? {
                    self.tick()?;
                    if values.len() >= self.limits.operands {
                        return Err(Fault::Limit("typed array items"));
                    }
                    item.trace(&mut |key| self.temporary.push(key));
                    values.push(item);
                }
                values.len()
            } else {
                let k = self.box_value(input)?;
                source = Some(k);
                self.length(k)?
            }
        };
        let (out, dest) = self.typed_result(ctor, &[number(n)], Some(n))?;
        for i in 0..n {
            self.tick()?;
            let mut value = if let Some(k) = source {
                self.get(k, &i.to_string())?
            } else if id == "TypedArray.of" {
                args[i].clone()
            } else {
                values[i].clone()
            };
            if mapper != V::Undefined {
                value = self.invoke(mapper.clone(), arg(args, 2), &[value, number(i)], false)?;
            }
            self.view_write(dest, i, &value)?;
        }
        Ok(V::Object(out))
    }

    fn typed_slice(&mut self, k: Key, v: View, count: usize, sub: bool, args: &[V]) -> Js<V> {
        let e = v.element.ok_or_else(incompatible)?;
        let start = relative(&self.primitive(arg(args, 0), "number")?, count)?;
        let end = match arg(args, 1) {
            V::Undefined => count,
            x => relative(&self.primitive(x, "number")?, count)?,
        };
        let len = end.saturating_sub(start);
        let offset = v.start + start * e.width();
        if sub {
            let mut params = vec![V::Object(v.buffer), number(offset)];
            if v.bytes.is_some() || arg(args, 1) != V::Undefined {
                params.push(number(len));
            }
            return Ok(V::Object(self.species_view(k, e, &params, None)?.0));
        }
        let (out, dest) = self.species_view(k, e, &[number(len)], Some(len))?;
        if len > 0 {
            let current = v.span(self.storage(v.buffer)?).ok_or_else(incompatible)? / e.width();
            let available = len.min(current.saturating_sub(start));
            if available > 0 && dest.element == Some(e) {
                let size = available * e.width();
                if dest.buffer == v.buffer
                    || self
                        .storage(dest.buffer)?
                        .bytes
                        .same_block(&self.storage(v.buffer)?.bytes)
                {
                    // Slice copies forward, so writes into a later part of
                    // the same buffer become visible to subsequent reads.
                    let mut bytes = self.storage_mut(v.buffer)?.bytes.write();
                    for i in 0..size {
                        bytes[dest.start + i] = bytes[offset + i];
                    }
                } else {
                    let copy = self.storage(v.buffer)?.bytes.read()[offset..offset + size].to_vec();
                    self.storage_mut(dest.buffer)?.bytes.write()[dest.start..dest.start + size]
                        .copy_from_slice(&copy);
                }
            } else {
                for i in 0..available {
                    self.tick()?;
                    let item = self.element_value(v, start + i)?.ok_or(Fault::Internal)?;
                    self.view_write(dest, i, &item)?;
                }
            }
        }
        Ok(V::Object(out))
    }

    // A typed source uses its internal length and copies the original
    // elements even for overlapping views. Array-like getters instead
    // observe the preceding writes, including any resize or detachment.
    pub(super) fn set_elements(&mut self, dest: View, input: V, offset: V) -> Js<V> {
        let start = self.primitive(offset, "number")?.number()?.trunc();
        if start < 0. {
            return Err(range());
        }
        let start = start as usize;
        let len = dest
            .span(self.storage(dest.buffer)?)
            .ok_or_else(incompatible)?
            / dest.width();
        let k = self.box_value(input)?;
        if let Some(n) = self.iterator_view_length(k)? {
            let source = self.view(k)?;
            if start > len || n > len - start {
                return Err(range());
            }
            let e = source.element.ok_or_else(incompatible)?;
            if big(e) != big(dest.element.ok_or_else(incompatible)?) {
                return Err(incompatible());
            }
            if dest.element == source.element {
                let size = n * e.width();
                let target = dest.start + start * e.width();
                let range = source.start..source.start + size;
                if dest.buffer == source.buffer {
                    self.storage_mut(dest.buffer)?
                        .bytes
                        .write()
                        .copy_within(range, target);
                } else {
                    let copy = self.storage(source.buffer)?.bytes.read()[range].to_vec();
                    self.storage_mut(dest.buffer)?.bytes.write()[target..target + size]
                        .copy_from_slice(&copy);
                }
            } else {
                let mut values = Vec::new();
                if n > self.limits.operands {
                    return Err(Fault::Limit("typed array items"));
                }
                for i in 0..n {
                    self.tick()?;
                    values.push(self.element_value(source, i)?.ok_or(Fault::Internal)?);
                }
                for (i, value) in values.iter().enumerate() {
                    self.view_write(dest, start + i, value)?;
                }
            }
        } else {
            let length = self.get(k, "length")?;
            let n = self.primitive(length, "number")?.number()? as usize;
            if start > len || n > len - start {
                return Err(range());
            }
            for i in 0..n {
                self.tick()?;
                let value = self.get(k, &i.to_string())?;
                self.view_write(dest, start + i, &value)?;
            }
        }
        Ok(V::Undefined)
    }

    fn copy_target(&mut self, e: Element, n: usize) -> Js<(Key, View)> {
        let store = self.allocate_buffer(n * e.width(), None, false)?;
        let k = self.attach(&format!("{e:?}Array"), store, 0, Some(n))?;
        Ok((k, self.view(k)?))
    }
    pub(super) fn typed_method(
        &mut self,
        k: Key,
        v: View,
        count: usize,
        method: &str,
        args: &[V],
    ) -> Js<V> {
        let e = v.element.ok_or_else(incompatible)?;
        let first = arg(args, 0);
        let w = e.width();
        match method {
            "slice" | "subarray" => {
                return self.typed_slice(k, v, count, method == "subarray", args);
            }
            "toReversed" | "with" => {
                let replacement = if method == "with" {
                    let n = self.primitive(first, "number")?.number()?.trunc() as i64;
                    let i = if n < 0 { count as i64 + n } else { n };
                    let value = V::from(numeric(e, &self.primitive(arg(args, 1), "number")?)?);
                    if i < 0 || i as usize >= self.element_count(v)? {
                        return Err(range());
                    }
                    Some((i as usize, value))
                } else {
                    None
                };
                let (out, dest) = self.copy_target(e, count)?;
                for i in 0..count {
                    self.tick()?;
                    let value = match &replacement {
                        Some((idx, value)) if *idx == i => value.clone(),
                        Some(_) => self.element_value(v, i)?.unwrap_or(V::Undefined),
                        None => self
                            .element_value(v, count - 1 - i)?
                            .ok_or(Fault::Internal)?,
                    };
                    self.view_write(dest, i, &value)?;
                }
                return Ok(V::Object(out));
            }
            "reverse" => {
                for i in 0..count / 2 {
                    self.tick()?;
                    let mut bytes = self.storage_mut(v.buffer)?.bytes.write();
                    for j in 0..w {
                        bytes.swap(v.start + i * w + j, v.start + (count - 1 - i) * w + j);
                    }
                }
            }
            "copyWithin" => {
                let target = relative(&self.primitive(first, "number")?, count)?;
                let start = relative(&self.primitive(arg(args, 1), "number")?, count)?;
                let end = match arg(args, 2) {
                    V::Undefined => count,
                    x => relative(&self.primitive(x, "number")?, count)?,
                };
                if end > start && target < count {
                    let store = self.storage_mut(v.buffer)?;
                    let now = v.span(store).ok_or_else(incompatible)? / w;
                    let n = end
                        .min(now)
                        .saturating_sub(start)
                        .min(now.min(count).saturating_sub(target));
                    if n > 0 {
                        store.bytes.write()[v.start..]
                            .copy_within(start * w..(start + n) * w, target * w);
                    }
                }
            }
            "sort" | "toSorted" => {
                if first != V::Undefined && !self.callable(&first) {
                    return Err(incompatible());
                }
                if count > self.limits.operands {
                    return Err(Fault::Limit("typed array sort"));
                }
                let (out, dest) = if method == "sort" {
                    (k, v)
                } else {
                    self.copy_target(e, count)?
                };
                let items = (0..count)
                    .map(|i| self.element_value(v, i)?.ok_or(Fault::Internal))
                    .collect::<Js<Vec<_>>>()?;
                let sorted = self.stable_sort(items, &first, true)?;
                for (i, item) in sorted.iter().enumerate() {
                    self.tick()?;
                    self.view_write(dest, i, item)?;
                }
                return Ok(V::Object(out));
            }
            "map" | "filter" => {
                if !self.callable(&first) {
                    return Err(incompatible());
                }
                let map = if method == "map" {
                    Some(self.species_view(k, e, &[number(count)], Some(count))?)
                } else {
                    None
                };
                let mut kept = Vec::new();
                for i in 0..count {
                    self.tick()?;
                    let value = self.element_value(v, i)?.unwrap_or(V::Undefined);
                    let result = self.invoke(
                        first.clone(),
                        arg(args, 1),
                        &[value.clone(), number(i), V::Object(k)],
                        false,
                    )?;
                    if let Some((_, dest)) = map {
                        self.view_write(dest, i, &result)?;
                    } else if result.truth() {
                        if kept.len() >= self.limits.operands {
                            return Err(Fault::Limit("typed array filter"));
                        }
                        kept.push(value);
                    }
                }
                if let Some((out, _)) = map {
                    return Ok(V::Object(out));
                }
                let (out, dest) =
                    self.species_view(k, e, &[number(kept.len())], Some(kept.len()))?;
                for (i, value) in kept.iter().enumerate() {
                    self.view_write(dest, i, value)?;
                }
                return Ok(V::Object(out));
            }
            _ => return Err(Fault::Internal),
        }
        Ok(V::Object(k))
    }
}

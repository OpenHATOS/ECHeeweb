//! Array operations share the ordinary property paths so inherited indices,
//! holes, accessors and mutations from callbacks are visible.
use super::*;
use builtin::arg;

fn error() -> Fault {
    Fault::Native(NativeError::Type, "Array operation failed")
}
fn index(n: usize) -> V {
    V::Number(n as f64)
}
impl Runtime {
    fn relative_index(&mut self, v: &V, len: usize) -> Js<usize> {
        let n = self.integer(v.clone())?;
        Ok(if n < 0. {
            len.saturating_sub((-n) as usize)
        } else {
            (n as usize).min(len)
        })
    }
    fn array_end(&mut self, v: &V, len: usize) -> Js<usize> {
        if v == &V::Undefined {
            Ok(len)
        } else {
            self.relative_index(v, len)
        }
    }
    pub(super) fn array_like_length(&mut self, k: Key) -> Js<usize> {
        let value = self.get(k, "length")?;
        Ok(self.integer(value)?.min(9_007_199_254_740_991.) as usize)
    }
    pub(super) fn length(&mut self, k: Key) -> Js<usize> {
        let len = self.array_like_length(k)?;
        if len > self.limits.operands {
            return Err(Fault::Limit("array work"));
        }
        Ok(len)
    }
    pub(super) fn write_field(&mut self, k: Key, name: Rc<str>, value: V) -> Js<()> {
        if !self.set(k, name, value)? {
            return Err(error());
        }
        Ok(())
    }
    fn write_index(&mut self, k: Key, i: usize, value: Option<V>) -> Js<()> {
        let name = i.to_string();
        if let Some(v) = value {
            self.write_field(k, name.into(), v)
        } else if self.delete_property(k, &name)? {
            Ok(())
        } else {
            Err(error())
        }
    }
    fn slot(&mut self, k: Key, i: usize, dense: bool) -> Js<Option<V>> {
        self.tick()?;
        let name = i.to_string();
        if dense || self.has(k, &name)? {
            let v = self.get(k, &name)?;
            v.trace(&mut |key| self.temporary.push(key));
            Ok(Some(v))
        } else {
            Ok(None)
        }
    }
    fn copy_index(&mut self, k: Key, from: usize, to: usize) -> Js<()> {
        let v = self.slot(k, from, false)?;
        self.write_index(k, to, v)
    }
    fn result_array(&mut self, values: Vec<Option<V>>) -> Js<V> {
        let out = self.array()?;
        let len = values.len();
        for (i, item) in values.into_iter().enumerate() {
            if let Some(v) = item {
                self.property(out, i.to_string().into(), v)?
            }
        }
        self.write_field(out, "length".into(), index(len))?;
        Ok(V::Object(out))
    }
    fn array_species(&mut self, source: Key, len: usize) -> Js<Key> {
        if self.is_array(&V::Object(source))? {
            let mut ctor = self.get(source, "constructor")?;
            // ArraySpeciesCreate skips @@species only for a foreign intrinsic Array.
            if let V::Object(k) = ctor
                && self.constructor(k)
            {
                let owner = self.function_realm(k)?;
                if owner != self.heap.realm && k == self.realm_intrinsic(owner, "Array")? {
                    ctor = V::Undefined;
                }
            }
            if let V::Object(k) = ctor {
                ctor = self.get(k, &self.symbols.well_known("species")?.symbol_name())?;
                if ctor == V::Null {
                    ctor = V::Undefined;
                }
            }
            if ctor != V::Undefined {
                if !self.constructor(ctor.key()?) {
                    return Err(error());
                }
                return self.invoke(ctor, V::Undefined, &[index(len)], true)?.key();
            }
        }
        if len > u32::MAX as usize {
            return Err(Fault::Native(NativeError::Range, "Invalid array length"));
        }
        let out = self.array()?;
        self.write_field(out, "length".into(), index(len))?;
        Ok(out)
    }

    pub(super) fn array_target(&mut self, receiver: V, length: Option<usize>) -> Js<Key> {
        if matches!(&receiver,V::Object(k) if self.constructor(*k)) {
            let args = length.map(index);
            return self
                .invoke(receiver, V::Undefined, args.as_slice(), true)?
                .key();
        }
        if length.is_some_and(|n| n > u32::MAX as usize) {
            return Err(Fault::Native(NativeError::Range, "Invalid array length"));
        }
        self.array()
    }
    pub(super) fn array_of_receiver(&mut self, receiver: V, args: &[V]) -> Js<V> {
        let out = self.array_target(receiver, Some(args.len()))?;
        for (i, item) in args.iter().enumerate() {
            self.property(out, i.to_string().into(), item.clone())?;
        }
        self.write_field(out, "length".into(), index(args.len()))?;
        Ok(V::Object(out))
    }
    fn array_from_items(&mut self, this: V, args: &[V]) -> Js<V> {
        let input = arg(args, 0);
        let callback = arg(args, 1);
        let receiver = arg(args, 2);
        if callback != V::Undefined && !self.callable(&callback) {
            return Err(error());
        }
        // GetMethod precedes construction, but the iterator call follows it.
        let key = self.box_value(input.clone())?;
        let method = self.get_with_receiver(
            key,
            &self.symbols.well_known("iterator")?.symbol_name(),
            input.clone(),
        )?;
        if !method.nullish() && !self.callable(&method) {
            return Err(error());
        }
        let len = if method.nullish() {
            Some(self.array_like_length(key)?)
        } else {
            None
        };
        method.trace(&mut |k| self.temporary.push(k));
        let out = self.array_target(this, len)?;
        let iter = if len.is_none() {
            let it = self.invoke(method, input, &[], false)?;
            Some(self.iterator_record(it)?)
        } else {
            None
        };
        let mut i = 0;
        let mark = self.temporary.len();
        loop {
            let item = if let Some(it) = &iter {
                let Some(v) = self.advance(it)? else { break };
                v
            } else if Some(i) == len {
                break;
            } else {
                self.get(key, &i.to_string())?
            };
            self.tick()?;
            let result = (|| {
                let value = if callback == V::Undefined {
                    item
                } else {
                    self.invoke(callback.clone(), receiver.clone(), &[item, index(i)], false)?
                };
                self.property(out, i.to_string().into(), value)
            })();
            if let Err(e) = result {
                return Err(match &iter {
                    Some(it) => self.close_throw(it, e),
                    None => e,
                });
            }
            self.finish_iteration(mark);
            i += 1;
        }
        self.write_field(out, "length".into(), index(i))?;
        Ok(V::Object(out))
    }
    fn join(&mut self, k: Key, len: usize, separator: &V, locale: Option<&[V]>) -> Js<V> {
        if self.joining.contains(&k) {
            return Ok(V::text(""));
        }
        self.joining.push(k);
        let result = (|| {
            let sep = if separator == &V::Undefined {
                V::text(",")
            } else {
                self.text_value(separator.clone())?
            };
            let V::String(sep) = sep else {
                return Err(Fault::Internal);
            };
            let mut units = Vec::new();
            for i in 0..len {
                if i != 0 {
                    self.charge_text(sep.len())?;
                    units.extend_from_slice(&sep);
                }
                let v = self.get(k, &i.to_string())?;
                if !v.nullish() {
                    let v = if let Some(args) = locale {
                        let boxed = self.box_value(v.clone())?;
                        let func = self.get_with_receiver(boxed, "toLocaleString", v.clone())?;
                        self.invoke(func, v, &[arg(args, 0), arg(args, 1)], false)?
                    } else {
                        v
                    };
                    let V::String(s) = self.text_value(v)? else {
                        return Err(Fault::Internal);
                    };
                    self.charge_text(s.len())?;
                    units.extend_from_slice(&s);
                }
            }
            Ok(V::String(units.into()))
        })();
        self.joining.pop();
        result
    }
    // After a hole, skip absent indices only on small ordinary property
    // tables. A proxy can observe every HasProperty. Recompute after each
    // callback so added or removed properties on any prototype are visible.
    fn next_sparse(&mut self, k: Key, pos: usize, len: usize, reverse: bool) -> Js<usize> {
        if len - pos < 4096 {
            return Ok(pos);
        }
        let mut next = len;
        let mut cursor = Some(k);
        while let Some(owner) = cursor {
            self.tick()?;
            let o = self.object(owner)?;
            if !matches!(o.kind, ObjectKind::Array | ObjectKind::Ordinary) || o.fields().len() > 256
            {
                return Ok(pos);
            }
            for name in o.fields().keys() {
                if name.starts_with('+') || (name.len() > 1 && name.starts_with('0')) {
                    continue;
                }
                if let Ok(i) = name.parse::<usize>()
                    && i < len
                {
                    let n = if reverse { len - 1 - i } else { i };
                    if n >= pos {
                        next = next.min(n);
                    }
                }
            }
            cursor = o.proto;
        }
        Ok(next)
    }
    fn array_callback(
        &mut self,
        method: &str,
        k: Key,
        len: usize,
        args: &[V],
        dense: bool,
    ) -> Js<V> {
        let f = arg(args, 0);
        if !self.callable(&f) {
            return Err(error());
        }
        let receiver = arg(args, 1);
        let reverse = matches!(method, "findLast" | "findLastIndex" | "reduceRight");
        let reducing = matches!(method, "reduce" | "reduceRight");
        let mut acc = args.get(1).cloned();
        let result = match method {
            "map" => Some(self.array_species(k, len)?),
            "filter" | "flatMap" => Some(self.array_species(k, 0)?),
            _ => None,
        };
        let mut next = 0;
        let mut pos = 0;
        while pos < len {
            let i = if reverse { len - 1 - pos } else { pos };
            pos += 1;
            let Some(v) = self.slot(k, i, dense || method.starts_with("find"))? else {
                pos = self.next_sparse(k, pos, len, reverse)?;
                continue;
            };
            if reducing {
                acc = Some(if let Some(a) = acc {
                    self.invoke(
                        f.clone(),
                        V::Undefined,
                        &[a, v, index(i), V::Object(k)],
                        false,
                    )?
                } else {
                    v
                });
                continue;
            }
            let value = self.invoke(
                f.clone(),
                receiver.clone(),
                &[v.clone(), index(i), V::Object(k)],
                false,
            )?;
            match method {
                "find" | "findLast" if value.truth() => return Ok(v),
                "findIndex" | "findLastIndex" if value.truth() => return Ok(index(i)),
                "some" if value.truth() => return Ok(V::Bool(true)),
                "every" if !value.truth() => return Ok(V::Bool(false)),
                "filter" if value.truth() => {
                    self.property(result.ok_or(Fault::Internal)?, next.to_string().into(), v)?;
                    next += 1;
                }
                "map" => {
                    self.property(result.ok_or(Fault::Internal)?, i.to_string().into(), value)?
                }
                "flatMap" => self.flatten(result.ok_or(Fault::Internal)?, &mut next, value, 1)?,
                _ => {}
            }
        }
        match method {
            "some" => Ok(V::Bool(false)),
            "every" => Ok(V::Bool(true)),
            "findIndex" | "findLastIndex" => Ok(V::Number(-1.)),
            "map" | "filter" | "flatMap" => Ok(V::Object(result.ok_or(Fault::Internal)?)),
            "reduce" | "reduceRight" => acc.ok_or_else(error),
            _ => Ok(V::Undefined),
        }
    }
    // Resume the parent only after the nested array is exhausted. Accessors
    // and proxy traps can change the next item during a nested read or write.
    fn flatten(&mut self, out: Key, next: &mut usize, value: V, depth: usize) -> Js<()> {
        let mut stack = Vec::new();
        let mut current = Some((value, depth));
        loop {
            self.tick()?;
            if let Some((v, left)) = current.take() {
                if left > 0
                    && let V::Object(k) = v
                    && self.is_array(&v)?
                {
                    if stack.len() >= self.limits.operands {
                        return Err(Fault::Limit("array work"));
                    }
                    stack.push((k, 0, self.array_like_length(k)?, left - 1));
                } else {
                    if *next >= 9_007_199_254_740_991 {
                        return Err(error());
                    }
                    self.property(out, next.to_string().into(), v)?;
                    *next += 1;
                }
            }
            let Some((k, i, len, left)) = stack.last_mut() else {
                return Ok(());
            };
            if *i == *len {
                stack.pop();
            } else {
                current = self.slot(*k, *i, false)?.map(|v| (v, *left));
                *i += 1;
            }
        }
    }
    fn check_copy_length(&self, len: usize) -> Js<()> {
        if len > u32::MAX as usize {
            return Err(Fault::Native(NativeError::Range, "Invalid array length"));
        }
        if len > self.limits.operands {
            return Err(Fault::Limit("array work"));
        }
        Ok(())
    }
    fn splice(&mut self, k: Key, len: usize, args: &[V], copy: bool) -> Js<V> {
        let start = self.relative_index(&arg(args, 0), len)?;
        let removed = match args.len() {
            0 => 0,
            1 => len - start,
            _ => (self.integer(args[1].clone())? as usize).min(len - start),
        };
        let items = args.get(2..).unwrap_or_default();
        let size = len - removed + items.len();
        if size > 9_007_199_254_740_991 {
            return Err(error());
        }
        if copy {
            self.check_copy_length(size)?;
        }
        let tail = start + removed;
        let mut values = Vec::new();
        if copy {
            // Never read the discarded range. Holes in the copied ranges
            // become own properties with undefined values.
            for i in 0..start {
                values.push(self.slot(k, i, true)?)
            }
            values.extend(items.iter().cloned().map(Some));
            for i in tail..len {
                values.push(self.slot(k, i, true)?)
            }
            return self.result_array(values);
        }
        let deleted = self.species_range(k, start, tail)?;
        // Copy in the direction that keeps unread source indices intact.
        if size < len {
            for i in tail..len {
                self.copy_index(k, i, i - removed + items.len())?
            }
            for i in (size..len).rev() {
                self.tick()?;
                self.write_index(k, i, None)?
            }
        } else if size > len {
            for i in (tail..len).rev() {
                self.copy_index(k, i, i - removed + items.len())?
            }
        }
        for (offset, v) in items.iter().enumerate() {
            self.write_index(k, start + offset, Some(v.clone()))?
        }
        self.write_field(k, "length".into(), index(size))?;
        Ok(deleted)
    }
    fn species_range(&mut self, k: Key, start: usize, end: usize) -> Js<V> {
        let len = end.saturating_sub(start);
        let out = self.array_species(k, len)?;
        for i in start..end {
            if let Some(v) = self.slot(k, i, false)? {
                self.property(out, (i - start).to_string().into(), v)?;
            }
        }
        self.write_field(out, "length".into(), index(len))?;
        Ok(V::Object(out))
    }
    fn array_concat(&mut self, this: V, args: &[V]) -> Js<V> {
        let out = self.array_species(this.key()?, 0)?;
        let mut next: usize = 0;
        let spread = self.symbols.well_known("isConcatSpreadable")?.symbol_name();
        for v in std::iter::once(&this).chain(args) {
            if let V::Object(k) = v {
                let flag = self.get(*k, &spread)?;
                let expand = if flag == V::Undefined {
                    self.is_array(v)?
                } else {
                    flag.truth()
                };
                if expand {
                    let len = self.array_like_length(*k)?;
                    if len > 9_007_199_254_740_991 - next {
                        return Err(error());
                    }
                    for i in 0..len {
                        if let Some(item) = self.slot(*k, i, false)? {
                            self.property(out, next.to_string().into(), item)?;
                        }
                        next += 1;
                    }
                    continue;
                }
            }
            if next == 9_007_199_254_740_991 {
                return Err(error());
            }
            self.property(out, next.to_string().into(), v.clone())?;
            next += 1;
        }
        self.write_field(out, "length".into(), index(next))?;
        Ok(V::Object(out))
    }

    fn sorts_after(&mut self, x: &V, y: &V, callback: &V, typed: bool) -> Js<bool> {
        self.tick()?;
        if *y == V::Undefined {
            return Ok(false);
        }
        if *x == V::Undefined {
            return Ok(true);
        }
        if *callback != V::Undefined {
            let result = self.invoke(
                callback.clone(),
                V::Undefined,
                &[x.clone(), y.clone()],
                false,
            )?;
            return Ok(self.primitive(result, "number")?.number()? > 0.);
        }
        if typed {
            return match (x, y) {
                (V::Big(a), V::Big(b)) => Ok(a > b),
                (V::Number(a), V::Number(b)) => {
                    Ok(!b.is_nan() && (a.is_nan() || a.total_cmp(b).is_gt()))
                }
                _ => Err(Fault::Internal),
            };
        }
        let V::String(a) = self.text_value(x.clone())? else {
            return Err(Fault::Internal);
        };
        let V::String(b) = self.text_value(y.clone())? else {
            return Err(Fault::Internal);
        };
        Ok(a > b)
    }

    pub(super) fn stable_sort(
        &mut self,
        mut items: Vec<V>,
        callback: &V,
        typed: bool,
    ) -> Js<Vec<V>> {
        // Stable merges terminate even for an inconsistent JS comparator.
        // Propagate thrown values before any write to the source array.
        let mut scratch = Vec::with_capacity(items.len());
        let mut width = 1;
        while width < items.len() {
            scratch.clear();
            for pair in items.chunks(2 * width) {
                let (mut a, mut b) = pair.split_at(width.min(pair.len()));
                while !a.is_empty() && !b.is_empty() {
                    let start = self.temporary.len();
                    let after = self.sorts_after(&a[0], &b[0], callback, typed)?;
                    self.temporary.truncate(start);
                    if after {
                        scratch.push(b[0].clone());
                        b = &b[1..]
                    } else {
                        scratch.push(a[0].clone());
                        a = &a[1..]
                    }
                }
                scratch.extend_from_slice(a);
                scratch.extend_from_slice(b);
            }
            std::mem::swap(&mut items, &mut scratch);
            width *= 2;
        }
        Ok(items)
    }
    fn sort_array(&mut self, k: Key, len: usize, callback: &V, copy: bool) -> Js<V> {
        let mut items = Vec::new();
        for i in 0..len {
            if let Some(v) = self.slot(k, i, copy)? {
                items.push(v)
            }
        }
        let items = self.stable_sort(items, callback, false)?;
        if copy {
            return self.array_of(items);
        }
        let present = items.len();
        for (i, v) in items.into_iter().enumerate() {
            self.write_index(k, i, Some(v))?
        }
        for i in present..len {
            self.write_index(k, i, None)?
        }
        Ok(V::Object(k))
    }

    pub(super) fn array_builtin(&mut self, id: &str, this: V, args: &[V]) -> Js<V> {
        if id == "Array.from" {
            return self.array_from_items(this, args);
        }
        let k = self.box_value(this)?;
        let this = V::Object(k);
        let method = id.rsplit('.').next().ok_or(Fault::Internal)?;
        if method == "toString" {
            let f = self.get(k, "join")?;
            let f = if self.callable(&f) {
                f
            } else {
                V::Object(self.intrinsic("Object.prototype.toString")?)
            };
            return self.invoke(f, this, &[], false);
        }
        if method == "concat" {
            return self.array_concat(this, args);
        }
        let a = arg(args, 0);
        if matches!(method, "sort" | "toSorted") && a != V::Undefined && !self.callable(&a) {
            return Err(error());
        }
        // In-place operations can visit a small window of a large object.
        // Bound temporary vectors separately from the declared length.
        let len = self.array_like_length(k)?;
        if matches!(method, "toReversed" | "toSorted") {
            self.check_copy_length(len)?;
        }
        if matches!(method, "join" | "toLocaleString" | "sort") && len > self.limits.operands {
            return Err(Fault::Limit("array work"));
        }
        let b = arg(args, 1);
        match method {
            "map" | "filter" | "forEach" | "every" | "some" | "find" | "findLast" | "findIndex"
            | "findLastIndex" | "reduce" | "reduceRight" | "flatMap" => {
                self.array_callback(method, k, len, args, false)
            }
            "splice" | "toSpliced" => self.splice(k, len, args, method == "toSpliced"),
            "sort" | "toSorted" => self.sort_array(k, len, &a, method == "toSorted"),
            "copyWithin" => {
                let dest = self.relative_index(&a, len)?;
                let from = self.relative_index(&b, len)?;
                let n = self
                    .array_end(&arg(args, 2), len)?
                    .saturating_sub(from)
                    .min(len - dest);
                for offset in 0..n {
                    let i = if from < dest && dest < from + n {
                        n - 1 - offset
                    } else {
                        offset
                    };
                    self.copy_index(k, from + i, dest + i)?
                }
                Ok(this)
            }
            "with" => {
                let n = self.integer(a)?;
                let pos = if n < 0. { len as f64 + n } else { n };
                if pos < 0. || pos >= len as f64 {
                    return Err(Fault::Native(NativeError::Range, "Invalid array index"));
                }
                self.check_copy_length(len)?;
                let mut out = Vec::new();
                for i in 0..len {
                    out.push(if i == pos as usize {
                        Some(b.clone())
                    } else {
                        self.slot(k, i, true)?
                    })
                }
                self.result_array(out)
            }
            "join" => self.join(k, len, &a, None),
            "toLocaleString" => self.join(k, len, &V::Undefined, Some(args)),
            "flat" => {
                let depth = if a == V::Undefined {
                    1
                } else {
                    self.integer(a)? as usize
                };
                let out = self.array_species(k, 0)?;
                let mut next = 0;
                for i in 0..len {
                    if let Some(v) = self.slot(k, i, false)? {
                        self.flatten(out, &mut next, v, depth)?
                    }
                }
                Ok(V::Object(out))
            }
            "at" => {
                let n = self.integer(a)?;
                let pos = if n < 0. { len as f64 + n } else { n };
                if pos < 0. || pos >= len as f64 {
                    return Ok(V::Undefined);
                }
                self.get(k, &(pos as usize).to_string())
            }
            "push" | "unshift" => {
                let size = len + args.len();
                if size > 9_007_199_254_740_991 {
                    return Err(error());
                }
                let start = if method == "unshift" {
                    if !args.is_empty() {
                        for i in (0..len).rev() {
                            self.copy_index(k, i, i + args.len())?
                        }
                    }
                    0
                } else {
                    len
                };
                for (i, v) in args.iter().enumerate() {
                    self.write_index(k, start + i, Some(v.clone()))?
                }
                self.write_field(k, "length".into(), index(size))?;
                Ok(index(size))
            }
            "shift" | "pop" => {
                let mut v = V::Undefined;
                if len > 0 {
                    v = self.get(k, &if method == "shift" { 0 } else { len - 1 }.to_string())?;
                    v.trace(&mut |key| self.temporary.push(key));
                    if method == "shift" {
                        for i in 1..len {
                            self.copy_index(k, i, i - 1)?
                        }
                    }
                    self.write_index(k, len - 1, None)?;
                }
                self.write_field(k, "length".into(), index(len.saturating_sub(1)))?;
                Ok(v)
            }
            "slice" | "toReversed" => {
                let mut out = Vec::new();
                if method == "slice" {
                    let start = self.relative_index(&a, len)?;
                    let end = self.array_end(&b, len)?;
                    return self.species_range(k, start, end);
                } else {
                    for i in (0..len).rev() {
                        out.push(self.slot(k, i, true)?)
                    }
                }
                self.result_array(out)
            }
            "reverse" => {
                for i in 0..len / 2 {
                    let j = len - i - 1;
                    let left = self.slot(k, i, false)?;
                    let right = self.slot(k, j, false)?;
                    if left.is_none() && right.is_none() {
                        continue;
                    }
                    if left.is_none() {
                        self.write_index(k, i, right)?;
                        self.write_index(k, j, None)?;
                    } else if right.is_none() {
                        self.write_index(k, i, None)?;
                        self.write_index(k, j, left)?;
                    } else {
                        self.write_index(k, i, right)?;
                        self.write_index(k, j, left)?;
                    }
                }
                Ok(this)
            }
            "fill" => {
                for i in self.relative_index(&b, len)?..self.array_end(&arg(args, 2), len)? {
                    self.tick()?;
                    self.write_index(k, i, Some(a.clone()))?
                }
                Ok(this)
            }
            "indexOf" | "includes" | "lastIndexOf" => self.read_elements(method, k, len, args),
            _ => Err(Fault::Internal),
        }
    }

    pub(super) fn read_elements(&mut self, method: &str, k: Key, len: usize, args: &[V]) -> Js<V> {
        let a = arg(args, 0);
        let b = arg(args, 1);
        match method {
            "join" => self.join(k, len, &a, None),
            "toLocaleString" => self.join(k, len, &V::Undefined, Some(args)),
            "indexOf" | "includes" | "lastIndexOf" => {
                let back = method == "lastIndexOf";
                let dense = method == "includes";
                let b = if len == 0 {
                    V::Undefined
                } else {
                    self.primitive(b, "number")?
                };
                let start = if back {
                    let n = if args.len() < 2 {
                        len as f64
                    } else {
                        b.number()?.trunc()
                    };
                    if n < -(len as f64) {
                        len
                    } else {
                        len.saturating_sub(self.relative_index(&V::Number(n), len)? + 1)
                    }
                } else {
                    self.relative_index(&b, len)?
                };
                let mut pos = start;
                while pos < len {
                    let i = if back { len - 1 - pos } else { pos };
                    pos += 1;
                    let Some(v) = self.slot(k, i, dense)? else {
                        pos = self.next_sparse(k, pos, len, back)?;
                        continue;
                    };
                    if v == a || dense && object::same(&v, &a) {
                        return Ok(if dense { V::Bool(true) } else { index(i) });
                    }
                }
                Ok(if dense {
                    V::Bool(false)
                } else {
                    V::Number(-1.)
                })
            }
            _ => self.array_callback(method, k, len, args, true),
        }
    }
}

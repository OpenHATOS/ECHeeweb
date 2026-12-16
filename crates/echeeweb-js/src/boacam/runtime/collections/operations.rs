//! Grouping, conditional insertion and set-like operands. Do not hold a
//! table borrow across a callback or iterator step.
use super::*;

impl Runtime {
    fn table_value(&self, k: Key, key: &V) -> Js<Option<V>> {
        let t = self.table(k)?;
        Ok(t.position(key)
            .and_then(|i| t.rows[i].as_ref())
            .map(|(_, v)| v.clone()))
    }

    pub(super) fn map_insert(&mut self, k: Key, mut key: V, default: V, compute: bool) -> Js<V> {
        if compute && !self.callable(&default) {
            return Err(invalid());
        }
        if self.table(k)?.weak && self.weak_key(&key).is_none() {
            return Err(bad_key());
        }
        if let Some(value) = self.table_value(k, &key)? {
            return Ok(value);
        }
        if matches!(key,V::Number(n) if n==0.) {
            key = V::Number(0.);
        }
        let value = if compute {
            self.invoke(default, V::Undefined, std::slice::from_ref(&key), false)?
        } else {
            default
        };
        // The callback can insert this key. Replace its value in place.
        self.put(k, key, value.clone())?;
        Ok(value)
    }

    fn empty_table(&mut self, name: &'static str) -> Js<Key> {
        self.instance(name, Kind::Collection(Table::new(name)))
    }

    pub(in super::super) fn group_by(&mut self, args: &[V], map: bool) -> Js<V> {
        let input = arg(args, 0);
        let callback = arg(args, 1);
        if input.nullish() || !self.callable(&callback) {
            return Err(invalid());
        }
        let iter = self.iterator(input)?;
        let out = if map {
            self.empty_table("Map")?
        } else {
            self.ordinary(None)?
        };
        self.temporary.push(out);
        let mark = self.temporary.len();
        let mut index = 0usize;
        while let Some(item) = self.advance(&iter)? {
            self.tick()?;
            // Key conversion can run after the callback deletes result.value.
            item.trace(&mut |k| self.temporary.push(k));
            let key = self
                .invoke(
                    callback.clone(),
                    V::Undefined,
                    &[item.clone(), V::Number(index as f64)],
                    false,
                )
                .map_err(|e| self.close_throw(&iter, e))?;
            let group = if map {
                if let Some(value) = self.table_value(out, &key)? {
                    value.key()?
                } else {
                    let group = self.array()?;
                    self.put(out, key, V::Object(group))?;
                    group
                }
            } else {
                let name = self
                    .primitive(key, "string")
                    .and_then(|v| v.property_key())
                    .map_err(|e| self.close_throw(&iter, e))?;
                if let Some(p) = self.own(out, &name)? {
                    p.value.key()?
                } else {
                    let group = self.array()?;
                    self.property(out, name.into(), V::Object(group))?;
                    group
                }
            };
            let n = self.get(group, "length")?.number()? as usize;
            self.property(group, n.to_string().into(), item)?;
            index += 1;
            self.finish_iteration(mark);
        }
        Ok(V::Object(out))
    }

    fn copy_set(&mut self, src: Key, out: Key) -> Js<()> {
        let mut pos = 0;
        while let Some((next, key, _)) = self.table(src)?.next(pos) {
            self.tick()?;
            self.put(out, key, V::Undefined)?;
            pos = next;
        }
        Ok(())
    }

    pub(super) fn set_operation(&mut self, k: Key, method: &str, other: V) -> Js<V> {
        let operand = other.key()?;
        let size = self.get(operand, "size")?;
        let size = self.primitive(size, "number")?.number()?.trunc();
        if size.is_nan() {
            return Err(invalid());
        }
        if size < 0. {
            return Err(Fault::Native(NativeError::Range, "Negative set size"));
        }
        let has = self.get(operand, "has")?;
        if !self.callable(&has) {
            return Err(invalid());
        }
        has.trace(&mut |k| self.temporary.push(k));
        let keys = self.get(operand, "keys")?;
        if !self.callable(&keys) {
            return Err(invalid());
        }
        let len = self.table(k)?.positions.len() as f64;
        if (method == "isSubsetOf" && len > size) || (method == "isSupersetOf" && len < size) {
            return Ok(V::Bool(false));
        }

        let result = if matches!(method, "isSubsetOf" | "isSupersetOf" | "isDisjointFrom") {
            V::Bool(true)
        } else {
            V::Object(self.empty_table("Set")?)
        };
        // Difference snapshots before requesting the keys iterator. Union
        // and symmetric difference snapshot after the iterator's next getter.
        if method == "difference" {
            self.copy_set(k, result.key()?)?;
        }
        if method == "isSubsetOf"
            || (len <= size && matches!(method, "difference" | "intersection" | "isDisjointFrom"))
        {
            let source = if method == "difference" {
                result.key()?
            } else {
                k
            };
            let mut pos = 0;
            while let Some((next, key, _)) = self.table(source)?.next(pos) {
                self.tick()?;
                pos = next;
                let present = self
                    .invoke(
                        has.clone(),
                        other.clone(),
                        std::slice::from_ref(&key),
                        false,
                    )?
                    .truth();
                match method {
                    "isSubsetOf" if !present => return Ok(V::Bool(false)),
                    "isDisjointFrom" if present => return Ok(V::Bool(false)),
                    "difference" if present => {
                        self.table_mut(source)?.remove(&key);
                    }
                    "intersection" if present => self.put(result.key()?, key, V::Undefined)?,
                    _ => (),
                }
            }
        } else {
            let iterator = self.invoke(keys, other, &[], false)?;
            let iter = self.iterator_record(iterator)?;
            if matches!(method, "union" | "symmetricDifference") {
                self.copy_set(k, result.key()?)?;
            }
            while let Some(key) = self.advance(&iter)? {
                self.tick()?;
                let present = self.table(k)?.position(&key).is_some();
                match method {
                    "isSupersetOf" if !present => {
                        self.close_iterator(&iter)?;
                        return Ok(V::Bool(false));
                    }
                    "isDisjointFrom" if present => {
                        self.close_iterator(&iter)?;
                        return Ok(V::Bool(false));
                    }
                    "difference" => {
                        self.table_mut(result.key()?)?.remove(&key);
                    }
                    "symmetricDifference" if present => {
                        self.table_mut(result.key()?)?.remove(&key);
                    }
                    "union" | "symmetricDifference" => {
                        self.put(result.key()?, key, V::Undefined)?
                    }
                    "intersection" if present => self.put(result.key()?, key, V::Undefined)?,
                    _ => (),
                }
            }
        }
        Ok(result)
    }
}

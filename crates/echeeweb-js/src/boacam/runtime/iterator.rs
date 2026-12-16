//! Synchronous iterator intrinsics and consumers (ECMA-262 §27.1).
use super::*;
use builtin::arg;

mod lazy;
pub(super) use lazy::HelperState;

fn invalid() -> Fault {
    Fault::Native(NativeError::Type, "Invalid iterator receiver or argument")
}

fn skipped(value: V) -> Js<f64> {
    match value {
        V::Undefined => Ok(0.),
        V::Number(n) if n == f64::INFINITY => Ok(n),
        V::Number(n)
            if n == f64::NEG_INFINITY
                || (n.fract() == 0. && !(0.0..=9007199254740991.).contains(&n)) =>
        {
            Err(Fault::Native(
                NativeError::Range,
                "Invalid iterator skip count",
            ))
        }
        V::Number(n) if n.fract() == 0. => Ok(n),
        _ => Err(invalid()),
    }
}

impl Runtime {
    pub(super) fn iterator_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        let proto = self.intrinsic("Iterator.prototype")?;
        match id {
            "Iterator" => {
                let new = new_target.ok_or_else(invalid)?;
                if new == self.intrinsic("Iterator")? {
                    return Err(invalid());
                }
                let parent = match self.get(new, "prototype")? {
                    V::Object(k) => k,
                    _ => proto,
                };
                Ok(V::Object(self.ordinary(Some(parent))?))
            }
            "Iterator.getConstructor" => Ok(V::Object(self.intrinsic("Iterator")?)),
            "Iterator.getTag" => Ok(V::text("Iterator")),
            "Iterator.setConstructor" | "Iterator.setTag" => {
                let key = this.key()?;
                if key == proto {
                    return Err(invalid());
                }
                let name: Rc<str> = if id == "Iterator.setTag" {
                    self.symbols.well_known("toStringTag")?.symbol_name().into()
                } else {
                    "constructor".into()
                };
                if self.own(key, &name)?.is_none() {
                    self.property(key, name, arg(args, 0))?;
                } else if !self.set(key, name, arg(args, 0))? {
                    return Err(invalid());
                }
                Ok(V::Undefined)
            }
            "Iterator.prototype.identity" => Ok(this),
            "Iterator.prototype.dispose" => {
                let key = self.box_value(this.clone())?;
                let callback = self.get_with_receiver(key, "return", this.clone())?;
                if !callback.nullish() {
                    self.invoke(callback, this, &[], false)?;
                }
                Ok(V::Undefined)
            }
            "Iterator.concat" => self.concat_helper(args),
            "Iterator.zip" | "Iterator.zipKeyed" => {
                self.zip_helper(id == "Iterator.zipKeyed", args)
            }
            "IteratorHelper.prototype.next" | "IteratorHelper.prototype.return" => {
                self.helper_step(this.key()?, id.ends_with(".return"))
            }
            "Iterator.prototype.map"
            | "Iterator.prototype.filter"
            | "Iterator.prototype.flatMap"
            | "Iterator.prototype.take"
            | "Iterator.prototype.drop"
            | "Iterator.prototype.chunks"
            | "Iterator.prototype.windows" => self.lazy_helper(id, this, args),
            "Iterator.from" => {
                let (iter, next) = self.flattenable(arg(args, 0), true)?;
                // A proxy prototype trap can replace next and trigger GC.
                next.trace(&mut |k| self.temporary.push(k));
                if self.inherits(iter.key()?, proto)? {
                    return Ok(iter);
                }
                let wrapper = self.intrinsic("WrappedIterator.prototype")?;
                let obj = JsObject::new(Some(wrapper), ObjectKind::WrappedIterator(iter, next));
                Ok(V::Object(self.alloc(Cell::Object(obj))?))
            }
            "WrappedIterator.prototype.next" | "WrappedIterator.prototype.return" => {
                let ObjectKind::WrappedIterator(iter, next) = &self.object(this.key()?)?.kind
                else {
                    return Err(invalid());
                };
                let iter = iter.clone();
                if id == "WrappedIterator.prototype.next" {
                    return self.invoke(next.clone(), iter, &[], false);
                }
                let ret = self.get(iter.key()?, "return")?;
                if ret.nullish() {
                    return self.iter_result(V::Undefined, true);
                }
                self.invoke(ret, iter, &[], false)
            }
            _ => self.consume_iterator(
                id.strip_prefix("Iterator.prototype.")
                    .ok_or(Fault::Internal)?,
                this,
                args,
            ),
        }
    }

    fn flattenable(&mut self, input: V, allow_string: bool) -> Js<(V, V)> {
        if !matches!(input, V::Object(_)) && !(allow_string && matches!(input, V::String(_))) {
            return Err(invalid());
        }
        if let Some(iter) = self.optional_iterator(input.clone())? {
            return Ok(iter);
        }
        let next = self.get(input.key()?, "next")?;
        Ok((input, next))
    }

    // IteratorClose preserves a pending JS throw even if return also throws.
    // Host limits and cancellation always take priority.
    pub(super) fn close_throw(&mut self, iter: &(V, V), error: Fault) -> Fault {
        if !error.fatal()
            && let Err(close) = self.close_iterator(iter)
            && close.fatal()
        {
            return close;
        }
        error
    }

    fn consume_iterator(&mut self, method: &str, this: V, args: &[V]) -> Js<V> {
        let key = this.key()?;
        let mut iter = (this, V::Undefined);
        let first = arg(args, 0);
        let mut skip = 0.;
        let mut separator = Rc::<[u16]>::default();
        // Validate before looking up next. Even failed validation closes
        // the receiver, but a failed lookup or step must not close it.
        match method {
            "includes" => skip = skipped(arg(args, 1)).map_err(|e| self.close_throw(&iter, e))?,
            "join" => {
                let sep = if first == V::Undefined {
                    V::text(",")
                } else {
                    self.text_value(first.clone())
                        .map_err(|e| self.close_throw(&iter, e))?
                };
                let V::String(s) = sep else {
                    return Err(Fault::Internal);
                };
                separator = s;
            }
            "toArray" => {}
            _ if !self.callable(&first) => return Err(self.close_throw(&iter, invalid())),
            _ => {}
        }
        iter.1 = self.get(key, "next")?;
        iter.1.trace(&mut |k| self.temporary.push(k));
        let array = if method == "toArray" {
            Some(self.array()?)
        } else {
            None
        };
        let mut text = Vec::new();
        let mut acc = args.get(1).cloned();
        let mut index = 0usize;
        let roots = self.temporary.len();
        loop {
            // Keep only live state across steps, including an object returned
            // by the reducer and the cached next method.
            self.temporary.truncate(roots);
            if let Some(v) = &acc {
                v.trace(&mut |k| self.temporary.push(k));
            }
            let Some(value) = self.advance(&iter)? else {
                break;
            };
            value.trace(&mut |k| self.temporary.push(k));
            let position = V::Number(index as f64);
            match method {
                "toArray" => self.property(
                    array.ok_or(Fault::Internal)?,
                    index.to_string().into(),
                    value,
                )?,
                "join" => {
                    if index > 0 {
                        self.charge_text(separator.len())?;
                        text.extend_from_slice(&separator);
                    }
                    if !value.nullish() {
                        let V::String(s) = self
                            .text_value(value)
                            .map_err(|e| self.close_throw(&iter, e))?
                        else {
                            return Err(Fault::Internal);
                        };
                        self.charge_text(s.len())?;
                        text.extend_from_slice(&s);
                    }
                }
                "includes" => {
                    if (index as f64) >= skip && (value == first || object::same(&value, &first)) {
                        self.close_iterator(&iter)?;
                        return Ok(V::Bool(true));
                    }
                }
                "reduce" => {
                    acc = Some(if let Some(prev) = acc.take() {
                        self.invoke(first.clone(), V::Undefined, &[prev, value, position], false)
                            .map_err(|e| self.close_throw(&iter, e))?
                    } else {
                        value
                    });
                }
                "forEach" | "some" | "every" | "find" => {
                    let yes = self
                        .invoke(
                            first.clone(),
                            V::Undefined,
                            &[value.clone(), position],
                            false,
                        )
                        .map_err(|e| self.close_throw(&iter, e))?
                        .truth();
                    if method != "forEach" && yes != (method == "every") {
                        self.close_iterator(&iter)?;
                        return Ok(if method == "find" {
                            value
                        } else {
                            V::Bool(yes)
                        });
                    }
                }
                _ => return Err(Fault::Internal),
            }
            index += 1;
        }
        match method {
            "toArray" => Ok(V::Object(array.ok_or(Fault::Internal)?)),
            "join" => Ok(V::String(text.into())),
            "reduce" => acc.ok_or_else(invalid),
            "find" | "forEach" => Ok(V::Undefined),
            _ => Ok(V::Bool(method == "every")),
        }
    }
}

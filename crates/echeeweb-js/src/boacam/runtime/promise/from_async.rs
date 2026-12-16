//! Array.fromAsync consumes one input at a time. A value from an async
//! iterator is already the element. Only an array-like value, a sync
//! iterator value or the result of a mapper requires another await.
use super::*;

#[derive(Debug)]
enum Source {
    Iterator(V, V),
    Indexed(Key, usize),
}

#[derive(Debug)]
enum Phase {
    Next,
    Map,
    Store,
    Close(V),
}

#[derive(Debug)]
pub(super) struct CopyState {
    pub(super) realm: usize,
    source: Source,
    target: Key,
    index: usize,
    callback: V,
    receiver: V,
    phase: Phase,
    cap: Capability,
}

impl Trace for CopyState {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        match &self.source {
            Source::Iterator(iterator, next) => {
                iterator.trace(visit);
                next.trace(visit);
            }
            Source::Indexed(key, _) => visit(*key),
        }
        visit(self.target);
        self.callback.trace(visit);
        self.receiver.trace(visit);
        self.cap.trace(visit);
        if let Phase::Close(reason) = &self.phase {
            reason.trace(visit);
        }
    }
}

impl Runtime {
    pub(in super::super) fn array_from_async(&mut self, this: V, args: &[V]) -> Js<V> {
        let cap = self.capability(self.intrinsic("Promise")?)?;
        let promise = cap.promise.clone();
        let callback = arg(args, 1);
        let init = (|| {
            if callback != V::Undefined && !self.callable(&callback) {
                return Err(Fault::Native(
                    NativeError::Type,
                    "Invalid array mapping function",
                ));
            }
            let input = arg(args, 0);
            if let Some((iterator, next)) = self.optional_async_iterator(input.clone())? {
                Ok((
                    Source::Iterator(iterator, next),
                    self.array_target(this, None)?,
                ))
            } else {
                let object = self.box_value(input)?;
                self.temporary.push(object);
                let length = self.array_like_length(object)?;
                Ok((
                    Source::Indexed(object, length),
                    self.array_target(this, Some(length))?,
                ))
            }
        })();
        let (source, target) = match init {
            Ok(pair) => pair,
            Err(e) => return self.complete_capability(&cap, Err(e)),
        };
        let copy = CopyState {
            realm: self.heap.realm,
            source,
            target,
            index: 0,
            callback,
            receiver: arg(args, 2),
            phase: Phase::Next,
            cap,
        };
        self.resume_copy(copy, None)?;
        Ok(promise)
    }

    pub(super) fn resume_copy(&mut self, mut copy: CopyState, input: Option<Outcome>) -> Js<()> {
        copy.trace(&mut |key| self.temporary.push(key));
        let step = self.copy_step(&mut copy, input);
        match step {
            Ok(Some(p)) => return self.attach_reaction(p, Reaction::Array(Box::new(copy))),
            Ok(None) => self.complete_capability(&copy.cap, Ok(V::Object(copy.target)))?,
            Err(e) => {
                let reason = self.promise_reason(e)?;
                if matches!(copy.phase, Phase::Map | Phase::Store)
                    && let Source::Iterator(iter, _) = &copy.source
                {
                    reason.trace(&mut |key| self.temporary.push(key));
                    let close = (|| {
                        let method = self.get(iter.key()?, "return")?;
                        if method.nullish() {
                            return Ok(None);
                        }
                        let value = self.invoke(method, iter.clone(), &[], false)?;
                        self.promise_resolve(self.intrinsic("Promise")?, value)?
                            .key()
                            .map(Some)
                    })();
                    match close {
                        Ok(Some(p)) => {
                            copy.phase = Phase::Close(reason);
                            return self.attach_reaction(p, Reaction::Array(Box::new(copy)));
                        }
                        Err(e) if e.fatal() => return Err(e),
                        _ => {}
                    }
                }
                self.complete_capability(&copy.cap, Err(Fault::Throw(reason)))?
            }
        };
        Ok(())
    }

    fn copy_step(&mut self, copy: &mut CopyState, input: Option<Outcome>) -> Js<Option<Key>> {
        if let Phase::Close(reason) = &copy.phase {
            return Err(Fault::Throw(reason.clone()));
        }
        if let Some(input) = input {
            if input.rejected {
                return Err(Fault::Throw(input.value));
            }
            let value = if matches!(copy.phase, Phase::Next) {
                let result = input.value.key()?;
                if self.get(result, "done")?.truth() {
                    return self.finish_copy(copy);
                }
                self.get(result, "value")?
            } else {
                input.value
            };
            if !matches!(copy.phase, Phase::Store) && copy.callback != V::Undefined {
                copy.phase = Phase::Map;
                let mapped = self.invoke(
                    copy.callback.clone(),
                    copy.receiver.clone(),
                    &[value, V::Number(copy.index as f64)],
                    false,
                )?;
                copy.phase = Phase::Store;
                return self
                    .promise_resolve(self.intrinsic("Promise")?, mapped)?
                    .key()
                    .map(Some);
            }
            copy.phase = Phase::Store;
            self.property(copy.target, copy.index.to_string().into(), value)?;
            copy.index += 1;
        }
        let result = match &copy.source {
            Source::Iterator(iter, next) => {
                copy.phase = Phase::Next;
                self.invoke(next.clone(), iter.clone(), &[], false)?
            }
            Source::Indexed(object, len) => {
                if copy.index == *len {
                    return self.finish_copy(copy);
                }
                copy.phase = Phase::Map;
                self.get(*object, &copy.index.to_string())?
            }
        };
        self.promise_resolve(self.intrinsic("Promise")?, result)?
            .key()
            .map(Some)
    }

    fn finish_copy(&mut self, copy: &CopyState) -> Js<Option<Key>> {
        self.write_field(copy.target, "length".into(), V::Number(copy.index as f64))?;
        Ok(None)
    }
}

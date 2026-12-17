//! GetIterator(async) and the transport from a synchronous iterator.
//! Unwrap each value with an intrinsic promise, without reading .then
//! from an existing promise or consulting a user-defined species.
use super::*;

enum Step {
    Immediate(V),
    Await {
        promise: Key,
        fulfilled: V,
        rejected: V,
    },
}
impl Runtime {
    pub(in super::super) fn optional_async_iterator(&mut self, input: V) -> Js<Option<(V, V)>> {
        let object = self.box_value(input.clone())?;
        let name = self.symbols.well_known("asyncIterator")?.symbol_name();
        let method = self.get_with_receiver(object, &name, input.clone())?;
        let iterator = if method.nullish() {
            let Some((iter, next)) = self.optional_iterator(input)? else {
                return Ok(None);
            };
            let proto = self.intrinsic("AsyncFromSyncIterator.prototype")?;
            V::Object(self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::AsyncFromSync(iter, next),
            )))?)
        } else {
            self.invoke(method, input, &[], false)?
        };
        self.iterator_record(iterator).map(Some)
    }
    pub(in super::super) fn async_iterator(&mut self, input: V) -> Js<(V, V)> {
        self.optional_async_iterator(input)?
            .ok_or(Fault::Native(NativeError::Type, "Value is not iterable"))
    }

    fn settle_step(&mut self, cap: Capability, result: Js<Step>) -> Js<V> {
        match result {
            Ok(Step::Immediate(v)) => self.complete_capability(&cap, Ok(v)),
            Err(error) => self.complete_capability(&cap, Err(error)),
            Ok(Step::Await {
                promise,
                fulfilled,
                rejected,
            }) => {
                let result = cap.promise.clone();
                self.attach_reaction(
                    promise,
                    Reaction::Then {
                        fulfilled,
                        rejected,
                        cap: Box::new(cap),
                    },
                )?;
                Ok(result)
            }
        }
    }

    pub(in super::super) fn async_iterator_dispose(&mut self, this: V) -> Js<V> {
        let cap = self.capability(self.intrinsic("Promise")?)?;
        let result = (|| {
            let obj = self.box_value(this.clone())?;
            let method = self.get_with_receiver(obj, "return", this.clone())?;
            if method.nullish() {
                return Ok(Step::Immediate(V::Undefined));
            }
            let value = self.invoke(method, this, &[], false)?;
            let promise = self
                .promise_resolve(self.intrinsic("Promise")?, value)?
                .key()?;
            let fulfilled = self.promise_function(
                Function::Restore {
                    value: V::Undefined,
                    rejected: false,
                },
                1,
            )?;
            Ok(Step::Await {
                promise,
                fulfilled,
                rejected: V::Undefined,
            })
        })();
        self.settle_step(cap, result)
    }
    pub(in super::super) fn async_from_sync(&mut self, this: V, method: &str, args: &[V]) -> Js<V> {
        let cap = self.capability(self.intrinsic("Promise")?)?;
        let result = self.sync_step(this, method, args);
        self.settle_step(cap, result)
    }
    pub(super) fn close_after_rejection(&mut self, iterator: V) -> Js<()> {
        if let Err(e) = self.close_iterator(&(iterator, V::Undefined))
            && e.fatal()
        {
            return Err(e);
        }
        Ok(())
    }

    fn sync_step(&mut self, this: V, method: &str, args: &[V]) -> Js<Step> {
        let ObjectKind::AsyncFromSync(iterator, next) = &self.object(this.key()?)?.kind else {
            return Err(Fault::Native(
                NativeError::Type,
                "Invalid async iterator receiver",
            ));
        };
        let iterator = iterator.clone();
        let function = if method == "next" {
            next.clone()
        } else {
            let func = self.get(iterator.key()?, method)?;
            if func.nullish() {
                if method == "return" {
                    return Ok(Step::Immediate(self.iter_result(arg(args, 0), true)?));
                }
                self.close_iterator(&(iterator, V::Undefined))?;
                return Err(Fault::Native(
                    NativeError::Type,
                    "Iterator has no throw method",
                ));
            }
            func
        };
        let result = self
            .invoke(
                function,
                iterator.clone(),
                &args[..args.len().min(1)],
                false,
            )?
            .key()?;
        let done = self.get(result, "done")?.truth();
        let value = self.get(result, "value")?;
        let close = !done && method != "return";
        let promise = match self.promise_resolve(self.intrinsic("Promise")?, value) {
            Ok(p) => p.key()?,
            Err(e) => {
                if close && !e.fatal() {
                    self.close_after_rejection(iterator)?;
                }
                return Err(e);
            }
        };
        let fulfilled = self.promise_function(Function::UnwrapIterator(done), 1)?;
        let rejected = if close {
            self.promise_function(Function::CloseIterator(iterator), 1)?
        } else {
            V::Undefined
        };
        Ok(Step::Await {
            promise,
            fulfilled,
            rejected,
        })
    }
}

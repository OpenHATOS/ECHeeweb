//! Explicit resource management for lexical scopes and disposable stacks.
use super::*;
use builtin::arg;
use std::cell::RefCell;

#[derive(Debug)]
struct Resource {
    hint: Hint,
    method: V,
    receiver: V,
    argument: Option<V>,
}

// A Symbol.dispose getter can move the stack while use() is in progress.
// Capture the list identity before lookup. Never hold a borrow across JS.
#[derive(Debug, Default, Clone)]
pub(super) struct Resources(Rc<RefCell<Vec<Resource>>>);

impl Trace for Resources {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        for resource in self.0.borrow().iter() {
            resource.method.trace(visit);
            resource.receiver.trace(visit);
            if let Some(value) = &resource.argument {
                value.trace(visit);
            }
        }
    }
}

fn incompatible() -> Fault {
    Fault::Native(
        NativeError::Type,
        "Invalid DisposableStack receiver or method",
    )
}

impl Runtime {
    fn make_disposable(&mut self, proto: Key, list: Resources, asynchronous: bool) -> Js<V> {
        let kind = if asynchronous {
            ObjectKind::AsyncDisposableStack(Some(list))
        } else {
            ObjectKind::DisposableStack(Some(list))
        };
        self.alloc(Cell::Object(JsObject::new(Some(proto), kind)))
            .map(V::Object)
    }

    pub(super) fn register_resource(
        &mut self,
        resources: &Resources,
        value: V,
        asynchronous: bool,
    ) -> Js<()> {
        let (method, hint) = if value.nullish() {
            if !asynchronous {
                return Ok(());
            }
            (V::Undefined, Hint::Empty)
        } else {
            let key = value.key()?;
            let mut hint = Hint::Sync;
            let mut method = V::Undefined;
            if asynchronous {
                hint = Hint::Async;
                method = self.get(key, &self.symbols.well_known("asyncDispose")?.symbol_name())?;
            }
            if method.nullish() {
                if asynchronous {
                    hint = Hint::Fallback;
                }
                method = self.get(key, &self.symbols.well_known("dispose")?.symbol_name())?;
            }
            if !self.callable(&method) {
                return Err(Fault::Native(
                    NativeError::Type,
                    "Expected a callable disposal method",
                ));
            }
            (method, hint)
        };
        self.charge_slot("")?;
        resources.0.borrow_mut().push(Resource {
            method,
            hint,
            receiver: value,
            argument: None,
        });
        Ok(())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Hint {
    Sync,
    Async,
    Fallback,
    Empty,
}

#[derive(Debug)]
pub(super) struct Disposal {
    resources: Resources,
    pub(super) result: Js<V>,
    needs_await: bool,
    awaited: bool,
}
impl Disposal {
    pub(super) fn new(resources: Resources, result: Js<V>) -> Self {
        Self {
            resources,
            result,
            needs_await: false,
            awaited: false,
        }
    }
}
impl Trace for Disposal {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        self.resources.trace(visit);
        if let Ok(v)
        | Err(
            Fault::Throw(v) | Fault::Return(v) | Fault::Continue(_, v) | Fault::Break(_, v),
        ) = &self.result
        {
            v.trace(visit);
        }
    }
}

impl Runtime {
    fn disposal_failure(&mut self, d: &mut Disposal, error: Fault) -> Js<()> {
        if error.fatal() {
            return Err(error);
        }
        let previous = match &d.result {
            Err(Fault::Throw(v)) => v.clone(),
            Err(Fault::Native(kind, message)) => self.native_error(*kind, message)?,
            _ => {
                if let Fault::Throw(v) = &error {
                    v.trace(&mut |key| self.temporary.push(key));
                }
                d.result = Err(error);
                return Ok(());
            }
        };
        let current = match error {
            Fault::Throw(v) => v,
            Fault::Native(kind, message) => self.native_error(kind, message)?,
            _ => return Err(Fault::Internal),
        };
        let failure =
            self.error_builtin("SuppressedError", V::Undefined, &[current, previous], None)?;
        failure.trace(&mut |key| self.temporary.push(key));
        d.result = Err(Fault::Throw(failure));
        Ok(())
    }

    pub(super) fn advance_disposal(
        &mut self,
        d: &mut Disposal,
        resumed: Option<Js<V>>,
    ) -> Js<Option<Key>> {
        if d.result.as_ref().is_err_and(|e| e.fatal()) {
            return Ok(None);
        }
        d.trace(&mut |key| self.temporary.push(key));
        if let Some(Err(e)) = resumed {
            self.disposal_failure(d, e)?;
        }
        loop {
            let item = d.resources.0.borrow_mut().pop();
            let Some(resource) = item else {
                if d.needs_await && !d.awaited {
                    d.needs_await = false;
                    return self
                        .promise_resolve(self.intrinsic("Promise")?, V::Undefined)?
                        .key()
                        .map(Some);
                }
                return Ok(None);
            };
            if resource.hint == Hint::Empty {
                d.needs_await = true;
                continue;
            }
            if resource.hint == Hint::Sync && d.needs_await && !d.awaited {
                d.resources.0.borrow_mut().push(resource);
                d.needs_await = false;
                return self
                    .promise_resolve(self.intrinsic("Promise")?, V::Undefined)?
                    .key()
                    .map(Some);
            }
            let result = self.invoke(
                resource.method,
                resource.receiver,
                resource.argument.as_slice(),
                false,
            );
            let result = match resource.hint {
                Hint::Sync => {
                    if let Err(e) = result {
                        self.disposal_failure(d, e)?;
                    }
                    continue;
                }
                Hint::Fallback => self.wrap_sync_disposal(result)?,
                Hint::Async => match result {
                    Ok(value) => value,
                    Err(e) => {
                        self.disposal_failure(d, e)?;
                        continue;
                    }
                },
                Hint::Empty => return Err(Fault::Internal),
            };
            d.awaited = true;
            match self.promise_resolve(self.intrinsic("Promise")?, result) {
                Ok(promise) => return promise.key().map(Some),
                Err(e) => self.disposal_failure(d, e)?,
            }
        }
    }

    pub(super) fn disposable_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        let asynchronous = id.starts_with("Async");
        if matches!(id, "DisposableStack" | "AsyncDisposableStack") {
            let new = new_target.ok_or_else(incompatible)?;
            let proto = self.constructor_prototype(new, id)?;
            return self.make_disposable(proto, Resources::default(), asynchronous);
        }
        let key = this.key()?;
        let state = match &mut self.object_mut(key)?.kind {
            ObjectKind::DisposableStack(state) if !asynchronous => state,
            ObjectKind::AsyncDisposableStack(state) if asynchronous => state,
            _ => return Err(incompatible()),
        };
        let (base, method) = id.rsplit_once('.').ok_or(Fault::Internal)?;
        if method == "disposed" {
            return Ok(V::Bool(state.is_none()));
        }
        if method == "dispose" {
            let Some(resources) = state.take() else {
                return Ok(V::Undefined);
            };
            let mut disposal = Disposal::new(resources, Ok(V::Undefined));
            if self.advance_disposal(&mut disposal, None)?.is_some() {
                return Err(Fault::Internal);
            }
            return disposal.result;
        }
        let resources = state.clone().ok_or(Fault::Native(
            NativeError::Reference,
            "DisposableStack is disposed",
        ))?;
        if method == "move" {
            let proto = self.intrinsic(base)?;
            let result = self.make_disposable(proto, resources, asynchronous)?;
            self.object_mut(key)?.kind = if asynchronous {
                ObjectKind::AsyncDisposableStack(None)
            } else {
                ObjectKind::DisposableStack(None)
            };
            return Ok(result);
        }
        let value = arg(args, 0);
        let (callback, receiver, argument, result) = match method {
            "use" => {
                self.register_resource(&resources, value.clone(), asynchronous)?;
                return Ok(value);
            }
            "adopt" => (arg(args, 1), V::Undefined, Some(value.clone()), value),
            "defer" => (value, V::Undefined, None, V::Undefined),
            _ => return Err(Fault::Internal),
        };
        if !self.callable(&callback) {
            return Err(incompatible());
        }
        self.charge_slot("")?;
        resources.0.borrow_mut().push(Resource {
            hint: if asynchronous {
                Hint::Async
            } else {
                Hint::Sync
            },
            method: callback,
            receiver,
            argument,
        });
        Ok(result)
    }
}

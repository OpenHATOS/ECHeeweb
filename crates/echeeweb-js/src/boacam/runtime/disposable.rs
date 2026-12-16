//! Synchronous explicit resource management (ECMA-262 §27.3).
use super::*;
use builtin::arg;
use std::cell::RefCell;

#[derive(Debug)]
struct Resource {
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
    fn make_disposable(&mut self, proto: Key, list: Resources) -> Js<V> {
        let object = JsObject::new(Some(proto), ObjectKind::DisposableStack(Some(list)));
        self.alloc(Cell::Object(object)).map(V::Object)
    }

    pub(super) fn register_resource(&mut self, resources: &Resources, value: V) -> Js<()> {
        if value.nullish() {
            return Ok(());
        }
        let symbol = self.symbols.well_known("dispose")?;
        let method = self.get(value.key()?, &symbol.symbol_name())?;
        if !self.callable(&method) {
            return Err(Fault::Native(
                NativeError::Type,
                "Expected a callable Symbol.dispose method",
            ));
        }
        self.charge_slot("")?;
        resources.0.borrow_mut().push(Resource {
            method,
            receiver: value,
            argument: None,
        });
        Ok(())
    }

    pub(super) fn dispose_resources(&mut self, resources: Resources, completion: Js<V>) -> Js<V> {
        // A host interruption must never run additional script.
        if completion.as_ref().is_err_and(|e| e.fatal()) {
            return completion;
        }
        // The owner has detached the list. Keep its values alive across JS.
        resources.trace(&mut |k| self.temporary.push(k));
        let pending = std::mem::take(&mut *resources.0.borrow_mut());
        let mut result = completion;
        if let Ok(v)
        | Err(
            Fault::Throw(v) | Fault::Return(v) | Fault::Continue(_, v) | Fault::Break(_, v),
        ) = &result
        {
            v.trace(&mut |k| self.temporary.push(k));
        }
        for resource in pending.into_iter().rev() {
            let error = match self.invoke(
                resource.method,
                resource.receiver,
                resource.argument.as_slice(),
                false,
            ) {
                Ok(_) => continue,
                Err(error @ (Fault::Throw(_) | Fault::Native(..))) => error,
                Err(fatal) => return Err(fatal),
            };
            let previous = match result {
                Err(Fault::Throw(v)) => v,
                Err(Fault::Native(kind, message)) => self.native_error(kind, message)?,
                _ => {
                    // Preserve the original exception until a second throw.
                    result = Err(error);
                    continue;
                }
            };
            let current = match error {
                Fault::Throw(v) => v,
                Fault::Native(kind, message) => self.native_error(kind, message)?,
                _ => return Err(Fault::Internal),
            };
            let failure =
                self.error_builtin("SuppressedError", V::Undefined, &[current, previous], None)?;
            failure.trace(&mut |k| self.temporary.push(k));
            result = Err(Fault::Throw(failure));
        }
        result
    }

    pub(super) fn disposable_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        if id == "DisposableStack" {
            let new = new_target.ok_or_else(incompatible)?;
            let proto = match self.get(new, "prototype")? {
                V::Object(p) => p,
                _ => self.intrinsic("DisposableStack.prototype")?,
            };
            return self.make_disposable(proto, Resources::default());
        }
        let key = this.key()?;
        let ObjectKind::DisposableStack(state) = &mut self.object_mut(key)?.kind else {
            return Err(incompatible());
        };
        let method = id
            .strip_prefix("DisposableStack.prototype.")
            .ok_or(Fault::Internal)?;
        if method == "disposed" {
            return Ok(V::Bool(state.is_none()));
        }
        if method == "dispose" {
            let Some(resources) = state.take() else {
                return Ok(V::Undefined);
            };
            return self.dispose_resources(resources, Ok(V::Undefined));
        }
        let resources = state.clone().ok_or(Fault::Native(
            NativeError::Reference,
            "DisposableStack is disposed",
        ))?;
        if method == "move" {
            let proto = self.intrinsic("DisposableStack.prototype")?;
            let result = self.make_disposable(proto, resources)?;
            self.object_mut(key)?.kind = ObjectKind::DisposableStack(None);
            return Ok(result);
        }
        let value = arg(args, 0);
        let (callback, receiver, argument, result) = match method {
            "use" => {
                self.register_resource(&resources, value.clone())?;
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
            method: callback,
            receiver,
            argument,
        });
        Ok(result)
    }
}

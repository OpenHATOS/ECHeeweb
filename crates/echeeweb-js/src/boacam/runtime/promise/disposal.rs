//! An AsyncDisposableStack owns its records until disposeAsync detaches
//! them. Subsequent calls resolve independently, even during a callback.
use super::*;
use disposable::Disposal;

#[derive(Debug)]
pub(super) struct Pending {
    pub(super) realm: usize,
    disposal: Disposal,
    cap: Capability,
}
impl Trace for Pending {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        self.disposal.trace(visit);
        self.cap.trace(visit);
    }
}
impl Runtime {
    pub(in super::super) fn wrap_sync_disposal(&mut self, result: Js<V>) -> Js<V> {
        let cap = self.capability(self.intrinsic("Promise")?)?;
        self.complete_capability(&cap, result.map(|_| V::Undefined))
    }

    pub(in super::super) fn dispose_async_stack(&mut self, this: V) -> Js<V> {
        let cap = self.capability(self.intrinsic("Promise")?)?;
        let promise = cap.promise.clone();
        let records = match this.key().and_then(|k| self.object_mut(k)) {
            Ok(JsObject {
                kind: ObjectKind::AsyncDisposableStack(state),
                ..
            }) => state.take().unwrap_or_default(),
            _ => {
                return self.complete_capability(
                    &cap,
                    Err(Fault::Native(
                        NativeError::Type,
                        "Invalid AsyncDisposableStack receiver",
                    )),
                );
            }
        };
        self.resume_disposal(
            Pending {
                realm: self.heap.realm,
                disposal: Disposal::new(records, Ok(V::Undefined)),
                cap,
            },
            None,
        )?;
        Ok(promise)
    }

    pub(super) fn resume_disposal(
        &mut self,
        mut pending: Pending,
        result: Option<Outcome>,
    ) -> Js<()> {
        let resumed = result.map(|o| {
            if o.rejected {
                Err(Fault::Throw(o.value))
            } else {
                Ok(o.value)
            }
        });
        if let Some(p) = self.advance_disposal(&mut pending.disposal, resumed)? {
            return self.attach_reaction(p, Reaction::Dispose(Box::new(pending)));
        }
        self.complete_capability(&pending.cap, pending.disposal.result)?;
        Ok(())
    }
}

//! Promise capabilities and FIFO jobs belong to one agent. Jobs retain their
//! callable, arguments and result capability even if the script drops them.
use super::*;
mod combine;
mod disposal;
mod from_async;
mod iteration;
mod requests;
use builtin::arg;
pub(super) use requests::AsyncGenerator;
use std::{
    cell::{Cell as Flag, RefCell},
    collections::VecDeque,
};

fn invalid() -> Fault {
    Fault::Native(NativeError::Type, "Invalid Promise constructor or receiver")
}

#[derive(Debug, Default)]
pub(super) struct State {
    result: Option<Outcome>,
    reactions: Vec<Reaction>,
    handled: bool,
    reported: bool,
}

#[derive(Clone, Debug)]
struct Outcome {
    rejected: bool,
    value: V,
}
#[derive(Debug)]
struct Capability {
    promise: V,
    resolve: V,
    reject: V,
}
#[derive(Debug)]
enum Reaction {
    Dispose(Box<disposal::Pending>),
    Array(Box<from_async::CopyState>),
    Generator(Key, bool),
    Resume(Box<Continuation>),
    Then {
        fulfilled: V,
        rejected: V,
        cap: Box<Capability>,
    },
}

struct Continuation {
    frames: Vec<Frame>,
    cap: Capability,
    expression: bool,
    realm: usize,
}

impl std::fmt::Debug for Continuation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Continuation")
            .field("depth", &self.frames.len())
            .finish_non_exhaustive()
    }
}
#[derive(Debug)]
pub(super) enum Function {
    Resolver {
        target: Key,
        used: Rc<Flag<bool>>,
        reject: bool,
    },
    UnwrapIterator(bool),
    CloseIterator(V),
    Element(combine::Element),
    Executor(RefCell<(V, V)>),
    Finally {
        callback: V,
        constructor: Key,
        rejected: bool,
    },
    Restore {
        value: V,
        rejected: bool,
    },
}

enum Job {
    Thenable { target: Key, object: Key, then: V },
    Reaction(Reaction, Outcome),
}

#[derive(Default)]
pub(super) struct Queue {
    ready: VecDeque<Job>,
    waiting: Vec<(std::sync::Arc<views::Waiter>, Key)>,
    // Only hold newly rejected promises until the checkpoint. A late
    // handler uses the reported bit, without a permanent rejection root.
    rejected: Vec<Key>,
}
impl Queue {
    #[cfg(any(test, feature = "test262-agents"))]
    pub(super) fn waiting(&self) -> bool {
        !self.waiting.is_empty()
    }
    pub(super) fn len(&self) -> usize {
        self.ready.len()
    }
}
impl Trace for Queue {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        for (_, target) in &self.waiting {
            visit(*target);
        }
        for job in &self.ready {
            job.trace(visit)
        }
        for key in &self.rejected {
            visit(*key)
        }
    }
}
impl Trace for State {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        if let Some(result) = &self.result {
            result.value.trace(visit);
        }
        for r in &self.reactions {
            r.trace(visit)
        }
    }
}
impl Trace for Reaction {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        match self {
            Self::Then {
                fulfilled,
                rejected,
                cap,
            } => {
                fulfilled.trace(visit);
                rejected.trace(visit);
                cap.trace(visit);
            }
            Self::Dispose(pending) => pending.trace(visit),
            Self::Array(copy) => copy.trace(visit),
            Self::Generator(key, _) => visit(*key),
            Self::Resume(c) => {
                c.cap.trace(visit);
                for frame in &c.frames {
                    frame.trace(visit);
                }
            }
        }
    }
}
impl Trace for Capability {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        self.promise.trace(visit);
        self.resolve.trace(visit);
        self.reject.trace(visit);
    }
}
impl Trace for Function {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        match self {
            Self::Resolver { target, .. } => visit(*target),
            Self::UnwrapIterator(_) => (),
            Self::CloseIterator(iter) => iter.trace(visit),
            Self::Element(element) => element.trace(visit),
            Self::Executor(slot) => {
                let (a, b) = &*slot.borrow();
                a.trace(visit);
                b.trace(visit);
            }
            Self::Finally {
                callback,
                constructor,
                ..
            } => {
                callback.trace(visit);
                visit(*constructor)
            }
            Self::Restore { value, .. } => value.trace(visit),
        }
    }
}
impl Trace for Job {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        match self {
            Self::Thenable {
                target,
                object,
                then,
            } => {
                visit(*target);
                visit(*object);
                then.trace(visit);
            }
            Self::Reaction(r, o) => {
                r.trace(visit);
                o.value.trace(visit);
            }
        }
    }
}

impl Runtime {
    fn promise_function(&mut self, f: Function, length: usize) -> Js<V> {
        let k = self.alloc(Cell::Object(JsObject::new(
            Some(self.intrinsic("Function.prototype")?),
            ObjectKind::PromiseFunction(Rc::new(f)),
        )))?;
        self.temporary.push(k);
        self.function_metadata(k, length as f64, V::text(""))?;
        Ok(V::Object(k))
    }

    fn resolving_pair(&mut self, target: Key) -> Js<[V; 2]> {
        let used = Rc::new(Flag::new(false));
        Ok([
            self.promise_function(
                Function::Resolver {
                    target,
                    used: used.clone(),
                    reject: false,
                },
                1,
            )?,
            self.promise_function(
                Function::Resolver {
                    target,
                    used,
                    reject: true,
                },
                1,
            )?,
        ])
    }
    fn is_promise(&self, key: Key) -> bool {
        matches!(
            self.object(key).map(|o| &o.kind),
            Ok(ObjectKind::Promise(_))
        )
    }
    fn promise_state(&mut self, key: Key) -> Js<&mut State> {
        match &mut self.object_mut(key)?.kind {
            ObjectKind::Promise(p) => Ok(p),
            _ => Err(invalid()),
        }
    }

    fn capability(&mut self, ctor: Key) -> Js<Capability> {
        if !self.constructor(ctor) {
            return Err(invalid());
        }
        let executor = self.promise_function(
            Function::Executor(RefCell::new((V::Undefined, V::Undefined))),
            2,
        )?;
        let promise = self.invoke(
            V::Object(ctor),
            V::Undefined,
            std::slice::from_ref(&executor),
            true,
        )?;
        let ObjectKind::PromiseFunction(f) = &self.object(executor.key()?)?.kind else {
            return Err(Fault::Internal);
        };
        let Function::Executor(slot) = &**f else {
            return Err(Fault::Internal);
        };
        let (resolve, reject) = slot.borrow().clone();
        if !self.callable(&resolve) || !self.callable(&reject) {
            return Err(invalid());
        }
        let cap = Capability {
            promise,
            resolve,
            reject,
        };
        cap.trace(&mut |k| self.temporary.push(k));
        Ok(cap)
    }
    fn promise_reason(&mut self, error: Fault) -> Js<V> {
        match error {
            Fault::Throw(reason) => Ok(reason),
            Fault::Native(kind, message) => self.native_error(kind, message),
            other => Err(other),
        }
    }
    fn complete_capability(&mut self, cap: &Capability, result: Js<V>) -> Js<V> {
        let (func, value) = match result {
            Ok(v) => (&cap.resolve, v),
            Err(e) => (&cap.reject, self.promise_reason(e)?),
        };
        self.invoke(func.clone(), V::Undefined, &[value], false)?;
        Ok(cap.promise.clone())
    }
    fn settle_promise(&mut self, target: Key, value: V, rejected: bool) -> Js<()> {
        let state = self.promise_state(target)?;
        if state.result.is_some() {
            return Ok(());
        }
        let result = Outcome { value, rejected };
        state.result = Some(result.clone());
        let report = rejected && !state.handled;
        let reactions = std::mem::take(&mut state.reactions);
        if report {
            self.jobs.rejected.push(target);
        }
        for r in reactions {
            self.jobs.ready.push_back(Job::Reaction(r, result.clone()));
        }
        Ok(())
    }

    fn resolve_target(&mut self, target: Key, value: V) -> Js<()> {
        if value == V::Object(target) {
            let reason =
                self.native_error(NativeError::Type, "Promise cannot resolve to itself")?;
            return self.settle_promise(target, reason, true);
        }
        if let V::Object(object) = value {
            let then = match self.get(object, "then") {
                Ok(v) => v,
                Err(e) => {
                    let reason = self.promise_reason(e)?;
                    return self.settle_promise(target, reason, true);
                }
            };
            if self.callable(&then) {
                self.charge_slot("")?;
                self.jobs.ready.push_back(Job::Thenable {
                    target,
                    object,
                    then,
                });
                return Ok(());
            }
        }
        self.settle_promise(target, value, false)
    }
    fn run_executor(&mut self, target: Key, executor: V, this: V) -> Js<()> {
        let pair = self.resolving_pair(target)?;
        if let Err(e) = self.invoke(executor, this, &pair, false) {
            let reason = self.promise_reason(e)?;
            self.invoke(pair[1].clone(), V::Undefined, &[reason], false)?;
        }
        Ok(())
    }

    fn promise_species(&mut self, target: Key) -> Js<Key> {
        let ctor = self.get(target, "constructor")?;
        if ctor == V::Undefined {
            return self.intrinsic("Promise");
        }
        let c = ctor.key()?;
        self.temporary.push(c);
        let species = self.get(c, &self.symbols.well_known("species")?.symbol_name())?;
        if species.nullish() {
            return self.intrinsic("Promise");
        }
        let k = species.key()?;
        if !self.constructor(k) {
            return Err(invalid());
        }
        self.temporary.push(k);
        Ok(k)
    }
    pub(super) fn promise_resolve(&mut self, ctor: Key, value: V) -> Js<V> {
        if let V::Object(p) = value
            && self.is_promise(p)
            && self.get(p, "constructor")? == V::Object(ctor)
        {
            return Ok(value);
        }
        let cap = self.capability(ctor)?;
        self.complete_capability(&cap, Ok(value))
    }
    fn attach_reaction(&mut self, target: Key, reaction: Reaction) -> Js<()> {
        self.charge_slot("")?;
        let state = self.promise_state(target)?;
        let late = state.reported && !state.handled;
        state.handled = true;
        if let Some(result) = state.result.clone() {
            self.jobs.ready.push_back(Job::Reaction(reaction, result));
        } else {
            state.reactions.push(reaction);
        }
        if late {
            self.stats.handled_late += 1;
        }
        Ok(())
    }
}

impl Runtime {
    fn invoke_then(&mut self, target: Key, handlers: &[V]) -> Js<V> {
        let then = self.get(target, "then")?;
        self.invoke(then, V::Object(target), handlers, false)
    }
    pub(super) fn promise_call(&mut self, func: Rc<Function>, args: &[V]) -> Js<V> {
        let value = arg(args, 0);
        match &*func {
            Function::Resolver {
                target,
                used,
                reject,
            } => {
                if !used.replace(true) {
                    if *reject {
                        self.settle_promise(*target, value, true)?
                    } else {
                        self.resolve_target(*target, value)?
                    }
                }
            }
            Function::UnwrapIterator(done) => return self.iter_result(value, *done),
            Function::CloseIterator(iter) => {
                self.close_after_rejection(iter.clone())?;
                return Err(Fault::Throw(value));
            }
            Function::Element(element) => return self.resolve_element(element, value),
            Function::Executor(slot) => {
                let mut pair = slot.borrow_mut();
                if pair.0 != V::Undefined || pair.1 != V::Undefined {
                    return Err(invalid());
                }
                *pair = (value, arg(args, 1));
            }
            Function::Restore { value, rejected } => {
                return if *rejected {
                    Err(Fault::Throw(value.clone()))
                } else {
                    Ok(value.clone())
                };
            }
            Function::Finally {
                callback,
                constructor,
                rejected,
            } => {
                let result = self.invoke(callback.clone(), V::Undefined, &[], false)?;
                let promise = self.promise_resolve(*constructor, result)?.key()?;
                self.temporary.push(promise);
                let restore = self.promise_function(
                    Function::Restore {
                        value,
                        rejected: *rejected,
                    },
                    0,
                )?;
                return self.invoke_then(promise, &[restore]);
            }
        }
        Ok(V::Undefined)
    }

    pub(super) fn promise_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        let first = arg(args, 0);
        match id {
            "Promise" => {
                let new = new.ok_or_else(invalid)?;
                if !self.callable(&first) {
                    return Err(invalid());
                }
                let proto = self.constructor_prototype(new, "Promise")?;
                let target = self.alloc(Cell::Object(JsObject::new(
                    Some(proto),
                    ObjectKind::Promise(Box::default()),
                )))?;
                self.temporary.push(target);
                self.run_executor(target, first, V::Undefined)?;
                Ok(V::Object(target))
            }
            "Promise.species" => Ok(this),
            "Promise.prototype.then" => {
                let target = this.key()?;
                if !self.is_promise(target) {
                    return Err(invalid());
                }
                let ctor = self.promise_species(target)?;
                let cap = self.capability(ctor)?;
                let promise = cap.promise.clone();
                self.attach_reaction(
                    target,
                    Reaction::Then {
                        fulfilled: first,
                        rejected: arg(args, 1),
                        cap: Box::new(cap),
                    },
                )?;
                Ok(promise)
            }
            "Promise.prototype.catch" => {
                let boxed = self.box_value(this.clone())?;
                let then = self.get_with_receiver(boxed, "then", this.clone())?;
                self.invoke(then, this, &[V::Undefined, first], false)
            }
            "Promise.prototype.finally" => {
                let target = this.key()?;
                let constructor = self.promise_species(target)?;
                let mut handlers = [first.clone(), first.clone()];
                if self.callable(&first) {
                    for (index, handler) in handlers.iter_mut().enumerate() {
                        *handler = self.promise_function(
                            Function::Finally {
                                constructor,
                                callback: first.clone(),
                                rejected: index == 1,
                            },
                            1,
                        )?;
                    }
                }
                self.invoke_then(target, &handlers)
            }
            "Promise.all"
            | "Promise.any"
            | "Promise.allSettled"
            | "Promise.race"
            | "Promise.allKeyed"
            | "Promise.allSettledKeyed" => self.combine(id, this.key()?, first),
            "Promise.resolve" => self.promise_resolve(this.key()?, first),
            "Promise.reject" => {
                let cap = self.capability(this.key()?)?;
                self.complete_capability(&cap, Err(Fault::Throw(first)))
            }
            "Promise.try" => {
                let ctor = this.key()?;
                let result = self.invoke(
                    first,
                    V::Undefined,
                    args.get(1..).unwrap_or_default(),
                    false,
                );
                match result {
                    Ok(value) => self.promise_resolve(ctor, value),
                    Err(e) => {
                        let reason = self.promise_reason(e)?;
                        reason.trace(&mut |key| self.temporary.push(key));
                        let cap = self.capability(ctor)?;
                        self.complete_capability(&cap, Err(Fault::Throw(reason)))
                    }
                }
            }
            "Promise.withResolvers" => {
                let cap = self.capability(this.key()?)?;
                let obj = self.ordinary(Some(self.intrinsic("Object.prototype")?))?;
                self.property(obj, "promise".into(), cap.promise)?;
                self.property(obj, "resolve".into(), cap.resolve)?;
                self.property(obj, "reject".into(), cap.reject)?;
                Ok(V::Object(obj))
            }
            _ => Err(Fault::Internal),
        }
    }

    fn run_job(&mut self, job: Job) -> Js<()> {
        match job {
            Job::Thenable {
                target,
                object,
                then,
            } => {
                let realm = match self.function_realm(then.key()?) {
                    Ok(id) => id,
                    Err(Fault::Native(..) | Fault::Throw(_)) => self.heap.realm,
                    Err(e) => return Err(e),
                };
                self.in_realm(realm, |rt| rt.run_executor(target, then, V::Object(object)))
            }
            Job::Reaction(Reaction::Dispose(pending), outcome) => self
                .in_realm(pending.realm, |rt| {
                    rt.resume_disposal(*pending, Some(outcome))
                }),
            Job::Reaction(Reaction::Array(copy), outcome) => {
                self.in_realm(copy.realm, |rt| rt.resume_copy(*copy, Some(outcome)))
            }
            Job::Reaction(Reaction::Generator(key, returning), outcome) => {
                let input = if outcome.rejected {
                    Err(Fault::Throw(outcome.value))
                } else if returning {
                    Err(Fault::Return(outcome.value))
                } else {
                    Ok(outcome.value)
                };
                let owner = self.heap.realm_of(key).ok_or(Fault::Internal)?;
                self.in_realm(owner, |rt| rt.drive_generator(key, Some(input)))
            }
            Job::Reaction(Reaction::Resume(mut c), outcome) => {
                c.frames.last_mut().ok_or(Fault::Internal)?.incoming = Some(if outcome.rejected {
                    Err(Fault::Throw(outcome.value))
                } else {
                    Ok(outcome.value)
                });
                self.in_realm(c.realm, |rt| rt.resume_async(*c)).map(|_| ())
            }
            Job::Reaction(
                Reaction::Then {
                    fulfilled,
                    rejected,
                    cap,
                },
                outcome,
            ) => {
                let handler = if outcome.rejected {
                    rejected
                } else {
                    fulfilled
                };
                let result = if self.callable(&handler) {
                    self.invoke(handler, V::Undefined, &[outcome.value], false)
                } else if outcome.rejected {
                    Err(Fault::Throw(outcome.value))
                } else {
                    Ok(outcome.value)
                };
                self.complete_capability(&cap, result)?;
                Ok(())
            }
        }
    }
    pub(super) fn wait_promise(&mut self, waiter: std::sync::Arc<views::Waiter>) -> Js<V> {
        self.charge_slot("")?;
        let proto = self.intrinsic("Promise.prototype")?;
        let key = self.alloc(Cell::Object(JsObject::new(
            Some(proto),
            ObjectKind::Promise(Box::default()),
        )))?;
        self.jobs.waiting.push((waiter, key));
        Ok(V::Object(key))
    }

    pub(super) fn poll_waiters(&mut self) -> Js<()> {
        let mut ready = Vec::new();
        self.jobs.waiting.retain(|(waiter, key)| {
            if let Some((time, status)) = waiter.result() {
                ready.push((time, status, *key));
                false
            } else {
                true
            }
        });
        ready.sort_by_key(|entry| entry.0);
        for (_, status, key) in ready {
            self.settle_promise(key, V::text(status), false)?;
        }
        Ok(())
    }

    pub(super) fn drain_jobs(&mut self, first_error: &mut Option<Exception>) -> Js<()> {
        // Keep WeakRef targets across the script and every reaction it
        // enqueues. Releasing them between jobs makes a collection visible
        // to a later reaction in the same microtask checkpoint.
        let outcome = self.run_queued_jobs(first_error);
        if !self.kept.is_empty() {
            self.kept.clear();
            self.collect(&[]);
        }
        outcome
    }

    fn run_queued_jobs(&mut self, first_error: &mut Option<Exception>) -> Js<()> {
        loop {
            self.poll_waiters()?;
            if self.jobs.ready.is_empty() {
                break;
            }
            self.tick()?;
            if self.limits.stress_gc || self.heap.len() >= self.next_collection {
                self.collect(&[]);
            }
            let job = self.jobs.ready.pop_front().ok_or(Fault::Internal)?;
            job.trace(&mut |k| self.temporary.push(k));
            self.stats.jobs_run += 1;
            let outcome = self.run_job(job);
            self.temporary.clear();
            if let Err(error) = outcome {
                if error.fatal() {
                    return Err(error);
                }
                // Handler throws normally reject the derived promise. A
                // custom capability can itself throw while resolving or
                // rejecting it. Report that error after the queue drains.
                first_error.get_or_insert_with(|| error.exception());
            }
        }
        for key in std::mem::take(&mut self.jobs.rejected) {
            let state = self.promise_state(key)?;
            if !state.handled {
                state.reported = true;
                self.stats.unhandled_rejections += 1;
            }
        }
        Ok(())
    }
}

impl Runtime {
    pub(super) fn await_value(&mut self, value: V) -> Js<Move> {
        // Resolve while the await expression can still catch an abrupt
        // constructor lookup. Resume through the internal reaction list.
        let promise = self.promise_resolve(self.intrinsic("Promise")?, value)?;
        Ok(Move::Await(promise.key()?))
    }

    pub(super) fn call_async(&mut self, key: Key, receiver: V, args: &[V]) -> Js<V> {
        let cap = self.capability(self.intrinsic("Promise")?)?;
        let (frame, expression) = match self.function_frame(key, receiver, args, None) {
            Ok(pair) => pair,
            Err(error) => return self.complete_capability(&cap, Err(error)),
        };
        self.resume_async(Continuation {
            frames: vec![frame],
            cap,
            expression,
            realm: self.heap.realm,
        })
    }

    fn resume_async(&mut self, mut c: Continuation) -> Js<V> {
        let out = self.dispatch_suspended(&mut c.frames);
        if let Ok(Move::Await(target)) = out {
            let promise = c.cap.promise.clone();
            self.attach_reaction(target, Reaction::Resume(Box::new(c)))?;
            return Ok(promise);
        }

        let result = match out {
            Ok(Move::Done(v)) => Ok(v),
            Err(error) => Err(error),
            _ => return Err(Fault::Internal),
        };
        let result = self.finish_call(result, c.expression, false, &V::Undefined);
        self.complete_capability(&c.cap, result)
    }
}

impl Runtime {
    fn dispatch_suspended(&mut self, frames: &mut Vec<Frame>) -> Js<Move> {
        let base = self.frames.len();
        let prior = self.active_operands;
        let calls = self.calls;
        let operands = frames.iter().map(|f| f.stack.len()).sum::<usize>();
        if frames.len() > self.limits.frames.saturating_sub(base)
            || operands > self.limits.operands.saturating_sub(prior)
            || calls >= self.limits.calls
        {
            return Err(Fault::Limit("async stack"));
        }
        self.frames.append(frames);
        self.active_operands += operands;
        self.calls += 1;
        let out = self.dispatch(base);
        self.calls = calls;
        self.active_operands = prior;

        if matches!(out, Ok(Move::Await(_) | Move::Suspend(_))) {
            *frames = self.frames.split_off(base);
        } else {
            self.frames.truncate(base);
        }
        out
    }
}

//! Async generator methods queue requests even when the generator is
//! executing. The front request stays live until a yield or completion.
use super::*;
use generator::State as Execution;

#[derive(Debug)]
pub(in super::super) struct AsyncGenerator {
    execution: Execution,
    requests: VecDeque<Request>,
    busy: bool,
}

#[derive(Debug)]
struct Request {
    input: Js<V>,
    cap: Capability,
}

impl AsyncGenerator {
    pub(in super::super) fn new(execution: Execution) -> Self {
        Self {
            execution,
            requests: VecDeque::new(),
            busy: false,
        }
    }
}
impl Trace for AsyncGenerator {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        self.execution.trace(visit);
        for request in &self.requests {
            request.cap.trace(visit);
            if let Ok(value) | Err(Fault::Return(value) | Fault::Throw(value)) = &request.input {
                value.trace(visit);
            }
        }
    }
}

impl Runtime {
    pub(in super::super) fn in_async_generator(&self) -> bool {
        self.frames
            .iter()
            .rev()
            .find_map(|f| f.callee)
            .is_some_and(|k| {
                matches!(
                    self.object(k).map(|o| &o.kind),
                    Ok(ObjectKind::GeneratorFunction { asynchronous: true })
                )
            })
    }

    fn async_state(&mut self, key: Key) -> Js<&mut AsyncGenerator> {
        match &mut self.object_mut(key)?.kind {
            ObjectKind::AsyncGenerator(state) => Ok(state),
            _ => Err(Fault::Native(
                NativeError::Type,
                "Invalid async generator receiver",
            )),
        }
    }

    pub(in super::super) fn async_request(&mut self, this: V, method: &str, value: V) -> Js<V> {
        let cap = self.capability(self.intrinsic("Promise")?)?;
        let key = match this
            .key()
            .and_then(|key| self.async_state(key).map(|_| key))
        {
            Ok(key) => key,
            Err(e) => return self.complete_capability(&cap, Err(e)),
        };
        let input = match method {
            "throw" => Err(Fault::Throw(value)),
            "return" => Err(Fault::Return(value)),
            _ => Ok(value),
        };
        let promise = cap.promise.clone();
        self.charge_slot("")?;
        let state = self.async_state(key)?;
        state.requests.push_back(Request { input, cap });
        if !state.busy {
            state.busy = true;
            let owner = self.heap.realm_of(key).ok_or(Fault::Internal)?;
            self.in_realm(owner, |rt| rt.drive_generator(key, None))?;
        }
        Ok(promise)
    }

    pub(super) fn drive_generator(&mut self, key: Key, mut resume: Option<Js<V>>) -> Js<()> {
        loop {
            self.tick()?;
            let state = self.async_state(key)?;
            let Some(front) = state.requests.front_mut() else {
                state.busy = false;
                return Ok(());
            };
            let input = if let Some(result) = resume.take() {
                result
            } else {
                let request = std::mem::replace(&mut front.input, Ok(V::Undefined));
                if let Err(Fault::Return(value)) = request {
                    if matches!(state.execution, Execution::Suspended { started: false, .. }) {
                        state.execution = Execution::Completed;
                    }
                    match self.await_value(value) {
                        Ok(Move::Await(p)) => {
                            return self.attach_reaction(p, Reaction::Generator(key, true));
                        }
                        Err(error) => Err(error),
                        _ => return Err(Fault::Internal),
                    }
                } else {
                    request
                }
            };
            let execution =
                std::mem::replace(&mut self.async_state(key)?.execution, Execution::Executing);
            let result = match execution {
                Execution::Executing => return Err(Fault::Internal),
                Execution::Suspended {
                    started,
                    mut frames,
                } if started || input.is_ok() => {
                    if started {
                        frames.last_mut().ok_or(Fault::Internal)?.incoming = Some(input);
                    }
                    let step = self.dispatch_suspended(&mut frames);
                    match step {
                        Ok(Move::Await(p)) => {
                            self.async_state(key)?.execution = Execution::Suspended {
                                started: true,
                                frames,
                            };
                            return self.attach_reaction(p, Reaction::Generator(key, false));
                        }
                        Ok(Move::Suspend(result)) => {
                            self.async_state(key)?.execution = Execution::Suspended {
                                started: true,
                                frames,
                            };
                            Ok(result)
                        }
                        outcome => {
                            self.async_state(key)?.execution = Execution::Completed;
                            match outcome {
                                Ok(Move::Done(_)) => self.iter_result(V::Undefined, true),
                                Err(Fault::Return(v)) => self.iter_result(v, true),
                                Err(error) => Err(error),
                                _ => return Err(Fault::Internal),
                            }
                        }
                    }
                }
                _ => {
                    self.async_state(key)?.execution = Execution::Completed;
                    match input {
                        Ok(_) => self.iter_result(V::Undefined, true),
                        Err(Fault::Return(v)) => self.iter_result(v, true),
                        Err(e) => Err(e),
                    }
                }
            };
            let request = self
                .async_state(key)?
                .requests
                .pop_front()
                .ok_or(Fault::Internal)?;
            self.complete_capability(&request.cap, result)?;
        }
    }
}

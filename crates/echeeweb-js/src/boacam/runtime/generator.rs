//! A generator owns its suspended bytecode frames. Move them
//! into the active VM for each resume so ordinary exception and finally
//! handling also applies to throw() and return().
use super::*;

pub(super) enum State {
    Suspended { started: bool, frames: Vec<Frame> },
    Executing,
    Completed,
}
impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Suspended { frames, .. } => {
                f.debug_tuple("Suspended").field(&frames.len()).finish()
            }
            Self::Executing => f.write_str("Executing"),
            Self::Completed => f.write_str("Completed"),
        }
    }
}
impl Trace for State {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        if let Self::Suspended { frames, .. } = self {
            for frame in frames {
                frame.trace(visit);
            }
        }
    }
}
fn invalid() -> Fault {
    Fault::Native(NativeError::Type, "Invalid generator state or receiver")
}

impl Runtime {
    pub(super) fn create_generator(
        &mut self,
        func: Key,
        frame: Frame,
        asynchronous: bool,
    ) -> Js<V> {
        let proto = self.constructor_prototype(
            func,
            if asynchronous {
                "AsyncGenerator"
            } else {
                "Generator"
            },
        )?;
        let state = State::Suspended {
            started: false,
            frames: vec![frame],
        };
        // Keep the brands separate. Synchronous next, throw and return
        // must never enter a frame that requires promise jobs.
        let kind = if asynchronous {
            ObjectKind::AsyncGenerator(Box::new(promise::AsyncGenerator::new(state)))
        } else {
            ObjectKind::Generator(state)
        };
        Ok(V::Object(
            self.alloc(Cell::Object(JsObject::new(Some(proto), kind)))?,
        ))
    }
    fn generator_state(&mut self, k: Key) -> Js<&mut State> {
        let ObjectKind::Generator(state) = &mut self.object_mut(k)?.kind else {
            return Err(invalid());
        };
        Ok(state)
    }
    pub(super) fn resume_generator(&mut self, k: Key, method: &str, value: V) -> Js<V> {
        let state = std::mem::replace(self.generator_state(k)?, State::Executing);
        let (started, mut frames) = match state {
            State::Executing => return Err(invalid()),
            State::Suspended { started, frames } if started || method == "next" => {
                (started, frames)
            }
            _ => {
                *self.generator_state(k)? = State::Completed;
                return match method {
                    "throw" => Err(Fault::Throw(value)),
                    "return" => self.iter_result(value, true),
                    _ => self.iter_result(V::Undefined, true),
                };
            }
        };
        if started {
            frames.last_mut().ok_or(Fault::Internal)?.incoming = Some(match method {
                "throw" => Err(Fault::Throw(value)),
                "return" => Err(Fault::Return(value)),
                _ => Ok(value),
            });
        }
        let base = self.frames.len();
        let prior = self.active_operands;
        let prior_calls = self.calls;
        let count = frames.iter().map(|f| f.stack.len()).sum::<usize>();
        if frames.len() > self.limits.frames.saturating_sub(base)
            || count > self.limits.operands.saturating_sub(prior)
            || prior_calls >= self.limits.calls
        {
            *self.generator_state(k)? = State::Completed;
            return Err(Fault::Limit("generator stack"));
        }
        // Yield creates its result in the suspended execution context.
        // The borrowed resume method creates the final result in its own realm.
        let owner = self.heap.realm_of(k).ok_or(Fault::Internal)?;
        let out = self.in_realm(owner, |rt| {
            rt.frames.append(&mut frames);
            rt.active_operands += count;
            rt.calls += 1;
            rt.dispatch(base)
        });
        self.calls = prior_calls;
        self.active_operands = prior;
        if let Ok(Move::Suspend(result)) = out {
            let frames = self.frames.split_off(base);
            *self.generator_state(k)? = State::Suspended {
                started: true,
                frames,
            };
            return Ok(result);
        }
        self.frames.truncate(base);
        *self.generator_state(k)? = State::Completed;
        match out {
            Err(Fault::Return(v)) => self.iter_result(v, true),
            Ok(Move::Done(_)) => self.iter_result(V::Undefined, true),
            Err(e) => Err(e),
            _ => Err(Fault::Internal),
        }
    }

    pub(super) fn yield_expression(&mut self, f: &mut Frame, delegate: bool, n: usize) -> Js<Move> {
        if f.phase == 0 && n > 0 {
            return f.eval(0, 1);
        }
        let input = if f.phase < 2 {
            let value = if n == 0 {
                V::Undefined
            } else {
                self.read(f.take()?)?
            };
            f.phase = 2;
            if !delegate {
                if self.in_async_generator() {
                    return self.await_value(value);
                }
                return Ok(Move::Suspend(self.iter_result(value, false)?));
            }
            let (iterator, next) = if self.in_async_generator() {
                self.async_iterator(value)?
            } else {
                self.iterator(value)?
            };
            f.stack.push(iterator);
            f.stack.push(next);
            Ok(V::Undefined)
        } else if !delegate && f.phase == 2 && self.in_async_generator() {
            f.phase = 3;
            let value = f.take()?;
            return Ok(Move::Suspend(self.iter_result(value, false)?));
        } else if delegate && matches!(f.phase, 4 | 5) {
            let result = f.take()?.key()?;
            let done = self.get(result, "done")?.truth();
            let value = self.get(result, "value")?;
            if !done {
                f.phase = 2;
                return Ok(Move::Suspend(self.iter_result(value, false)?));
            }
            return if f.phase == 5 {
                Err(Fault::Return(value))
            } else {
                f.result(value)
            };
        } else if delegate && f.phase == 7 {
            return Err(Fault::Return(f.take()?));
        } else if delegate && f.phase == 6 {
            f.take()?.key()?;
            return Err(Fault::Native(
                NativeError::Type,
                "Iterator has no throw method",
            ));
        } else if delegate {
            f.take()
        } else {
            let value = f.take()?;
            return f.result(value);
        };
        // Delegation forwards each resume to the inner iterator. It can
        // yield from a finally block even while processing a return.
        let [iterator, next] = f.stack.as_slice() else {
            return Err(Fault::Internal);
        };
        let returning = matches!(input, Err(Fault::Return(_)));
        let (method, value) = match input {
            Ok(v) => (next.clone(), v),
            Err(Fault::Return(v)) => {
                let method = self.get(iterator.key()?, "return")?;
                if method.nullish() {
                    // An async yield* with no return method awaits the
                    // received value again after the return lookup.
                    if self.in_async_generator() {
                        f.phase = 7;
                        return self.await_value(v);
                    }
                    return Err(Fault::Return(v));
                }
                (method, v)
            }
            Err(Fault::Throw(v)) => {
                let method = self.get(iterator.key()?, "throw")?;
                if method.nullish() {
                    if self.in_async_generator() {
                        let close = self.get(iterator.key()?, "return")?;
                        if !close.nullish() {
                            let result = self.invoke(close, iterator.clone(), &[], false)?;
                            f.phase = 6;
                            return self.await_value(result);
                        }
                    } else {
                        self.close_iterator(&(iterator.clone(), next.clone()))?;
                    }
                    return Err(Fault::Native(
                        NativeError::Type,
                        "Iterator has no throw method",
                    ));
                }
                (method, v)
            }
            Err(e) => return Err(e),
        };
        let result = self.invoke(method, iterator.clone(), &[value], false)?;
        if self.in_async_generator() {
            f.phase = if returning { 5 } else { 4 };
            return self.await_value(result);
        }
        let key = result.key()?;
        if !self.get(key, "done")?.truth() {
            return Ok(Move::Suspend(result));
        }
        let end = self.get(key, "value")?;
        if returning {
            Err(Fault::Return(end))
        } else {
            f.result(end)
        }
    }
}

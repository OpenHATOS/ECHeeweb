//! A helper owns its suspended iterators. Detach and root them while
//! running script so a recursive next or return observes the running state.
use super::*;
use std::collections::VecDeque;

mod zip;
type Record = (V, V);

#[derive(Debug)]
pub(in super::super) enum HelperState {
    Suspended(Box<Helper>),
    Running,
    Done,
}
#[derive(Debug)]
pub(in super::super) struct Helper {
    source: Option<Record>,
    op: Op,
    index: usize,
    started: bool,
}
#[derive(Debug)]
enum Op {
    Zip(zip::Zip),
    Map(V),
    Filter(V),
    FlatMap(V, Option<Record>),
    Take(f64),
    Drop(f64),
    Batch {
        size: usize,
        rolling: bool,
        partial: bool,
        items: VecDeque<V>,
    },
    Concat(VecDeque<Record>),
}
fn trace_pair(pair: &Record, visit: &mut dyn FnMut(Key)) {
    pair.0.trace(visit);
    pair.1.trace(visit);
}
impl Trace for HelperState {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        if let Self::Suspended(h) = self {
            h.trace(visit)
        }
    }
}
impl Trace for Helper {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        if let Some(r) = &self.source {
            trace_pair(r, visit)
        }
        match &self.op {
            Op::Zip(z) => z.trace(visit),
            Op::Map(f) | Op::Filter(f) => f.trace(visit),
            Op::FlatMap(f, inner) => {
                f.trace(visit);
                if let Some(r) = inner {
                    trace_pair(r, visit)
                }
            }
            Op::Batch { items, .. } => items.iter().for_each(|v| v.trace(visit)),
            Op::Concat(queue) => queue.iter().for_each(|r| trace_pair(r, visit)),
            Op::Take(_) | Op::Drop(_) => {}
        }
    }
}

impl Runtime {
    fn suspend(&mut self, source: Option<Record>, op: Op) -> Js<V> {
        let helper = Helper {
            source,
            op,
            index: 0,
            started: false,
        };
        let proto = self.intrinsic("IteratorHelper.prototype")?;
        let obj = JsObject::new(
            Some(proto),
            ObjectKind::Helper(HelperState::Suspended(Box::new(helper))),
        );
        Ok(V::Object(self.alloc(Cell::Object(obj))?))
    }

    pub(super) fn concat_helper(&mut self, args: &[V]) -> Js<V> {
        let mut queue = VecDeque::new();
        let name = self.symbols.well_known("iterator")?.symbol_name();
        for v in args {
            let method = self.get(v.key()?, &name)?;
            if !self.callable(&method) {
                return Err(invalid());
            }
            method.trace(&mut |k| self.temporary.push(k));
            self.charge_slot("")?;
            queue.push_back((v.clone(), method));
        }
        self.suspend(None, Op::Concat(queue))
    }
    fn operation(&mut self, id: &str, args: &[V]) -> Js<Op> {
        let v = arg(args, 0);
        let range = Fault::Native(NativeError::Range, "Invalid iterator limit or size");
        match id {
            "Iterator.prototype.take" | "Iterator.prototype.drop" => {
                let n = self.primitive(v, "number")?.number()?.trunc();
                if n != f64::INFINITY && !(0.0..=9007199254740991.).contains(&n) {
                    return Err(range);
                }
                Ok(if id.ends_with(".take") {
                    Op::Take(n)
                } else {
                    Op::Drop(n)
                })
            }
            "Iterator.prototype.chunks" | "Iterator.prototype.windows" => {
                let V::Number(n) = v else {
                    return Err(invalid());
                };
                if n.fract() != 0. {
                    return Err(invalid());
                }
                if !(1.0..=u32::MAX as f64).contains(&n) {
                    return Err(range);
                }
                let rolling = id.ends_with(".windows");
                let undersized = arg(args, 1);
                let partial = if !rolling || undersized == V::text("allow-partial") {
                    true
                } else if undersized == V::Undefined || undersized == V::text("only-full") {
                    false
                } else {
                    return Err(invalid());
                };
                Ok(Op::Batch {
                    size: n as usize,
                    rolling,
                    partial,
                    items: VecDeque::new(),
                })
            }
            _ if !self.callable(&v) => Err(invalid()),
            "Iterator.prototype.map" => Ok(Op::Map(v)),
            "Iterator.prototype.filter" => Ok(Op::Filter(v)),
            "Iterator.prototype.flatMap" => Ok(Op::FlatMap(v, None)),
            _ => Err(Fault::Internal),
        }
    }
    pub(super) fn lazy_helper(&mut self, id: &str, this: V, args: &[V]) -> Js<V> {
        let k = this.key()?;
        let mut source = (this, V::Undefined);
        let op = self
            .operation(id, args)
            .map_err(|e| self.close_throw(&source, e))?;
        source.1 = self.get(k, "next")?;
        self.suspend(Some(source), op)
    }
    pub(super) fn helper_step(&mut self, key: Key, close: bool) -> Js<V> {
        let ObjectKind::Helper(state) = &mut self.object_mut(key)?.kind else {
            return Err(invalid());
        };
        match state {
            HelperState::Running => return Err(invalid()),
            HelperState::Done => return self.iter_result(V::Undefined, true),
            HelperState::Suspended(_) => {}
        }
        let HelperState::Suspended(mut h) = std::mem::replace(state, HelperState::Running) else {
            return Err(Fault::Internal);
        };
        // A return before the first next completes the helper before script
        // can observe it through the underlying iterator's return method.
        if close && !h.started {
            *state = HelperState::Done
        }
        h.started = true;
        h.trace(&mut |k| self.temporary.push(k));
        let result = if close {
            self.close_helper(&h).map(|()| None)
        } else {
            self.pull(&mut h)
        };
        let ObjectKind::Helper(state) = &mut self.object_mut(key)?.kind else {
            return Err(Fault::Internal);
        };
        *state = if matches!(result, Ok(Some(_)))
            && (h.source.is_some() || matches!(h.op, Op::Zip(_)))
        {
            HelperState::Suspended(h)
        } else {
            HelperState::Done
        };
        let value = result?;
        let done = value.is_none();
        self.iter_result(value.unwrap_or(V::Undefined), done)
    }
    fn close_helper(&mut self, h: &Helper) -> Js<()> {
        if let Op::Zip(z) = &h.op {
            return z.close(self, Ok(()));
        }
        if let Some(source) = &h.source {
            if let Op::FlatMap(_, Some(inner)) = &h.op {
                self.close_iterator(inner)
                    .map_err(|e| self.close_throw(source, e))?;
            }
            self.close_iterator(source)?;
        }
        Ok(())
    }
    fn step_done(&mut self, source: &Record) -> Js<bool> {
        let result = self
            .invoke(source.1.clone(), source.0.clone(), &[], false)?
            .key()?;
        Ok(self.get(result, "done")?.truth())
    }
    fn pull(&mut self, h: &mut Helper) -> Js<Option<V>> {
        let roots = self.temporary.len();
        loop {
            self.temporary.truncate(roots);
            if let Op::Concat(queue) = &mut h.op {
                if h.source.is_none() {
                    let Some((input, method)) = queue.pop_front() else {
                        return Ok(None);
                    };
                    let iter = self.invoke(method, input, &[], false)?;
                    let next = self.get(iter.key()?, "next")?;
                    h.source = Some((iter, next));
                }
                if let Some(value) = self.advance(h.source.as_ref().ok_or(Fault::Internal)?)? {
                    return Ok(Some(value));
                }
                h.source = None;
                continue;
            }
            if let Op::Zip(z) = &mut h.op {
                return z.next(self);
            }
            let source = h.source.as_ref().ok_or(Fault::Internal)?;
            match &mut h.op {
                Op::Take(n) => {
                    if *n == 0. {
                        self.close_iterator(source)?;
                        return Ok(None);
                    }
                    *n -= 1.;
                    return self.advance(source);
                }
                Op::Drop(n) => {
                    while *n > 0. {
                        self.temporary.truncate(roots);
                        if self.step_done(source)? {
                            return Ok(None);
                        }
                        *n -= 1.;
                    }
                    return self.advance(source);
                }
                Op::Batch {
                    size,
                    rolling,
                    partial,
                    items,
                } => {
                    while items.len() < *size {
                        let Some(v) = self.advance(source)? else {
                            if !*partial || items.is_empty() {
                                return Ok(None);
                            }
                            h.source = None;
                            break;
                        };
                        if items.len() >= self.limits.operands {
                            return Err(Fault::Limit("iterator batch"));
                        }
                        self.charge_slot("")?;
                        v.trace(&mut |k| self.temporary.push(k));
                        items.push_back(v);
                    }
                    let array = self.array_of(items.iter().cloned())?;
                    if *rolling {
                        *partial = false;
                        items.pop_front();
                    } else {
                        items.clear()
                    }
                    return Ok(Some(array));
                }
                Op::Map(f) | Op::Filter(f) | Op::FlatMap(f, _) => {
                    let callback = f.clone();
                    if let Op::FlatMap(_, inner) = &mut h.op
                        && let Some(r) = inner
                    {
                        trace_pair(r, &mut |k| self.temporary.push(k));
                        if let Some(v) = self.advance(r).map_err(|e| self.close_throw(source, e))? {
                            return Ok(Some(v));
                        }
                        *inner = None;
                    }
                    let Some(v) = self.advance(source)? else {
                        return Ok(None);
                    };
                    v.trace(&mut |k| self.temporary.push(k));
                    let arg = V::Number(h.index as f64);
                    h.index += 1;
                    let result = self
                        .invoke(callback, V::Undefined, &[v.clone(), arg], false)
                        .map_err(|e| self.close_throw(source, e))?;
                    match &mut h.op {
                        Op::Map(_) => return Ok(Some(result)),
                        Op::Filter(_) => {
                            if result.truth() {
                                return Ok(Some(v));
                            }
                        }
                        Op::FlatMap(_, inner) => {
                            *inner = Some(
                                self.flattenable(result, false)
                                    .map_err(|e| self.close_throw(source, e))?,
                            )
                        }
                        _ => return Err(Fault::Internal),
                    }
                }
                Op::Zip(_) | Op::Concat(_) => return Err(Fault::Internal),
            }
        }
    }
}

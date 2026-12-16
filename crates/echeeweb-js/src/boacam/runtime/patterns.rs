//! Binding and assignment patterns share the same ordered traversal.
//! Assignment targets resolve before reading the corresponding property or
//! stepping the iterator, while defaults run after a missing value.
use super::*;
use functions::binding;
use std::collections::HashSet;
use vm::{action, child};

enum Destination {
    Reference(V),
    Computed(V, V),
}

struct Target {
    id: u32,
    reference: Option<Destination>,
    default: Option<u32>,
}

// A prepared reference belongs to the next Visit only. Child expressions
// run as normal VM frames, so a generator can suspend between any two tasks.
enum Task {
    Prepare(u32),
    Base(u32),
    Key(V),
    Reference,
    Visit(V),
    Default(u32),
    Object(u32, V, usize, HashSet<Rc<str>>),
    Name(u32),
    Get(V),
    Rest(V, HashSet<Rc<str>>),
    Array(u32, Option<(V, V)>, usize),
    Step(bool),
}
pub(super) enum Mode {
    Assign,
    Var,
    Lexical,
    Parameter,
}
pub(super) struct State {
    work: Vec<Task>,
    target: Option<Target>,
    mode: Mode,
}
impl Trace for State {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        for task in &self.work {
            match task {
                Task::Visit(v)
                | Task::Get(v)
                | Task::Key(v)
                | Task::Rest(v, _)
                | Task::Object(_, v, ..) => v.trace(visit),
                Task::Array(_, Some((iter, next)), _) => {
                    iter.trace(visit);
                    next.trace(visit);
                }
                _ => {}
            }
        }
        match self.target.as_ref().and_then(|t| t.reference.as_ref()) {
            Some(Destination::Reference(r)) => r.trace(visit),
            Some(Destination::Computed(base, key)) => {
                base.trace(visit);
                key.trace(visit);
            }
            None => {}
        }
    }
}
impl Frame {
    pub(super) fn pattern_frame(&self, id: u32, value: V, mode: Mode) -> Self {
        let mut frame = self.frame(id);
        frame.last = value.clone();
        frame.pattern = Some(Box::new(State {
            work: vec![Task::Visit(value), Task::Prepare(id)],
            target: None,
            mode,
        }));
        frame
    }
}
impl Runtime {
    pub(super) fn pattern_expression(&mut self, frame: Frame, read: bool) -> Js<V> {
        // A default can call the same function before its body starts.
        if self.nested >= self.limits.nested_callbacks.min(16) || self.calls >= self.limits.calls {
            return Err(Fault::Limit("nested callbacks"));
        }
        self.nested += 1;
        let prior = self.calls;
        self.calls += 1;
        let result = self.run_frame(frame).and_then(|v| {
            v.trace(&mut |key| self.temporary.push(key));
            if read { self.read(v) } else { Ok(v) }
        });
        if let Ok(value) | Err(Fault::Throw(value)) = &result {
            value.trace(&mut |k| self.temporary.push(k));
        }
        self.calls = prior;
        self.nested -= 1;
        result
    }

    pub(super) fn initialize_name(&mut self, frame: &Frame, id: u32, v: V, mode: &Mode) -> Js<()> {
        let name = binding(&frame.unit, id)?;
        match mode {
            Mode::Assign => return Err(Fault::Internal),
            Mode::Parameter => self.define(frame.env, name, v, true, false)?,
            Mode::Var => {
                let reference = self.resolve(frame.env, &name, frame.strict())?;
                self.write(&reference, v)?;
            }
            Mode::Lexical => {
                let slot = self
                    .env_mut(frame.env)?
                    .slots
                    .get_mut(&name)
                    .ok_or(Fault::Internal)?;
                if !slot.mutable && slot.value != V::Uninitialized {
                    return Err(Fault::Native(NativeError::Type, "Read-only binding"));
                }
                slot.value = v;
            }
        }

        Ok(())
    }

    // Parameter initializers cannot yield. They run before the function
    // body enters the VM, with the same traversal as all other patterns.
    pub(super) fn bind_parameter(&mut self, parent: &Frame, id: u32, value: V) -> Js<()> {
        if matches!(action(&parent.unit, id), Some((Action::Bind(_), _))) {
            return self.initialize_name(parent, id, value, &Mode::Parameter);
        }
        let mut f = parent.pattern_frame(id, value, Mode::Parameter);
        loop {
            f.trace(&mut |k| self.temporary.push(k));
            match self.resume_pattern(&mut f)? {
                Move::Enter(child) => f.incoming = Some(self.pattern_expression(child, false)),
                Move::Done(_) => return Ok(()),
                _ => return Err(Fault::Internal),
            }
        }
    }

    pub(super) fn resume_pattern(&mut self, f: &mut Frame) -> Js<Move> {
        let mut state = f.pattern.take().ok_or(Fault::Internal)?;
        match self.walk_pattern(f, &mut state) {
            Ok(Some(child)) => {
                f.pattern = Some(state);
                Ok(Move::Enter(child))
            }
            Ok(None) => Ok(Move::Done(f.last.clone())),
            Err(mut error) => {
                for task in state.work.into_iter().rev() {
                    if error.fatal() {
                        break;
                    }
                    if let Task::Array(_, Some(iter), _) = task {
                        if let Fault::Throw(v) | Fault::Return(v) = &error {
                            v.trace(&mut |k| self.temporary.push(k));
                        }
                        if let Err(close) = self.close_iterator(&iter)
                            && (close.fatal()
                                || !matches!(error, Fault::Throw(_) | Fault::Native(..)))
                        {
                            error = close;
                        }
                    }
                }
                Err(error)
            }
        }
    }
    fn walk_pattern(&mut self, frame: &mut Frame, state: &mut State) -> Js<Option<Frame>> {
        use Task::*;
        let unit = frame.unit.clone();
        let unit = &*unit;
        let work = &mut state.work;
        while let Some(task) = work.pop() {
            self.tick()?;
            if work.len() >= self.limits.operands {
                return Err(Fault::Limit("binding depth"));
            }
            match task {
                Prepare(target) => {
                    let (id, default) = match action(unit, target) {
                        Some((
                            Action::DefaultBinding
                            | Action::DefaultTarget
                            | Action::ShorthandTarget,
                            2,
                        )) => (child(unit, target, 0)?, Some(child(unit, target, 1)?)),
                        Some((
                            Action::RestTarget | Action::ShorthandTarget | Action::RestBinding,
                            1,
                        )) => (child(unit, target, 0)?, None),
                        _ => (target, None),
                    };

                    state.target = Some(Target {
                        id,
                        reference: None,
                        default,
                    });
                    match action(unit, id) {
                        Some((
                            Action::Bind(_)
                            | Action::ObjectTarget
                            | Action::ArrayTarget
                            | Action::ObjectPattern
                            | Action::ArrayPattern,
                            _,
                        )) => {}
                        Some((
                            Action::Member {
                                computed: true,
                                private: false,
                                optional: false,
                            },
                            2,
                        )) => {
                            work.push(Base(child(unit, id, 1)?));
                            return Ok(Some(frame.frame(child(unit, id, 0)?)));
                        }
                        _ => {
                            work.push(Reference);
                            return Ok(Some(frame.frame(id)));
                        }
                    }
                }
                Base(key) => {
                    work.push(Key(self.read(frame.take()?)?));
                    return Ok(Some(frame.frame(key)));
                }
                Key(base) => {
                    // Convert the computed key only at PutValue.
                    let key = self.read(frame.take()?)?;
                    state.target.as_mut().ok_or(Fault::Internal)?.reference =
                        Some(Destination::Computed(base, key));
                }
                Reference => {
                    state.target.as_mut().ok_or(Fault::Internal)?.reference =
                        Some(Destination::Reference(frame.take()?))
                }
                Default(expr) => {
                    let id = state.target.as_ref().ok_or(Fault::Internal)?.id;
                    let v = self.read(frame.take()?)?;
                    if matches!(action(unit, id), Some((Action::Bind(_), _)))
                        || matches!(unit.blocks()[id as usize].code[0].op, Op::Resolve(_))
                    {
                        self.name_initializer(unit, expr, id, &v)?;
                    }
                    work.push(Visit(v));
                }
                Visit(v) => {
                    let mut target = state.target.take().ok_or(Fault::Internal)?;
                    if v == V::Undefined
                        && let Some(expr) = target.default.take()
                    {
                        let init = self.initializer_frame(frame, expr, target.id)?;
                        state.target = Some(target);
                        work.push(Default(expr));
                        return Ok(Some(init));
                    }
                    let Target { id, reference, .. } = target;
                    v.trace(&mut |k| self.temporary.push(k));
                    if let Some(reference) = reference {
                        match reference {
                            Destination::Reference(r) => self.write(&r, v)?,
                            Destination::Computed(base, key) => {
                                let owner = self.box_value(base.clone())?;
                                self.temporary.push(owner);
                                let name = self.primitive(key, "string")?.property_key()?;
                                if !self.set_with_receiver(owner, name.into(), v, base)?
                                    && frame.strict()
                                {
                                    return Err(Fault::Native(
                                        NativeError::Type,
                                        "Cannot set property",
                                    ));
                                }
                            }
                        }
                        continue;
                    }
                    match action(unit, id) {
                        Some((Action::ObjectTarget | Action::ObjectPattern, _)) => {
                            if v.nullish() {
                                return Err(Fault::Native(
                                    NativeError::Type,
                                    "Nullish object binding",
                                ));
                            }
                            work.push(Object(id, v, 0, HashSet::new()));
                        }
                        Some((Action::ArrayTarget | Action::ArrayPattern, _)) => {
                            let iter = self.iterator(v)?;
                            iter.0.trace(&mut |k| self.temporary.push(k));
                            iter.1.trace(&mut |k| self.temporary.push(k));
                            work.push(Array(id, Some(iter), 0));
                        }

                        _ => self.initialize_name(frame, id, v, &state.mode)?,
                    }
                }
                Object(id, receiver, index, excluded) => {
                    if index == action(unit, id).ok_or(Fault::Internal)?.1 {
                        continue;
                    }
                    let prop = child(unit, id, index)?;
                    let (kind, _) = action(unit, prop).ok_or(Fault::Internal)?;
                    if matches!(kind, Action::RestBinding | Action::RestTarget) {
                        work.push(Rest(receiver, excluded));
                        work.push(Prepare(prop));
                        continue;
                    }
                    work.push(Object(id, receiver, index + 1, excluded));
                    let name = child(unit, prop, 0)?;
                    if matches!(kind, Action::ShorthandTarget) {
                        let Op::Resolve(slot) = unit.blocks()[name as usize].code[0].op else {
                            return Err(Fault::Internal);
                        };
                        work.push(Get(V::text(&unit.names()[slot as usize].spelling)));
                        work.push(Prepare(prop));
                    } else {
                        work.push(Name(child(unit, prop, 1)?));
                        return Ok(Some(frame.frame(name)));
                    }
                }
                Name(target) => {
                    let value = self.read(frame.take()?)?;
                    let key = self.primitive(value, "string")?;
                    work.push(Get(key));
                    work.push(Prepare(target));
                }
                Get(key) => {
                    let name = key.property_key()?;
                    let Some(Object(_, receiver, _, excluded)) = work.last_mut() else {
                        return Err(Fault::Internal);
                    };
                    let key = self.box_value(receiver.clone())?;
                    let v = self.get_with_receiver(key, &name, receiver.clone())?;
                    excluded.insert(name.into());
                    work.push(Visit(v));
                }
                Rest(receiver, excluded) => {
                    let key = self.box_value(receiver)?;
                    let rest = self.plain()?;
                    self.temporary.extend([key, rest]);
                    for name in self.own_keys(key)? {
                        self.tick()?;
                        if !excluded.contains(&name)
                            && self.own(key, &name)?.is_some_and(|p| p.enumerable)
                        {
                            let v = self.get(key, &name)?;
                            self.property(rest, name, v)?;
                        }
                    }

                    work.push(Visit(V::Object(rest)));
                }
                Array(id, pending, index) => {
                    if index == action(unit, id).ok_or(Fault::Internal)?.1 {
                        if let Some(iter) = pending {
                            self.close_iterator(&iter)?;
                        }
                        continue;
                    }
                    let elem = child(unit, id, index)?;
                    let skip = matches!(action(unit, elem), Some((Action::Hole, 0)));
                    // Close on a failed target, but not on a failed step.
                    work.push(Array(id, pending, index));
                    work.push(Step(skip));
                    if !skip {
                        work.push(Prepare(elem));
                    }
                }
                Step(skip) => {
                    let Some(Array(id, mut pending, index)) = work.pop() else {
                        return Err(Fault::Internal);
                    };
                    let elem = child(unit, id, index)?;
                    if matches!(
                        action(unit, elem),
                        Some((Action::RestBinding | Action::RestTarget, 1))
                    ) {
                        let mut tail = Vec::new();
                        if let Some(iter) = pending {
                            while let Some(v) = self.advance(&iter)? {
                                self.tick()?;
                                if tail.len() >= self.limits.operands {
                                    return Err(Fault::Limit("rest elements"));
                                }
                                v.trace(&mut |key| self.temporary.push(key));
                                tail.push(v);
                            }
                        }
                        work.push(Visit(self.array_of(tail)?));
                        continue;
                    }
                    let mut v = V::Undefined;
                    if let Some(iter) = &pending {
                        let next = self
                            .invoke(iter.1.clone(), iter.0.clone(), &[], false)?
                            .key()?;
                        if self.get(next, "done")?.truth() {
                            pending = None;
                        } else if !skip {
                            v = self.get(next, "value")?;
                        }
                    }
                    work.push(Array(id, pending, index + 1));

                    if !skip {
                        work.push(Visit(v));
                    }
                }
            }
        }
        Ok(None)
    }
}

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

enum Task {
    Visit(Target, V),
    Object(u32, V, usize, HashSet<Rc<str>>),
    Array(u32, Option<(V, V)>, usize),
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

    fn prepare_target(&mut self, f: &Frame, target: u32) -> Js<Target> {
        let unit = &f.unit;
        let (id, default) = match action(unit, target) {
            Some((Action::DefaultBinding | Action::DefaultTarget | Action::ShorthandTarget, 2)) => {
                (child(unit, target, 0)?, Some(child(unit, target, 1)?))
            }
            Some((Action::RestTarget | Action::ShorthandTarget | Action::RestBinding, 1)) => {
                (child(unit, target, 0)?, None)
            }
            _ => (target, None),
        };
        let reference = match action(unit, id) {
            Some((
                Action::Bind(_)
                | Action::ObjectTarget
                | Action::ArrayTarget
                | Action::ObjectPattern
                | Action::ArrayPattern,
                _,
            )) => None,
            Some((
                Action::Member {
                    computed: true,
                    private: false,
                    optional: false,
                },
                2,
            )) => {
                // Evaluate both expressions now. Conversion of the property
                // key belongs to PutValue, after the read and any default.
                let base = self.pattern_expression(f.frame(child(unit, id, 0)?), true)?;
                let key = self.pattern_expression(f.frame(child(unit, id, 1)?), true)?;
                Some(Destination::Computed(base, key))
            }
            _ => Some(Destination::Reference(
                self.pattern_expression(f.frame(id), false)?,
            )),
        };
        Ok(Target {
            id,
            reference,
            default,
        })
    }

    pub(super) fn assign_pattern(&mut self, f: &Frame, id: u32, value: V) -> Js<()> {
        self.bind_pattern(f, id, value, |_, _, _| Err(Fault::Internal))
    }

    pub(super) fn bind_pattern(
        &mut self,
        frame: &Frame,
        pattern: u32,
        value: V,
        mut initialize: impl FnMut(&mut Self, Rc<str>, V) -> Js<()>,
    ) -> Js<()> {
        use Task::*;
        let unit = &frame.unit;
        value.trace(&mut |k| self.temporary.push(k));
        let mut work = vec![Visit(self.prepare_target(frame, pattern)?, value)];
        let result = (|| -> Js<()> {
            while let Some(task) = work.pop() {
                self.tick()?;
                if work.len() >= self.limits.operands {
                    return Err(Fault::Limit("binding depth"));
                }
                match task {
                    Visit(
                        Target {
                            id,
                            reference,
                            default,
                        },
                        mut v,
                    ) => {
                        if v == V::Undefined
                            && let Some(expr) = default
                        {
                            let init = self.initializer_frame(frame, expr, id)?;
                            v = self.pattern_expression(init, true)?;
                            if matches!(action(unit, id), Some((Action::Bind(_), _)))
                                || matches!(unit.blocks()[id as usize].code[0].op, Op::Resolve(_))
                            {
                                self.name_initializer(unit, expr, id, &v)?;
                            }
                        }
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
                            _ => initialize(self, binding(unit, id)?, v)?,
                        }
                    }
                    Object(id, receiver, index, mut excluded) => {
                        if index == action(unit, id).ok_or(Fault::Internal)?.1 {
                            continue;
                        }
                        let prop = child(unit, id, index)?;
                        let (kind, _) = action(unit, prop).ok_or(Fault::Internal)?;
                        if matches!(kind, Action::RestBinding | Action::RestTarget) {
                            let target = self.prepare_target(frame, prop)?;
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
                            work.push(Visit(target, V::Object(rest)));
                            continue;
                        }
                        let name = child(unit, prop, 0)?;
                        let (name, target) = if matches!(kind, Action::ShorthandTarget) {
                            let Op::Resolve(slot) = unit.blocks()[name as usize].code[0].op else {
                                return Err(Fault::Internal);
                            };
                            (unit.names()[slot as usize].spelling.to_string(), prop)
                        } else {
                            let value = if let Op::Constant(slot) =
                                unit.blocks()[name as usize].code[0].op
                            {
                                if unit.blocks()[name as usize].code.len() == 2 {
                                    self.literal(&unit.constants()[slot as usize])?
                                } else {
                                    self.pattern_expression(frame.frame(name), true)?
                                }
                            } else {
                                self.pattern_expression(frame.frame(name), true)?
                            };
                            let key = self.primitive(value, "string")?;
                            key.trace(&mut |k| self.temporary.push(k));
                            (key.property_key()?, child(unit, prop, 1)?)
                        };
                        let target = self.prepare_target(frame, target)?;
                        let key = self.box_value(receiver.clone())?;
                        let v = self.get_with_receiver(key, &name, receiver.clone())?;
                        excluded.insert(name.into());
                        work.push(Object(id, receiver, index + 1, excluded));
                        work.push(Visit(target, v));
                    }
                    Array(id, mut pending, index) => {
                        if index == action(unit, id).ok_or(Fault::Internal)?.1 {
                            if let Some(iter) = pending {
                                self.close_iterator(&iter)?;
                            }
                            continue;
                        }
                        let elem = child(unit, id, index)?;
                        let skip = matches!(action(unit, elem), Some((Action::Hole, 0)));
                        // If target evaluation throws, close this iterator.
                        // Leave it off the work stack during the step itself.
                        let target = if skip {
                            None
                        } else {
                            match self.prepare_target(frame, elem) {
                                Ok(target) => Some(target),
                                Err(e) => {
                                    work.push(Array(id, pending, index));
                                    return Err(e);
                                }
                            }
                        };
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
                            work.push(Visit(target.ok_or(Fault::Internal)?, self.array_of(tail)?));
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
                        if let Some(target) = target {
                            work.push(Visit(target, v));
                        }
                    }
                }
            }
            Ok(())
        })();
        if let Err(error) = &result
            && !error.fatal()
        {
            if let Fault::Throw(v) = error {
                v.trace(&mut |k| self.temporary.push(k));
            }
            for task in work.into_iter().rev() {
                if let Array(_, Some(iter), _) = task
                    && let Err(close) = self.close_iterator(&iter)
                    && close.fatal()
                {
                    return Err(close);
                }
            }
        }
        result
    }
}

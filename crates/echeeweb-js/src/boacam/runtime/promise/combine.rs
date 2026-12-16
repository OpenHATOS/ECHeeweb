//! Combinators reserve result properties in input order. The extra count
//! prevents a synchronous thenable from completing an unfinished iteration.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    All,
    Settled,
    Any,
    Race,
}

#[derive(Debug)]
struct Group {
    mode: Mode,
    cap: Capability,
    values: Key,
    remaining: Flag<usize>,
}

#[derive(Debug)]
pub(in super::super) struct Element {
    group: Rc<Group>,
    name: Rc<str>,
    used: Rc<Flag<bool>>,
    rejected: bool,
}

impl Trace for Element {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        visit(self.group.values);
        self.group.cap.trace(visit);
    }
}

impl Runtime {
    pub(super) fn combine(&mut self, id: &str, ctor: Key, input: V) -> Js<V> {
        let cap = self.capability(ctor)?;
        let keyed = id.ends_with("Keyed");
        let mode = match id {
            "Promise.all" | "Promise.allKeyed" => Mode::All,
            "Promise.allSettled" | "Promise.allSettledKeyed" => Mode::Settled,
            "Promise.any" => Mode::Any,
            "Promise.race" => Mode::Race,
            _ => return Err(Fault::Internal),
        };
        let values = if keyed {
            self.ordinary(None)?
        } else {
            self.array()?
        };
        self.temporary.push(values);
        let group = Rc::new(Group {
            mode,
            cap,
            values,
            remaining: Flag::new(1),
        });
        let result = self.combine_inputs(&group, ctor, input, keyed);
        match result {
            Ok(()) => Ok(group.cap.promise.clone()),
            Err(e) => self.complete_capability(&group.cap, Err(e)),
        }
    }

    fn combine_inputs(&mut self, group: &Rc<Group>, ctor: Key, input: V, keyed: bool) -> Js<()> {
        let resolve = self.get(ctor, "resolve")?;
        if !self.callable(&resolve) {
            return Err(invalid());
        }
        resolve.trace(&mut |k| self.temporary.push(k));
        if keyed {
            let obj = input.key()?;
            for name in self.own_keys(obj)? {
                self.tick()?;
                if self.own(obj, &name)?.is_some_and(|desc| desc.enumerable) {
                    let item = self.get(obj, &name)?;
                    self.combine_element(group, ctor, &resolve, item, name)?;
                }
            }
        } else {
            let iter = self.iterator(input)?;
            let mut index = 0usize;
            while let Some(item) = self.advance(&iter)? {
                self.tick()?;
                let name = index.to_string().into();
                if let Err(error) = self.combine_element(group, ctor, &resolve, item, name) {
                    if !error.fatal() {
                        if let Fault::Throw(value) = &error {
                            value.trace(&mut |k| self.temporary.push(k));
                        }
                        if let Err(close) = self.close_iterator(&iter)
                            && close.fatal()
                        {
                            return Err(close);
                        }
                    }
                    return Err(error);
                }
                index += 1;
            }
        }
        if group.mode != Mode::Race {
            self.finish_element(group)?;
        }
        Ok(())
    }

    fn combine_element(
        &mut self,
        group: &Rc<Group>,
        ctor: Key,
        resolve: &V,
        item: V,
        name: Rc<str>,
    ) -> Js<()> {
        let next = self.invoke(resolve.clone(), V::Object(ctor), &[item], false)?;
        let mut handlers = [group.cap.resolve.clone(), group.cap.reject.clone()];
        if group.mode != Mode::Race {
            self.property(group.values, name.clone(), V::Undefined)?;
            group.remaining.set(group.remaining.get() + 1);
            let used = Rc::new(Flag::new(false));
            for (i, handler) in handlers.iter_mut().enumerate() {
                if group.mode == Mode::Settled || (i == 1) == (group.mode == Mode::Any) {
                    *handler = self.promise_function(
                        Function::Element(Element {
                            group: group.clone(),
                            name: name.clone(),
                            used: used.clone(),
                            rejected: i == 1,
                        }),
                        1,
                    )?;
                }
            }
        }
        let object = self.box_value(next.clone())?;
        let then = self.get_with_receiver(object, "then", next.clone())?;
        self.invoke(then, next, &handlers, false)?;
        Ok(())
    }

    pub(super) fn resolve_element(&mut self, element: &Element, value: V) -> Js<V> {
        if element.used.replace(true) {
            return Ok(V::Undefined);
        }
        let group = &element.group;
        let result = if group.mode == Mode::Settled {
            let record = self.ordinary(Some(self.intrinsic("Object.prototype")?))?;
            let (status, field) = if element.rejected {
                ("rejected", "reason")
            } else {
                ("fulfilled", "value")
            };
            self.property(record, "status".into(), V::text(status))?;
            self.property(record, field.into(), value)?;
            V::Object(record)
        } else {
            value
        };
        self.property(group.values, element.name.clone(), result)?;
        self.finish_element(group)
    }

    fn finish_element(&mut self, group: &Group) -> Js<V> {
        let remaining = group
            .remaining
            .get()
            .checked_sub(1)
            .ok_or(Fault::Internal)?;
        group.remaining.set(remaining);
        if remaining != 0 {
            return Ok(V::Undefined);
        }
        let (method, result) = if group.mode == Mode::Any {
            (&group.cap.reject, self.aggregate_rejection(group.values)?)
        } else {
            (&group.cap.resolve, V::Object(group.values))
        };
        self.invoke(method.clone(), V::Undefined, &[result], false)
    }
}

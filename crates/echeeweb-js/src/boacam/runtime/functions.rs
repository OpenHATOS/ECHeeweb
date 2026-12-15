use super::*;
use vm::{action, child};

pub(super) fn binding(unit: &Bytecode, id: u32) -> Js<Rc<str>> {
    let Some((Action::Bind(slot), _)) = action(unit, id) else {
        return Err(Fault::Unsupported("binding pattern"));
    };
    Ok(unit.names()[*slot as usize].spelling.as_str().into())
}

impl Runtime {
    /// Instantiate direct lexical declarations before the first statement.
    /// Var declarations in nested control flow belong to the function.
    pub(super) fn prepare(&mut self, f: &Frame, function: bool) -> Js<()> {
        // A failed declaration batch publishes neither slots nor charges.
        // Execution steps still count against the realm's work budget.
        let before = self.stats;
        let result = self.prepare_bindings(f, function);
        if result.is_err() {
            self.stats.entries = before.entries;
            self.stats.text_units = before.text_units;
        }
        result
    }

    fn prepare_bindings(&mut self, f: &Frame, function: bool) -> Js<()> {
        let unit = &f.unit;
        let statements: Vec<_> = unit.blocks()[f.id as usize]
            .code
            .iter()
            .filter_map(|ins| match ins.op {
                Op::Eval(k) | Op::Closure(k) => Some(k),
                _ => None,
            })
            .collect();
        let mut names = HashMap::new();
        let mut functions = Vec::new();
        let mut selected = std::collections::HashSet::new();
        let mut work: Vec<_> = statements.iter().map(|&id| (id, true)).collect();
        while let Some((id, direct)) = work.pop() {
            self.tick()?;
            match action(unit, id) {
                Some((Action::Declare(kind), n)) => {
                    if !(if kind.is_var() { function } else { direct }) {
                        continue;
                    }
                    for i in 0..n {
                        self.tick()?;
                        let decl = child(unit, id, i)?;
                        let name = binding(unit, child(unit, decl, 0)?)?;
                        names.insert(name, (!kind.is_var(), !kind.is_const()));
                    }
                }
                Some((
                    Action::Function {
                        declaration: true, ..
                    },
                    3,
                )) if direct => {
                    let name = binding(unit, child(unit, id, 0)?)?;
                    names.insert(name.clone(), (!function, true));
                    // The work stack visits direct declarations in reverse
                    // source order. Only the last function of each name wins.
                    if selected.insert(name.clone()) {
                        functions.push((name, id));
                    }
                }
                Some((
                    Action::Function { .. } | Action::Arrow { .. } | Action::Class { .. },
                    _,
                )) => {}
                _ if function => {
                    for ins in &unit.blocks()[id as usize].code {
                        if let Op::Eval(k) | Op::Closure(k) | Op::Forward(k) = ins.op {
                            work.push((k, false));
                        }
                    }
                }
                _ => {}
            }
        }
        let env = self.environment(f.env)?;
        for (name, (lexical, _)) in &names {
            if f.env == self.lexical
                && *lexical
                && self
                    .environment(self.global)?
                    .slots
                    .get(name)
                    .is_some_and(|s| !s.configurable)
            {
                return Err(Fault::error("SyntaxError: Duplicate global declaration"));
            }
            if env
                .slots
                .get(name)
                .is_some_and(|slot| slot.lexical || *lexical)
            {
                return Err(Fault::error("SyntaxError: Duplicate global declaration"));
            }
        }
        // Stage all fallible work before publishing any binding. Closures
        // capture the environment key, so they see the final slots.
        let mut pending = Vec::new();
        for (name, (lexical, mutable)) in names {
            let target = if lexical { f.env } else { f.var_env };
            if !self.environment(target)?.slots.contains_key(&name) {
                self.charge_slot(&name)?;
                pending.push((
                    target,
                    name,
                    Slot {
                        value: if lexical {
                            V::Uninitialized
                        } else {
                            V::Undefined
                        },
                        mutable,
                        lexical,
                        configurable: false,
                    },
                ));
            }
        }
        let target = if function { f.var_env } else { f.env };
        let mut closures = Vec::new();
        for (name, id) in functions.into_iter().rev() {
            if self
                .environment(target)?
                .slots
                .get(&name)
                .is_some_and(|s| !s.mutable)
            {
                return Err(Fault::error("TypeError: Read-only global"));
            }
            closures.push((name, self.closure(f, id, false)?));
        }
        for (env, name, slot) in pending {
            self.env_mut(env)?.slots.insert(name, slot);
        }
        for (name, value) in closures {
            let slot = self
                .env_mut(target)?
                .slots
                .get_mut(&name)
                .ok_or(Fault::Internal)?;
            slot.value = value;
            slot.configurable = false;
        }
        Ok(())
    }

    pub(super) fn closure(&mut self, f: &Frame, id: u32, arrow: bool) -> Js<V> {
        let named = matches!(
            action(&f.unit, id),
            Some((
                Action::Function {
                    declaration: false,
                    ..
                },
                3
            ))
        );
        let env = if named { self.extend(f.env)? } else { f.env };
        let key = self.alloc(Cell::Function {
            unit: f.unit.clone(),
            id,
            env,
            properties: HashMap::new(),
            receiver: arrow.then(|| f.receiver.clone()),
        })?;
        if !arrow {
            let prototype = self.alloc(Cell::Object(HashMap::new()))?;
            self.property(key, "prototype".into(), V::Object(prototype))?;
            self.property(prototype, "constructor".into(), V::Object(key))?;
        }
        if named {
            let name = binding(&f.unit, child(&f.unit, id, 0)?)?;
            self.define(env, name, V::Object(key), false, false)?;
        }
        Ok(V::Object(key))
    }

    fn host(&mut self, f: &mut Frame, frames: &[Frame], index: usize) -> Js<Move> {
        let mut roots = self.root_set(frames);
        f.trace(&mut |k| roots.push(k));
        let args = &f.stack[2..];
        let mut callback = Callback {
            heap: &mut self.heap,
            args,
            roots,
            stats: &mut self.stats,
            cancellation: self.cancellation.clone(),
        };
        let reply = (self.natives.get_mut(index).ok_or(Fault::Internal)?)(&mut callback);
        self.interrupt()?;
        let argument = |i: usize| args.get(i).cloned().unwrap_or(V::Undefined);
        let value = match reply {
            Response::Argument(i) => argument(i),
            Response::Throw(i) => return Err(Fault::Throw(argument(i))),
            Response::Primitive(value) => match value {
                ScriptValue::Undefined => V::Undefined,
                ScriptValue::Null => V::Null,
                ScriptValue::Number(n) => V::Number(n),
                ScriptValue::Boolean(b) => V::Bool(b),
                ScriptValue::String(s) => {
                    self.charge_text(s.encode_utf16().count())?;
                    V::text(&s)
                }
                ScriptValue::Object => {
                    return Err(Fault::Unsupported("host object without a handle"));
                }
            },
        };
        f.result(value)
    }

    pub(super) fn call(
        &mut self,
        f: &mut Frame,
        frames: &[Frame],
        n: usize,
        optional: bool,
    ) -> Js<Move> {
        match f.phase {
            0 => return f.eval(0, 1),
            1 => {
                let r = f.take()?;
                let callee = self.read(r.clone())?;
                if optional && callee.nullish() {
                    return Err(Fault::ShortCircuit);
                }
                f.stack.push(r);
                f.stack.push(callee);
                f.index = 1;
            }
            2 => {
                let v = self.read(f.take()?)?;
                f.stack.push(v);
                f.index += 1;
            }
            3 => {
                self.calls -= 1;
                let result = match f.take() {
                    Err(Fault::Return(value)) => value,
                    Err(e) => return Err(e),
                    Ok(v) if f.index == 1 => self.read(v)?,
                    Ok(_) => V::Undefined,
                };
                return f.result(result);
            }
            _ => return Err(Fault::Internal),
        }
        if f.index < n {
            return f.eval(f.index, 2);
        }
        let V::Object(key) = f.stack[1] else {
            return Err(Fault::error("TypeError: Value is not callable"));
        };
        let (unit, id, parent, receiver) = match self.heap.get(key) {
            Some(Cell::Native(index)) => return self.host(f, frames, *index),
            Some(Cell::Function {
                unit,
                id,
                env,
                receiver,
                ..
            }) => (unit.clone(), *id, *env, receiver.clone()),
            _ => return Err(Fault::error("TypeError: Value is not callable")),
        };
        if self.calls >= self.limits.calls {
            return Err(Fault::Limit("call depth"));
        }
        let (expression, arity) = match action(&unit, id) {
            Some((
                Action::Arrow {
                    expression,
                    asynchronous: false,
                },
                arity,
            )) => (*expression, arity),
            Some((
                Action::Function {
                    asynchronous: false,
                    generator: false,
                    ..
                },
                arity,
            )) => (false, arity),
            _ => return Err(Fault::Unsupported("async or generator call")),
        };
        let params = child(&unit, id, arity - 2)?;
        let body = child(&unit, id, arity - 1)?;
        let env = self.extend(parent)?;
        let strict = unit.metadata().scopes[unit.blocks()[body as usize].scope].strict;
        let this = receiver.unwrap_or_else(|| match f.stack[0] {
            V::Ref {
                owner: Some(k),
                member: true,
                ..
            } => V::Object(k),
            _ if strict => V::Undefined,
            _ => V::Object(self.global),
        });
        let Some((Action::Parameters, count)) = action(&unit, params) else {
            return Err(Fault::Internal);
        };
        for i in 0..count {
            self.tick()?;
            let param = child(&unit, params, i)?;
            if !matches!(action(&unit, param), Some((Action::Parameter, 1))) {
                return Err(Fault::Unsupported("default or rest parameters"));
            }
            let name = binding(&unit, child(&unit, param, 0)?)?;
            let value = f.stack.get(i + 2).cloned().unwrap_or(V::Undefined);
            self.define(env, name, value, true, false)?;
        }
        self.calls += 1;
        f.index = usize::from(expression);
        f.phase = 3;
        Ok(Move::Enter(Frame::new(unit, body, env, env, this)))
    }
}

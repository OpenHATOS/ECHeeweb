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
                        for name in self.pattern_names(unit, child(unit, decl, 0)?)? {
                            names.insert(
                                name,
                                (!kind.is_var(), !kind.is_const() && !kind.is_using()),
                            );
                        }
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
        // A lexical arguments declaration shadows the implicit object.
        // The parser rejects a lexical declaration that repeats a formal.
        let shadows_arguments = function
            && f.env != self.lexical
            && names.get("arguments").is_some_and(|(lexical, _)| *lexical)
            && self.environment(f.env)?.slots.contains_key("arguments");
        let env = self.environment(f.env)?;
        for (name, (lexical, _)) in &names {
            if shadows_arguments && name.as_ref() == "arguments" {
                continue;
            }
            if f.env == self.lexical
                && *lexical
                && self
                    .object(self.global)?
                    .fields
                    .get(name)
                    .is_some_and(|s| !s.configurable)
            {
                return Err(Fault::Native(
                    NativeError::Syntax,
                    "Duplicate global declaration",
                ));
            }
            if env
                .slots
                .get(name)
                .is_some_and(|slot| slot.lexical || *lexical)
            {
                return Err(Fault::Native(
                    NativeError::Syntax,
                    "Duplicate global declaration",
                ));
            }
        }
        // Stage all fallible work before publishing any binding. Closures
        // capture the environment key, so they see the final slots.
        let mut pending = Vec::new();
        for (name, (lexical, mutable)) in names {
            let target = if lexical { f.env } else { f.var_env };
            let missing = if target == self.global {
                let global = self.object(target)?;
                let missing = !global.fields.contains_key(&name);
                if missing && !global.extensible {
                    return Err(Fault::Native(
                        NativeError::Type,
                        "Global object is not extensible",
                    ));
                }
                missing
            } else {
                !self.environment(target)?.slots.contains_key(&name)
            };
            let replace = shadows_arguments && name.as_ref() == "arguments";
            if missing || replace {
                if missing {
                    self.charge_slot(&name)?;
                }
                let initial = if lexical {
                    V::Uninitialized
                } else if let Some(params) = f.parameter_env {
                    self.environment(params)?
                        .slots
                        .get(&name)
                        .map_or(V::Undefined, |slot| slot.value.clone())
                } else {
                    V::Undefined
                };
                pending.push((
                    target,
                    name,
                    Slot {
                        value: initial,
                        mutable,
                        lexical,
                    },
                ));
            }
        }
        let target = if function { f.var_env } else { f.env };
        let mut closures = Vec::new();
        for (name, id) in functions.into_iter().rev() {
            if target == self.global
                && self.object(target)?.fields.get(&name).is_some_and(|p| {
                    !p.configurable && (!p.writable || !p.enumerable || p.access.is_some())
                })
            {
                return Err(Fault::Native(NativeError::Type, "Read-only global"));
            }
            closures.push((name, self.closure(f, id, false)?));
        }
        for (env, name, slot) in pending {
            if env == self.global {
                self.object_mut(env)?.insert(
                    name,
                    Property {
                        configurable: false,
                        ..Property::data(slot.value)
                    },
                );
            } else {
                self.env_mut(env)?.slots.insert(name, slot);
            }
        }
        for (name, value) in closures {
            if target == self.global {
                self.object_mut(target)?.insert(
                    name,
                    Property {
                        configurable: false,
                        ..Property::data(value)
                    },
                );
                continue;
            }
            let slot = self
                .env_mut(target)?
                .slots
                .get_mut(&name)
                .ok_or(Fault::Internal)?;
            slot.value = value;
        }
        Ok(())
    }

    // NamedEvaluation applies to an anonymous function expression inside
    // parentheses, but not to the result of a sequence or a call.
    pub(super) fn name_initializer(
        &mut self,
        unit: &Bytecode,
        mut expr: u32,
        pattern: u32,
        value: &V,
    ) -> Js<()> {
        while let Some(Op::Forward(id)) = unit.blocks()[expr as usize].code.first().map(|i| &i.op) {
            self.tick()?;
            expr = *id;
        }
        if matches!(
            action(unit, expr),
            Some((Action::Function { .. }, 2) | (Action::Arrow { .. }, _))
        ) {
            let name = binding(unit, pattern)?;
            self.define_own(
                value.key()?,
                "name".into(),
                Property {
                    configurable: true,
                    ..Property::fixed(V::text(&name))
                },
            )?;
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
            properties: JsObject::new(
                Some(self.intrinsic("Function.prototype")?),
                ObjectKind::Ordinary,
            ),
            receiver: arrow.then(|| f.receiver.clone()),
        })?;
        let (_, arity) = action(&f.unit, id).ok_or(Fault::Internal)?;
        let params = child(&f.unit, id, arity - 2)?;
        let (_, count) = action(&f.unit, params).ok_or(Fault::Internal)?;
        let mut length = 0;
        for i in 0..count {
            if !matches!(
                action(&f.unit, child(&f.unit, params, i)?),
                Some((Action::Parameter, 1))
            ) {
                break;
            }
            length += 1;
        }
        let name = if arity == 3 {
            V::text(&binding(&f.unit, child(&f.unit, id, 0)?)?)
        } else {
            V::text("")
        };
        self.function_metadata(key, length as f64, name)?;
        if !arrow {
            let prototype = self.plain()?;
            self.define_own(
                key,
                "prototype".into(),
                Property {
                    writable: true,
                    ..Property::fixed(V::Object(prototype))
                },
            )?;
            self.define_own(
                prototype,
                "constructor".into(),
                Property::hidden(V::Object(key)),
            )?;
        }
        if named {
            let name = binding(&f.unit, child(&f.unit, id, 0)?)?;
            self.define(env, name, V::Object(key), false, false)?;
        }
        Ok(V::Object(key))
    }

    fn host(&mut self, args: &[V], index: usize) -> Js<V> {
        let roots = self.root_set(&[]);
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
        Ok(value)
    }

    pub(super) fn call(
        &mut self,
        f: &mut Frame,
        construct: bool,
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
            4 => {
                let input = self.read(f.take()?)?;
                let iter = self.iterator(input)?;
                while let Some(v) = self.advance(&iter)? {
                    if f.stack.len() >= self.limits.operands {
                        return Err(Fault::Limit("argument list"));
                    }
                    v.trace(&mut |key| self.temporary.push(key));
                    f.stack.push(v);
                }
                f.index += 1;
            }
            3 => {
                self.calls -= 1;
                let completed = f.take();
                let result = self.finish_call(completed, f.index == 1, construct, &f.last)?;
                return f.result(result);
            }
            _ => return Err(Fault::Internal),
        }
        if f.index < n {
            let item = f.arg(f.index)?;
            if matches!(action(&f.unit, item), Some((Action::Spread, 1))) {
                return f.enter(child(&f.unit, item, 0)?, 4);
            }
            return f.eval(f.index, 2);
        }
        let receiver = match f.stack[0] {
            V::Ref {
                owner: Some(k),
                member: true,
                primitive,
                ..
            } => self.receiver(k, primitive)?,
            _ => V::Undefined,
        };
        let callee = f.stack[1].clone();
        let args = &f.stack[2..];
        if let V::Object(key) = callee
            && matches!(self.heap.get(key), Some(Cell::Function { .. }))
        {
            let (frame, expr) =
                self.function_frame(key, receiver, args, construct.then_some(key))?;
            f.last = frame.receiver.clone();
            f.index = usize::from(expr);
            f.phase = 3;
            self.calls += 1;
            return Ok(Move::Enter(frame));
        }
        let value = self.invoke(callee, receiver, args, construct)?;
        f.result(value)
    }

    fn finish_call(
        &mut self,
        completed: Js<V>,
        expression: bool,
        construct: bool,
        receiver: &V,
    ) -> Js<V> {
        let value = match completed {
            Err(Fault::Return(v)) => v,
            Err(e) => return Err(e),
            Ok(v) if expression => self.read(v)?,
            Ok(_) => V::Undefined,
        };
        if construct && !matches!(value, V::Object(_)) {
            Ok(receiver.clone())
        } else {
            Ok(value)
        }
    }

    // Accessors and built-ins can call script code. Keep their input and
    // output values live across collections, even in a suspended VM step.
    pub(super) fn invoke(&mut self, callee: V, receiver: V, args: &[V], construct: bool) -> Js<V> {
        let new_target = if construct { Some(callee.key()?) } else { None };
        self.invoke_target(callee, receiver, args, new_target)
    }
    pub(super) fn invoke_target(
        &mut self,
        callee: V,
        receiver: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        self.tick()?;
        if self.nested >= self.limits.nested_callbacks.min(16) || self.calls >= self.limits.calls {
            return Err(Fault::Limit("nested callbacks"));
        }
        let start = self.temporary.len();
        for v in [&callee, &receiver].into_iter().chain(args) {
            v.trace(&mut |k| self.temporary.push(k))
        }
        self.temporary.extend(new_target);
        self.nested += 1;
        let result = self.invoke_inner(callee, receiver, args, new_target);
        self.nested -= 1;
        self.temporary.truncate(start);
        if let Ok(v) | Err(Fault::Throw(v)) = &result {
            v.trace(&mut |k| self.temporary.push(k))
        }
        result
    }
    fn invoke_inner(
        &mut self,
        callee: V,
        receiver: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        let construct = new_target.is_some();
        let key = callee.key()?;
        match self.heap.get(key) {
            Some(Cell::Object(JsObject {
                kind:
                    ObjectKind::Bound {
                        target,
                        receiver: bound,
                        arguments,
                        constructor,
                    },
                ..
            })) => {
                if construct && !constructor {
                    return Err(Fault::Native(NativeError::Type, "Not a constructor"));
                }
                if args.len() + arguments.len() > self.limits.operands {
                    return Err(Fault::Limit("bound arguments"));
                }
                let mut joined = arguments.clone();
                joined.extend_from_slice(args);
                let actual = new_target.map(|k| if k == key { *target } else { k });
                self.invoke_target(V::Object(*target), bound.clone(), &joined, actual)
            }
            Some(Cell::Object(JsObject {
                kind: ObjectKind::Proxy { .. },
                ..
            })) => self.proxy_call(key, receiver, args, new_target),
            Some(Cell::Object(JsObject {
                kind: ObjectKind::FormatDate(state),
                ..
            })) if !construct => self.format_date(state.clone(), builtin::arg(args, 0), false),
            Some(Cell::Object(JsObject {
                kind: ObjectKind::FormatNumber(state),
                ..
            })) if !construct => self.format_number(state.clone(), builtin::arg(args, 0), false),
            Some(Cell::Object(JsObject {
                kind: ObjectKind::Compare(state),
                ..
            })) if !construct => self.compare_strings(state.clone(), args),
            Some(Cell::Object(JsObject {
                kind: ObjectKind::Revoker(_),
                ..
            })) if !construct => self.revoke(key),
            Some(Cell::Native(index, _)) if !construct => self.host(args, *index),
            Some(Cell::Object(JsObject {
                kind: ObjectKind::Builtin(id),
                ..
            })) => self.builtin(id, receiver, args, new_target),
            Some(Cell::Function { .. }) => {
                let (frame, expr) = self.function_frame(key, receiver, args, new_target)?;
                let this = frame.receiver.clone();
                let prior = self.calls;
                self.calls += 1;
                let completed = self.run_frame(frame);
                self.calls = prior;
                self.finish_call(completed, expr, construct, &this)
            }
            _ => Err(Fault::Native(NativeError::Type, "Value is not callable")),
        }
    }
    fn function_frame(
        &mut self,
        key: Key,
        this_arg: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<(Frame, bool)> {
        let (unit, id, parent, receiver) = match self.heap.get(key) {
            Some(Cell::Function {
                unit,
                id,
                env,
                receiver,
                ..
            }) => (unit.clone(), *id, *env, receiver.clone()),
            _ => return Err(Fault::Internal),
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
        let ordinary = receiver.is_none();
        let params = child(&unit, id, arity - 2)?;
        let body = child(&unit, id, arity - 1)?;
        let strict = unit.metadata().scopes[unit.blocks()[body as usize].scope].strict;
        let this = if let Some(new) = new_target {
            if receiver.is_some() {
                return Err(Fault::Native(
                    NativeError::Type,
                    "Arrow is not a constructor",
                ));
            }
            let proto = match self.get(new, "prototype")? {
                V::Object(k) => k,
                _ => self.intrinsic("Object.prototype")?,
            };
            V::Object(self.ordinary(Some(proto))?)
        } else if let Some(v) = receiver {
            v
        } else if !strict && this_arg.nullish() {
            V::Object(self.global)
        } else if !strict && !matches!(this_arg, V::Object(_)) {
            V::Object(self.box_value(this_arg)?)
        } else {
            this_arg
        };
        let env = self.extend(parent)?;
        // A pattern getter may call back into a script and trigger GC before
        // this frame has entered the VM.
        self.temporary.push(env);
        this.trace(&mut |k| self.temporary.push(k));
        let Some((Action::Parameters, count)) = action(&unit, params) else {
            return Err(Fault::Internal);
        };
        let mut simple = true;
        let mut defaults = false;
        // Reserve all names before any initializer runs. Later parameters
        // remain in the temporal dead zone while earlier ones initialize.
        for i in 0..count {
            self.tick()?;
            let param = child(&unit, params, i)?;
            let pattern = child(&unit, param, 0)?;
            let plain = matches!(action(&unit, param), Some((Action::Parameter, 1)))
                && matches!(action(&unit, pattern), Some((Action::Bind(_), _)));
            simple &= plain;
            defaults |= matches!(action(&unit, param), Some((Action::Parameter, 2)))
                || matches!(
                    action(&unit, pattern),
                    Some((Action::ArrayPattern | Action::ObjectPattern, _))
                );
            if plain {
                self.define(env, binding(&unit, pattern)?, V::Uninitialized, true, false)?;
            } else {
                for name in self.pattern_names(&unit, pattern)? {
                    self.define(env, name, V::Uninitialized, true, false)?;
                }
            }
        }
        if ordinary
            && (unit.arguments_used[unit.blocks()[body as usize].scope]
                || unit.arguments_used[unit.blocks()[params as usize].scope])
            && !self.environment(env)?.slots.contains_key("arguments")
        {
            let restricted = strict || !simple;
            let mut mapped = HashMap::new();
            if !restricted {
                // Only the last formal with a given name can be mapped,
                // even when the call omitted its corresponding argument.
                let mut seen = std::collections::HashSet::new();
                for i in (0..count).rev() {
                    self.tick()?;
                    let param = child(&unit, params, i)?;
                    let name = binding(&unit, child(&unit, param, 0)?)?;
                    if seen.insert(name.clone()) && i < args.len() {
                        mapped.insert(i as u32, (env, name));
                    }
                }
            }
            let object = self.arguments_object(key, args, restricted, mapped)?;
            self.define(env, "arguments".into(), V::Object(object), !strict, false)?;
        }
        let mut frame = Frame::new(unit.clone(), body, env, env, this);
        if let Some(new) = new_target {
            frame.new_target = V::Object(new)
        }
        for i in 0..count {
            let param = child(&unit, params, i)?;
            let mut target = child(&unit, param, 0)?;
            let value = match action(&unit, param) {
                Some((Action::RestParameter, 1)) => {
                    if matches!(action(&unit, target), Some((Action::RestBinding, 1))) {
                        target = child(&unit, target, 0)?;
                    }
                    self.array_of(args.iter().skip(i).cloned())?
                }
                Some((Action::Parameter, n)) => {
                    let value = args.get(i).cloned().unwrap_or(V::Undefined);
                    if n == 2 && value == V::Undefined {
                        self.parameter_default(frame.frame(child(&unit, param, 1)?))?
                    } else {
                        value
                    }
                }
                _ => return Err(Fault::Internal),
            };
            self.bind_pattern(&frame, target, value, |rt, name, v| {
                rt.define(env, name, v, true, false)
            })?;
        }
        if defaults {
            // A closure created by a default cannot see body declarations.
            frame.parameter_env = Some(env);
            frame.env = self.extend(env)?;
            frame.var_env = frame.env;
        }
        Ok((frame, expression))
    }
}

impl Runtime {
    fn parameter_default(&mut self, frame: Frame) -> Js<V> {
        // A default can call the same function before its body starts.
        if self.nested >= self.limits.nested_callbacks.min(16) || self.calls >= self.limits.calls {
            return Err(Fault::Limit("nested callbacks"));
        }
        self.nested += 1;
        let prior = self.calls;
        self.calls += 1;
        let result = self.run_frame(frame).and_then(|v| {
            v.trace(&mut |key| self.temporary.push(key));
            self.read(v)
        });
        self.calls = prior;
        self.nested -= 1;
        result
    }

    fn binding_default(&mut self, frame: &Frame, target: u32, value: V) -> Js<(u32, V)> {
        let unit = &frame.unit;
        if !matches!(action(unit, target), Some((Action::DefaultBinding, 2))) {
            return Ok((target, value));
        }
        let v = if value == V::Undefined {
            self.parameter_default(frame.frame(child(unit, target, 1)?))?
        } else {
            value
        };
        Ok((child(unit, target, 0)?, v))
    }

    pub(super) fn bind_pattern(
        &mut self,
        frame: &Frame,
        pattern: u32,
        value: V,
        mut initialize: impl FnMut(&mut Self, Rc<str>, V) -> Js<()>,
    ) -> Js<()> {
        // Keep nested object and iterator continuations off the Rust stack.
        // An iterator is on the stack only between successful steps, so a
        // throwing next/done/value does not close that iterator a second time.
        enum Task {
            Visit(u32, V),
            Object(u32, V, usize),
            Array(u32, Option<(V, V)>, usize),
        }
        use Task::*;
        let unit = &frame.unit;
        let mut work = vec![Visit(pattern, value)];
        let result = (|| -> Js<()> {
            while let Some(task) = work.pop() {
                self.tick()?;
                if work.len() >= self.limits.operands {
                    return Err(Fault::Limit("binding depth"));
                }
                match task {
                    Visit(target, v) => {
                        let (id, v) = self.binding_default(frame, target, v)?;
                        v.trace(&mut |key| self.temporary.push(key));
                        match action(unit, id) {
                            Some((Action::ObjectPattern, _)) => {
                                if v.nullish() {
                                    return Err(Fault::Native(
                                        NativeError::Type,
                                        "Nullish object binding",
                                    ));
                                }
                                work.push(Object(id, v, 0));
                            }
                            Some((Action::ArrayPattern, _)) => {
                                let iter = self.iterator(v)?;
                                iter.0.trace(&mut |key| self.temporary.push(key));
                                iter.1.trace(&mut |key| self.temporary.push(key));
                                work.push(Array(id, Some(iter), 0));
                            }
                            _ => initialize(self, binding(unit, id)?, v)?,
                        }
                    }
                    Object(id, receiver, index) => {
                        if index == action(unit, id).ok_or(Fault::Internal)?.1 {
                            continue;
                        }
                        let prop = child(unit, id, index)?;
                        if !matches!(
                            action(unit, prop),
                            Some((
                                Action::BindingProperty {
                                    computed: false,
                                    ..
                                },
                                2
                            ))
                        ) {
                            return Err(Fault::Unsupported("computed or rest binding property"));
                        }
                        let name = child(unit, prop, 0)?;
                        let Op::Constant(slot) = unit.blocks()[name as usize].code[0].op else {
                            return Err(Fault::Unsupported("binding property name"));
                        };
                        let name = self
                            .literal(&unit.constants()[slot as usize])?
                            .property_key()?;
                        let key = self.box_value(receiver.clone())?;
                        let v = self.get_with_receiver(key, &name, receiver.clone())?;
                        work.push(Object(id, receiver, index + 1));
                        work.push(Visit(child(unit, prop, 1)?, v));
                    }
                    Array(id, mut pending, index) => {
                        if index == action(unit, id).ok_or(Fault::Internal)?.1 {
                            if let Some(iter) = pending {
                                self.close_iterator(&iter)?;
                            }
                            continue;
                        }
                        let target = child(unit, id, index)?;
                        if matches!(action(unit, target), Some((Action::RestBinding, 1))) {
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
                            work.push(Visit(child(unit, target, 0)?, self.array_of(tail)?));
                            continue;
                        }
                        let skip = matches!(action(unit, target), Some((Action::Hole, 0)));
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
            // Close from the innermost iterator out. Preserve the original
            // throw completion unless a resource limit aborts the realm.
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

    fn arguments_object(
        &mut self,
        callee: Key,
        args: &[V],
        restricted: bool,
        mapped: HashMap<u32, (Key, Rc<str>)>,
    ) -> Js<Key> {
        let obj = self.plain()?;
        self.define_own(
            obj,
            "length".into(),
            Property::hidden(V::Number(args.len() as f64)),
        )?;
        for (i, v) in args.iter().enumerate() {
            self.tick()?;
            let value = if mapped.contains_key(&(i as u32)) {
                V::Undefined
            } else {
                v.clone()
            };
            self.property(obj, i.to_string().into(), value)?;
        }
        self.object_mut(obj)?.kind = ObjectKind::Arguments(mapped);
        let desc = if restricted {
            let throw = V::Object(self.intrinsic("%ThrowTypeError%")?);
            Property {
                configurable: false,
                enumerable: false,
                ..Property::accessor(throw.clone(), throw)
            }
        } else {
            Property::hidden(V::Object(callee))
        };
        self.define_own(obj, "callee".into(), desc)?;
        let iter = self.symbols.well_known("iterator")?;
        self.define_own(
            obj,
            iter.symbol_name().into(),
            Property::hidden(V::Object(self.intrinsic("Array.prototype.values")?)),
        )?;
        Ok(obj)
    }
}

impl Runtime {
    pub(super) fn pattern_names(&mut self, unit: &Bytecode, pattern: u32) -> Js<Vec<Rc<str>>> {
        let mut work = vec![pattern];
        let mut names = Vec::new();
        while let Some(id) = work.pop() {
            if matches!(action(unit, id), Some((Action::DefaultBinding, 2))) {
                work.push(child(unit, id, 0)?);
            } else if let Some((Action::ArrayPattern | Action::RestBinding, count)) =
                action(unit, id)
            {
                for i in (0..count).rev() {
                    self.tick()?;
                    let target = child(unit, id, i)?;
                    if !matches!(action(unit, target), Some((Action::Hole, 0))) {
                        work.push(target);
                    }
                }
            } else if let Some((Action::ObjectPattern, count)) = action(unit, id) {
                for i in (0..count).rev() {
                    self.tick()?;
                    let prop = child(unit, id, i)?;
                    if !matches!(
                        action(unit, prop),
                        Some((
                            Action::BindingProperty {
                                computed: false,
                                ..
                            },
                            2
                        ))
                    ) {
                        return Err(Fault::Unsupported("computed or rest binding property"));
                    }
                    work.push(child(unit, prop, 1)?);
                }
            } else {
                names.push(binding(unit, id)?);
            }
        }
        Ok(names)
    }
}

impl Runtime {
    pub(super) fn function_metadata(&mut self, key: Key, length: f64, name: V) -> Js<()> {
        for (field, value) in [("length", V::Number(length)), ("name", name)] {
            self.define_own(
                key,
                field.into(),
                Property {
                    configurable: true,
                    ..Property::fixed(value)
                },
            )?;
        }
        Ok(())
    }
    pub(super) fn bind_function(&mut self, callee: V, args: &[V]) -> Js<V> {
        if !self.callable(&callee) {
            return Err(Fault::Native(NativeError::Type, "Expected callable target"));
        }
        let target = callee.key()?;
        let proto = self.prototype(target)?;
        let constructor = self.constructor(target);
        let arguments = args.get(1..).unwrap_or_default();
        let kind = ObjectKind::Bound {
            target,
            receiver: builtin::arg(args, 0),
            arguments: arguments.to_vec(),
            constructor,
        };
        let key = self.alloc(Cell::Object(JsObject::new(proto, kind)))?;
        let length = if self.own(target, "length")?.is_some()
            && let V::Number(n) = self.get(target, "length")?
        {
            (n.trunc() - arguments.len() as f64).max(0.)
        } else {
            0.
        };
        let name = self.get(target, "name")?;
        let name = if matches!(name, V::String(_)) {
            self.concat(&V::text("bound "), &name)?
        } else {
            V::text("bound ")
        };
        self.function_metadata(key, length, name)?;
        Ok(V::Object(key))
    }
}

impl Runtime {
    // Compile a declaration but instantiate only its closure. Never execute the
    // wrapper as a script or install its name in the global environment.
    pub(super) fn dynamic_function(&mut self, args: &[V], new_target: Option<Key>) -> Js<V> {
        let syntax = || Fault::Native(NativeError::Syntax, "Invalid Function constructor source");
        let (body, params) = args
            .split_last()
            .map_or((None, &[][..]), |(body, params)| (Some(body), params));
        let mut units = Vec::new();
        let mut append = |rt: &mut Self, text: &[u16]| -> Js<usize> {
            rt.charge_text(text.len())?;
            if text.len() > super::super::MAX_CODE_UNITS.saturating_sub(units.len()) {
                return Err(Fault::Limit("function source"));
            }
            units.extend_from_slice(text);
            Ok(units.len())
        };
        append(
            self,
            &"function anonymous(".encode_utf16().collect::<Vec<_>>(),
        )?;
        for (index, param) in params.iter().enumerate() {
            self.tick()?;
            if index != 0 {
                append(self, &[u16::from(b',')])?;
            }
            let V::String(text) = self.text_value(param.clone())? else {
                return Err(Fault::Internal);
            };
            append(self, &text)?;
        }
        let start = append(self, &"\n) ".encode_utf16().collect::<Vec<_>>())?;
        append(self, &[u16::from(b'{'), u16::from(b'\n')])?;
        if let Some(body) = body {
            let V::String(text) = self.text_value(body.clone())? else {
                return Err(Fault::Internal);
            };
            append(self, &text)?;
        }
        let end = append(self, &[u16::from(b'\n'), u16::from(b'}')])?;
        let source = Source::from_utf16(&units).map_err(|_| Fault::Limit("function source"))?;
        let unit = compile(&source, Goal::Script).map_err(|e| match e {
            Error::Syntax { .. } => syntax(),
            Error::Limit { resource, .. } => Fault::Limit(resource),
            _ => Fault::Internal,
        })?;
        self.interrupt()?;
        // Reject parameters or a body that consumed the generated delimiters.
        // A valid wrapper has one declaration whose body spans exactly the
        // braces we supplied. Source spans count original UTF-16 code units.
        let Some(Op::Eval(id)) = unit.blocks()[0].code.get(1).map(|i| &i.op) else {
            return Err(syntax());
        };
        let id = *id;
        if !matches!(
            action(&unit, id),
            Some((
                Action::Function {
                    declaration: true,
                    ..
                },
                3
            ))
        ) {
            return Err(syntax());
        }
        let body = child(&unit, id, 2)?;
        if unit.blocks()[body as usize].code[0].span != (start as u32..end as u32) {
            return Err(syntax());
        }
        let mut proto = self.intrinsic("Function.prototype")?;
        if let Some(target) = new_target
            && let V::Object(key) = self.get(target, "prototype")?
        {
            proto = key;
        }
        self.temporary.push(proto);
        let frame = Frame::new(
            Rc::new(unit),
            0,
            self.lexical,
            self.global,
            V::Object(self.global),
        );
        let function = self.closure(&frame, id, false)?;
        self.object_mut(function.key()?)?.proto = Some(proto);
        Ok(function)
    }
}

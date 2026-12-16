use super::*;
use vm::{action, child};

// Weak ownership keeps the allocation identity unique without retaining
// source text once the last function and frame for this unit disappear.
pub(super) type TemplateSites = HashMap<(usize, u32), (std::rc::Weak<Bytecode>, Key)>;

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
                    Action::Class {
                        declaration: true,
                        named: true,
                        ..
                    },
                    _,
                )) if direct => {
                    names.insert(binding(unit, child(unit, id, 0)?)?, (true, true));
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
            if f.eval_code && !lexical {
                // Sloppy eval cannot introduce a var across a lexical
                // declaration. Check before publishing any new slots.
                let mut scope = f.env;
                while scope != self.global {
                    let record = self.environment(scope)?;
                    if record
                        .slots
                        .get(name)
                        .is_some_and(|slot| slot.lexical || scope != f.var_env)
                    {
                        return Err(Fault::Native(
                            NativeError::Syntax,
                            "Conflicting eval declaration",
                        ));
                    }
                    if scope == f.var_env {
                        break;
                    }
                    scope = record.outer.ok_or(Fault::Internal)?;
                }
            }
            if shadows_arguments && name.as_ref() == "arguments" {
                continue;
            }
            if f.env == self.lexical
                && *lexical
                && self
                    .object(self.global)?
                    .fields()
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
                let missing = !global.fields().contains_key(&name);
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
                        deletable: f.eval_code && !lexical,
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
                && self.object(target)?.fields().get(&name).is_some_and(|p| {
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
                        configurable: slot.deletable,
                        ..Property::data(slot.value)
                    },
                );
            } else {
                self.env_mut(env)?.slots.insert(name, slot);
            }
        }
        for (name, value) in closures {
            if target == self.global {
                let configurable = f.eval_code
                    && self
                        .object(target)?
                        .fields()
                        .get(&name)
                        .is_none_or(|p| p.configurable);
                self.object_mut(target)?.insert(
                    name,
                    Property {
                        configurable,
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

    // Class names must be in place before static initializers execute.
    pub(super) fn initializer_frame(
        &mut self,
        f: &Frame,
        mut expr: u32,
        pattern: u32,
    ) -> Js<Frame> {
        let unit = &f.unit;
        while let Some(Op::Forward(id)) = unit.blocks()[expr as usize].code.first().map(|i| &i.op) {
            self.tick()?;
            expr = *id;
        }
        let mut frame = f.frame(expr);
        if matches!(
            action(unit, expr),
            Some((Action::Class { named: false, .. }, _))
        ) {
            frame.inferred_name = match unit.blocks()[pattern as usize].code[0].op {
                Op::Resolve(slot) => Some(unit.names()[slot as usize].spelling.as_str().into()),
                _ if matches!(action(unit, pattern), Some((Action::Bind(_), _))) => {
                    Some(binding(unit, pattern)?)
                }
                _ => None,
            };
        }
        Ok(frame)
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
            let name = match unit.blocks()[pattern as usize].code[0].op {
                Op::Resolve(slot) => unit.names()[slot as usize].spelling.as_str().into(),
                _ => binding(unit, pattern)?,
            };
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

    // The legacy accessor is available only on ordinary non-strict functions.
    // Stop at the immediate caller, including strict and eval boundaries.
    pub(super) fn legacy_caller(&self, this: V) -> Js<V> {
        let key = this.key()?;
        let eligible = |k: Key| {
            matches!(self.heap.get(k), Some(Cell::Function { properties, .. })
                if matches!(properties.kind, ObjectKind::SloppyFunction))
        };
        if !eligible(key) {
            return Err(Fault::Native(NativeError::Type, "Restricted caller"));
        }
        let mut active = false;
        for frame in self.frames[self.visible_from..].iter().rev() {
            if frame.eval_code || frame.id == 0 {
                break;
            }
            if let Some(callee) = frame.callee {
                if active {
                    return Ok(if eligible(callee) {
                        V::Object(callee)
                    } else {
                        V::Null
                    });
                }
                active = callee == key;
            }
        }
        Ok(V::Null)
    }
    pub(super) fn closure(&mut self, f: &Frame, id: u32, arrow: bool) -> Js<V> {
        self.make_closure(f, id, arrow, None)
    }
    pub(super) fn make_closure(
        &mut self,
        f: &Frame,
        id: u32,
        arrow: bool,
        method_source: Option<u32>,
    ) -> Js<V> {
        let method = method_source.is_some();
        let (asynchronous, generator) = match action(&f.unit, id) {
            Some((
                Action::Function {
                    asynchronous,
                    generator,
                    ..
                },
                _,
            )) => (*asynchronous, *generator),
            Some((Action::Arrow { asynchronous, .. }, _)) => (*asynchronous, false),
            _ => (false, false),
        };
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
            source_id: method_source.unwrap_or(id),
            env,
            properties: JsObject::new(
                Some(self.intrinsic(if asynchronous && generator {
                    "AsyncGeneratorFunction.prototype"
                } else if asynchronous {
                    "AsyncFunction.prototype"
                } else if generator {
                    "GeneratorFunction.prototype"
                } else {
                    "Function.prototype"
                })?),
                if generator {
                    ObjectKind::GeneratorFunction { asynchronous }
                } else if arrow {
                    ObjectKind::Arrow(f.new_target.clone(), asynchronous)
                } else if asynchronous {
                    ObjectKind::AsyncFunction
                } else if method {
                    ObjectKind::Method
                } else {
                    ObjectKind::Ordinary
                },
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
        if !generator && !asynchronous && !arrow && !method {
            let body = child(&f.unit, id, arity - 1)?;
            if !f.unit.metadata().scopes[f.unit.blocks()[body as usize].scope].strict {
                self.object_mut(key)?.kind = ObjectKind::SloppyFunction;
                let getter = V::Object(self.intrinsic("Function.legacyCaller")?);
                self.define_own(
                    key,
                    "caller".into(),
                    Property {
                        configurable: false,
                        enumerable: false,
                        ..Property::accessor(getter, V::Undefined)
                    },
                )?;
            }
        }
        if generator || (!asynchronous && !arrow && !method) {
            let prototype = if generator {
                self.ordinary(Some(self.intrinsic(if asynchronous {
                    "AsyncGenerator.prototype"
                } else {
                    "Generator.prototype"
                })?))?
            } else {
                self.plain()?
            };
            self.define_own(
                key,
                "prototype".into(),
                Property {
                    writable: true,
                    ..Property::fixed(V::Object(prototype))
                },
            )?;
            if !generator {
                self.define_own(
                    prototype,
                    "constructor".into(),
                    Property::hidden(V::Object(key)),
                )?;
            }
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

    fn template_site(&mut self, unit: &Rc<Bytecode>, id: u32, count: usize) -> Js<Key> {
        let site = (Rc::as_ptr(unit) as usize, id);
        if let Some((_, key)) = self.templates.get(&site) {
            return Ok(*key);
        }
        let cooked = self.array()?;
        let raw = self.array()?;
        for index in (0..count).step_by(2) {
            self.tick()?;
            let block = child(unit, id, index)?;
            let Op::Constant(slot) = unit.blocks()[block as usize].code[0].op else {
                return Err(Fault::Internal);
            };
            let constant = &unit.constants()[slot as usize];
            let Constant::Template { raw: source, .. } = constant else {
                return Err(Fault::Internal);
            };
            let value = self.literal(constant)?;
            self.charge_text(source.len())?;
            // Raw parts preserve escapes but normalize CR and CRLF to LF.
            let mut text = Vec::with_capacity(source.len());
            let mut units = source.iter().copied().peekable();
            while let Some(c) = units.next() {
                if c == 13 {
                    units.next_if_eq(&10);
                    text.push(10);
                } else {
                    text.push(c);
                }
            }
            for (array, item) in [(raw, V::String(text.into())), (cooked, value)] {
                self.define_own(
                    array,
                    (index / 2).to_string().into(),
                    Property {
                        enumerable: true,
                        ..Property::fixed(item)
                    },
                )?;
            }
        }
        self.define_own(cooked, "raw".into(), Property::fixed(V::Object(raw)))?;
        for array in [raw, cooked] {
            self.define_descriptor(
                array,
                "length".into(),
                reflect::Descriptor {
                    writable: Some(false),
                    ..Default::default()
                },
            )?;
            self.prevent_extensions(array)?;
        }
        self.templates.insert(site, (Rc::downgrade(unit), cooked));
        Ok(cooked)
    }

    pub(super) fn call(
        &mut self,
        f: &mut Frame,
        construct: bool,
        n: usize,
        optional: bool,
    ) -> Js<Move> {
        let template = if matches!(action(&f.unit, f.id), Some((Action::Tag, _))) {
            let id = f.arg(1)?;
            let Some((Action::Template, count)) = action(&f.unit, id) else {
                return Err(Fault::Internal);
            };
            Some((id, count))
        } else {
            None
        };
        match f.phase {
            0 if classes::is_super(f)? => {
                let class = self.class_slot(f.env, classes::CONSTRUCTOR)?.key()?;
                let parent = self.prototype(class)?.map_or(V::Null, V::Object);
                f.stack.push(V::Undefined);
                f.stack.push(parent);
                f.index = 1;
            }
            0 => return f.eval(0, 1),
            1 => {
                let r = f.take()?;
                let callee = self.read(r.clone())?;
                if optional && callee.nullish() {
                    return Err(Fault::ShortCircuit);
                }
                f.stack.push(r);
                f.stack.push(callee);
                if let Some((id, count)) = template {
                    f.stack
                        .push(V::Object(self.template_site(&f.unit, id, count)?));
                }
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
        if let Some((id, count)) = template {
            let index = 2 * f.index - 1;
            if index < count {
                return f.enter(child(&f.unit, id, index)?, 2);
            }
        } else if f.index < n {
            let item = f.arg(f.index)?;
            if matches!(action(&f.unit, item), Some((Action::Spread, 1))) {
                return f.enter(child(&f.unit, item, 0)?, 4);
            }
            return f.eval(f.index, 2);
        }
        if classes::is_super(f)? {
            let value = self.super_call(f, &f.stack[2..])?;
            return f.result(value);
        }
        let receiver = match f.stack[0] {
            V::Private { owner: Some(k), .. } => V::Object(k),
            V::Ref {
                super_this: Some(ref v),
                ..
            } => (**v).clone(),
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
        if !construct
            && template.is_none()
            && !optional
            && callee == V::Object(self.intrinsic("eval")?)
            && f.eval_identifier()?
        {
            let result = self.evaluate_text(builtin::arg(args, 0), Some(f))?;
            return f.result(result);
        }
        if let V::Object(key) = callee
            && self.heap.realm_of(key) == Some(self.heap.realm)
            && matches!(self.heap.get(key), Some(Cell::Function { .. }))
            && !matches!(&self.object(key)?.kind,ObjectKind::Class(c) if c.default)
            && !self.is_async_callable(key)?
        {
            let (frame, expr) =
                self.function_frame(key, receiver, args, construct.then_some(key))?;
            if let ObjectKind::GeneratorFunction { asynchronous } = self.object(key)?.kind {
                return f.result(self.create_generator(key, frame, asynchronous)?);
            }
            f.last = frame.receiver.clone();
            f.index = usize::from(expr);
            f.phase = 3;
            self.calls += 1;
            return Ok(Move::Enter(frame));
        }
        let value = self.invoke(callee, receiver, args, construct)?;
        f.result(value)
    }

    fn is_async_callable(&self, key: Key) -> Js<bool> {
        Ok(matches!(
            self.object(key)?.kind,
            ObjectKind::AsyncFunction | ObjectKind::Arrow(_, true)
        ))
    }

    pub(super) fn finish_call(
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
            if matches!(receiver, V::Ref { .. }) && value != V::Undefined {
                return Err(Fault::Native(
                    NativeError::Type,
                    "Derived constructor returned a primitive",
                ));
            }
            self.read(receiver.clone())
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
        self.admit_callback()?;
        self.invoke_admitted(callee, receiver, args, new_target)
    }

    pub(super) fn admit_callback(&mut self) -> Js<()> {
        self.tick()?;
        if self.nested >= self.limits.nested_callbacks.min(16) || self.calls >= self.limits.calls {
            return Err(Fault::Limit("nested callbacks"));
        }
        Ok(())
    }

    // Only after admit_callback succeeds. Registry cleanup commits the
    // removal of its record between admission and dispatch.
    pub(super) fn invoke_admitted(
        &mut self,
        callee: V,
        receiver: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        let start = self.temporary.len();
        for v in [&callee, &receiver].into_iter().chain(args) {
            v.trace(&mut |k| self.temporary.push(k))
        }
        self.temporary.extend(new_target);
        self.nested += 1;
        // Proxies and bound functions dispatch to their targets themselves.
        // Their own validation errors belong to the caller.
        let owner = match &callee {
            V::Object(key)
                if self.callable(&callee)
                    && !matches!(
                        self.object(*key).map(|o| &o.kind),
                        Ok(ObjectKind::Proxy { .. } | ObjectKind::Bound { .. })
                    ) =>
            {
                self.heap.realm_of(*key).unwrap_or(self.heap.realm)
            }
            _ => self.heap.realm,
        };
        let caller = self.heap.realm;
        let result = self.in_realm(owner, |rt| {
            rt.invoke_inner(callee, receiver, args, new_target, caller)
        });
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
        caller: usize,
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
                kind: ObjectKind::AutoAccessor { token, set },
                ..
            })) if !construct => {
                let owner = receiver.key().ok();
                if *set {
                    self.write_private(owner, *token, builtin::arg(args, 0))?;
                    Ok(V::Undefined)
                } else {
                    self.read_private(owner, *token)
                }
            }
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
                kind: ObjectKind::WrappedFunction(target),
                ..
            })) if !construct => self.call_wrapped(*target, receiver, args),
            Some(Cell::Object(JsObject {
                kind: ObjectKind::Revoker(_),
                ..
            })) if !construct => self.revoke(key),
            Some(Cell::Object(JsObject {
                kind: ObjectKind::PromiseFunction(f),
                ..
            })) if !construct => self.promise_call(f.clone(), args),
            Some(Cell::Native(index, _)) if !construct => self.host(args, *index),
            Some(Cell::Object(JsObject {
                kind: ObjectKind::Builtin(id, _),
                ..
            })) => self.builtin(id, receiver, args, new_target),
            Some(Cell::Function {
                properties:
                    JsObject {
                        kind: ObjectKind::Class(c),
                        ..
                    },
                ..
            }) if c.default => self.default_constructor(key, c.clone(), args, new_target),
            Some(Cell::Function { .. }) if !construct && self.is_async_callable(key)? => {
                self.call_async(key, receiver, args)
            }
            Some(Cell::Function { .. }) => {
                let (frame, expr) = self.function_frame(key, receiver, args, new_target)?;
                if let ObjectKind::GeneratorFunction { asynchronous } = self.object(key)?.kind {
                    return self.create_generator(key, frame, asynchronous);
                }
                let this = frame.receiver.clone();
                let prior = self.calls;
                self.calls += 1;
                let completed = self.run_frame(frame);
                self.calls = prior;
                // [[Construct]] restores the caller before checking the return
                // value and reading a derived constructor's this binding.
                // Exceptions from the body still belong to the callee.
                if construct && matches!(completed, Ok(_) | Err(Fault::Return(_))) {
                    self.in_realm(caller, |rt| rt.finish_call(completed, expr, true, &this))
                } else {
                    self.finish_call(completed, expr, construct, &this)
                }
            }
            _ => Err(Fault::Native(NativeError::Type, "Value is not callable")),
        }
    }
    pub(super) fn function_frame(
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
        if new_target.is_some() && !self.constructor(key) {
            return Err(Fault::Native(
                NativeError::Type,
                "Function is not a constructor",
            ));
        }
        let (expression, arity) = match action(&unit, id) {
            Some((Action::Arrow { expression, .. }, arity)) => (*expression, arity),
            Some((Action::Function { .. }, arity)) => (false, arity),
            _ => return Err(Fault::Internal),
        };
        let ordinary = receiver.is_none();
        let params = child(&unit, id, arity - 2)?;
        let body = child(&unit, id, arity - 1)?;
        let strict = unit.metadata().scopes[unit.blocks()[body as usize].scope].strict;
        let class = match &self.object(key)?.kind {
            ObjectKind::Class(c) => Some(c.clone()),
            _ => None,
        };
        if class.is_some() && new_target.is_none() {
            return Err(classes::needs_new());
        }
        let env = self.extend(parent)?;
        self.temporary.push(env);
        if ordinary {
            self.env_mut(env)?.eval_context = Some(if class.as_ref().is_some_and(|c| c.derived) {
                eval::Context::Derived
            } else if class.is_some()
                || matches!(self.heap.get(key), Some(Cell::Function {source_id,..}) if *source_id != id)
            {
                eval::Context::Method
            } else {
                eval::Context::Function
            });
        }
        let this = if class.as_ref().is_some_and(|c| c.derived) {
            self.define(
                env,
                classes::CONSTRUCTOR.into(),
                V::Object(key),
                false,
                false,
            )?;
            self.define(env, classes::THIS.into(), V::Uninitialized, true, false)?;
            self.resolve(env, classes::THIS, true)?
        } else if let Some(new) = new_target {
            let proto = self.constructor_prototype(new, "Object")?;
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
        // A pattern getter may call back into a script and trigger GC before
        // this frame has entered the VM.
        this.trace(&mut |k| self.temporary.push(k));
        if let Some(c) = class
            && !c.derived
        {
            self.initialize_fields(key, &c, this.key()?)?;
        }
        let Some((Action::Parameters, count)) = action(&unit, params) else {
            return Err(Fault::Internal);
        };
        let mut simple = true;
        let mut defaults = false;
        for i in 0..count {
            let param = child(&unit, params, i)?;
            let pattern = child(&unit, param, 0)?;
            defaults |= matches!(action(&unit, param), Some((Action::Parameter, 2)))
                || matches!(
                    action(&unit, pattern),
                    Some((Action::ArrayPattern | Action::ObjectPattern, _))
                );
            if defaults {
                break;
            }
        }
        // Sloppy eval in a default initializer declares variables outside
        // the parameter record. It cannot redeclare a parameter there.
        let var_env = env;
        let env = if defaults && !strict {
            let inner = self.extend(env)?;
            self.temporary.push(inner);
            inner
        } else {
            env
        };
        // Reserve all names before any initializer runs. Later parameters
        // remain in the temporal dead zone while earlier ones initialize.
        for i in 0..count {
            self.tick()?;
            let param = child(&unit, params, i)?;
            let pattern = child(&unit, param, 0)?;
            let plain = matches!(action(&unit, param), Some((Action::Parameter, 1)))
                && matches!(action(&unit, pattern), Some((Action::Bind(_), _)));
            simple &= plain;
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
        let mut frame = Frame::new(unit.clone(), body, env, var_env, this);
        frame.callee = Some(key);
        if let Some(new) = new_target {
            frame.new_target = V::Object(new)
        } else if let ObjectKind::Arrow(target, _) = &self.object(key)?.kind {
            frame.new_target = target.clone()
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
                        let expr = child(&unit, param, 1)?;
                        let init = self.initializer_frame(&frame, expr, target)?;
                        let value = self.pattern_expression(init, true)?;
                        if matches!(action(&unit, target), Some((Action::Bind(_), _))) {
                            self.name_initializer(&unit, expr, target, &value)?;
                        }
                        value
                    } else {
                        value
                    }
                }
                _ => return Err(Fault::Internal),
            };
            self.bind_parameter(&frame, target, value)?;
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
                    let target = match action(unit, prop) {
                        Some((Action::BindingProperty { .. }, 2)) => child(unit, prop, 1)?,
                        Some((Action::RestBinding, 1)) => child(unit, prop, 0)?,
                        _ => return Err(Fault::Internal),
                    };
                    work.push(target);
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
        self.copy_function_metadata(key, target, Some(arguments.len()))?;
        Ok(V::Object(key))
    }

    pub(super) fn copy_function_metadata(
        &mut self,
        key: Key,
        target: Key,
        bound: Option<usize>,
    ) -> Js<()> {
        let length = if self.own(target, "length")?.is_some()
            && let V::Number(n) = self.get(target, "length")?
        {
            (n.trunc() - bound.unwrap_or_default() as f64).max(0.)
        } else {
            0.
        };
        let name = self.get(target, "name")?;
        let mut name = if matches!(name, V::String(_)) {
            name
        } else {
            V::text("")
        };
        if bound.is_some() {
            name = self.concat(&V::text("bound "), &name)?;
        }
        self.function_metadata(key, length, name)
    }
}

impl Runtime {
    // Compile a declaration but instantiate only its closure. Never execute the
    // wrapper as a script or install its name in the global environment.
    pub(super) fn dynamic_function(
        &mut self,
        args: &[V],
        new_target: Option<Key>,
        constructor: &str,
    ) -> Js<V> {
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
        let (prefix, prototype) = match constructor {
            "Function" => ("function anonymous(", "Function.prototype"),
            "GeneratorFunction" => ("function* anonymous(", "GeneratorFunction.prototype"),
            "AsyncFunction" => ("async function anonymous(", "AsyncFunction.prototype"),
            "AsyncGeneratorFunction" => (
                "async function* anonymous(",
                "AsyncGeneratorFunction.prototype",
            ),
            _ => return Err(Fault::Internal),
        };
        append(self, &prefix.encode_utf16().collect::<Vec<_>>())?;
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
        let proto = if let Some(target) = new_target {
            self.constructor_prototype(target, constructor)?
        } else {
            self.intrinsic(prototype)?
        };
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

// A static method's source begins at the method definition. The class
// element span also contains the modifier and intervening trivia.
fn after_static(text: &[u16]) -> Js<&[u16]> {
    let mut rest = text
        .strip_prefix(&[115, 116, 97, 116, 105, 99])
        .ok_or(Fault::Internal)?;
    loop {
        match rest {
            [c, tail @ ..] if strings::whitespace(*c) => rest = tail,
            [47, 47, tail @ ..] => {
                let i = tail
                    .iter()
                    .position(|c| matches!(c, 10 | 13 | 0x2028 | 0x2029))
                    .ok_or(Fault::Internal)?;
                rest = &tail[i..];
            }
            [47, 42, tail @ ..] => {
                let i = tail
                    .windows(2)
                    .position(|pair| pair == [42, 47])
                    .ok_or(Fault::Internal)?;
                rest = &tail[i + 2..];
            }
            _ => return Ok(rest),
        }
    }
}

impl Runtime {
    pub(super) fn function_source(&mut self, this: V) -> Js<V> {
        if !self.callable(&this) {
            return Err(Fault::Native(
                NativeError::Type,
                "Expected a callable receiver",
            ));
        }
        let name = match self.heap.get(this.key()?) {
            Some(Cell::Function {
                unit, source_id, ..
            }) => {
                let unit = unit.clone();
                let mut source = unit.source_text(*source_id).ok_or(Fault::Internal)?;
                if matches!(
                    action(&unit, *source_id),
                    Some((
                        Action::Method {
                            is_static: true,
                            ..
                        },
                        _
                    ))
                ) {
                    source = after_static(source)?;
                }
                return self.copied(source);
            }
            Some(Cell::Object(JsObject {
                kind: ObjectKind::Builtin(_, name),
                ..
            })) => name.as_ref(),
            // Bound functions and callable proxies have no source text.
            // Reading the public name could invoke a user-defined trap.
            _ => "",
        };
        let text = format!("function {name}() {{ [native code] }}");
        self.charge_text(text.encode_utf16().count())?;
        Ok(V::text(&text))
    }
}

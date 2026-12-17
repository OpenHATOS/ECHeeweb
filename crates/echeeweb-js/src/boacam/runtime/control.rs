use super::*;
use oxc_ast::ast::VariableDeclarationKind as Kind;
use patterns::Mode;
use vm::{action, child};

impl Runtime {
    pub(super) fn deferred(&mut self, f: &mut Frame, a: &Action, n: usize) -> Js<Move> {
        use Action::*;
        match a {
            Class {
                declaration,
                named,
                extends,
            } => self.evaluate_class(f, *declaration, *named, *extends),
            Block | FunctionBody | StaticBlock => {
                if f.phase == 0 {
                    let function = matches!(a, FunctionBody | StaticBlock);
                    if !function {
                        f.env = self.extend(f.env)?;
                    }
                    self.prepare(f, function)?;
                } else {
                    let v = f.take().map_err(|e| e.update_empty(&f.last))?;
                    if v != V::Empty {
                        f.last = v;
                    }
                    f.index += 1;
                }
                if f.index < n {
                    f.eval(f.index, 1)
                } else {
                    f.result(f.last.clone())
                }
            }
            Await => match f.phase {
                0 => f.eval(0, 1),
                1 => {
                    let value = self.read(f.take()?)?;
                    f.phase = 2;
                    self.await_value(value)
                }
                _ => {
                    let value = f.take()?;
                    f.result(value)
                }
            },
            Yield { delegate } => self.yield_expression(f, *delegate, n),
            With => match f.phase {
                0 => f.eval(0, 1),
                1 => {
                    let value = self.read(f.take()?)?;
                    let object = self.box_value(value)?;
                    f.env = self.extend(f.env)?;
                    self.env_mut(f.env)?.with_object = Some(object);
                    f.eval(1, 2)
                }
                _ => {
                    let v = f.take().map_err(|e| e.update_empty(&V::Undefined))?;
                    f.result(if v == V::Empty { V::Undefined } else { v })
                }
            },
            Declare(kind) => self.declare(f, *kind, n),
            Function {
                declaration: true, ..
            } => f.result(V::Empty),
            Function { .. } | Arrow { .. } => {
                let closure = self.closure(f, f.id, matches!(a, Arrow { .. }))?;
                f.result(closure)
            }
            Call { optional } => self.call(f, false, n, *optional),
            Construct => self.call(f, true, n, false),
            Tag => self.call(f, false, n, false),
            Assign(op) => {
                self.assignment(f, op.as_str(), op.to_binary_operator().map(|x| x.as_str()))
            }
            Update { operator, prefix } => {
                if f.phase == 0 {
                    return f.eval(0, 1);
                }
                let target = self.member_key(f.take()?)?;
                let v = self.read(target.clone())?;
                let v = self.primitive(v, "number")?;
                let (old, one) = if matches!(v, V::Big(_)) {
                    (v, V::big(ibig::IBig::from(1)))
                } else {
                    (V::Number(v.number()?), V::Number(1.))
                };
                let new = self.binary(
                    if operator.as_str() == "++" { "+" } else { "-" },
                    &old,
                    &one,
                )?;
                self.write(&target, new.clone())?;
                f.result(if *prefix { new } else { old })
            }
            UnaryReference(op) => {
                if f.phase == 0 {
                    return f.eval(0, 1);
                }
                let target = f.take()?;
                let value = if op.as_str() == "typeof" {
                    let name = if matches!(
                        target,
                        V::Ref {
                            owner: None,
                            member: false,
                            ..
                        }
                    ) {
                        "undefined"
                    } else {
                        match self.read(target)? {
                            V::Undefined => "undefined",
                            V::Symbol(_) => "symbol",
                            V::Big(_) => "bigint",
                            V::Number(_) => "number",
                            V::String(_) => "string",
                            V::Bool(_) => "boolean",
                            v if self.callable(&v) => "function",
                            _ => "object",
                        }
                    };
                    V::text(name)
                } else {
                    if matches!(
                        &target,
                        V::Ref {
                            super_this: Some(_),
                            ..
                        }
                    ) {
                        return Err(Fault::Native(
                            NativeError::Reference,
                            "Cannot delete super property",
                        ));
                    }
                    let deleted = match self.member_key(target)? {
                        V::Ref {
                            owner: Some(k),
                            name,
                            ..
                        } => match self.heap.get_mut(k) {
                            Some(Cell::Object(_) | Cell::Function { .. } | Cell::Native(..)) => {
                                self.delete_property(k, &name)?
                            }
                            Some(Cell::Environment(env)) => {
                                if env.slots.get(&name).is_some_and(|s| s.deletable) {
                                    env.slots.remove(&name);
                                    true
                                } else {
                                    false
                                }
                            }
                            _ => return Err(Fault::Internal),
                        },
                        _ => true,
                    };
                    if !deleted && f.strict() {
                        return Err(Fault::Native(
                            NativeError::Type,
                            "Non-configurable property",
                        ));
                    }
                    V::Bool(deleted)
                };
                f.result(value)
            }
            While | DoWhile | For { .. } => self.iterate(f, a),
            ForIn => self.for_each(f, false, false),
            ForOf { asynchronous } => self.for_each(f, true, *asynchronous),
            Switch => self.switch_statement(f, n),
            Break | Continue => {
                let label = if n == 0 {
                    None
                } else {
                    if f.phase == 0 {
                        return f.eval(0, 1);
                    }
                    Some(f.take()?.display().into())
                };
                Err(if matches!(a, Break) {
                    Fault::Break(label, V::Empty)
                } else {
                    Fault::Continue(label, V::Empty)
                })
            }
            Label => match f.phase {
                0 => f.eval(0, 1),
                1 => {
                    let label: Rc<str> = f.take()?.display().into();
                    f.labels.push(label);
                    f.phase = 2;
                    let mut inner = f.frame(f.arg(1)?);
                    inner.labels = f.labels.clone();
                    Ok(Move::Enter(inner))
                }
                _ => match f.take() {
                    Err(Fault::Break(Some(name), value)) if f.labels.contains(&name) => {
                        f.result(value)
                    }
                    result => f.result(result?),
                },
            },
            Try { catch, finally } => self.try_statement(f, *catch, *finally),
            Template => {
                if f.phase == 0 {
                    f.last = V::text("");
                } else {
                    let item = self.read(f.take()?)?;
                    let item = self.text_value(item)?;
                    f.last = self.concat(&f.last, &item)?;
                    f.index += 1;
                }
                if f.index < n {
                    f.eval(f.index, 1)
                } else {
                    f.result(f.last.clone())
                }
            }
            Object | Array => self.object_literal(f, n, matches!(a, Array)),
            PrivateIn => self.private_in(f),
            Member {
                private: true,
                optional,
                ..
            } => self.private_member(f, *optional),
            Member {
                private: false,
                optional,
                ..
            } => match f.phase {
                0 if classes::is_super(f)? => {
                    f.stack.push(self.read(f.receiver.clone())?);
                    f.eval(1, 2)
                }
                0 => f.eval(0, 1),
                1 => {
                    let owner = self.read(f.take()?)?;
                    if *optional && owner.nullish() {
                        return Err(Fault::ShortCircuit);
                    }
                    f.stack.push(owner);
                    f.eval(1, 2)
                }
                _ => {
                    let value = self.read(f.take()?)?;
                    let owner = f.pop()?;
                    let (base, super_this) = if classes::is_super(f)? {
                        let home = self.class_slot(f.env, classes::HOME)?.key()?;
                        (
                            self.prototype(home)?.map_or(V::Null, V::Object),
                            Some(Rc::new(owner)),
                        )
                    } else {
                        (owner, None)
                    };
                    let primitive = !matches!(base, V::Object(_));
                    let key = if base.nullish() {
                        None
                    } else {
                        Some(self.box_value(base)?)
                    };
                    // Object keys can run user code. Keep them unevaluated until
                    // GetValue or PutValue. Symbols also need a live reference.
                    let (computed, name) = if matches!(value, V::Object(_) | V::Symbol(_)) {
                        (Some(Rc::new(value)), Rc::from(""))
                    } else {
                        (None, value.property_key()?.into())
                    };
                    f.result(V::Ref {
                        owner: key,
                        super_this,
                        member: true,
                        primitive,
                        computed,
                        name,
                        strict: f.strict(),
                    })
                }
            },
            Chain => {
                if f.phase == 0 {
                    return f.eval(0, 1);
                }
                match f.take() {
                    Err(Fault::ShortCircuit) => f.result(V::Undefined),
                    result => f.result(result?),
                }
            }
            Debugger => f.result(V::Empty),
            _ => Err(Fault::Unsupported("deferred operation")),
        }
    }

    fn declare(&mut self, f: &mut Frame, kind: Kind, n: usize) -> Js<Move> {
        let env = if kind.is_var() { f.var_env } else { f.env };
        while f.index < n {
            self.tick()?;
            let decl = f.arg(f.index)?;
            let pattern = child(&f.unit, decl, 0)?;
            let init = matches!(action(&f.unit, decl), Some((Action::Declarator, 2)));
            if f.phase == 0 && env != self.global {
                for name in self.pattern_names(&f.unit, pattern)? {
                    if !self.environment(env)?.slots.contains_key(&name) {
                        self.define(
                            env,
                            name.clone(),
                            V::Uninitialized,
                            !kind.is_const() && !kind.is_using(),
                            !kind.is_var(),
                        )?;
                    }
                }
            }
            if init && f.phase == 0 {
                f.phase = 1;
                return Ok(Move::Enter(self.initializer_frame(
                    f,
                    child(&f.unit, decl, 1)?,
                    pattern,
                )?));
            }
            if f.phase == 2 {
                f.take()?;
            } else if init || !kind.is_var() {
                let value = if init {
                    self.read(f.take()?)?
                } else {
                    V::Undefined
                };
                if init && matches!(action(&f.unit, pattern), Some((Action::Bind(_), _))) {
                    self.name_initializer(&f.unit, child(&f.unit, decl, 1)?, pattern, &value)?;
                }
                if kind.is_using() {
                    // Direct declarations are children of the lexical scope
                    // (block, function body or for initializer).
                    let owner = self.frames.last_mut().ok_or(Fault::Internal)?;
                    let resources = owner.resources.get_or_insert_default().clone();
                    self.register_resource(&resources, value.clone(), kind.is_await_using())?;
                }
                let mode = if kind.is_var() {
                    Mode::Var
                } else {
                    Mode::Lexical
                };
                if matches!(action(&f.unit, pattern), Some((Action::Bind(_), _))) {
                    self.initialize_name(f, pattern, value, &mode)?;
                } else {
                    f.phase = 2;
                    return Ok(Move::Enter(f.pattern_frame(pattern, value, mode)));
                }
            }
            f.index += 1;
            f.phase = 0;
        }
        f.result(V::Empty)
    }

    fn assignment(&mut self, f: &mut Frame, op: &str, binary: Option<&str>) -> Js<Move> {
        let left = f.arg(0)?;
        if matches!(
            action(&f.unit, left),
            Some((Action::ObjectTarget | Action::ArrayTarget, _))
        ) {
            if f.phase == 0 {
                return f.eval(1, 1);
            }
            if f.phase == 2 {
                let result = f.take()?;
                return f.result(result);
            }
            let value = self.read(f.take()?)?;
            f.phase = 2;
            return Ok(Move::Enter(f.pattern_frame(left, value, Mode::Assign)));
        }
        match f.phase {
            0 => f.eval(0, 1),
            1 => {
                let target = f.take()?;
                if op == "=" {
                    f.stack.push(target);
                } else {
                    // GetValue converts the name on the same reference
                    // that PutValue will use after the right hand side.
                    let target = self.member_key(target)?;
                    f.stack.push(target.clone());
                    let old = self.read(target)?;
                    if (op == "&&=" && !old.truth())
                        || (op == "||=" && old.truth())
                        || (op == "??=" && !old.nullish())
                    {
                        return f.result(old);
                    }
                    if binary.is_some() {
                        f.stack.push(old);
                    }
                }
                f.eval(1, 2)
            }
            _ => {
                let mut value = self.read(f.take()?)?;
                if let Some(operator) = binary {
                    value = self.binary(operator, &f.pop()?, &value)?;
                }
                self.write(&f.pop()?, value.clone())?;
                f.result(value)
            }
        }
    }

    fn try_statement(&mut self, f: &mut Frame, catch: bool, finally: bool) -> Js<Move> {
        if f.phase == 0 {
            return f.eval(0, 1);
        }
        // TryStatement applies UpdateEmpty to abrupt completions too,
        // including a break or continue saved across finally.
        let result = f
            .incoming
            .take()
            .ok_or(Fault::Internal)?
            .map_err(|e| e.update_empty(&V::Undefined));
        if f.phase == 1
            && catch
            && let Err(error @ (Fault::Throw(_) | Fault::Native(..))) = &result
        {
            let handler = f.arg(1)?;
            let Some((Action::Catch, count)) = action(&f.unit, handler) else {
                return Err(Fault::Internal);
            };
            let mut body = f.frame(child(&f.unit, handler, count - 1)?);
            if count == 2 {
                let param = child(&f.unit, handler, 0)?;
                let pattern = child(&f.unit, param, 0)?;
                body.env = self.extend(f.env)?;
                self.temporary.push(body.env);
                for name in self.pattern_names(&f.unit, pattern)? {
                    self.define(body.env, name, V::Uninitialized, true, true)?;
                }
                let value = match error {
                    Fault::Throw(v) => v.clone(),
                    Fault::Native(kind, message) => self.native_error(*kind, message)?,
                    _ => return Err(Fault::Internal),
                };
                f.phase = 4;
                f.stack.push(V::Object(body.env));
                return Ok(Move::Enter(body.pattern_frame(
                    pattern,
                    value,
                    Mode::Lexical,
                )));
            }
            f.phase = 2;
            return Ok(Move::Enter(body));
        }
        if f.phase == 4 {
            let env = f.pop()?.key()?;
            match result {
                Ok(_) => {
                    let mut body = f.frame(child(&f.unit, f.arg(1)?, 1)?);
                    body.env = env;
                    f.phase = 2;
                    return Ok(Move::Enter(body));
                }
                Err(fault) if finally && !fault.fatal() => {
                    f.pending = Some(Err(fault));
                    return f.eval(2, 3);
                }
                Err(fault) => return Err(fault),
            }
        }
        let value = if f.phase == 3 {
            result?;
            f.pending.take().ok_or(Fault::Internal)??
        } else if finally {
            f.pending = Some(result);
            return f.eval(1 + usize::from(catch), 3);
        } else {
            result?
        };
        f.result(if value == V::Empty {
            V::Undefined
        } else {
            value
        })
    }

    fn iterate(&mut self, f: &mut Frame, a: &Action) -> Js<Move> {
        let (init, test, update, body) = match a {
            Action::While => (false, Some(0), None, 1),
            Action::DoWhile => (false, Some(1), None, 0),
            Action::For { init, test, update } => {
                let i = usize::from(*init);
                let j = i + usize::from(*test);
                (
                    *init,
                    test.then_some(i),
                    update.then_some(j),
                    j + usize::from(*update),
                )
            }
            _ => return Err(Fault::Internal),
        };
        let lexical = init
            && matches!(
                action(&f.unit, f.arg(0)?),
                Some((
                    Action::Declare(Kind::Let | Kind::Const | Kind::Using | Kind::AwaitUsing),
                    _
                ))
            );
        let per_iteration = lexical
            && matches!(
                action(&f.unit, f.arg(0)?),
                Some((Action::Declare(Kind::Let), _))
            );
        if f.phase == 0 {
            f.last = V::Undefined;
            if lexical {
                f.env = self.extend(f.env)?;
                let header = f.arg(0)?;
                let Some((Action::Declare(kind), count)) = action(&f.unit, header) else {
                    return Err(Fault::Internal);
                };
                for i in 0..count {
                    self.tick()?;
                    let decl = child(&f.unit, header, i)?;
                    for name in self.pattern_names(&f.unit, child(&f.unit, decl, 0)?)? {
                        self.define(
                            f.env,
                            name,
                            V::Uninitialized,
                            !kind.is_const() && !kind.is_using(),
                            true,
                        )?;
                    }
                }
            }
            if init {
                return f.eval(0, 1);
            }
            if body == 0 {
                return self.loop_body(f, body);
            }
        } else if f.phase == 2 {
            if !self.read(f.take()?)?.truth() {
                return f.result(f.last.clone());
            }
            return self.loop_body(f, body);
        } else if f.phase == 3 {
            match f.take().map_err(|e| e.update_empty(&f.last)) {
                Err(Fault::Break(label, value))
                    if label.as_ref().is_none_or(|l| f.labels.contains(l)) =>
                {
                    return f.result(value);
                }
                Err(Fault::Continue(label, value))
                    if label.as_ref().is_none_or(|l| f.labels.contains(l)) =>
                {
                    f.last = value
                }
                Err(e) => return Err(e),
                Ok(v) if v != V::Empty => f.last = v,
                _ => {}
            }
            if per_iteration {
                self.copy_iteration(f)?;
            }
            if let Some(index) = update {
                return f.eval(index, 4);
            }
        } else {
            self.read(f.take()?)?;
            if f.phase == 1 && per_iteration {
                self.copy_iteration(f)?;
            }
        }
        if let Some(index) = test {
            f.eval(index, 2)
        } else {
            self.loop_body(f, body)
        }
    }
    fn copy_iteration(&mut self, f: &mut Frame) -> Js<()> {
        let old = self.environment(f.env)?;
        let outer = old.outer.ok_or(Fault::Internal)?;
        let bindings = old.slots.clone();
        f.env = self.extend(outer)?;
        for (name, slot) in bindings {
            self.tick()?;
            self.define(f.env, name, slot.value, slot.mutable, true)?;
        }
        Ok(())
    }
    fn loop_body(&self, f: &mut Frame, body: usize) -> Js<Move> {
        if f.iterations >= self.limits.loop_iterations {
            return Err(Fault::Limit("loop iterations"));
        }
        f.iterations += 1;
        f.eval(body, 3)
    }

    fn object_literal(&mut self, f: &mut Frame, n: usize, array: bool) -> Js<Move> {
        if f.phase == 0 {
            f.last = V::Object(if array { self.array()? } else { self.plain()? });
        }
        let V::Object(key) = f.last else {
            return Err(Fault::Internal);
        };
        if f.phase == 1 {
            let name = self.read(f.take()?)?;
            let name = self.primitive(name, "string")?;
            let item = f.arg(f.index)?;
            let expr = child(&f.unit, item, 1)?;
            if let Some((Action::ObjectMethod { kind, .. }, _)) = action(&f.unit, item) {
                use oxc_ast::ast::{MethodDefinitionKind as M, ObjectMethodKind as O};
                let kind = match kind {
                    O::Method => M::Method,
                    O::Get => M::Get,
                    O::Set => M::Set,
                };
                let mut frame = f.frame(expr);
                frame.env = self.method_scope(f.env, key)?;
                let method = self.make_closure(&frame, expr, false, Some(item))?.key()?;
                self.install_method(key, name.property_key()?.into(), kind, method, true)?;
                f.index += 1;
            } else {
                f.stack.push(name);
                return f.enter(expr, 2);
            }
        }
        if f.phase == 2 {
            let value = self.read(f.take()?)?;
            let name = if array {
                let i = f.iterations;
                f.iterations += 1;
                i.to_string()
            } else {
                f.pop()?.property_key()?
            };
            match action(&f.unit, f.arg(f.index)?) {
                Some((
                    Action::Property {
                        computed: false,
                        shorthand: false,
                    },
                    _,
                )) if name == "__proto__" => match value {
                    V::Null => self.object_mut(key)?.proto = None,
                    V::Object(k) => self.object_mut(key)?.proto = Some(k),
                    _ => (),
                },
                _ => self.property(key, name.into(), value)?,
            }
            f.index += 1;
        }
        if f.phase == 3 {
            let input = self.read(f.take()?)?;
            if array {
                let iter = self.iterator(input)?;
                while let Some(v) = self.advance(&iter)? {
                    self.property(key, f.iterations.to_string().into(), v)?;
                    f.iterations += 1;
                }
            } else if !input.nullish() {
                let source = self.box_value(input)?;
                self.temporary.push(source);
                for name in self.own_keys(source)? {
                    if self.own(source, &name)?.is_some_and(|d| d.enumerable) {
                        let v = self.get(source, &name)?;
                        self.property(key, name, v)?;
                    }
                }
            }
            f.index += 1;
        }
        while f.index < n {
            let item = f.arg(f.index)?;
            if matches!(action(&f.unit, item), Some((Action::Spread, 1))) {
                return f.enter(child(&f.unit, item, 0)?, 3);
            }
            if array {
                if matches!(action(&f.unit, item), Some((Action::Hole, _))) {
                    f.index += 1;
                    f.iterations += 1;
                    continue;
                }
                return f.enter(item, 2);
            }
            if !matches!(
                action(&f.unit, item),
                Some((Action::Property { .. } | Action::ObjectMethod { .. }, 2))
            ) {
                return Err(Fault::Unsupported("object literal member"));
            }
            return f.enter(child(&f.unit, item, 0)?, 1);
        }
        if array {
            self.set(key, "length".into(), V::Number(f.iterations as f64))?;
        }
        f.result(f.last.clone())
    }
}

// Hold only string keys outside the traced operand stack. The current
// prototype and the iterator record live on the stack across VM steps.
#[derive(Default)]
pub(super) struct Enumeration {
    keys: std::collections::VecDeque<Rc<str>>,
    seen: std::collections::HashSet<Rc<str>>,
}

impl Runtime {
    fn next_enumerated(&mut self, f: &mut Frame) -> Js<Option<V>> {
        let state = f.enumeration.as_mut().ok_or(Fault::Internal)?;
        loop {
            self.tick()?;
            let object = f.stack[0].key()?;
            if let Some(name) = state.keys.pop_front() {
                if self.symbols.resolve(&name).is_none()
                    && !state.seen.contains(&name)
                    && let Some(desc) = self.own(object, &name)?
                {
                    if state.seen.len() >= self.limits.operands {
                        return Err(Fault::Limit("enumerated keys"));
                    }
                    state.seen.insert(name.clone());
                    if desc.enumerable {
                        return Ok(Some(self.key_value(&name)?));
                    }
                }
            } else {
                let Some(parent) = self.prototype(object)? else {
                    return Ok(None);
                };
                f.stack[0] = V::Object(parent);
                state.keys = self.own_keys(parent)?.into();
            }
        }
    }
    fn exit_iteration(&mut self, f: &mut Frame, of: bool, reason: Fault) -> Js<Move> {
        if of && !reason.fatal() {
            let closed = if matches!(
                action(&f.unit, f.id),
                Some((Action::ForOf { asynchronous: true }, _))
            ) {
                let iter = f.stack[0].clone();
                let result = (|| {
                    let method = self.get(iter.key()?, "return")?;
                    if method.nullish() {
                        return Ok(None);
                    }
                    let value = self.invoke(method, iter, &[], false)?;
                    self.await_value(value).map(Some)
                })();
                match result {
                    Ok(Some(step)) => {
                        f.pending = Some(Err(reason));
                        f.phase = 7;
                        return Ok(step);
                    }
                    Ok(None) => Ok(()),
                    Err(error) => Err(error),
                }
            } else {
                self.close_iterator(&(f.stack[0].clone(), f.stack[1].clone()))
            };
            if let Err(e) = closed
                && (e.fatal() || !matches!(reason, Fault::Throw(_) | Fault::Native(..)))
            {
                return Err(e);
            }
        }
        match reason {
            Fault::Break(label, v) if label.as_ref().is_none_or(|l| f.labels.contains(l)) => {
                f.result(v)
            }
            e => Err(e),
        }
    }
    fn for_each(&mut self, f: &mut Frame, of: bool, asynchronous: bool) -> Js<Move> {
        if f.phase == 7 {
            let Some(Err(reason)) = f.pending.take() else {
                return Err(Fault::Internal);
            };
            if let Err(e) = f.take().and_then(|v| v.key())
                && (e.fatal() || !matches!(reason, Fault::Throw(_) | Fault::Native(..)))
            {
                return Err(e);
            }
            return self.exit_iteration(f, false, reason);
        }
        let left = f.arg(0)?;
        let declaration = if let Some((Action::Declare(kind), 1)) = action(&f.unit, left) {
            let decl = child(&f.unit, left, 0)?;
            Some((*kind, child(&f.unit, decl, 0)?))
        } else {
            None
        };
        if f.phase == 5 {
            let value = self.read(f.take()?)?;
            let decl = child(&f.unit, left, 0)?;
            self.name_initializer(
                &f.unit,
                child(&f.unit, decl, 1)?,
                child(&f.unit, decl, 0)?,
                &value,
            )?;
            self.write(&f.pop()?, value)?;
            return f.eval(1, 1);
        }
        if f.phase == 0 {
            f.last = V::Undefined;
            // Annex B permits an initializer on a sloppy var for-in head.
            if !of
                && declaration.is_some_and(|(kind, _)| kind.is_var())
                && matches!(
                    action(&f.unit, child(&f.unit, left, 0)?),
                    Some((Action::Declarator, 2))
                )
            {
                let decl = child(&f.unit, left, 0)?;
                let pattern = child(&f.unit, decl, 0)?;
                let name = functions::binding(&f.unit, pattern)?;
                f.stack.push(self.resolve(f.env, &name, f.strict())?);
                f.phase = 5;
                return Ok(Move::Enter(self.initializer_frame(
                    f,
                    child(&f.unit, decl, 1)?,
                    pattern,
                )?));
            }
            if let Some((kind, pattern)) = declaration
                && !kind.is_var()
            {
                f.env = self.extend(f.env)?;
                for name in self.pattern_names(&f.unit, pattern)? {
                    self.define(
                        f.env,
                        name,
                        V::Uninitialized,
                        !kind.is_const() && !kind.is_using(),
                        true,
                    )?;
                }
            }
            return f.eval(1, 1);
        }
        if f.phase == 1 {
            let input = self.read(f.take()?)?;
            if of {
                let (iter, next) = if asynchronous {
                    self.async_iterator(input)?
                } else {
                    self.iterator(input)?
                };
                f.stack.extend([iter, next]);
            } else {
                if input.nullish() {
                    return f.result(V::Undefined);
                }
                let object = self.box_value(input)?;
                f.stack.push(V::Object(object));
                f.enumeration = Some(Box::new(Enumeration {
                    keys: self.own_keys(object)?.into(),
                    ..Default::default()
                }));
            }
        } else if f.phase == 4 {
            if let Err(e) = f.take() {
                return self.exit_iteration(f, of, e);
            }
            return self.loop_body(f, 2);
        } else if f.phase == 2 {
            let target = f.take();
            let v = f.pop()?;
            if let Err(e) = target.and_then(|reference| self.write(&reference, v)) {
                return self.exit_iteration(f, of, e);
            }
            return self.loop_body(f, 2);
        } else if f.phase != 6 {
            let completion = f.take();
            let completion = if let Some(resources) = f.resources.take() {
                let mut disposal = disposable::Disposal::new(resources, completion);
                if let Some(p) = self.advance_disposal(&mut disposal, None)? {
                    f.phase = 8;
                    f.disposal = Some(Box::new(disposal));
                    return Ok(Move::Await(p));
                }
                disposal.result
            } else {
                completion
            };
            match completion.map_err(|e| e.update_empty(&f.last)) {
                Err(Fault::Continue(label, v))
                    if label.as_ref().is_none_or(|l| f.labels.contains(l)) =>
                {
                    f.last = v
                }
                Err(e) => return self.exit_iteration(f, of, e),
                Ok(v) if v != V::Empty => f.last = v,
                _ => {}
            }
        }
        let next = if asynchronous {
            if f.phase != 6 {
                let result = self.invoke(f.stack[1].clone(), f.stack[0].clone(), &[], false)?;
                f.phase = 6;
                return self.await_value(result);
            }
            let result = f.take()?.key()?;
            if self.get(result, "done")?.truth() {
                None
            } else {
                Some(self.get(result, "value")?)
            }
        } else if of {
            self.advance(&(f.stack[0].clone(), f.stack[1].clone()))?
        } else {
            self.next_enumerated(f)?
        };
        let Some(v) = next else {
            return f.result(f.last.clone());
        };
        if let Some((kind, pattern)) = declaration {
            if !kind.is_var() {
                let outer = self.environment(f.env)?.outer.ok_or(Fault::Internal)?;
                f.env = self.extend(outer)?;
                self.temporary.push(f.env);
                for name in self.pattern_names(&f.unit, pattern)? {
                    self.define(
                        f.env,
                        name,
                        V::Uninitialized,
                        !kind.is_const() && !kind.is_using(),
                        true,
                    )?;
                }
            }
            if kind.is_using() {
                let list = disposable::Resources::default();
                if let Err(e) = self.register_resource(&list, v.clone(), kind.is_await_using()) {
                    return self.exit_iteration(f, of, e);
                }
                f.resources = Some(list);
            }
            f.phase = 4;
            Ok(Move::Enter(f.pattern_frame(
                pattern,
                v,
                if kind.is_var() {
                    Mode::Var
                } else {
                    Mode::Lexical
                },
            )))
        } else if matches!(
            action(&f.unit, left),
            Some((Action::ObjectTarget | Action::ArrayTarget, _))
        ) {
            f.phase = 4;
            Ok(Move::Enter(f.pattern_frame(left, v, Mode::Assign)))
        } else {
            f.stack.push(v);
            f.eval(0, 2)
        }
    }

    fn switch_statement(&mut self, f: &mut Frame, n: usize) -> Js<Move> {
        match f.phase {
            0 => return f.eval(0, 1),
            1 => {
                let subject = self.read(f.take()?)?;
                f.stack.push(subject);
                f.last = V::Undefined;
                f.env = self.extend(f.env)?;
                f.index = 1;
                // All clauses share one lexical environment.
                for i in 1..n {
                    let clause = f.frame(f.arg(i)?);
                    self.prepare(&clause, false)?;
                }
            }
            2 => {
                let test = self.read(f.take()?)?;
                if f.stack[0] == test {
                    f.phase = 3;
                    f.iterations = 1
                } else {
                    f.index += 1
                }
            }
            _ => {
                match f.take().map_err(|e| e.update_empty(&f.last)) {
                    Err(Fault::Break(None, v)) => return f.result(v),
                    Err(e) => return Err(e),
                    Ok(v) if v != V::Empty => f.last = v,
                    _ => {}
                }
                f.iterations += 1;
            }
        }
        // Scan tests first, remember default and then fall through bodies.
        if f.phase != 3 {
            while f.index < n {
                self.tick()?;
                let clause = f.arg(f.index)?;
                if matches!(
                    action(&f.unit, clause),
                    Some((Action::Case { test: true }, _))
                ) {
                    return f.enter(child(&f.unit, clause, 0)?, 2);
                }
                f.iterations = f.index;
                f.index += 1;
            }
            if f.iterations == 0 {
                return f.result(V::Undefined);
            }
            f.index = f.iterations;
            f.iterations = 0;
        }
        while f.index < n {
            self.tick()?;
            let clause = f.arg(f.index)?;
            let Some((Action::Case { .. }, count)) = action(&f.unit, clause) else {
                return Err(Fault::Internal);
            };
            if f.iterations < count {
                return f.enter(child(&f.unit, clause, f.iterations)?, 3);
            }
            f.index += 1;
            f.iterations = usize::from(
                f.index < n
                    && matches!(
                        action(&f.unit, f.arg(f.index)?),
                        Some((Action::Case { test: true }, _))
                    ),
            );
        }
        f.result(f.last.clone())
    }
}

//! The interpreter uses a vector of suspended block frames. JS calls,
//! exception propagation and loops never recurse on the native stack.
use super::*;

#[expect(
    clippy::large_enum_variant,
    reason = "Move frames straight into the VM stack without a heap allocation per expression"
)]
pub(super) enum Move {
    Next,
    Enter(Frame),
    Done(V),
    Suspend(V),
    Await(Key),
}

pub(super) fn action(unit: &Bytecode, id: u32) -> Option<(&Action, usize)> {
    let code = &unit.blocks().get(id as usize)?.code;
    let op = &code.get(code.len().checked_sub(2)?)?.op;
    if let Op::Apply {
        operation: Operation::Deferred(action),
        argc,
    } = op
    {
        Some((action, *argc as usize))
    } else {
        None
    }
}
pub(super) fn child(unit: &Bytecode, id: u32, index: usize) -> Js<u32> {
    match unit
        .blocks()
        .get(id as usize)
        .and_then(|b| b.code.get(index))
        .map(|i| &i.op)
    {
        Some(Op::Closure(k)) => Ok(*k),
        _ => Err(Fault::Internal),
    }
}
pub(super) struct Frame {
    pub unit: Rc<Bytecode>,
    pub id: u32,
    pub env: Key,
    pub var_env: Key,
    pub eval_code: bool,
    pub inferred_name: Option<Rc<str>>,
    pub parameter_env: Option<Key>,
    // Set only on a function body, never on its child expression frames.
    pub callee: Option<Key>,
    pub receiver: V,
    pub new_target: V,
    pub pc: usize,
    pub stack: Vec<V>,
    argument_roots: Option<Vec<Key>>,
    pub incoming: Option<Js<V>>,
    pub phase: usize,
    pub index: usize,
    pub iterations: usize,
    pub pending: Option<Js<V>>,
    pub last: V,
    pub labels: Vec<Rc<str>>,
    pub resources: Option<disposable::Resources>,
    pub disposal: Option<Box<disposable::Disposal>>,
    pub class: Option<Box<classes::State>>,
    pub pattern: Option<Box<patterns::State>>,
    pub enumeration: Option<Box<control::Enumeration>>,
}
impl Trace for Frame {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        self.trace_context(visit);
        for v in &self.stack {
            v.trace(visit);
        }
    }
}
impl Frame {
    fn trace_context(&self, visit: &mut dyn FnMut(Key)) {
        if let Some(d) = &self.disposal {
            d.trace(visit);
        }
        if let Some(resources) = &self.resources {
            resources.trace(visit);
        }
        if let Some(class) = &self.class {
            class.trace(visit);
        }
        if let Some(pattern) = &self.pattern {
            pattern.trace(visit);
        }
        if let Some(key) = self.callee {
            visit(key);
        }
        visit(self.env);
        visit(self.var_env);
        if let Some(env) = self.parameter_env {
            visit(env);
        }
        self.receiver.trace(visit);
        self.new_target.trace(visit);
        self.last.trace(visit);

        for result in [&self.pending, &self.incoming].into_iter().flatten() {
            if let Ok(v)
            | Err(
                Fault::Throw(v) | Fault::Return(v) | Fault::Break(_, v) | Fault::Continue(_, v),
            ) = result
            {
                v.trace(visit);
            }
        }
    }
}
impl Frame {
    pub fn new(unit: Rc<Bytecode>, id: u32, env: Key, var_env: Key, receiver: V) -> Self {
        Self {
            unit,
            id,
            env,
            var_env,
            eval_code: false,
            inferred_name: None,
            parameter_env: None,
            callee: None,
            receiver,
            new_target: V::Undefined,
            pc: 0,
            stack: Vec::new(),
            argument_roots: None,
            incoming: None,
            phase: 0,
            index: 0,
            iterations: 0,
            pending: None,
            last: V::Empty,
            labels: Vec::new(),
            resources: None,
            disposal: None,
            class: None,
            pattern: None,
            enumeration: None,
        }
    }
    // When a trace left the heap full, wait for an operation that can
    // allocate. Collect before the step removes any roots from the stack.
    fn allocation_point(&self) -> bool {
        let Some(Op::Apply {
            operation: Operation::Deferred(op),
            ..
        }) = self.unit.blocks()[self.id as usize]
            .code
            .get(self.pc)
            .map(|i| &i.op)
        else {
            return false;
        };
        use Action::*;
        match op {
            Function {
                declaration: false, ..
            }
            | Arrow { .. }
            | Object
            | Array
            | Block
            | FunctionBody => self.phase == 0,
            Call { .. } | Construct | Tag => self.phase == 1 || self.phase == 2,
            Try { catch: true, .. } => self.phase == 1,
            Class { .. } | ForOf { .. } | ForIn | Switch => true,
            For { init: true, .. } => matches!(self.phase, 0 | 1 | 3),
            _ => false,
        }
    }
    pub fn strict(&self) -> bool {
        self.unit.metadata().scopes[self.unit.blocks()[self.id as usize].scope].strict
    }
    pub fn arg(&self, i: usize) -> Js<u32> {
        child(&self.unit, self.id, i)
    }
    pub fn frame(&self, id: u32) -> Self {
        let mut child = Self::new(
            self.unit.clone(),
            id,
            self.env,
            self.var_env,
            self.receiver.clone(),
        );
        child.new_target = self.new_target.clone();
        child
    }
    pub fn enter(&mut self, id: u32, phase: usize) -> Js<Move> {
        self.phase = phase;
        Ok(Move::Enter(self.frame(id)))
    }
    pub fn eval(&mut self, i: usize, phase: usize) -> Js<Move> {
        self.enter(self.arg(i)?, phase)
    }
    pub fn take(&mut self) -> Js<V> {
        self.incoming.take().ok_or(Fault::Internal)?
    }
    pub fn pop(&mut self) -> Js<V> {
        self.stack.pop().ok_or(Fault::Internal)
    }
    pub fn result(&mut self, v: V) -> Js<Move> {
        self.stack.clear();
        self.stack.push(v);
        self.pc += 1;
        Ok(Move::Next)
    }
}

impl Runtime {
    pub(super) fn interpret(&mut self, unit: Rc<Bytecode>) -> Js<V> {
        if self.limits.frames == 0 {
            return Err(Fault::Limit("frames"));
        }
        let entry = Frame::new(unit, 0, self.lexical, self.global, V::Object(self.global));
        if self.heap.len() == self.heap.capacity() {
            self.collect(std::slice::from_ref(&entry));
        }
        self.prepare(&entry, true)?;
        self.run_frame(entry)
    }

    pub(super) fn run_frame(&mut self, entry: Frame) -> Js<V> {
        let base = self.frames.len();
        let prior = self.active_operands;
        if base >= self.limits.frames {
            return Err(Fault::Limit("frames"));
        }
        self.frames.push(entry);
        let result = self.dispatch(base).and_then(|out| match out {
            Move::Done(v) => Ok(v),
            _ => Err(Fault::Unsupported("suspension outside a generator frame")),
        });
        self.frames.truncate(base);
        self.active_operands = prior;
        result
    }

    pub(super) fn dispatch(&mut self, base: usize) -> Js<Move> {
        let mut operands = self.active_operands;
        loop {
            self.tick()?;
            self.stats.peak_frames = self.stats.peak_frames.max(self.frames.len());
            if self.limits.stress_gc
                || self.heap.len() >= self.next_collection
                || (self.heap.len() == self.heap.capacity()
                    && self.frames.last().is_some_and(Frame::allocation_point))
            {
                self.collect(&[]);
            }
            let mut f = self.frames.pop().ok_or(Fault::Internal)?;
            operands -= f.stack.len();
            let start = self.temporary.len();
            // Argument evaluation only appends until invocation. Keep the
            // accumulated roots available to reentrant calls without tracing
            // every preceding argument on each step. Suspended frames still
            // trace their real stack when the collector runs.
            let previous = f.stack.len();
            let building_args = previous >= 32
                && matches!(f.phase, 2 | 4)
                && matches!(
                    action(&f.unit, f.id),
                    Some((Action::Call { .. } | Action::Construct | Action::Tag, _))
                );
            if building_args {
                f.trace_context(&mut |k| self.temporary.push(k));
                self.active_arguments
                    .push(f.argument_roots.take().unwrap_or_else(|| {
                        let mut keys = Vec::new();
                        for v in &f.stack {
                            v.trace(&mut |k| keys.push(k));
                        }
                        keys
                    }));
            } else {
                f.trace(&mut |key| self.temporary.push(key));
            }
            self.active_operands = operands + previous;
            let mut result = if let Some(mut disposal) = f.disposal.take() {
                let incoming = f.incoming.take().ok_or(Fault::Internal)?;
                match self.advance_disposal(&mut disposal, Some(incoming))? {
                    Some(p) => {
                        f.disposal = Some(disposal);
                        Ok(Move::Await(p))
                    }
                    None if f.phase == 8
                        && matches!(
                            action(&f.unit, f.id),
                            Some((Action::ForOf { .. } | Action::ForIn, _))
                        ) =>
                    {
                        f.incoming = Some(disposal.result);
                        self.step(&mut f)
                    }
                    None => disposal.result.map(Move::Done),
                }
            } else {
                self.step(&mut f)
            };
            if building_args {
                let mut keys = self.active_arguments.pop().ok_or(Fault::Internal)?;
                if matches!(result, Ok(Move::Enter(_))) && matches!(f.phase, 2 | 4) {
                    for v in &f.stack[previous..] {
                        v.trace(&mut |k| keys.push(k));
                    }
                    f.argument_roots = Some(keys);
                }
            }
            // A declaration registers on the enclosing scope frame. Unwind
            // before delivering either a value or an abrupt completion.
            if matches!(result, Ok(Move::Done(_)) | Err(_))
                && let Some(resources) = f.resources.take()
            {
                let completion = match result {
                    Ok(Move::Done(value)) => Ok(value),
                    Err(error) => Err(error),
                    _ => return Err(Fault::Internal),
                };
                let mut disposal = disposable::Disposal::new(resources, completion);
                result = match self.advance_disposal(&mut disposal, None)? {
                    Some(p) => {
                        f.disposal = Some(Box::new(disposal));
                        Ok(Move::Await(p))
                    }
                    None => disposal.result.map(Move::Done),
                };
            }
            self.temporary.truncate(start);
            operands += f.stack.len();
            if operands > self.limits.operands {
                return Err(Fault::Limit("operands"));
            }
            match result {
                Ok(out @ (Move::Suspend(_) | Move::Await(_))) => {
                    self.frames.push(f);
                    return Ok(out);
                }
                Ok(Move::Next) => self.frames.push(f),
                Ok(Move::Enter(next)) => {
                    if self.frames.len() + 2 > self.limits.frames {
                        return Err(Fault::Limit("frames"));
                    }
                    operands += next.stack.len();
                    self.frames.push(f);
                    self.frames.push(next);
                }
                end => {
                    operands -= f.stack.len();
                    let completion = match end {
                        Ok(Move::Done(v)) => Ok(v),
                        Err(fault) if fault.fatal() => return Err(fault),
                        Err(e) => Err(e),
                        _ => return Err(Fault::Internal),
                    };
                    if self.frames.len() > base {
                        let parent = self.frames.last_mut().ok_or(Fault::Internal)?;
                        parent.incoming = Some(completion);
                    } else {
                        return completion.map(Move::Done);
                    }
                }
            }
        }
    }
    fn step(&mut self, f: &mut Frame) -> Js<Move> {
        if f.pattern.is_some() {
            return self.resume_pattern(f);
        }
        let unit = f.unit.clone();
        let instruction = unit.blocks()[f.id as usize]
            .code
            .get(f.pc)
            .ok_or(Fault::Internal)?;
        match &instruction.op {
            Op::Constant(id) => f.stack.push(self.literal(&unit.constants()[*id as usize])?),
            Op::Resolve(id) | Op::Store(id) => {
                let name = &unit.names()[*id as usize].spelling;
                let reference = self.resolve(f.env, name, f.strict())?;
                if matches!(instruction.op, Op::Resolve(_)) {
                    f.stack.push(reference);
                } else {
                    self.write(&reference, f.stack.last().ok_or(Fault::Internal)?.clone())?;
                }
            }
            Op::Eval(child) | Op::Forward(child) => {
                if f.incoming.is_none() {
                    return Ok(Move::Enter(f.frame(*child)));
                }
                // An abrupt branch bypasses the normal UpdateEmpty
                // instruction at the join. Apply its default on this edge.
                let v = f.take().map_err(|e| {
                    let code = &unit.blocks()[f.id as usize].code;
                    if matches!(
                        code.iter().rev().nth(1).map(|i| &i.op),
                        Some(Op::Apply {
                            operation: Operation::UpdateEmpty,
                            ..
                        })
                    ) {
                        e.update_empty(f.stack.last().unwrap_or(&V::Undefined))
                    } else {
                        e
                    }
                })?;
                f.stack.push(if matches!(instruction.op, Op::Eval(_)) {
                    self.read(v)?
                } else {
                    v
                });
            }
            // Closure operands are immutable block IDs in the verified
            // instruction prefix. Deferred consumers index that slice.
            Op::Closure(_) => {}
            Op::Apply { operation, argc } => {
                let value = match operation {
                    Operation::Deferred(a) => return self.deferred(f, a, *argc as usize),
                    Operation::This => self.read(f.receiver.clone())?,
                    Operation::FunctionReturn => {
                        if f.incoming.is_some() {
                            return Err(Fault::Return(f.take()?));
                        }
                        let value = self.read(f.pop()?)?;
                        if self.in_async_generator()
                            && matches!(
                                unit.blocks()[f.id as usize].code.first().map(|i| &i.op),
                                Some(Op::Eval(_))
                            )
                        {
                            return self.await_value(value);
                        }
                        return Err(Fault::Return(value));
                    }
                    Operation::ReferenceError => {
                        return Err(Fault::Native(
                            NativeError::Reference,
                            "Invalid assignment target",
                        ));
                    }
                    Operation::Unary(op) => {
                        let v = f.pop()?;
                        let v = if matches!(op.as_str(), "+" | "-" | "~") {
                            self.primitive(v, "number")?
                        } else {
                            v
                        };
                        v.unary(op.as_str())?
                    }
                    Operation::Add | Operation::Binary(_) => {
                        let b = f.pop()?;
                        let a = f.pop()?;
                        let op = if let Operation::Binary(op) = operation {
                            op.as_str()
                        } else {
                            "+"
                        };
                        self.binary(op, &a, &b)?
                    }
                    Operation::UpdateEmpty => {
                        let next = f.pop()?;
                        let prev = f.pop()?;
                        if next == V::Empty { prev } else { next }
                    }
                    Operation::NewTarget => f.new_target.clone(),
                    _ => return Err(Fault::Unsupported("super or import.meta")),
                };
                f.stack.push(value);
            }
            Op::Pop => {
                f.pop()?;
            }
            Op::Dup => f.stack.push(f.stack.last().ok_or(Fault::Internal)?.clone()),
            Op::Jump(pc) => {
                f.pc = *pc as usize;
                return Ok(Move::Next);
            }
            Op::JumpIfTrue(pc) | Op::JumpIfFalse(pc) | Op::JumpIfNotNullish(pc) => {
                let cond = f.pop()?;
                let taken = match instruction.op {
                    Op::JumpIfTrue(_) => cond.truth(),
                    Op::JumpIfFalse(_) => !cond.truth(),
                    _ => !cond.nullish(),
                };
                if taken {
                    f.pc = *pc as usize;
                    return Ok(Move::Next);
                }
            }
            Op::Return => return Ok(Move::Done(f.pop()?)),
            Op::Throw => return Err(Fault::Throw(self.read(f.pop()?)?)),
        }
        f.pc += 1;
        Ok(Move::Next)
    }
    pub(super) fn environment(&self, key: Key) -> Js<&Environment> {
        match self.heap.get(key) {
            Some(Cell::Environment(e)) => Ok(e),
            _ => Err(Fault::Internal),
        }
    }
    pub(super) fn env_mut(&mut self, key: Key) -> Js<&mut Environment> {
        match self.heap.get_mut(key) {
            Some(Cell::Environment(e)) => Ok(e),
            _ => Err(Fault::Internal),
        }
    }
    pub(super) fn extend(&mut self, parent: Key) -> Js<Key> {
        self.alloc(Cell::Environment(Environment {
            eval_context: None,
            with_object: None,
            outer: Some(parent),
            slots: HashMap::new(),
        }))
    }
    pub(super) fn define(
        &mut self,
        key: Key,
        name: Rc<str>,
        value: V,
        mutable: bool,
        lexical: bool,
    ) -> Js<()> {
        if !self.environment(key)?.slots.contains_key(&name) {
            self.charge_slot(&name)?;
        }
        self.env_mut(key)?.slots.insert(
            name,
            Slot {
                deletable: false,
                value,
                mutable,
                lexical,
            },
        );
        Ok(())
    }
    pub(super) fn resolve(&mut self, env: Key, name: &str, strict: bool) -> Js<V> {
        let mut owner = Some(env);
        let mut member = false;
        while let Some(key) = owner {
            if key == self.global {
                if !self.has(key, name)? {
                    owner = None
                }
                break;
            }
            let e = self.environment(key)?;
            if e.slots.contains_key(name) {
                break;
            }
            owner = e.outer;
            if let Some(obj) = e.with_object
                && self.has(obj, name)?
            {
                let symbol = self.symbols.well_known("unscopables")?;
                if let V::Object(exclusions) = self.get(obj, &symbol.symbol_name())?
                    && self.get(exclusions, name)?.truth()
                {
                    continue;
                }
                owner = Some(obj);
                member = true;
                break;
            }
        }
        Ok(V::Ref {
            owner,
            super_this: None,
            member,
            primitive: false,
            computed: None,
            name: name.into(),
            strict,
        })
    }
    pub(super) fn member_key(&mut self, mut reference: V) -> Js<V> {
        if let V::Ref {
            owner,
            member: true,
            computed,
            name,
            ..
        } = &mut reference
        {
            if owner.is_none() {
                return Err(Fault::Native(NativeError::Type, "Nullish property access"));
            }
            if let Some(value) = computed.take() {
                let key = self.primitive((*value).clone(), "string")?;
                key.trace(&mut |k| self.temporary.push(k));
                *name = key.property_key()?.into();
                // A string slot alone cannot keep a symbol alive across a yield.
                if matches!(key, V::Symbol(_)) {
                    *computed = Some(Rc::new(key));
                }
            }
        }
        Ok(reference)
    }

    pub(super) fn read(&mut self, value: V) -> Js<V> {
        let value = self.member_key(value)?;
        if let V::Private { owner, token } = value {
            return self.read_private(owner, token);
        }
        let V::Ref {
            owner,
            super_this,
            name,
            primitive,
            ..
        } = value
        else {
            return Ok(value);
        };
        let key = owner.ok_or(Fault::Native(NativeError::Reference, "Unknown name"))?;
        match self.heap.get(key) {
            Some(Cell::Environment(e)) => {
                let slot = e.slots.get(&name).ok_or(Fault::Internal)?;
                let v = &slot.value;
                if *v == V::Uninitialized {
                    return Err(Fault::Native(
                        NativeError::Reference,
                        "Uninitialized binding",
                    ));
                }
                Ok(v.clone())
            }
            Some(_) => self.get_with_receiver(
                key,
                &name,
                match super_this {
                    Some(v) => (*v).clone(),
                    None => self.receiver(key, primitive)?,
                },
            ),
            _ => Err(Fault::Internal),
        }
    }
    pub(super) fn write(&mut self, reference: &V, value: V) -> Js<()> {
        if let V::Ref { member: true, .. } = reference {
            value.trace(&mut |k| self.temporary.push(k));
            let resolved = self.member_key(reference.clone())?;
            return self.write_resolved(&resolved, value);
        }
        self.write_resolved(reference, value)
    }

    fn write_resolved(&mut self, reference: &V, value: V) -> Js<()> {
        if let V::Private { owner, token } = reference {
            return self.write_private(*owner, *token, value);
        }
        let V::Ref {
            owner,
            super_this,
            name,
            strict,
            primitive,
            ..
        } = reference
        else {
            return Err(Fault::Native(NativeError::Reference, "Invalid assignment"));
        };
        let Some(key) = *owner else {
            if *strict {
                return Err(Fault::Native(NativeError::Reference, "Unknown name"));
            }
            self.set(self.global, name.clone(), value)?;
            return Ok(());
        };
        match self.heap.get_mut(key) {
            Some(Cell::Environment(e)) => {
                let slot = e.slots.get_mut(name).ok_or(Fault::Internal)?;
                if slot.value == V::Uninitialized {
                    return Err(Fault::Native(
                        NativeError::Reference,
                        "Uninitialized binding",
                    ));
                }
                if !slot.mutable {
                    if slot.lexical || *strict {
                        return Err(Fault::Native(NativeError::Type, "Read-only binding"));
                    }
                    return Ok(());
                }
                slot.value = value;
                Ok(())
            }
            Some(_) => {
                if !self.set_with_receiver(
                    key,
                    name.clone(),
                    value,
                    match super_this {
                        Some(v) => (**v).clone(),
                        None => self.receiver(key, *primitive)?,
                    },
                )? && *strict
                {
                    return Err(Fault::Native(NativeError::Type, "Cannot set property"));
                }
                Ok(())
            }
            _ => Err(Fault::Internal),
        }
    }
}

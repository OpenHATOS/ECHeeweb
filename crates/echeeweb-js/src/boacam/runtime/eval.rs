//! Evaluation shares the active realm's heap, execution budget and cancellation.
//! Only an ordinary call through a reference named eval can see caller bindings.
use super::*;

#[derive(Clone, Copy)]
pub(super) enum Context {
    Function,
    Method,
    Derived,
}

fn fault(error: Error) -> Fault {
    match error {
        Error::Syntax { .. } => invalid(),
        Error::Limit { resource, .. } => Fault::Limit(resource),
        _ => Fault::Internal,
    }
}

fn invalid() -> Fault {
    Fault::Native(NativeError::Syntax, "Invalid eval source")
}

impl Frame {
    pub(super) fn eval_identifier(&self) -> Js<bool> {
        let mut id = self.arg(0)?;
        loop {
            match self.unit.blocks()[id as usize].code[0].op {
                Op::Forward(child) => id = child,
                Op::Resolve(slot) => return Ok(self.unit.names()[slot as usize].spelling == "eval"),
                _ => return Ok(false),
            }
        }
    }
}

impl Runtime {
    pub(super) fn evaluate_text(&mut self, input: V, caller: Option<&Frame>) -> Js<V> {
        let V::String(units) = input else {
            return Ok(input);
        };
        self.interrupt()?;
        // The void expression makes the inherited strict directive invisible
        // to the completion value of an empty script or declaration.
        let mut text: Vec<u16> = if caller.is_some_and(Frame::strict) {
            "\"use strict\";void 0;\n".encode_utf16().collect()
        } else {
            Vec::new()
        };
        let size = text.len().saturating_add(units.len());
        if size > super::super::MAX_CODE_UNITS {
            return Err(Fault::Limit("eval source"));
        }
        self.charge_text(size)?;
        text.extend_from_slice(&units);
        let source = Source::from_utf16(&text).map_err(|_| Fault::Limit("eval source"))?;
        let (unit, body) = match compile(&source, Goal::Script) {
            Ok(unit) => (unit, 0),
            Err(Error::Syntax { .. }) if caller.is_some() => {
                self.contextual_eval(&text, caller.unwrap().env)?
            }
            Err(error) => return Err(fault(error)),
        };
        self.interrupt()?;
        let env = self.extend(caller.map_or(self.lexical, |f| f.env))?;
        self.temporary.push(env);
        let mut entry = Frame::new(
            Rc::new(unit),
            body,
            env,
            caller.map_or(self.global, |f| f.var_env),
            caller.map_or(V::Object(self.global), |f| f.receiver.clone()),
        );
        if let Some(f) = caller {
            entry.new_target = f.new_target.clone();
        }
        if entry.strict() {
            entry.var_env = env;
        }
        entry.eval_code = true;
        if body == 0 {
            self.prepare(&entry, true)?;
        } else {
            // FunctionBody prepares its own declarations on entry.
            entry.last = V::Undefined;
        }
        self.pattern_expression(entry, false)
    }
}

impl Runtime {
    // Oxc checks new.target and super against their enclosing syntax. Supply
    // only the context of the nearest non-arrow function, then execute the
    // verified body directly in the eval environment.
    fn contextual_eval(&mut self, text: &[u16], mut env: Key) -> Js<(Bytecode, u32)> {
        let context = loop {
            if env == self.global {
                return Err(invalid());
            }
            let record = self.environment(env)?;
            if let Some(context) = record.eval_context {
                break context;
            }
            env = record.outer.ok_or(Fault::Internal)?;
        };
        let (prefix, suffix) = match context {
            Context::Function => ("function f()", ""),
            Context::Method => ("({m()", "})"),
            Context::Derived => ("class C extends B {constructor()", "}"),
        };
        let size = prefix.len() + suffix.len() + 4 + text.len();
        if size > super::super::MAX_CODE_UNITS {
            return Err(Fault::Limit("eval source"));
        }
        self.charge_text(size)?;
        let mut wrapped: Vec<u16> = prefix.encode_utf16().collect();
        let start = wrapped.len() as u32;
        wrapped.extend("{\n".encode_utf16());
        wrapped.extend_from_slice(text);
        wrapped.extend("\n}".encode_utf16());
        let end = wrapped.len() as u32;
        wrapped.extend(suffix.encode_utf16());
        let source = Source::from_utf16(&wrapped).map_err(|_| Fault::Limit("eval source"))?;
        let unit = compile(&source, Goal::Script).map_err(fault)?;
        // Require both generated delimiters to belong to the same body.
        let body = unit
            .blocks()
            .iter()
            .enumerate()
            .find(|(i, b)| {
                b.code[0].span == (start..end)
                    && matches!(
                        vm::action(&unit, *i as u32),
                        Some((Action::FunctionBody, _))
                    )
            })
            .ok_or_else(invalid)?
            .0 as u32;
        // The wrapper permits return, but eval code only permits it within
        // a nested function. Reject it before any statement has effects.
        let mut work = vec![body];
        while let Some(id) = work.pop() {
            self.tick()?;
            if matches!(
                vm::action(&unit, id),
                Some((Action::Function { .. } | Action::Arrow { .. }, _))
            ) {
                continue;
            }
            for ins in &unit.blocks()[id as usize].code {
                match ins.op {
                    Op::Apply {
                        operation: Operation::FunctionReturn,
                        ..
                    } => return Err(invalid()),
                    Op::Closure(k) | Op::Eval(k) | Op::Forward(k) => work.push(k),
                    _ => (),
                }
            }
        }
        Ok((unit, body))
    }
}

//! Engine exceptions keep their class independently of their message.
//! A catch binding materializes a fresh object from the realm intrinsics.
//! Explicitly thrown values keep their original type and identity.
use super::*;
use builtin::arg;

#[derive(Debug, Clone, Copy)]
pub(super) enum NativeError {
    Type,
    Range,
    Syntax,
    Reference,
    Uri,
}

impl NativeError {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Type => "TypeError",
            Self::Range => "RangeError",
            Self::Syntax => "SyntaxError",
            Self::Reference => "ReferenceError",
            Self::Uri => "URIError",
        }
    }
}

impl Runtime {
    // Capture bounded JavaScript source offsets without retaining frames,
    // source text, host paths or references to the caller's variables.
    fn error_stack(&mut self) -> Js<Rc<[u16]>> {
        use std::fmt::Write;
        let mut stack = String::new();
        for frame in self.frames[self.visible_from..]
            .iter()
            .rev()
            .filter(|frame| {
                matches!(
                    vm::action(&frame.unit, frame.id),
                    Some((Action::Call { .. } | Action::FunctionBody, _))
                ) || frame.id == 0
            })
            .take(32)
        {
            let offset = frame.unit.blocks()[frame.id as usize].code[0].span.start;
            if !stack.is_empty() {
                stack.push('\n');
            }
            write!(stack, "at <script>+{offset}").map_err(|_| Fault::Internal)?;
        }
        self.charge_text(stack.len())?;
        Ok(stack.encode_utf16().collect())
    }

    fn error_property(&mut self, key: Key, name: &str, value: V) -> Js<()> {
        if !self.define_own(key, name.into(), Property::hidden(value))? {
            return Err(Fault::Internal);
        }
        Ok(())
    }

    // Promise.any creates the errors list directly, without invoking
    // user code through AggregateError or Array.prototype[Symbol.iterator].
    pub(super) fn aggregate_rejection(&mut self, errors: Key) -> Js<V> {
        let proto = self.intrinsic("AggregateError.prototype")?;
        let stack = self.error_stack()?;
        let key = self.alloc(Cell::Object(JsObject::new(
            Some(proto),
            ObjectKind::Error(stack),
        )))?;
        self.error_property(key, "errors", V::Object(errors))?;
        Ok(V::Object(key))
    }

    pub(super) fn native_error(&mut self, kind: NativeError, message: &str) -> Js<V> {
        let proto = self.intrinsic(&format!("{}.prototype", kind.name()))?;
        self.charge_text(message.len())?;
        let stack = self.error_stack()?;
        let key = self.alloc(Cell::Object(JsObject::new(
            Some(proto),
            ObjectKind::Error(stack),
        )))?;
        self.error_property(key, "message", V::text(message))?;
        Ok(V::Object(key))
    }

    fn error_text(&mut self, k: Key, name: &str, default: &str) -> Js<V> {
        let value = self.get(k, name)?;
        if value == V::Undefined {
            Ok(V::text(default))
        } else {
            self.text_value(value)
        }
    }
    pub(super) fn error_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        if id == "Error.getStack" {
            return Ok(match &self.object(this.key()?)?.kind {
                ObjectKind::Error(stack) => V::String(stack.clone()),
                _ => V::Undefined,
            });
        }
        if id == "Error.setStack" {
            let k = this.key()?;
            let value = arg(args, 0);
            if !matches!(value, V::String(_)) {
                return Err(Fault::Native(NativeError::Type, "Expected stack string"));
            }
            if k != self.intrinsic("Error.prototype")? {
                if self.own(k, "stack")?.is_none() {
                    self.property(k, "stack".into(), value)?;
                    return Ok(V::Undefined);
                }
                if self.set(k, "stack".into(), value)? {
                    return Ok(V::Undefined);
                }
            }
            return Err(Fault::Native(NativeError::Type, "Cannot set error stack"));
        }
        if id == "Error.isError" {
            return Ok(V::Bool(
                matches!(args.first(),Some(V::Object(k)) if self.object(*k).is_ok_and(|o|matches!(o.kind,ObjectKind::Error(_)))),
            ));
        }
        if id == "Error.prototype.toString" {
            let k = this.key()?;
            let name = self.error_text(k, "name", "Error")?;
            let message = self.error_text(k, "message", "")?;
            if name == V::text("") {
                return Ok(message);
            }
            if message == V::text("") {
                return Ok(name);
            }
            let prefix = self.concat(&name, &V::text(": "))?;
            return self.concat(&prefix, &message);
        }
        let proto = self.creation_prototype(new_target, id)?;
        let stack = self.error_stack()?;
        let key = self.alloc(Cell::Object(JsObject::new(
            Some(proto),
            ObjectKind::Error(stack),
        )))?;
        let offset = match id {
            "AggregateError" => 1,
            "SuppressedError" => 2,
            _ => 0,
        };
        let message = arg(args, offset);
        if message != V::Undefined {
            let text = self.text_value(message)?;
            self.error_property(key, "message", text)?;
        }
        if id == "SuppressedError" {
            self.error_property(key, "error", arg(args, 0))?;
            self.error_property(key, "suppressed", arg(args, 1))?;
        } else if let Some(V::Object(options)) = args.get(offset + 1)
            && self.has(*options, "cause")?
        {
            let cause = self.get(*options, "cause")?;
            self.error_property(key, "cause", cause)?;
        }
        if id == "AggregateError" {
            let iter = self.iterator(arg(args, 0))?;
            let mut errors = Vec::new();
            while let Some(item) = self.advance(&iter)? {
                if errors.len() >= self.limits.operands {
                    return Err(Fault::Limit("aggregate errors"));
                }
                item.trace(&mut |k| self.temporary.push(k));
                errors.push(item);
            }
            let list = self.array_of(errors)?;
            self.error_property(key, "errors", list)?;
        }
        Ok(V::Object(key))
    }
}

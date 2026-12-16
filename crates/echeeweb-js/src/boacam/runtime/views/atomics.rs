//! Each backing store belongs to one interpreter agent. The exclusive runtime
//! borrow covers the entire read-modify-write operation after user callbacks.
//! Cross-agent storage will need synchronization and a shared waiter list.
use super::*;

fn integer(n: f64) -> f64 {
    let n = n.trunc();
    if n.is_nan() || n == 0.0 { 0.0 } else { n }
}

impl Runtime {
    fn atomic_operand(&mut self, element: Element, v: V) -> Js<(V, u64)> {
        let v = self.primitive(v, "number")?;
        let converted = if matches!(element, Element::BigInt64 | Element::BigUint64) {
            V::big(v.to_big(false)?)
        } else {
            V::Number(integer(v.number()?))
        };
        let bits = buffer::encode(element, numeric(element, &converted)?).ok_or(Fault::Internal)?;
        Ok((converted, bits))
    }

    pub(in super::super) fn atomics_builtin(&mut self, op: &str, args: &[V]) -> Js<V> {
        let first = arg(args, 0);
        if op == "isLockFree" {
            let size = integer(self.primitive(first, "number")?.number()?);
            return Ok(V::Bool(
                size == 4.
                    || size == 1. && cfg!(target_has_atomic = "8")
                    || size == 2. && cfg!(target_has_atomic = "16")
                    || size == 8. && cfg!(target_has_atomic = "64"),
            ));
        }
        if op == "pause" {
            match first {
                V::Undefined => (),
                V::Number(n) if n.fract() == 0. => (),
                _ => {
                    return Err(Fault::Native(
                        NativeError::Type,
                        "Expected an integral pause count",
                    ));
                }
            }
            std::hint::spin_loop();
            return Ok(V::Undefined);
        }
        let V::Object(k) = first else {
            return Err(incompatible());
        };
        let view = self.view(k)?;
        let e = view.element.ok_or_else(incompatible)?;
        let wait = matches!(op, "wait" | "waitAsync");
        let valid = if wait || op == "notify" {
            matches!(e, Element::Int32 | Element::BigInt64)
        } else {
            matches!(
                e,
                Element::Int8
                    | Element::Uint8
                    | Element::Int16
                    | Element::Uint16
                    | Element::Int32
                    | Element::Uint32
                    | Element::BigInt64
                    | Element::BigUint64
            )
        };
        let store = self.storage(view.buffer)?;
        if !valid
            || (wait && !store.shared)
            || (store.immutable && !matches!(op, "load" | "notify"))
        {
            return Err(incompatible());
        }
        let len = view.span(store).ok_or_else(incompatible)? / e.width();
        let i = index(&self.primitive(arg(args, 1), "number")?)?;
        if i >= len {
            return Err(range());
        }
        if op == "notify" {
            // Count conversion can throw even when there are no waiters.
            self.primitive(arg(args, 2), "number")?.number()?;
            return Ok(V::Number(0.));
        }
        let (value, bits) = if op == "load" {
            (V::Undefined, 0)
        } else {
            self.atomic_operand(e, arg(args, 2))?
        };
        let replacement = if op == "compareExchange" {
            self.atomic_operand(e, arg(args, 3))?.1
        } else {
            0
        };
        let timeout = if wait {
            self.primitive(arg(args, 3), "number")?.number()?
        } else {
            f64::NAN
        };
        if op == "wait" {
            return Err(Fault::Native(
                NativeError::Type,
                "The main agent cannot block",
            ));
        }
        // Index or operand conversion can detach or shrink the buffer.
        let store = self.storage_mut(view.buffer)?;
        if i >= view.span(store).ok_or_else(incompatible)? / e.width() {
            return Err(incompatible());
        }
        let offset = view.start + i * e.width();
        let old = e.read(&store.bytes, offset, true).ok_or(Fault::Internal)?;
        let current = buffer::encode(e, old).ok_or(Fault::Internal)?;
        let next = match op {
            "load" => return Ok(old.into()),
            "waitAsync" => {
                let status = if current != bits {
                    "not-equal"
                } else if timeout <= 0. {
                    "timed-out"
                } else {
                    return Err(Fault::Unsupported("asynchronous Atomics waiter"));
                };
                let result = self.plain()?;
                self.property(result, "async".into(), V::Bool(false))?;
                self.property(result, "value".into(), V::text(status))?;
                return Ok(V::Object(result));
            }
            "store" | "exchange" => bits,
            "compareExchange" if current == bits => replacement,
            "compareExchange" => return Ok(old.into()),
            "add" => current.wrapping_add(bits),
            "sub" => current.wrapping_sub(bits),
            "and" => current & bits,
            "or" => current | bits,
            "xor" => current ^ bits,
            _ => return Err(Fault::Internal),
        };
        e.write(&mut store.bytes, offset, true, buffer::decode(e, next))
            .ok_or(Fault::Internal)?;
        Ok(if op == "store" { value } else { old.into() })
    }
}

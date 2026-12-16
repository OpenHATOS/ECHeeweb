//! BigInt arithmetic. Cap growth before shifts and exponentiation.
use super::*;
use ibig::{IBig, ops::UnsignedAbs};
use std::cmp::Ordering;

const MAX_BITS: usize = 1 << 18;
fn bits(n: &IBig) -> usize {
    n.unsigned_abs().bit_len()
}
fn limit() -> Fault {
    Fault::Limit("BigInt bits")
}
fn syntax() -> Fault {
    Fault::Native(NativeError::Syntax, "Invalid BigInt")
}
pub(super) fn parse(input: &str) -> Js<IBig> {
    let s =
        input.trim_matches(|ch: char| (ch.is_whitespace() && ch != '\u{85}') || ch == '\u{feff}');
    if s.is_empty() {
        return Ok(IBig::from(0));
    }
    let (base, digits) = match s.as_bytes() {
        [b'0', b'b' | b'B', ..] => (2, &s[2..]),
        [b'0', b'o' | b'O', ..] => (8, &s[2..]),
        [b'0', b'x' | b'X', ..] => (16, &s[2..]),
        _ => (10, s),
    };
    let raw = if base == 10 {
        digits.strip_prefix(['+', '-']).unwrap_or(digits)
    } else {
        digits
    };
    if raw.is_empty() || !raw.chars().all(|c| c.is_digit(base)) {
        return Err(syntax());
    }
    let significant = raw.trim_start_matches('0');
    if significant.len() > MAX_BITS {
        return Err(limit());
    }
    let n = IBig::from_str_radix(digits, base).map_err(|_| syntax())?;
    if bits(&n) > MAX_BITS {
        return Err(limit());
    }
    Ok(n)
}

fn integer(x: f64) -> Js<IBig> {
    if !x.is_finite() || x.fract() != 0.0 {
        return Err(Fault::Native(NativeError::Range, "Expected integer"));
    }
    if x.abs() < 9007199254740992.0 {
        return Ok(IBig::from(x as i64));
    }
    let b = x.to_bits();
    let shift = ((b >> 52) & 2047) as usize - 1075;
    let n = IBig::from((b & ((1u64 << 52) - 1)) | (1u64 << 52)) << shift;
    Ok(if x < 0.0 { -n } else { n })
}

impl V {
    pub(super) fn big(n: IBig) -> Self {
        V::Big(Rc::new(n))
    }
    pub(super) fn to_big(&self, allow_number: bool) -> Js<IBig> {
        match self {
            V::Big(n) => Ok((**n).clone()),
            V::Bool(b) => Ok(IBig::from(u8::from(*b))),
            V::String(_) => parse(&self.display()),
            V::Number(n) if allow_number => integer(*n),
            _ => Err(Fault::Native(NativeError::Type, "Expected BigInt")),
        }
    }
}

fn compare(n: &IBig, v: &V) -> Js<Option<Ordering>> {
    match v {
        V::Number(x) if x.is_nan() => Ok(None),
        V::Number(x) if x.is_infinite() => Ok(Some(if *x > 0.0 {
            Ordering::Less
        } else {
            Ordering::Greater
        })),
        V::Number(x) => {
            let ord = n.cmp(&integer(x.trunc())?);
            Ok(Some(if ord == Ordering::Equal && x.fract() != 0.0 {
                if *x > 0.0 {
                    Ordering::Less
                } else {
                    Ordering::Greater
                }
            } else {
                ord
            }))
        }
        V::Null => Ok(Some(n.cmp(&IBig::from(0)))),
        V::Undefined => Ok(None),
        _ => match v.to_big(false) {
            Ok(x) => Ok(Some(n.cmp(&x))),
            Err(Fault::Native(NativeError::Syntax, _)) if matches!(v, V::String(_)) => Ok(None),
            Err(e) => Err(e),
        },
    }
}

pub(super) fn binary(op: &str, a: &V, b: &V) -> Js<V> {
    if matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=") {
        if (a.nullish() || b.nullish()) && matches!(op, "==" | "!=") {
            return Ok(V::Bool(op == "!="));
        }
        let ord = match (a, b) {
            (V::Big(n), v) => compare(n, v)?,
            (v, V::Big(n)) => compare(n, v)?.map(Ordering::reverse),
            _ => return Err(Fault::Internal),
        };
        return Ok(V::Bool(match op {
            "==" => ord == Some(Ordering::Equal),
            "!=" => ord != Some(Ordering::Equal),
            "<" => ord.is_some_and(Ordering::is_lt),
            "<=" => ord.is_some_and(Ordering::is_le),
            ">" => ord.is_some_and(Ordering::is_gt),
            _ => ord.is_some_and(Ordering::is_ge),
        }));
    }
    let (V::Big(a), V::Big(b)) = (a, b) else {
        return Err(Fault::Native(NativeError::Type, "Mixed BigInt and Number"));
    };
    let (a, b) = (&**a, &**b);
    let zero = IBig::from(0);
    let result = match op {
        "+" => a + b,
        "-" => a - b,
        "*" => a * b,
        "/" | "%" if b == &zero => {
            return Err(Fault::Native(NativeError::Range, "Division by zero"));
        }
        "/" => a / b,
        "%" => a % b,
        "&" => a & b,
        "|" => a | b,
        "^" => a ^ b,
        "**" => {
            if b < &zero {
                return Err(Fault::Native(NativeError::Range, "Negative exponent"));
            }
            if b == &zero {
                IBig::from(1)
            } else if a == &zero {
                zero
            } else if bits(a) == 1 {
                if a < &zero && (b & IBig::from(1)) != zero {
                    IBig::from(-1)
                } else {
                    IBig::from(1)
                }
            } else {
                let exp = usize::try_from(b).map_err(|_| limit())?;
                if exp > MAX_BITS / (bits(a) - 1) {
                    return Err(limit());
                }
                a.pow(exp)
            }
        }
        ">>" | "<<" => {
            let left = (op == "<<") != (b < &zero);
            let shift = usize::try_from(b.unsigned_abs()).unwrap_or(usize::MAX);
            if a == &zero {
                zero
            } else if !left {
                a >> shift.min(MAX_BITS + 1)
            } else if shift > MAX_BITS.checked_sub(bits(a)).ok_or_else(limit)? {
                return Err(limit());
            } else {
                a << shift
            }
        }
        _ => return Err(Fault::Native(NativeError::Type, "Invalid BigInt operator")),
    };
    checked(result)
}

pub(super) fn checked(result: IBig) -> Js<V> {
    if bits(&result) > MAX_BITS {
        return Err(limit());
    }
    Ok(V::big(result))
}
pub(super) fn truncate(n: IBig, width: usize, signed: bool) -> Js<IBig> {
    if width == 0 {
        return Ok(IBig::from(0));
    }
    if width > MAX_BITS {
        return if signed || n >= IBig::from(0) {
            Ok(n)
        } else {
            Err(limit())
        };
    }
    let modulus = IBig::from(1) << width;
    let value = n & (&modulus - IBig::from(1));
    Ok(if signed && value >= (&modulus >> 1usize) {
        value - modulus
    } else {
        value
    })
}
pub(super) fn builtin(rt: &mut Runtime, id: &str, this: V, args: &[V]) -> Js<V> {
    let x = super::builtin::arg(args, 0);
    match id {
        "BigInt" => Ok(V::big(rt.primitive(x, "number")?.to_big(true)?)),
        "BigInt.asIntN" | "BigInt.asUintN" => {
            let width = rt.primitive(x, "number")?.number()?.trunc();
            if width < 0.0 || width > 9007199254740991.0 {
                return Err(Fault::Native(NativeError::Range, "BigInt width"));
            }
            let n = rt
                .primitive(super::builtin::arg(args, 1), "number")?
                .to_big(false)?;
            Ok(V::big(truncate(n, width as usize, id == "BigInt.asIntN")?))
        }
        "BigInt.prototype.valueOf" | "BigInt.prototype.toString" if !matches!(this, V::Big(_)) => {
            Err(Fault::Native(NativeError::Type, "Expected BigInt"))
        }
        "BigInt.prototype.valueOf" => Ok(this),
        "BigInt.prototype.toString" => {
            let radix = if x == V::Undefined {
                10
            } else {
                rt.primitive(x, "number")?.number()? as u32
            };
            if !(2..=36).contains(&radix) {
                return Err(Fault::Native(NativeError::Range, "Invalid radix"));
            }
            Ok(V::text(&this.to_big(false)?.in_radix(radix).to_string()))
        }
        _ => Err(Fault::Internal),
    }
}

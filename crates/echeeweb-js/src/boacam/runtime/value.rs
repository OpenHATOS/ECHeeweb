use super::*;

pub(super) type Result<T> = std::result::Result<T, Fault>;
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Value {
    Empty,
    Uninitialized,
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    Big(Rc<ibig::IBig>),
    String(Rc<[u16]>),
    Object(Key),
    Symbol(Key),
    Private {
        owner: Option<Key>,
        token: Key,
    },
    Ref {
        owner: Option<Key>,
        super_this: Option<Rc<V>>,
        computed: Option<Rc<V>>,
        member: bool,
        primitive: bool,
        name: Rc<str>,
        strict: bool,
    },
}
#[derive(Debug)]
pub(super) enum Fault {
    Throw(V),
    Native(NativeError, &'static str),
    Return(V),
    Break(Option<Rc<str>>, V),
    Continue(Option<Rc<str>>, V),
    ShortCircuit,
    Limit(&'static str),
    Unsupported(&'static str),
    Internal,
}
impl Fault {
    pub(super) fn update_empty(mut self, previous: &V) -> Self {
        if let Self::Break(_, v) | Self::Continue(_, v) = &mut self
            && *v == V::Empty
        {
            *v = previous.clone();
        }
        self
    }
    pub(super) fn exception(self) -> Exception {
        match self {
            Self::Native(kind, msg) => {
                Exception::new(ExceptionKind::Thrown, format!("{}: {msg}", kind.name()))
            }
            Self::Throw(v) => Exception::new(ExceptionKind::Thrown, v.display()),
            Self::Limit(reason) => {
                Exception::new(ExceptionKind::Limit, format!("Boacam limit: {reason}"))
            }
            Self::Unsupported(feature) => Exception::new(
                ExceptionKind::Unsupported,
                format!("Unsupported Boacam operation: {feature}"),
            ),
            _ => Exception::new(ExceptionKind::Engine, "Invalid Boacam execution state"),
        }
    }
    pub(super) fn fatal(&self) -> bool {
        matches!(self, Self::Unsupported(_) | Self::Internal | Self::Limit(_))
    }
}
impl Trace for V {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        if let Self::Private { owner, token } = self {
            visit(*token);
            if let Some(k) = owner {
                visit(*k)
            }
        }
        if let Self::Ref {
            super_this: Some(v),
            ..
        } = self
        {
            v.trace(visit)
        }
        if let Self::Ref {
            computed: Some(value),
            ..
        } = self
        {
            value.trace(visit)
        }
        if let Self::Object(k) | Self::Symbol(k) | Self::Ref { owner: Some(k), .. } = self {
            visit(*k);
        }
    }
}
impl V {
    pub(super) fn key(&self) -> Js<Key> {
        if let Self::Object(key) = self {
            Ok(*key)
        } else {
            Err(Fault::Native(NativeError::Type, "Expected object"))
        }
    }
    pub(super) fn text(s: &str) -> Self {
        Self::String(s.encode_utf16().collect())
    }
    pub(super) fn snapshot(&self) -> ScriptValue {
        match self {
            Self::Bool(b) => ScriptValue::Boolean(*b),
            Self::Number(n) => ScriptValue::Number(*n),
            Self::String(_) => ScriptValue::String(self.display()),
            Self::Symbol(_) | Self::Big(_) | Self::Object(_) => ScriptValue::Object,
            Self::Null => ScriptValue::Null,
            _ => ScriptValue::Undefined,
        }
    }
    /// Keep ordinary identifier spellings. Escape both the sentinel and
    /// isolated surrogates so an escaped code unit never aliases text.
    pub(super) fn property_key(&self) -> Js<String> {
        if let Self::Symbol(k) = self {
            return Ok(k.symbol_name());
        }
        let Self::String(units) = self else {
            if matches!(self, Self::Object(_)) {
                return Err(Fault::Unsupported("object property key conversion"));
            }
            return Ok(self.display());
        };
        let mut out = String::new();
        for c in char::decode_utf16(units.iter().copied()) {
            match c {
                Ok('\0') => out.push_str("\0\0"),
                Ok(c) => out.push(c),
                Err(e) => {
                    use std::fmt::Write;
                    let _ = write!(out, "\0{:04X}", e.unpaired_surrogate());
                }
            }
        }
        Ok(out)
    }
    pub(super) fn display(&self) -> String {
        match self {
            Self::Big(n) => n.to_string(),
            Self::Number(n) => ryu_js::Buffer::new().format(*n).to_string(),
            Self::String(units) => {
                use std::fmt::Write;
                let mut out = String::new();
                for ch in char::decode_utf16(units.iter().copied()) {
                    match ch {
                        Ok(c) => out.push(c),
                        Err(e) => {
                            let _ = write!(out, "\\u{:04X}", e.unpaired_surrogate());
                        }
                    }
                }
                out
            }
            Self::Bool(b) => b.to_string(),
            Self::Null => "null".into(),
            Self::Object(_) => "[object Object]".into(),
            _ => "undefined".into(),
        }
    }
    pub(super) fn truth(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Big(n) => **n != ibig::IBig::from(0),
            Self::Number(n) => *n != 0.0 && !n.is_nan(),
            Self::String(s) => !s.is_empty(),
            Self::Symbol(_) | Self::Object(_) => true,
            _ => false,
        }
    }
    pub(super) fn nullish(&self) -> bool {
        matches!(self, Self::Null | Self::Undefined)
    }
    pub(super) fn number(&self) -> Js<f64> {
        Ok(match self {
            Self::Number(n) => *n,
            Self::Bool(b) => u8::from(*b) as f64,
            Self::Null => 0.0,
            Self::Undefined => f64::NAN,
            Self::String(_) => {
                let s = self.display();
                let text = s.trim_matches(|c: char| {
                    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
                });
                match text {
                    "" => 0.0,
                    "+Infinity" | "Infinity" => f64::INFINITY,
                    "-Infinity" => f64::NEG_INFINITY,
                    _ if ["0x", "0X", "0b", "0B", "0o", "0O"]
                        .iter()
                        .any(|p| text.starts_with(*p))
                        && text.len() > 2 =>
                    {
                        let radix = match text.as_bytes()[1] {
                            b'x' | b'X' => 16,
                            b'b' | b'B' => 2,
                            _ => 8,
                        };
                        radix_number(&text[2..], radix)
                    }
                    _ if text.contains(['i', 'I']) => f64::NAN,
                    _ => text.parse().unwrap_or(f64::NAN),
                }
            }
            Self::Symbol(_) => {
                return Err(Fault::Native(
                    NativeError::Type,
                    "Cannot convert symbol to number",
                ));
            }
            Self::Big(_) => return Err(Fault::Native(NativeError::Type, "BigInt to Number")),
            Self::Object(_) => return Err(Fault::Unsupported("object coercion")),
            _ => return Err(Fault::Internal),
        })
    }
    pub(super) fn unary(&self, op: &str) -> Js<V> {
        if let Self::Big(n) = self {
            match op {
                "-" => return Ok(V::big(-&**n)),
                "~" => return bigint::checked(!&**n),
                _ => {}
            }
        }
        Ok(match op {
            "!" => V::Bool(!self.truth()),
            "+" => V::Number(self.number()?),
            "-" => V::Number(-self.number()?),
            "~" => V::Number(!int32(self.number()?) as f64),
            "void" => V::Undefined,
            _ => return Err(Fault::Internal),
        })
    }
}
/// For a power-of-two radix, retain the leading 53 bits plus the
/// round bit and a sticky bit. Round only once, ties to even.
fn radix_number(text: &str, radix: u32) -> f64 {
    let mut bits = 0usize;
    let mut significand = 0u64;
    let mut round = false;
    let mut sticky = false;
    for digit in text.chars() {
        let Some(digit) = digit.to_digit(radix) else {
            return f64::NAN;
        };
        for shift in (0..radix.ilog2()).rev() {
            let bit = (digit >> shift) & 1;
            if bits == 0 && bit == 0 {
                continue;
            }
            match bits {
                0..53 => significand = (significand << 1) | u64::from(bit),
                53 => round = bit != 0,
                _ => sticky |= bit != 0,
            }
            bits += 1;
        }
    }
    if bits <= 53 {
        return significand as f64;
    }
    if bits > 1024 {
        return f64::INFINITY;
    }
    if round && (sticky || significand & 1 != 0) {
        significand += 1
    }
    (significand as f64) * 2.0_f64.powi((bits - 53) as i32)
}

pub(super) fn int32(n: f64) -> i32 {
    (n.trunc() % 4294967296.0) as i64 as i32
}

impl Runtime {
    pub(super) fn primitive(&mut self, value: V, hint: &str) -> Js<V> {
        let V::Object(k) = value else {
            return Ok(value);
        };
        let method = self.get(k, &self.symbols.well_known("toPrimitive")?.symbol_name())?;
        if !method.nullish() {
            let v = self.invoke(method, value, &[V::text(hint)], false)?;
            if !matches!(v, V::Object(_)) {
                return Ok(v);
            }
        } else {
            let order = if hint == "string" {
                ["toString", "valueOf"]
            } else {
                ["valueOf", "toString"]
            };
            for name in order {
                let f = self.get(k, name)?;
                if self.callable(&f) {
                    let v = self.invoke(f, V::Object(k), &[], false)?;
                    if !matches!(v, V::Object(_)) {
                        return Ok(v);
                    }
                }
            }
        }
        Err(Fault::Native(
            NativeError::Type,
            "Expected a primitive value",
        ))
    }
    pub(super) fn text_value(&mut self, value: V) -> Js<V> {
        match self.primitive(value, "string")? {
            v @ V::String(_) => Ok(v),
            V::Symbol(_) => Err(Fault::Native(
                NativeError::Type,
                "Cannot convert symbol to string",
            )),
            v => Ok(V::text(&v.display())),
        }
    }
    pub(super) fn concat(&mut self, a: &V, b: &V) -> Js<V> {
        let mut result = Vec::new();
        for value in [a, b] {
            if let V::String(units) = value {
                self.charge_text(units.len())?;
                result.extend_from_slice(units);
            } else if matches!(value, V::Symbol(_)) {
                return Err(Fault::Native(
                    NativeError::Type,
                    "Cannot convert symbol to string",
                ));
            } else if matches!(value, V::Object(_)) {
                return Err(Fault::Unsupported("object coercion"));
            } else {
                let text = value.display();
                self.charge_text(text.len())?;
                result.extend(text.encode_utf16());
            }
        }
        Ok(V::String(result.into()))
    }
    pub(super) fn ordinary_has_instance(&mut self, constructor: &V, value: &V) -> Js<V> {
        if !self.callable(constructor) {
            return Ok(V::Bool(false));
        }
        let k = constructor.key()?;
        if let ObjectKind::Bound { target, .. } = self.object(k)?.kind {
            // A bound target can define its own @@hasInstance method.
            return self.binary("instanceof", value, &V::Object(target));
        }
        let V::Object(instance) = value else {
            return Ok(V::Bool(false));
        };
        let proto = self.get(k, "prototype")?.key()?;
        Ok(V::Bool(self.inherits(*instance, proto)?))
    }
    pub(super) fn binary(&mut self, op: &str, a: &V, b: &V) -> Js<V> {
        if op == "in" {
            let target = b.key()?;
            let key = self.primitive(a.clone(), "string")?.property_key()?;
            return Ok(V::Bool(self.has(target, &key)?));
        }
        if op == "instanceof" {
            let target = b.key()?;
            let name = self.symbols.well_known("hasInstance")?.symbol_name();
            let method = self.get(target, &name)?;
            if !method.nullish() {
                return Ok(V::Bool(
                    self.invoke(method, b.clone(), std::slice::from_ref(a), false)?
                        .truth(),
                ));
            }
            if !self.callable(b) {
                return Err(Fault::Native(NativeError::Type, "Not callable"));
            }
            return self.ordinary_has_instance(b, a);
        }
        if matches!(op, "===" | "!==") {
            return Ok(V::Bool((a == b) == (op == "===")));
        }
        let equality = matches!(op, "==" | "!=");
        if equality
            && (a.nullish() || b.nullish() || matches!((a, b), (V::Object(_), V::Object(_))))
        {
            return Ok(V::Bool(
                (a == b || a.nullish() && b.nullish()) == (op == "=="),
            ));
        }
        let hint = if equality || op == "+" {
            "default"
        } else {
            "number"
        };
        let left = self.primitive(a.clone(), hint)?;
        let right = self.primitive(b.clone(), hint)?;
        let (a, b) = (&left, &right);
        if equality && (matches!(a, V::Symbol(_)) || matches!(b, V::Symbol(_))) {
            return Ok(V::Bool((a == b) == (op == "==")));
        }
        if matches!(a, V::Big(_)) || matches!(b, V::Big(_)) {
            if op == "+" && (matches!(a, V::String(_)) || matches!(b, V::String(_))) {
                return self.concat(a, b);
            }
            return bigint::binary(op, a, b);
        }
        if matches!(op, "==" | "!=") {
            let equal = if a.nullish() || b.nullish() {
                a.nullish() && b.nullish()
            } else if std::mem::discriminant(a) == std::mem::discriminant(b) {
                a == b
            } else {
                a.number()? == b.number()?
            };
            return Ok(V::Bool(equal == (op == "==")));
        }
        if op == "+" && (matches!(a, V::String(_)) || matches!(b, V::String(_))) {
            return self.concat(a, b);
        }
        if let (V::String(x), V::String(y)) = (a, b) {
            match op {
                "<" => return Ok(V::Bool(x < y)),
                ">" => return Ok(V::Bool(x > y)),
                "<=" => return Ok(V::Bool(x <= y)),
                ">=" => return Ok(V::Bool(x >= y)),
                _ => {}
            }
        }
        let (x, y) = (a.number()?, b.number()?);
        let (i, j) = (int32(x), int32(y));
        Ok(V::Number(match op {
            "+" => x + y,
            "-" => x - y,
            "*" => x * y,
            "/" => x / y,
            "%" => x % y,
            "**" if x.abs() == 1.0 && y.is_infinite() => f64::NAN,
            "**" => math::power(x, y),
            "&" => (i & j) as f64,
            "|" => (i | j) as f64,
            "^" => (i ^ j) as f64,
            "<<" => (i << (j & 31)) as f64,
            ">>" => (i >> (j & 31)) as f64,
            ">>>" => ((i as u32) >> (j & 31)) as f64,
            "<" => return Ok(V::Bool(x < y)),
            ">" => return Ok(V::Bool(x > y)),
            "<=" => return Ok(V::Bool(x <= y)),
            ">=" => return Ok(V::Bool(x >= y)),
            _ => return Err(Fault::Unsupported("object operator")),
        }))
    }
    pub(super) fn literal(&mut self, c: &Constant) -> Js<V> {
        Ok(match c {
            Constant::Undefined => V::Undefined,
            Constant::Empty => V::Empty,
            Constant::Null => V::Null,
            Constant::Boolean(b) => V::Bool(*b),
            Constant::Number(n) => V::Number(*n),
            Constant::RegExp(raw) => self.regexp_literal(raw)?,
            Constant::BigInt(raw) => {
                self.charge_text(raw.len())?;
                let s = String::from_utf16(raw).map_err(|_| Fault::Internal)?;
                V::big(bigint::parse(&s.trim_end_matches('n').replace('_', ""))?)
            }
            Constant::Property(s) | Constant::Label(s) => {
                self.charge_text(s.len())?;
                V::text(s)
            }
            Constant::Template { valid: false, .. } => V::Undefined,
            Constant::String(units) | Constant::Template { raw: units, .. } => {
                self.charge_text(units.len())?;
                let raw = if matches!(c, Constant::String(_)) {
                    &units[1..units.len() - 1]
                } else {
                    units.as_slice()
                };
                V::String(decode(raw)?.into())
            }
            _ => return Err(Fault::Unsupported("literal type")),
        })
    }
}

fn decode(raw: &[u16]) -> Js<Vec<u16>> {
    let mut units = raw.iter().copied().peekable();
    let mut out = Vec::with_capacity(raw.len());
    while let Some(c) = units.next() {
        if c != 92 {
            if c == 13 {
                units.next_if_eq(&10);
                out.push(10);
            } else {
                out.push(c);
            }
            continue;
        }
        let escaped = units.next().ok_or(Fault::Internal)?;
        match escaped {
            10 | 0x2028 | 0x2029 => {}
            13 => {
                units.next_if_eq(&10);
            }
            98 => out.push(8),
            102 => out.push(12),
            110 => out.push(10),
            114 => out.push(13),
            116 => out.push(9),
            118 => out.push(11),
            48..=55 => {
                let mut n = escaped - 48;
                for _ in 0..if n < 4 { 2 } else { 1 } {
                    if let Some(d) = units.next_if(|c| (48..=55).contains(c)) {
                        n = n * 8 + d - 48;
                    } else {
                        break;
                    }
                }
                out.push(n);
            }
            120 | 117 => {
                let braced = escaped == 117 && units.next_if_eq(&123).is_some();
                let mut n = 0u32;
                let count = if braced {
                    raw.len()
                } else if escaped == 120 {
                    2
                } else {
                    4
                };
                for _ in 0..count {
                    let digit = units.next().ok_or(Fault::Internal)?;
                    if digit == 125 && braced {
                        break;
                    }
                    let d = char::from_u32(digit as u32)
                        .and_then(|c| c.to_digit(16))
                        .ok_or(Fault::Internal)?;
                    n = n
                        .checked_mul(16)
                        .and_then(|n| n.checked_add(d))
                        .ok_or(Fault::Internal)?;
                }
                if n <= 0xffff {
                    out.push(n as u16);
                } else {
                    out.extend_from_slice(
                        char::from_u32(n)
                            .ok_or(Fault::Internal)?
                            .encode_utf16(&mut [0; 2]),
                    );
                }
            }
            _ => out.push(escaped),
        }
    }
    Ok(out)
}

// Both parsers accept a prefix. The number grammar is ASCII after the
// initial whitespace, even when the rest contains a lone surrogate.
fn numeric_prefix(units: &[u16]) -> String {
    units
        .iter()
        .copied()
        .skip_while(|&c| strings::whitespace(c))
        .take_while(|&c| c < 128)
        .map(|c| char::from(c as u8))
        .collect()
}

fn decimal_prefix(s: &str) -> f64 {
    let negative = s.starts_with('-');
    let magnitude = s.strip_prefix(['+', '-']).unwrap_or(s);
    if magnitude.starts_with("Infinity") {
        return if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let after_integer = magnitude.trim_start_matches(|c: char| c.is_ascii_digit());
    let mut rest = if let Some(fraction) = after_integer.strip_prefix('.') {
        fraction.trim_start_matches(|c: char| c.is_ascii_digit())
    } else {
        after_integer
    };
    if let Some(exponent) = rest.strip_prefix(['e', 'E']) {
        let digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        let tail = digits.trim_start_matches(|c: char| c.is_ascii_digit());
        if tail.len() != digits.len() {
            rest = tail;
        }
    }
    s[..s.len() - rest.len()].parse().unwrap_or(f64::NAN)
}

fn integer_prefix(s: &str, radix: i32) -> f64 {
    if radix != 0 && !(2..=36).contains(&radix) {
        return f64::NAN;
    }
    let mut digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    let base = if matches!(radix, 0 | 16) && (digits.starts_with("0x") || digits.starts_with("0X"))
    {
        digits = &digits[2..];
        16
    } else if radix == 0 {
        10
    } else {
        radix as u32
    };
    let end = digits
        .find(|c: char| !c.is_digit(base))
        .unwrap_or(digits.len());
    if end == 0 {
        return f64::NAN;
    }
    let significant = digits[..end].trim_start_matches('0');
    let value = if significant.is_empty() {
        0.0
    } else if significant.len() > 1024 {
        f64::INFINITY
    } else if base.is_power_of_two() {
        radix_number(significant, base)
    } else if base == 10 {
        significant.parse().unwrap_or(f64::NAN)
    } else {
        ibig::UBig::from_str_radix(significant, base).map_or(f64::NAN, |n| n.to_f64())
    };
    if s.starts_with('-') { -value } else { value }
}

impl Runtime {
    pub(super) fn parse_numeric(&mut self, id: &str, args: &[V]) -> Js<V> {
        // ToString precedes the radix conversion, which may execute JS.
        let text = self.units(builtin::arg(args, 0))?;
        let prefix = numeric_prefix(&text);
        let n = if id == "parseFloat" {
            decimal_prefix(&prefix)
        } else {
            let radix = int32(self.primitive(builtin::arg(args, 1), "number")?.number()?);
            integer_prefix(&prefix, radix)
        };
        Ok(V::Number(n))
    }
}

//! Decimal number methods. A finite binary64 value is an integer times
//! 2^-1074, so 1074 fractional decimal places suffice for an exact expansion.
//! Round once, on positive magnitudes, with ties toward the larger integer.
use super::*;

fn round(digits: &mut String, keep: usize) -> bool {
    let mut carry = false;
    let up = digits.as_bytes().get(keep).is_some_and(|d| *d >= b'5');
    digits.truncate(keep);
    if up {
        while let Some(d) = digits.pop() {
            if d != '9' {
                digits.push(char::from(d as u8 + 1));
                break;
            }
        }
        if digits.is_empty() {
            carry = true;
            digits.push('1')
        }
    }
    while digits.len() < keep {
        digits.push('0')
    }
    carry
}

fn fixed(n: f64, places: usize) -> String {
    let mut digits = format!("{n:.1074}");
    let point = digits.find('.').unwrap_or(1);
    digits.remove(point);
    let keep = point + places;
    if round(&mut digits, keep) {
        digits.push('0')
    }
    if places != 0 {
        digits.insert(digits.len() - places, '.')
    }
    digits
}

fn significant(n: f64, count: Option<usize>, exponential: bool) -> Js<String> {
    let decimal = if count.is_none() {
        ryu_js::Buffer::new().format(n).to_owned()
    } else {
        format!("{n:.1074e}")
    };
    let (mantissa, exp) = decimal.split_once('e').unwrap_or((&decimal, "0"));
    let mut exponent = exp.parse::<i32>().map_err(|_| Fault::Internal)?;
    let point = mantissa.find('.').unwrap_or(mantissa.len());
    let raw = mantissa.replace('.', "");
    let leading = raw.bytes().take_while(|d| *d == b'0').count();
    let mut digits = if n == 0. {
        "0".to_owned()
    } else {
        exponent += point as i32 - leading as i32 - 1;
        raw[leading..].trim_end_matches('0').to_owned()
    };
    if let Some(keep) = count
        && round(&mut digits, keep)
    {
        exponent += 1
    }
    if exponential || exponent < -6 || exponent >= digits.len() as i32 {
        if digits.len() > 1 {
            digits.insert(1, '.')
        }
        Ok(format!("{digits}e{exponent:+}"))
    } else if exponent < 0 {
        Ok(format!(
            "0.{}{digits}",
            "0".repeat((-1 - exponent) as usize)
        ))
    } else {
        let point = exponent as usize + 1;
        if point < digits.len() {
            digits.insert(point, '.')
        }
        Ok(digits)
    }
}

impl Runtime {
    pub(super) fn number_digits(&mut self, this: V, method: &str, arg: V) -> Js<V> {
        let value = if let V::Object(k) = this {
            self.receiver(k, true).map_err(|_| incompatible())?
        } else {
            this
        };
        let V::Number(n) = value else {
            return Err(incompatible());
        };
        if method == "toPrecision" && arg == V::Undefined {
            return self.text_value(value);
        }
        let omitted = arg == V::Undefined;
        let digits = self.integer(arg)?;
        if method != "toFixed" && !n.is_finite() {
            return self.text_value(value);
        }
        let min = if method == "toPrecision" { 1. } else { 0. };
        if !(min..=100.).contains(&digits) {
            return Err(range());
        }
        if !n.is_finite() || (method == "toFixed" && n.abs() >= 1e21) {
            return self.text_value(value);
        }
        let digits = digits as usize;
        let mut text = match method {
            "toFixed" => fixed(n.abs(), digits),
            "toPrecision" => significant(n.abs(), Some(digits), false)?,
            _ => significant(n.abs(), (!omitted).then_some(digits + 1), true)?,
        };
        if n < 0. {
            text.insert(0, '-')
        }
        self.charge_text(text.len())?;
        Ok(V::text(&text))
    }
}

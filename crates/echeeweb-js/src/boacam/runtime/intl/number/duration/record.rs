//! Duration fields in descending unit order. Keep the original integral
//! number values exact even above the JavaScript safe integer range.
use super::*;

const NANOS: [i128; 7] = [
    86_400_000_000_000,
    3_600_000_000_000,
    60_000_000_000,
    1_000_000_000,
    1_000_000,
    1_000,
    1,
];
const MAX_TIME: i128 = (1i128 << 53) * 1_000_000_000;

fn validate(values: [i128; 10]) -> Js<[i128; 10]> {
    let negative = values.iter().any(|&n| n < 0);
    if (negative && values.iter().any(|&n| n > 0))
        || values[..3].iter().any(|n| n.unsigned_abs() >= 1 << 32)
    {
        return Err(invalid());
    }
    let mut total = 0;
    for (&n, factor) in values[3..].iter().zip(NANOS) {
        total = n.saturating_mul(factor).saturating_add(total);
    }
    if total.unsigned_abs() >= MAX_TIME as u128 {
        return Err(invalid());
    }
    Ok(values)
}

impl Runtime {
    pub(in super::super::super::super) fn duration_fields(&mut self, value: V) -> Js<[i128; 10]> {
        if let V::String(units) = value {
            self.charge_text(units.len())?;
            return parse(&String::from_utf16(&units).map_err(|_| invalid())?);
        }
        let V::Object(key) = value else {
            return Err(incompatible());
        };
        // Branded durations expose internal slots even when their
        // prototype getters have been replaced.
        if let ObjectKind::Duration(v) = &self.object(key)?.kind {
            return Ok(Self::stored_duration(v));
        }
        self.update_duration(key, [0; 10])
    }
    pub(in super::super::super::super) fn stored_duration(v: &temporal_rs::Duration) -> [i128; 10] {
        [
            v.years().into(),
            v.months().into(),
            v.weeks().into(),
            v.days().into(),
            v.hours().into(),
            v.minutes().into(),
            v.seconds().into(),
            v.milliseconds().into(),
            v.microseconds(),
            v.nanoseconds(),
        ]
    }
    pub(in super::super::super::super) fn update_duration(
        &mut self,
        key: Key,
        mut values: [i128; 10],
    ) -> Js<[i128; 10]> {
        let mut found = false;
        // ECMA-402 reads the fields in alphabetical order, not display order.
        for index in [3, 4, 8, 7, 5, 1, 9, 6, 2, 0] {
            let input = self.get(key, UNITS[index])?;
            if input == V::Undefined {
                continue;
            }
            found = true;
            let n = self.primitive(input, "number")?.number()?;
            if n.fract() != 0. {
                return Err(invalid());
            }
            // Out-of-range values saturate and fail validation after all getters.
            values[index] = n as i128;
        }
        if !found {
            return Err(incompatible());
        }
        validate(values)
    }
}

fn parse(text: &str) -> Js<[i128; 10]> {
    let mut input = text.as_bytes();
    let negative = input.starts_with(b"-");
    if negative || input.starts_with(b"+") {
        input = &input[1..];
    }
    if !input.first().is_some_and(|c| c.eq_ignore_ascii_case(&b'P')) {
        return Err(invalid());
    }
    input = &input[1..];
    let mut values = [0; 10];
    let mut next = 0;
    let mut time = false;
    let mut found = false;
    while !input.is_empty() {
        if input[0].eq_ignore_ascii_case(&b'T') {
            if time {
                return Err(invalid());
            }
            time = true;
            input = &input[1..];
            next = 4;
        }
        let digits = input.iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 {
            return Err(invalid());
        }
        let n = std::str::from_utf8(&input[..digits])
            .map_err(|_| invalid())?
            .parse::<i128>()
            .map_err(|_| invalid())?;
        input = &input[digits..];
        let mut fraction = None;
        if matches!(input.first(), Some(b'.' | b',')) {
            input = &input[1..];
            let len = input.iter().take_while(|b| b.is_ascii_digit()).count();
            if !time || !(1..=9).contains(&len) {
                return Err(invalid());
            }
            let numerator = input[..len]
                .iter()
                .fold(0i128, |v, c| v * 10 + i128::from(c - b'0'));
            fraction = Some((numerator, 10i128.pow(len as u32)));
            input = &input[len..];
        }
        let (letter, rest) = input.split_first().ok_or_else(invalid)?;
        let index = match (time, letter.to_ascii_uppercase()) {
            (false, b'Y') => 0,
            (false, b'M') => 1,
            (false, b'W') => 2,
            (false, b'D') => 3,
            (true, b'H') => 4,
            (true, b'M') => 5,
            (true, b'S') => 6,
            _ => return Err(invalid()),
        };
        if index < next {
            return Err(invalid());
        }
        next = index + 1;
        values[index] = n;
        if let Some((numerator, denominator)) = fraction {
            if !rest.is_empty() {
                return Err(invalid());
            }
            let mut nanos = numerator * NANOS[index - 3] / denominator;
            for j in index + 1..10 {
                values[j] = nanos / NANOS[j - 3];
                nanos %= NANOS[j - 3];
            }
        }
        found = true;
        input = rest;
    }
    if !found {
        return Err(invalid());
    }
    if negative {
        values = values.map(|n| -n);
    }
    validate(values)
}

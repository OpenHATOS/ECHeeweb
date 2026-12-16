//! Nondecimal fractions. At each digit count, check the two adjacent
//! multiples of radix^-count against the binary64 rounding interval.
use super::*;
use ibig::UBig;

pub(super) fn fraction(n: f64, radix: u32) -> Js<String> {
    debug_assert!(n.is_finite() && n.fract() != 0.);
    let bits = n.abs().to_bits();
    let exponent = (bits >> 52) as usize;
    let mantissa = bits & ((1 << 52) - 1);
    let significand = mantissa | (u64::from(exponent != 0) << 52);
    // Use quarter-ulp units. Below an exact power of two the spacing
    // halves, except at the transition to subnormal values.
    let shift = 1077 - exponent.max(1);
    let denominator = UBig::from(1u8) << shift;
    let mask = &denominator - 1u8;
    let mut scaled = UBig::from(significand << 2);
    let mut lower = UBig::from(if mantissa == 0 && exponent > 1 {
        1u8
    } else {
        2u8
    });
    let mut upper = UBig::from(2u8);
    let even = significand & 1 == 0;
    // Even the smallest subnormal has an exact binary expansion by
    // place 1074. All larger radices have a finer grid by then.
    for places in 1..=1074 {
        scaled *= radix;
        lower *= radix;
        upper *= radix;
        let down = &scaled & &mask;
        let up = &denominator - &down;
        let floor_ok = down < lower || (even && down == lower);
        let ceil_ok = up < upper || (even && up == upper);
        if !floor_ok && !ceil_ok {
            continue;
        }
        let mut rounded = &scaled >> shift;
        if ceil_ok && (!floor_ok || up < down || (up == down && rounded.bit(0))) {
            rounded += 1u8;
        }
        let digits = rounded.in_radix(radix).to_string();
        let mut text = String::new();
        if n < 0. {
            text.push('-');
        }
        if digits.len() <= places {
            text.push_str("0.");
            text.extend(std::iter::repeat_n('0', places - digits.len()));
            text.push_str(&digits);
        } else {
            let (whole, fraction) = digits.split_at(digits.len() - places);
            text.push_str(whole);
            text.push('.');
            text.push_str(fraction);
        }
        return Ok(text);
    }
    Err(Fault::Internal)
}

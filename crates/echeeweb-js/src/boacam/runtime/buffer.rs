//! Element encoding for typed arrays and data views. The module converts
//! between ECMAScript numeric values and the bytes of one element. It does not
//! know about objects, the VM or realms. A call that fails, because of a value
//! mismatch or a bad offset, never changes the bytes it was given.
use std::ops::Range;

/// The element types of a typed array or a data view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Element {
    Int8,
    Uint8,
    Uint8Clamped,
    Int16,
    Uint16,
    Int32,
    Uint32,
    Float16,
    Float32,
    Float64,
    BigInt64,
    BigUint64,
}

/// A value after the ECMAScript conversion for one element. `Number` is a
/// Number value. `BigInt` and `BigUint` are both BigInt values. The unsigned
/// form exists so that values above `i64::MAX` need no conversion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Numeric {
    Number(f64),
    BigInt(i64),
    BigUint(u64),
}

const HALF_NAN: u16 = 0x7E00;
const HALF_INFINITY: u16 = 0x7C00;
const F32_NAN: u32 = 0x7FC0_0000;
const F64_NAN: u64 = 0x7FF8_0000_0000_0000;
const F64_SIGN: u64 = 1 << 63;
const F64_INFINITY: u64 = 0x7FF0_0000_0000_0000;

impl Element {
    /// The number of bytes that one element occupies.
    pub(super) fn width(self) -> usize {
        match self {
            Self::Int8 | Self::Uint8 | Self::Uint8Clamped => 1,
            Self::Int16 | Self::Uint16 | Self::Float16 => 2,
            Self::Int32 | Self::Uint32 | Self::Float32 => 4,
            Self::Float64 | Self::BigInt64 | Self::BigUint64 => 8,
        }
    }

    /// Reads the element at `offset`. Returns `None` if the element does not
    /// lie completely inside `bytes`.
    pub(super) fn read(self, bytes: &[u8], offset: usize, little_endian: bool) -> Option<Numeric> {
        let width = self.width();
        let range = window(bytes.len(), offset, width)?;
        let mut raw = [0u8; 8];
        raw[..width].copy_from_slice(&bytes[range]);
        if !little_endian {
            raw[..width].reverse();
        }
        Some(decode(self, u64::from_le_bytes(raw)))
    }

    /// Converts `value` and writes it as the element at `offset`. Returns
    /// `None`, and writes nothing, if the value kind does not match the
    /// element or if the element does not lie inside `bytes`.
    pub(super) fn write(
        self,
        bytes: &mut [u8],
        offset: usize,
        little_endian: bool,
        value: Numeric,
    ) -> Option<()> {
        let width = self.width();
        let range = window(bytes.len(), offset, width)?;
        let mut raw = encode(self, value)?.to_le_bytes();
        if !little_endian {
            raw[..width].reverse();
        }
        bytes[range].copy_from_slice(&raw[..width]);
        Some(())
    }
}

/// The byte range of an element, or `None` if the range overflows or leaves `len`.
fn window(len: usize, offset: usize, width: usize) -> Option<Range<usize>> {
    let end = offset.checked_add(width)?;
    (end <= len).then_some(offset..end)
}

/// Interprets the low bytes of `bits` as the element. `bits` holds the element
/// in little-endian order, zero-padded to 64 bits.
pub(super) fn decode(element: Element, bits: u64) -> Numeric {
    match element {
        Element::Int8 => Numeric::Number(f64::from(bits as u8 as i8)),
        Element::Uint8 | Element::Uint8Clamped => Numeric::Number(f64::from(bits as u8)),
        Element::Int16 => Numeric::Number(f64::from(bits as u16 as i16)),
        Element::Uint16 => Numeric::Number(f64::from(bits as u16)),
        Element::Int32 => Numeric::Number(f64::from(bits as u32 as i32)),
        Element::Uint32 => Numeric::Number(f64::from(bits as u32)),
        Element::Float16 => Numeric::Number(half_to_f64(bits as u16)),
        Element::Float32 => Numeric::Number(f64::from(f32::from_bits(bits as u32))),
        Element::Float64 => Numeric::Number(f64::from_bits(bits)),
        Element::BigInt64 => Numeric::BigInt(bits as i64),
        Element::BigUint64 => Numeric::BigUint(bits),
    }
}

/// Returns the bits of `value` as the element, in the low bytes of the result.
/// Returns `None` if the value kind does not match the element.
pub(super) fn encode(element: Element, value: Numeric) -> Option<u64> {
    match (element, value) {
        (Element::BigInt64 | Element::BigUint64, Numeric::BigInt(v)) => Some(v as u64),
        (Element::BigInt64 | Element::BigUint64, Numeric::BigUint(v)) => Some(v),
        (_, Numeric::Number(n)) => encode_number(element, n),
        _ => None,
    }
}

fn encode_number(element: Element, n: f64) -> Option<u64> {
    Some(match element {
        Element::Int8 | Element::Uint8 => wrap_modulo(n, 8),
        Element::Int16 | Element::Uint16 => wrap_modulo(n, 16),
        Element::Int32 | Element::Uint32 => wrap_modulo(n, 32),
        Element::Uint8Clamped => u64::from(clamp_u8(n)),
        Element::Float16 => u64::from(half_bits(n)),
        Element::Float32 => u64::from(f32_bits(n)),
        Element::Float64 => {
            if n.is_nan() {
                F64_NAN
            } else {
                n.to_bits()
            }
        }
        Element::BigInt64 | Element::BigUint64 => return None,
    })
}

/// ECMAScript ToInt8, ToUint8, ToInt16, ToUint16, ToInt32 and ToUint32. The
/// result is the value modulo `2^bits`, and it is in `[0, 2^bits)`. NaN and
/// the infinities become 0.
fn wrap_modulo(n: f64, bits: u32) -> u64 {
    if !n.is_finite() {
        return 0;
    }
    let modulus = (1u64 << bits) as f64;
    // `trunc` gives an integer. For an integer, `rem_euclid` is exact, and
    // the result is an integer below `modulus`, so the cast is exact.
    n.trunc().rem_euclid(modulus) as u64
}

/// ECMAScript ToUint8Clamp. Values round to the nearest integer, and a value
/// that is exactly halfway rounds to the even integer.
fn clamp_u8(n: f64) -> u8 {
    if n.is_nan() || n <= 0.0 {
        return 0;
    }
    if n >= 255.0 {
        return 255;
    }
    // For `n` in (0, 255), `n - floor(n)` is exact: it is the fraction of `n`.
    let floor = n.floor();
    let fraction = n - floor;
    let whole = floor as u8;
    let up = fraction > 0.5 || (fraction == 0.5 && whole % 2 == 1);
    whole + u8::from(up)
}

fn f32_bits(n: f64) -> u32 {
    if n.is_nan() {
        F32_NAN
    } else {
        // Rust rounds an `f64` to `f32` to nearest, ties to even, and it
        // overflows to infinity. This is the IEEE 754 conversion.
        (n as f32).to_bits()
    }
}

/// Converts an `f64` to IEEE 754 binary16 bits with round-to-nearest, ties to
/// even. The rounding starts from the exact `f64` value. Rounding through
/// `f32` first would round twice and can give the wrong result.
pub(super) fn half_bits(n: f64) -> u16 {
    if n.is_nan() {
        return HALF_NAN;
    }
    let bits = n.to_bits();
    let sign = ((bits >> 63) as u16) << 15;
    let magnitude = bits & !F64_SIGN;
    if magnitude == 0 {
        return sign;
    }
    if magnitude == F64_INFINITY {
        return sign | HALF_INFINITY;
    }
    // The magnitude is `significand * 2^exponent`, and the significand is not 0.
    let biased = (magnitude >> 52) as i32;
    let fraction = magnitude & ((1 << 52) - 1);
    let (significand, exponent) = if biased == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1 << 52), biased - 1075)
    };
    // `e` is the binary exponent of the value.
    let e = (63 - significand.leading_zeros() as i32) + exponent;
    // A binary16 value has 2^(e - 10) as its unit in the last place. The
    // subnormal range has the fixed unit 2^-24.
    let quantum = (e - 10).max(-24);
    let mut q = round_shift(significand, (quantum - exponent) as u32);
    let mut q_exp = quantum;
    if q == 0 {
        return sign;
    }
    // The rounding carried into the next binade. The value is exact here.
    if q == 2048 {
        q = 1024;
        q_exp += 1;
    }
    if q < 1024 {
        // A subnormal. Its exponent field is 0, and `q_exp` is -24.
        return sign | q as u16;
    }
    let biased_half = q_exp + 25;
    if biased_half >= 31 {
        return sign | HALF_INFINITY;
    }
    sign | ((biased_half as u16) << 10) | (q as u16 - 1024)
}

/// Divides `significand` by `2^shift`, rounds to nearest, and ties to even.
fn round_shift(significand: u64, shift: u32) -> u64 {
    debug_assert!(shift >= 1);
    // The significand is below 2^53, so a shift of 64 or more rounds to 0.
    if shift >= 64 {
        return 0;
    }
    let quotient = significand >> shift;
    let remainder = significand & ((1 << shift) - 1);
    let half = 1 << (shift - 1);
    quotient + u64::from(remainder > half || (remainder == half && quotient & 1 == 1))
}

/// Converts IEEE 754 binary16 bits to an `f64`. The conversion is exact.
pub(super) fn half_to_f64(bits: u16) -> f64 {
    let negative = bits & 0x8000 != 0;
    let exponent = i32::from((bits >> 10) & 0x1F);
    let fraction = u32::from(bits & 0x3FF);
    let magnitude = if exponent == 0x1F {
        if fraction == 0 {
            f64::INFINITY
        } else {
            f64::NAN
        }
    } else if exponent == 0 {
        f64::from(fraction) * pow2(-24)
    } else {
        f64::from(1024 + fraction) * pow2(exponent - 25)
    };
    if negative { -magnitude } else { magnitude }
}

/// `2^exponent` for `exponent` in the normal `f64` range. The bits are built
/// directly, so the value is exact.
fn pow2(exponent: i32) -> f64 {
    debug_assert!((-1022..=1023).contains(&exponent));
    f64::from_bits(((exponent + 1023) as u64) << 52)
}

#[cfg(test)]
mod tests {
    use super::{Element, Numeric, half_bits, half_to_f64};

    const ALL: [Element; 12] = [
        Element::Int8,
        Element::Uint8,
        Element::Uint8Clamped,
        Element::Int16,
        Element::Uint16,
        Element::Int32,
        Element::Uint32,
        Element::Float16,
        Element::Float32,
        Element::Float64,
        Element::BigInt64,
        Element::BigUint64,
    ];
    const NUMBER_ELEMENTS: [Element; 10] = [
        Element::Int8,
        Element::Uint8,
        Element::Uint8Clamped,
        Element::Int16,
        Element::Uint16,
        Element::Int32,
        Element::Uint32,
        Element::Float16,
        Element::Float32,
        Element::Float64,
    ];
    const BIGINT_ELEMENTS: [Element; 2] = [Element::BigInt64, Element::BigUint64];

    fn number(value: f64) -> Numeric {
        Numeric::Number(value)
    }

    fn pow2(exponent: i32) -> f64 {
        2f64.powi(exponent)
    }

    /// A value of the right kind for `element`.
    fn sample(element: Element) -> Numeric {
        match element {
            Element::BigInt64 | Element::BigUint64 => Numeric::BigInt(1),
            _ => number(1.0),
        }
    }

    /// Writes `value` into a zeroed 8-byte buffer and returns the whole buffer.
    fn stored(element: Element, value: Numeric, little_endian: bool) -> Option<[u8; 8]> {
        let mut bytes = [0u8; 8];
        element.write(&mut bytes, 0, little_endian, value)?;
        Some(bytes)
    }

    /// Writes `value` into a zeroed 8-byte buffer, then reads it back.
    fn round_trip(element: Element, value: Numeric, little_endian: bool) -> Option<Numeric> {
        let bytes = stored(element, value, little_endian)?;
        element.read(&bytes, 0, little_endian)
    }

    #[test]
    fn widths_match_the_element_sizes() {
        let widths: Vec<usize> = ALL.iter().map(|e| e.width()).collect();
        assert_eq!(widths, [1, 1, 1, 2, 2, 4, 4, 2, 4, 8, 8, 8]);
    }

    #[test]
    fn int8_and_uint8_wrap_modulo_256() {
        let cases = [
            (Element::Int8, 128.0, -128.0),
            (Element::Int8, 255.0, -1.0),
            (Element::Int8, -129.0, 127.0),
            (Element::Int8, 1.9, 1.0),
            (Element::Int8, -1.9, -1.0),
            (Element::Int8, -0.0, 0.0),
            (Element::Int8, f64::NAN, 0.0),
            (Element::Int8, f64::INFINITY, 0.0),
            (Element::Int8, f64::NEG_INFINITY, 0.0),
            (Element::Int8, pow2(40) + 8.0, 8.0),
            (Element::Int8, 3.0 * pow2(40) + 7.0, 7.0),
            (Element::Uint8, -1.0, 255.0),
            (Element::Uint8, 256.0, 0.0),
            (Element::Uint8, 257.5, 1.0),
            (Element::Uint8, pow2(100), 0.0),
            (Element::Uint8, 255.9, 255.0),
        ];
        for (element, input, expected) in cases {
            assert_eq!(
                round_trip(element, number(input), true),
                Some(number(expected)),
                "{element:?} <- {input:?}"
            );
        }
    }

    #[test]
    fn int16_to_uint32_wrap_modulo_their_range() {
        let cases = [
            (Element::Int16, 32768.0, -32768.0),
            (Element::Int16, 65535.0, -1.0),
            (Element::Int16, -32769.0, 32767.0),
            (Element::Uint16, -1.0, 65535.0),
            (Element::Uint16, 65537.0, 1.0),
            (Element::Uint16, f64::INFINITY, 0.0),
            (Element::Int32, 2147483648.0, -2147483648.0),
            (Element::Int32, 4294967295.0, -1.0),
            (Element::Int32, -2147483649.0, 2147483647.0),
            (Element::Int32, pow2(100), 0.0),
            (Element::Uint32, -1.0, 4294967295.0),
            (Element::Uint32, 4294967296.0 + 5.0, 5.0),
            (Element::Uint32, 3.0 * pow2(40) + 7.0, 7.0),
            (Element::Uint32, -0.0, 0.0),
        ];
        for (element, input, expected) in cases {
            assert_eq!(
                round_trip(element, number(input), true),
                Some(number(expected)),
                "{element:?} <- {input:?}"
            );
        }
    }

    #[test]
    fn uint8_clamped_clamps_and_rounds_ties_to_even() {
        let cases: [(f64, u8); 18] = [
            (f64::NAN, 0),
            (f64::NEG_INFINITY, 0),
            (-0.0, 0),
            (-1.0, 0),
            (0.0, 0),
            (0.4999999999999999, 0),
            (0.5, 0),
            (0.75, 1),
            (1.5, 2),
            (2.25, 2),
            (2.5, 2),
            (2.75, 3),
            (3.5, 4),
            (254.5, 254),
            (254.6, 255),
            (255.0, 255),
            (300.0, 255),
            (f64::INFINITY, 255),
        ];
        for (input, expected) in cases {
            assert_eq!(
                round_trip(Element::Uint8Clamped, number(input), true),
                Some(number(f64::from(expected))),
                "clamp {input:?}"
            );
        }
    }

    #[test]
    fn float16_known_encodings() {
        let cases: [(f64, u16); 18] = [
            (0.0, 0x0000),
            (-0.0, 0x8000),
            (1.0, 0x3C00),
            (-2.0, 0xC000),
            (0.1, 0x2E66),
            (1.0 / 3.0, 0x3555),
            (65504.0, 0x7BFF),
            (-65504.0, 0xFBFF),
            (65519.0, 0x7BFF),
            (pow2(-14), 0x0400),
            (pow2(-15), 0x0200),
            (1e-300, 0x0000),
            (-1e-300, 0x8000),
            (65520.0, 0x7C00),
            (1e10, 0x7C00),
            (f64::INFINITY, 0x7C00),
            (f64::NEG_INFINITY, 0xFC00),
            (f64::NAN, 0x7E00),
        ];
        for (input, expected) in cases {
            assert_eq!(half_bits(input), expected, "half_bits({input:?})");
        }
    }

    #[test]
    fn float16_subnormals_round_from_the_exact_value() {
        let cases: [(f64, u16); 16] = [
            (pow2(-24), 0x0001),
            (3.0 * pow2(-24), 0x0003),
            (1023.0 * pow2(-24), 0x03FF),
            (1024.0 * pow2(-24), 0x0400),
            (pow2(-25), 0x0000),
            (pow2(-25) + pow2(-60), 0x0001),
            (3.0 * pow2(-25), 0x0002),
            (5.0 * pow2(-25), 0x0002),
            (7.0 * pow2(-25), 0x0004),
            (-3.0 * pow2(-25), 0x8002),
            (1e-8, 0x0000),
            (-1e-8, 0x8000),
            // Exact ties round to the even neighbour, which is 0x0400 here.
            (pow2(-14) - pow2(-25), 0x0400),
            (pow2(-14) - pow2(-25) - pow2(-40), 0x03FF),
            (pow2(-14) - pow2(-26), 0x0400),
            (pow2(-14) + pow2(-25), 0x0400),
        ];
        for (input, expected) in cases {
            assert_eq!(half_bits(input), expected, "half_bits({input:?})");
        }
    }

    #[test]
    fn float16_does_not_round_twice() {
        // Between 1 and 1 + 2^-10 the exact midpoint is 1 + 2^-11. The value
        // 1 + 2^-11 + 2^-24 is above that midpoint, so it rounds up. Rounding
        // through f32 first would give the midpoint and then round to even.
        let above = 1.0 + pow2(-11) + pow2(-24);
        assert_eq!(half_bits(above), 0x3C01);
        assert_eq!(half_bits(1.0 + pow2(-11)), 0x3C00);
        assert_eq!(half_bits(1.0 + pow2(-11) - pow2(-30)), 0x3C00);
        assert_eq!(half_bits(1.0 + 3.0 * pow2(-11)), 0x3C02);
    }

    #[test]
    fn float16_overflow_goes_to_infinity_only_past_the_midpoint() {
        assert_eq!(half_bits(65504.0 + 15.9), 0x7BFF);
        assert_eq!(half_bits(65504.0 + 16.0), 0x7C00);
        assert_eq!(half_bits(-(65504.0 + 16.0)), 0xFC00);
        assert_eq!(half_to_f64(0x7C00), f64::INFINITY);
        assert_eq!(half_to_f64(0xFC00), f64::NEG_INFINITY);
    }

    #[test]
    fn float16_every_midpoint_between_finite_values_rounds_to_even() {
        // The midpoint between two neighbours rounds to the neighbour whose
        // bit pattern is even. This includes the pair 0 and the smallest
        // subnormal, and the pairs that cross into the normal range.
        for h in 0u16..0x7BFF {
            let low = half_to_f64(h);
            let high = half_to_f64(h + 1);
            let mid = (low + high) / 2.0;
            let expected = if h % 2 == 0 { h } else { h + 1 };
            assert_eq!(half_bits(mid), expected, "midpoint above {h:#06x}");
            assert_eq!(
                half_bits(-mid),
                expected | 0x8000,
                "midpoint below -{h:#06x}"
            );
        }
    }

    #[test]
    fn float16_round_trips_every_bit_pattern() {
        for bits in 0..=u16::MAX {
            let value = half_to_f64(bits);
            let is_nan = bits & 0x7C00 == 0x7C00 && bits & 0x03FF != 0;
            let expected = if is_nan { 0x7E00 } else { bits };
            assert_eq!(half_bits(value), expected, "bits {bits:#06x}");
        }
    }

    #[test]
    fn float16_element_reads_and_writes_through_the_public_api() {
        let bytes = stored(Element::Float16, number(0.1), true).unwrap();
        assert_eq!(&bytes[..2], &[0x66, 0x2E]);
        assert_eq!(
            Element::Float16.read(&bytes, 0, true),
            Some(number(half_to_f64(0x2E66)))
        );
    }

    #[test]
    fn float32_uses_ieee_rounding_and_overflow() {
        let bytes = stored(Element::Float32, number(0.1), true).unwrap();
        assert_eq!(&bytes[..4], &[0xCD, 0xCC, 0xCC, 0x3D]);
        assert_eq!(
            round_trip(Element::Float32, number(0.1), true),
            Some(number(f64::from(0.1f32)))
        );
        // 1 + 2^-24 is halfway between 1 and 1 + 2^-23, so it rounds to 1.
        assert_eq!(
            stored(Element::Float32, number(1.0 + pow2(-24)), true).unwrap()[..4],
            [0x00, 0x00, 0x80, 0x3F]
        );
        // 1 + 3 * 2^-24 is halfway between two values. It rounds to the even one.
        assert_eq!(
            stored(Element::Float32, number(1.0 + 3.0 * pow2(-24)), true).unwrap()[..4],
            [0x02, 0x00, 0x80, 0x3F]
        );
        // The f32 midpoint above MAX rounds to infinity. The value just below it rounds to MAX.
        let max_mid = pow2(128) - pow2(103);
        assert_eq!(
            round_trip(Element::Float32, number(max_mid), true),
            Some(number(f64::INFINITY))
        );
        let below = pow2(128) - pow2(104);
        assert_eq!(
            round_trip(Element::Float32, number(below), true),
            Some(number(f64::from(f32::MAX)))
        );
        assert_eq!(
            round_trip(Element::Float32, number(1e39), true),
            Some(number(f64::INFINITY))
        );
        assert_eq!(
            round_trip(Element::Float32, number(f64::NEG_INFINITY), true),
            Some(number(f64::NEG_INFINITY))
        );
        // The smallest f32 subnormal is 2^-149.
        assert_eq!(
            stored(Element::Float32, number(1e-45), true).unwrap()[..4],
            [1, 0, 0, 0]
        );
    }

    #[test]
    fn float32_and_float64_canonicalize_nan() {
        let negative_nan = f64::from_bits(0xFFF8_0000_0000_0001);
        assert_eq!(
            stored(Element::Float32, number(negative_nan), true).unwrap()[..4],
            F32_NAN_LE
        );
        assert_eq!(
            stored(Element::Float64, number(negative_nan), true).unwrap(),
            [0, 0, 0, 0, 0, 0, 0xF8, 0x7F]
        );
        assert_eq!(
            stored(Element::Float16, number(negative_nan), true).unwrap()[..2],
            [0x00, 0x7E]
        );
        match round_trip(Element::Float32, number(f64::NAN), true) {
            Some(Numeric::Number(n)) => assert!(n.is_nan()),
            other => panic!("expected NaN, got {other:?}"),
        }
    }

    const F32_NAN_LE: [u8; 4] = [0x00, 0x00, 0xC0, 0x7F];

    #[test]
    fn float64_keeps_signed_zero_subnormals_and_infinities() {
        match round_trip(Element::Float64, number(-0.0), true) {
            Some(Numeric::Number(n)) => assert!(n == 0.0 && n.is_sign_negative()),
            other => panic!("expected -0, got {other:?}"),
        }
        assert_eq!(
            round_trip(Element::Float64, number(5e-324), false),
            Some(number(5e-324))
        );
        assert_eq!(
            round_trip(Element::Float64, number(f64::MAX), true),
            Some(number(f64::MAX))
        );
        assert_eq!(
            round_trip(Element::Float64, number(f64::NEG_INFINITY), true),
            Some(number(f64::NEG_INFINITY))
        );
        assert_eq!(
            stored(Element::Float64, number(5e-324), true).unwrap(),
            [1, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn bigint_elements_wrap_to_64_bits() {
        assert_eq!(
            round_trip(Element::BigInt64, Numeric::BigUint(u64::MAX), true),
            Some(Numeric::BigInt(-1))
        );
        assert_eq!(
            round_trip(Element::BigInt64, Numeric::BigUint(1u64 << 63), true),
            Some(Numeric::BigInt(i64::MIN))
        );
        assert_eq!(
            round_trip(Element::BigInt64, Numeric::BigInt(i64::MIN), true),
            Some(Numeric::BigInt(i64::MIN))
        );
        assert_eq!(
            round_trip(Element::BigUint64, Numeric::BigInt(-1), true),
            Some(Numeric::BigUint(u64::MAX))
        );
        assert_eq!(
            round_trip(Element::BigUint64, Numeric::BigInt(-2), false),
            Some(Numeric::BigUint(u64::MAX - 1))
        );
        assert_eq!(
            round_trip(Element::BigUint64, Numeric::BigUint(42), true),
            Some(Numeric::BigUint(42))
        );
    }

    #[test]
    fn number_and_bigint_values_do_not_mix() {
        for element in NUMBER_ELEMENTS {
            for value in [Numeric::BigInt(1), Numeric::BigUint(1)] {
                let mut bytes = [0xAA; 8];
                assert_eq!(
                    element.write(&mut bytes, 0, true, value),
                    None,
                    "{element:?}"
                );
                assert_eq!(bytes, [0xAA; 8], "{element:?} wrote after a mismatch");
            }
        }
        for element in BIGINT_ELEMENTS {
            let mut bytes = [0xAA; 8];
            assert_eq!(element.write(&mut bytes, 0, true, number(1.0)), None);
            assert_eq!(bytes, [0xAA; 8], "{element:?} wrote after a mismatch");
        }
    }

    #[test]
    fn multi_byte_elements_follow_the_requested_byte_order() {
        let cases: [(Element, Numeric, &[u8]); 7] = [
            (Element::Uint16, number(4660.0), &[0x12, 0x34]),
            (Element::Int32, number(-2.0), &[0xFF, 0xFF, 0xFF, 0xFE]),
            (Element::Float16, number(1.0), &[0x3C, 0x00]),
            (Element::Float32, number(1.0), &[0x3F, 0x80, 0x00, 0x00]),
            (
                Element::Float64,
                number(1.0),
                &[0x3F, 0xF0, 0, 0, 0, 0, 0, 0],
            ),
            (
                Element::BigUint64,
                Numeric::BigUint(0x0102_0304_0506_0708),
                &[1, 2, 3, 4, 5, 6, 7, 8],
            ),
            (
                Element::BigInt64,
                Numeric::BigInt(-2),
                &[0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFE],
            ),
        ];
        for (element, value, big_endian) in cases {
            let width = element.width();
            assert_eq!(big_endian.len(), width, "{element:?} fixture");

            let mut big = [0u8; 8];
            element.write(&mut big[..width], 0, false, value).unwrap();
            assert_eq!(&big[..width], big_endian, "{element:?} big-endian bytes");

            let mut little = [0u8; 8];
            element.write(&mut little[..width], 0, true, value).unwrap();
            let reversed: Vec<u8> = big_endian.iter().rev().copied().collect();
            assert_eq!(
                &little[..width],
                reversed.as_slice(),
                "{element:?} little-endian bytes"
            );

            assert_eq!(
                element.read(big_endian, 0, false),
                Some(value),
                "{element:?} BE read"
            );
            assert_eq!(
                element.read(&reversed, 0, true),
                Some(value),
                "{element:?} LE read"
            );
        }
    }

    #[test]
    fn single_byte_elements_ignore_the_byte_order() {
        for element in [Element::Int8, Element::Uint8, Element::Uint8Clamped] {
            let be = stored(element, number(171.0), false).unwrap();
            let le = stored(element, number(171.0), true).unwrap();
            assert_eq!(be, le, "{element:?}");
            assert_eq!(be[0], 0xAB, "{element:?}");
        }
    }

    #[test]
    fn all_ones_read_as_the_expected_value_for_each_element() {
        let bytes = [0xFF; 8];
        let expected = [
            (Element::Int8, number(-1.0)),
            (Element::Uint8, number(255.0)),
            (Element::Uint8Clamped, number(255.0)),
            (Element::Int16, number(-1.0)),
            (Element::Uint16, number(65535.0)),
            (Element::Int32, number(-1.0)),
            (Element::Uint32, number(4294967295.0)),
            (Element::BigInt64, Numeric::BigInt(-1)),
            (Element::BigUint64, Numeric::BigUint(u64::MAX)),
        ];
        for (element, value) in expected {
            assert_eq!(element.read(&bytes, 0, true), Some(value), "{element:?}");
        }
        for element in [Element::Float16, Element::Float32, Element::Float64] {
            match element.read(&bytes, 0, true) {
                Some(Numeric::Number(n)) => assert!(n.is_nan(), "{element:?}"),
                other => panic!("{element:?} gave {other:?}"),
            }
        }
    }

    #[test]
    fn element_is_read_and_written_only_inside_its_window() {
        let mut bytes = [0xEE; 8];
        assert_eq!(
            Element::Uint16.write(&mut bytes, 3, false, number(4660.0)),
            Some(())
        );
        assert_eq!(bytes, [0xEE, 0xEE, 0xEE, 0x12, 0x34, 0xEE, 0xEE, 0xEE]);
        assert_eq!(Element::Uint16.read(&bytes, 3, false), Some(number(4660.0)));
        // The neighbours do not change the read: bytes 2 and 3 are 0xEE and 0x12.
        assert_eq!(
            Element::Uint16.read(&bytes, 2, false),
            Some(number(f64::from(0xEE12u16)))
        );
    }

    #[test]
    fn offsets_past_the_end_fail_without_writing() {
        for element in ALL {
            let width = element.width();
            let mut bytes = [0x55u8; 10];
            let past = bytes.len() - width + 1;
            assert_eq!(
                element.write(&mut bytes, past, true, sample(element)),
                None,
                "{element:?}"
            );
            assert_eq!(element.read(&bytes, past, true), None, "{element:?}");
            assert_eq!(
                element.write(&mut bytes, usize::MAX, true, sample(element)),
                None,
                "{element:?}"
            );
            assert_eq!(element.read(&bytes, usize::MAX, true), None, "{element:?}");
            assert_eq!(
                element.write(&mut bytes, usize::MAX - 1, false, sample(element)),
                None,
                "{element:?}"
            );
            assert_eq!(
                element.read(&bytes, usize::MAX - 1, false),
                None,
                "{element:?}"
            );
            assert_eq!(bytes, [0x55u8; 10], "{element:?} wrote a partial value");

            let last = bytes.len() - width;
            assert_eq!(
                element.write(&mut bytes, last, true, sample(element)),
                Some(())
            );
            assert!(element.read(&bytes, last, true).is_some(), "{element:?}");
        }
    }

    #[test]
    fn empty_buffers_reject_every_element() {
        for element in ALL {
            assert_eq!(element.read(&[], 0, true), None, "{element:?}");
            assert_eq!(
                element.write(&mut [], 0, true, sample(element)),
                None,
                "{element:?}"
            );
        }
    }

    #[test]
    fn mismatched_writes_leave_the_buffer_unchanged() {
        for element in ALL {
            let wrong = match element {
                Element::BigInt64 | Element::BigUint64 => number(2.0),
                _ => Numeric::BigUint(2),
            };
            let mut bytes = [0x42; 8];
            assert_eq!(
                element.write(&mut bytes, 0, true, wrong),
                None,
                "{element:?}"
            );
            assert_eq!(bytes, [0x42; 8], "{element:?} wrote after a mismatch");
        }
    }

    #[test]
    fn reading_then_writing_restores_the_bytes_of_every_element() {
        let mut state = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..2000 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let word = state.to_le_bytes();
            for element in ALL {
                let width = element.width();
                for little_endian in [true, false] {
                    let source = &word[..width];
                    let value = element.read(source, 0, little_endian).unwrap();
                    if matches!(value, Numeric::Number(n) if n.is_nan()) {
                        continue;
                    }
                    let mut out = [0u8; 8];
                    element
                        .write(&mut out[..width], 0, little_endian, value)
                        .unwrap();
                    assert_eq!(&out[..width], source, "{element:?} {value:?}");
                }
            }
        }
    }

    #[test]
    fn integer_writes_are_exact_for_values_below_2_53() {
        let mut state = 0x1234_5678_9ABC_DEF0u64;
        for _ in 0..1000 {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let n = (state >> 11) as f64 - pow2(52);
            let expected_u32 = (n.rem_euclid(pow2(32))) as u64;
            let stored_u32 = stored(Element::Uint32, number(n), true).unwrap();
            assert_eq!(
                u64::from(u32::from_le_bytes(stored_u32[..4].try_into().unwrap())),
                expected_u32,
                "{n}"
            );
        }
    }
}

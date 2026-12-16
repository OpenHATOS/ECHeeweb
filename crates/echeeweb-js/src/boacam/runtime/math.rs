//! Number operations share the interpreter conversions and typed buffer rounding.
use super::*;
use builtin::arg;
use std::hash::BuildHasher;

pub(super) fn power(x: f64, y: f64) -> f64 {
    if y.is_nan() || (x.abs() == 1. && y.is_infinite()) {
        f64::NAN
    } else {
        x.powf(y)
    }
}

impl Runtime {
    pub(super) fn install_math(&mut self) -> Js<()> {
        use std::f64::consts::*;
        let math = self.intrinsic("Math")?;
        let tag = self.symbols.well_known("toStringTag")?;
        let obj = self.object_mut(math)?;
        let name: Rc<str> = tag.symbol_name().into();
        obj.symbols.insert(name.clone(), tag);
        obj.insert(
            name,
            Property {
                configurable: true,
                ..Property::fixed(V::text("Math"))
            },
        );
        for (name, n) in [
            ("E", E),
            ("LN10", LN_10),
            ("LN2", LN_2),
            ("LOG10E", LOG10_E),
            ("LOG2E", LOG2_E),
            ("PI", PI),
            ("SQRT1_2", FRAC_1_SQRT_2),
            ("SQRT2", SQRT_2),
        ] {
            obj.insert(name.into(), Property::fixed(V::Number(n)));
        }
        Ok(())
    }
    pub(super) fn math_builtin(&mut self, name: &str, args: &[V]) -> Js<V> {
        if name == "sumPrecise" {
            return self.sum_precise(arg(args, 0));
        }
        if name == "random" {
            // A fresh keyed hash per realm and a strictly increasing input.
            // Use the upper 53 bits. This is not a cryptographic generator.
            let bits = self.random.hash_one(self.stats.steps) >> 11;
            return Ok(V::Number(bits as f64 / 9007199254740992.));
        }
        if matches!(name, "min" | "max" | "hypot") {
            let mut value = match name {
                "min" => f64::INFINITY,
                "max" => f64::NEG_INFINITY,
                _ => 0.,
            };
            for v in args {
                self.tick()?;
                let n = self.primitive(v.clone(), "number")?.number()?;
                value = if name == "hypot" {
                    value.hypot(n)
                } else if value.is_nan() || n.is_nan() {
                    f64::NAN
                } else if (n.total_cmp(&value).is_gt() && name == "max")
                    || (n.total_cmp(&value).is_lt() && name == "min")
                {
                    n
                } else {
                    value
                };
            }
            return Ok(V::Number(value));
        }
        let x = self.primitive(arg(args, 0), "number")?.number()?;
        let y = if matches!(name, "pow" | "atan2" | "imul") {
            self.primitive(arg(args, 1), "number")?.number()?
        } else {
            0.
        };
        let result = match name {
            "abs" => x.abs(),
            "acos" => x.acos(),
            "acosh" => x.acosh(),
            "asin" => x.asin(),
            "asinh" => x.asinh(),
            "atan" => x.atan(),
            "atanh" => x.atanh(),
            "atan2" => x.atan2(y),
            "ceil" => x.ceil(),
            "cbrt" => x.cbrt(),
            "clz32" => value::int32(x).leading_zeros() as f64,
            "cos" => x.cos(),
            "cosh" => x.cosh(),
            "exp" => x.exp(),
            "expm1" => x.exp_m1(),
            "floor" => x.floor(),
            "fround" => x as f32 as f64,
            "f16round" => buffer::half_to_f64(buffer::half_bits(x)),
            "imul" => value::int32(x).wrapping_mul(value::int32(y)) as f64,
            "log" => x.ln(),
            "log1p" => x.ln_1p(),
            "log2" => x.log2(),
            "log10" => x.log10(),
            "pow" => power(x, y),
            "round" => {
                if x.fract() == -0.5 {
                    x.ceil()
                } else {
                    x.round()
                }
            }
            "sign" => {
                if x == 0. {
                    x
                } else {
                    x.signum()
                }
            }
            "sin" => x.sin(),
            "sinh" => x.sinh(),
            "sqrt" => x.sqrt(),
            "tan" => x.tan(),
            "tanh" => x.tanh(),
            "trunc" => x.trunc(),
            _ => return Err(Fault::Internal),
        };
        Ok(V::Number(result))
    }
}

// A finite double is an integer multiple of 2^-1074. In those units the
// largest term has 2098 bits. Even 2^53 terms need at most 2151 bits.
fn rounded_sum(sum: ibig::IBig) -> Js<f64> {
    use ibig::ops::UnsignedAbs;
    let sign = if sum < ibig::IBig::from(0) {
        1u64 << 63
    } else {
        0
    };
    let n = sum.unsigned_abs();
    let shift = n.bit_len().saturating_sub(53);
    if shift > 2045 {
        return Ok(f64::from_bits(sign | f64::INFINITY.to_bits()));
    }
    let mut top = u64::try_from(&n >> shift).map_err(|_| Fault::Internal)?;
    // Round once, to nearest with ties to even. Adding the implicit
    // leading bit also carries a rounded-up significand into the exponent.
    if shift > 0
        && n.bit(shift - 1)
        && (top & 1 != 0 || n.trailing_zeros().is_some_and(|zeros| zeros < shift - 1))
    {
        top += 1;
    }
    Ok(f64::from_bits(sign | (((shift as u64) << 52) + top)))
}

impl Runtime {
    fn sum_precise(&mut self, input: V) -> Js<V> {
        use ibig::IBig;
        let iter = self.iterator(input)?;
        iter.0.trace(&mut |k| self.temporary.push(k));
        iter.1.trace(&mut |k| self.temporary.push(k));
        let mut total = IBig::from(0);
        let mut special = 0.0f64;
        let mut negative_zero = true;
        let mut count = 0u64;
        while let Some(value) = self.advance(&iter)? {
            self.tick()?;
            count += 1;
            let error = if count >= 1 << 53 {
                Some(Fault::Native(NativeError::Range, "Too many summands"))
            } else if !matches!(value, V::Number(_)) {
                Some(Fault::Native(NativeError::Type, "Expected a number"))
            } else {
                None
            };
            if let Some(error) = error {
                if let Err(close) = self.close_iterator(&iter)
                    && close.fatal()
                {
                    return Err(close);
                }
                return Err(error);
            }
            let V::Number(n) = value else {
                return Err(Fault::Internal);
            };
            negative_zero &= n.to_bits() == (-0.0f64).to_bits();
            if !n.is_finite() {
                // Continue to check the remaining values even after NaN.
                special += n;
            } else if special == 0.0 && n != 0.0 {
                let bits = n.abs().to_bits();
                let exp = (bits >> 52) as usize;
                let fraction = bits & ((1 << 52) - 1);
                let significand = fraction | (u64::from(exp != 0) << 52);
                let term = IBig::from(significand) << exp.saturating_sub(1);
                if n.is_sign_negative() {
                    total -= term;
                } else {
                    total += term;
                }
            }
        }
        Ok(V::Number(if negative_zero {
            -0.0
        } else if special != 0.0 {
            special
        } else {
            rounded_sum(total)?
        }))
    }
}

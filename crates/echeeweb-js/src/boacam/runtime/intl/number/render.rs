use super::*;
use fixed_decimal::{
    Decimal, RoundingIncrement as Step, Sign, SignedRoundingMode as Mode,
    UnsignedRoundingMode as Unsigned,
};

type Parts = Vec<(&'static str, String)>;

enum Input {
    Finite(Decimal),
    Infinity(bool),
    Nan,
}

fn decimal(text: &str) -> Js<Decimal> {
    // Leave room for percent scaling, exponents and rounding carry in the
    // fixed_decimal i16 magnitude range.
    if text.len() > 16000 {
        return Err(Fault::Limit("decimal digits"));
    }
    let (digits, exp) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
    let power = exp
        .parse::<i16>()
        .map_err(|_| Fault::Limit("decimal exponent"))?;
    if !(-16000..=16000).contains(&power) {
        return Err(Fault::Limit("decimal exponent"));
    }
    // StringNumericLiteral permits either side of the point to be empty.
    let digits = digits.strip_prefix('+').unwrap_or(digits);
    let mut normalized = String::new();
    let digits = if digits.starts_with('.') || digits.starts_with("-.") {
        if digits.starts_with('-') {
            normalized.push('-');
        }
        normalized.push('0');
        normalized.push_str(digits.trim_start_matches('-'));
        &normalized
    } else {
        digits.strip_suffix('.').unwrap_or(digits)
    };
    let mut n: Decimal = digits.parse().map_err(|_| invalid())?;
    n.multiply_pow10(power);
    n.trim_start();
    n.trim_end();
    Ok(n)
}

fn input(v: V) -> Js<Input> {
    if let V::Big(n) = &v {
        return decimal(&n.to_string()).map(Input::Finite);
    }
    let n = v.number()?;
    if n.is_nan() {
        return Ok(Input::Nan);
    }
    if n.is_infinite() {
        return Ok(Input::Infinity(n.is_sign_negative()));
    }
    if n == 0. {
        return decimal(if n.is_sign_negative() { "-0" } else { "0" }).map(Input::Finite);
    }
    if let V::String(_) = v {
        let text = v.display();
        let s =
            text.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}');
        if matches!(
            s.as_bytes(),
            [b'0', b'x' | b'X' | b'o' | b'O' | b'b' | b'B', ..]
        ) {
            return decimal(&bigint::parse(s)?.to_string()).map(Input::Finite);
        }
        if s.bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'e' | b'E' | b'.' | b'-' | b'+'))
        {
            return decimal(s).map(Input::Finite);
        }
    }
    decimal(ryu_js::Buffer::new().format(n)).map(Input::Finite)
}

impl NumberFormat {
    fn round(&self, n: &mut Decimal) -> Js<()> {
        let mode = match self.mode.as_str() {
            "ceil" => Mode::Ceil,
            "floor" => Mode::Floor,
            "halfCeil" => Mode::HalfCeil,
            "halfFloor" => Mode::HalfFloor,
            "trunc" => Mode::Unsigned(Unsigned::Trunc),
            "expand" => Mode::Unsigned(Unsigned::Expand),
            "halfTrunc" => Mode::Unsigned(Unsigned::HalfTrunc),
            "halfEven" => Mode::Unsigned(Unsigned::HalfEven),
            "halfExpand" => Mode::Unsigned(Unsigned::HalfExpand),
            _ => return Err(Fault::Internal),
        };
        let sig = self
            .significant
            .map(|(min, max)| (min, n.nonzero_magnitude_start() + 1 - max));
        let use_sig = match (sig, self.fraction) {
            (Some((_, s)), Some((_, f))) => {
                if self.priority == "morePrecision" {
                    s <= -f
                } else {
                    s > -f
                }
            }
            (Some(_), None) => true,
            _ => false,
        };
        let padding = if use_sig {
            let (min, position) = sig.ok_or(Fault::Internal)?;
            n.round_with_mode(position, mode);
            // A carry can add a leading digit and change the padding.
            (min - 1 - n.nonzero_magnitude_start()).max(0)
        } else {
            let (min, max) = self.fraction.ok_or(Fault::Internal)?;
            let mut inc = self.increment;
            let mut position = -max;
            while inc % 10 == 0 {
                inc /= 10;
                position += 1;
            }
            let step = match inc {
                1 => Step::MultiplesOf1,
                2 => Step::MultiplesOf2,
                5 => Step::MultiplesOf5,
                25 => Step::MultiplesOf25,
                _ => return Err(Fault::Internal),
            };
            n.round_with_mode_and_increment(position, mode, step);
            min
        };
        n.trim_start();
        n.trim_end();
        n.pad_start(self.minimum_integer);
        if self.trailing != "stripIfInteger" || n.nonzero_magnitude_end() < 0 {
            n.pad_end(-padding);
        }
        Ok(())
    }

    fn render(&self, value: Input) -> Js<Parts> {
        let percent_unit =
            self.style == "unit" && self.unit == "percent" && self.unit_display != "long";
        if (self.style == "unit" && !percent_unit)
            || (self.style == "currency" && self.currency_display == "name")
            || self.notation == "compact"
        {
            return Err(Fault::Unsupported("number format style or notation"));
        }
        let [
            point,
            group,
            minus,
            plus,
            nan,
            infinity,
            percent,
            exp_sign,
            minimum,
            standard,
            percent_pattern,
            currency,
            accounting,
        ] = *self.symbols;
        let pct = self.style == "percent";
        let percent_kind = if percent_unit { "unit" } else { "percentSign" };
        let pattern = if pct || percent_unit {
            percent_pattern
        } else if self.style == "currency" {
            if self.currency_sign == "accounting" {
                accounting
            } else {
                currency
            }
        } else {
            standard
        };
        let digits: Vec<_> = data::digits(&self.system)
            .ok_or(Fault::Internal)?
            .chars()
            .collect();
        let mut out = Parts::new();
        let mut exponent = None;
        let (negative, zero, number) = match value {
            Input::Nan => (false, true, None),
            Input::Infinity(negative) => (negative, false, None),
            Input::Finite(mut n) => {
                if pct {
                    n.multiply_pow10(2);
                }
                let negative = n.sign() == Sign::Negative;
                if matches!(self.notation.as_str(), "scientific" | "engineering") {
                    let step = if self.notation == "engineering" { 3 } else { 1 };
                    let mut power = n.nonzero_magnitude_start().div_euclid(step) * step;
                    let original = n.clone();
                    n.multiply_pow10(-power);
                    self.round(&mut n)?;
                    if n.nonzero_magnitude_start() >= step {
                        power += step;
                        n = original;
                        n.multiply_pow10(-power);
                        self.round(&mut n)?;
                    }
                    exponent = Some(power);
                } else {
                    self.round(&mut n)?;
                }
                (negative, n.is_zero(), Some(n))
            }
        };
        let show = match self.sign.as_str() {
            "always" => true,
            "auto" => negative,
            "negative" => negative && !zero,
            "exceptZero" => !zero,
            _ => false,
        };
        let (positive, negative_pattern) = pattern.split_once(';').unwrap_or((pattern, ""));
        let custom_sign =
            show && !negative_pattern.is_empty() && (negative || negative_pattern.contains('-'));
        let pattern = if custom_sign {
            negative_pattern
        } else {
            positive
        };
        let sign = if negative {
            ("minusSign", minus)
        } else {
            ("plusSign", plus)
        };
        if show && !custom_sign {
            symbol(&mut out, sign.0, sign.1);
        }
        let first = pattern.find(['#', '0']).ok_or(Fault::Internal)?;
        let last = pattern.rfind(['#', '0']).ok_or(Fault::Internal)?;
        let affix = |out: &mut Parts, text: &str, prefix: bool| {
            let mut literal = String::new();
            for ch in text.chars() {
                if !matches!(ch, '-' | '¤' | '%') {
                    if ch != '\'' {
                        literal.push(ch);
                    }
                    continue;
                }
                if !literal.is_empty() {
                    out.push(("literal", std::mem::take(&mut literal)));
                }
                match ch {
                    '-' => symbol(out, sign.0, sign.1),
                    '%' => symbol(out, percent_kind, percent),
                    _ => {
                        // Separate alphabetic currency labels from adjacent digits.
                        let label = &self.currency_symbol;
                        if !prefix
                            && text.starts_with('¤')
                            && label.starts_with(char::is_alphabetic)
                        {
                            out.push(("literal", "\u{a0}".into()));
                        }
                        out.push(("currency", label.clone()));
                        if prefix && text.ends_with('¤') && label.ends_with(char::is_alphabetic) {
                            out.push(("literal", "\u{a0}".into()));
                        }
                    }
                }
            }
            if !literal.is_empty() {
                out.push(("literal", literal));
            }
        };
        affix(&mut out, &pattern[..first], true);
        if let Some(n) = number {
            let high = *n.magnitude_range().end();
            let low = *n.magnitude_range().start();
            let min_group = match self.grouping.as_str() {
                "" => i16::MAX,
                "always" => 1,
                "min2" => 2,
                _ => minimum.parse().map_err(|_| Fault::Internal)?,
            };
            let integer = pattern.split('.').next().unwrap_or(pattern);
            let primary = if integer.contains("#,#0") { 2 } else { 3 };
            let secondary = if integer.contains("#,##,") {
                2
            } else {
                primary
            };
            let grouped = high + 1 - primary >= min_group && exponent.is_none();
            let mut buf = String::new();
            for i in (0..=high).rev() {
                buf.push(digits[n.digit_at(i) as usize]);
                if grouped && i >= primary && (i - primary) % secondary == 0 {
                    out.push(("integer", std::mem::take(&mut buf)));
                    out.push(("group", group.into()));
                }
            }
            out.push(("integer", buf));
            if low < 0 {
                out.push(("decimal", point.into()));
                out.push((
                    "fraction",
                    (low..0)
                        .rev()
                        .map(|i| digits[n.digit_at(i) as usize])
                        .collect(),
                ));
            }
            if let Some(power) = exponent {
                out.push(("exponentSeparator", exp_sign.into()));
                if power < 0 {
                    symbol(&mut out, "exponentMinusSign", minus);
                }
                out.push((
                    "exponentInteger",
                    power
                        .unsigned_abs()
                        .to_string()
                        .bytes()
                        .map(|c| digits[(c - b'0') as usize])
                        .collect(),
                ));
            }
        } else if zero {
            out.push(("nan", nan.into()));
        } else {
            out.push(("infinity", infinity.into()));
        }
        affix(&mut out, &pattern[last + 1..], false);
        Ok(out)
    }
}

fn symbol(out: &mut Parts, kind: &'static str, text: &str) {
    let mark = |c: char| matches!(c, '\u{061c}' | '\u{200e}' | '\u{200f}');
    let body = text.trim_matches(mark);
    let start = text.len() - text.trim_start_matches(mark).len();
    if start > 0 {
        out.push(("literal", text[..start].into()));
    }
    out.push((kind, body.into()));
    if start + body.len() < text.len() {
        out.push(("literal", text[start + body.len()..].into()));
    }
}

impl Runtime {
    pub(in super::super::super) fn format_number(
        &mut self,
        state: Rc<NumberFormat>,
        value: V,
        parts: bool,
    ) -> Js<V> {
        let primitive = self.primitive(value, "number")?;
        let list = state.render(input(primitive)?)?;
        self.charge_text(list.iter().map(|(_, s)| s.encode_utf16().count()).sum())?;
        if !parts {
            return Ok(V::text(
                &list.into_iter().map(|(_, s)| s).collect::<String>(),
            ));
        }
        let array = self.array()?;
        for (index, (kind, value)) in list.into_iter().enumerate() {
            self.tick()?;
            let obj = self.plain()?;
            self.property(obj, "type".into(), V::text(kind))?;
            self.property(obj, "value".into(), V::text(&value))?;
            self.property(array, index.to_string().into(), V::Object(obj))?;
        }
        Ok(V::Object(array))
    }
}

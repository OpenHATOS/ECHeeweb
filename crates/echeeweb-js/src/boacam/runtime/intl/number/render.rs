use super::*;
use fixed_decimal::{
    Decimal, RoundingIncrement as Step, Sign, SignedRoundingMode as Mode,
    UnsignedRoundingMode as Unsigned,
};

pub(super) type Parts = Vec<(&'static str, String)>;

#[derive(PartialEq)]
pub(super) enum Input {
    Finite(Decimal),
    Infinity(bool),
    Nan,
}

pub(super) fn decimal(text: &str) -> Js<Decimal> {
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

pub(super) fn input(v: V) -> Js<Input> {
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

impl Digits {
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

    // NumberFormat and PluralRules must use the same scale after a carry.
    pub(super) fn scale(
        &self,
        n: &mut Decimal,
        notation: &str,
        rows: Option<&'static [(i16, &'static str)]>,
    ) -> Js<(i16, Option<&'static str>)> {
        if notation == "standard" {
            self.round(n)?;
            return Ok((0, None));
        }
        let original = n.clone();
        let mut magnitude = n.nonzero_magnitude_start();
        for attempt in 0..2 {
            let (power, labels) = if let Some(rows) = rows {
                if magnitude < 3 {
                    (0, Some("0"))
                } else {
                    let (shift, patterns) = *rows
                        .get((magnitude - 3) as usize)
                        .or_else(|| rows.last())
                        .ok_or(Fault::Internal)?;
                    (shift, Some(patterns))
                }
            } else {
                let step = if notation == "engineering" { 3 } else { 1 };
                (magnitude.div_euclid(step) * step, None)
            };
            n.multiply_pow10(-power);
            self.round(n)?;
            let rounded = n.nonzero_magnitude_start() + power;
            if attempt == 0 && rounded > magnitude {
                magnitude = rounded;
                *n = original.clone();
                continue;
            }
            return Ok((power, labels));
        }
        Err(Fault::Internal)
    }
}

impl NumberFormat {
    pub(super) fn render(&self, value: Input) -> Js<Parts> {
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
            ..,
        ] = *self.symbols;
        let pct = self.style == "percent";
        let pattern = if pct {
            percent_pattern
        } else if self.style == "currency" && self.currency_name.is_none() {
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
        let mut compact_pattern = None;
        let (negative, zero, number) = match value {
            Input::Nan => (false, true, None),
            Input::Infinity(negative) => (negative, false, None),
            Input::Finite(mut n) => {
                if pct {
                    n.multiply_pow10(2);
                }
                let negative = n.sign() == Sign::Negative;
                let (power, labels) = self.digits.scale(
                    &mut n,
                    &self.notation,
                    self.compact_format.as_ref().map(|c| c.rows),
                )?;
                if let (Some(compact), Some(patterns)) = (&self.compact_format, labels) {
                    let index = if n.nonzero_magnitude_start() == 0
                        && n.nonzero_magnitude_end() == 0
                        && n.digit_at(0) == 1
                        && patterns.split('|').nth(6).is_some()
                    {
                        6
                    } else {
                        unit::category_index(compact.rules.category_for(&n))
                    };
                    compact_pattern = Some(
                        patterns
                            .split('|')
                            .nth(index)
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| patterns.split('|').next().unwrap_or("0")),
                    );
                } else if matches!(self.notation.as_str(), "scientific" | "engineering") {
                    exponent = Some(power);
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
                    '%' => symbol(out, "percentSign", percent),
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
        let start = out.len();
        if let Some(n) = &number {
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
        if let Some(label) = compact_pattern.filter(|s| *s != "0") {
            let numeric = out.split_off(start);
            if let Some((before, rest)) = label.split_once('0') {
                out.extend(unit::wrap(
                    "compact",
                    before,
                    rest.trim_start_matches('0'),
                    numeric,
                ));
            } else {
                out.push(("compact", label.into()));
            }
        }
        affix(&mut out, &pattern[last + 1..], false);
        if let Some(currency) = &self.currency_name {
            let category = number
                .as_ref()
                .map(|n| unit::category_index(currency.rules.category_for(n)))
                .unwrap_or(0);
            let select = |row: &'static str| {
                row.split('|')
                    .nth(category)
                    .filter(|text| !text.is_empty())
                    .or_else(|| row.split('|').next())
            };
            let name = currency.names.and_then(select).unwrap_or(&self.currency);
            let template = select(currency.patterns).ok_or(Fault::Internal)?;
            let (prefix, suffix) = template.split_once("{0}").ok_or(Fault::Internal)?;
            let mut result = Parts::new();
            currency_affix(&mut result, prefix, name);
            result.extend(out);
            currency_affix(&mut result, suffix, name);
            return Ok(result);
        }
        if let Some(unit) = &self.unit_format {
            return Ok(unit.wrap(number.as_ref(), out));
        }
        Ok(out)
    }
}

fn currency_affix(out: &mut Parts, text: &str, name: &str) {
    let Some((before, after)) = text.split_once("{1}") else {
        return;
    };
    if !before.is_empty() {
        out.push(("literal", before.into()));
    }
    out.push(("currency", name.into()));
    if !after.is_empty() {
        out.push(("literal", after.into()));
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
        self.number_output(list, parts, None, None)
    }

    pub(super) fn number_output(
        &mut self,
        list: Parts,
        parts: bool,
        sources: Option<Vec<&'static str>>,
        unit: Option<&str>,
    ) -> Js<V> {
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
            if let Some(name) = unit
                && kind != "literal"
            {
                self.property(obj, "unit".into(), V::text(name))?;
            }
            if let Some(sources) = &sources {
                let source = sources.get(index).ok_or(Fault::Internal)?;
                self.property(obj, "source".into(), V::text(source))?;
            }
            self.property(array, index.to_string().into(), V::Object(obj))?;
        }
        Ok(V::Object(array))
    }
}

// Collapse whole affixes only. Equal leading digits of two different amounts
// still belong to the respective endpoints.
fn affixes(parts: &Parts) -> (usize, usize) {
    let is_numeric = |(kind, _): &(&str, String)| {
        matches!(
            *kind,
            "integer" | "fraction" | "infinity" | "exponentInteger"
        )
    };
    match (
        parts.iter().position(is_numeric),
        parts.iter().rposition(is_numeric),
    ) {
        (Some(first), Some(last)) => (first, parts.len() - last - 1),
        _ => (0, 0),
    }
}

impl Runtime {
    pub(super) fn number_range(
        &mut self,
        state: &NumberFormat,
        start: V,
        end: V,
        parts: bool,
    ) -> Js<V> {
        if start == V::Undefined || end == V::Undefined {
            return Err(incompatible_number());
        }
        // Both conversions precede the NaN check. Either can run user code.
        let x = input(self.primitive(start, "number")?)?;
        let y = input(self.primitive(end, "number")?)?;
        if matches!(x, Input::Nan) || matches!(y, Input::Nan) {
            return Err(Fault::Native(NativeError::Range, "Invalid number range"));
        }
        let mut left = state.render(x)?;
        let right = state.render(y)?;
        let [.., separator, approximate] = *state.symbols;
        if left == right {
            let mut list = vec![("approximatelySign", approximate.trim_end().to_owned())];
            let space = &approximate[approximate.trim_end().len()..];
            if !space.is_empty() {
                list.push(("literal", space.into()));
            }
            list.extend(left);
            let sources = parts.then(|| vec!["shared"; list.len()]);
            return self.number_output(list, parts, sources, None);
        }
        let (lp, ls) = affixes(&left);
        let (rp, rs) = affixes(&right);
        let share_suffix = ls > 0
            && ls == rs
            && left[left.len() - ls..] == right[right.len() - rs..]
            && left[left.len() - ls..]
                .iter()
                .any(|(k, _)| matches!(*k, "currency" | "unit" | "compact" | "percentSign"));
        let share_prefix = lp > 0
            && lp == rp
            && left[..lp] == right[..rp]
            && (lp > 1 || left[0].0 == "unit" || (share_suffix && left[0].0 == "plusSign"));
        let prefix = if share_prefix { lp } else { 0 };
        let suffix = if share_suffix { ls } else { 0 };
        let repeat = lp > prefix || rp > prefix || ls > suffix || rs > suffix;
        let gap = if repeat && separator.trim() == separator {
            format!(" {separator} ")
        } else {
            separator.to_owned()
        };
        left.truncate(left.len() - suffix);
        let mut sources = parts.then(|| {
            let mut labels = vec!["shared"; prefix];
            labels.resize(left.len(), "startRange");
            labels.push("shared");
            labels
        });
        left.push(("literal", gap));
        left.extend(right.into_iter().skip(prefix));
        if let Some(labels) = &mut sources {
            labels.resize(left.len() - suffix, "endRange");
            labels.resize(left.len(), "shared");
        }
        self.number_output(left, parts, sources, None)
    }
}

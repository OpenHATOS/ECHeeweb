//! ECMA-402 DurationFormat. A numeric clock forms one item in a unit list.
use super::*;
mod record;

const UNITS: [&str; 10] = [
    "years",
    "months",
    "weeks",
    "days",
    "hours",
    "minutes",
    "seconds",
    "milliseconds",
    "microseconds",
    "nanoseconds",
];

#[derive(Debug)]
struct Field {
    style: String,
    always: bool,
    format: Rc<NumberFormat>,
}
#[derive(Debug)]
pub(in super::super::super) struct DurationFormat {
    fields: Vec<Field>,
    list: ListFormat,
    separators: [&'static str; 2],
    fraction: Option<i16>,
    style: String,
}

fn incompatible() -> Fault {
    Fault::Native(
        NativeError::Type,
        "Invalid DurationFormat receiver, options or duration",
    )
}

fn numeric(style: &str) -> bool {
    matches!(style, "numeric" | "2-digit")
}

fn singular(index: usize) -> &'static str {
    UNITS[index].trim_end_matches('s')
}

type Part = (&'static str, String, Option<&'static str>);

impl Runtime {
    fn duration_options(&mut self, args: &[V]) -> Js<DurationFormat> {
        let tags = self.canonical_locales(arg(args, 0))?;
        let opt = match arg(args, 1) {
            V::Undefined => None,
            V::Object(key) => Some(key),
            _ => return Err(incompatible()),
        };
        let locale = self.number_locale(&tags, opt)?;
        let (two_digits, hm, ms) = data::duration_clock(locale.base)
            .or_else(|| options::prefix(&locale.expanded, data::duration_clock))
            .ok_or(Fault::Internal)?;
        let style = self
            .intl_option(opt, "style", &["long", "short", "narrow", "digital"])?
            .unwrap_or_else(|| "short".into());
        let list_style = if style == "digital" { "short" } else { &style };
        let list = Self::list_state(locale.base, "unit".into(), list_style.into())?;
        let mut settings = Vec::new();
        let mut previous_numeric = false;
        for (i, name) in UNITS.iter().enumerate() {
            let allowed: &[&str] = match i {
                0..=3 => &["long", "short", "narrow"],
                4..=6 => &["long", "short", "narrow", "numeric", "2-digit"],
                _ => &["long", "short", "narrow", "numeric"],
            };
            let (mut width, mut always) = match self.intl_option(opt, name, allowed)? {
                Some(v) => (v, true),
                None if style == "digital" => {
                    let width = if i < 4 { "short" } else { "numeric" };
                    (width.into(), (4..=6).contains(&i))
                }
                None if previous_numeric => ("numeric".into(), matches!(i, 5 | 6)),
                None => (style.clone(), false),
            };
            let fractional = i >= 7 && width == "numeric";
            if fractional {
                always = false
            }
            if let Some(value) =
                self.intl_option(opt, &format!("{name}Display"), &["auto", "always"])?
            {
                always = value == "always";
            }
            if (fractional && always) || (previous_numeric && !numeric(&width)) {
                return Err(invalid());
            }
            if (i == 4 && two_digits && numeric(&width)) || (matches!(i, 5 | 6) && previous_numeric)
            {
                width = "2-digit".into();
            }
            previous_numeric = numeric(&width);
            settings.push((width, always));
        }
        let fractional = match opt {
            Some(key) => self.get(key, "fractionalDigits")?,
            None => V::Undefined,
        };
        let fraction = if fractional == V::Undefined {
            None
        } else {
            Some(self.digit_value(fractional, 0, 9, 0)?)
        };
        let rows = data::unit_rows(locale.base)
            .or_else(|| options::prefix(&locale.expanded, data::unit_rows))
            .ok_or(Fault::Internal)?;
        let mut fields = Vec::new();
        for (i, (width, always)) in settings.iter().enumerate() {
            let mut format = self.number_state(locale.clone(), None)?;
            let number = Rc::get_mut(&mut format).ok_or(Fault::Internal)?;
            if numeric(width) {
                number.grouping.clear();
                if width == "2-digit" {
                    number.digits.minimum_integer = 2;
                }
            } else {
                number.style = "unit".into();
                number.unit_format = Some(unit::Unit::new(locale.base, rows, singular(i), width)?);
            }
            if (6..9).contains(&i) && settings[i + 1].0 == "numeric" {
                number.digits.fraction = Some(fraction.map_or((0, 9), |n| (n, n)));
                number.digits.mode = "trunc".into();
            }
            fields.push(Field {
                style: width.clone(),
                always: *always,
                format,
            });
        }
        Ok(DurationFormat {
            fields,
            list,
            separators: [hm, ms],
            fraction,
            style,
        })
    }

    fn resolved_duration(&mut self, state: &DurationFormat) -> Js<V> {
        let obj = self.plain()?;
        let format = &state.fields[0].format;
        for (name, value) in [
            ("locale", &format.locale),
            ("numberingSystem", &format.system),
            ("style", &state.style),
        ] {
            self.property(obj, name.into(), V::text(value))?;
        }
        for (name, field) in UNITS.iter().zip(&state.fields) {
            self.property(obj, (*name).into(), V::text(&field.style))?;
            self.property(
                obj,
                format!("{name}Display").into(),
                V::text(if field.always { "always" } else { "auto" }),
            )?;
        }
        if let Some(digits) = state.fraction {
            self.property(obj, "fractionalDigits".into(), V::Number(f64::from(digits)))?;
        }
        Ok(V::Object(obj))
    }

    pub(in super::super::super) fn duration_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "Temporal.Duration.prototype.toLocaleString" {
            if !matches!(self.object(this.key()?)?.kind, ObjectKind::Duration(_)) {
                return Err(incompatible());
            }
            let state = self.duration_options(args)?;
            let parts = state.parts(self.duration_fields(this)?)?;
            self.charge_text(parts.iter().map(|(_, s, _)| s.encode_utf16().count()).sum())?;
            return Ok(V::text(
                &parts.into_iter().map(|(_, s, _)| s).collect::<String>(),
            ));
        }
        if id == "Intl.DurationFormat" {
            let target = new.ok_or_else(incompatible)?;
            let proto = match self.get(target, "prototype")? {
                V::Object(k) => k,
                _ => self.intrinsic("Intl.DurationFormat.prototype")?,
            };
            self.temporary.push(proto);
            let state = self.duration_options(args)?;
            return Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::DurationFormat(Rc::new(state)),
            )))?));
        }
        let ObjectKind::DurationFormat(state) = &self.object(this.key()?)?.kind else {
            return Err(incompatible());
        };
        let state = state.clone();
        if id == "Intl.DurationFormat.prototype.resolvedOptions" {
            return self.resolved_duration(&state);
        }
        let values = self.duration_fields(arg(args, 0))?;
        let parts = state.parts(values)?;
        self.charge_text(parts.iter().map(|(_, s, _)| s.encode_utf16().count()).sum())?;
        if id.ends_with(".format") {
            return Ok(V::text(
                &parts.into_iter().map(|(_, s, _)| s).collect::<String>(),
            ));
        }
        let array = self.array()?;
        for (index, (kind, value, unit)) in parts.into_iter().enumerate() {
            self.tick()?;
            let obj = self.plain()?;
            self.property(obj, "type".into(), V::text(kind))?;
            self.property(obj, "value".into(), V::text(&value))?;
            if let Some(name) = unit {
                self.property(obj, "unit".into(), V::text(name))?;
            }
            self.property(array, index.to_string().into(), V::Object(obj))?;
        }
        Ok(V::Object(array))
    }
}

impl DurationFormat {
    fn parts(&self, values: [i128; 10]) -> Js<Vec<Part>> {
        let negative = values.iter().any(|v| *v < 0);
        let mut groups: Vec<Vec<Part>> = Vec::new();
        let mut clock = false;
        for (i, field) in self.fields.iter().enumerate() {
            let fractional = (6..9).contains(&i) && self.fields[i + 1].style == "numeric";
            // Combine consecutive fractional fields before truncation. The
            // validated duration is smaller than 2^53 seconds in nanoseconds.
            let mut magnitude = values[i].abs();
            let mut scale = 0;
            if fractional {
                for n in &values[i + 1..] {
                    magnitude = magnitude * 1000 + n.abs();
                    scale += 3;
                }
            }
            let bridge =
                i == 5 && clock && (self.fields[6].always || values[6..].iter().any(|&v| v != 0));
            if magnitude != 0 || field.always || bridge {
                let sign = if negative && groups.is_empty() {
                    "-"
                } else {
                    ""
                };
                let mut value = render::decimal(&format!("{sign}{magnitude}"))?;
                value.multiply_pow10(-scale);
                let parts = field.format.render(render::Input::Finite(value))?;
                if clock {
                    let separator = self.separators[i - 5];
                    groups.last_mut().ok_or(Fault::Internal)?.push((
                        "literal",
                        separator.into(),
                        None,
                    ));
                } else {
                    groups.push(Vec::new());
                }
                groups.last_mut().ok_or(Fault::Internal)?.extend(
                    parts
                        .into_iter()
                        .map(|(kind, text)| (kind, text, Some(singular(i)))),
                );
                clock = numeric(&field.style);
            }
            if fractional {
                break;
            }
        }
        let count = groups.len();
        let mut result = Vec::new();
        for (position, group) in groups.into_iter().enumerate() {
            if position > 0 {
                let text: Vec<_> = group
                    .iter()
                    .flat_map(|(_, s, _)| s.encode_utf16())
                    .take(4)
                    .collect();
                let separator = self.list.separator(position, count, &text);
                if !separator.is_empty() {
                    result.push(("literal", separator.into(), None));
                }
            }
            result.extend(group);
        }
        if count > 1 {
            let suffix = self.list.patterns[if count == 2 { 5 } else { 3 }];
            if !suffix.is_empty() {
                result.push(("literal", suffix.into(), None));
            }
        }
        Ok(result)
    }
}

//! DateTimeFormat for classic scripts. Only the explicit zone or UTC is used.
use super::*;
use zone::Zone;
mod options;
mod render;
mod zone;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Constructor,
    Date,
    Time,
    Both,
    Zoned,
    MonthDay,
    YearMonth,
}
type Fields = std::collections::BTreeMap<&'static str, String>;

#[derive(Debug, Clone)]
pub(in super::super) struct DateTimeFormat {
    base: &'static str,
    locale: String,
    calendar: String,
    numbering: String,
    cycle: String,
    zone: Zone,
    fields: Fields,
    default_components: bool,
    date_style: Option<String>,
    time_style: Option<String>,
}

fn incompatible_date() -> Fault {
    Fault::Native(
        NativeError::Type,
        "Invalid DateTimeFormat receiver, arguments or options",
    )
}

fn timestamp(n: f64) -> Js<i64> {
    let n = date::clip(n);
    if !n.is_finite() {
        return Err(Fault::Native(NativeError::Range, "Invalid time value"));
    }
    Ok(n as i64)
}

impl Runtime {
    pub(in super::super) fn format_date(
        &mut self,
        state: Rc<DateTimeFormat>,
        value: V,
        parts: bool,
    ) -> Js<V> {
        // The same bound formatter can receive a legacy Date, a wall clock
        // value and an Instant in succession. Never mutate the stored options.
        if let V::Object(k) = value {
            let temporal = match &self.object(k)?.kind {
                ObjectKind::Instant(t) => Some((t.epoch_milliseconds(), None, Mode::Both)),
                ObjectKind::PlainMonthDay(d) => Some((
                    d.epoch_ns_for_utc().as_i128().div_euclid(1_000_000) as i64,
                    Some(d.calendar().identifier()),
                    Mode::MonthDay,
                )),
                ObjectKind::PlainYearMonth(d) => Some((
                    d.epoch_ns_for_utc().as_i128().div_euclid(1_000_000) as i64,
                    Some(d.calendar().identifier()),
                    Mode::YearMonth,
                )),
                ObjectKind::PlainDate(d) => Some((
                    (d.epoch_ns_for_utc().as_i128() / 1_000_000) as i64,
                    Some(d.calendar().identifier()),
                    Mode::Date,
                )),
                ObjectKind::PlainDateTime(d) => Some((
                    d.epoch_ns_for_utc().as_i128().div_euclid(1_000_000) as i64,
                    Some(d.calendar().identifier()),
                    Mode::Both,
                )),
                ObjectKind::PlainTime(t) => Some((
                    t.epoch_ns_for_utc().as_i128().div_euclid(1_000_000) as i64,
                    Some("iso8601"),
                    Mode::Time,
                )),
                _ => None,
            };
            if let Some((ms, calendar, mode)) = temporal {
                let mut local = (*state).clone();
                if let Some(cal) = calendar {
                    if (cal != "iso8601" || matches!(mode, Mode::MonthDay | Mode::YearMonth))
                        && cal != local.calendar
                    {
                        return Err(invalid());
                    }
                    local.zone = Zone::parse("UTC")?;
                    local.fields.remove("timeZoneName");
                }
                if mode == Mode::Time {
                    local.fields.retain(|k, _| {
                        matches!(
                            *k,
                            "hour" | "minute" | "second" | "fractionalSecondDigits" | "dayPeriod"
                        )
                    });
                    local.date_style = None;
                }
                if matches!(mode, Mode::MonthDay | Mode::YearMonth) {
                    let year = mode == Mode::YearMonth;
                    // A date style must not reveal the ISO reference year or
                    // day used to represent a partial date.
                    if let Some(style) = local.date_style.take() {
                        let month = match style.as_str() {
                            "long" | "full" => "long",
                            "medium" => "short",
                            _ => "numeric",
                        };
                        local.fields.insert("month", month.into());
                        if year {
                            local.fields.insert(
                                "year",
                                if style == "short" {
                                    "2-digit"
                                } else {
                                    "numeric"
                                }
                                .into(),
                            );
                        } else {
                            local.fields.insert("day", "numeric".into());
                        }
                    }
                    local.fields.retain(|k, _| {
                        *k == "month"
                            || if year {
                                matches!(*k, "year" | "era")
                            } else {
                                *k == "day"
                            }
                    });
                    local.time_style = None;
                } else if mode == Mode::Date {
                    local
                        .fields
                        .retain(|k, _| matches!(*k, "weekday" | "era" | "year" | "month" | "day"));
                    local.time_style = None;
                } else if local.date_style.is_none()
                    && local.time_style.is_none()
                    && local.default_components
                {
                    let hour = if local.cycle.starts_with("h2") {
                        "2-digit"
                    } else {
                        "numeric"
                    };
                    local.fields.insert("hour", hour.into());
                    local.fields.insert("minute", "2-digit".into());
                    local.fields.insert("second", "2-digit".into());
                }
                if local.fields.is_empty()
                    && local.date_style.is_none()
                    && local.time_style.is_none()
                {
                    return Err(incompatible_date());
                }
                return self.date_output(local.render(ms, None)?, parts, false);
            }
        }
        let n = if value == V::Undefined {
            date::now()
        } else {
            self.primitive(value, "number")?.number()?
        };
        self.date_output(state.render(timestamp(n)?, None)?, parts, false)
    }

    pub(in super::super) fn datetime_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "Temporal.ZonedDateTime.prototype.toLocaleString" {
            let ObjectKind::ZonedDateTime(z) = &self.object(this.key()?)?.kind else {
                return Err(incompatible_date());
            };
            let z = z.clone();
            let mut state = self.date_options(args, Mode::Zoned)?;
            if !z.calendar().is_iso() && z.calendar().identifier() != state.calendar {
                return Err(invalid());
            }
            let name = z
                .time_zone()
                .identifier_with_provider(&super::super::temporal::zone::provider())
                .map_err(|_| invalid())?;
            state.zone = Zone::parse(&name)?;
            return self.date_output(state.render(z.epoch_milliseconds(), None)?, false, false);
        }
        if id.starts_with("Temporal.") {
            let mode = match (id, &self.object(this.key()?)?.kind) {
                (
                    "Temporal.PlainMonthDay.prototype.toLocaleString",
                    ObjectKind::PlainMonthDay(_),
                )
                | (
                    "Temporal.PlainYearMonth.prototype.toLocaleString",
                    ObjectKind::PlainYearMonth(_),
                ) => Mode::Date,
                ("Temporal.PlainTime.prototype.toLocaleString", ObjectKind::PlainTime(_)) => {
                    Mode::Time
                }
                ("Temporal.PlainDate.prototype.toLocaleString", ObjectKind::PlainDate(_)) => {
                    Mode::Date
                }
                (
                    "Temporal.PlainDateTime.prototype.toLocaleString",
                    ObjectKind::PlainDateTime(_),
                )
                | ("Temporal.Instant.prototype.toLocaleString", ObjectKind::Instant(_)) => {
                    Mode::Both
                }
                _ => return Err(incompatible_date()),
            };
            let state = self.date_options(args, mode)?;
            return self.format_date(Rc::new(state), this, false);
        }
        if id.starts_with("Date.prototype.") {
            let ObjectKind::Date(n) = self.object(this.key()?)?.kind else {
                return Err(incompatible_date());
            };
            if !n.is_finite() {
                return Ok(V::text("Invalid Date"));
            }
            let mode = match id {
                "Date.prototype.toLocaleTimeString" => Mode::Time,
                "Date.prototype.toLocaleDateString" => Mode::Date,
                _ => Mode::Both,
            };
            let state = self.date_options(args, mode)?;
            return self.date_output(state.render(timestamp(n)?, None)?, false, false);
        }
        if id == "Intl.DateTimeFormat" {
            let mut proto = self.intrinsic("Intl.DateTimeFormat.prototype")?;
            if let Some(target) = new
                && let V::Object(p) = self.get(target, "prototype")?
            {
                proto = p;
            }
            self.temporary.push(proto);
            let state = self.date_options(args, Mode::Constructor)?;
            let instance = self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::DateTimeFormat(Rc::new(state), None),
            )))?;
            if new.is_none()
                && let V::Object(receiver) = this
                && self.inherits(receiver, proto)?
            {
                let name = self
                    .symbols
                    .well_known("IntlLegacyConstructedSymbol")?
                    .symbol_name();
                if !self.define_own(receiver, name.into(), Property::fixed(V::Object(instance)))? {
                    return Err(incompatible_date());
                }
                return Ok(this);
            }
            return Ok(V::Object(instance));
        }
        let mut key = this.key()?;
        let method = id
            .strip_prefix("Intl.DateTimeFormat.prototype.")
            .ok_or(Fault::Internal)?;
        if matches!(method, "format" | "resolvedOptions")
            && !matches!(self.object(key)?.kind, ObjectKind::DateTimeFormat(..))
            && self.inherits(key, self.intrinsic("Intl.DateTimeFormat.prototype")?)?
        {
            let name = self
                .symbols
                .well_known("IntlLegacyConstructedSymbol")?
                .symbol_name();
            key = self.get(key, &name)?.key()?;
        }
        let ObjectKind::DateTimeFormat(state, bound) = &self.object(key)?.kind else {
            return Err(incompatible_date());
        };
        let state = state.clone();
        match method {
            "resolvedOptions" => self.date_resolved(&state),
            "format" => {
                if let Some(func) = bound {
                    return Ok(V::Object(*func));
                }
                let proto = self.intrinsic("Function.prototype")?;
                let func = self.alloc(Cell::Object(JsObject::new(
                    Some(proto),
                    ObjectKind::FormatDate(state.clone()),
                )))?;
                self.function_metadata(func, 1., V::text(""))?;
                self.object_mut(key)?.kind = ObjectKind::DateTimeFormat(state, Some(func));
                Ok(V::Object(func))
            }
            "formatToParts" => self.format_date(state, arg(args, 0), true),
            "formatRange" | "formatRangeToParts" => {
                let (start, end) = (arg(args, 0), arg(args, 1));
                if start == V::Undefined || end == V::Undefined {
                    return Err(incompatible_date());
                }
                let a = self.primitive(start, "number")?.number()?;
                let b = self.primitive(end, "number")?.number()?;
                let list = state.render(timestamp(a)?, Some(timestamp(b)?))?;
                self.date_output(list, method == "formatRangeToParts", true)
            }
            _ => Err(Fault::Internal),
        }
    }
}

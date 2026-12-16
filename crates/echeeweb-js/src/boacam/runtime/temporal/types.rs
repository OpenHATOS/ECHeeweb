//! Constructors and branded accessors for Temporal values.
use super::*;
use temporal_rs::options::RelativeTo;
use temporal_rs::{Calendar, Duration, PlainDateTime, PlainTime, ZonedDateTime};

fn wrong_type() -> Fault {
    Fault::Native(NativeError::Type, "Invalid Temporal receiver or argument")
}
fn calendar(input: V) -> Js<Calendar> {
    match input {
        V::Undefined => Ok(Calendar::ISO),
        V::String(_) => Calendar::try_from_utf8(input.display().as_bytes()).map_err(|_| range()),
        _ => Err(wrong_type()),
    }
}

fn duration(numbers: [i128; 10]) -> Js<Duration> {
    let [y, m, w, d, h, min, s, ms, us, ns] = numbers;
    let narrow = |n| i64::try_from(n).map_err(|_| range());
    let value = Duration::new(
        narrow(y)?,
        narrow(m)?,
        narrow(w)?,
        narrow(d)?,
        narrow(h)?,
        narrow(min)?,
        narrow(s)?,
        narrow(ms)?,
        us,
        ns,
    )
    .map_err(|_| range())?;
    Ok(value)
}

impl Runtime {
    pub(super) fn duration_argument(&mut self, input: V) -> Js<Duration> {
        let key = match input {
            V::String(_) => {
                return Duration::from_utf8(input.display().as_bytes()).map_err(|_| range());
            }
            V::Object(k) => k,
            _ => return Err(wrong_type()),
        };
        if let ObjectKind::Duration(v) = &self.object(key)?.kind {
            return Ok(**v);
        }
        let mut values = [0; 10];
        let mut any = false;
        // Property reads and number conversions are interleaved in name order.
        for (name, i) in [
            ("days", 3),
            ("hours", 4),
            ("microseconds", 8),
            ("milliseconds", 7),
            ("minutes", 5),
            ("months", 1),
            ("nanoseconds", 9),
            ("seconds", 6),
            ("weeks", 2),
            ("years", 0),
        ] {
            let field = self.get(key, name)?;
            if field != V::Undefined {
                let n = self.primitive(field, "number")?.number()?;
                if n.fract() != 0. {
                    return Err(range());
                }
                values[i] = n as i128;
                any = true;
            }
        }
        if !any {
            return Err(wrong_type());
        }
        duration(values)
    }

    pub(super) fn temporal_zone(&self, v: V) -> Js<TimeZone> {
        match v {
            V::Object(k) => match &self.object(k)?.kind {
                ObjectKind::ZonedDateTime(time) => Ok(*time.time_zone()),
                _ => Err(wrong_type()),
            },
            V::String(_) => TimeZone::try_from_str_with_provider(&v.display(), &zone::provider())
                .map_err(|_| range()),
            _ => Err(wrong_type()),
        }
    }
    pub(super) fn temporal_object(
        &mut self,
        id: &str,
        target: Option<Key>,
        kind: ObjectKind,
    ) -> Js<V> {
        let proto = if let Some(k) = target
            && let V::Object(p) = self.get(k, "prototype")?
        {
            p
        } else {
            self.intrinsic(&format!("{id}.prototype"))?
        };
        self.alloc(Cell::Object(JsObject::new(Some(proto), kind)))
            .map(V::Object)
    }

    pub(super) fn temporal_type(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        target: Option<Key>,
    ) -> Js<V> {
        if matches!(id, "Temporal.Duration.from" | "Temporal.Duration.compare") {
            let value = self.duration_argument(arg(args, 0))?;
            if id.ends_with("compare") {
                let other = self.duration_argument(arg(args, 1))?;
                let relative = self.duration_relative(arg(args, 2))?;
                let order = value
                    .compare_with_provider(&other, relative, &zone::provider())
                    .map_err(|_| range())?;
                return Ok(V::Number(order as i8 as f64));
            }
            return self.temporal_object(
                "Temporal.Duration",
                None,
                ObjectKind::Duration(Rc::new(value)),
            );
        }
        if let Some((class, field)) = id.split_once(".prototype.") {
            if class == "Temporal.Duration"
                && matches!(
                    field,
                    "add"
                        | "subtract"
                        | "abs"
                        | "negated"
                        | "total"
                        | "toString"
                        | "toJSON"
                        | "valueOf"
                )
            {
                let ObjectKind::Duration(v) = &self.object(this.key()?)?.kind else {
                    return Err(wrong_type());
                };
                return self.duration_method(**v, field, arg(args, 0));
            }
            return self.temporal_field(class, field, this.key()?);
        }
        if target.is_none() {
            return Err(wrong_type());
        }
        let kind = match id {
            "Temporal.Duration" => {
                let mut numbers = [0i128; 10];
                for (slot, v) in numbers.iter_mut().zip(args) {
                    if *v != V::Undefined {
                        let n = self.primitive(v.clone(), "number")?.number()?;
                        if n.fract() != 0. || n.abs() > 1e26 {
                            return Err(range());
                        }
                        *slot = n as i128;
                    }
                }
                let value = duration(numbers)?;
                ObjectKind::Duration(Rc::new(value))
            }
            "Temporal.ZonedDateTime" => {
                let ns = self.primitive(arg(args, 0), "number")?.to_big(false)?;
                let ns = i128::try_from(&ns).map_err(|_| range())?;
                Instant::try_new(ns).map_err(|_| range())?;
                let tz = arg(args, 1);
                if !matches!(tz, V::String(_)) {
                    return Err(wrong_type());
                }
                let tz = TimeZone::try_from_identifier_str_with_provider(
                    &tz.display(),
                    &zone::provider(),
                )
                .map_err(|_| range())?;
                let value = ZonedDateTime::try_new_with_provider(
                    ns,
                    tz,
                    calendar(arg(args, 2))?,
                    &zone::provider(),
                )
                .map_err(|_| range())?;
                ObjectKind::ZonedDateTime(Rc::new(value))
            }
            "Temporal.PlainTime" | "Temporal.PlainDateTime" => {
                let mut parts = [0i32; 9];
                let start = if id == "Temporal.PlainTime" { 3 } else { 0 };
                for (i, slot) in parts.iter_mut().enumerate().skip(start) {
                    let v = arg(args, i - start);
                    if i < 3 || v != V::Undefined {
                        let n = self.primitive(v, "number")?.number()?;
                        if n.is_infinite() {
                            return Err(range());
                        }
                        *slot = n as i32;
                    }
                }
                let [year, month, day, h, m, s, ms, us, ns] = parts;
                let byte = |n| u8::try_from(n).map_err(|_| range());
                let short = |n| u16::try_from(n).map_err(|_| range());
                if start == 3 {
                    let value = PlainTime::try_new(
                        byte(h)?,
                        byte(m)?,
                        byte(s)?,
                        short(ms)?,
                        short(us)?,
                        short(ns)?,
                    )
                    .map_err(|_| range())?;
                    ObjectKind::PlainTime(Rc::new(value))
                } else {
                    let cal = calendar(arg(args, 9))?;
                    let value = PlainDateTime::try_new(
                        year,
                        byte(month)?,
                        byte(day)?,
                        byte(h)?,
                        byte(m)?,
                        byte(s)?,
                        short(ms)?,
                        short(us)?,
                        short(ns)?,
                        cal,
                    )
                    .map_err(|_| range())?;
                    ObjectKind::PlainDateTime(Rc::new(value))
                }
            }
            _ => return Err(Fault::Internal),
        };
        self.temporal_object(id, target, kind)
    }

    fn temporal_field(&mut self, class: &str, field: &str, k: Key) -> Js<V> {
        macro_rules! clock {
            ($v:expr) => {
                match field {
                    "hour" => $v.hour() as f64,
                    "minute" => $v.minute() as f64,
                    "second" => $v.second() as f64,
                    "millisecond" => $v.millisecond() as f64,
                    "microsecond" => $v.microsecond() as f64,
                    "nanosecond" => $v.nanosecond() as f64,
                    _ => return Err(Fault::Internal),
                }
            };
        }
        macro_rules! date {
            ($v:expr) => {
                match field {
                    "year" => $v.year() as f64,
                    "month" => $v.month() as f64,
                    "day" => $v.day() as f64,
                    "monthCode" => return Ok(V::text($v.month_code().as_str())),
                    "era" => return Ok($v.era().map_or(V::Undefined, |e| V::text(e.as_str()))),
                    "eraYear" => {
                        return Ok($v.era_year().map_or(V::Undefined, |n| V::Number(n as f64)))
                    }
                    "dayOfWeek" => $v.day_of_week() as f64,
                    "dayOfYear" => $v.day_of_year() as f64,
                    "weekOfYear" => {
                        return Ok($v
                            .week_of_year()
                            .map_or(V::Undefined, |n| V::Number(n as f64)))
                    }
                    "yearOfWeek" => {
                        return Ok($v
                            .year_of_week()
                            .map_or(V::Undefined, |n| V::Number(n as f64)))
                    }
                    "daysInWeek" => $v.days_in_week() as f64,
                    "daysInMonth" => $v.days_in_month() as f64,
                    "daysInYear" => $v.days_in_year() as f64,
                    "monthsInYear" => $v.months_in_year() as f64,
                    "inLeapYear" => return Ok(V::Bool($v.in_leap_year())),
                    "calendarId" => return Ok(V::text($v.calendar().identifier())),
                    _ => clock!($v),
                }
            };
        }
        let n = match (class, &self.object(k)?.kind) {
            ("Temporal.Duration", ObjectKind::Duration(v)) => match field {
                "years" => v.years() as f64,
                "months" => v.months() as f64,
                "weeks" => v.weeks() as f64,
                "days" => v.days() as f64,
                "hours" => v.hours() as f64,
                "minutes" => v.minutes() as f64,
                "seconds" => v.seconds() as f64,
                "milliseconds" => v.milliseconds() as f64,
                "microseconds" => v.microseconds() as f64,
                "nanoseconds" => v.nanoseconds() as f64,
                "sign" => v.sign() as i8 as f64,
                "blank" => return Ok(V::Bool(v.is_zero())),
                _ => return Err(Fault::Internal),
            },
            ("Temporal.PlainTime", ObjectKind::PlainTime(v)) => clock!(v),
            ("Temporal.PlainDateTime", ObjectKind::PlainDateTime(v)) => date!(v),
            ("Temporal.ZonedDateTime", ObjectKind::ZonedDateTime(v)) => match field {
                "toInstant" => {
                    return self.temporal_object(
                        "Temporal.Instant",
                        None,
                        ObjectKind::Instant(v.to_instant()),
                    );
                }
                "timeZoneId" => {
                    return Ok(V::text(
                        &v.time_zone()
                            .identifier_with_provider(&zone::provider())
                            .map_err(|_| range())?,
                    ));
                }
                "epochNanoseconds" => return Ok(V::big(v.epoch_nanoseconds().as_i128().into())),
                "epochMilliseconds" => v.epoch_milliseconds() as f64,
                "offset" => return Ok(V::text(&v.offset())),
                "offsetNanoseconds" => v.offset_nanoseconds() as f64,
                _ => date!(v),
            },
            _ => return Err(wrong_type()),
        };
        Ok(V::Number(n))
    }
}

impl Runtime {
    fn duration_relative(&mut self, options: V) -> Js<Option<RelativeTo>> {
        if options == V::Undefined {
            return Ok(None);
        }
        let relative = self.get(options.key()?, "relativeTo")?;
        match relative {
            V::Undefined => Ok(None),
            V::String(_) => {
                RelativeTo::try_from_str_with_provider(&relative.display(), &zone::provider())
                    .map(Some)
                    .map_err(|_| range())
            }
            V::Object(k) => match &self.object(k)?.kind {
                ObjectKind::ZonedDateTime(z) => Ok(Some(RelativeTo::ZonedDateTime((**z).clone()))),
                ObjectKind::PlainDateTime(t) => Ok(Some(RelativeTo::PlainDate(t.to_plain_date()))),
                _ => Err(wrong_type()),
            },
            _ => Err(wrong_type()),
        }
    }
    fn duration_method(&mut self, value: Duration, field: &str, input: V) -> Js<V> {
        let next = match field {
            "abs" => value.abs(),
            "negated" => value.negated(),
            "add" => value
                .add(&self.duration_argument(input)?)
                .map_err(|_| range())?,
            "subtract" => value
                .subtract(&self.duration_argument(input)?)
                .map_err(|_| range())?,
            "valueOf" => return Err(wrong_type()),
            "total" => {
                let (unit, relative) = if matches!(input, V::String(_)) {
                    (input, None)
                } else {
                    let relative = self.duration_relative(input.clone())?;
                    (self.get(input.key()?, "unit")?, relative)
                };
                let unit = self
                    .text_value(unit)?
                    .display()
                    .parse()
                    .map_err(|_| range())?;
                if unit == Unit::Auto {
                    return Err(range());
                }
                let total = value
                    .total_with_provider(unit, relative, &zone::provider())
                    .map_err(|_| range())?;
                return Ok(V::Number(total.as_inner()));
            }
            "toJSON" | "toString" => {
                let options = if field == "toJSON" || input == V::Undefined {
                    None
                } else {
                    Some(input.key()?)
                };
                let settings = self.temporal_string_options(options)?;
                let text = value.as_temporal_string(settings).map_err(|_| range())?;
                self.charge_text(text.len())?;
                return Ok(V::text(&text));
            }
            _ => return Err(Fault::Internal),
        };
        self.temporal_object(
            "Temporal.Duration",
            None,
            ObjectKind::Duration(Rc::new(next)),
        )
    }
}

//! Constructors and branded accessors for Temporal values.
use super::*;
use temporal_rs::options::RelativeTo;
use temporal_rs::{Calendar, Duration, PlainDate, PlainDateTime, PlainTime, ZonedDateTime};

pub(super) fn wrong_type() -> Fault {
    Fault::Native(NativeError::Type, "Invalid Temporal receiver or argument")
}
fn calendar(input: V) -> Js<Calendar> {
    match input {
        V::Undefined => Ok(Calendar::ISO),
        V::String(_) => {
            let text = input.display();
            validate_calendar(&text)?;
            Calendar::try_from_utf8(text.as_bytes()).map_err(|_| range())
        }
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
        duration(self.duration_fields(input)?)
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
        if matches!(
            id,
            "Temporal.PlainDateTime.from"
                | "Temporal.PlainTime.from"
                | "Temporal.PlainYearMonth.from"
                | "Temporal.PlainMonthDay.from"
        ) {
            return self.temporal_from(id, args);
        }
        if id == "Temporal.ZonedDateTime.from" {
            let date = self.zoned_argument(arg(args, 0), arg(args, 1))?;
            return self.temporal_object(
                "Temporal.ZonedDateTime",
                None,
                ObjectKind::ZonedDateTime(Rc::new(date)),
            );
        }
        if id == "Temporal.PlainYearMonth.compare" {
            let a = self.year_month_argument(arg(args, 0))?;
            let b = self.year_month_argument(arg(args, 1))?;
            return Ok(V::Number(a.compare_iso(&b) as i8 as f64));
        }
        if id == "Temporal.PlainDateTime.compare" {
            let a = self.datetime_argument(arg(args, 0), V::Undefined)?;
            let b = self.datetime_argument(arg(args, 1), V::Undefined)?;
            return Ok(V::Number(a.compare_iso(&b) as i8 as f64));
        }
        if id == "Temporal.ZonedDateTime.compare" {
            let a = self.zoned_argument(arg(args, 0), V::Undefined)?;
            let b = self.zoned_argument(arg(args, 1), V::Undefined)?;
            return Ok(V::Number(
                a.epoch_nanoseconds()
                    .as_i128()
                    .cmp(&b.epoch_nanoseconds().as_i128()) as i8 as f64,
            ));
        }
        if id == "Temporal.PlainTime.compare" {
            let a = self.clock_argument(arg(args, 0), V::Undefined)?;
            let b = self.clock_argument(arg(args, 1), V::Undefined)?;
            return Ok(V::Number(a.cmp(&b) as i8 as f64));
        }
        if let Some(field) = id.strip_prefix("Temporal.PlainTime.prototype.") {
            return self.plain_time_method(this.key()?, field, args);
        }
        if id == "Temporal.PlainDate.compare" {
            let a = self.plain_date_argument(arg(args, 0), V::Undefined)?;
            let b = self.plain_date_argument(arg(args, 1), V::Undefined)?;
            return Ok(V::Number(a.compare_iso(&b) as i8 as f64));
        }
        if let Some(field) = id.strip_prefix("Temporal.PlainDate.prototype.") {
            return self.plain_date_method(this.key()?, field, args);
        }
        if id == "Temporal.PlainDate.from" {
            let date = self.plain_date_argument(arg(args, 0), arg(args, 1))?;
            return self.temporal_object(
                "Temporal.PlainDate",
                None,
                ObjectKind::PlainDate(Rc::new(date)),
            );
        }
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
            if matches!(class, "Temporal.PlainMonthDay" | "Temporal.PlainYearMonth")
                && !matches!(field, "toString" | "toJSON")
            {
                return self.partial_date_method(class, field, this.key()?, args);
            }
            if class != "Temporal.Duration"
                && matches!(field, "toString" | "toJSON" | "equals" | "toZonedDateTime")
            {
                return self.temporal_conversion(class, field, this.key()?, args);
            }
            if class == "Temporal.PlainDateTime" {
                return self.plain_datetime_method(this.key()?, field, args);
            }
            if class == "Temporal.ZonedDateTime" {
                return self.zoned_method(this.key()?, field, args);
            }
            if class == "Temporal.Duration"
                && matches!(
                    field,
                    "add"
                        | "subtract"
                        | "abs"
                        | "negated"
                        | "round"
                        | "with"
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
            "Temporal.PlainMonthDay" | "Temporal.PlainYearMonth" => {
                let mut integer = |index| -> Js<i32> {
                    let n = self.primitive(arg(args, index), "number")?.number()?;
                    if !n.is_finite() {
                        return Err(range());
                    }
                    Ok(n as i32)
                };
                let a = integer(0)?;
                let b = integer(1)?;
                let cal = calendar(arg(args, 2))?;
                let reference = if arg(args, 3) == V::Undefined {
                    None
                } else {
                    Some(integer(3)?)
                };
                let byte = |v| u8::try_from(v).map_err(|_| range());
                if id == "Temporal.PlainMonthDay" {
                    let value = temporal_rs::PlainMonthDay::new_with_overflow(
                        byte(a)?,
                        byte(b)?,
                        cal,
                        temporal_rs::options::Overflow::Reject,
                        reference,
                    )
                    .map_err(fields::temporal_error)?;
                    ObjectKind::PlainMonthDay(Rc::new(value))
                } else {
                    let value = temporal_rs::PlainYearMonth::try_new(
                        a,
                        byte(b)?,
                        reference.map(byte).transpose()?,
                        cal,
                    )
                    .map_err(fields::temporal_error)?;
                    ObjectKind::PlainYearMonth(Rc::new(value))
                }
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
            "Temporal.PlainDate" | "Temporal.PlainTime" | "Temporal.PlainDateTime" => {
                let mut parts = [0i32; 9];
                let start = if id == "Temporal.PlainTime" { 3 } else { 0 };
                for (i, slot) in parts
                    .iter_mut()
                    .enumerate()
                    .take(if id == "Temporal.PlainDate" { 3 } else { 9 })
                    .skip(start)
                {
                    let v = arg(args, i - start);
                    if i < 3 || v != V::Undefined {
                        let n = self.primitive(v, "number")?.number()?;
                        if !n.is_finite() {
                            return Err(range());
                        }
                        *slot = n as i32;
                    }
                }
                let [year, month, day, h, m, s, ms, us, ns] = parts;
                let byte = |n| u8::try_from(n).map_err(|_| range());
                let short = |n| u16::try_from(n).map_err(|_| range());
                if id == "Temporal.PlainDate" {
                    let cal = calendar(arg(args, 3))?;
                    let value = PlainDate::try_new(year, byte(month)?, byte(day)?, cal)
                        .map_err(|_| range())?;
                    ObjectKind::PlainDate(Rc::new(value))
                } else if start == 3 {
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

    pub(super) fn temporal_field(&mut self, class: &str, field: &str, k: Key) -> Js<V> {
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
            ($v:expr,$fallback:expr) => {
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
                    _ => $fallback,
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
            ("Temporal.PlainMonthDay", ObjectKind::PlainMonthDay(v)) => match field {
                "calendarId" => return Ok(V::text(v.calendar().identifier())),
                "monthCode" => return Ok(V::text(v.month_code().as_str())),
                "day" => v.day() as f64,
                _ => return Err(Fault::Internal),
            },
            ("Temporal.PlainYearMonth", ObjectKind::PlainYearMonth(v)) => match field {
                "calendarId" => return Ok(V::text(v.calendar().identifier())),
                "monthCode" => return Ok(V::text(v.month_code().as_str())),
                "year" => v.year() as f64,
                "month" => v.month() as f64,
                "era" => return Ok(v.era().map_or(V::Undefined, |e| V::text(e.as_str()))),
                "eraYear" => return Ok(v.era_year().map_or(V::Undefined, |e| V::Number(e as f64))),
                "daysInMonth" => v.days_in_month() as f64,
                "daysInYear" => v.days_in_year() as f64,
                "monthsInYear" => v.months_in_year() as f64,
                "inLeapYear" => return Ok(V::Bool(v.in_leap_year())),
                _ => return Err(Fault::Internal),
            },
            ("Temporal.PlainDate", ObjectKind::PlainDate(v)) => {
                date!(v, return Err(Fault::Internal))
            }
            ("Temporal.PlainTime", ObjectKind::PlainTime(v)) => clock!(v),
            ("Temporal.PlainDateTime", ObjectKind::PlainDateTime(v)) => date!(v, clock!(v)),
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
                _ => date!(v, clock!(v)),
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
                let text = relative.display();
                validate_calendar(&text)?;
                RelativeTo::try_from_str_with_provider(&text, &zone::provider())
                    .map(Some)
                    .map_err(|_| range())
            }
            V::Object(k) => match &self.object(k)?.kind {
                ObjectKind::ZonedDateTime(z) => Ok(Some(RelativeTo::ZonedDateTime((**z).clone()))),
                ObjectKind::PlainDate(d) => Ok(Some(RelativeTo::PlainDate((**d).clone()))),
                ObjectKind::PlainDateTime(t) => Ok(Some(RelativeTo::PlainDate(t.to_plain_date()))),
                _ => self.relative_bag(k).map(Some),
            },
            _ => Err(wrong_type()),
        }
    }
    fn duration_method(&mut self, value: Duration, field: &str, input: V) -> Js<V> {
        let next = match field {
            "with" => duration(self.update_duration(input.key()?, Self::stored_duration(&value))?)?,
            "round" => {
                let mut options = RoundingOptions::default();
                // The Rust default sets Auto. JS distinguishes it from an absent unit.
                options.largest_unit = None;
                let mut relative = None;
                let smallest = if matches!(input, V::String(_)) {
                    input
                } else {
                    let k = input.key()?;
                    let largest = self.get(k, "largestUnit")?;
                    if largest != V::Undefined {
                        options.largest_unit = Some(
                            self.text_value(largest)?
                                .display()
                                .parse()
                                .map_err(|_| range())?,
                        );
                    }
                    relative = self.duration_relative(input)?;
                    let step = self.get(k, "roundingIncrement")?;
                    if step != V::Undefined {
                        let number = self.primitive(step, "number")?.number()?;
                        options.increment =
                            Some(RoundingIncrement::try_from(number).map_err(|_| range())?);
                    }
                    options.rounding_mode = self.instant_mode(k)?;
                    self.get(k, "smallestUnit")?
                };
                if smallest != V::Undefined {
                    let unit = self
                        .text_value(smallest)?
                        .display()
                        .parse()
                        .map_err(|_| range())?;
                    if unit == Unit::Auto {
                        return Err(range());
                    }
                    options.smallest_unit = Some(unit);
                }
                value
                    .round_with_provider(options, relative, &zone::provider())
                    .map_err(|_| range())?
            }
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

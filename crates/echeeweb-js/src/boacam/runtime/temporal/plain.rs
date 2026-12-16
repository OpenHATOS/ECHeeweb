//! Plain date operations use the receiver calendar and return fresh objects.
use super::fields::temporal_error;
use super::types::wrong_type;
use super::*;
use temporal_rs::{PlainTime, options::DisplayCalendar, partial::PartialTime};

impl Runtime {
    fn optional_clock(&mut self, value: V) -> Js<Option<PlainTime>> {
        if value == V::Undefined {
            return Ok(None);
        }
        self.clock_argument(value, V::Undefined).map(Some)
    }
    pub(super) fn clock_argument(&mut self, value: V, options: V) -> Js<PlainTime> {
        let time = match value {
            V::Undefined => return Err(wrong_type()),
            V::String(_) => {
                let text = value.display();
                validate_annotation(&text)?;
                super::conversions::parse_clock(&text)?
            }
            V::Object(k) => match &self.object(k)?.kind {
                ObjectKind::PlainTime(v) => **v,
                ObjectKind::PlainDateTime(v) => v.to_plain_time(),
                ObjectKind::ZonedDateTime(v) => v.to_plain_time(),
                _ => {
                    let mut t = PartialTime::new();
                    let byte = |n: i32| n.clamp(0, 255) as u8;
                    let short = |n: i32| n.clamp(0, 65535) as u16;
                    t.hour = self.bag_number(k, "hour")?.map(byte);
                    t.microsecond = self.bag_number(k, "microsecond")?.map(short);
                    t.millisecond = self.bag_number(k, "millisecond")?.map(short);
                    t.minute = self.bag_number(k, "minute")?.map(byte);
                    t.nanosecond = self.bag_number(k, "nanosecond")?.map(short);
                    t.second = self.bag_number(k, "second")?.map(byte);
                    return PlainTime::from_partial(t, self.overflow_option(options)?)
                        .map_err(temporal_error);
                }
            },
            _ => return Err(wrong_type()),
        };
        self.overflow_option(options)?;
        Ok(time)
    }
    pub(super) fn calendar_display(&mut self, options: V) -> Js<DisplayCalendar> {
        if options != V::Undefined {
            let name = self.get(options.key()?, "calendarName")?;
            if name != V::Undefined {
                return self
                    .text_value(name)?
                    .display()
                    .parse()
                    .map_err(temporal_error);
            }
        }
        Ok(DisplayCalendar::Auto)
    }
    pub(super) fn plain_date_method(&mut self, k: Key, field: &str, args: &[V]) -> Js<V> {
        let ObjectKind::PlainDate(date) = &self.object(k)?.kind else {
            return Err(wrong_type());
        };
        let date = Rc::clone(date);
        let first = arg(args, 0);
        let result = match field {
            "valueOf" => return Err(wrong_type()),
            "toString" | "toJSON" => {
                let display = if field == "toJSON" {
                    DisplayCalendar::Auto
                } else {
                    self.calendar_display(first)?
                };
                let text = date.to_ixdtf_string(display);
                self.charge_text(text.len())?;
                return Ok(V::text(&text));
            }
            "equals" | "since" | "until" => {
                let other = self.plain_date_argument(first, V::Undefined)?;
                if field == "equals" {
                    return Ok(V::Bool(*date == other));
                }
                let options = self.temporal_difference_options(arg(args, 1))?;
                let duration = if field == "since" {
                    date.since(&other, options)
                } else {
                    date.until(&other, options)
                }
                .map_err(temporal_error)?;
                return self.temporal_object(
                    "Temporal.Duration",
                    None,
                    ObjectKind::Duration(Rc::new(duration)),
                );
            }
            "add" | "subtract" => {
                let value = self.duration_argument(first)?;
                let overflow = self.overflow_option(arg(args, 1))?;
                if field == "add" {
                    date.add(&value, overflow)
                } else {
                    date.subtract(&value, overflow)
                }
                .map_err(temporal_error)?
            }
            "withCalendar" => date.with_calendar(self.calendar_argument(first)?),
            "with" => {
                let patch = self.date_fields(
                    first.key()?,
                    fields::DateFields::Date,
                    Some(date.calendar().clone()),
                )?;
                let overflow = self.overflow_option(arg(args, 1))?;
                date.with(patch.fields.calendar_fields, overflow)
                    .map_err(temporal_error)?
            }
            "toPlainYearMonth" => {
                let year_month = date.to_plain_year_month().map_err(temporal_error)?;
                return self.temporal_object(
                    "Temporal.PlainYearMonth",
                    None,
                    ObjectKind::PlainYearMonth(Rc::new(year_month)),
                );
            }
            "toPlainMonthDay" => {
                let month_day = date.to_plain_month_day().map_err(temporal_error)?;
                return self.temporal_object(
                    "Temporal.PlainMonthDay",
                    None,
                    ObjectKind::PlainMonthDay(Rc::new(month_day)),
                );
            }
            "toPlainDateTime" => {
                let clock = self.optional_clock(first)?;
                let datetime = date.to_plain_date_time(clock).map_err(temporal_error)?;
                return self.temporal_object(
                    "Temporal.PlainDateTime",
                    None,
                    ObjectKind::PlainDateTime(Rc::new(datetime)),
                );
            }
            "toZonedDateTime" => {
                let (zone, time) = if let V::Object(key) = first {
                    let tz = self.get(key, "timeZone")?;
                    if tz == V::Undefined {
                        (self.temporal_zone(first)?, None)
                    } else {
                        let zone = self.temporal_zone(tz)?;
                        let time = self.get(key, "plainTime")?;
                        (zone, self.optional_clock(time)?)
                    }
                } else {
                    (self.temporal_zone(first)?, None)
                };
                let zoned = date
                    .to_zoned_date_time_with_provider(zone, time, &zone::provider())
                    .map_err(temporal_error)?;
                return self.temporal_object(
                    "Temporal.ZonedDateTime",
                    None,
                    ObjectKind::ZonedDateTime(Rc::new(zoned)),
                );
            }
            _ => return self.temporal_field("Temporal.PlainDate", field, k),
        };
        self.temporal_object(
            "Temporal.PlainDate",
            None,
            ObjectKind::PlainDate(Rc::new(result)),
        )
    }
}

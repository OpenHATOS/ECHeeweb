//! Temporal conversions that preserve calendar and time zone slots.
use super::fields::{DateFields, temporal_error};
use super::types::wrong_type;
use super::*;
use temporal_rs::{
    PlainDateTime, PlainTime,
    options::{Disambiguation, DisplayTimeZone},
    partial::PartialDateTime,
};

pub(super) fn parse_clock(text: &str) -> Js<PlainTime> {
    if let Ok(time) = PlainTime::from_utf8(text.as_bytes()) {
        return Ok(time);
    }
    // The parser also flags zero month/day and long negative offsets as
    // ambiguous. Only retry compact clock forms that cannot denote a date.
    let base = text.split('[').next().unwrap_or_default();
    let numeric = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let unambiguous = match base.split_once('-') {
        Some((hm, offset)) => hm.len() == 4 && numeric(hm) && offset.len() == 4 && numeric(offset),
        None => matches!(base.len(), 4 | 6) && numeric(base) && base.ends_with("00"),
    };
    if !unambiguous {
        return Err(range());
    }
    PlainTime::from_utf8(format!("T{text}").as_bytes()).map_err(temporal_error)
}
impl Runtime {
    pub(super) fn datetime_fields(
        &mut self,
        k: Key,
        patch: Option<temporal_rs::Calendar>,
        options: V,
    ) -> Js<(PartialDateTime, Option<temporal_rs::options::Overflow>)> {
        let (bag, negative) = self.read_date_fields(k, DateFields::DateTime, patch)?;
        let overflow = self.overflow_option(options)?;
        if negative && overflow == Some(temporal_rs::options::Overflow::Reject) {
            return Err(range());
        }
        let mut partial = PartialDateTime {
            calendar: bag.calendar,
            ..Default::default()
        };
        partial.fields.calendar_fields = bag.fields.calendar_fields;
        partial.fields.time = bag.fields.time;
        Ok((partial, overflow))
    }
    pub(super) fn datetime_argument(&mut self, value: V, options: V) -> Js<PlainDateTime> {
        let result = match value {
            V::Object(k) => match &self.object(k)?.kind {
                ObjectKind::PlainDateTime(v) => (**v).clone(),
                ObjectKind::PlainDate(v) => v.to_plain_date_time(None).map_err(temporal_error)?,
                ObjectKind::ZonedDateTime(v) => v.to_plain_date_time(),
                _ => {
                    let (partial, overflow) = self.datetime_fields(k, None, options)?;
                    return PlainDateTime::from_partial(partial, overflow).map_err(temporal_error);
                }
            },
            V::String(_) => {
                let text = value.display();
                validate_annotation(&text)?;
                validate_calendar(&text)?;
                PlainDateTime::from_utf8(text.as_bytes()).map_err(temporal_error)?
            }
            _ => return Err(wrong_type()),
        };
        self.overflow_option(options)?;
        Ok(result)
    }
    pub(super) fn temporal_from(&mut self, id: &str, args: &[V]) -> Js<V> {
        let input = arg(args, 0);
        let options = arg(args, 1);
        let kind = if matches!(
            id,
            "Temporal.PlainMonthDay.from" | "Temporal.PlainYearMonth.from"
        ) {
            self.partial_date_argument(input, options, id == "Temporal.PlainMonthDay.from")?
        } else if id == "Temporal.PlainTime.from" {
            ObjectKind::PlainTime(Rc::new(self.clock_argument(input, options)?))
        } else {
            ObjectKind::PlainDateTime(Rc::new(self.datetime_argument(input, options)?))
        };
        self.temporal_object(id.trim_end_matches(".from"), None, kind)
    }
    pub(super) fn temporal_conversion(
        &mut self,
        class: &str,
        field: &str,
        k: Key,
        args: &[V],
    ) -> Js<V> {
        let first = if field == "toJSON" {
            V::Undefined
        } else {
            arg(args, 0)
        };
        let text = match (class, &self.object(k)?.kind) {
            ("Temporal.PlainYearMonth", ObjectKind::PlainYearMonth(v)) => {
                let v = v.clone();
                v.to_ixdtf_string(self.calendar_display(first)?)
            }
            ("Temporal.PlainMonthDay", ObjectKind::PlainMonthDay(v)) => {
                let v = v.clone();
                v.to_ixdtf_string(self.calendar_display(first)?)
            }
            ("Temporal.PlainDateTime", ObjectKind::PlainDateTime(v)) => {
                let v = v.clone();
                if field == "equals" {
                    return Ok(V::Bool(*v == self.datetime_argument(first, V::Undefined)?));
                }
                if field == "toZonedDateTime" {
                    let tz = self.temporal_zone(first)?;
                    let options = arg(args, 1);
                    let mut dis = Disambiguation::Compatible;
                    if options != V::Undefined {
                        let value = self.get(options.key()?, "disambiguation")?;
                        if value != V::Undefined {
                            dis = self
                                .text_value(value)?
                                .display()
                                .parse()
                                .map_err(|_| range())?;
                        }
                    }
                    let zoned = v
                        .to_zoned_date_time_with_provider(tz, dis, &zone::provider())
                        .map_err(temporal_error)?;
                    return self.temporal_object(
                        "Temporal.ZonedDateTime",
                        None,
                        ObjectKind::ZonedDateTime(Rc::new(zoned)),
                    );
                }
                let cal = self.calendar_display(first.clone())?;
                let options = self.temporal_string_options(if first == V::Undefined {
                    None
                } else {
                    Some(first.key()?)
                })?;
                v.to_ixdtf_string(options, cal).map_err(temporal_error)?
            }
            ("Temporal.ZonedDateTime", ObjectKind::ZonedDateTime(v)) => {
                let v = v.clone();
                if field == "equals" {
                    let other = self.zoned_argument(first, V::Undefined)?;
                    return Ok(V::Bool(
                        v.equals_with_provider(&other, &zone::provider())
                            .map_err(temporal_error)?,
                    ));
                }
                let cal = self.calendar_display(first.clone())?;
                let key = if first == V::Undefined {
                    None
                } else {
                    Some(first.key()?)
                };
                let (settings, offset) = self.string_settings(key, true)?;
                let mut tz = DisplayTimeZone::Auto;
                if let Some(key) = key {
                    let value = self.get(key, "timeZoneName")?;
                    if value != V::Undefined {
                        tz = self
                            .text_value(value)?
                            .display()
                            .parse()
                            .map_err(|_| range())?;
                    }
                }
                v.to_ixdtf_string_with_provider(offset, tz, cal, settings, &zone::provider())
                    .map_err(temporal_error)?
            }
            _ => return Err(wrong_type()),
        };
        self.charge_text(text.len())?;
        Ok(V::text(&text))
    }
}

impl Runtime {
    pub(super) fn partial_date_argument(
        &mut self,
        input: V,
        options: V,
        month_day: bool,
    ) -> Js<ObjectKind> {
        use temporal_rs::{
            PlainMonthDay, PlainYearMonth,
            partial::{PartialDate, PartialYearMonth},
        };
        let result = match input {
            V::Object(k) => match &self.object(k)?.kind {
                ObjectKind::PlainMonthDay(v) if month_day => ObjectKind::PlainMonthDay(v.clone()),
                ObjectKind::PlainYearMonth(v) if !month_day => {
                    ObjectKind::PlainYearMonth(v.clone())
                }
                _ => {
                    let kind = if month_day {
                        DateFields::MonthDay
                    } else {
                        DateFields::YearMonth
                    };
                    let bag = self.date_fields(k, kind, None)?;
                    let overflow = self.overflow_option(options)?;
                    let calendar = bag.calendar;
                    let calendar_fields = bag.fields.calendar_fields;
                    return if month_day {
                        let mut partial = PartialDate::new();
                        partial.calendar = calendar;
                        partial.calendar_fields = calendar_fields;
                        PlainMonthDay::from_partial(partial, overflow)
                            .map(|d| ObjectKind::PlainMonthDay(Rc::new(d)))
                            .map_err(temporal_error)
                    } else {
                        let partial = PartialYearMonth {
                            calendar,
                            calendar_fields: calendar_fields.into(),
                        };
                        PlainYearMonth::from_partial(partial, overflow)
                            .map(|d| ObjectKind::PlainYearMonth(Rc::new(d)))
                            .map_err(temporal_error)
                    };
                }
            },
            V::String(_) => {
                let text = input.display();
                validate_annotation(&text)?;
                validate_calendar(&text)?;
                if month_day {
                    ObjectKind::PlainMonthDay(Rc::new(
                        PlainMonthDay::from_utf8(text.as_bytes()).map_err(temporal_error)?,
                    ))
                } else {
                    ObjectKind::PlainYearMonth(Rc::new(
                        PlainYearMonth::from_utf8(text.as_bytes()).map_err(temporal_error)?,
                    ))
                }
            }
            _ => return Err(wrong_type()),
        };
        self.overflow_option(options)?;
        Ok(result)
    }
}

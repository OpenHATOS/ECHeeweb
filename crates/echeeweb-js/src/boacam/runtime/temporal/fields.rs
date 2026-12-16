//! Read Temporal property bags in observable order. Each conversion must
//! finish before the next property access, even for a discarded clock.
use super::types::wrong_type;
use super::*;
use temporal_rs::{
    Calendar, PlainDate, ZonedDateTime,
    options::{Disambiguation, OffsetDisambiguation, Overflow, RelativeTo},
    partial::{PartialDate, PartialZonedDateTime},
};

pub(super) fn temporal_error(e: temporal_rs::TemporalError) -> Fault {
    match e.kind() {
        temporal_rs::error::ErrorKind::Type => wrong_type(),
        _ => range(),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum DateFields {
    Date,
    DateTime,
    MonthDay,
    YearMonth,
    Zoned,
}
impl Runtime {
    fn bag_calendar(&mut self, k: Key) -> Js<Calendar> {
        let v = self.get(k, "calendar")?;
        if v == V::Undefined {
            return Ok(Calendar::ISO);
        }
        self.calendar_argument(v)
    }
    pub(super) fn calendar_argument(&mut self, v: V) -> Js<Calendar> {
        match v {
            V::String(_) => {
                let text = v.display();
                validate_calendar(&text)?;
                text.parse().map_err(temporal_error)
            }
            V::Object(o) => match &self.object(o)?.kind {
                ObjectKind::PlainMonthDay(d) => Ok(d.calendar().clone()),
                ObjectKind::PlainYearMonth(d) => Ok(d.calendar().clone()),
                ObjectKind::PlainDate(d) => Ok(d.calendar().clone()),
                ObjectKind::PlainDateTime(t) => Ok(t.calendar().clone()),
                ObjectKind::ZonedDateTime(t) => Ok(t.calendar().clone()),
                _ => Err(wrong_type()),
            },
            _ => Err(wrong_type()),
        }
    }

    pub(super) fn bag_number(&mut self, k: Key, name: &str) -> Js<Option<i32>> {
        Ok(self.bag_integer(k, name)?.map(|n| n as i32))
    }
    fn bag_integer(&mut self, k: Key, name: &str) -> Js<Option<f64>> {
        let v = self.get(k, name)?;
        if v == V::Undefined {
            return Ok(None);
        }
        let n = self.primitive(v, "number")?.number()?;
        if !n.is_finite() {
            return Err(range());
        }
        Ok(Some(n.trunc()))
    }

    pub(super) fn bag_positive(&mut self, k: Key, name: &str) -> Js<Option<u8>> {
        self.bag_number(k, name)?
            .map(|v| {
                if v <= 0 {
                    Err(range())
                } else {
                    Ok(v.min(255) as u8)
                }
            })
            .transpose()
    }

    pub(super) fn check_temporal_patch(&mut self, k: Key) -> Js<()> {
        if matches!(
            self.object(k)?.kind,
            ObjectKind::PlainDate(_)
                | ObjectKind::PlainDateTime(_)
                | ObjectKind::PlainMonthDay(_)
                | ObjectKind::PlainTime(_)
                | ObjectKind::PlainYearMonth(_)
                | ObjectKind::ZonedDateTime(_)
        ) || self.get(k, "calendar")? != V::Undefined
            || self.get(k, "timeZone")? != V::Undefined
        {
            return Err(wrong_type());
        }
        Ok(())
    }
    pub(super) fn era_fields(
        &mut self,
        k: Key,
        calendar: &Calendar,
        fields: &mut temporal_rs::fields::CalendarFields,
    ) -> Js<()> {
        if !matches!(calendar.identifier(), "iso8601" | "chinese" | "dangi") {
            let era = self.get(k, "era")?;
            if era != V::Undefined {
                fields.era = Some(
                    self.text_value(era)?
                        .display()
                        .parse()
                        .map_err(|_| range())?,
                );
            }
            fields.era_year = self.bag_number(k, "eraYear")?;
        }
        Ok(())
    }
    pub(super) fn date_fields(
        &mut self,
        k: Key,
        kind: DateFields,
        patch: Option<Calendar>,
    ) -> Js<PartialZonedDateTime> {
        self.read_date_fields(k, kind, patch)
            .map(|(fields, _)| fields)
    }
    pub(super) fn read_date_fields(
        &mut self,
        k: Key,
        kind: DateFields,
        patch: Option<Calendar>,
    ) -> Js<(PartialZonedDateTime, bool)> {
        let mut bag = PartialZonedDateTime::new();
        let partial = patch.is_some();
        bag.calendar = if let Some(calendar) = patch {
            self.check_temporal_patch(k)?;
            calendar
        } else {
            self.bag_calendar(k)?
        };
        let fields = &mut bag.fields.calendar_fields;
        if kind != DateFields::YearMonth {
            fields.day = self.bag_positive(k, "day")?;
        }
        self.era_fields(k, &bag.calendar, fields)?;
        let time = &mut bag.fields.time;
        // Options are read after the fields. Remember negative components
        // for overflow rejection while storing constrained unsigned values.
        let mut negative = false;
        let mut clock = |rt: &mut Self, name: &str| -> Js<Option<i32>> {
            let value = rt.bag_number(k, name)?;
            negative |= value.is_some_and(|n| n < 0);
            Ok(value)
        };
        let byte = |n: i32| n.clamp(0, 255) as u8;
        let short = |n: i32| n.clamp(0, 65535) as u16;
        if matches!(kind, DateFields::DateTime | DateFields::Zoned) {
            time.hour = clock(self, "hour")?.map(byte);
            time.microsecond = clock(self, "microsecond")?.map(short);
            time.millisecond = clock(self, "millisecond")?.map(short);
            time.minute = clock(self, "minute")?.map(byte);
        }
        fields.month = self.bag_positive(k, "month")?;
        let code = self.get(k, "monthCode")?;
        if code != V::Undefined {
            let code = self.primitive(code, "string")?;
            if !matches!(code, V::String(_)) {
                return Err(wrong_type());
            }
            fields.month_code = Some(code.display().parse().map_err(temporal_error)?);
        }
        if matches!(kind, DateFields::DateTime | DateFields::Zoned) {
            time.nanosecond = clock(self, "nanosecond")?.map(short);
            if kind == DateFields::Zoned {
                let offset = self.get(k, "offset")?;
                if offset != V::Undefined {
                    let offset = self.primitive(offset, "string")?;
                    if !matches!(offset, V::String(_)) {
                        return Err(wrong_type());
                    }
                    bag.fields.offset = Some(offset.display().parse().map_err(temporal_error)?);
                }
            }
            time.second = clock(self, "second")?.map(byte);
            if kind == DateFields::Zoned && !partial {
                let tz = self.get(k, "timeZone")?;
                if tz != V::Undefined {
                    bag.timezone = Some(self.temporal_zone(tz)?);
                }
            }
        }
        // ISO month-day uses the year only to resolve February 29.
        // Reduce before narrowing so large JS numbers retain their leap cycle.
        fields.year = if kind == DateFields::MonthDay && bag.calendar.is_iso() {
            self.bag_integer(k, "year")?
                .map(|year| 2000 + year.rem_euclid(400.) as i32)
        } else {
            self.bag_number(k, "year")?
        };
        if partial {
            if fields.is_empty() && time.is_empty() && bag.fields.offset.is_none() {
                return Err(wrong_type());
            }
            return Ok((bag, negative));
        }
        if (kind != DateFields::YearMonth && fields.day.is_none())
            || (fields.month.is_none() && fields.month_code.is_none())
            || (kind != DateFields::MonthDay && fields.year.is_none() && fields.era_year.is_none())
        {
            return Err(wrong_type());
        }
        Ok((bag, negative))
    }

    pub(super) fn relative_bag(&mut self, k: Key) -> Js<RelativeTo> {
        let bag = self.date_fields(k, DateFields::Zoned, None)?;
        if bag.timezone.is_some() {
            ZonedDateTime::from_partial_with_provider(bag, None, None, None, &zone::provider())
                .map(RelativeTo::ZonedDateTime)
                .map_err(temporal_error)
        } else {
            plain(bag, None).map(RelativeTo::PlainDate)
        }
    }

    pub(super) fn zoned_options(
        &mut self,
        options: V,
        mut offset: OffsetDisambiguation,
    ) -> Js<(Disambiguation, OffsetDisambiguation, Option<Overflow>)> {
        let mut disambiguation = Disambiguation::Compatible;

        if options != V::Undefined {
            let k = options.key()?;
            let mode = self.get(k, "disambiguation")?;
            if mode != V::Undefined {
                disambiguation = self
                    .text_value(mode)?
                    .display()
                    .parse()
                    .map_err(|_| range())?;
            }
            let mode = self.get(k, "offset")?;
            if mode != V::Undefined {
                offset = self
                    .text_value(mode)?
                    .display()
                    .parse()
                    .map_err(|_| range())?;
            }
        }
        Ok((disambiguation, offset, self.overflow_option(options)?))
    }
    pub(super) fn zoned_argument(&mut self, v: V, options: V) -> Js<ZonedDateTime> {
        use temporal_rs::parsed_intermediates::ParsedZonedDateTime;
        let provider = zone::provider();
        match v {
            V::Object(k) => {
                if let ObjectKind::ZonedDateTime(z) = &self.object(k)?.kind {
                    let result = (**z).clone();
                    self.zoned_options(options, OffsetDisambiguation::Reject)?;
                    return Ok(result);
                }
                let (bag, negative) = self.read_date_fields(k, DateFields::Zoned, None)?;
                if bag.timezone.is_none() {
                    return Err(wrong_type());
                }
                let (dis, offset, overflow) =
                    self.zoned_options(options, OffsetDisambiguation::Reject)?;
                if negative && overflow == Some(Overflow::Reject) {
                    return Err(range());
                }
                ZonedDateTime::from_partial_with_provider(
                    bag,
                    overflow,
                    Some(dis),
                    Some(offset),
                    &provider,
                )
                .map_err(temporal_error)
            }
            V::String(_) => {
                let text = v.display();
                validate_calendar(&text)?;
                let parsed =
                    ParsedZonedDateTime::from_utf8_with_provider(text.as_bytes(), &provider)
                        .map_err(temporal_error)?;
                let (dis, offset, _) = self.zoned_options(options, OffsetDisambiguation::Reject)?;
                ZonedDateTime::from_parsed_with_provider(parsed, dis, offset, &provider)
                    .map_err(temporal_error)
            }
            _ => Err(wrong_type()),
        }
    }

    pub(super) fn overflow_option(&mut self, options: V) -> Js<Option<Overflow>> {
        if options == V::Undefined {
            return Ok(None);
        }
        let value = self.get(options.key()?, "overflow")?;
        if value == V::Undefined {
            return Ok(None);
        }
        match self.text_value(value)?.display().as_str() {
            "reject" => Ok(Some(Overflow::Reject)),
            "constrain" => Ok(Some(Overflow::Constrain)),
            _ => Err(range()),
        }
    }

    pub(super) fn plain_date_argument(&mut self, v: V, options: V) -> Js<PlainDate> {
        let date = match v {
            V::Object(k) => match &self.object(k)?.kind {
                ObjectKind::PlainDate(d) => (**d).clone(),
                ObjectKind::PlainDateTime(t) => t.to_plain_date(),
                ObjectKind::ZonedDateTime(t) => t.to_plain_date(),
                _ => {
                    let bag = self.date_fields(k, DateFields::Date, None)?;
                    return plain(bag, self.overflow_option(options)?);
                }
            },
            V::String(_) => {
                let text = v.display();
                validate_annotation(&text)?;
                validate_calendar(&text)?;
                PlainDate::from_utf8(text.as_bytes()).map_err(temporal_error)?
            }
            _ => return Err(wrong_type()),
        };
        self.overflow_option(options)?;
        Ok(date)
    }
}
fn plain(bag: PartialZonedDateTime, overflow: Option<Overflow>) -> Js<PlainDate> {
    let mut date = PartialDate::new();
    date.calendar = bag.calendar;
    date.calendar_fields = bag.fields.calendar_fields;
    PlainDate::from_partial(date, overflow).map_err(temporal_error)
}

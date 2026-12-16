//! Read Temporal property bags in observable order. Each conversion must
//! finish before the next property access, even for a discarded clock.
use super::types::wrong_type;
use super::*;
use temporal_rs::{
    Calendar, PlainDate, ZonedDateTime,
    options::{Overflow, RelativeTo},
    partial::{PartialDate, PartialZonedDateTime},
};

pub(super) fn temporal_error(e: temporal_rs::TemporalError) -> Fault {
    match e.kind() {
        temporal_rs::error::ErrorKind::Type => wrong_type(),
        _ => range(),
    }
}

impl Runtime {
    fn bag_calendar(&mut self, k: Key) -> Js<Calendar> {
        let v = self.get(k, "calendar")?;
        match v {
            V::Undefined => Ok(Calendar::ISO),
            V::String(_) => v.display().parse().map_err(temporal_error),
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

    fn bag_number(&mut self, k: Key, name: &str) -> Js<Option<i32>> {
        let v = self.get(k, name)?;
        if v == V::Undefined {
            return Ok(None);
        }
        let n = self.primitive(v, "number")?.number()?;
        if n.is_infinite() {
            return Err(range());
        }
        Ok(Some(n as i32))
    }

    fn bag_positive(&mut self, k: Key, name: &str) -> Js<Option<u8>> {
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

    fn date_fields(&mut self, k: Key, zoned: bool) -> Js<PartialZonedDateTime> {
        let mut bag = PartialZonedDateTime::new();
        bag.calendar = self.bag_calendar(k)?;
        let fields = &mut bag.fields.calendar_fields;
        fields.day = self.bag_positive(k, "day")?;
        if !matches!(bag.calendar.identifier(), "iso8601" | "chinese" | "dangi") {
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
        let time = &mut bag.fields.time;
        let byte = |n: i32| n.clamp(0, 255) as u8;
        let short = |n: i32| n.clamp(0, 65535) as u16;
        if zoned {
            time.hour = self.bag_number(k, "hour")?.map(byte);
            time.microsecond = self.bag_number(k, "microsecond")?.map(short);
            time.millisecond = self.bag_number(k, "millisecond")?.map(short);
            time.minute = self.bag_number(k, "minute")?.map(byte);
        }
        fields.month = self.bag_positive(k, "month")?;
        let code = self.get(k, "monthCode")?;
        if code != V::Undefined {
            fields.month_code = Some(
                self.text_value(code)?
                    .display()
                    .parse()
                    .map_err(temporal_error)?,
            );
        }
        if zoned {
            time.nanosecond = self.bag_number(k, "nanosecond")?.map(short);
            let offset = self.get(k, "offset")?;
            if offset != V::Undefined {
                let offset = self.primitive(offset, "string")?;
                if !matches!(offset, V::String(_)) {
                    return Err(wrong_type());
                }
                bag.fields.offset = Some(offset.display().parse().map_err(temporal_error)?);
            }
            time.second = self.bag_number(k, "second")?.map(byte);
            let tz = self.get(k, "timeZone")?;
            if tz != V::Undefined {
                bag.timezone = Some(self.temporal_zone(tz)?);
            }
        }
        fields.year = self.bag_number(k, "year")?;
        if fields.day.is_none()
            || (fields.month.is_none() && fields.month_code.is_none())
            || (fields.year.is_none() && fields.era_year.is_none())
        {
            return Err(wrong_type());
        }
        Ok(bag)
    }

    pub(super) fn relative_bag(&mut self, k: Key) -> Js<RelativeTo> {
        let bag = self.date_fields(k, true)?;
        if bag.timezone.is_some() {
            ZonedDateTime::from_partial_with_provider(bag, None, None, None, &zone::provider())
                .map(RelativeTo::ZonedDateTime)
                .map_err(temporal_error)
        } else {
            plain(bag, None).map(RelativeTo::PlainDate)
        }
    }

    pub(super) fn zoned_argument(&mut self, v: V, options: V) -> Js<ZonedDateTime> {
        use temporal_rs::{
            options::{Disambiguation, OffsetDisambiguation},
            parsed_intermediates::ParsedZonedDateTime,
        };
        let read_options = |runtime: &mut Runtime| -> Js<_> {
            let mut disambiguation = Disambiguation::Compatible;
            let mut offset = OffsetDisambiguation::Reject;
            if options != V::Undefined {
                let k = options.key()?;
                let mode = runtime.get(k, "disambiguation")?;
                if mode != V::Undefined {
                    disambiguation = runtime
                        .text_value(mode)?
                        .display()
                        .parse()
                        .map_err(|_| range())?;
                }
                let mode = runtime.get(k, "offset")?;
                if mode != V::Undefined {
                    offset = runtime
                        .text_value(mode)?
                        .display()
                        .parse()
                        .map_err(|_| range())?;
                }
            }
            Ok((
                disambiguation,
                offset,
                runtime.overflow_option(options.clone())?,
            ))
        };
        let provider = zone::provider();
        match v {
            V::Object(k) => {
                if let ObjectKind::ZonedDateTime(z) = &self.object(k)?.kind {
                    let result = (**z).clone();
                    read_options(self)?;
                    return Ok(result);
                }
                let bag = self.date_fields(k, true)?;
                if bag.timezone.is_none() {
                    return Err(wrong_type());
                }
                let (dis, offset, overflow) = read_options(self)?;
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
                let parsed =
                    ParsedZonedDateTime::from_utf8_with_provider(v.display().as_bytes(), &provider)
                        .map_err(temporal_error)?;
                let (dis, offset, _) = read_options(self)?;
                ZonedDateTime::from_parsed_with_provider(parsed, dis, offset, &provider)
                    .map_err(temporal_error)
            }
            _ => Err(wrong_type()),
        }
    }

    fn overflow_option(&mut self, options: V) -> Js<Option<Overflow>> {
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
                    let bag = self.date_fields(k, false)?;
                    return plain(bag, self.overflow_option(options)?);
                }
            },
            V::String(_) => PlainDate::from_utf8(v.display().as_bytes()).map_err(temporal_error)?,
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

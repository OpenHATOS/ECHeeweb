//! Calendar operations on local and zoned date-time values.
use super::fields::temporal_error;
use super::types::wrong_type;
use super::*;

impl Runtime {
    pub(super) fn plain_datetime_method(&mut self, k: Key, field: &str, args: &[V]) -> Js<V> {
        let ObjectKind::PlainDateTime(v) = &self.object(k)?.kind else {
            return Err(wrong_type());
        };
        let v = v.clone();
        let input = arg(args, 0);
        let result = match field {
            "valueOf" => return Err(wrong_type()),
            "withCalendar" => v.with_calendar(self.calendar_argument(input)?),
            "withPlainTime" => v
                .with_time(self.optional_clock(input)?)
                .map_err(temporal_error)?,
            "toPlainDate" => {
                return self.temporal_object(
                    "Temporal.PlainDate",
                    None,
                    ObjectKind::PlainDate(Rc::new(v.to_plain_date())),
                );
            }
            "toPlainTime" => {
                return self.temporal_object(
                    "Temporal.PlainTime",
                    None,
                    ObjectKind::PlainTime(Rc::new(v.to_plain_time())),
                );
            }
            "with" => {
                let (patch, overflow) =
                    self.datetime_fields(input.key()?, Some(v.calendar().clone()), arg(args, 1))?;
                v.with(patch.fields, overflow).map_err(temporal_error)?
            }
            "add" | "subtract" => {
                let duration = self.duration_argument(input)?;
                let overflow = self.overflow_option(arg(args, 1))?;
                if field == "add" {
                    v.add(&duration, overflow)
                } else {
                    v.subtract(&duration, overflow)
                }
                .map_err(temporal_error)?
            }
            "round" => v
                .round(self.instant_rounding(input)?)
                .map_err(temporal_error)?,
            "since" | "until" => {
                let other = self.datetime_argument(input, V::Undefined)?;
                let options = self.temporal_difference_options(arg(args, 1))?;
                let duration = if field == "since" {
                    v.since(&other, options)
                } else {
                    v.until(&other, options)
                }
                .map_err(temporal_error)?;
                return self.temporal_object(
                    "Temporal.Duration",
                    None,
                    ObjectKind::Duration(Rc::new(duration)),
                );
            }
            _ => return self.temporal_field("Temporal.PlainDateTime", field, k),
        };
        self.temporal_object(
            "Temporal.PlainDateTime",
            None,
            ObjectKind::PlainDateTime(Rc::new(result)),
        )
    }

    pub(super) fn zoned_method(&mut self, k: Key, field: &str, args: &[V]) -> Js<V> {
        let ObjectKind::ZonedDateTime(v) = &self.object(k)?.kind else {
            return Err(wrong_type());
        };
        let v = v.clone();
        let input = arg(args, 0);
        let p = zone::provider();
        let result = match field {
            "with" => {
                use temporal_rs::options::{OffsetDisambiguation, Overflow};
                let (bag, negative) = self.read_date_fields(
                    input.key()?,
                    fields::DateFields::Zoned,
                    Some(v.calendar().clone()),
                )?;
                let (dis, offset, overflow) =
                    self.zoned_options(arg(args, 1), OffsetDisambiguation::Prefer)?;
                if negative && overflow == Some(Overflow::Reject) {
                    return Err(range());
                }
                v.with_with_provider(bag.fields, Some(dis), Some(offset), overflow, &p)
                    .map_err(temporal_error)?
            }
            "getTimeZoneTransition" => {
                use timezone_provider::provider::TransitionDirection;
                let direction = match input {
                    V::String(_) => input,
                    V::Object(key) => self.get(key, "direction")?,
                    _ => return Err(wrong_type()),
                };
                let direction = match self.text_value(direction)?.display().as_str() {
                    "next" => TransitionDirection::Next,
                    "previous" => TransitionDirection::Previous,
                    _ => return Err(range()),
                };
                let Some(transition) = v
                    .get_time_zone_transition_with_provider(direction, &p)
                    .map_err(temporal_error)?
                else {
                    return Ok(V::Null);
                };
                transition
            }
            "valueOf" => return Err(wrong_type()),
            "withCalendar" => v.with_calendar(self.calendar_argument(input)?),
            "withTimeZone" => v
                .with_time_zone_with_provider(self.temporal_zone(input)?, &p)
                .map_err(temporal_error)?,
            "startOfDay" => v.start_of_day_with_provider(&p).map_err(temporal_error)?,
            "hoursInDay" => {
                return Ok(V::Number(
                    v.hours_in_day_with_provider(&p).map_err(temporal_error)?,
                ));
            }
            "withPlainTime" => v
                .with_plain_time_and_provider(self.optional_clock(input)?, &p)
                .map_err(temporal_error)?,
            "toPlainDateTime" => {
                return self.temporal_object(
                    "Temporal.PlainDateTime",
                    None,
                    ObjectKind::PlainDateTime(Rc::new(v.to_plain_date_time())),
                );
            }
            "toPlainDate" => {
                return self.temporal_object(
                    "Temporal.PlainDate",
                    None,
                    ObjectKind::PlainDate(Rc::new(v.to_plain_date())),
                );
            }
            "toPlainTime" => {
                return self.temporal_object(
                    "Temporal.PlainTime",
                    None,
                    ObjectKind::PlainTime(Rc::new(v.to_plain_time())),
                );
            }
            "add" | "subtract" => {
                let duration = self.duration_argument(input)?;
                let overflow = self.overflow_option(arg(args, 1))?;
                if field == "add" {
                    v.add_with_provider(&duration, overflow, &p)
                } else {
                    v.subtract_with_provider(&duration, overflow, &p)
                }
                .map_err(temporal_error)?
            }
            "round" => v
                .round_with_provider(self.instant_rounding(input)?, &p)
                .map_err(temporal_error)?,
            "since" | "until" => {
                let other = self.zoned_argument(input, V::Undefined)?;
                let options = self.temporal_difference_options(arg(args, 1))?;
                let duration = if field == "since" {
                    v.since_with_provider(&other, options, &p)
                } else {
                    v.until_with_provider(&other, options, &p)
                }
                .map_err(temporal_error)?;
                return self.temporal_object(
                    "Temporal.Duration",
                    None,
                    ObjectKind::Duration(Rc::new(duration)),
                );
            }
            _ => return self.temporal_field("Temporal.ZonedDateTime", field, k),
        };
        self.temporal_object(
            "Temporal.ZonedDateTime",
            None,
            ObjectKind::ZonedDateTime(Rc::new(result)),
        )
    }
}

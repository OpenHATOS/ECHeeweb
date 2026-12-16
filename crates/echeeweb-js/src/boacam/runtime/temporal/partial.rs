//! Year-month and month-day objects keep their ISO reference fields.
use super::fields::{DateFields, temporal_error};
use super::types::wrong_type;
use super::*;
use temporal_rs::{PlainYearMonth, fields::CalendarFields};

impl Runtime {
    pub(super) fn year_month_argument(&mut self, value: V) -> Js<Rc<PlainYearMonth>> {
        let ObjectKind::PlainYearMonth(v) =
            self.partial_date_argument(value, V::Undefined, false)?
        else {
            return Err(Fault::Internal);
        };
        Ok(v)
    }
    pub(super) fn partial_date_method(
        &mut self,
        class: &str,
        field: &str,
        k: Key,
        args: &[V],
    ) -> Js<V> {
        let input = arg(args, 0);
        let result = match (class, &self.object(k)?.kind) {
            ("Temporal.PlainYearMonth", ObjectKind::PlainYearMonth(value)) => {
                let v = value.clone();
                let next = match field {
                    "valueOf" => return Err(wrong_type()),
                    "toPlainDate" => {
                        let mut day = CalendarFields::new();
                        day.day = self.bag_positive(input.key()?, "day")?;
                        let d = v.to_plain_date(Some(day)).map_err(temporal_error)?;
                        return self.temporal_object(
                            "Temporal.PlainDate",
                            None,
                            ObjectKind::PlainDate(Rc::new(d)),
                        );
                    }
                    "with" => {
                        let patch = self.date_fields(
                            input.key()?,
                            DateFields::YearMonth,
                            Some(v.calendar().clone()),
                        )?;
                        v.with(
                            patch.fields.calendar_fields.into(),
                            self.overflow_option(arg(args, 1))?,
                        )
                    }
                    "add" | "subtract" => {
                        let duration = self.duration_argument(input)?;
                        let overflow = self.overflow_option(arg(args, 1))?.unwrap_or_default();
                        if field == "add" {
                            v.add(&duration, overflow)
                        } else {
                            v.subtract(&duration, overflow)
                        }
                    }
                    "equals" | "since" | "until" => {
                        let other = self.year_month_argument(input)?;
                        if field == "equals" {
                            return Ok(V::Bool(v == other));
                        }
                        let settings = self.temporal_difference_options(arg(args, 1))?;
                        let d = if field == "since" {
                            v.since(&other, settings)
                        } else {
                            v.until(&other, settings)
                        }
                        .map_err(temporal_error)?;
                        return self.temporal_object(
                            "Temporal.Duration",
                            None,
                            ObjectKind::Duration(Rc::new(d)),
                        );
                    }
                    _ => return self.temporal_field(class, field, k),
                }
                .map_err(temporal_error)?;
                ObjectKind::PlainYearMonth(Rc::new(next))
            }
            ("Temporal.PlainMonthDay", ObjectKind::PlainMonthDay(value)) => {
                let v = value.clone();
                match field {
                    "valueOf" => return Err(wrong_type()),
                    "equals" => {
                        let ObjectKind::PlainMonthDay(other) =
                            self.partial_date_argument(input, V::Undefined, true)?
                        else {
                            return Err(Fault::Internal);
                        };
                        return Ok(V::Bool(v == other));
                    }
                    "toPlainDate" => {
                        let key = input.key()?;
                        let mut year = CalendarFields::new();
                        self.era_fields(key, v.calendar(), &mut year)?;
                        year.year = self.bag_number(key, "year")?;
                        let d = v.to_plain_date(Some(year)).map_err(temporal_error)?;
                        return self.temporal_object(
                            "Temporal.PlainDate",
                            None,
                            ObjectKind::PlainDate(Rc::new(d)),
                        );
                    }
                    "with" => {
                        let patch = self.date_fields(
                            input.key()?,
                            DateFields::MonthDay,
                            Some(v.calendar().clone()),
                        )?;
                        let d = v
                            .with(
                                patch.fields.calendar_fields,
                                self.overflow_option(arg(args, 1))?,
                            )
                            .map_err(temporal_error)?;
                        ObjectKind::PlainMonthDay(Rc::new(d))
                    }
                    _ => return self.temporal_field(class, field, k),
                }
            }
            _ => return Err(wrong_type()),
        };
        self.temporal_object(class, None, result)
    }
}

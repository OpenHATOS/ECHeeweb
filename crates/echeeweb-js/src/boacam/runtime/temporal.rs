//! Temporal exact times. The runtime owns JavaScript conversions, prototypes
//! and errors. temporal_rs performs calendar arithmetic without a system clock.
use super::*;
use builtin::arg;
use temporal_rs::{
    Instant, TimeZone,
    options::DifferenceSettings,
    options::{RoundingIncrement, RoundingMode, RoundingOptions, ToStringRoundingOptions, Unit},
    parsers::Precision,
};
mod conversions;
mod datetime;
mod fields;
mod partial;
mod plain;
mod types;
pub(super) mod zone;

fn range() -> Fault {
    Fault::Native(NativeError::Range, "Invalid Temporal value")
}
fn incompatible() -> Fault {
    Fault::Native(NativeError::Type, "Expected Temporal.Instant")
}
impl Runtime {
    fn instant_argument(&mut self, input: V) -> Js<Instant> {
        if let V::Object(k) = input
            && let ObjectKind::Instant(value) = &self.object(k)?.kind
        {
            return Ok(*value);
        }
        if let V::Object(k) = input
            && let ObjectKind::ZonedDateTime(value) = &self.object(k)?.kind
        {
            return Ok(value.to_instant());
        }
        let text = self.primitive(input, "string")?;
        if !matches!(text, V::String(_)) {
            return Err(incompatible());
        }
        let text = text.display();
        validate_annotation(&text)?;
        Instant::from_utf8(text.as_bytes()).map_err(|_| range())
    }

    pub(super) fn temporal_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        target: Option<Key>,
    ) -> Js<V> {
        if let Some(method) = id.strip_prefix("Temporal.Now.") {
            return self.temporal_now(method, arg(args, 0));
        }
        if id.starts_with("Temporal.") && !id.starts_with("Temporal.Instant") {
            return self.temporal_type(id, this, args, target);
        }
        let first = arg(args, 0);
        let instant = match id {
            "Date.prototype.toTemporalInstant" => {
                let ObjectKind::Date(time) = self.object(this.key()?)?.kind else {
                    return Err(Fault::Native(NativeError::Type, "Expected Date"));
                };
                if !time.is_finite() {
                    return Err(range());
                }
                Instant::from_epoch_milliseconds(time as i64).map_err(|_| range())?
            }
            "Temporal.Instant" if target.is_none() => {
                return Err(Fault::Native(
                    NativeError::Type,
                    "Temporal.Instant requires new",
                ));
            }
            "Temporal.Instant" | "Temporal.Instant.fromEpochNanoseconds" => {
                let big = self.primitive(first, "number")?.to_big(false)?;
                let ns = i128::try_from(&big).map_err(|_| range())?;
                Instant::try_new(ns).map_err(|_| range())?
            }
            "Temporal.Instant.fromEpochMilliseconds" => {
                let ms = self.primitive(first, "number")?.number()?;
                if ms.fract() != 0. {
                    return Err(range());
                }
                Instant::from_epoch_milliseconds(ms as i64).map_err(|_| range())?
            }
            "Temporal.Instant.prototype.add" | "Temporal.Instant.prototype.subtract" => {
                let ObjectKind::Instant(value) = self.object(this.key()?)?.kind else {
                    return Err(incompatible());
                };
                let duration = self.duration_argument(first)?;
                if id.ends_with("add") {
                    value.add(&duration)
                } else {
                    value.subtract(&duration)
                }
                .map_err(|_| range())?
            }
            "Temporal.Instant.prototype.since" | "Temporal.Instant.prototype.until" => {
                let ObjectKind::Instant(value) = self.object(this.key()?)?.kind else {
                    return Err(incompatible());
                };
                let other = self.instant_argument(first)?;
                let options = self.temporal_difference_options(arg(args, 1))?;
                let duration = if id.ends_with("since") {
                    value.since(&other, options)
                } else {
                    value.until(&other, options)
                }
                .map_err(|_| range())?;
                return self.temporal_object(
                    "Temporal.Duration",
                    None,
                    ObjectKind::Duration(Rc::new(duration)),
                );
            }
            "Temporal.Instant.prototype.round" => {
                let ObjectKind::Instant(value) = self.object(this.key()?)?.kind else {
                    return Err(incompatible());
                };
                let options = self.instant_rounding(first)?;
                value.round(options).map_err(|_| range())?
            }
            "Temporal.Instant.prototype.toString" | "Temporal.Instant.prototype.toJSON" => {
                let ObjectKind::Instant(value) = self.object(this.key()?)?.kind else {
                    return Err(incompatible());
                };
                let options = if id.ends_with("toJSON") {
                    V::Undefined
                } else {
                    first
                };
                return self.instant_string(value, options);
            }
            "Temporal.Instant.prototype.toZonedDateTimeISO" => {
                let ObjectKind::Instant(value) = self.object(this.key()?)?.kind else {
                    return Err(incompatible());
                };
                let zone = self.temporal_zone(first)?;
                let zdt = value
                    .to_zoned_date_time_iso_with_provider(zone, &zone::provider())
                    .map_err(|_| range())?;
                return self.temporal_object(
                    "Temporal.ZonedDateTime",
                    None,
                    ObjectKind::ZonedDateTime(Rc::new(zdt)),
                );
            }
            "Temporal.Instant.from" => self.instant_argument(first)?,
            "Temporal.Instant.compare" => {
                let a = self.instant_argument(first)?;
                let b = self.instant_argument(arg(args, 1))?;
                return Ok(V::Number((a.as_i128() - b.as_i128()).signum() as f64));
            }
            _ => {
                let ObjectKind::Instant(value) = &self.object(this.key()?)?.kind else {
                    return Err(incompatible());
                };
                let ns = value.as_i128();
                return match id {
                    "Temporal.Instant.prototype.epochNanoseconds" => Ok(V::big(ns.into())),
                    "Temporal.Instant.prototype.epochMilliseconds" => {
                        Ok(V::Number(value.epoch_milliseconds() as f64))
                    }
                    "Temporal.Instant.prototype.equals" => {
                        Ok(V::Bool(ns == self.instant_argument(first)?.as_i128()))
                    }
                    "Temporal.Instant.prototype.valueOf" => Err(Fault::Native(
                        NativeError::Type,
                        "Temporal.Instant has no numeric primitive",
                    )),
                    _ => Err(Fault::Internal),
                };
            }
        };
        let proto = if let Some(key) = target
            && let V::Object(proto) = self.get(key, "prototype")?
        {
            proto
        } else {
            self.intrinsic("Temporal.Instant.prototype")?
        };
        self.alloc(Cell::Object(JsObject::new(
            Some(proto),
            ObjectKind::Instant(instant),
        )))
        .map(V::Object)
    }
}

impl Runtime {
    fn instant_mode(&mut self, k: Key) -> Js<Option<RoundingMode>> {
        let mode = self.get(k, "roundingMode")?;
        if mode == V::Undefined {
            return Ok(None);
        }
        self.text_value(mode)?
            .display()
            .parse()
            .map(Some)
            .map_err(|_| range())
    }
    fn temporal_difference_options(&mut self, input: V) -> Js<DifferenceSettings> {
        let mut options = DifferenceSettings::default();
        if input == V::Undefined {
            return Ok(options);
        }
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
        let step = self.get(k, "roundingIncrement")?;
        if step != V::Undefined {
            let number = self.primitive(step, "number")?.number()?;
            options.increment = Some(RoundingIncrement::try_from(number).map_err(|_| range())?);
        }
        options.rounding_mode = self.instant_mode(k)?;
        let smallest = self.get(k, "smallestUnit")?;
        if smallest != V::Undefined {
            options.smallest_unit = Some(
                self.text_value(smallest)?
                    .display()
                    .parse()
                    .map_err(|_| range())?,
            );
        }
        Ok(options)
    }
    fn instant_rounding(&mut self, input: V) -> Js<RoundingOptions> {
        let mut options = RoundingOptions::default();
        let unit = if matches!(input, V::String(_)) {
            input
        } else {
            let k = input.key()?;
            let step = self.get(k, "roundingIncrement")?;
            if step != V::Undefined {
                let number = self.primitive(step, "number")?.number()?;
                options.increment = Some(RoundingIncrement::try_from(number).map_err(|_| range())?);
            }
            options.rounding_mode = self.instant_mode(k)?;
            self.get(k, "smallestUnit")?
        };
        if unit == V::Undefined {
            return Err(Fault::Native(NativeError::Range, "Missing smallestUnit"));
        }
        options.smallest_unit = Some(
            self.text_value(unit)?
                .display()
                .parse::<Unit>()
                .map_err(|_| range())?,
        );
        Ok(options)
    }
    fn temporal_string_options(&mut self, options: Option<Key>) -> Js<ToStringRoundingOptions> {
        self.string_settings(options, false)
            .map(|(settings, _)| settings)
    }
    fn string_settings(
        &mut self,
        options: Option<Key>,
        zoned: bool,
    ) -> Js<(ToStringRoundingOptions, temporal_rs::options::DisplayOffset)> {
        let mut offset = temporal_rs::options::DisplayOffset::Auto;
        let mut settings = ToStringRoundingOptions::default();
        if let Some(k) = options {
            settings.precision = match self.get(k, "fractionalSecondDigits")? {
                V::Undefined => Precision::Auto,
                V::Number(n) if (0.0..10.0).contains(&n) => Precision::Digit(n as u8),
                v if self.text_value(v.clone())? == V::text("auto") => Precision::Auto,
                _ => return Err(range()),
            };
            if zoned {
                let v = self.get(k, "offset")?;
                if v != V::Undefined {
                    offset = self.text_value(v)?.display().parse().map_err(|_| range())?;
                }
            }
            settings.rounding_mode = self.instant_mode(k)?;
            let unit = self.get(k, "smallestUnit")?;
            if unit != V::Undefined {
                settings.smallest_unit = Some(
                    self.text_value(unit)?
                        .display()
                        .parse()
                        .map_err(|_| range())?,
                );
            }
        }
        Ok((settings, offset))
    }
    fn instant_string(&mut self, value: Instant, options: V) -> Js<V> {
        let provider = zone::provider();
        let key = if options == V::Undefined {
            None
        } else {
            Some(options.key()?)
        };
        let settings = self.temporal_string_options(key)?;
        let mut zone = None;
        if let Some(k) = key {
            let tz = self.get(k, "timeZone")?;
            if tz != V::Undefined {
                zone = Some(self.temporal_zone(tz)?);
            }
        }
        let text = value
            .to_ixdtf_string_with_provider(zone, settings, &provider)
            .map_err(|_| range())?;
        self.charge_text(text.len())?;
        Ok(V::text(&text))
    }
}

fn validate_annotation(text: &str) -> Js<()> {
    // A time zone name component cannot start with a digit. Numeric
    // offsets start with a sign and annotations with "=" are key/value pairs.
    if let Some((_, rest)) = text.split_once('[')
        && let Some((annotation, _)) = rest.split_once(']')
        && !annotation.contains('=')
        && annotation
            .trim_start_matches('!')
            .split('/')
            .any(|s| s.as_bytes().first().is_some_and(u8::is_ascii_digit))
    {
        return Err(range());
    }
    Ok(())
}

// Intl permits an implementation-defined fallback for the generic Hijri
// identifier. Temporal requires an explicit calendar algorithm.
fn validate_calendar(text: &str) -> Js<()> {
    let first = text.split('[').skip(1).find_map(|part| {
        part.strip_prefix('!')
            .unwrap_or(part)
            .strip_prefix("u-ca=")?
            .split_once(']')
            .map(|(value, _)| value)
    });
    if first.unwrap_or(text).eq_ignore_ascii_case("islamic") {
        return Err(range());
    }
    Ok(())
}

impl Runtime {
    // Keep the clock resolution and default time zone identical to Date.
    fn temporal_now(&mut self, method: &str, input: V) -> Js<V> {
        if method == "timeZoneId" {
            return Ok(V::text("UTC"));
        }
        let read_clock =
            || Instant::from_epoch_milliseconds(date::now() as i64).map_err(|_| range());
        if method == "instant" {
            return self.temporal_object(
                "Temporal.Instant",
                None,
                ObjectKind::Instant(read_clock()?),
            );
        }
        let timezone = self.temporal_zone(if input == V::Undefined {
            V::text("UTC")
        } else {
            input
        })?;
        let zoned = read_clock()?
            .to_zoned_date_time_iso_with_provider(timezone, &zone::provider())
            .map_err(fields::temporal_error)?;
        let (class, kind) = match method {
            "plainDateTimeISO" => (
                "Temporal.PlainDateTime",
                ObjectKind::PlainDateTime(Rc::new(zoned.to_plain_date_time())),
            ),
            "plainDateISO" => (
                "Temporal.PlainDate",
                ObjectKind::PlainDate(Rc::new(zoned.to_plain_date())),
            ),
            "plainTimeISO" => (
                "Temporal.PlainTime",
                ObjectKind::PlainTime(Rc::new(zoned.to_plain_time())),
            ),
            "zonedDateTimeISO" => (
                "Temporal.ZonedDateTime",
                ObjectKind::ZonedDateTime(Rc::new(zoned)),
            ),
            _ => return Err(Fault::Internal),
        };
        self.temporal_object(class, None, kind)
    }
}

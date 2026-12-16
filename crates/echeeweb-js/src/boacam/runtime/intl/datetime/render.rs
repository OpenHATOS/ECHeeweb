use super::*;
use icu_calendar::{Date, Iso};
use icu_datetime::{DateTimeFormatter, fieldbag::DateTimeFieldBag, range::DateRangeFormatter};
use icu_time::{
    DateTime, Time, TimeZoneInfo, ZonedDateTime,
    zone::{IanaParser, UtcOffset, models},
};
use std::fmt;
use writeable::{Part, PartsWrite, Writeable};

type Instant = ZonedDateTime<Iso, TimeZoneInfo<models::AtTime>>;
#[derive(Debug, PartialEq)]
pub(super) struct Piece {
    kind: &'static str,
    value: String,
    source: &'static str,
}
struct Sink {
    kind: &'static str,
    source: &'static str,
    pieces: Vec<Piece>,
}
impl fmt::Write for Sink {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        if s.is_empty() {
            return Ok(());
        }
        if let Some(p) = self.pieces.last_mut()
            && p.kind == self.kind
            && p.source == self.source
        {
            p.value.push_str(s);
        } else {
            self.pieces.push(Piece {
                kind: self.kind,
                value: s.to_owned(),
                source: self.source,
            });
        }
        Ok(())
    }
}
impl PartsWrite for Sink {
    type SubPartsWrite = Self;
    fn with_part(
        &mut self,
        part: Part,
        mut f: impl FnMut(&mut Self) -> fmt::Result,
    ) -> fmt::Result {
        let (kind, source) = (self.kind, self.source);
        match (part.category, part.value) {
            ("datetime", s @ ("startRange" | "endRange")) => self.source = s,
            ("datetime", field) => self.kind = field,
            (_, "fraction") if kind == "second" => self.kind = "fractionalSecond",
            (_, "decimal") if kind == "second" => self.kind = "literal",
            _ => {}
        }
        let result = f(self);
        self.kind = kind;
        self.source = source;
        result
    }
}

impl DateTimeFormat {
    fn input(&self, millis: i64) -> Js<Instant> {
        let offset = self.zone.offset_seconds(millis)?;
        let local = millis + i64::from(offset) * 1000;
        let [_, _, _, h, min, s, ms] = date::parts(local as f64);
        // The civil constructor limits the year to four digits. The day
        // count constructor covers the entire ECMAScript TimeClip interval.
        let epoch = Date::try_new_iso(1970, 1, 1).map_err(|_| Fault::Internal)?;
        let date = Date::from_rata_die(epoch.to_rata_die().add(local.div_euclid(86_400_000)), Iso);
        let time = Time::try_new(h as u8, min as u8, s as u8, ms as u32 * 1_000_000)
            .map_err(|_| invalid())?;
        let zone = IanaParser::new()
            .parse(self.zone.name())
            .with_offset(UtcOffset::try_from_seconds(offset).ok())
            .at_date_time(DateTime { date, time });
        Ok(ZonedDateTime { date, time, zone })
    }

    fn skeleton(&self) -> String {
        let mut s = String::new();
        if let Some(style) = self.date_style.as_deref() {
            s.push_str(match style {
                "full" => "yMMMMEEEEd",
                "long" => "yMMMMd",
                "medium" => "yMMMd",
                _ => "yyMd",
            });
        }
        if let Some(style) = self.time_style.as_deref() {
            s.push_str(match style {
                "full" => "Hmszzzz",
                "long" => "Hmsz",
                "medium" => "Hms",
                _ => "Hm",
            });
        }
        for (name, symbol) in [
            ("era", 'G'),
            ("year", 'y'),
            ("month", 'M'),
            ("weekday", 'E'),
            ("day", 'd'),
            ("dayPeriod", 'B'),
            ("hour", 'H'),
            ("minute", 'm'),
            ("second", 's'),
            ("fractionalSecondDigits", 'S'),
        ] {
            if let Some(style) = self.fields.get(name) {
                let len = match style.as_str() {
                    "numeric" | "1" => 1,
                    "2-digit" | "2" => 2,
                    "short" if symbol != 'M' => 1,
                    "short" | "3" => 3,
                    "long" => 4,
                    _ => 5,
                };
                s.extend(std::iter::repeat_n(symbol, len));
            }
        }
        if let Some(tz) = self.fields.get("timeZoneName") {
            s.push_str(match tz.as_str() {
                "long" => "zzzz",
                "shortOffset" => "O",
                "longOffset" => "OOOO",
                "shortGeneric" => "v",
                "longGeneric" => "vvvv",
                _ => "z",
            });
        }
        s
    }

    fn period(&self, local: i64) -> Option<&'static str> {
        let width = match self.fields.get("dayPeriod")?.as_str() {
            "long" => 0,
            "short" => 1,
            _ => 2,
        };
        let language = self.base.split('-').next()?;
        let schedule = data::day_periods(self.base).or_else(|| data::day_periods(language))?;
        let hour = local.div_euclid(3600000).rem_euclid(24) as u8;
        for &(start, end, names) in schedule {
            let applies = if start == end {
                hour == start && local.rem_euclid(3600000) == 0
            } else if start < end {
                (start..end).contains(&hour)
            } else {
                hour >= start || hour < end
            };
            if applies {
                return Some(names[width]);
            }
        }
        None
    }

    fn interval(&self, mut left: Vec<Piece>, mut right: Vec<Piece>) -> Vec<Piece> {
        let pattern = data::date_interval(self.base)
            .or_else(|| data::date_interval(self.base.split('-').next()?))
            .unwrap_or("{0} – {1}");
        let separator = pattern.trim_start_matches("{0}").trim_end_matches("{1}");
        for p in &mut left {
            p.source = "startRange";
        }
        for p in &mut right {
            p.source = "endRange";
        }
        left.push(Piece {
            kind: "literal",
            value: separator.into(),
            source: "shared",
        });
        left.extend(right);
        left
    }

    fn labels(&self) -> Option<(&'static [&'static str; 26], bool, bool)> {
        data::date_labels(self.base).or_else(|| data::date_labels(self.base.split('-').next()?))
    }

    // ICU4X currently repeats both dates for this field bag. Share the
    // common year and month only where CLDR specifies the compact pattern.
    fn compact(&self, mut left: Vec<Piece>, mut right: Vec<Piece>) -> Vec<Piece> {
        if left.len() != 5
            || right.len() != 5
            || left[4] != right[4]
            || left[0].kind != "month"
            || left[2].kind != "day"
            || left[4].kind != "year"
        {
            return self.interval(left, right);
        }
        let suffix = left.split_off(3);
        right.truncate(3);
        let mut prefix = Vec::new();
        if left[0] == right[0] {
            prefix.extend(left.drain(..2));
            right.drain(..2);
        }
        prefix.extend(self.interval(left, right));
        prefix.extend(suffix);
        prefix
    }

    fn adjust(&self, pieces: &mut Vec<Piece>, millis: i64, end: Option<i64>) -> Js<()> {
        let local_time =
            |t: i64| -> Js<i64> { Ok(t + i64::from(self.zone.offset_seconds(t)?) * 1000) };
        let start = local_time(millis)?;
        let finish = end.map(local_time).transpose()?.unwrap_or(start);
        let labels = self.labels();
        let no_hour = self.time_style.is_none() && !self.fields.contains_key("hour");
        if no_hour
            && self.date_style.is_none()
            && self.fields.keys().all(|k| {
                matches!(
                    *k,
                    "minute" | "second" | "fractionalSecondDigits" | "dayPeriod"
                )
            })
        {
            let requested = |p: &Piece| {
                self.fields.contains_key(if p.kind == "fractionalSecond" {
                    "fractionalSecondDigits"
                } else {
                    p.kind
                })
            };
            if let (Some(a), Some(b)) = (
                pieces.iter().position(requested),
                pieces.iter().rposition(requested),
            ) {
                pieces.truncate(b + 1);
                pieces.drain(..a);
            }
        }
        let digits = data::digits(&self.numbering).ok_or(Fault::Internal)?;
        let zero = digits.chars().next().ok_or(Fault::Internal)?;
        for i in 0..pieces.len() {
            let local = if pieces[i].source == "endRange" {
                finish
            } else {
                start
            };
            if pieces[i].kind == "fractionalSecond"
                && matches!(self.numbering.as_str(), "arab" | "arabext")
                && i > 0
                && pieces[i - 1].kind == "literal"
            {
                pieces[i - 1].value = "٫".into();
            }
            let p = &mut pieces[i];
            if let Some((names, short, _)) = labels {
                let weekday = (local.div_euclid(86400000) + 4).rem_euclid(7) as usize;
                let width = self.fields.get(p.kind).map(String::as_str);
                match (p.kind, width) {
                    ("weekday", Some("short")) => p.value = names[weekday].into(),
                    ("weekday", Some("narrow")) => p.value = names[7 + weekday].into(),
                    ("month", Some("narrow")) if self.calendar == "gregory" => {
                        p.value = names[14 + date::parts(local as f64)[1] as usize].into()
                    }
                    ("year", _)
                        if width == Some("2-digit")
                            || (short && self.date_style.as_deref() == Some("short")) =>
                    {
                        let count = p.value.chars().count();
                        if count > 2 {
                            p.value = p.value.chars().skip(count - 2).collect();
                        }
                    }
                    _ => {}
                }
            }
            // ICU renders a zero offset for an unnamed zone as GMT+0.
            // Use the zero form without changing localized non-GMT names.
            if p.kind == "timeZoneName"
                && matches!(self.zone, Zone::Fixed(_, 0))
                && matches!(p.value.as_str(), "GMT+0" | "GMT+00:00")
            {
                p.value = "GMT".into();
            }
            if p.kind == "dayPeriod" {
                if let Some(name) = self.period(local) {
                    p.value = name.into();
                }
                // Use a regular space before a trailing period label.
                if i > 0 && pieces[i - 1].kind == "literal" && pieces[i - 1].value.trim().is_empty()
                {
                    pieces[i - 1].value = " ".into();
                }
                continue;
            }
            if p.kind == "hour"
                && self.cycle == "h24"
                && local.div_euclid(3600000).rem_euclid(24) == 0
            {
                p.value = "24".into();
            }
            if matches!(
                p.kind,
                "hour" | "minute" | "second" | "fractionalSecond" | "year" | "day" | "month"
            ) {
                p.value = p
                    .value
                    .chars()
                    .map(|c| {
                        c.to_digit(10)
                            .and_then(|d| digits.chars().nth(d as usize))
                            .unwrap_or(c)
                    })
                    .collect();
                if self.fields.get(p.kind).is_some_and(|v| v == "2-digit")
                    && p.value.chars().count() == 1
                    && digits.contains(&p.value)
                {
                    p.value.insert(0, zero);
                }
                // ICU may pad the entire field bag when the hour is
                // two digits. Preserve independent numeric date widths.
                if (matches!(p.kind, "day" | "month")
                    || (self.fields.len() == 1 && matches!(p.kind, "second" | "minute")))
                    && self.fields.get(p.kind).is_some_and(|v| v == "numeric")
                    && p.value.starts_with(zero)
                    && p.value.chars().count() > 1
                {
                    p.value.remove(0);
                }
            }
        }
        Ok(())
    }

    pub(super) fn render(&self, millis: i64, end: Option<i64>) -> Js<Vec<Piece>> {
        let locale: icu_locale_core::Locale = format!(
            "{}-u-ca-{}-hc-{}-nu-{}",
            self.base,
            self.calendar,
            if self.cycle == "h24" {
                "h23"
            } else {
                &self.cycle
            },
            self.numbering
        )
        .parse()
        .map_err(|_| invalid())?;
        let fields = DateTimeFieldBag::try_from_skeleton(&self.skeleton())
            .map_err(|_| invalid())?
            .to_composite_field_set();
        let start = self.input(millis)?;
        let mut sink = Sink {
            kind: "literal",
            source: "shared",
            pieces: Vec::new(),
        };
        if let Some(other) = end
            && other != millis
        {
            let left = self.render(millis, None)?;
            let right = self.render(other, None)?;
            if left == right {
                return Ok(left);
            }
            if self.labels().is_some_and(|(_, _, shared)| shared)
                && self.fields.len() == 3
                && self.fields.contains_key("day")
                && self.fields.contains_key("year")
                && self.fields.get("month").is_some_and(|v| v == "short")
            {
                return Ok(self.compact(left, right));
            }
            if self.time_style.is_none()
                && !self.fields.contains_key("hour")
                && ["minute", "second", "fractionalSecondDigits", "dayPeriod"]
                    .iter()
                    .any(|k| self.fields.contains_key(k))
            {
                return Ok(self.interval(left, right));
            }
            let end = self.input(other)?;
            // ICU4X can repeat the date for a same-day interval. Keep the
            // date prefix shared and let ICU format the time interval.
            if start.date == end.date
                && let Some(index) = left.iter().position(|p| p.kind == "hour")
                && left[..index].iter().any(|p| p.kind == "day")
                && right.get(..index) == Some(&left[..index])
            {
                let mut time = self.clone();
                time.date_style = None;
                for field in ["weekday", "era", "year", "month", "day"] {
                    time.fields.remove(field);
                }
                let mut result = left;
                result.truncate(index);
                result.extend(time.render(millis, Some(other))?);
                return Ok(result);
            };
            let fmt =
                DateRangeFormatter::try_new((&locale).into(), fields).map_err(|_| invalid())?;
            fmt.format(&start, &end)
                .write_to_parts(&mut sink)
                .map_err(|_| Fault::Internal)?;
        } else {
            let fmt =
                DateTimeFormatter::try_new((&locale).into(), fields).map_err(|_| invalid())?;
            fmt.format(&start)
                .write_to_parts(&mut sink)
                .map_err(|_| Fault::Internal)?;
        }
        self.adjust(&mut sink.pieces, millis, end)?;
        Ok(sink.pieces)
    }
}

impl Runtime {
    pub(super) fn date_output(&mut self, pieces: Vec<Piece>, parts: bool, range: bool) -> Js<V> {
        self.charge_text(pieces.iter().map(|p| p.value.encode_utf16().count()).sum())?;
        if !parts {
            return Ok(V::text(
                &pieces.into_iter().map(|p| p.value).collect::<String>(),
            ));
        }
        let array = self.array()?;
        for (index, p) in pieces.into_iter().enumerate() {
            self.tick()?;
            let obj = self.plain()?;
            self.property(obj, "type".into(), V::text(p.kind))?;
            self.property(obj, "value".into(), V::text(&p.value))?;
            if range {
                self.property(obj, "source".into(), V::text(p.source))?;
            }
            self.property(array, index.to_string().into(), V::Object(obj))?;
        }
        Ok(V::Object(array))
    }
}

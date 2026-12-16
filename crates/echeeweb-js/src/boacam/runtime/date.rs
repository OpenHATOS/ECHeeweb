//! Proleptic Gregorian calendar with UTC as the experimental realm's local
//! zone. Civil arithmetic never consults the host's time zone or locale.
use super::*;
use builtin::arg;
use std::time::{SystemTime, UNIX_EPOCH};

const DAY: i64 = 86_400_000;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WEEK: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const FIELDS: [&str; 7] = [
    "FullYear",
    "Month",
    "Date",
    "Hours",
    "Minutes",
    "Seconds",
    "Milliseconds",
];
type Parts = [f64; 7];

pub(super) fn now() -> f64 {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_millis() as f64,
        Err(e) => -(e.duration().as_millis() as f64),
    }
}
pub(super) fn clip(x: f64) -> f64 {
    if x.abs() <= 8.64e15 {
        x.trunc() + 0.
    } else {
        f64::NAN
    }
}
fn jan(y: i64) -> i64 {
    let prev = y - 1;
    365 * prev + prev.div_euclid(4) - prev.div_euclid(100) + prev.div_euclid(400) - 719162
}
fn month_start(year: i64, m: usize) -> i64 {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    jan(year)
        + [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334][m]
        + i64::from(leap && m > 1)
}
fn make(parts: Parts) -> f64 {
    let [y, m, d, h, min, s, ms] = parts.map(f64::trunc);
    if !parts.iter().all(|v| v.is_finite()) {
        return f64::NAN;
    }
    let year = y + (m / 12.).floor();
    if year.abs() > 1e9 {
        return f64::NAN;
    }
    let start = month_start(year as i64, m.rem_euclid(12.) as usize);
    clip((start as f64 + d - 1.) * DAY as f64 + (h * 3600000. + min * 60000. + s * 1000. + ms))
}
pub(super) fn parts(time: f64) -> Parts {
    let t = time as i64;
    let days = t.div_euclid(DAY);
    let mut year = days.div_euclid(366) + 1970;
    let mut hi = year + 1000;
    year -= 1000;
    while hi - year > 1 {
        let mid = (year + hi).div_euclid(2);
        if jan(mid) <= days {
            year = mid
        } else {
            hi = mid
        }
    }
    let month = (1..12)
        .rev()
        .find(|&m| month_start(year, m) <= days)
        .unwrap_or(0);
    let day = days - month_start(year, month) + 1;
    let rem = t.rem_euclid(DAY);
    [
        year,
        month as i64,
        day,
        rem / 3600000,
        rem / 60000 % 60,
        rem / 1000 % 60,
        rem % 1000,
    ]
    .map(|n| n as f64)
}
fn weekday(t: f64) -> usize {
    ((t as i64).div_euclid(DAY) + 4).rem_euclid(7) as usize
}
fn display(time: f64, name: &str) -> Js<String> {
    if time.is_nan() {
        if name == "toISOString" {
            return Err(Fault::Native(NativeError::Range, "Invalid time value"));
        }
        return Ok("Invalid Date".into());
    }
    let [y, m, d, h, min, s, ms] = parts(time).map(|n| n as i64);
    let clock = format!("{h:02}:{min:02}:{s:02}");
    if name == "toISOString" {
        let year = if (0..10000).contains(&y) {
            format!("{y:04}")
        } else {
            format!("{y:+07}")
        };
        return Ok(format!("{year}-{:02}-{d:02}T{clock}.{ms:03}Z", m + 1));
    }
    let year = if y < 0 {
        format!("-{:04}", -y)
    } else {
        format!("{y:04}")
    };
    let day = WEEK[weekday(time)];
    let month = MONTHS[m as usize];
    let date = format!("{day} {month} {d:02} {year}");
    let local = format!("{clock} GMT+0000 (Coordinated Universal Time)");
    Ok(match name {
        "toUTCString" => format!("{day}, {d:02} {month} {year} {clock} GMT"),
        "toDateString" => date,
        "toTimeString" => local,
        _ => format!("{date} {local}"),
    })
}
fn digits(s: &str, width: usize) -> Option<f64> {
    if s.len() != width || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}
fn parse(text: &str) -> Option<f64> {
    if !text.is_ascii() {
        return None;
    }
    if text.contains(' ') {
        let mut fields = text.split_ascii_whitespace();
        let day = fields.next()?;
        if !WEEK.contains(&day.trim_end_matches(',')) {
            return None;
        }
        let (a, b) = (fields.next()?, fields.next()?);
        let (month, date) = if day.ends_with(',') { (b, a) } else { (a, b) };
        let m = MONTHS.iter().position(|&v| v == month)?;
        let year = fields.next()?.parse::<i64>().ok()?;
        let clock = fields.next()?;
        if !matches!(fields.next()?, "GMT" | "GMT+0000") {
            return None;
        }
        let year = if (0..10000).contains(&year) {
            format!("{year:04}")
        } else {
            format!("{year:+07}")
        };
        return parse(&format!("{year}-{:02}-{date}T{clock}Z", m + 1));
    }
    let (date, clock) = text
        .split_once('T')
        .map_or((text, None), |(d, c)| (d, Some(c)));
    let n = if date.starts_with(['+', '-']) { 7 } else { 4 };
    let year = date.get(..n)?;
    if year == "-000000" {
        return None;
    }
    let y = if n == 7 {
        digits(&year[1..], 6)? * if year.starts_with('-') { -1. } else { 1. }
    } else {
        digits(year, 4)?
    };
    let mut values = [y, 0., 1., 0., 0., 0., 0.];
    let mut fields = date[n..].split('-');
    if !fields.next()?.is_empty() {
        return None;
    }
    if let Some(m) = fields.next() {
        values[1] = digits(m, 2)? - 1.
    }
    if let Some(d) = fields.next() {
        values[2] = digits(d, 2)?
    }
    if fields.next().is_some()
        || !(0. ..=11.).contains(&values[1])
        || !(1. ..=31.).contains(&values[2])
    {
        return None;
    }
    if let Some(time) = clock {
        let (time, offset) = if let Some(i) = time.find(['+', '-']) {
            let suffix = &time[i + 1..];
            let (h, m) = suffix.split_once(':')?;
            let (h, m) = (digits(h, 2)?, digits(m, 2)?);
            if h > 23. || m > 59. {
                return None;
            }
            (
                &time[..i],
                (h * 60. + m) * if time.as_bytes()[i] == 43 { 1. } else { -1. },
            )
        } else {
            (time.strip_suffix('Z').unwrap_or(time), 0.)
        };
        let mut t = time.split(':');
        values[3] = digits(t.next()?, 2)?;
        values[4] = digits(t.next()?, 2)?;
        if let Some(sec) = t.next() {
            if let Some((s, f)) = sec.split_once('.') {
                values[5] = digits(s, 2)?;
                values[6] = digits(f, 3)?;
            } else {
                values[5] = digits(sec, 2)?
            }
        }
        if t.next().is_some()
            || values[3] > 24.
            || values[4] > 59.
            || values[5] > 59.
            || values[3] == 24. && values[4..].iter().any(|&n| n != 0.)
        {
            return None;
        }
        values[4] -= offset;
    }
    Some(make(values))
}

fn incompatible() -> Fault {
    Fault::Native(NativeError::Type, "Invalid Date receiver or hint")
}
impl Runtime {
    fn date_args(&mut self, args: &[V]) -> Js<f64> {
        if args.is_empty() {
            return Ok(f64::NAN);
        }
        let mut values = [0., 0., 1., 0., 0., 0., 0.];
        for (part, v) in values.iter_mut().zip(args) {
            *part = self.primitive(v.clone(), "number")?.number()?;
        }
        if (0. ..=99.).contains(&values[0].trunc()) {
            values[0] = 1900. + values[0].trunc()
        }
        Ok(make(values))
    }
    pub(super) fn date_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        match id {
            "Date.now" => return Ok(V::Number(now())),
            "Date.UTC" => return Ok(V::Number(self.date_args(args)?)),
            "Date.parse" => {
                return Ok(V::Number(
                    parse(&self.text_value(arg(args, 0))?.display()).unwrap_or(f64::NAN),
                ));
            }
            "Date" => {
                let Some(target) = new else {
                    return Ok(V::text(&display(now(), "toString")?));
                };
                let time = match args {
                    [] => now(),
                    [V::Object(k)] if matches!(self.object(*k)?.kind, ObjectKind::Date(_)) => {
                        let ObjectKind::Date(n) = self.object(*k)?.kind else {
                            return Err(Fault::Internal);
                        };
                        n
                    }
                    [v] => match self.primitive(v.clone(), "default")? {
                        value @ V::String(_) => parse(&value.display()).unwrap_or(f64::NAN),
                        value => clip(value.number()?),
                    },
                    _ => self.date_args(args)?,
                };
                let proto = if let V::Object(k) = self.get(target, "prototype")? {
                    k
                } else {
                    self.intrinsic("Date.prototype")?
                };
                let obj = JsObject::new(Some(proto), ObjectKind::Date(time));
                return Ok(V::Object(self.alloc(Cell::Object(obj))?));
            }
            "Date.primitive" => {
                let key = this.key()?;
                let hint = arg(args, 0);
                let methods = if hint == V::text("string") || hint == V::text("default") {
                    ["toString", "valueOf"]
                } else if hint == V::text("number") {
                    ["valueOf", "toString"]
                } else {
                    return Err(incompatible());
                };
                for name in methods {
                    let method = self.get(key, name)?;
                    if self.callable(&method) {
                        let v = self.invoke(method, this.clone(), &[], false)?;
                        if !matches!(v, V::Object(_)) {
                            return Ok(v);
                        }
                    }
                }
                return Err(incompatible());
            }
            "Date.prototype.toJSON" => {
                let key = self.box_value(this)?;
                if let V::Number(n) = self.primitive(V::Object(key), "number")?
                    && !n.is_finite()
                {
                    return Ok(V::Null);
                }
                let method = self.get(key, "toISOString")?;
                return self.invoke(method, V::Object(key), &[], false);
            }
            _ => {}
        }
        let k = this.key()?;
        let ObjectKind::Date(time) = self.object(k)?.kind else {
            return Err(incompatible());
        };
        let name = id.strip_prefix("Date.prototype.").ok_or(Fault::Internal)?;
        if name.starts_with("to") {
            return Ok(V::text(&display(time, name)?));
        }
        if matches!(name, "valueOf" | "getTime") {
            return Ok(V::Number(time));
        }
        let field = name.get(3..).ok_or(Fault::Internal)?;
        let field = field.strip_prefix("UTC").unwrap_or(field);
        if name.starts_with("get") {
            if time.is_nan() {
                return Ok(V::Number(time));
            }
            return Ok(V::Number(match field {
                "Day" => weekday(time) as f64,
                "TimezoneOffset" => 0.,
                _ => parts(time)[FIELDS
                    .iter()
                    .position(|&n| n == field)
                    .ok_or(Fault::Internal)?],
            }));
        }
        let first = self.primitive(arg(args, 0), "number")?.number()?;
        let new_time = if field == "Time" {
            clip(first)
        } else {
            let index = FIELDS
                .iter()
                .position(|&n| n == field)
                .ok_or(Fault::Internal)?;
            let mut values = parts(time);
            values[index] = first;
            let end = if index < 3 { 3 } else { 7 };
            for (slot, v) in values[index + 1..end].iter_mut().zip(args.iter().skip(1)) {
                *slot = self.primitive(v.clone(), "number")?.number()?;
            }
            if time.is_nan() && index != 0 {
                return Ok(V::Number(f64::NAN));
            }
            make(values)
        };
        self.object_mut(k)?.kind = ObjectKind::Date(new_time);
        Ok(V::Number(new_time))
    }
}

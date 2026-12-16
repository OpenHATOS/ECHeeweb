//! DateTimeFormat for classic scripts. Only the explicit zone or UTC is used.
use super::*;
use zone::Zone;
mod options;
mod render;
mod zone;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Constructor,
    Date,
    Time,
    Both,
}
type Fields = std::collections::BTreeMap<&'static str, String>;

#[derive(Debug)]
pub(in super::super) struct DateTimeFormat {
    base: &'static str,
    locale: String,
    calendar: String,
    numbering: String,
    cycle: String,
    zone: Zone,
    fields: Fields,
    date_style: Option<String>,
    time_style: Option<String>,
}

fn incompatible_date() -> Fault {
    Fault::Native(
        NativeError::Type,
        "Invalid DateTimeFormat receiver, arguments or options",
    )
}

fn timestamp(n: f64) -> Js<i64> {
    let n = date::clip(n);
    if !n.is_finite() {
        return Err(Fault::Native(NativeError::Range, "Invalid time value"));
    }
    Ok(n as i64)
}

impl Runtime {
    pub(in super::super) fn format_date(
        &mut self,
        state: Rc<DateTimeFormat>,
        value: V,
        parts: bool,
    ) -> Js<V> {
        let n = if value == V::Undefined {
            date::now()
        } else {
            self.primitive(value, "number")?.number()?
        };
        self.date_output(state.render(timestamp(n)?, None)?, parts, false)
    }

    pub(in super::super) fn datetime_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "Temporal.PlainDate.prototype.toLocaleString" {
            let ObjectKind::PlainDate(date) = &self.object(this.key()?)?.kind else {
                return Err(incompatible_date());
            };
            let ms = (date.epoch_ns_for_utc().as_i128() / 1_000_000) as i64;
            let calendar = date.calendar().identifier();
            let mut state = self.date_options(args, Mode::Date)?;
            if calendar != "iso8601" && calendar != state.calendar {
                return Err(invalid());
            }
            state.zone = Zone::parse("UTC")?;
            return self.date_output(state.render(ms, None)?, false, false);
        }
        if id == "Temporal.Instant.prototype.toLocaleString" {
            let ObjectKind::Instant(instant) = self.object(this.key()?)?.kind else {
                return Err(incompatible_date());
            };
            let state = self.date_options(args, Mode::Both)?;
            return self.date_output(
                state.render(instant.epoch_milliseconds(), None)?,
                false,
                false,
            );
        }
        if id.starts_with("Date.prototype.") {
            let ObjectKind::Date(n) = self.object(this.key()?)?.kind else {
                return Err(incompatible_date());
            };
            if !n.is_finite() {
                return Ok(V::text("Invalid Date"));
            }
            let mode = match id {
                "Date.prototype.toLocaleTimeString" => Mode::Time,
                "Date.prototype.toLocaleDateString" => Mode::Date,
                _ => Mode::Both,
            };
            let state = self.date_options(args, mode)?;
            return self.date_output(state.render(timestamp(n)?, None)?, false, false);
        }
        if id == "Intl.DateTimeFormat" {
            let mut proto = self.intrinsic("Intl.DateTimeFormat.prototype")?;
            if let Some(target) = new
                && let V::Object(p) = self.get(target, "prototype")?
            {
                proto = p;
            }
            self.temporary.push(proto);
            let state = self.date_options(args, Mode::Constructor)?;
            let instance = self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::DateTimeFormat(Rc::new(state), None),
            )))?;
            if new.is_none()
                && let V::Object(receiver) = this
                && self.inherits(receiver, proto)?
            {
                let name = self
                    .symbols
                    .well_known("IntlLegacyConstructedSymbol")?
                    .symbol_name();
                if !self.define_own(receiver, name.into(), Property::fixed(V::Object(instance)))? {
                    return Err(incompatible_date());
                }
                return Ok(this);
            }
            return Ok(V::Object(instance));
        }
        let mut key = this.key()?;
        let method = id
            .strip_prefix("Intl.DateTimeFormat.prototype.")
            .ok_or(Fault::Internal)?;
        if matches!(method, "format" | "resolvedOptions")
            && !matches!(self.object(key)?.kind, ObjectKind::DateTimeFormat(..))
            && self.inherits(key, self.intrinsic("Intl.DateTimeFormat.prototype")?)?
        {
            let name = self
                .symbols
                .well_known("IntlLegacyConstructedSymbol")?
                .symbol_name();
            key = self.get(key, &name)?.key()?;
        }
        let ObjectKind::DateTimeFormat(state, bound) = &self.object(key)?.kind else {
            return Err(incompatible_date());
        };
        let state = state.clone();
        match method {
            "resolvedOptions" => self.date_resolved(&state),
            "format" => {
                if let Some(func) = bound {
                    return Ok(V::Object(*func));
                }
                let proto = self.intrinsic("Function.prototype")?;
                let func = self.alloc(Cell::Object(JsObject::new(
                    Some(proto),
                    ObjectKind::FormatDate(state.clone()),
                )))?;
                self.function_metadata(func, 1., V::text(""))?;
                self.object_mut(key)?.kind = ObjectKind::DateTimeFormat(state, Some(func));
                Ok(V::Object(func))
            }
            "formatToParts" => self.format_date(state, arg(args, 0), true),
            "formatRange" | "formatRangeToParts" => {
                let (start, end) = (arg(args, 0), arg(args, 1));
                if start == V::Undefined || end == V::Undefined {
                    return Err(incompatible_date());
                }
                let a = self.primitive(start, "number")?.number()?;
                let b = self.primitive(end, "number")?.number()?;
                let list = state.render(timestamp(a)?, Some(timestamp(b)?))?;
                self.date_output(list, method == "formatRangeToParts", true)
            }
            _ => Err(Fault::Internal),
        }
    }
}

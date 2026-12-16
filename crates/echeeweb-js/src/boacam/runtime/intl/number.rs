//! ECMA-402 NumberFormat state shared by the instance and bound formatter.
use super::*;
mod duration;
pub(in super::super) use duration::DurationFormat;
mod options;
mod plural;
pub(in super::super) use plural::PluralState;
mod relative;
pub(in super::super) use relative::RelativeTime;
mod render;
mod unit;

#[derive(Debug)]
pub(in super::super) struct NumberFormat {
    locale: String,
    system: String,
    symbols: &'static [&'static str; 16],
    style: String,
    currency: String,
    currency_symbol: String,
    currency_name: Option<CurrencyName>,
    currency_display: String,
    currency_sign: String,
    unit: String,
    unit_format: Option<unit::Unit>,
    unit_display: String,
    notation: String,
    compact: String,
    compact_format: Option<Compact>,
    digits: Digits,
    grouping: String,
    sign: String,
}

#[derive(Debug)]
struct Digits {
    minimum_integer: i16,
    fraction: Option<(i16, i16)>,
    significant: Option<(i16, i16)>,
    increment: i16,
    mode: String,
    priority: String,
    trailing: String,
}

#[derive(Debug)]
struct CurrencyName {
    rules: rules::Rules,
    names: Option<&'static str>,
    patterns: &'static str,
}

#[derive(Debug)]
struct Compact {
    rules: rules::Rules,
    rows: &'static [(i16, &'static str)],
}

fn incompatible_number() -> Fault {
    Fault::Native(
        NativeError::Type,
        "Invalid number format receiver or options",
    )
}

impl Runtime {
    pub(in super::super) fn number_format_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "Intl.NumberFormat" {
            let mut proto = self.intrinsic("Intl.NumberFormat.prototype")?;
            if let Some(target) = new
                && let V::Object(p) = self.get(target, "prototype")?
            {
                proto = p
            }
            self.temporary.push(proto);
            let state = self.number_format_options(arg(args, 0), arg(args, 1))?;
            let instance = self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::NumberFormat(state, None),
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
                    return Err(incompatible_number());
                }
                return Ok(this);
            }
            return Ok(V::Object(instance));
        }
        if id.ends_with(".toLocaleString") {
            let v = match this {
                V::Object(k) => self.receiver(k, true).map_err(|_| incompatible_number())?,
                _ => this,
            };
            if !matches!(
                (&v, id),
                (V::Number(_), "Number.prototype.toLocaleString")
                    | (V::Big(_), "BigInt.prototype.toLocaleString")
            ) {
                return Err(incompatible_number());
            }
            let state = self.number_format_options(arg(args, 0), arg(args, 1))?;
            return self.format_number(state, v, false);
        }
        let mut key = this.key()?;
        if matches!(
            id,
            "Intl.NumberFormat.prototype.format" | "Intl.NumberFormat.prototype.resolvedOptions"
        ) && !matches!(self.object(key)?.kind, ObjectKind::NumberFormat(..))
            && self.inherits(key, self.intrinsic("Intl.NumberFormat.prototype")?)?
        {
            let name = self
                .symbols
                .well_known("IntlLegacyConstructedSymbol")?
                .symbol_name();
            key = self.get(key, &name)?.key()?;
        }
        let ObjectKind::NumberFormat(state, bound) = &self.object(key)?.kind else {
            return Err(incompatible_number());
        };
        let state = state.clone();
        match id {
            "Intl.NumberFormat.prototype.format" => {
                if let Some(func) = bound {
                    return Ok(V::Object(*func));
                }
                let proto = self.intrinsic("Function.prototype")?;
                let func = self.alloc(Cell::Object(JsObject::new(
                    Some(proto),
                    ObjectKind::FormatNumber(state.clone()),
                )))?;
                self.function_metadata(func, 1., V::text(""))?;
                self.object_mut(key)?.kind = ObjectKind::NumberFormat(state, Some(func));
                Ok(V::Object(func))
            }
            "Intl.NumberFormat.prototype.formatToParts" => {
                self.format_number(state, arg(args, 0), true)
            }
            "Intl.NumberFormat.prototype.formatRange"
            | "Intl.NumberFormat.prototype.formatRangeToParts" => {
                self.number_range(&state, arg(args, 0), arg(args, 1), id.ends_with("ToParts"))
            }
            "Intl.NumberFormat.prototype.resolvedOptions" => self.resolved_number_options(&state),
            _ => Err(Fault::Internal),
        }
    }
}

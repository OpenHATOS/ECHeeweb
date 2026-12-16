use super::*;

fn unit_valid(name: &str) -> bool {
    match name.split_once("-per-") {
        Some((first, second)) => {
            data::SIMPLE_UNITS.contains(&first) && data::SIMPLE_UNITS.contains(&second)
        }
        None => data::SIMPLE_UNITS.contains(&name),
    }
}

pub(super) fn prefix<T>(mut base: &str, lookup: impl Fn(&str) -> Option<T>) -> Option<T> {
    loop {
        if let Some(v) = lookup(base) {
            return Some(v);
        }
        base = base.rsplit_once('-')?.0;
    }
}

#[derive(Clone)]
pub(super) struct NumberLocale {
    pub(super) base: &'static str,
    pub(super) expanded: String,
    locale: String,
    system: String,
    symbols: &'static [&'static str; 16],
}

impl Runtime {
    pub(super) fn digit_value(&mut self, v: V, low: i16, high: i16, default: i16) -> Js<i16> {
        if v == V::Undefined {
            return Ok(default);
        }
        let n = self.primitive(v, "number")?.number()?;
        if !(f64::from(low)..=f64::from(high)).contains(&n) {
            return Err(invalid());
        }
        Ok(n.floor() as i16)
    }
    pub(super) fn digit_options(
        &mut self,
        opt: Option<Key>,
        notation: &str,
        defaults: (i16, i16),
    ) -> Js<Digits> {
        let get = |rt: &mut Self, name: &str| match opt {
            Some(key) => rt.get(key, name),
            None => Ok(V::Undefined),
        };
        let text = |rt: &mut Self, name: &str, allowed: &[&str], default: &str| -> Js<String> {
            Ok(rt
                .intl_option(opt, name, allowed)?
                .unwrap_or_else(|| default.into()))
        };
        let integer = get(self, "minimumIntegerDigits")?;
        let minimum_integer = self.digit_value(integer, 1, 21, 1)?;
        // Fetch all four properties before coercion. A getter may modify the next one.
        let fmin = get(self, "minimumFractionDigits")?;
        let fmax = get(self, "maximumFractionDigits")?;
        let smin = get(self, "minimumSignificantDigits")?;
        let smax = get(self, "maximumSignificantDigits")?;
        let inc = get(self, "roundingIncrement")?;
        let increment = self.digit_value(inc, 1, 5000, 1)?;
        if !matches!(
            increment,
            1 | 2 | 5 | 10 | 20 | 25 | 50 | 100 | 200 | 250 | 500 | 1000 | 2000 | 2500 | 5000
        ) {
            return Err(invalid());
        }
        let mode = text(
            self,
            "roundingMode",
            &[
                "ceil",
                "floor",
                "expand",
                "trunc",
                "halfCeil",
                "halfFloor",
                "halfExpand",
                "halfTrunc",
                "halfEven",
            ],
            "halfExpand",
        )?;
        let mut priority = text(
            self,
            "roundingPriority",
            &["auto", "morePrecision", "lessPrecision"],
            "auto",
        )?;
        let trailing = text(
            self,
            "trailingZeroDisplay",
            &["auto", "stripIfInteger"],
            "auto",
        )?;
        let has_sig = smin != V::Undefined || smax != V::Undefined;
        let has_frac = fmin != V::Undefined || fmax != V::Undefined;
        let mut significant = None;
        let mut fraction = None;
        if priority != "auto" || has_sig {
            let min = self.digit_value(smin, 1, 21, 1)?;
            significant = Some((min, self.digit_value(smax, min, 21, 21)?));
        }
        if priority != "auto" || (!has_sig && (has_frac || notation != "compact")) {
            let (low, mut high) = defaults;
            if increment != 1 {
                high = low;
            }
            let mut min = self.digit_value(fmin, 0, 100, -1)?;
            let max = self.digit_value(fmax, 0, 100, high.max(min))?;
            if min < 0 {
                min = low.min(max)
            }
            if min > max {
                return Err(invalid());
            }
            fraction = Some((min, max));
        }
        if fraction.is_none() && significant.is_none() {
            fraction = Some((0, 0));
            significant = Some((1, 2));
            priority = "morePrecision".into();
        }
        if increment != 1 {
            if significant.is_some() {
                return Err(incompatible_number());
            }
            if fraction.is_some_and(|(a, b)| a != b) {
                return Err(invalid());
            }
        }
        Ok(Digits {
            minimum_integer,
            fraction,
            significant,
            increment,
            mode,
            priority,
            trailing,
        })
    }

    pub(super) fn number_format_options(&mut self, locales: V, input: V) -> Js<Rc<NumberFormat>> {
        let tags = self.canonical_locales(locales)?;
        let opt = self.intl_options(input)?;
        let locale = self.number_locale(&tags, opt)?;
        self.number_state(locale, opt)
    }

    pub(super) fn number_locale(&mut self, tags: &[String], opt: Option<Key>) -> Js<NumberLocale> {
        self.intl_option(opt, "localeMatcher", &["lookup", "best fit"])?;
        let nu = self.intl_option(opt, "numberingSystem", &[])?;
        if let Some(key) = &nu
            && !key
                .split('-')
                .all(|s| (3..=8).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric()))
        {
            return Err(invalid());
        }
        let (base, tag) = tags
            .iter()
            .find_map(|s| lookup(s).map(|base| (base, s.as_str())))
            .unwrap_or(("en-US", "en-US"));
        let record = tag::Record::parse(tag).ok_or_else(invalid)?;
        let requested = extension(&record.locale, "nu").filter(|s| data::digits(s).is_some());
        // Some CLDR files use the script where the requested locale uses
        // only a region. Prefer an exact match, then try e.g. zh-Hant-TW
        // and zh-Hant before dropping the region from zh-TW.
        let mut id = base
            .parse::<icu_locale_core::LanguageIdentifier>()
            .map_err(|_| Fault::Internal)?;
        if id.region.is_some() && id.script.is_none() {
            maximize(&mut id)?;
        }
        let expanded = id.to_string();
        let system = nu
            .map(|s| s.to_ascii_lowercase())
            .filter(|s| data::digits(s).is_some())
            .or_else(|| requested.clone())
            .unwrap_or_else(|| {
                data::numbers(base)
                    .or_else(|| prefix(&expanded, data::numbers))
                    .and_then(|v| v.first().copied())
                    .unwrap_or("latn")
                    .into()
            });
        let locale = if requested.as_ref() == Some(&system) {
            format!("{base}-u-nu-{system}")
        } else {
            base.to_owned()
        };
        let symbols_for = |key: &str| {
            data::symbols(&format!("{base}:{key}"))
                .or_else(|| prefix(&expanded, |s| data::symbols(&format!("{s}:{key}"))))
        };
        let symbols = symbols_for(&system)
            .or_else(|| match system.as_str() {
                "arab" => data::symbols("ar:arab"),
                "arabext" => data::symbols("fa:arabext"),
                _ => None,
            })
            .or_else(|| symbols_for("latn"))
            .or_else(|| data::symbols("en:latn"))
            .ok_or(Fault::Internal)?;
        Ok(NumberLocale {
            base,
            expanded,
            locale,
            system,
            symbols,
        })
    }

    pub(super) fn number_state(
        &mut self,
        resolved: NumberLocale,
        opt: Option<Key>,
    ) -> Js<Rc<NumberFormat>> {
        let NumberLocale {
            base,
            expanded,
            locale,
            system,
            symbols,
        } = resolved;
        let get = |rt: &mut Self, name: &str| match opt {
            Some(key) => rt.get(key, name),
            None => Ok(V::Undefined),
        };
        let text = |rt: &mut Self, name: &str, allowed: &[&str], default: &str| -> Js<String> {
            Ok(rt
                .intl_option(opt, name, allowed)?
                .unwrap_or_else(|| default.into()))
        };
        let style = text(
            self,
            "style",
            &["decimal", "percent", "currency", "unit"],
            "decimal",
        )?;
        let currency = self.intl_option(opt, "currency", &[])?;
        if let Some(code) = &currency
            && (code.len() != 3 || !code.bytes().all(|b| b.is_ascii_alphabetic()))
        {
            return Err(invalid());
        }
        if style == "currency" && currency.is_none() {
            return Err(incompatible_number());
        }
        let currency = currency.unwrap_or_default().to_ascii_uppercase();
        let currency_display = text(
            self,
            "currencyDisplay",
            &["code", "symbol", "narrowSymbol", "name"],
            "symbol",
        )?;
        let currency_name = if style == "currency" && currency_display == "name" {
            let rules = rules::Rules::new(base, false);
            let names = data::currency_names(base)
                .or_else(|| prefix(&expanded, data::currency_names))
                .and_then(|table| {
                    table
                        .lines()
                        .find_map(|row| row.strip_prefix(currency.as_str()))
                });
            let [.., patterns, _, _] = *symbols;
            Some(CurrencyName {
                rules,
                names,
                patterns,
            })
        } else {
            None
        };
        let currency_symbol = if style == "currency"
            && matches!(currency_display.as_str(), "symbol" | "narrowSymbol")
        {
            let local = data::currency_symbols(base)
                .or_else(|| prefix(&expanded, data::currency_symbols))
                .unwrap_or_default();
            [local, data::COMMON_CURRENCIES]
                .into_iter()
                .find_map(|rows| {
                    rows.binary_search_by_key(&currency.as_str(), |row| row.0)
                        .ok()
                        .map(|index| rows[index])
                })
                .map(|(_, normal, narrow)| {
                    if currency_display == "narrowSymbol" {
                        narrow
                    } else {
                        normal
                    }
                })
                .unwrap_or(&currency)
                .to_owned()
        } else {
            currency.clone()
        };
        let currency_sign = text(
            self,
            "currencySign",
            &["standard", "accounting"],
            "standard",
        )?;
        let unit = self.intl_option(opt, "unit", &[])?;
        if let Some(s) = &unit
            && !unit_valid(s)
        {
            return Err(invalid());
        }
        if style == "unit" && unit.is_none() {
            return Err(incompatible_number());
        }
        let unit = unit.unwrap_or_default();
        let unit_display = text(self, "unitDisplay", &["short", "narrow", "long"], "short")?;
        let unit_format = if style == "unit" {
            let rows = data::unit_rows(base)
                .or_else(|| prefix(&expanded, data::unit_rows))
                .or_else(|| data::unit_rows("en"))
                .ok_or(Fault::Internal)?;
            Some(unit::Unit::new(base, rows, &unit, &unit_display)?)
        } else {
            None
        };
        let notation = text(
            self,
            "notation",
            &["standard", "scientific", "engineering", "compact"],
            "standard",
        )?;
        let defaults = match style.as_str() {
            "currency" if notation == "standard" => {
                let d = data::currency_digits(&currency);
                (d, d)
            }
            "percent" => (0, 0),
            _ => (0, 3),
        };
        let digits = self.digit_options(opt, &notation, defaults)?;
        let compact = text(self, "compactDisplay", &["short", "long"], "short")?;
        let compact_format = if notation == "compact" {
            let lookup = |nu: &str| {
                let get = |s: &str| data::compact(&format!("{s}:{nu}:{compact}"));
                get(base).or_else(|| prefix(&expanded, get))
            };
            let rows = lookup(&system)
                .or_else(|| lookup("latn"))
                .or_else(|| data::compact(&format!("en:latn:{compact}")))
                .ok_or(Fault::Internal)?;
            let rules = rules::Rules::new(base, false);
            Some(Compact { rules, rows })
        } else {
            None
        };
        let default = if notation == "compact" {
            "min2"
        } else {
            "auto"
        };
        let grouping = match get(self, "useGrouping")? {
            V::Undefined => default.into(),
            V::Bool(true) => "always".into(),
            v if !v.truth() => String::new(),
            v => match self.text_value(v)?.display().as_str() {
                "true" | "false" => default.into(),
                key @ ("auto" | "always" | "min2") => key.into(),
                _ => return Err(invalid()),
            },
        };
        let sign = text(
            self,
            "signDisplay",
            &["auto", "always", "never", "exceptZero", "negative"],
            "auto",
        )?;
        Ok(Rc::new(NumberFormat {
            locale,
            system,
            symbols,
            style,
            currency,
            currency_symbol,
            currency_name,
            currency_display,
            currency_sign,
            unit,
            unit_display,
            unit_format,
            notation,
            digits,
            compact,
            compact_format,
            grouping,
            sign,
        }))
    }

    pub(super) fn resolved_number_options(&mut self, n: &NumberFormat) -> Js<V> {
        let obj = self.plain()?;
        let mut set = |name: &str, v| self.property(obj, name.into(), v);
        set("locale", V::text(&n.locale))?;
        set("numberingSystem", V::text(&n.system))?;
        set("style", V::text(&n.style))?;
        if n.style == "currency" {
            set("currency", V::text(&n.currency))?;
            set("currencyDisplay", V::text(&n.currency_display))?;
            set("currencySign", V::text(&n.currency_sign))?;
        }
        if n.style == "unit" {
            set("unit", V::text(&n.unit))?;
            set("unitDisplay", V::text(&n.unit_display))?;
        }
        n.digits.write_precision(&mut set)?;
        set(
            "useGrouping",
            if n.grouping.is_empty() {
                V::Bool(false)
            } else {
                V::text(&n.grouping)
            },
        )?;
        set("notation", V::text(&n.notation))?;
        if n.notation == "compact" {
            set("compactDisplay", V::text(&n.compact))?;
        }
        set("signDisplay", V::text(&n.sign))?;
        n.digits.write_rounding(&mut set)?;
        Ok(V::Object(obj))
    }
}

impl Digits {
    pub(super) fn write_precision(&self, set: &mut impl FnMut(&str, V) -> Js<()>) -> Js<()> {
        set(
            "minimumIntegerDigits",
            V::Number(self.minimum_integer.into()),
        )?;
        if let Some((min, max)) = self.fraction {
            set("minimumFractionDigits", V::Number(min.into()))?;
            set("maximumFractionDigits", V::Number(max.into()))?;
        }
        if let Some((min, max)) = self.significant {
            set("minimumSignificantDigits", V::Number(min.into()))?;
            set("maximumSignificantDigits", V::Number(max.into()))?;
        }
        Ok(())
    }
    pub(super) fn write_rounding(&self, set: &mut impl FnMut(&str, V) -> Js<()>) -> Js<()> {
        set("roundingIncrement", V::Number(self.increment.into()))?;
        set("roundingMode", V::text(&self.mode))?;
        set("roundingPriority", V::text(&self.priority))?;
        set("trailingZeroDisplay", V::text(&self.trailing))?;
        Ok(())
    }
}

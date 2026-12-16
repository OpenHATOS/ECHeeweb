//! Locale lists shared by ECMA-402 services and String case conversion.
use super::*;
use std::collections::HashSet;

mod collator;
pub(super) use collator::Collation;
mod data;
pub(super) fn primary_zone(name: &'static str) -> &'static str {
    data::primary_zone(name)
}
mod datetime;
pub(super) use datetime::DateTimeFormat;
mod display;
pub(super) use display::DisplayNames;
mod list;
pub(super) use list::ListFormat;
mod number;
mod rules;
pub(super) use number::{DurationFormat, NumberFormat, PluralState, RelativeTime};
mod segment;
pub(super) use segment::{Segmenter, Segments};
mod tag;

impl Runtime {
    pub(super) fn case_locale(&mut self, v: V) -> Js<icu_locale_core::LanguageIdentifier> {
        match self.canonical_locales(v)?.first() {
            Some(tag) => Ok(tag::Record::parse(tag).ok_or_else(invalid)?.locale.id),
            None => Ok(icu_locale_core::LanguageIdentifier::UNKNOWN),
        }
    }
    pub(super) fn canonical_locales(&mut self, input: V) -> Js<Vec<String>> {
        if input == V::Undefined {
            return Ok(Vec::new());
        }
        let single = matches!(input, V::String(_)) || self.locale_slot(&input).is_some();
        let k = self.box_value(input.clone())?;
        self.temporary.push(k);
        let count = if single {
            1
        } else {
            let length = self.get(k, "length")?;
            let n = self.primitive(length, "number")?.number()? as usize;
            if n > self.limits.operands {
                return Err(Fault::Limit("locale list"));
            }
            n
        };
        let mut seen = HashSet::new();
        let mut result = Vec::new();
        for i in 0..count {
            self.tick()?;
            let item = if single {
                input.clone()
            } else {
                let key = i.to_string();
                if !self.has(k, &key)? {
                    continue;
                }
                self.get(k, &key)?
            };
            let tag = self.language_tag(item)?;
            if seen.insert(tag.clone()) {
                self.charge_text(tag.len())?;
                result.push(tag);
            }
        }
        Ok(result)
    }
}

use builtin::arg;
use icu_locale_core::subtags::Variants;

fn maximize(id: &mut icu_locale_core::LanguageIdentifier) -> Js<()> {
    icu_locale::LocaleExpander::new_extended().maximize(id);
    // ICU4X leaves und unchanged when no more specific match exists.
    // CLDR 49 maps bare und to en-Latn-US.
    if id.language.is_unknown() {
        let fallback = "en-Latn-US"
            .parse::<icu_locale_core::LanguageIdentifier>()
            .map_err(|_| Fault::Internal)?;
        id.language = fallback.language;
        id.script = id.script.or(fallback.script);
        id.region = id.region.or(fallback.region);
    }
    Ok(())
}

fn invalid() -> Fault {
    Fault::Native(NativeError::Range, "Invalid locale or option")
}
fn incompatible() -> Fault {
    Fault::Native(
        NativeError::Type,
        "Invalid Intl.Locale receiver or argument",
    )
}

const KEYS: [(&str, &str); 7] = [
    ("calendar", "ca"),
    ("collation", "co"),
    ("firstDayOfWeek", "fw"),
    ("hourCycle", "hc"),
    ("caseFirst", "kf"),
    ("numeric", "kn"),
    ("numberingSystem", "nu"),
];

impl Runtime {
    fn locale_slot(&self, v: &V) -> Option<Rc<str>> {
        let V::Object(k) = v else { return None };
        let ObjectKind::Locale(tag) = &self.object(*k).ok()?.kind else {
            return None;
        };
        Some(tag.clone())
    }
    fn language_tag(&mut self, item: V) -> Js<String> {
        if let Some(tag) = self.locale_slot(&item) {
            return Ok(tag.to_string());
        }
        if !matches!(item, V::String(_) | V::Object(_)) {
            return Err(incompatible());
        }
        let units = self.units(item)?;
        self.charge_text(units.len())?;
        if units.len() > self.limits.operands {
            return Err(Fault::Limit("locale tag"));
        }
        let text = String::from_utf16(&units).map_err(|_| invalid())?;
        tag::canonicalize(&text).ok_or_else(invalid)
    }
    fn locale_options(&mut self, record: &mut tag::Record, k: Key) -> Js<()> {
        let locale = &mut record.locale;
        self.temporary.push(k);
        for name in ["language", "script", "region", "variants"] {
            let v = self.get(k, name)?;
            if v == V::Undefined {
                continue;
            }
            let s = self.text_value(v)?.display();
            self.charge_text(s.len())?;
            if s.len() > self.limits.operands {
                return Err(Fault::Limit("locale option"));
            }
            match name {
                "language" => {
                    if !tag::is_language(&s) {
                        return Err(invalid());
                    }
                    record.long = (s.len() > 3).then(|| s.to_ascii_lowercase());
                    locale.id.language = if record.long.is_some() {
                        icu_locale_core::subtags::Language::UNKNOWN
                    } else {
                        s.parse().map_err(|_| invalid())?
                    };
                }
                "script" => locale.id.script = Some(s.parse().map_err(|_| invalid())?),
                "region" => locale.id.region = Some(s.parse().map_err(|_| invalid())?),
                _ => {
                    let mut variants = Variants::new();
                    for item in s.split('-') {
                        self.tick()?;
                        if !variants.push(item.parse().map_err(|_| invalid())?) {
                            return Err(invalid());
                        }
                    }
                    locale.id.variants = variants;
                }
            }
        }
        for (name, key) in KEYS {
            let v = self.get(k, name)?;
            if v == V::Undefined {
                continue;
            }
            let s = if name == "numeric" {
                v.truth().to_string()
            } else {
                self.text_value(v)?.display()
            };
            self.charge_text(s.len())?;
            if s.len() > self.limits.operands {
                return Err(Fault::Limit("locale option"));
            }
            let s = match (name, s.as_str()) {
                ("hourCycle", "h11" | "h12" | "h23" | "h24")
                | ("caseFirst", "upper" | "lower" | "false") => s.as_str(),
                ("hourCycle" | "caseFirst", _) => return Err(invalid()),
                ("firstDayOfWeek", day) if matches!(day.as_bytes(), [b'0'..=b'7']) => {
                    ["sun", "mon", "tue", "wed", "thu", "fri", "sat", "sun"]
                        [(day.as_bytes()[0] - b'0') as usize]
                }
                (_, s) => s,
            };
            if !s.split('-').all(|part| {
                (3..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
            }) {
                return Err(invalid());
            }
            locale.extensions.unicode.keywords.set(
                key.parse().map_err(|_| Fault::Internal)?,
                s.parse().map_err(|_| invalid())?,
            );
        }
        Ok(())
    }
    fn locale_object(&mut self, locale: tag::Record, proto: Key) -> Js<V> {
        let tag = locale.canonical().ok_or_else(invalid)?;
        self.charge_text(tag.len())?;
        Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
            Some(proto),
            ObjectKind::Locale(tag.into()),
        )))?))
    }
    fn locale_preferences(&mut self, record: &tag::Record, method: &str) -> Js<V> {
        use icu_locale_core::preferences::LocalePreferences;
        let locale = &record.locale;
        let keyword = match method {
            "getCalendars" => "ca",
            "getCollations" => "co",
            "getHourCycles" => "hc",
            "getNumberingSystems" => "nu",
            _ => return Err(Fault::Internal),
        };
        let key = keyword
            .parse::<icu_locale_core::extensions::unicode::Key>()
            .map_err(|_| Fault::Internal)?;
        if let Some(value) = locale.extensions.unicode.keywords.get(&key) {
            let value = value
                .as_subtags_slice()
                .iter()
                .map(|x| x.as_str())
                .collect::<Vec<_>>()
                .join("-");
            self.charge_text(value.len())?;
            return self.array_of([V::text(&value)]);
        }
        let values = if matches!(keyword, "co" | "nu") {
            // Both services use locale prefix lookup without likely subtags.
            let lookup = if keyword == "co" {
                data::collations
            } else {
                data::numbers
            };
            let id = record.restore(locale.id.to_string());
            let mut prefix = id.as_str();
            loop {
                self.tick()?;
                if let Some(list) = lookup(prefix) {
                    break list;
                }
                let Some((parent, _)) = prefix.rsplit_once('-') else {
                    break if keyword == "co" {
                        data::collations("root").ok_or(Fault::Internal)?
                    } else {
                        &["latn"][..]
                    };
                };
                prefix = parent;
            }
        } else {
            // ICU applies rg, explicit region and subdivision in this order.
            let prefs = LocalePreferences::from(locale).to_data_locale_region_priority();
            let mut region = prefs.region;
            if region.is_none() && record.long.is_none() {
                let mut id = locale.id.clone();
                maximize(&mut id)?;
                region = id.region;
            }
            let region = region.as_ref().map_or("001", |r| r.as_str());
            if keyword == "ca" {
                data::calendars(region).or_else(|| data::calendars("001"))
            } else {
                data::hours(&format!("{}-{region}", locale.id.language))
                    .or_else(|| data::hours(region))
                    .or_else(|| data::hours("001"))
            }
            .ok_or(Fault::Internal)?
        };
        self.charge_text(values.iter().map(|x| x.len()).sum())?;
        self.array_of(values.iter().map(|x| V::text(x)))
    }

    pub(super) fn locale_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        let proto = self.intrinsic("Intl.Locale.prototype")?;
        if id == "Intl.Locale" {
            let new = new.ok_or_else(incompatible)?;
            let proto = self.constructor_prototype(new, id)?;
            self.temporary.push(proto);
            let tag = self.language_tag(arg(args, 0))?;
            let mut locale = tag::Record::parse(&tag).ok_or_else(invalid)?;
            let options = arg(args, 1);
            if options != V::Undefined {
                let k = self.box_value(options)?;
                self.locale_options(&mut locale, k)?;
            }
            return self.locale_object(locale, proto);
        }
        let tag = self.locale_slot(&this).ok_or_else(incompatible)?;
        let mut record = tag::Record::parse(&tag).ok_or(Fault::Internal)?;
        let locale = &mut record.locale;
        let method = id
            .strip_prefix("Intl.Locale.prototype.")
            .ok_or(Fault::Internal)?;
        let value = match method {
            "getCalendars" | "getCollations" | "getHourCycles" | "getNumberingSystems" => {
                return self.locale_preferences(&record, method);
            }
            "getTextInfo" => {
                use icu_locale::{Direction, LocaleDirectionality};
                if locale.id.script.is_none() && record.long.is_none() {
                    maximize(&mut locale.id)?;
                }
                // ICU treats Zzzz as a missing script. An explicit unknown
                // script must suppress likely-script inference here.
                let direction = if locale.id.script.is_none_or(|s| s.as_str() == "Zzzz") {
                    V::Undefined
                } else {
                    match LocaleDirectionality::new_extended().get(&locale.id) {
                        Some(Direction::LeftToRight) => V::text("ltr"),
                        Some(Direction::RightToLeft) => V::text("rtl"),
                        _ => V::Undefined,
                    }
                };
                let result = self.plain()?;
                self.property(result, "direction".into(), direction)?;
                return Ok(V::Object(result));
            }
            "getTimeZones" => {
                // Only an explicit region selects zones, even when likely
                // subtags or a region override would supply a territory.
                let Some(region) = locale.id.region else {
                    return Ok(V::Undefined);
                };
                let zones = data::zones(region.as_str()).unwrap_or_default();
                self.charge_text(zones.iter().map(|zone| zone.len()).sum())?;
                return self.array_of(zones.iter().map(|zone| V::text(zone)));
            }
            "getWeekInfo" => {
                let week = icu_calendar::week::WeekInformation::try_new((&*locale).into())
                    .map_err(|_| invalid())?;
                // ICU orders the weekend relative to the locale's first day.
                // ECMA-402 uses ascending ISO weekday numbers.
                let mut days: Vec<_> = week.weekend().map(|day| day as u8).collect();
                days.sort_unstable();
                let result = self.plain()?;
                self.property(
                    result,
                    "firstDay".into(),
                    V::Number(week.first_weekday as u8 as f64),
                )?;
                let weekend = self.array_of(days.into_iter().map(|day| V::Number(day.into())))?;
                self.property(result, "weekend".into(), weekend)?;
                return Ok(V::Object(result));
            }
            "toString" => Some(tag.to_string()),
            "baseName" => Some(record.restore(record.locale.id.to_string())),
            "language" => Some(
                record
                    .long
                    .unwrap_or_else(|| locale.id.language.to_string()),
            ),
            "script" => locale.id.script.map(|x| x.to_string()),
            "region" => locale.id.region.map(|x| x.to_string()),
            "variants" => (!locale.id.variants.is_empty()).then(|| locale.id.variants.to_string()),
            "maximize" | "minimize" => {
                if record.long.is_none() {
                    maximize(&mut locale.id)?;
                    if method == "minimize"
                        && locale.id.script.is_some()
                        && locale.id.region.is_some()
                    {
                        icu_locale::LocaleExpander::new_extended().minimize(&mut locale.id);
                    }
                }
                return self.locale_object(record, proto);
            }
            _ => {
                let key = KEYS
                    .iter()
                    .find(|pair| pair.0 == method)
                    .ok_or(Fault::Internal)?
                    .1;
                let key = key
                    .parse::<icu_locale_core::extensions::unicode::Key>()
                    .map_err(|_| Fault::Internal)?;
                let value = locale.extensions.unicode.keywords.get(&key);
                if method == "numeric" {
                    return Ok(V::Bool(
                        value.is_some_and(|v| v.as_subtags_slice().is_empty()),
                    ));
                }
                value.map(|v| {
                    v.as_subtags_slice()
                        .iter()
                        .map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join("-")
                })
            }
        };
        if let Some(s) = value {
            self.charge_text(s.len())?;
            Ok(V::text(&s))
        } else {
            Ok(V::Undefined)
        }
    }
}

// CLDR often stores regional data under language-script-region. Try
// the exact tag first, then retain the likely script as we drop the region.
fn regional<T>(base: &str, lookup: impl Fn(&str) -> Option<T>) -> Option<T> {
    if let Some(data) = lookup(base) {
        return Some(data);
    }
    let mut id = base.parse::<icu_locale_core::LanguageIdentifier>().ok()?;
    if id.region.is_some() && id.script.is_none() {
        maximize(&mut id).ok()?;
    }
    let expanded = id.to_string();
    let mut key = expanded.as_str();
    loop {
        if let Some(data) = lookup(key) {
            return Some(data);
        }
        key = key.rsplit_once('-')?.0;
    }
}

fn lookup(tag: &str) -> Option<&'static str> {
    let end = tag
        .split('-')
        .take_while(|s| s.len() > 1)
        .map(|s| s.len() + 1)
        .sum::<usize>()
        .saturating_sub(1);
    let mut base = &tag[..end];
    loop {
        if let Ok(index) = data::AVAILABLE.binary_search(&base) {
            return Some(data::AVAILABLE[index]);
        }
        base = base.rsplit_once('-')?.0;
    }
}

fn extension(locale: &icu_locale::Locale, key: &str) -> Option<String> {
    let value = locale.extensions.unicode.keywords.get(&key.parse().ok()?)?;
    Some(
        value
            .as_subtags_slice()
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("-"),
    )
}

impl Runtime {
    fn intl_option(
        &mut self,
        options: Option<Key>,
        name: &str,
        allowed: &[&str],
    ) -> Js<Option<String>> {
        let Some(k) = options else { return Ok(None) };
        let value = self.get(k, name)?;
        if value == V::Undefined {
            return Ok(None);
        }
        let value = self.text_value(value)?.display();
        if !allowed.is_empty() && !allowed.contains(&value.as_str()) {
            return Err(invalid());
        }
        Ok(Some(value))
    }
    fn collator_bool(&mut self, options: Option<Key>, name: &str) -> Js<Option<bool>> {
        let Some(k) = options else { return Ok(None) };
        let value = self.get(k, name)?;
        Ok((value != V::Undefined).then(|| value.truth()))
    }

    fn intl_options(&mut self, input: V) -> Js<Option<Key>> {
        if input == V::Undefined {
            return Ok(None);
        }
        let k = self.box_value(input)?;
        self.temporary.push(k);
        Ok(Some(k))
    }

    pub(super) fn supported_values(&mut self, key: V) -> Js<V> {
        let values = match self.text_value(key)?.display().as_str() {
            "calendar" => CALENDARS,
            "collation" => data::COLLATIONS,
            "currency" => data::CURRENCIES,
            "numberingSystem" => data::NUMBERING_SYSTEMS,
            "timeZone" => data::TIME_ZONES,
            "unit" => data::SIMPLE_UNITS,
            _ => return Err(invalid()),
        };
        self.array_of(values.iter().map(|name| V::text(name)))
    }

    pub(super) fn supported_locales(&mut self, args: &[V]) -> Js<V> {
        let tags = self.canonical_locales(arg(args, 0))?;
        let options = self.intl_options(arg(args, 1))?;
        self.intl_option(options, "localeMatcher", &["lookup", "best fit"])?;
        self.array_of(
            tags.iter()
                .filter(|s| lookup(s).is_some())
                .map(|s| V::text(s)),
        )
    }
}

// Calendar identifiers from the ECMA-402 calendar table, without aliases.
const CALENDARS: &[&str] = &[
    "buddhist",
    "chinese",
    "coptic",
    "dangi",
    "ethioaa",
    "ethiopic",
    "gregory",
    "hebrew",
    "indian",
    "islamic-civil",
    "islamic-tbla",
    "islamic-umalqura",
    "iso8601",
    "japanese",
    "persian",
    "roc",
];

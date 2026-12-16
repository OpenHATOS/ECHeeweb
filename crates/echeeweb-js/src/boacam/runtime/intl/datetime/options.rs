//! Read observable options once in ECMA-402 order before selecting a pattern.
use super::*;

const CYCLES: &[&str] = &["h11", "h12", "h23", "h24"];
const STYLES: &[&str] = &["full", "long", "medium", "short"];
const NAMES: &[&str] = &["narrow", "short", "long"];
const DIGITS: &[&str] = &["numeric", "2-digit"];
const COMPONENTS: [(&str, &[&str]); 11] = [
    ("weekday", NAMES),
    ("era", NAMES),
    ("year", DIGITS),
    ("month", &["numeric", "2-digit", "narrow", "short", "long"]),
    ("day", DIGITS),
    ("dayPeriod", NAMES),
    ("hour", DIGITS),
    ("minute", DIGITS),
    ("second", DIGITS),
    ("fractionalSecondDigits", &[]),
    (
        "timeZoneName",
        &[
            "short",
            "long",
            "shortOffset",
            "longOffset",
            "shortGeneric",
            "longGeneric",
        ],
    ),
];

fn resolve(
    requested: Option<String>,
    option: Option<String>,
    default: &str,
    accept: impl Fn(&str) -> bool,
) -> (String, bool) {
    let extension = requested.filter(|key| accept(key));
    let value = option
        .filter(|key| accept(key))
        .or_else(|| extension.clone())
        .unwrap_or_else(|| default.into());
    let keep = extension.as_ref() == Some(&value);
    (value, keep)
}

impl Runtime {
    /// Opt in to the canonical-tz proposal that preserves named links in
    /// resolvedOptions. The default follows ECMA-402 CreateDateTimeFormat.
    pub fn enable_zone_link_preservation_proposal(&mut self) {
        self.preserve_zone_links = true;
    }

    fn date_keyword(&mut self, opt: Option<Key>, name: &str) -> Js<Option<String>> {
        let value = self.intl_option(opt, name, &[])?;
        if let Some(s) = &value
            && !s
                .split('-')
                .all(|k| (3..=8).contains(&k.len()) && k.bytes().all(|c| c.is_ascii_alphanumeric()))
        {
            return Err(invalid());
        }
        Ok(value.map(|s| s.to_ascii_lowercase()))
    }

    pub(super) fn date_options(&mut self, args: &[V], mode: Mode) -> Js<DateTimeFormat> {
        let tags = self.canonical_locales(arg(args, 0))?;
        let opt = self.intl_options(arg(args, 1))?;
        self.intl_option(opt, "localeMatcher", &["lookup", "best fit"])?;
        let ca = self
            .date_keyword(opt, "calendar")?
            .map(|s| match s.as_str() {
                "ethiopic-amete-alem" => "ethioaa".into(),
                "islamicc" => "islamic-civil".into(),
                _ => s,
            });
        let nu = self.date_keyword(opt, "numberingSystem")?;
        let h12 = self.collator_bool(opt, "hour12")?;
        let hc = self.intl_option(opt, "hourCycle", CYCLES)?;
        let (base, tag) = tags
            .iter()
            .find_map(|s| lookup(s).map(|b| (b, s.as_str())))
            .unwrap_or(("en-US", "en-US"));
        let requested = tag::Record::parse(tag).ok_or_else(invalid)?.locale;
        let mut id = base
            .parse::<icu_locale_core::LanguageIdentifier>()
            .map_err(|_| Fault::Internal)?;
        maximize(&mut id)?;
        let region = id.region.as_ref().map_or("001", |r| r.as_str());
        let default_ca = data::calendars(region)
            .and_then(|v| v.first().copied())
            .unwrap_or("gregory");
        let default_hc = data::hours(&format!("{}-{region}", id.language))
            .or_else(|| data::hours(region))
            .and_then(|v| v.first().copied())
            .unwrap_or("h23");
        let default_nu = regional(base, data::numbers)
            .and_then(|v| v.first().copied())
            .unwrap_or("latn");
        let (calendar, keep_ca) = resolve(extension(&requested, "ca"), ca, default_ca, |s| {
            CALENDARS.contains(&s)
        });
        let (numbering, keep_nu) = resolve(extension(&requested, "nu"), nu, default_nu, |s| {
            data::digits(s).is_some()
        });
        let (cycle, keep_hc) = if let Some(twelve) = h12 {
            let value = match (twelve, id.language.as_str()) {
                (true, "ja") => "h11",
                (true, _) => "h12",
                (false, _) => "h23",
            };
            (value.to_owned(), false)
        } else {
            resolve(extension(&requested, "hc"), hc, default_hc, |s| {
                CYCLES.contains(&s)
            })
        };
        let mut locale = base.to_owned();
        for (key, value, keep) in [
            ("ca", &calendar, keep_ca),
            ("hc", &cycle, keep_hc),
            ("nu", &numbering, keep_nu),
        ] {
            if keep {
                if locale == base {
                    locale.push_str("-u");
                }
                locale.push_str(&format!("-{key}-{value}"));
            }
        }
        let zone = if mode == Mode::Zoned {
            if let Some(k) = opt
                && self.get(k, "timeZone")? != V::Undefined
            {
                return Err(incompatible_date());
            }
            Zone::parse("UTC")?
        } else {
            Zone::parse(
                &self
                    .intl_option(opt, "timeZone", &[])?
                    .unwrap_or_else(|| "UTC".into()),
            )?
        };
        let mut fields = Fields::new();
        for (key, allowed) in COMPONENTS {
            if key == "fractionalSecondDigits" {
                if let Some(k) = opt {
                    let value = self.get(k, key)?;
                    if value != V::Undefined {
                        let n = self.primitive(value, "number")?.number()?;
                        if !(1.0..=3.0).contains(&n) {
                            return Err(invalid());
                        }
                        fields.insert(key, (n as u8).to_string());
                    }
                }
            } else if let Some(v) = self.intl_option(opt, key, allowed)? {
                fields.insert(key, v);
            }
        }
        self.intl_option(opt, "formatMatcher", &["basic", "best fit"])?;
        let date_style = self.intl_option(opt, "dateStyle", STYLES)?;
        let time_style = self.intl_option(opt, "timeStyle", STYLES)?;
        let default_components = fields
            .keys()
            .all(|key| matches!(*key, "era" | "timeZoneName"));
        if date_style.is_some() || time_style.is_some() {
            if !fields.is_empty()
                || (mode == Mode::Date && time_style.is_some())
                || (mode == Mode::Time && date_style.is_some())
            {
                return Err(incompatible_date());
            }
        } else {
            let has_date = ["weekday", "year", "month", "day"]
                .iter()
                .any(|k| fields.contains_key(k));
            let has_time = [
                "dayPeriod",
                "hour",
                "minute",
                "second",
                "fractionalSecondDigits",
            ]
            .iter()
            .any(|k| fields.contains_key(k));
            if !((mode != Mode::Time && has_date) || (mode != Mode::Date && has_time)) {
                if !matches!(mode, Mode::Time) {
                    for key in ["year", "month", "day"] {
                        fields.insert(key, "numeric".into());
                    }
                }
                if mode == Mode::Zoned {
                    fields
                        .entry("timeZoneName")
                        .or_insert_with(|| "short".into());
                }
                if matches!(mode, Mode::Time | Mode::Both | Mode::Zoned) {
                    for key in ["hour", "minute", "second"] {
                        fields.insert(key, "numeric".into());
                    }
                }
            }
            if fields.contains_key("hour") && cycle.starts_with("h2") {
                fields.insert("hour", "2-digit".into());
            }
            if fields.contains_key("hour") && fields.contains_key("minute") {
                fields.insert("minute", "2-digit".into());
            }
            if fields.contains_key("minute") && fields.contains_key("second") {
                fields.insert("second", "2-digit".into());
            }
        }
        Ok(DateTimeFormat {
            base,
            locale,
            calendar,
            numbering,
            cycle,
            zone,
            fields,
            default_components,
            date_style,
            time_style,
        })
    }
    pub(super) fn date_resolved(&mut self, state: &DateTimeFormat) -> Js<V> {
        let obj = self.plain()?;
        for (k, v) in [
            ("locale", state.locale.as_str()),
            ("calendar", &state.calendar),
            ("numberingSystem", &state.numbering),
            (
                "timeZone",
                if self.preserve_zone_links {
                    state.zone.name()
                } else {
                    state.zone.primary_name()
                },
            ),
        ] {
            self.property(obj, k.into(), V::text(v))?;
        }
        if state.fields.contains_key("hour") || state.time_style.is_some() {
            self.property(obj, "hourCycle".into(), V::text(&state.cycle))?;
            self.property(obj, "hour12".into(), V::Bool(state.cycle.starts_with("h1")))?;
        }
        for (key, _) in COMPONENTS {
            if let Some(v) = state.fields.get(key) {
                let value = if key == "fractionalSecondDigits" {
                    V::Number(v.parse().map_err(|_| Fault::Internal)?)
                } else {
                    V::text(v)
                };
                self.property(obj, key.into(), value)?;
            }
        }
        for (key, style) in [
            ("dateStyle", &state.date_style),
            ("timeStyle", &state.time_style),
        ] {
            if let Some(s) = style {
                self.property(obj, key.into(), V::text(s))?;
            }
        }
        Ok(V::Object(obj))
    }
}

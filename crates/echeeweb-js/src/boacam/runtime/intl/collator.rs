//! ECMA-402 collation and the shared String.prototype.localeCompare path.
use super::*;
use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences,
    options::{AlternateHandling, CaseLevel, CollatorOptions, Strength},
    preferences::{CollationCaseFirst, CollationNumericOrdering},
};

#[derive(Debug)]
pub(in super::super) struct Collation {
    engine: CollatorBorrowed<'static>,
    locale: String,
    usage: String,
    sensitivity: String,
    collation: String,
}

impl Collation {
    pub(in super::super) fn compare(&self, left: &[u16], right: &[u16]) -> V {
        V::Number(self.engine.compare_utf16(left, right) as i8 as f64)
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
    fn collator_option(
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

    fn collator_options(&mut self, input: V) -> Js<Option<Key>> {
        if input == V::Undefined {
            return Ok(None);
        }
        let k = self.box_value(input)?;
        self.temporary.push(k);
        Ok(Some(k))
    }

    pub(in super::super) fn collation(&mut self, locales: V, input: V) -> Js<Rc<Collation>> {
        let requested = self.canonical_locales(locales)?;
        let options = self.collator_options(input)?;
        let usage = self
            .collator_option(options, "usage", &["sort", "search"])?
            .unwrap_or_else(|| "sort".into());
        self.collator_option(options, "localeMatcher", &["lookup", "best fit"])?;
        let co = self.collator_option(options, "collation", &[])?;
        if let Some(s) = &co
            && !s.split('-').all(|part| {
                (3..=8).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_alphanumeric())
            })
        {
            return Err(invalid());
        }
        let numeric = self.collator_bool(options, "numeric")?;
        let first = self.collator_option(options, "caseFirst", &["upper", "lower", "false"])?;
        let (base, tag) = requested
            .iter()
            .find_map(|tag| lookup(tag).map(|base| (base, tag.as_str())))
            .unwrap_or(("en-US", "en-US"));
        let locale = tag::Record::parse(tag).ok_or_else(invalid)?.locale;
        let available = data::collations(locale.id.language.as_str())
            .or_else(|| data::collations("root"))
            .ok_or(Fault::Internal)?;
        let supported = |co: &String| usage == "sort" && available.contains(&co.as_str());
        let requested_co = extension(&locale, "co").filter(supported);
        let requested_first =
            extension(&locale, "kf").filter(|s| matches!(s.as_str(), "upper" | "lower" | "false"));
        let requested_numeric = match extension(&locale, "kn").as_deref() {
            Some("") => Some(true),
            Some("false") => Some(false),
            _ => None,
        };
        let collation = co
            .filter(supported)
            .or_else(|| requested_co.clone())
            .unwrap_or_else(|| "default".into());
        let first = first.or_else(|| requested_first.clone());
        let numeric = numeric.or(requested_numeric);
        let mut resolved = base.to_owned();
        let mut extensions = String::new();
        if requested_co.as_ref() == Some(&collation) {
            extensions.push_str(&format!("-co-{collation}"));
        }
        if let Some(value) = &requested_first
            && first.as_ref() == Some(value)
        {
            extensions.push_str(&format!("-kf-{value}"));
        }
        if requested_numeric.is_some() && requested_numeric == numeric {
            extensions.push_str(if numeric == Some(true) {
                "-kn"
            } else {
                "-kn-false"
            });
        }
        if !extensions.is_empty() {
            resolved.push_str("-u");
            resolved.push_str(&extensions);
        }
        let sensitivity = self
            .collator_option(
                options,
                "sensitivity",
                &["base", "accent", "case", "variant"],
            )?
            .unwrap_or_else(|| "variant".into());
        let ignore = self.collator_bool(options, "ignorePunctuation")?;
        // CLDR's German search rules import the phonebook tailoring.
        // ICU4X compiled data otherwise uses the locale defaults for search.
        let engine_locale = if usage == "search" && locale.id.language.as_str() == "de" {
            format!("{base}-u-co-phonebk")
        } else if collation != "default" {
            format!("{base}-u-co-{collation}")
        } else {
            base.to_owned()
        };
        let mut prefs = CollatorPreferences::from(
            engine_locale
                .parse::<icu_locale::Locale>()
                .map_err(|_| invalid())?,
        );
        prefs.numeric_ordering = numeric.map(|n| {
            if n {
                CollationNumericOrdering::True
            } else {
                CollationNumericOrdering::False
            }
        });
        prefs.case_first = first.as_deref().map(|s| match s {
            "upper" => CollationCaseFirst::Upper,
            "lower" => CollationCaseFirst::Lower,
            _ => CollationCaseFirst::False,
        });
        let mut config = CollatorOptions::default();
        config.strength = Some(match sensitivity.as_str() {
            "base" | "case" => Strength::Primary,
            "accent" => Strength::Secondary,
            _ => Strength::Tertiary,
        });
        config.case_level = Some(if sensitivity == "case" {
            CaseLevel::On
        } else {
            CaseLevel::Off
        });
        config.alternate_handling = ignore.map(|b| {
            if b {
                AlternateHandling::Shifted
            } else {
                AlternateHandling::NonIgnorable
            }
        });
        let engine = Collator::try_new(prefs, config).map_err(|_| invalid())?;
        Ok(Rc::new(Collation {
            engine,
            locale: resolved,
            usage,
            sensitivity,
            collation,
        }))
    }

    pub(in super::super) fn compare_strings(&mut self, state: Rc<Collation>, args: &[V]) -> Js<V> {
        let left = self.units(arg(args, 0))?;
        let right = self.units(arg(args, 1))?;
        Ok(state.compare(&left, &right))
    }

    pub(in super::super) fn collator_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "Intl.Collator" {
            let mut proto = self.intrinsic("Intl.Collator.prototype")?;
            if let Some(target) = new
                && let V::Object(k) = self.get(target, "prototype")?
            {
                proto = k;
            }
            self.temporary.push(proto);
            let state = self.collation(arg(args, 0), arg(args, 1))?;
            return Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::Collator(state, None),
            )))?));
        }
        if id == "Intl.Collator.supportedLocalesOf" {
            let tags = self.canonical_locales(arg(args, 0))?;
            let options = self.collator_options(arg(args, 1))?;
            self.collator_option(options, "localeMatcher", &["lookup", "best fit"])?;
            return self.array_of(
                tags.iter()
                    .filter(|s| lookup(s).is_some())
                    .map(|s| V::text(s)),
            );
        }
        let key = this.key()?;
        let ObjectKind::Collator(state, bound) = &self.object(key)?.kind else {
            return Err(Fault::Native(
                NativeError::Type,
                "Invalid Intl.Collator receiver",
            ));
        };
        let state = state.clone();
        if id == "Intl.Collator.prototype.compare" {
            if let Some(k) = bound {
                return Ok(V::Object(*k));
            }
            let proto = self.intrinsic("Function.prototype")?;
            let func = self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::Compare(state.clone()),
            )))?;
            self.function_metadata(func, 2., V::text(""))?;
            self.object_mut(key)?.kind = ObjectKind::Collator(state, Some(func));
            return Ok(V::Object(func));
        }
        let result = self.plain()?;
        let opts = state.engine.resolved_options();
        let first = match opts.case_first {
            CollationCaseFirst::Upper => "upper",
            CollationCaseFirst::Lower => "lower",
            _ => "false",
        };
        for (name, value) in [
            ("locale", V::text(&state.locale)),
            ("usage", V::text(&state.usage)),
            ("sensitivity", V::text(&state.sensitivity)),
            (
                "ignorePunctuation",
                V::Bool(opts.alternate_handling == AlternateHandling::Shifted),
            ),
            ("collation", V::text(&state.collation)),
            (
                "numeric",
                V::Bool(opts.numeric == CollationNumericOrdering::True),
            ),
            ("caseFirst", V::text(first)),
        ] {
            self.property(result, name.into(), value)?;
        }
        Ok(V::Object(result))
    }
}

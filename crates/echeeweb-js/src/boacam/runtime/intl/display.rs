//! Localized display names from CLDR. Each table is a sorted sequence of
//! code-tab-name lines. Search by byte offsets at newline boundaries.
use super::*;

type Table = fn(&str) -> Option<&'static str>;

fn find(mut rows: &'static str, key: &str) -> Option<&'static str> {
    while !rows.is_empty() {
        let middle = rows.len() / 2;
        let start = rows.as_bytes()[..middle]
            .iter()
            .rposition(|b| *b == b'\n')
            .map_or(0, |i| i + 1);
        let (line, tail) = rows[start..]
            .split_once('\n')
            .unwrap_or((&rows[start..], ""));
        let (code, value) = line.split_once('\t')?;
        match key.cmp(code) {
            std::cmp::Ordering::Equal => return Some(value),
            std::cmp::Ordering::Greater => rows = tail,
            std::cmp::Ordering::Less => rows = &rows[..start.saturating_sub(1)],
        }
    }
    None
}

#[derive(Debug)]
pub(in super::super) struct DisplayNames {
    locale: &'static str,
    expanded: String,
    style: String,
    kind: String,
    fallback: String,
    language_display: String,
}

fn incompatible() -> Fault {
    Fault::Native(
        NativeError::Type,
        "Invalid DisplayNames receiver, constructor or options",
    )
}

impl DisplayNames {
    fn rows(&self, table: Table) -> Option<&'static str> {
        let mut base = self.expanded.as_str();
        if let Some(rows) = table(self.locale) {
            return Some(rows);
        }
        loop {
            if let Some(rows) = table(base) {
                return Some(rows);
            }
            let Some((parent, _)) = base.rsplit_once('-') else {
                break;
            };
            base = parent;
        }
        None
    }
    fn name(&self, table: Table, key: &str) -> Option<&'static str> {
        let rows = self.rows(table)?;
        if self.style != "long"
            && let Some(value) = find(rows, &format!("{key}-alt-short"))
        {
            return Some(value);
        }
        find(rows, key)
    }
    fn language(&self, key: &str) -> Option<String> {
        let mut parts = key.split('-').peekable();
        let language = parts.next()?;
        let mut script = parts.next_if(|s| s.len() == 4 && s.as_bytes()[0].is_ascii_alphabetic());
        let mut region = parts.next_if(|s| matches!(s.len(), 2 | 3));
        let mut title = None;
        if self.language_display == "dialect" {
            if let (Some(s), Some(r)) = (script, region) {
                title = self.name(data::display_language, &format!("{language}-{s}-{r}"));
                if title.is_some() {
                    script = None;
                    region = None;
                }
            }
            if let Some(s) = script {
                title = self.name(data::display_language, &format!("{language}-{s}"));
                if title.is_some() {
                    script = None;
                }
            }
            if title.is_none()
                && let Some(r) = region
            {
                title = self.name(data::display_language, &format!("{language}-{r}"));
                if title.is_some() {
                    region = None;
                }
            }
        }
        let label = |table: Table, code: &str| {
            self.name(table, code)
                .map(str::to_owned)
                .or_else(|| (self.fallback == "code").then(|| code.to_owned()))
        };
        let title = match title {
            Some(name) => name.to_owned(),
            None => label(data::display_language, language)?,
        };
        let mut extras = Vec::new();
        if let Some(s) = script {
            extras.push(label(data::display_script, s)?);
        }
        if let Some(r) = region {
            extras.push(label(data::display_region, r)?);
        }
        for variant in parts {
            extras.push(label(data::display_variant, &variant.to_ascii_uppercase())?);
        }
        if extras.is_empty() {
            return Some(title);
        }
        let separator = self
            .name(data::display_pattern, "localeSeparator")
            .unwrap_or("{0}, {1}");
        let pattern = self
            .name(data::display_pattern, "localePattern")
            .unwrap_or("{0} ({1})");
        let joiner = separator.strip_prefix("{0}")?.strip_suffix("{1}")?;
        let mut detail = extras.join(joiner);
        if pattern.contains('(') {
            detail = detail.replace('(', "[").replace(')', "]");
        }
        Some(pattern.replace("{0}", &title).replace("{1}", &detail))
    }

    fn resolve(&self, raw: &str) -> Js<Option<String>> {
        let alpha = raw.bytes().all(|b| b.is_ascii_alphabetic());
        let (table, code): (Table, String) = match self.kind.as_str() {
            "language" if !raw.split('-').any(|s| s.len() == 1) => {
                let code = tag::canonicalize(raw).ok_or_else(invalid)?;
                return Ok(self
                    .language(&code)
                    .or_else(|| (self.fallback == "code").then_some(code)));
            }
            "currency" if raw.len() == 3 && alpha => {
                (data::display_currency, raw.to_ascii_uppercase())
            }
            "region"
                if (raw.len() == 2 && alpha)
                    || (raw.len() == 3 && raw.bytes().all(|b| b.is_ascii_digit())) =>
            {
                (data::display_region, raw.to_ascii_uppercase())
            }
            "script" if raw.len() == 4 && alpha => {
                let mut code = raw.to_ascii_lowercase();
                code[..1].make_ascii_uppercase();
                (data::display_script, code)
            }
            "calendar"
                if raw.split('-').all(|s| {
                    (3..=8).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_alphanumeric())
                }) =>
            {
                (data::display_calendar, raw.to_ascii_lowercase())
            }
            "dateTimeField" => {
                let key = match raw {
                    "weekOfYear" => "week",
                    "dayPeriod" => "dayperiod",
                    "timeZoneName" => "zone",
                    "era" | "year" | "quarter" | "month" | "weekday" | "day" | "hour"
                    | "minute" | "second" => raw,
                    _ => return Err(invalid()),
                };
                if self.style != "long"
                    && let Some(name) =
                        self.name(data::display_date_field, &format!("{key}-{}", self.style))
                {
                    return Ok(Some(name.into()));
                }
                (data::display_date_field, key.into())
            }
            _ => return Err(invalid()),
        };
        Ok(self
            .name(table, &code)
            .map(str::to_owned)
            .or_else(|| (self.fallback == "code").then_some(code)))
    }
}

impl Runtime {
    fn display_options(&mut self, args: &[V]) -> Js<DisplayNames> {
        let tags = self.canonical_locales(arg(args, 0))?;
        let opt = match arg(args, 1) {
            V::Object(k) => Some(k),
            _ => return Err(incompatible()),
        };
        self.intl_option(opt, "localeMatcher", &["lookup", "best fit"])?;
        let locale = tags.iter().find_map(|tag| lookup(tag)).unwrap_or("en-US");
        let mut id = locale
            .parse::<icu_locale_core::LanguageIdentifier>()
            .map_err(|_| Fault::Internal)?;
        if id.region.is_some() && id.script.is_none() {
            maximize(&mut id)?;
        }
        let style = self
            .intl_option(opt, "style", &["long", "short", "narrow"])?
            .unwrap_or_else(|| "long".into());
        let kind = self
            .intl_option(
                opt,
                "type",
                &[
                    "language",
                    "region",
                    "script",
                    "currency",
                    "calendar",
                    "dateTimeField",
                ],
            )?
            .ok_or_else(incompatible)?;
        let fallback = self
            .intl_option(opt, "fallback", &["code", "none"])?
            .unwrap_or_else(|| "code".into());
        let language_display = self
            .intl_option(opt, "languageDisplay", &["dialect", "standard"])?
            .unwrap_or_else(|| "dialect".into());
        Ok(DisplayNames {
            locale,
            expanded: id.to_string(),
            style,
            kind,
            fallback,
            language_display,
        })
    }

    pub(in super::super) fn display_names_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "Intl.DisplayNames" {
            let target = new.ok_or_else(incompatible)?;
            let proto = match self.get(target, "prototype")? {
                V::Object(k) => k,
                _ => self.intrinsic("Intl.DisplayNames.prototype")?,
            };
            self.temporary.push(proto);
            let state = self.display_options(args)?;
            return Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::DisplayNames(Rc::new(state)),
            )))?));
        }
        let ObjectKind::DisplayNames(state) = &self.object(this.key()?)?.kind else {
            return Err(incompatible());
        };
        let state = state.clone();
        if id == "Intl.DisplayNames.prototype.resolvedOptions" {
            let obj = self.plain()?;
            for (name, value) in [
                ("locale", state.locale),
                ("style", &state.style),
                ("type", &state.kind),
                ("fallback", &state.fallback),
            ] {
                self.property(obj, name.into(), V::text(value))?;
            }
            if state.kind == "language" {
                self.property(
                    obj,
                    "languageDisplay".into(),
                    V::text(&state.language_display),
                )?;
            }
            return Ok(V::Object(obj));
        }
        let code = self.text_value(arg(args, 0))?.display();
        let Some(name) = state.resolve(&code)? else {
            return Ok(V::Undefined);
        };
        self.charge_text(name.encode_utf16().count())?;
        Ok(V::text(&name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_cldr_display_names_are_searchable() {
        let mut checked = HashSet::new();
        let tables: [Table; 8] = [
            data::display_calendar,
            data::display_currency,
            data::display_date_field,
            data::display_language,
            data::display_pattern,
            data::display_region,
            data::display_script,
            data::display_variant,
        ];
        for locale in data::AVAILABLE {
            for table in tables {
                if let Some(rows) = table(locale)
                    && checked.insert(rows)
                {
                    for line in rows.lines() {
                        let (key, text) = line.split_once('\t').unwrap();
                        assert_eq!(find(rows, key), Some(text), "{locale} {key}");
                    }
                }
            }
        }
    }
}

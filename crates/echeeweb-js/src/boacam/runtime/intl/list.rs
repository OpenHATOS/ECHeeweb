//! CLDR list patterns. Preserve the UTF-16 element strings unchanged.
use super::*;

#[derive(Debug)]
pub(in super::super) struct ListFormat {
    locale: &'static str,
    kind: String,
    style: String,
    pub(super) patterns: &'static [&'static str; 6],
}

fn invalid_list() -> Fault {
    Fault::Native(
        NativeError::Type,
        "Invalid ListFormat receiver, options or iterable",
    )
}

impl ListFormat {
    pub(super) fn separator(&self, position: usize, count: usize, next: &[u16]) -> &'static str {
        let [first, middle, last, _, pair, _] = *self.patterns;
        let separator = if count == 2 {
            pair
        } else if position + 1 == count {
            last
        } else if position == 1 {
            first
        } else {
            middle
        };
        match self.locale.split('-').next() {
            Some("es") if matches!(separator, " y " | " o ") => {
                let start =
                    String::from_utf16_lossy(&next[..next.len().min(4)]).to_ascii_lowercase();
                if separator == " y "
                    && (start.starts_with('i')
                        || (start.starts_with("hi")
                            && !start.starts_with("hia")
                            && !start.starts_with("hie")))
                {
                    return " e ";
                }
                if separator == " o "
                    && (start.starts_with('o')
                        || start.starts_with("ho")
                        || start.starts_with('8')
                        || start.strip_prefix("11").is_some_and(|tail| {
                            tail.is_empty()
                                || tail.starts_with(char::is_whitespace)
                                || tail.starts_with('.')
                        }))
                {
                    return " u ";
                }
            }
            Some("he")
                if separator == " ו"
                    && next
                        .first()
                        .is_some_and(|c| !matches!(c,0x0590..=0x05ff | 0xfb1d..=0xfb4f)) =>
            {
                return " ו-";
            }
            _ => {}
        }
        separator
    }
}

impl Runtime {
    fn list_options(&mut self, args: &[V]) -> Js<ListFormat> {
        let locales = self.canonical_locales(arg(args, 0))?;
        let opt = match arg(args, 1) {
            V::Undefined => None,
            V::Object(k) => Some(k),
            _ => return Err(invalid_list()),
        };
        self.intl_option(opt, "localeMatcher", &["lookup", "best fit"])?;
        let kind = self
            .intl_option(opt, "type", &["conjunction", "disjunction", "unit"])?
            .unwrap_or_else(|| "conjunction".into());
        let style = self
            .intl_option(opt, "style", &["long", "short", "narrow"])?
            .unwrap_or_else(|| "long".into());
        let locale = locales.iter().find_map(|s| lookup(s)).unwrap_or("en-US");
        Self::list_state(locale, kind, style)
    }

    pub(super) fn list_state(locale: &'static str, kind: String, style: String) -> Js<ListFormat> {
        // CLDR rows contain three widths per type, in long, short, narrow order.
        let offset = match kind.as_str() {
            "conjunction" => 0,
            "disjunction" => 3,
            _ => 6,
        } + match style.as_str() {
            "long" => 0,
            "short" => 1,
            _ => 2,
        };
        let get = data::list_indices;
        let mut id = locale
            .parse::<icu_locale_core::LanguageIdentifier>()
            .map_err(|_| Fault::Internal)?;
        if id.region.is_some() && id.script.is_none() {
            maximize(&mut id)?
        }
        let expanded = id.to_string();
        let mut base = expanded.as_str();
        let mut rows = get(locale);
        while rows.is_none() {
            rows = get(base);
            let Some((parent, _)) = base.rsplit_once('-') else {
                break;
            };
            base = parent;
        }
        let indices = rows.or_else(|| get("en")).ok_or(Fault::Internal)?;
        let patterns = &data::LIST_PATTERNS[usize::from(indices[offset])];
        Ok(ListFormat {
            locale,
            kind,
            style,
            patterns,
        })
    }

    fn list_strings(&mut self, input: V) -> Js<Vec<Rc<[u16]>>> {
        let mut elements = Vec::new();
        if input == V::Undefined {
            return Ok(elements);
        }
        let iter = self.iterator(input)?;
        let base = self.temporary.len();
        while let Some(value) = self.advance(&iter)? {
            self.tick()?;
            let V::String(text) = value else {
                if let Err(e) = self.close_iterator(&iter)
                    && e.fatal()
                {
                    return Err(e);
                }
                return Err(invalid_list());
            };
            if elements.len() >= self.limits.operands {
                return Err(Fault::Limit("list elements"));
            }
            elements.push(text);
            // Only the iterator and its next method survive each step.
            self.temporary.truncate(base);
        }
        Ok(elements)
    }

    pub(in super::super) fn list_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "Intl.ListFormat" {
            let target = new.ok_or_else(invalid_list)?;
            let proto = match self.get(target, "prototype")? {
                V::Object(k) => k,
                _ => self.intrinsic("Intl.ListFormat.prototype")?,
            };
            self.temporary.push(proto);
            let state = self.list_options(args)?;
            return Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::ListFormat(Rc::new(state)),
            )))?));
        }
        let ObjectKind::ListFormat(state) = &self.object(this.key()?)?.kind else {
            return Err(invalid_list());
        };
        let state = state.clone();
        if id == "Intl.ListFormat.prototype.resolvedOptions" {
            let obj = self.plain()?;
            for (key, value) in [
                ("locale", state.locale),
                ("type", &state.kind),
                ("style", &state.style),
            ] {
                self.property(obj, key.into(), V::text(value))?;
            }
            return Ok(V::Object(obj));
        }
        let elements = self.list_strings(arg(args, 0))?;
        let count = elements.len();
        let mut parts = Vec::new();
        let literal = |parts: &mut Vec<_>, s: &str| {
            if !s.is_empty() {
                parts.push((
                    "literal",
                    Rc::<[u16]>::from(s.encode_utf16().collect::<Vec<_>>()),
                ));
            }
        };
        for (position, text) in elements.into_iter().enumerate() {
            if position > 0 {
                literal(&mut parts, state.separator(position, count, &text));
            }
            parts.push(("element", text));
        }
        if count >= 2 {
            literal(&mut parts, state.patterns[if count == 2 { 5 } else { 3 }]);
        }
        for (_, s) in &parts {
            self.charge_text(s.len())?;
        }
        if id == "Intl.ListFormat.prototype.format" {
            let mut result = Vec::new();
            for (_, s) in parts {
                result.extend_from_slice(&s);
            }
            return Ok(V::String(result.into()));
        }
        let array = self.array()?;
        for (index, (kind, text)) in parts.into_iter().enumerate() {
            self.tick()?;
            let obj = self.plain()?;
            self.property(obj, "type".into(), V::text(kind))?;
            self.property(obj, "value".into(), V::String(text))?;
            self.property(array, index.to_string().into(), V::Object(obj))?;
        }
        Ok(V::Object(array))
    }
}

//! ECMA-402 plural selection on rounded values, including compact exponents.
use super::*;
use render::{Input, input};
use rules::Category as PluralCategory;

#[derive(Debug)]
pub(in super::super::super) struct PluralState {
    locale: String,
    kind: String,
    notation: String,
    compact: String,
    rows: Option<&'static [(i16, &'static str)]>,
    digits: Digits,
    rules: rules::Rules,
}

fn label(category: PluralCategory) -> V {
    V::text(match category {
        PluralCategory::Zero => "zero",
        PluralCategory::One => "one",
        PluralCategory::Two => "two",
        PluralCategory::Few => "few",
        PluralCategory::Many => "many",
        PluralCategory::Other => "other",
    })
}

fn incompatible_plural() -> Fault {
    Fault::Native(
        NativeError::Type,
        "Invalid PluralRules receiver or arguments",
    )
}

impl PluralState {
    fn select(&self, value: Input) -> Js<(PluralCategory, Input, i16)> {
        let Input::Finite(mut n) = value else {
            return Ok((PluralCategory::Other, value, 0));
        };
        let (power, _) = self.digits.scale(&mut n, &self.notation, self.rows)?;
        let category = self
            .rules
            .scaled(&n, if self.rows.is_some() { power } else { 0 });
        Ok((category, Input::Finite(n), power))
    }
}

impl Runtime {
    fn plural_options(&mut self, locales: V, input: V) -> Js<PluralState> {
        let tags = self.canonical_locales(locales)?;
        let opt = self.intl_options(input)?;
        self.intl_option(opt, "localeMatcher", &["lookup", "best fit"])?;
        let kind = self
            .intl_option(opt, "type", &["cardinal", "ordinal"])?
            .unwrap_or_else(|| "cardinal".into());
        let notation = self
            .intl_option(
                opt,
                "notation",
                &["standard", "compact", "scientific", "engineering"],
            )?
            .unwrap_or_else(|| "standard".into());
        let compact = self
            .intl_option(opt, "compactDisplay", &["short", "long"])?
            .unwrap_or_else(|| "short".into());
        let digits = self.digit_options(opt, &notation, (0, 3))?;
        let base = tags.iter().find_map(|tag| lookup(tag)).unwrap_or("en-US");
        let locale = base
            .parse::<icu_locale::Locale>()
            .map_err(|_| Fault::Internal)?;
        let rows = if notation == "compact" {
            let mut id = locale.id.clone();
            if id.region.is_some() && id.script.is_none() {
                maximize(&mut id)?
            }
            let get = |s: &str| data::compact(&format!("{s}:latn:{compact}"));
            Some(
                get(base)
                    .or_else(|| options::prefix(&id.to_string(), get))
                    .or_else(|| get("en"))
                    .ok_or(Fault::Internal)?,
            )
        } else {
            None
        };
        let rules = rules::Rules::new(base, kind == "ordinal");
        Ok(PluralState {
            locale: base.into(),
            kind,
            notation,
            compact,
            rows,
            digits,
            rules,
        })
    }

    pub(in super::super::super) fn plural_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "Intl.PluralRules" {
            let target = new.ok_or_else(incompatible_plural)?;
            let proto = match self.get(target, "prototype")? {
                V::Object(k) => k,
                _ => self.intrinsic("Intl.PluralRules.prototype")?,
            };
            self.temporary.push(proto);
            let state = self.plural_options(arg(args, 0), arg(args, 1))?;
            return Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::PluralRules(Rc::new(state)),
            )))?));
        }
        let ObjectKind::PluralRules(state) = &self.object(this.key()?)?.kind else {
            return Err(incompatible_plural());
        };
        let state = state.clone();
        match id {
            "Intl.PluralRules.prototype.select" => {
                let n = input(self.primitive(arg(args, 0), "number")?)?;
                Ok(label(state.select(n)?.0))
            }
            "Intl.PluralRules.prototype.selectRange" => {
                let (start, end) = (arg(args, 0), arg(args, 1));
                if start == V::Undefined || end == V::Undefined {
                    return Err(incompatible_plural());
                }
                let a = input(self.primitive(start, "number")?)?;
                let b = input(self.primitive(end, "number")?)?;
                if a == Input::Nan || b == Input::Nan {
                    return Err(Fault::Native(NativeError::Range, "Invalid plural range"));
                }
                let (first, x, xp) = state.select(a)?;
                let (last, y, yp) = state.select(b)?;
                Ok(label(if x == y && xp == yp {
                    first
                } else {
                    state.rules.resolve_range(first, last)
                }))
            }
            "Intl.PluralRules.prototype.resolvedOptions" => {
                let obj = self.plain()?;
                let values = self.array_of(state.rules.categories().map(label))?;
                let mut set = |name: &str, v| self.property(obj, name.into(), v);
                set("locale", V::text(&state.locale))?;
                set("type", V::text(&state.kind))?;
                set("notation", V::text(&state.notation))?;
                if state.rows.is_some() {
                    set("compactDisplay", V::text(&state.compact))?;
                }
                state.digits.write_precision(&mut set)?;
                set("pluralCategories", values)?;
                state.digits.write_rounding(&mut set)?;
                Ok(V::Object(obj))
            }
            _ => Err(Fault::Internal),
        }
    }
}

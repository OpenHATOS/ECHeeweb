//! CLDR unit widths, cardinal categories and compound patterns.
use super::*;
use fixed_decimal::Decimal;
use icu_plurals::{PluralCategory, PluralRules};

#[derive(Debug)]
pub(super) struct Unit {
    rules: PluralRules,
    numerator: &'static str,
    denominator: Option<(&'static str, &'static str)>,
}

fn pattern(row: &'static str, index: usize) -> &'static str {
    row.split('|').nth(index).unwrap_or_default()
}

pub(super) fn category_index(category: PluralCategory) -> usize {
    match category {
        PluralCategory::One => 1,
        PluralCategory::Two => 2,
        PluralCategory::Few => 3,
        PluralCategory::Many => 4,
        PluralCategory::Zero => 5,
        _ => 0,
    }
}

impl Unit {
    pub(super) fn new(base: &str, rows: &'static [u16], name: &str, width: &str) -> Js<Self> {
        let locale = base
            .parse::<icu_locale::Locale>()
            .map_err(|_| Fault::Internal)?;
        let rules = PluralRules::try_new_cardinal(locale.into()).map_err(|_| Fault::Internal)?;
        let per = data::SIMPLE_UNITS.len() + data::RATIOS.len();
        let start = match width {
            "long" => 0,
            "short" => per + 1,
            _ => 2 * (per + 1),
        };
        let get = |i| {
            let index: u16 = *rows.get(start + i).ok_or(Fault::Internal)?;
            data::UNIT_PATTERNS
                .get(usize::from(index))
                .copied()
                .ok_or(Fault::Internal)
        };
        let simple = |key: &str| {
            get(data::SIMPLE_UNITS
                .binary_search(&key)
                .map_err(|_| Fault::Internal)?)
        };
        let (numerator, denominator) = if let Ok(i) = data::RATIOS.binary_search(&name) {
            (get(data::SIMPLE_UNITS.len() + i)?, None)
        } else if let Some((first, second)) = name.split_once("-per-") {
            (simple(first)?, Some((simple(second)?, get(per)?)))
        } else {
            (simple(name)?, None)
        };
        Ok(Self {
            rules,
            numerator,
            denominator,
        })
    }

    fn select(&self, value: Option<&Decimal>) -> String {
        let category = value
            .map(|n| self.rules.category_for(n))
            .unwrap_or(PluralCategory::Other);
        let index = category_index(category);
        let select = |row, i| match pattern(row, i) {
            "" => pattern(row, 0),
            s => s,
        };
        let first = select(self.numerator, index);
        let Some((second, per)) = self.denominator else {
            return first.into();
        };
        let specific = pattern(second, 6);
        if !specific.is_empty() {
            return specific.replace("{0}", first);
        }
        let denominator = select(second, 1).replace("{0}", "");
        per.replace("{0}", first).replace("{1}", denominator.trim())
    }

    pub(super) fn wrap(&self, number: Option<&Decimal>, parts: render::Parts) -> render::Parts {
        let template = self.select(number);
        let Some((before, after)) = template.split_once("{0}") else {
            // Some singular and dual forms omit the numeric placeholder.
            return vec![("unit", template)];
        };
        wrap("unit", before, after, parts)
    }
}

pub(super) fn wrap(
    kind: &'static str,
    before: &str,
    after: &str,
    parts: render::Parts,
) -> render::Parts {
    let mut result = Vec::with_capacity(parts.len() + 4);
    let prefix = before.trim_end();
    let suffix = after.trim_start();
    if !prefix.is_empty() {
        result.push((kind, prefix.to_owned()));
    }
    if prefix.len() != before.len() {
        result.push(("literal", before[prefix.len()..].to_owned()));
    }
    result.extend(parts);
    if suffix.len() != after.len() {
        result.push(("literal", after[..after.len() - suffix.len()].to_owned()));
    }
    if !suffix.is_empty() {
        result.push((kind, suffix.to_owned()));
    }
    result
}

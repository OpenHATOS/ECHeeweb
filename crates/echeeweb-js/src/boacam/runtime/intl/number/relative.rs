//! ECMA-402 relative time formatting with CLDR date field patterns.
use super::*;

const UNITS: [&str; 8] = [
    "second", "minute", "hour", "day", "week", "month", "quarter", "year",
];

#[derive(Debug)]
pub(in super::super::super) struct RelativeTime {
    number: Rc<NumberFormat>,
    rules: rules::Rules,
    indices: &'static [u16; 24],
    style: String,
    numeric: String,
}

fn incompatible_relative() -> Fault {
    Fault::Native(
        NativeError::Type,
        "Invalid RelativeTimeFormat receiver or constructor call",
    )
}

impl RelativeTime {
    fn parts(&self, value: f64, unit: usize) -> Js<render::Parts> {
        let width = match self.style.as_str() {
            "long" => 0,
            "short" => 1,
            _ => 2,
        };
        let row = &data::RELATIVE_ROWS[usize::from(self.indices[unit * 3 + width])];
        let pattern = |index: usize| data::RELATIVE_TEXT[usize::from(row[index])];
        // Slots 0..6 hold exact offsets -2 through +3. A zero index means
        // this locale has no special name for that offset.
        if self.numeric == "auto" && value.fract() == 0. && (-2.0..=3.0).contains(&value) {
            let text = pattern((value + 2.) as usize);
            if !text.is_empty() {
                return Ok(vec![("literal", text.into())]);
            }
        }
        let input = render::input(V::Number(value.abs()))?;
        let render::Input::Finite(mut decimal) = input else {
            return Err(invalid());
        };
        self.number.digits.scale(&mut decimal, "standard", None)?;
        let category = self.rules.category_for(&decimal) as usize;
        // Negative zero selects the past, even though its magnitude is zero.
        let offset = if value.is_sign_negative() { 6 } else { 12 };
        let text = pattern(offset + category);
        let Some((before, after)) = text.split_once("{0}") else {
            return Ok(vec![("literal", text.into())]);
        };
        let mut parts = self.number.render(render::Input::Finite(decimal))?;
        if !before.is_empty() {
            parts.insert(0, ("literal", before.into()));
        }
        if !after.is_empty() {
            parts.push(("literal", after.into()));
        }
        Ok(parts)
    }
}

impl Runtime {
    fn relative_options(&mut self, args: &[V]) -> Js<RelativeTime> {
        let tags = self.canonical_locales(arg(args, 0))?;
        let opt = self.intl_options(arg(args, 1))?;
        let locale = self.number_locale(&tags, opt)?;
        let style = self
            .intl_option(opt, "style", &["long", "short", "narrow"])?
            .unwrap_or_else(|| "long".into());
        let numeric = self
            .intl_option(opt, "numeric", &["always", "auto"])?
            .unwrap_or_else(|| "always".into());
        let rules = rules::Rules::new(locale.base, false);
        let indices = data::relative_indices(locale.base)
            .or_else(|| options::prefix(&locale.expanded, data::relative_indices))
            .or_else(|| data::relative_indices("en"))
            .ok_or(Fault::Internal)?;
        // Internal number formatting uses default precision. Do not read
        // NumberFormat options from the caller's object.
        let number = self.number_state(locale, None)?;
        Ok(RelativeTime {
            number,
            rules,
            indices,
            style,
            numeric,
        })
    }

    pub(in super::super::super) fn relative_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "Intl.RelativeTimeFormat" {
            let target = new.ok_or_else(incompatible_relative)?;
            let proto = match self.get(target, "prototype")? {
                V::Object(k) => k,
                _ => self.intrinsic("Intl.RelativeTimeFormat.prototype")?,
            };
            self.temporary.push(proto);
            let state = self.relative_options(args)?;
            return Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::RelativeTimeFormat(Rc::new(state)),
            )))?));
        }
        let ObjectKind::RelativeTimeFormat(state) = &self.object(this.key()?)?.kind else {
            return Err(incompatible_relative());
        };
        let state = state.clone();
        if id == "Intl.RelativeTimeFormat.prototype.resolvedOptions" {
            let obj = self.plain()?;
            for (key, value) in [
                ("locale", &state.number.locale),
                ("style", &state.style),
                ("numeric", &state.numeric),
                ("numberingSystem", &state.number.system),
            ] {
                self.property(obj, key.into(), V::text(value))?;
            }
            return Ok(V::Object(obj));
        }
        let value = self.primitive(arg(args, 0), "number")?.number()?;
        let unit = self.text_value(arg(args, 1))?.display();
        if !value.is_finite() {
            return Err(invalid());
        }
        let name = unit.strip_suffix('s').unwrap_or(&unit);
        let index = UNITS.iter().position(|&u| u == name).ok_or_else(invalid)?;
        let parts = state.parts(value, index)?;
        self.number_output(parts, id.ends_with("formatToParts"), None, Some(name))
    }
}

//! String indices and search offsets count UTF-16 code units. Only code point
//! operations combine surrogate pairs. Lone code units survive ordinary copies.
use super::*;
use builtin::arg;
use icu_locale_core::LanguageIdentifier;

fn incompatible() -> Fault {
    Fault::Native(NativeError::Type, "Invalid primitive receiver")
}
fn range() -> Fault {
    Fault::Native(NativeError::Range, "Invalid string or numeric argument")
}
fn text_limit() -> Fault {
    Fault::Limit("text units")
}
pub(super) fn whitespace(c: u16) -> bool {
    matches!(c,9..=13|32|0xa0|0x1680|0x2000..=0x200a|0x2028|0x2029|0x202f|0x205f|0x3000|0xfeff)
}
fn relative(n: f64, len: usize) -> usize {
    if n < 0. {
        len.saturating_sub((-n) as usize)
    } else {
        (n as usize).min(len)
    }
}
fn unit_string(v: u16) -> V {
    V::String([v].into())
}

impl Runtime {
    pub(super) fn receiver(&self, key: Key, primitive: bool) -> Js<V> {
        if primitive {
            let ObjectKind::Boxed(v) = &self.object(key)?.kind else {
                return Err(Fault::Internal);
            };
            Ok(v.clone())
        } else {
            Ok(V::Object(key))
        }
    }
    pub(super) fn box_value(&mut self, v: V) -> Js<Key> {
        let proto = match v {
            V::Object(k) => return Ok(k),
            V::String(_) => "String.prototype",
            V::Number(_) => "Number.prototype",
            V::Bool(_) => "Boolean.prototype",
            V::Big(_) => "BigInt.prototype",
            V::Symbol(_) => "Symbol.prototype",
            _ => return Err(incompatible()),
        };
        self.alloc(Cell::Object(JsObject::new(
            Some(self.intrinsic(proto)?),
            ObjectKind::Boxed(v),
        )))
    }
    fn integer(&mut self, v: V) -> Js<f64> {
        let n = self.primitive(v, "number")?.number()?;
        Ok(if n.is_nan() { 0. } else { n.trunc() })
    }
    pub(super) fn units(&mut self, v: V) -> Js<Rc<[u16]>> {
        let V::String(s) = self.text_value(v)? else {
            return Err(Fault::Internal);
        };
        Ok(s)
    }
    fn copied(&mut self, s: &[u16]) -> Js<V> {
        self.charge_text(s.len())?;
        Ok(V::String(s.into()))
    }
    fn append_units(&mut self, out: &mut Vec<u16>, s: &[u16]) -> Js<()> {
        self.charge_text(s.len())?;
        out.extend_from_slice(s);
        Ok(())
    }
    fn constructor_value(&mut self, id: &str, args: &[V], new: Option<Key>) -> Js<V> {
        let first = arg(args, 0);
        let value = match id {
            "String" if args.is_empty() => V::text(""),
            "String" if new.is_none() && matches!(first, V::Symbol(_)) => {
                self.symbol_builtin("Symbol.prototype.toString", first, &[])?
            }
            "String" => self.text_value(first)?,
            "Boolean" => V::Bool(first.truth()),
            "Number" if args.is_empty() => V::Number(0.),
            "Number" => match self.primitive(first, "number")? {
                V::Big(n) => V::Number(n.to_f64()),
                v => V::Number(v.number()?),
            },
            _ => return Err(Fault::Internal),
        };
        if let Some(new) = new {
            let proto = match self.get(new, "prototype")? {
                V::Object(k) => k,
                _ => self.intrinsic(&format!("{id}.prototype"))?,
            };
            return Ok(V::Object(self.alloc(Cell::Object(JsObject::new(
                Some(proto),
                ObjectKind::Boxed(value),
            )))?));
        }
        Ok(value)
    }
    pub(super) fn primitive_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        let Some((class, method)) = id.split_once('.') else {
            return self.constructor_value(id, args, new);
        };
        let Some(method) = method.strip_prefix("prototype.") else {
            if class == "String" {
                return self.string_static(method, args);
            }
            let V::Number(n) = arg(args, 0) else {
                return Ok(V::Bool(false));
            };
            return Ok(V::Bool(match method {
                "isNaN" => n.is_nan(),
                "isFinite" => n.is_finite(),
                "isInteger" => n.fract() == 0.,
                "isSafeInteger" => n.fract() == 0. && n.abs() <= 9007199254740991.,
                _ => return Err(Fault::Internal),
            }));
        };
        if matches!(method, "valueOf" | "toString") {
            let value = match this {
                V::Object(k) => self.receiver(k, true).map_err(|_| incompatible())?,
                _ => this,
            };
            if !matches!(
                (class, &value),
                ("Number", V::Number(_)) | ("String", V::String(_)) | ("Boolean", V::Bool(_))
            ) {
                return Err(incompatible());
            }
            if method == "valueOf" {
                return Ok(value);
            }
            if let V::Number(n) = value
                && let Some(radix) = args.first()
                && *radix != V::Undefined
            {
                let base = self.integer(radix.clone())?;
                if !(2.0..=36.0).contains(&base) {
                    return Err(range());
                }
                if base != 10. && n.is_finite() && n != 0. {
                    if n.fract() != 0. {
                        return Err(Fault::Unsupported("fractional nondecimal conversion"));
                    }
                    let integer = V::Number(n).to_big(true)?;
                    return Ok(V::text(&integer.in_radix(base as u32).to_string()));
                }
            }
            return self.text_value(value);
        }
        if this.nullish() {
            return Err(incompatible());
        }
        if matches!(method, "match" | "search") {
            return self.string_regexp(method, this, arg(args, 0));
        }
        if matches!(method, "split" | "replace" | "replaceAll")
            && let Some(V::Object(k)) = args.first()
        {
            if method == "replaceAll" && self.is_regexp(*k)? {
                let flags = self.get(*k, "flags")?;
                if flags.nullish() || !self.units(flags)?.contains(&103) {
                    return Err(Fault::Native(
                        NativeError::Type,
                        "Expected a global regular expression",
                    ));
                }
            }
            let symbol = if method == "split" {
                "split"
            } else {
                "replace"
            };
            let hook = self.get(*k, &self.symbols.well_known(symbol)?.symbol_name())?;
            if !hook.nullish() {
                return self.invoke(hook, V::Object(*k), &[this, arg(args, 1)], false);
            }
            if matches!(self.object(*k)?.kind, ObjectKind::RegExp(_)) {
                return Err(Fault::Unsupported("regular expression string operation"));
            }
        }
        let input = self.units(this)?;
        self.string_method(method, input, args)
    }
    fn string_static(&mut self, method: &str, args: &[V]) -> Js<V> {
        let mut out = Vec::new();
        if method == "raw" {
            let template = self.box_value(arg(args, 0))?;
            let raw = self.get(template, "raw")?;
            let raw = self.box_value(raw)?;
            for i in 0..self.length(raw)? {
                self.tick()?;
                if i > 0
                    && let Some(v) = args.get(i)
                {
                    let sub = self.units(v.clone())?;
                    self.append_units(&mut out, &sub)?;
                }
                let v = self.get(raw, &i.to_string())?;
                let lit = self.units(v)?;
                self.append_units(&mut out, &lit)?;
            }
        } else {
            for v in args {
                let n = self.primitive(v.clone(), "number")?.number()?;
                if method == "fromCharCode" {
                    self.append_units(&mut out, &[n.trunc().rem_euclid(65536.) as u16])?;
                } else if n.fract() != 0. || !(0.0..=1114111.).contains(&n) {
                    return Err(range());
                } else if n <= 65535. {
                    self.append_units(&mut out, &[n as u16])?
                } else {
                    let u = n as u32 - 65536;
                    self.append_units(
                        &mut out,
                        &[0xd800 + (u >> 10) as u16, 0xdc00 + (u & 1023) as u16],
                    )?;
                }
            }
        }
        Ok(V::String(out.into()))
    }

    fn string_method(&mut self, method: &str, s: Rc<[u16]>, args: &[V]) -> Js<V> {
        let len = s.len();
        let a = arg(args, 0);
        let b = arg(args, 1);
        match method {
            "iterator" => {
                let k = self.box_value(V::String(s))?;
                self.cursor(k, "string")
            }
            "at" | "charAt" | "charCodeAt" | "codePointAt" => {
                let mut n = self.integer(a)?;
                if n < 0. && method == "at" {
                    n += len as f64
                }
                if n < 0. || n >= len as f64 {
                    return Ok(match method {
                        "charAt" => V::text(""),
                        "charCodeAt" => V::Number(f64::NAN),
                        _ => V::Undefined,
                    });
                }
                let i = n as usize;
                let c = s[i];
                Ok(match method {
                    "codePointAt"
                        if (0xd800..=0xdbff).contains(&c)
                            && s.get(i + 1).is_some_and(|t| (0xdc00..=0xdfff).contains(t)) =>
                    {
                        V::Number(
                            (65536 + ((c as u32 - 0xd800) << 10) + s[i + 1] as u32 - 0xdc00) as f64,
                        )
                    }
                    "charCodeAt" | "codePointAt" => V::Number(c as f64),
                    _ => unit_string(c),
                })
            }
            "slice" | "substring" | "substr" => {
                let first = self.integer(a)?;
                let last = if b == V::Undefined {
                    len as f64
                } else {
                    self.integer(b)?
                };
                let (start, end) = match method {
                    "slice" => (relative(first, len), relative(last, len)),
                    "substr" => {
                        let start = relative(first, len);
                        (start, start.saturating_add(last as usize).min(len))
                    }
                    _ => {
                        let i = (first as usize).min(len);
                        let j = (last as usize).min(len);
                        (i.min(j), i.max(j))
                    }
                };
                self.copied(&s[start.min(end)..end])
            }
            "trim" | "trimStart" | "trimEnd" => {
                let start = if method == "trimEnd" {
                    0
                } else {
                    s.iter().position(|u| !whitespace(*u)).unwrap_or(len)
                };
                let end = if method == "trimStart" {
                    len
                } else {
                    s.iter().rposition(|u| !whitespace(*u)).map_or(0, |i| i + 1)
                };
                self.copied(&s[start.min(end)..end])
            }
            "isWellFormed" | "toWellFormed" => {
                let chars = char::decode_utf16(s.iter().copied());
                if method == "isWellFormed" {
                    return Ok(V::Bool(chars.into_iter().all(|c| c.is_ok())));
                }
                self.charge_text(len)?;
                let mut result = Vec::with_capacity(len);
                for c in chars {
                    result.extend_from_slice(
                        c.unwrap_or(char::REPLACEMENT_CHARACTER)
                            .encode_utf16(&mut [0; 2]),
                    );
                }
                Ok(V::String(result.into()))
            }
            "normalize" | "toLowerCase" | "toUpperCase" | "toLocaleUpperCase"
            | "toLocaleLowerCase" => {
                let op = if method == "normalize" {
                    let form = if a == V::Undefined {
                        "NFC".to_string()
                    } else {
                        self.text_value(a.clone())?.display()
                    };
                    match form.as_str() {
                        "NFC" => "NFC",
                        "NFD" => "NFD",
                        "NFKC" => "NFKC",
                        "NFKD" => "NFKD",
                        _ => return Err(range()),
                    }
                } else if method.ends_with("UpperCase") {
                    "upper"
                } else {
                    "lower"
                };
                let locale = if method.starts_with("toLocale") {
                    self.case_locale(a)?
                } else {
                    LanguageIdentifier::UNKNOWN
                };
                let limit = self.limits.text_units.saturating_sub(self.stats.text_units);
                let out = unicode::transform(&s, op, &locale, limit).ok_or_else(text_limit)?;
                self.charge_text(out.len())?;
                Ok(V::String(out.into()))
            }
            "repeat" => {
                let n = self.integer(a)?;
                if n < 0. || !n.is_finite() {
                    return Err(range());
                }
                if s.is_empty() {
                    return Ok(V::text(""));
                }
                self.charge_text(len.checked_mul(n as usize).ok_or_else(text_limit)?)?;
                Ok(V::String(s.repeat(n as usize).into()))
            }
            "concat" => {
                let mut out = Vec::new();
                self.append_units(&mut out, &s)?;
                for v in args {
                    let item = self.units(v.clone())?;
                    self.append_units(&mut out, &item)?;
                }
                Ok(V::String(out.into()))
            }
            "padStart" | "padEnd" => {
                let size = self.integer(a)? as usize;
                if size <= len {
                    return Ok(V::String(s));
                }
                let fill = if b == V::Undefined { V::text(" ") } else { b };
                let fill = self.units(fill)?;
                if fill.is_empty() {
                    return Ok(V::String(s));
                }
                self.charge_text(size)?;
                let mut out = Vec::with_capacity(size);
                if method == "padEnd" {
                    out.extend_from_slice(&s)
                }
                out.extend(fill.iter().copied().cycle().take(size - len));
                if method == "padStart" {
                    out.extend_from_slice(&s)
                }
                Ok(V::String(out.into()))
            }
            _ => self.string_search(method, s, args),
        }
    }
    fn case_locale(&mut self, v: V) -> Js<LanguageIdentifier> {
        if v == V::Undefined {
            return Ok(LanguageIdentifier::UNKNOWN);
        }
        let single = matches!(v, V::String(_));
        let k = self.box_value(v.clone())?;
        let n = if single { 1 } else { self.length(k)? };
        let mut first = None;
        for i in 0..n {
            self.tick()?;
            let item = if single {
                v.clone()
            } else {
                let name = i.to_string();
                if !self.has(k, &name)? {
                    continue;
                }
                self.get(k, &name)?
            };
            if !matches!(item, V::String(_) | V::Object(_)) {
                return Err(incompatible());
            }
            let tag = self.text_value(item)?.display();
            if tag.contains('_') {
                return Err(range());
            }
            let locale = tag
                .parse::<icu_locale_core::Locale>()
                .map_err(|_| range())?;
            first.get_or_insert(locale.id);
        }
        Ok(first.unwrap_or(LanguageIdentifier::UNKNOWN))
    }
    fn string_search(&mut self, method: &str, s: Rc<[u16]>, args: &[V]) -> Js<V> {
        let a = arg(args, 0);
        let b = arg(args, 1);
        if method == "split" {
            let limit = if b == V::Undefined {
                u32::MAX
            } else {
                self.primitive(b, "number")?
                    .number()?
                    .trunc()
                    .rem_euclid(4294967296.) as u32
            };
            let sep = self.units(a.clone())?;
            if limit == 0 {
                return self.array_of([]);
            }
            if a == V::Undefined {
                return self.array_of([V::String(s)]);
            }
            let limit = limit as usize;
            if sep.is_empty() {
                let count = limit.min(s.len());
                if count > self.limits.operands {
                    return Err(Fault::Limit("split results"));
                }
                self.charge_text(count)?;
                return self.array_of(s[..count].iter().copied().map(unit_string));
            }
            let pattern = Pattern::new(&sep);
            let mut out = Vec::new();
            let mut start = 0;
            while out.len() < limit {
                self.tick()?;
                if out.len() == self.limits.operands {
                    return Err(Fault::Limit("split results"));
                }
                let end = pattern.find(&s, start);
                out.push(self.copied(&s[start..end.unwrap_or(s.len())])?);
                let Some(i) = end else { break };
                start = i + sep.len();
            }
            return self.array_of(out);
        }
        if matches!(method, "startsWith" | "endsWith" | "includes")
            && let V::Object(k) = a
            && self.is_regexp(k)?
        {
            return Err(incompatible());
        }
        let needle = self.units(a)?;
        if matches!(method, "replace" | "replaceAll") {
            return self.replace_literal(s, needle, b, method == "replaceAll");
        }
        let pos = if method == "lastIndexOf" {
            let n = self.primitive(b, "number")?.number()?;
            if n.is_nan() {
                s.len()
            } else {
                (n as usize).min(s.len())
            }
        } else if method == "endsWith" && b == V::Undefined {
            s.len()
        } else {
            (self.integer(b)? as usize).min(s.len())
        };
        match method {
            "startsWith" => Ok(V::Bool(s[pos..].starts_with(&needle))),
            "endsWith" => Ok(V::Bool(s[..pos].ends_with(&needle))),
            "includes" => Ok(V::Bool(Pattern::new(&needle).find(&s, pos).is_some())),
            "indexOf" | "lastIndexOf" => {
                let p = Pattern::new(&needle);
                let i = if method == "indexOf" {
                    p.find(&s, pos)
                } else if needle.is_empty() {
                    Some(pos)
                } else {
                    p.scan(&s[..s.len().min(pos + needle.len())], true)
                };
                Ok(V::Number(i.map_or(-1., |i| i as f64)))
            }
            _ => Err(Fault::Internal),
        }
    }
    fn replace_literal(
        &mut self,
        s: Rc<[u16]>,
        needle: Rc<[u16]>,
        replacement: V,
        all: bool,
    ) -> Js<V> {
        let template = if self.callable(&replacement) {
            None
        } else {
            Some(self.units(replacement.clone())?)
        };
        let p = Pattern::new(&needle);
        let mut out = Vec::new();
        let mut last = 0;
        let mut start = 0;
        while let Some(i) = p.find(&s, start) {
            self.tick()?;
            self.append_units(&mut out, &s[last..i])?;
            last = i + needle.len();
            if let Some(text) = &template {
                let mut j = 0;
                while j < text.len() {
                    let unit = text[j];
                    j += 1;
                    if unit == 36
                        && let Some(&code) = text.get(j)
                    {
                        let sub = match code {
                            36 => Some(&text[j..j + 1]),
                            38 => Some(&s[i..last]),
                            96 => Some(&s[..i]),
                            39 => Some(&s[last..]),
                            _ => None,
                        };
                        if let Some(sub) = sub {
                            self.append_units(&mut out, sub)?;
                            j += 1;
                            continue;
                        }
                    }
                    self.append_units(&mut out, &[unit])?;
                }
            } else {
                let v = self.invoke(
                    replacement.clone(),
                    V::Undefined,
                    &[
                        V::String(needle.clone()),
                        V::Number(i as f64),
                        V::String(s.clone()),
                    ],
                    false,
                )?;
                let text = self.units(v)?;
                self.append_units(&mut out, &text)?;
            }
            if !all {
                break;
            }
            start = i + needle.len().max(1);
        }
        self.append_units(&mut out, &s[last..])?;
        Ok(V::String(out.into()))
    }
}

// A prefix table keeps search linear even for long, repetitive input.
// Reuse the table for every occurrence in split and replaceAll.
struct Pattern<'a> {
    needle: &'a [u16],
    prefix: Vec<usize>,
}
impl<'a> Pattern<'a> {
    fn new(needle: &'a [u16]) -> Self {
        let mut prefix = vec![0; needle.len()];
        let mut n = 0;
        for i in 1..needle.len() {
            while n != 0 && needle[n] != needle[i] {
                n = prefix[n - 1]
            }
            if needle[n] == needle[i] {
                n += 1
            }
            prefix[i] = n;
        }
        Self { needle, prefix }
    }
    fn find(&self, s: &[u16], start: usize) -> Option<usize> {
        self.scan(s.get(start..)?, false).map(|i| i + start)
    }
    fn scan(&self, s: &[u16], last: bool) -> Option<usize> {
        if self.needle.is_empty() {
            return Some(0);
        }
        let mut n = 0;
        let mut result = None;
        for (i, c) in s.iter().enumerate() {
            while n != 0 && self.needle[n] != *c {
                n = self.prefix[n - 1]
            }
            if self.needle[n] == *c {
                n += 1
            }
            if n == self.needle.len() {
                result = Some(i + 1 - n);
                if !last {
                    break;
                }
                n = self.prefix[n - 1]
            }
        }
        result
    }
}

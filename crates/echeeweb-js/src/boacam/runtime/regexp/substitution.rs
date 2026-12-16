//! RegExp string operations. Collect exec results before invoking any
//! replacer. A callback can modify the pattern or the earlier result objects.
use super::*;

struct Match<'a> {
    input: &'a [u16],
    start: usize,
    matched: &'a [u16],
    captures: &'a [V],
    groups: Option<Key>,
}

impl Runtime {
    pub(super) fn advance_empty(&mut self, key: Key, input: &[u16], unicode: bool) -> Js<()> {
        let last = self.get(key, "lastIndex")?;
        let offset = (self.primitive(last, "number")?.number()? as usize)
            .min(9_007_199_254_740_991u64 as usize);
        let step = matcher::point(input, offset, unicode).map_or(1, |(_, n)| n);
        self.write_last_index(key, offset.saturating_add(step))
    }

    fn result_length(&mut self, key: Key) -> Js<usize> {
        let v = self.get(key, "length")?;
        let n = self.primitive(v, "number")?.number()? as usize;
        if n > self.limits.operands {
            return Err(Fault::Limit("regular expression captures"));
        }
        Ok(n)
    }

    pub(super) fn regexp_replace(&mut self, key: Key, input: Rc<[u16]>, replacement: V) -> Js<V> {
        let template = if self.callable(&replacement) {
            None
        } else {
            Some(self.units(replacement.clone())?)
        };
        let flags = self.get(key, "flags")?;
        let flags = self.units(flags)?;
        let global = flags.contains(&103);
        let unicode = flags.contains(&117) || flags.contains(&118);
        if global {
            self.write_last_index(key, 0)?
        }
        let mut results = Vec::new();
        loop {
            self.tick()?;
            let value = self.regexp_exec(key, input.clone())?;
            if value == V::Null {
                break;
            }
            if results.len() >= self.limits.operands {
                return Err(Fault::Limit("regular expression matches"));
            }
            let k = value.key()?;
            results.push(k);
            if !global {
                break;
            }
            let first = self.get(k, "0")?;
            if self.units(first)?.is_empty() {
                self.advance_empty(key, &input, unicode)?
            }
        }
        let mut out = Vec::new();
        let mut cursor = 0;
        for result in results {
            self.tick()?;
            let mark = self.temporary.len();
            let length = self.result_length(result)?;
            let first = self.get(result, "0")?;
            let matched = self.units(first)?;
            let index = self.get(result, "index")?;
            let start = (self.primitive(index, "number")?.number()? as usize).min(input.len());
            let mut captures = Vec::new();
            for i in 1..length {
                self.tick()?;
                let v = self.get(result, &i.to_string())?;
                captures.push(if v == V::Undefined {
                    v
                } else {
                    self.text_value(v)?
                });
            }
            let groups = self.get(result, "groups")?;
            let mut discarded = Vec::new();
            let dest = if start >= cursor {
                self.append_units(&mut out, &input[cursor..start])?;
                cursor = start + matched.len();
                &mut out
            } else {
                // Even a custom exec that returns overlapping positions
                // must trigger conversion and callback side effects.
                &mut discarded
            };
            if let Some(text) = &template {
                let names = if groups == V::Undefined {
                    None
                } else {
                    Some(self.box_value(groups)?)
                };
                let m = Match {
                    input: &input,
                    start,
                    matched: &matched,
                    captures: &captures,
                    groups: names,
                };
                self.substitution(dest, text, m)?;
            } else {
                let mut args = vec![V::String(matched)];
                args.extend(captures);
                args.push(V::Number(start as f64));
                args.push(V::String(input.clone()));
                if groups != V::Undefined {
                    args.push(groups)
                }
                let value = self.invoke(replacement.clone(), V::Undefined, &args, false)?;
                let text = self.units(value)?;
                self.append_units(dest, &text)?;
            }
            self.temporary.truncate(mark);
        }
        if cursor < input.len() {
            self.append_units(&mut out, &input[cursor..])?
        }
        Ok(V::String(out.into()))
    }

    fn substitution(&mut self, out: &mut Vec<u16>, text: &[u16], m: Match<'_>) -> Js<()> {
        let mut i = 0;
        let mut no_closing = false;
        while i < text.len() {
            self.tick()?;
            let unit = text[i];
            i += 1;
            if unit != 36 || i == text.len() {
                self.append_units(out, &[unit])?;
                continue;
            }
            let code = text[i];
            match code {
                36 => self.append_units(out, &[36])?,
                38 => self.append_units(out, m.matched)?,
                96 => self.append_units(out, &m.input[..m.start])?,
                39 => self.append_units(
                    out,
                    &m.input[(m.start + m.matched.len()).min(m.input.len())..],
                )?,
                48..=57 => {
                    let mut n = (code - 48) as usize;
                    if let Some(&digit @ 48..=57) = text.get(i + 1) {
                        let pair = n * 10 + (digit - 48) as usize;
                        if pair > 0 && pair <= m.captures.len() {
                            n = pair;
                            i += 1
                        }
                    }
                    if n == 0 || n > m.captures.len() {
                        self.append_units(out, &[36])?;
                        continue;
                    }
                    if let V::String(s) = &m.captures[n - 1] {
                        self.append_units(out, s)?
                    }
                }
                60 if m.groups.is_some() && !no_closing => {
                    let Some(len) = text[i + 1..].iter().position(|&v| v == 62) else {
                        no_closing = true;
                        self.append_units(out, &[36])?;
                        continue;
                    };
                    let name = self.copied(&text[i + 1..i + 1 + len])?.property_key()?;
                    let value = self.get(m.groups.ok_or(Fault::Internal)?, &name)?;
                    if value != V::Undefined {
                        let s = self.units(value)?;
                        self.append_units(out, &s)?;
                    }
                    i += len + 1;
                }
                _ => {
                    self.append_units(out, &[36])?;
                    continue;
                }
            }
            i += 1;
        }
        Ok(())
    }

    pub(super) fn regexp_species(&mut self, key: Key) -> Js<Key> {
        let default = self.intrinsic("RegExp")?;
        let ctor = self.get(key, "constructor")?;
        if ctor == V::Undefined {
            return Ok(default);
        }
        let species = self.get(
            ctor.key()?,
            &self.symbols.well_known("species")?.symbol_name(),
        )?;
        if species.nullish() {
            return Ok(default);
        }
        let target = species.key()?;
        if !self.constructor(target) {
            return Err(incompatible());
        }
        self.temporary.push(target);
        Ok(target)
    }

    pub(super) fn regexp_split(&mut self, key: Key, input: Rc<[u16]>, limit: V) -> Js<V> {
        let ctor = self.regexp_species(key)?;
        let flags = self.get(key, "flags")?;
        let flags = self.units(flags)?;
        let unicode = flags.contains(&117) || flags.contains(&118);
        let sticky = flags.contains(&121);
        let mut flags = V::String(flags);
        if !sticky {
            flags = self.concat(&flags, &V::text("y"))?
        }
        let splitter = self
            .invoke(
                V::Object(ctor),
                V::Undefined,
                &[V::Object(key), flags],
                true,
            )?
            .key()?;
        let result = self.array()?;
        let limit = if limit == V::Undefined {
            u32::MAX
        } else {
            self.primitive(limit, "number")?
                .number()?
                .trunc()
                .rem_euclid(4294967296.) as u32
        } as usize;
        if limit == 0 {
            return Ok(V::Object(result));
        }
        if input.is_empty() {
            if self.regexp_exec(splitter, input.clone())? == V::Null {
                self.property(result, "0".into(), V::String(input))?;
            }
            return Ok(V::Object(result));
        }
        let mut start = 0;
        let mut pos = 0;
        let mut count = 0;
        while pos < input.len() {
            self.tick()?;
            let mark = self.temporary.len();
            self.write_last_index(splitter, pos)?;
            let hit = self.regexp_exec(splitter, input.clone())?;
            let end = if hit == V::Null {
                start
            } else {
                let last = self.get(splitter, "lastIndex")?;
                (self.primitive(last, "number")?.number()? as usize).min(input.len())
            };
            if end == start {
                pos += matcher::point(&input, pos, unicode)
                    .ok_or(Fault::Internal)?
                    .1;
            } else {
                let part = self.copied(&input[start..pos])?;
                self.property(result, count.to_string().into(), part)?;
                count += 1;
                if count == limit {
                    return Ok(V::Object(result));
                }
                start = end;
                let k = hit.key()?;
                let length = self.result_length(k)?;
                for i in 1..length {
                    self.tick()?;
                    let capture = self.get(k, &i.to_string())?;
                    self.property(result, count.to_string().into(), capture)?;
                    count += 1;
                    if count == limit {
                        return Ok(V::Object(result));
                    }
                }
                pos = start;
            }
            self.temporary.truncate(mark);
        }
        let tail = self.copied(&input[start..])?;
        self.property(result, count.to_string().into(), tail)?;
        Ok(V::Object(result))
    }
}

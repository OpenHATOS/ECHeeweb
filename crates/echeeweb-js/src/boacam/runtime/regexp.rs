//! RegExp objects preserve their original UTF-16 pattern independently of
//! the escaped source text exposed by the prototype getter.
mod matcher;
mod properties;
mod substitution;
use super::*;
use builtin::arg;
use oxc_allocator::Allocator;
use oxc_regular_expression::LiteralParser;

// Plain groups around the entire pattern capture the same interval as
// the full match. Remove them iteratively before entering the recursive
// parser. Leave escapes (including backreferences), assertions, modifiers,
// nested subexpressions and character classes to the normal parser.
fn outer_groups(raw: &[u16]) -> (&[u16], usize) {
    let mut body = raw;
    let mut captures = 0;
    while let [40, inner @ .., 41] = body {
        match inner {
            [63, 58, rest @ ..] => body = rest,
            [63, ..] => return (raw, 0),
            _ => {
                captures += 1;
                body = inner;
            }
        }
    }
    if body.len() != raw.len() && !body.iter().any(|c| matches!(*c, 40 | 41 | 91 | 92)) {
        (body, captures)
    } else {
        (raw, 0)
    }
}

// Bound parser recursion independently of the number of sibling groups.
// In v mode, sets can nest and contain string alternatives. Retain the
// conservative bound for that grammar.
fn check_nesting(raw: &[u16], sets: bool) -> Js<()> {
    let mut depth = 0_usize;
    let mut escaped = false;
    let mut class = false;
    for &unit in raw {
        if sets {
            depth += usize::from(matches!(unit, 40 | 91));
        } else if escaped {
            escaped = false;
        } else if unit == 92 {
            escaped = true;
        } else if class {
            if unit == 93 {
                class = false;
                depth -= 1;
            }
        } else {
            match unit {
                40 => depth += 1,
                41 => depth = depth.saturating_sub(1),
                91 => {
                    class = true;
                    depth += 1;
                }
                _ => {}
            }
        }
        if depth > 32 {
            return Err(Fault::Limit("regular expression groups and classes"));
        }
    }
    Ok(())
}

const FLAGS: [(&str, char); 8] = [
    ("hasIndices", 'd'),
    ("global", 'g'),
    ("ignoreCase", 'i'),
    ("multiline", 'm'),
    ("dotAll", 's'),
    ("unicode", 'u'),
    ("unicodeSets", 'v'),
    ("sticky", 'y'),
];

pub(super) fn getter(name: &str) -> bool {
    matches!(name, "flags" | "source") || FLAGS.iter().any(|(n, _)| *n == name)
}

#[derive(Debug, Clone)]
pub(super) struct Pattern {
    raw: Rc<[u16]>,
    flags: Rc<str>,
}

fn syntax() -> Fault {
    Fault::Native(NativeError::Syntax, "Invalid regular expression")
}
fn incompatible() -> Fault {
    Fault::Native(NativeError::Type, "Expected a regular expression")
}

fn escaped(raw: &[u16]) -> Vec<u16> {
    if raw.is_empty() {
        return "(?:)".encode_utf16().collect();
    }
    let mut text = Vec::new();
    let mut class = false;
    let mut slash = false;
    for &unit in raw {
        let line = match unit {
            10 => Some("n"),
            13 => Some("r"),
            8232 => Some("u2028"),
            8233 => Some("u2029"),
            _ => None,
        };
        if let Some(code) = line {
            if !slash {
                text.push(92)
            }
            text.extend(code.encode_utf16());
            slash = false;
            continue;
        }
        if !slash {
            match unit {
                91 => class = true,
                93 => class = false,
                47 if !class => text.push(92),
                _ => {}
            }
        }
        text.push(unit);
        slash = !slash && unit == 92;
    }
    text
}

impl Runtime {
    pub(super) fn is_regexp(&mut self, k: Key) -> Js<bool> {
        let value = self.get(k, &self.symbols.well_known("match")?.symbol_name())?;
        Ok(if value == V::Undefined {
            matches!(self.object(k)?.kind, ObjectKind::RegExp(_))
        } else {
            value.truth()
        })
    }

    pub(super) fn regexp_literal(&mut self, raw: &[u16]) -> Js<V> {
        let end = raw
            .iter()
            .rposition(|&u| u == 47)
            .filter(|&i| i > 0)
            .ok_or(Fault::Internal)?;
        let flags = String::from_utf16(&raw[end + 1..]).map_err(|_| syntax())?;
        self.new_regexp(
            raw[1..end].into(),
            flags,
            self.intrinsic("RegExp.prototype")?,
        )
    }

    // Constructor input is dynamic and can be much larger than a script.
    // Bound each syntax tree and account for each parse, including repeated
    // sticky execution during split.
    fn charge_pattern(&mut self, len: usize) -> Js<()> {
        self.interrupt()?;
        if len > self.limits.operands {
            return Err(Fault::Limit("regular expression size"));
        }
        if len > self.limits.instructions.saturating_sub(self.stats.steps) {
            return Err(Fault::Limit("instructions"));
        }
        self.stats.steps += len;
        Ok(())
    }
    fn new_regexp(&mut self, raw: Rc<[u16]>, flags: String, proto: Key) -> Js<V> {
        self.charge_pattern(raw.len())?;
        self.charge_text(raw.len() + flags.len())?;
        let (body, _) = outer_groups(&raw);
        check_nesting(body, flags.contains('v'))?;
        if flags.len() > 8
            || (flags.contains(['u', 'v']) && super::super::buffer_boundary_escape(&raw))
            || flags
                .chars()
                .any(|flag| !FLAGS.iter().any(|(_, f)| *f == flag))
        {
            return Err(syntax());
        }
        let arena = Allocator::default();
        let text = V::String(if body.len() == raw.len() {
            raw.clone()
        } else {
            body.into()
        })
        .display();
        LiteralParser::new(&arena, &text, Some(&flags), Default::default())
            .parse()
            .map_err(|_| syntax())?;
        let mut obj = JsObject::new(
            Some(proto),
            ObjectKind::RegExp(Pattern {
                raw,
                flags: flags.into(),
            }),
        );
        obj.insert(
            "lastIndex".into(),
            Property {
                writable: true,
                ..Property::fixed(V::Number(0.))
            },
        );
        Ok(V::Object(self.alloc(Cell::Object(obj))?))
    }
    fn regexp_constructor(&mut self, args: &[V], new: Option<Key>) -> Js<V> {
        let pattern = arg(args, 0);
        let mut flags = arg(args, 1);
        let mut source = pattern.clone();
        if let V::Object(k) = pattern {
            let regexp = self.is_regexp(k)?;
            if new.is_none()
                && regexp
                && flags == V::Undefined
                && self.get(k, "constructor")? == V::Object(self.intrinsic("RegExp")?)
            {
                return Ok(pattern);
            }
            if let ObjectKind::RegExp(re) = &self.object(k)?.kind {
                source = V::String(re.raw.clone());
                if flags == V::Undefined {
                    flags = V::text(&re.flags)
                }
            } else if regexp {
                source = self.get(k, "source")?;
                source.trace(&mut |key| self.temporary.push(key));
                if flags == V::Undefined {
                    flags = self.get(k, "flags")?
                }
            }
        }
        let proto = if let Some(target) = new
            && let V::Object(k) = self.get(target, "prototype")?
        {
            k
        } else {
            self.intrinsic("RegExp.prototype")?
        };
        let raw = if source == V::Undefined {
            Rc::from([])
        } else {
            self.units(source)?
        };
        let flags = if flags == V::Undefined {
            String::new()
        } else {
            self.text_value(flags)?.display()
        };
        self.new_regexp(raw, flags, proto)
    }
    fn escape_regexp(&mut self, input: V) -> Js<V> {
        let V::String(units) = input else {
            return Err(Fault::Native(
                NativeError::Type,
                "RegExp.escape requires a string",
            ));
        };
        let mut out = Vec::new();
        for point in char::decode_utf16(units.iter().copied()) {
            self.tick()?;
            let code = match point {
                Ok(c) if c.len_utf16() == 2 => {
                    self.append_units(&mut out, c.encode_utf16(&mut [0; 2]))?;
                    continue;
                }
                Ok(c) => c as u16,
                Err(lone) => lone.unpaired_surrogate(),
            };
            let ascii = u8::try_from(code).ok();
            let slash = u16::from(b'\\');
            if ascii.is_some_and(|c| br"^$\.*+?()[]{}|/".contains(&c)) {
                self.append_units(&mut out, &[slash, code])?;
            } else if (9..=13).contains(&code) {
                let control = b"tnvfr"[usize::from(code - 9)];
                self.append_units(&mut out, &[slash, u16::from(control)])?;
            } else if strings::whitespace(code)
                || (0xd800..=0xdfff).contains(&code)
                || ascii.is_some_and(|c| {
                    (out.is_empty() && c.is_ascii_alphanumeric())
                        || br#",-=<>#&!%:;@~'`""#.contains(&c)
                })
            {
                // A leading letter or digit can extend a preceding escape.
                let text = if code <= 255 {
                    format!("\\x{code:02x}")
                } else {
                    format!("\\u{code:04x}")
                };
                self.charge_text(text.len())?;
                out.extend(text.encode_utf16());
            } else {
                self.append_units(&mut out, &[code])?;
            }
        }
        Ok(V::String(out.into()))
    }

    pub(super) fn regexp_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "RegExp.escape" {
            return self.escape_regexp(arg(args, 0));
        }
        if id == "RegExp.species" {
            return Ok(this);
        }
        if id == "RegExp" {
            return self.regexp_constructor(args, new);
        }
        let key = this.key()?;
        if id == "RegExpStringIterator.prototype.next" {
            return self.regexp_next(key);
        }
        if id == "RegExp.prototype.matchAll" {
            return self.regexp_all(key, arg(args, 0));
        }
        let name = id
            .strip_prefix("RegExp.prototype.")
            .ok_or(Fault::Internal)?;
        if matches!(name, "replace" | "split") {
            let input = self.units(arg(args, 0))?;
            return if name == "replace" {
                self.regexp_replace(key, input, arg(args, 1))
            } else {
                self.regexp_split(key, input, arg(args, 1))
            };
        }
        if matches!(name, "match" | "search") {
            let input = self.units(arg(args, 0))?;
            return self.regexp_symbol(key, input, name);
        }
        if matches!(name, "test" | "exec") {
            return self.regexp_run(key, arg(args, 0), name == "test");
        }
        if name == "toString" {
            let source = self.get(key, "source")?;
            let source = self.text_value(source)?;
            let flags = self.get(key, "flags")?;
            let flags = self.text_value(flags)?;
            let text = self.concat(&V::text("/"), &source)?;
            let text = self.concat(&text, &V::text("/"))?;
            return self.concat(&text, &flags);
        }
        if name == "flags" {
            let mut flags = String::new();
            for (field, flag) in FLAGS {
                if self.get(key, field)?.truth() {
                    flags.push(flag)
                }
            }
            return Ok(V::text(&flags));
        }
        if key == self.intrinsic("RegExp.prototype")? {
            return Ok(if name == "source" {
                V::text("(?:)")
            } else {
                V::Undefined
            });
        }
        let ObjectKind::RegExp(pattern) = &self.object(key)?.kind else {
            return Err(incompatible());
        };
        if name == "source" {
            let text = escaped(&pattern.raw);
            self.charge_text(text.len())?;
            return Ok(V::String(text.into()));
        }
        let (_, flag) = FLAGS
            .iter()
            .find(|(field, _)| *field == name)
            .ok_or(Fault::Internal)?;
        Ok(V::Bool(pattern.flags.contains(*flag)))
    }
}

impl Runtime {
    fn write_last_index(&mut self, key: Key, n: usize) -> Js<()> {
        if !self.set(key, "lastIndex".into(), V::Number(n as f64))? {
            return Err(Fault::Native(NativeError::Type, "Cannot set lastIndex"));
        }
        Ok(())
    }
    fn regexp_run(&mut self, key: Key, value: V, test: bool) -> Js<V> {
        if !test && !matches!(self.object(key)?.kind, ObjectKind::RegExp(_)) {
            return Err(incompatible());
        }
        let input = self.units(value)?;
        if test {
            return Ok(V::Bool(self.regexp_exec(key, input)? != V::Null));
        }
        self.builtin_exec(key, input)
    }
    fn regexp_exec(&mut self, key: Key, input: Rc<[u16]>) -> Js<V> {
        let exec = self.get(key, "exec")?;
        if self.callable(&exec) {
            return match self.invoke(exec, V::Object(key), &[V::String(input)], false)? {
                v @ (V::Null | V::Object(_)) => Ok(v),
                _ => Err(incompatible()),
            };
        }
        self.builtin_exec(key, input)
    }
    fn builtin_exec(&mut self, key: Key, input: Rc<[u16]>) -> Js<V> {
        let ObjectKind::RegExp(re) = &self.object(key)?.kind else {
            return Err(incompatible());
        };
        let re = re.clone();
        let indexed = re.flags.contains(['g', 'y']);
        let last = self.get(key, "lastIndex")?;
        let offset = self.primitive(last, "number")?.number()? as usize;
        let Some(hit) = matcher::find(self, &re, &input, if indexed { offset } else { 0 })? else {
            if indexed {
                self.write_last_index(key, 0)?
            }
            return Ok(V::Null);
        };
        let (start, end) = hit.ranges[0].ok_or(Fault::Internal)?;
        if indexed {
            self.write_last_index(key, end)?
        }
        let result = self.match_array(&hit, &input, Some(start))?;
        if re.flags.contains('d') {
            let indices = self.match_array(&hit, &input, None)?;
            self.property(result, "indices".into(), V::Object(indices))?;
        }
        Ok(V::Object(result))
    }
    fn match_array(
        &mut self,
        hit: &matcher::Hit,
        input: &Rc<[u16]>,
        start: Option<usize>,
    ) -> Js<Key> {
        let array = self.array()?;
        let groups = if hit.names.iter().any(Option::is_some) {
            Some(self.ordinary(None)?)
        } else {
            None
        };
        for (i, range) in hit.ranges.iter().enumerate() {
            let v = match *range {
                None => V::Undefined,
                Some((a, b)) if start.is_none() => {
                    self.array_of([V::Number(a as f64), V::Number(b as f64)])?
                }
                Some((a, b)) => {
                    self.charge_text(b - a)?;
                    V::String(input[a..b].into())
                }
            };
            self.property(array, i.to_string().into(), v.clone())?;
            if let Some(k) = groups
                && i > 0
                && let Some(name) = &hit.names[i - 1]
                && (range.is_some() || !self.has(k, name)?)
            {
                self.property(k, name.as_str().into(), v)?;
            }
        }
        if let Some(start) = start {
            self.property(array, "index".into(), V::Number(start as f64))?;
            self.property(array, "input".into(), V::String(input.clone()))?;
        }
        self.property(
            array,
            "groups".into(),
            groups.map_or(V::Undefined, V::Object),
        )?;
        Ok(array)
    }
}

impl Runtime {
    pub(super) fn string_regexp(&mut self, name: &str, this: V, pattern: V) -> Js<V> {
        let field = self.symbols.well_known(name)?.symbol_name();
        if let V::Object(object) = pattern {
            if name == "matchAll" && self.is_regexp(object)? {
                let flags = self.get(object, "flags")?;
                if flags.nullish() || !self.units(flags)?.contains(&103) {
                    return Err(Fault::Native(
                        NativeError::Type,
                        "Expected a global regular expression",
                    ));
                }
            }
            let hook = self.get(object, &field)?;
            if !hook.nullish() {
                return self.invoke(hook, pattern, &[this], false);
            }
        }
        let input = self.text_value(this)?;
        let raw = if pattern == V::Undefined {
            Rc::from([])
        } else {
            self.units(pattern)?
        };
        let flags = if name == "matchAll" { "g" } else { "" };
        let re = self.new_regexp(raw, flags.into(), self.intrinsic("RegExp.prototype")?)?;
        let hook = self.get(re.key()?, &field)?;
        self.invoke(hook, re, &[input], false)
    }
    fn regexp_symbol(&mut self, key: Key, input: Rc<[u16]>, name: &str) -> Js<V> {
        if name == "search" {
            let old = self.get(key, "lastIndex")?;
            old.trace(&mut |k| self.temporary.push(k));
            if !object::same(&old, &V::Number(0.)) {
                self.write_last_index(key, 0)?
            }
            let result = self.regexp_exec(key, input)?;
            result.trace(&mut |k| self.temporary.push(k));
            if !object::same(&self.get(key, "lastIndex")?, &old)
                && !self.set(key, "lastIndex".into(), old)?
            {
                return Err(incompatible());
            }
            return if result == V::Null {
                Ok(V::Number(-1.))
            } else {
                self.get(result.key()?, "index")
            };
        }
        let flags = self.get(key, "flags")?;
        let flags = self.units(flags)?;
        if !flags.contains(&103) {
            return self.regexp_exec(key, input);
        }
        let unicode = flags.contains(&117) || flags.contains(&118);
        self.write_last_index(key, 0)?;
        let array = self.array()?;
        let mut count = 0;
        loop {
            self.tick()?;
            let mark = self.temporary.len();
            let result = self.regexp_exec(key, input.clone())?;
            if result == V::Null {
                return Ok(if count == 0 {
                    V::Null
                } else {
                    V::Object(array)
                });
            }
            let first = self.get(result.key()?, "0")?;
            let text = self.units(first)?;
            if text.is_empty() {
                self.advance_empty(key, &input, unicode)?;
            }
            self.property(array, count.to_string().into(), V::String(text))?;
            count += 1;
            self.temporary.truncate(mark);
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Matches {
    pub matcher: Key,
    input: Rc<[u16]>,
    global: bool,
    unicode: bool,
}

impl Runtime {
    fn regexp_all(&mut self, key: Key, value: V) -> Js<V> {
        let input = self.units(value)?;
        let ctor = self.regexp_species(key)?;
        let flags = self.get(key, "flags")?;
        let flags = self.units(flags)?;
        let matcher = self
            .invoke(
                V::Object(ctor),
                V::Undefined,
                &[V::Object(key), V::String(flags.clone())],
                true,
            )?
            .key()?;
        let last = self.get(key, "lastIndex")?;
        let n = self.primitive(last, "number")?.number()?;
        let index = if n.is_nan() || n <= 0. {
            0.
        } else {
            n.trunc().min(9007199254740991.)
        };
        if !self.set(matcher, "lastIndex".into(), V::Number(index))? {
            return Err(incompatible());
        }
        let iter = Matches {
            matcher,
            input,
            global: flags.contains(&103),
            unicode: flags.contains(&117) || flags.contains(&118),
        };
        let obj = JsObject::new(
            Some(self.intrinsic("RegExpStringIterator.prototype")?),
            ObjectKind::Matches(Some(iter)),
        );
        Ok(V::Object(self.alloc(Cell::Object(obj))?))
    }
    fn regexp_next(&mut self, key: Key) -> Js<V> {
        let ObjectKind::Matches(slot) = &self.object(key)?.kind else {
            return Err(incompatible());
        };
        let mut value = V::Undefined;
        if let Some(iter) = slot.clone() {
            // A user-defined exec can call next again and exhaust this iterator.
            self.temporary.push(iter.matcher);
            let result = self.regexp_exec(iter.matcher, iter.input.clone())?;
            if result == V::Null || !iter.global {
                self.object_mut(key)?.kind = ObjectKind::Matches(None);
            } else {
                let first = self.get(result.key()?, "0")?;
                if self.units(first)?.is_empty() {
                    self.advance_empty(iter.matcher, &iter.input, iter.unicode)?;
                }
            }
            if result != V::Null {
                value = result
            }
        }
        let done = value == V::Undefined;
        let result = self.plain()?;
        self.property(result, "value".into(), value)?;
        self.property(result, "done".into(), V::Bool(done))?;
        Ok(V::Object(result))
    }
}

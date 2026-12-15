//! RegExp objects preserve their original UTF-16 pattern independently of
//! the escaped source text exposed by the prototype getter.
use super::*;
use builtin::arg;
use oxc_allocator::Allocator;
use oxc_regular_expression::LiteralParser;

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

    fn new_regexp(&mut self, raw: Rc<[u16]>, flags: String, proto: Key) -> Js<V> {
        self.charge_text(raw.len() + flags.len())?;
        // Limit parser recursion independently of the VM's call depth. Count
        // potential group and class starts conservatively, even in escapes.
        if raw
            .iter()
            .filter(|&&unit| matches!(unit, 40 | 91))
            .take(33)
            .count()
            > 32
        {
            return Err(Fault::Limit("regular expression groups and classes"));
        }
        if flags.len() > 8
            || flags
                .chars()
                .any(|flag| !FLAGS.iter().any(|(_, f)| *f == flag))
        {
            return Err(syntax());
        }
        let arena = Allocator::default();
        let text = V::String(raw.clone()).display();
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
    pub(super) fn regexp_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "RegExp" {
            return self.regexp_constructor(args, new);
        }
        let key = this.key()?;
        let name = id
            .strip_prefix("RegExp.prototype.")
            .ok_or(Fault::Internal)?;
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

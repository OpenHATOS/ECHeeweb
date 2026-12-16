//! Serialization snapshots keys when entering a container, but reads each
//! value only when its turn arrives. A replacer can change later properties.
use super::*;
use std::collections::HashSet;

struct Frame {
    holder: Key,
    array: bool,
    names: Rc<[Rc<str>]>,
    len: usize,
    index: usize,
    emitted: bool,
}

fn bigint() -> Fault {
    Fault::Native(NativeError::Type, "Cannot serialize BigInt")
}
fn circular() -> Fault {
    Fault::Native(NativeError::Type, "Circular JSON structure")
}

impl Runtime {
    fn json_list(&mut self, v: &V) -> Js<Option<Rc<[Rc<str>]>>> {
        if self.callable(v) || !self.is_array(v)? {
            return Ok(None);
        }
        let k = v.key()?;
        let len = self.json_length(k)?;
        let mut seen = HashSet::new();
        let mut fields = Vec::new();
        for i in 0..len {
            self.tick()?;
            let item = self.get(k, &i.to_string())?;
            let include = match &item {
                V::String(_) | V::Number(_) => true,
                V::Object(k) => matches!(
                    self.object(*k)?.kind,
                    ObjectKind::Boxed(V::String(_) | V::Number(_))
                ),
                _ => false,
            };
            if include {
                let field: Rc<str> = self.text_value(item)?.property_key()?.into();
                if seen.insert(field.clone()) {
                    fields.push(field)
                }
            }
        }
        Ok(Some(fields.into()))
    }
    fn json_gap(&mut self, mut space: V) -> Js<Vec<u16>> {
        if let V::Object(k) = space {
            space = match self.object(k)?.kind {
                ObjectKind::Boxed(V::String(_)) => self.text_value(space)?,
                ObjectKind::Boxed(V::Number(_)) => {
                    V::Number(self.primitive(space, "number")?.number()?)
                }
                _ => V::Undefined,
            };
        }
        Ok(match space {
            V::String(s) => s[..10.min(s.len())].to_vec(),
            V::Number(n) => vec![32; (n as usize).min(10)],
            _ => vec![],
        })
    }
    fn json_value(&mut self, holder: Key, name: &str, replacer: &V) -> Js<V> {
        let mut v = self.get(holder, name)?;
        let key = self.key_value(name)?;
        if matches!(v, V::Object(_) | V::Big(_)) {
            let obj = self.box_value(v.clone())?;
            let to_json = self.get_with_receiver(obj, "toJSON", v.clone())?;
            if self.callable(&to_json) {
                v = self.invoke(to_json, v, std::slice::from_ref(&key), false)?;
            }
        }
        if self.callable(replacer) {
            v = self.invoke(replacer.clone(), V::Object(holder), &[key, v], false)?
        }
        if let V::Object(k) = v {
            match &self.object(k)?.kind {
                ObjectKind::Boxed(V::String(_)) => return self.text_value(v),
                ObjectKind::Boxed(V::Number(_)) => {
                    return Ok(V::Number(self.primitive(v, "number")?.number()?));
                }
                ObjectKind::Boxed(b @ (V::Big(_) | V::Bool(_))) => return Ok(b.clone()),
                _ => {}
            }
        }
        Ok(v)
    }
    fn json_quote(&mut self, out: &mut Vec<u16>, s: &[u16]) -> Js<()> {
        const HEX: &[u8] = b"0123456789abcdef";
        self.append_units(out, &[34])?;
        let mut begin = 0;
        let mut i = 0;
        while i < s.len() {
            if i % 1024 == 0 {
                self.tick()?
            }
            let unit = s[i];
            let short = match unit {
                8 => 98,
                9 => 116,
                10 => 110,
                12 => 102,
                13 => 114,
                34 | 92 => unit,
                0xd800..=0xdbff if matches!(s.get(i + 1), Some(0xdc00..=0xdfff)) => {
                    i += 2;
                    continue;
                }
                0..=31 | 0xd800..=0xdfff => 0,
                _ => {
                    i += 1;
                    continue;
                }
            };
            self.append_units(out, &s[begin..i])?;
            if short != 0 {
                self.append_units(out, &[92, short])?
            } else {
                let digit = |shift: u32| HEX[((unit >> shift) & 15) as usize] as u16;
                self.append_units(out, &[92, 117, digit(12), digit(8), digit(4), digit(0)])?;
            }
            i += 1;
            begin = i;
        }
        self.append_units(out, &s[begin..])?;
        self.append_units(out, &[34])
    }
    fn json_indent(&mut self, out: &mut Vec<u16>, gap: &[u16], level: usize) -> Js<()> {
        if !gap.is_empty() {
            self.append_units(out, &[10])?;
            for _ in 0..level {
                self.append_units(out, gap)?
            }
        }
        Ok(())
    }
    pub(super) fn stringify_json(&mut self, value: V, replacer: V, space: V) -> Js<V> {
        let list = self.json_list(&replacer)?;
        let gap = self.json_gap(space)?;
        let holder = self.json_holder(value)?;
        let mut stack: Vec<Frame> = Vec::new();
        let mut path = HashSet::new();
        let mut out = Vec::new();
        let mut slots = 0;
        let mut root = true;
        loop {
            self.tick()?;
            let level = stack.len();
            let (key, name) = if let Some(frame) = stack.last_mut() {
                if frame.index == frame.len {
                    let frame = stack.pop().ok_or(Fault::Internal)?;
                    path.remove(&frame.holder);
                    if list.is_none() {
                        slots -= frame.names.len()
                    }
                    if frame.emitted {
                        self.json_indent(&mut out, &gap, level - 1)?
                    }
                    self.append_units(&mut out, &[if frame.array { 93 } else { 125 }])?;
                    continue;
                }
                let name = if frame.array {
                    frame.index.to_string().into()
                } else {
                    frame.names[frame.index].clone()
                };
                frame.index += 1;
                (frame.holder, name)
            } else if root {
                root = false;
                (holder, Rc::from(""))
            } else {
                break;
            };
            let mut v = self.json_value(key, &name, &replacer)?;
            if self.callable(&v) || matches!(v, V::Undefined | V::Symbol(_)) {
                match stack.last() {
                    None => return Ok(V::Undefined),
                    Some(f) if f.array => v = V::Null,
                    _ => continue,
                }
            }
            if let Some(frame) = stack.last_mut() {
                if frame.emitted {
                    self.append_units(&mut out, &[44])?
                }
                frame.emitted = true;
                self.json_indent(&mut out, &gap, level)?;
                if !frame.array {
                    let V::String(field) = self.key_value(&name)? else {
                        return Err(Fault::Internal);
                    };
                    self.json_quote(&mut out, &field)?;
                    self.append_units(&mut out, if gap.is_empty() { &[58] } else { &[58, 32] })?;
                }
            }
            match v {
                V::Null => self.append_units(&mut out, &[110, 117, 108, 108])?,
                V::Bool(true) => self.append_units(&mut out, &[116, 114, 117, 101])?,
                V::Bool(false) => self.append_units(&mut out, &[102, 97, 108, 115, 101])?,
                V::Number(n) => {
                    let mut buffer = ryu_js::Buffer::new();
                    let text = if n.is_finite() {
                        buffer.format(n)
                    } else {
                        "null"
                    };
                    self.append_units(&mut out, &text.encode_utf16().collect::<Vec<_>>())?;
                }
                V::String(s) => self.json_quote(&mut out, &s)?,
                V::Big(_) => return Err(bigint()),
                V::Object(k) => {
                    if let ObjectKind::RawJson(text) = &self.object(k)?.kind {
                        let raw = text.clone();
                        self.append_units(&mut out, &raw)?;
                        continue;
                    }
                    if !path.insert(k) {
                        return Err(circular());
                    }
                    if level >= self.limits.frames {
                        return Err(depth());
                    }
                    self.temporary.push(k);
                    let array = self.is_array(&v)?;
                    let (names, len) = if array {
                        (Rc::from([]), self.json_length(k)?)
                    } else {
                        let names = if let Some(names) = &list {
                            names.clone()
                        } else {
                            let names = self.json_names(k)?;
                            slots += names.len();
                            if slots > self.limits.operands {
                                return Err(Fault::Limit("JSON property names"));
                            }
                            names.into()
                        };
                        let len = names.len();
                        (names, len)
                    };
                    self.append_units(&mut out, &[if array { 91 } else { 123 }])?;
                    stack.push(Frame {
                        holder: k,
                        array,
                        names,
                        len,
                        index: 0,
                        emitted: false,
                    });
                }
                _ => return Err(Fault::Internal),
            }
        }
        Ok(V::String(out.into()))
    }
}

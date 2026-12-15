//! JSON operations use UTF-16 throughout and explicit stacks for structures
//! supplied by scripts. Revivers observe live properties in postorder.
use super::*;
use builtin::arg;
use lexer::Token;
use std::ops::Range;
mod lexer;
mod stringify;

fn syntax() -> Fault {
    Fault::Native(NativeError::Syntax, "Invalid JSON text")
}
fn depth() -> Fault {
    Fault::Limit("JSON nesting")
}
fn whitespace(c: u16) -> bool {
    matches!(c, 9 | 10 | 13 | 32)
}

type Sources = HashMap<(Key, Rc<str>), (V, Range<usize>)>;

struct Container {
    key: Key,
    array: bool,
    count: usize,
}

struct Visit {
    holder: Key,
    name: Rc<str>,
    value: V,
    original: bool,
    children: Vec<Rc<str>>,
    index: usize,
}

impl Runtime {
    pub(super) fn json_builtin(&mut self, name: &str, args: &[V]) -> Js<V> {
        let first = arg(args, 0);
        match name {
            "parse" => {
                let input = self.units(first)?;
                self.parse_json(&input, arg(args, 1))
            }
            "stringify" => self.stringify_json(first, arg(args, 1), arg(args, 2)),
            "rawJSON" => {
                let input = self.units(first)?;
                let mut pos = 0;
                let token = lexer::next(&input, &mut pos).map_err(|_| syntax())?;
                if pos != input.len()
                    || !matches!(
                        token,
                        Token::String(_) | Token::Number(_) | Token::Bool(_) | Token::Null
                    )
                {
                    return Err(syntax());
                }
                let mut obj = JsObject::new(None, ObjectKind::RawJson(input.clone()));
                self.charge_slot("rawJSON")?;
                obj.insert(
                    "rawJSON".into(),
                    Property {
                        enumerable: true,
                        ..Property::fixed(V::String(input))
                    },
                );
                obj.extensible = false;
                Ok(V::Object(self.alloc(Cell::Object(obj))?))
            }
            "isRawJSON" => Ok(V::Bool(
                matches!(first,V::Object(k) if matches!(self.object(k)?.kind,ObjectKind::RawJson(_))),
            )),
            _ => Err(Fault::Internal),
        }
    }
    fn json_names(&mut self, key: Key) -> Js<Vec<Rc<str>>> {
        let mut fields = Vec::new();
        for name in self.own_keys(key)? {
            self.tick()?;
            if self.symbols.resolve(&name).is_none() && self.enumerable(key, &name)? {
                fields.push(name);
            }
        }
        Ok(fields)
    }
    fn json_length(&mut self, key: Key) -> Js<usize> {
        let v = self.get(key, "length")?;
        let n = self.primitive(v, "number")?.number()? as usize;
        if n > self.limits.operands {
            return Err(Fault::Limit("JSON array length"));
        }
        Ok(n)
    }
    fn json_holder(&mut self, v: V) -> Js<Key> {
        let holder = self.plain()?;
        self.property(holder, "".into(), v)?;
        Ok(holder)
    }
    fn json_token(&mut self, input: &[u16], pos: &mut usize) -> Js<(usize, Token)> {
        self.tick()?;
        while input.get(*pos).copied().is_some_and(whitespace) {
            *pos += 1
        }
        let start = *pos;
        let token = lexer::next(input, pos).map_err(|_| syntax())?;
        Ok((start, token))
    }
    fn parse_json(&mut self, input: &[u16], reviver: V) -> Js<V> {
        let revive = self.callable(&reviver);
        let root = self.plain()?;
        let mut sources = Sources::new();
        let mut stack: Vec<Container> = Vec::new();
        let mut pos = 0;
        let mut complete = false;
        loop {
            let (mut start, mut token) = self.json_token(input, &mut pos)?;
            let (holder, name) = if let Some(frame) = stack.last_mut() {
                let closes = matches!(
                    (&token, frame.array),
                    (Token::CloseArray, true) | (Token::CloseObject, false)
                );
                if closes {
                    stack.pop();
                    continue;
                }
                if frame.count > 0 {
                    if !matches!(token, Token::Comma) {
                        return Err(syntax());
                    }
                    (start, token) = self.json_token(input, &mut pos)?;
                }
                let name: Rc<str> = if frame.array {
                    frame.count.to_string().into()
                } else {
                    let Token::String(units) = token else {
                        return Err(syntax());
                    };
                    let name = V::String(units.into()).property_key()?;
                    if !matches!(self.json_token(input, &mut pos)?.1, Token::Colon) {
                        return Err(syntax());
                    }
                    (start, token) = self.json_token(input, &mut pos)?;
                    name.into()
                };
                frame.count += 1;
                (frame.key, name)
            } else if complete {
                if !matches!(token, Token::End) {
                    return Err(syntax());
                }
                break;
            } else {
                complete = true;
                (root, Rc::from(""))
            };
            let value = match token {
                Token::OpenArray | Token::OpenObject => {
                    if stack.len() >= self.limits.frames {
                        return Err(depth());
                    }
                    let array = matches!(token, Token::OpenArray);
                    let key = if array { self.array()? } else { self.plain()? };
                    stack.push(Container {
                        key,
                        array,
                        count: 0,
                    });
                    V::Object(key)
                }
                Token::String(s) => {
                    self.charge_text(s.len())?;
                    V::String(s.into())
                }
                Token::Number(n) => V::Number(n),
                Token::Bool(b) => V::Bool(b),
                Token::Null => V::Null,
                _ => return Err(syntax()),
            };
            if revive {
                sources.insert((holder, name.clone()), (value.clone(), start..pos));
            }
            self.property(holder, name, value)?;
        }
        if revive {
            self.revive_json(root, reviver, input, sources)
        } else {
            self.get(root, "")
        }
    }
    fn revive_json(&mut self, root: Key, reviver: V, input: &[u16], sources: Sources) -> Js<V> {
        let mut stack: Vec<Visit> = Vec::new();
        let mut pending = Some((root, Rc::from(""), true));
        let mut slots = 0;
        loop {
            self.tick()?;
            if let Some((holder, name, original)) = pending.take() {
                if stack.len() >= self.limits.frames {
                    return Err(depth());
                }
                let value = self.get(holder, &name)?;
                value.trace(&mut |k| self.temporary.push(k));
                let original = original
                    && sources
                        .get(&(holder, name.clone()))
                        .is_some_and(|(v, _)| object::same(&value, v));
                let children = if let V::Object(key) = value {
                    if self.is_array(&value)? {
                        let len = self.json_length(key)?;
                        (0..len).map(|i| i.to_string().into()).collect()
                    } else {
                        self.json_names(key)?
                    }
                } else {
                    Vec::new()
                };
                slots += children.len();
                if slots > self.limits.operands {
                    return Err(Fault::Limit("JSON property names"));
                }
                stack.push(Visit {
                    holder,
                    name,
                    value,
                    original,
                    children,
                    index: 0,
                });
            }
            let frame = stack.last_mut().ok_or(Fault::Internal)?;
            if let Some(child) = frame.children.get(frame.index) {
                frame.index += 1;
                pending = Some((frame.value.key()?, child.clone(), frame.original));
                continue;
            }
            let frame = stack.pop().ok_or(Fault::Internal)?;
            slots -= frame.children.len();
            let context = self.plain()?;
            if frame.original && !matches!(frame.value, V::Object(_)) {
                let (_, range) = sources
                    .get(&(frame.holder, frame.name.clone()))
                    .ok_or(Fault::Internal)?;
                let text = self.copied(&input[range.clone()])?;
                self.property(context, "source".into(), text)?;
            }
            let key = self.key_value(&frame.name)?;
            let v = self.invoke(
                reviver.clone(),
                V::Object(frame.holder),
                &[key, frame.value, V::Object(context)],
                false,
            )?;
            if stack.is_empty() {
                return Ok(v);
            }
            if v == V::Undefined {
                self.delete_property(frame.holder, &frame.name)?;
            } else {
                self.define_own(frame.holder, frame.name, Property::data(v))?;
            }
        }
    }
}

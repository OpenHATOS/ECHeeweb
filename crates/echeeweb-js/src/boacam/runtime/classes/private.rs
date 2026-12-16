//! Each class evaluation allocates a fresh identity for each private name.
//! Only the lexical environment and internal private tables hold these keys.
use super::*;

pub(super) fn private_name(unit: &Bytecode, id: u32) -> Option<String> {
    let Op::Constant(i) = unit.blocks()[id as usize].code.first()?.op else {
        return None;
    };
    match &unit.constants()[i as usize] {
        Constant::Private(name) => Some(format!("#{name}")),
        _ => None,
    }
}

fn invalid() -> Fault {
    Fault::Native(NativeError::Type, "Invalid private element access")
}

#[derive(Debug, Default)]
pub(super) struct PrivateMethods(HashMap<Key, Property>);
impl Trace for PrivateMethods {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        for (key, p) in &self.0 {
            visit(*key);
            p.value.trace(visit);
            if let Some((get, set)) = &p.access {
                get.trace(visit);
                set.trace(visit)
            }
        }
    }
}
impl PrivateMethods {
    pub(super) fn add(&mut self, token: Key, kind: Method, method: Key) {
        let value = V::Object(method);
        if matches!(kind, Method::Get | Method::Set) {
            let mut pair = self
                .0
                .remove(&token)
                .and_then(|p| p.access)
                .unwrap_or((V::Undefined, V::Undefined));
            if kind == Method::Get {
                pair.0 = value
            } else {
                pair.1 = value
            }
            self.0.insert(token, Property::accessor(pair.0, pair.1));
        } else {
            self.0.insert(token, Property::fixed(value));
        }
    }
    pub(super) fn install(&self, rt: &mut Runtime, target: Key) -> Js<()> {
        if !self.0.is_empty() {
            rt.check_private_extensibility(target)?;
        }
        for (token, p) in &self.0 {
            rt.tick()?;
            rt.add_private(target, *token, p.clone())?;
        }
        Ok(())
    }
}

impl Runtime {
    /// Opt in to the Stage 3 private element restriction for proposal tests.
    /// See <https://tc39.es/proposal-nonextensible-applies-to-private/>.
    pub fn enable_private_extensibility_proposal(&mut self) {
        self.private_extensibility = true;
    }
    pub(super) fn check_private_extensibility(&mut self, target: Key) -> Js<()> {
        if self.private_extensibility && !self.extensible(target)? {
            return Err(invalid());
        }
        Ok(())
    }

    pub(super) fn add_private(&mut self, target: Key, token: Key, p: Property) -> Js<()> {
        let obj = self.object(target)?;
        // Private elements do not use the ordinary property table.
        if obj.private.contains_key(&token) {
            return Err(invalid());
        }
        self.charge_slot("")?;
        self.object_mut(target)?.private.insert(token, p);
        Ok(())
    }

    fn private_token(&self, f: &Frame, index: usize) -> Js<Key> {
        let name = private_name(&f.unit, f.arg(index)?).ok_or(Fault::Internal)?;
        self.class_slot(f.env, &name)?.key()
    }
    pub(in super::super) fn private_member(&mut self, f: &mut Frame, optional: bool) -> Js<Move> {
        if f.phase == 0 {
            return f.eval(0, 1);
        }
        let base = self.read(f.take()?)?;
        if optional && base.nullish() {
            return Err(Fault::ShortCircuit);
        }
        // Delay the brand check until GetValue or PutValue. A simple
        // assignment must run the right hand side before that check.
        let token = self.private_token(f, 1)?;
        f.result(V::Private {
            owner: base.key().ok(),
            token,
        })
    }
    pub(in super::super) fn private_in(&mut self, f: &mut Frame) -> Js<Move> {
        if f.phase == 0 {
            return f.eval(1, 1);
        }
        let base = self.read(f.take()?)?.key()?;
        let token = self.private_token(f, 0)?;
        f.result(V::Bool(self.object(base)?.private.contains_key(&token)))
    }
    pub(in super::super) fn read_private(&mut self, owner: Option<Key>, token: Key) -> Js<V> {
        let k = owner.ok_or_else(invalid)?;
        let p = self.object(k)?.private.get(&token).ok_or_else(invalid)?;
        if let Some((get, _)) = &p.access {
            if *get == V::Undefined {
                return Err(invalid());
            }
            return self.invoke(get.clone(), V::Object(k), &[], false);
        }
        Ok(p.value.clone())
    }
    pub(in super::super) fn write_private(
        &mut self,
        owner: Option<Key>,
        token: Key,
        v: V,
    ) -> Js<()> {
        let k = owner.ok_or_else(invalid)?;
        let p = self
            .object_mut(k)?
            .private
            .get_mut(&token)
            .ok_or_else(invalid)?;
        if let Some((_, set)) = &p.access {
            if *set == V::Undefined {
                return Err(invalid());
            }
            let setter = set.clone();
            self.invoke(setter, V::Object(k), &[v], false)?;
        } else if p.writable {
            p.value = v
        } else {
            return Err(invalid());
        }
        Ok(())
    }
}

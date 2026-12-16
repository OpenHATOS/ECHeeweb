//! Class definition evaluation and instance element initialization.
use super::*;
use oxc_ast::ast::MethodDefinitionKind as Method;
use vm::{action, child};

// Internal environment slots cannot be spelled by JavaScript identifiers.
// Arrows share them with their enclosing method, even after it returns.
pub(super) const HOME: &str = "\0home";
pub(super) const THIS: &str = "\0this";
pub(super) const CONSTRUCTOR: &str = "\0constructor";

#[derive(Debug)]
pub(super) struct Class {
    pub derived: bool,
    pub default: bool,
    fields: Vec<Element>,
}
#[derive(Debug)]
enum Element {
    Field {
        key: Rc<str>,
        symbol: Option<Key>,
        init: Option<u32>,
    },
    Block(u32),
}
impl Trace for Class {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        for field in &self.fields {
            if let Element::Field {
                symbol: Some(k), ..
            } = field
            {
                visit(*k)
            }
        }
    }
}
pub(super) fn needs_new() -> Fault {
    Fault::Native(NativeError::Type, "Class constructor requires new")
}
pub(super) fn is_super(f: &Frame) -> Js<bool> {
    Ok(matches!(
        f.unit.blocks()[f.arg(0)? as usize].code[0].op,
        Op::Apply {
            operation: Operation::Super,
            ..
        }
    ))
}

impl Runtime {
    pub(super) fn class_slot(&self, mut env: Key, name: &str) -> Js<V> {
        while env != self.global {
            let e = self.environment(env)?;
            if let Some(slot) = e.slots.get(name) {
                return Ok(slot.value.clone());
            }
            env = e.outer.ok_or(Fault::Internal)?;
        }
        Err(Fault::Native(
            NativeError::Reference,
            "Missing method context",
        ))
    }
    pub(super) fn method_scope(&mut self, env: Key, home: Key) -> Js<Key> {
        let scope = self.extend(env)?;
        self.temporary.push(scope);
        self.define(scope, HOME.into(), V::Object(home), false, false)?;
        Ok(scope)
    }
    fn inheritance(&mut self, f: &Frame, extends: bool, named: bool) -> Js<(Key, Option<Key>)> {
        let function = self.intrinsic("Function.prototype")?;
        if !extends {
            return Ok((function, Some(self.intrinsic("Object.prototype")?)));
        }
        let parent = self.pattern_expression(f.frame(f.arg(usize::from(named))?), true)?;
        if parent == V::Null {
            return Ok((function, None));
        }
        let ctor = parent.key()?;
        if !self.constructor(ctor) {
            return Err(Fault::Native(NativeError::Type, "Invalid superclass"));
        }
        let proto = match self.get(ctor, "prototype")? {
            V::Null => None,
            p => Some(p.key()?),
        };
        Ok((ctor, proto))
    }
    pub(super) fn evaluate_class(
        &mut self,
        f: &mut Frame,
        declaration: bool,
        named: bool,
        extends: bool,
    ) -> Js<Move> {
        let outer = f.env;
        let name = if named {
            functions::binding(&f.unit, f.arg(0)?)?
        } else {
            f.inferred_name.clone().unwrap_or_else(|| Rc::from(""))
        };
        let scope = self.extend(outer)?;
        self.temporary.push(scope);
        f.env = scope;
        if named {
            self.define(scope, name.clone(), V::Uninitialized, false, true)?
        }
        let (parent, base) = self.inheritance(f, extends, named)?;
        let proto = self.ordinary(base)?;
        self.temporary.push(proto);
        let body = f.arg(usize::from(named) + usize::from(extends))?;
        let Some((Action::ClassBody, count)) = action(&f.unit, body) else {
            return Err(Fault::Internal);
        };
        let mut ctor = None;
        for i in 0..count {
            self.tick()?;
            let node = child(&f.unit, body, i)?;
            if matches!(
                action(&f.unit, node),
                Some((
                    Action::Method {
                        kind: Method::Constructor,
                        ..
                    },
                    _
                ))
            ) {
                ctor = Some(child(&f.unit, node, 1)?);
                break;
            }
        }
        let mut instance = f.frame(body);
        instance.env = self.method_scope(scope, proto)?;
        let class = if let Some(id) = ctor {
            self.make_closure(&instance, id, false, true)?.key()?
        } else {
            self.alloc(Cell::Function {
                unit: f.unit.clone(),
                id: f.id,
                env: instance.env,
                receiver: None,
                properties: JsObject::new(Some(parent), ObjectKind::Ordinary),
            })?
        };
        self.temporary.push(class);
        self.object_mut(class)?.proto = Some(parent);
        if ctor.is_none() {
            self.function_metadata(class, 0., V::text(&name))?
        } else {
            self.define_own(
                class,
                "name".into(),
                Property {
                    configurable: true,
                    ..Property::fixed(V::text(&name))
                },
            )?;
        }
        self.define_own(class, "prototype".into(), Property::fixed(V::Object(proto)))?;
        self.define_own(
            proto,
            "constructor".into(),
            Property::hidden(V::Object(class)),
        )?;
        let mut statics = f.frame(body);
        statics.env = self.method_scope(scope, class)?;
        statics.receiver = V::Object(class);
        statics.new_target = V::Undefined;
        let mut fields = Vec::new();
        let mut initializers = Vec::new();
        // Compute keys and install all methods before static initializers.
        for i in 0..count {
            self.tick()?;
            let node = child(&f.unit, body, i)?;
            let (op, arity) = action(&f.unit, node).ok_or(Fault::Internal)?;
            let static_member = match op {
                Action::StaticBlock => {
                    initializers.push(Element::Block(node));
                    continue;
                }
                Action::Method {
                    kind: Method::Constructor,
                    ..
                } => continue,
                Action::Method { is_static, .. } | Action::Field { is_static, .. } => *is_static,
                _ => return Err(Fault::Unsupported("class element")),
            };
            let key_expr = child(&f.unit, node, 0)?;
            if let Op::Constant(n) = f.unit.blocks()[key_expr as usize].code[0].op
                && matches!(f.unit.constants()[n as usize], Constant::Private(_))
            {
                return Err(Fault::Unsupported("private class element"));
            }
            let value = self.pattern_expression(f.frame(key_expr), true)?;
            let key: Rc<str> = self.primitive(value, "string")?.property_key()?.into();
            let symbol = self.symbols.resolve(&key);
            self.temporary.extend(symbol);
            let (frame, home, list) = if static_member {
                (&statics, class, &mut initializers)
            } else {
                (&instance, proto, &mut fields)
            };
            if let Action::Method { kind, .. } = op {
                let method = self
                    .make_closure(frame, child(&f.unit, node, 1)?, false, true)?
                    .key()?;
                self.install_method(home, key, *kind, method, false)?;
            } else {
                self.charge_slot(&key)?;
                list.push(Element::Field {
                    key,
                    symbol,
                    init: if arity == 2 {
                        Some(child(&f.unit, node, 1)?)
                    } else {
                        None
                    },
                });
            }
        }
        self.object_mut(class)?.kind = ObjectKind::Class(Rc::new(Class {
            default: ctor.is_none(),
            derived: extends,
            fields,
        }));
        if named {
            self.define(scope, name.clone(), V::Object(class), false, true)?
        }
        self.run_elements(&statics, class, &initializers)?;
        if declaration {
            self.define(outer, name, V::Object(class), true, true)?;
            f.result(V::Empty)
        } else {
            f.result(V::Object(class))
        }
    }

    pub(super) fn install_method(
        &mut self,
        home: Key,
        key: Rc<str>,
        kind: Method,
        method: Key,
        enumerable: bool,
    ) -> Js<()> {
        let mut units: Vec<u16> = match kind {
            Method::Get => "get ",
            Method::Set => "set ",
            _ => "",
        }
        .encode_utf16()
        .collect();
        match self.key_value(&key)? {
            V::String(s) => units.extend_from_slice(&s),
            V::Symbol(k) => {
                if let ObjectKind::Symbol {
                    description: V::String(s),
                    ..
                } = &self.object(k)?.kind
                {
                    units.push(91);
                    units.extend_from_slice(s);
                    units.push(93)
                }
            }
            _ => return Err(Fault::Internal),
        }
        self.define_own(
            method,
            "name".into(),
            Property {
                configurable: true,
                ..Property::fixed(V::String(units.into()))
            },
        )?;
        let mut desc = if matches!(kind, Method::Set | Method::Get) {
            let (mut get, mut set) = self
                .object(home)?
                .fields
                .get(&key)
                .and_then(|p| p.access.clone())
                .unwrap_or((V::Undefined, V::Undefined));
            if kind == Method::Get {
                get = V::Object(method)
            } else {
                set = V::Object(method)
            }
            Property {
                enumerable: false,
                ..Property::accessor(get, set)
            }
        } else {
            Property::hidden(V::Object(method))
        };
        desc.enumerable = enumerable;
        if !self.define_own(home, key, desc)? {
            return Err(Fault::Native(NativeError::Type, "Cannot define method"));
        }
        Ok(())
    }
    fn run_elements(&mut self, f: &Frame, target: Key, elements: &[Element]) -> Js<()> {
        for elem in elements {
            self.tick()?;
            match elem {
                Element::Field { key, init, .. } => {
                    let value = match init {
                        Some(id) => self.pattern_expression(f.frame(*id), true)?,
                        None => V::Undefined,
                    };
                    self.property(target, key.clone(), value)?;
                }
                Element::Block(id) => {
                    let mut block = f.frame(*id);
                    block.env = self.extend(f.env)?;
                    block.var_env = block.env;
                    self.pattern_expression(block, false)?;
                }
            }
        }
        Ok(())
    }
    pub(super) fn initialize_fields(&mut self, key: Key, c: &Class, target: Key) -> Js<()> {
        if c.fields.is_empty() {
            return Ok(());
        }
        let Some(Cell::Function { unit, id, env, .. }) = self.heap.get(key) else {
            return Err(Fault::Internal);
        };
        let f = Frame::new(unit.clone(), *id, *env, *env, V::Object(target));
        self.run_elements(&f, target, &c.fields)
    }
    pub(super) fn default_constructor(
        &mut self,
        key: Key,
        c: Rc<Class>,
        args: &[V],
        new_target: Option<Key>,
    ) -> Js<V> {
        let new = new_target.ok_or_else(needs_new)?;
        let obj = if c.derived {
            let base = self.prototype(key)?.ok_or_else(needs_new)?;
            self.invoke_target(V::Object(base), V::Undefined, args, Some(new))?
                .key()?
        } else {
            let proto = match self.get(new, "prototype")? {
                V::Object(p) => p,
                _ => self.intrinsic("Object.prototype")?,
            };
            self.ordinary(Some(proto))?
        };
        self.initialize_fields(key, &c, obj)?;
        Ok(V::Object(obj))
    }
    pub(super) fn super_call(&mut self, f: &Frame, args: &[V]) -> Js<V> {
        let key = self.class_slot(f.env, CONSTRUCTOR)?.key()?;
        let new = f.new_target.key()?;
        let this = self.invoke_target(f.stack[1].clone(), V::Undefined, args, Some(new))?;
        let V::Ref {
            owner: Some(env), ..
        } = f.receiver
        else {
            return Err(Fault::Internal);
        };
        let slot = self
            .env_mut(env)?
            .slots
            .get_mut(THIS)
            .ok_or(Fault::Internal)?;
        if slot.value != V::Uninitialized {
            return Err(Fault::Native(
                NativeError::Reference,
                "Duplicate super call",
            ));
        }
        slot.value = this.clone();
        let ObjectKind::Class(c) = &self.object(key)?.kind else {
            return Err(Fault::Internal);
        };
        self.initialize_fields(key, &c.clone(), this.key()?)?;
        Ok(this)
    }
}

//! Class definition evaluation and instance element initialization.
use super::*;
mod private;
use oxc_ast::ast::MethodDefinitionKind as Method;
use private::{PrivateMethods, private_name};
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
    methods: PrivateMethods,
    fields: Vec<Element>,
}
#[derive(Debug)]
enum Element {
    Field {
        key: Rc<str>,
        symbol: Option<Key>,
        token: Option<Key>,
        init: Option<u32>,
    },
    Block(u32),
}
impl Trace for Class {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        self.methods.trace(visit);
        trace_elements(&self.fields, visit);
    }
}

// A computed key can suspend after some methods have already been installed.
pub(super) struct State {
    instance: Frame,
    statics: Frame,
    class: Key,
    proto: Key,
    definition: Class,
    static_methods: PrivateMethods,
    initializers: Vec<Element>,
}
impl Trace for State {
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        self.instance.trace(visit);
        self.statics.trace(visit);
        visit(self.class);
        visit(self.proto);
        self.definition.trace(visit);
        self.static_methods.trace(visit);
        trace_elements(&self.initializers, visit);
    }
}
fn trace_elements(elements: &[Element], visit: &mut dyn FnMut(Key)) {
    for field in elements {
        if let Element::Field { symbol, token, .. } = field {
            if let Some(k) = symbol {
                visit(*k)
            }
            if let Some(k) = token {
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
    fn inheritance(&mut self, f: &mut Frame, extends: bool) -> Js<(Key, Option<Key>)> {
        let function = self.intrinsic("Function.prototype")?;
        if !extends {
            return Ok((function, Some(self.intrinsic("Object.prototype")?)));
        }
        let parent = self.read(f.take()?)?;
        parent.trace(&mut |k| self.temporary.push(k));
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
        let name = if named {
            functions::binding(&f.unit, f.arg(0)?)?
        } else {
            f.inferred_name.clone().unwrap_or_else(|| Rc::from(""))
        };
        if f.phase == 0 {
            f.env = self.extend(f.env)?;
            self.temporary.push(f.env);
            if named {
                self.define(f.env, name.clone(), V::Uninitialized, false, true)?
            }
            if extends {
                return f.eval(usize::from(named), 1);
            }
        }
        let scope = f.env;
        let body = f.arg(usize::from(named) + usize::from(extends))?;
        let Some((Action::ClassBody, count)) = action(&f.unit, body) else {
            return Err(Fault::Internal);
        };
        let mut state = match f.class.take() {
            Some(state) => state,
            None => self.start_class(f, extends, &name, body, count)?,
        };
        let State {
            instance,
            statics,
            class,
            proto,
            definition,
            static_methods,
            initializers,
        } = &mut *state;
        let (class, proto) = (*class, *proto);
        let Class {
            methods, fields, ..
        } = definition;
        // Compute keys and install all methods before static initializers.
        for i in f.index..count {
            self.tick()?;
            let node = child(&f.unit, body, i)?;
            let (op, arity) = action(&instance.unit, node).ok_or(Fault::Internal)?;
            let static_member = match op {
                Action::StaticBlock => {
                    initializers.push(Element::Block(node));
                    continue;
                }
                Action::Method {
                    kind: Method::Constructor,
                    ..
                } => continue,
                Action::Method { is_static, .. }
                | Action::Field { is_static, .. }
                | Action::Accessor { is_static, .. } => *is_static,
                _ => return Err(Fault::Unsupported("class element")),
            };
            let key_expr = child(&f.unit, node, 0)?;
            let (key, token): (Rc<str>, _) = if let Some(name) = private_name(&f.unit, key_expr) {
                let token = self.class_slot(scope, &name)?.key()?;
                (name.into(), Some(token))
            } else {
                if f.phase != 2 {
                    f.class = Some(state);
                    f.index = i;
                    return f.enter(key_expr, 2);
                }
                f.phase = 1;
                let value = self.read(f.take()?)?;
                value.trace(&mut |k| self.temporary.push(k));
                (
                    self.primitive(value, "string")?.property_key()?.into(),
                    None,
                )
            };
            let symbol = self.symbols.resolve(&key);
            self.temporary.extend(symbol);
            let (frame, home, list, private) = if static_member {
                (&*statics, class, &mut *initializers, &mut *static_methods)
            } else {
                (&*instance, proto, &mut *fields, &mut *methods)
            };
            if let Action::Method { kind, .. } = op {
                let method = self
                    .make_closure(frame, child(&f.unit, node, 1)?, false, Some(node))?
                    .key()?;
                self.temporary.push(method);
                if let Some(token) = token {
                    self.set_method_name(&key, *kind, method)?;
                    private.add(token, *kind, method);
                } else {
                    self.install_method(home, key, *kind, method, false)?;
                }
            } else {
                let token = if matches!(op, Action::Accessor { .. }) {
                    // An auto-accessor's backing slot has its own identity,
                    // separate from the visible getter and setter.
                    let storage = self.ordinary(None)?;
                    self.temporary.push(storage);
                    for kind in [Method::Get, Method::Set] {
                        let method = self.auto_accessor(storage, kind == Method::Set)?;
                        if let Some(token) = token {
                            self.set_method_name(&key, kind, method)?;
                            private.add(token, kind, method);
                        } else {
                            self.install_method(home, key.clone(), kind, method, false)?;
                        }
                    }
                    Some(storage)
                } else {
                    token
                };
                self.charge_slot(&key)?;
                list.push(Element::Field {
                    key,
                    symbol,
                    token,
                    init: if arity == 2 {
                        Some(child(&f.unit, node, 1)?)
                    } else {
                        None
                    },
                });
            }
        }
        let State {
            definition,
            statics,
            static_methods,
            initializers,
            ..
        } = *state;
        self.object_mut(class)?.kind = ObjectKind::Class(Rc::new(definition));
        if named {
            self.define(scope, name.clone(), V::Object(class), false, true)?
        }
        static_methods.install(self, class)?;
        self.run_elements(&statics, class, &initializers)?;
        if declaration {
            let outer = self.environment(scope)?.outer.ok_or(Fault::Internal)?;
            self.define(outer, name, V::Object(class), true, true)?;
            f.result(V::Empty)
        } else {
            f.result(V::Object(class))
        }
    }

    fn start_class(
        &mut self,
        f: &mut Frame,
        extends: bool,
        name: &str,
        body: u32,
        count: usize,
    ) -> Js<Box<State>> {
        let scope = f.env;
        let (parent, base) = self.inheritance(f, extends)?;
        let proto = self.ordinary(base)?;
        self.temporary.push(proto);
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
            }
            // All private names are in scope during computed key evaluation.
            if matches!(
                action(&f.unit, node),
                Some((
                    Action::Method { .. } | Action::Field { .. } | Action::Accessor { .. },
                    _
                ))
            ) && let Some(name) = private_name(&f.unit, child(&f.unit, node, 0)?)
                && !self.environment(scope)?.slots.contains_key(name.as_str())
            {
                let token = self.ordinary(None)?;
                self.define(scope, name.into(), V::Object(token), false, false)?;
            }
        }
        let mut instance = f.frame(body);
        instance.env = self.method_scope(scope, proto)?;
        self.env_mut(instance.env)?.eval_context = Some(eval::Context::Field);
        let class = if let Some(id) = ctor {
            self.make_closure(&instance, id, false, Some(f.id))?.key()?
        } else {
            self.alloc(Cell::Function {
                unit: f.unit.clone(),
                id: f.id,
                source_id: f.id,
                env: instance.env,
                receiver: None,
                properties: JsObject::new(Some(parent), ObjectKind::Ordinary),
            })?
        };
        self.temporary.push(class);
        self.object_mut(class)?.proto = Some(parent);
        if ctor.is_none() {
            self.function_metadata(class, 0., V::text(name))?
        } else {
            self.define_own(
                class,
                "name".into(),
                Property {
                    configurable: true,
                    ..Property::fixed(V::text(name))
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
        self.env_mut(statics.env)?.eval_context = Some(eval::Context::Field);
        statics.receiver = V::Object(class);
        statics.new_target = V::Undefined;
        Ok(Box::new(State {
            instance,
            statics,
            class,
            proto,
            definition: Class {
                default: ctor.is_none(),
                derived: extends,
                methods: PrivateMethods::default(),
                fields: Vec::new(),
            },
            static_methods: PrivateMethods::default(),
            initializers: Vec::new(),
        }))
    }

    fn auto_accessor(&mut self, token: Key, set: bool) -> Js<Key> {
        let proto = self.intrinsic("Function.prototype")?;
        let object = JsObject::new(Some(proto), ObjectKind::AutoAccessor { token, set });
        let method = self.alloc(Cell::Object(object))?;
        self.temporary.push(method);
        self.function_metadata(method, if set { 1. } else { 0. }, V::text(""))?;
        Ok(method)
    }

    fn set_method_name(&mut self, key: &str, kind: Method, method: Key) -> Js<()> {
        let mut units: Vec<u16> = match kind {
            Method::Get => "get ",
            Method::Set => "set ",
            _ => "",
        }
        .encode_utf16()
        .collect();
        match self.key_value(key)? {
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
        Ok(())
    }
    pub(super) fn install_method(
        &mut self,
        home: Key,
        key: Rc<str>,
        kind: Method,
        method: Key,
        enumerable: bool,
    ) -> Js<()> {
        self.set_method_name(&key, kind, method)?;
        let mut desc = if matches!(kind, Method::Set | Method::Get) {
            let (mut get, mut set) = self
                .object(home)?
                .fields()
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
    fn field_initializer(&mut self, f: &Frame, mut id: u32, key: &str) -> Js<V> {
        while let Op::Forward(next) = f.unit.blocks()[id as usize].code[0].op {
            self.tick()?;
            id = next;
        }
        let mut init = f.frame(id);
        let kind = action(&f.unit, id);
        if matches!(kind, Some((Action::Class { named: false, .. }, _))) {
            init.inferred_name = Some(key.into());
        }
        let value = self.pattern_expression(init, true)?;
        if matches!(
            kind,
            Some((Action::Function { .. }, 2) | (Action::Arrow { .. }, _))
        ) {
            self.set_method_name(key, Method::Method, value.key()?)?;
        }
        Ok(value)
    }
    fn run_elements(&mut self, f: &Frame, target: Key, elements: &[Element]) -> Js<()> {
        for elem in elements {
            self.tick()?;
            match elem {
                Element::Field {
                    key, init, token, ..
                } => {
                    let value = match init {
                        Some(id) => self.field_initializer(f, *id, key)?,
                        None => V::Undefined,
                    };
                    if let Some(token) = token {
                        if self.private_extensibility {
                            value.trace(&mut |k| self.temporary.push(k));
                            self.check_private_extensibility(target)?;
                        }
                        self.add_private(target, *token, Property::data(value))?
                    } else {
                        self.property(target, key.clone(), value)?
                    }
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
        c.methods.install(self, target)?;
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
            let proto = self.constructor_prototype(new, "Object")?;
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

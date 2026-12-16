//! An agent shares its heap, quotas and symbol registry across realms.
//! A reachable object retains its realm. Only the host can
//! opt in to the Test262 realm creation hooks.
use super::*;

pub(super) struct Context {
    global: Key,
    pub(super) lexical: Key,
    intrinsics: HashMap<&'static str, Key>,
}

impl Runtime {
    pub(super) fn initialize_realm(&mut self) -> Js<()> {
        self.define_own(
            self.global,
            "globalThis".into(),
            Property::hidden(V::Object(self.global)),
        )?;
        for (name, value) in [
            ("undefined", V::Undefined),
            ("NaN", V::Number(f64::NAN)),
            ("Infinity", V::Number(f64::INFINITY)),
        ] {
            self.define_own(self.global, name.into(), Property::fixed(value))?;
        }
        self.install()
    }

    fn switch_realm(&mut self, id: usize) {
        let mut next = self.realms[id].take().expect("inactive realm");
        std::mem::swap(&mut self.global, &mut next.global);
        std::mem::swap(&mut self.lexical, &mut next.lexical);
        std::mem::swap(&mut self.intrinsics, &mut next.intrinsics);
        self.realms[self.heap.realm] = Some(next);
        self.heap.realm = id;
    }

    pub(super) fn in_realm<T>(
        &mut self,
        id: usize,
        call: impl FnOnce(&mut Self) -> Js<T>,
    ) -> Js<T> {
        let caller = self.heap.realm;
        if caller == id {
            return call(self);
        }
        // The caller remains live for GC but its frames are private to it.
        let previous = std::mem::replace(&mut self.visible_from, self.frames.len());
        self.realm_callers.push(self.lexical);
        self.switch_realm(id);
        // Materialize errors before restoring the caller's error constructors.
        let result = match call(self) {
            Err(Fault::Native(kind, message)) => match self.native_error(kind, message) {
                Ok(value) => Err(Fault::Throw(value)),
                Err(error) => Err(error),
            },
            result => result,
        };
        self.switch_realm(caller);
        self.realm_callers.pop();
        self.visible_from = previous;
        result
    }

    pub(super) fn realm_intrinsic(&self, id: usize, name: &str) -> Js<Key> {
        if self.heap.realm == id {
            return self.intrinsic(name);
        }
        self.realms
            .get(id)
            .and_then(Option::as_ref)
            .and_then(|r| r.intrinsics.get(name))
            .copied()
            .ok_or(Fault::Internal)
    }

    pub(super) fn prune_realms(&mut self) {
        for entry in self.realms.iter_mut().skip(1) {
            if entry
                .as_ref()
                .is_some_and(|r| self.heap.get(r.lexical).is_none())
            {
                *entry = None;
            }
        }
    }

    fn new_realm(&mut self, test_host: bool) -> Js<(usize, Key, V)> {
        // Reserve either the wrapper or the host object and its two methods.
        let required = self.realm_cells + if test_host { 3 } else { 1 };
        if self.heap.capacity() - self.heap.len() < required {
            self.collect(&[]);
            if self.heap.capacity() - self.heap.len() < required {
                return Err(Fault::Limit("live cells"));
            }
        }
        let before = self.heap.len();
        let global = self.alloc(Cell::Object(JsObject::new(None, ObjectKind::Ordinary)))?;
        let lexical = self.alloc(Cell::Environment(Environment {
            eval_context: None,
            with_object: None,
            outer: Some(global),
            slots: HashMap::new(),
        }))?;
        let id = self
            .realms
            .iter()
            .enumerate()
            .skip(1)
            .find(|(i, slot)| *i != self.heap.realm && slot.is_none())
            .map_or(self.realms.len(), |(i, _)| i);
        if id == self.realms.len() {
            self.realms.push(None);
        }
        self.heap.set_realm(global, id);
        self.heap.set_realm(lexical, id);
        self.heap.install_realm(id, Vec::new());
        self.realms[id] = Some(Context {
            global,
            lexical,
            intrinsics: HashMap::new(),
        });
        let result = self.in_realm(id, |rt| {
            rt.initialize_realm()?;
            debug_assert_eq!(rt.heap.len() - before, rt.realm_cells);
            let host = if test_host {
                rt.test_host()?
            } else {
                V::Undefined
            };
            let mut roots = vec![lexical];
            roots.extend(rt.intrinsics.values().copied());
            rt.heap.install_realm(id, roots);
            Ok((id, lexical, host))
        });
        if result.is_err() {
            // An unpublished context has no external references. Its cells
            // are ordinary allocations and the next collection reclaims them.
            self.realms[id] = None;
        }
        result
    }

    /// Expose the Test262 host object in this experimental runtime.
    /// The browser backend does not install these hooks.
    pub fn install_test262_realms(&mut self) -> Result<(), Exception> {
        self.test_host().map(|_| ()).map_err(Fault::exception)
    }

    fn test_host(&mut self) -> Js<V> {
        if self.object(self.global)?.fields().contains_key("$262") {
            return Err(Fault::Internal);
        }
        let host = self.plain()?;
        self.property(host, "global".into(), V::Object(self.global))?;
        for (id, name, n) in [
            ("Test262.createRealm", "createRealm", 0),
            ("Test262.evalScript", "evalScript", 1),
        ] {
            let method = self.install_function(id, name, n)?;
            self.property(host, name.into(), V::Object(method))?;
        }
        self.define_own(
            self.global,
            "$262".into(),
            Property::hidden(V::Object(host)),
        )?;
        Ok(V::Object(host))
    }

    pub(super) fn create_test_realm(&mut self) -> Js<V> {
        self.new_realm(true).map(|(_, _, host)| host)
    }

    pub(super) fn realm_script(&mut self, source: V) -> Js<V> {
        let text = self.units(source)?;
        self.charge_text(text.len())?;
        let input = Source::from_utf16(&text).map_err(|_| Fault::Limit("realm source"))?;
        self.interpret(Rc::new(Self::compile_realm(&input)?))
    }

    fn compile_realm(input: &Source) -> Js<Bytecode> {
        compile(input, Goal::Script).map_err(|e| match e {
            Error::Syntax { .. } => Fault::Native(NativeError::Syntax, "Invalid script"),
            Error::Limit { resource, .. } => Fault::Limit(resource),
            _ => Fault::Internal,
        })
    }
}

fn invalid() -> Fault {
    Fault::Native(NativeError::Type, "Invalid ShadowRealm operation")
}

// Never expose a thrown value from the other side of the boundary.
// VM failures and resource limits remain uncatchable.
fn boundary(error: Fault) -> Fault {
    match error {
        Fault::Throw(_) | Fault::Native(..) => invalid(),
        other => other,
    }
}

impl Runtime {
    pub(super) fn shadow_builtin(
        &mut self,
        id: &str,
        this: V,
        args: &[V],
        new: Option<Key>,
    ) -> Js<V> {
        if id == "ShadowRealm" {
            let proto = self.constructor_prototype(new.ok_or_else(invalid)?, id)?;
            self.temporary.push(proto);
            let (id, lexical, _) = self.new_realm(false)?;
            let obj = JsObject::new(Some(proto), ObjectKind::ShadowRealm { id, lexical });
            return self.alloc(Cell::Object(obj)).map(V::Object);
        }
        let ObjectKind::ShadowRealm { id: inner, .. } = self.object(this.key()?)?.kind else {
            return Err(invalid());
        };
        let input = builtin::arg(args, 0);
        if id == "ShadowRealm.prototype.importValue" {
            self.units(input)?;
            if !matches!(args.get(1), Some(V::String(_))) {
                return Err(invalid());
            }
            return Err(Fault::Unsupported("ShadowRealm module import"));
        }
        let V::String(text) = input else {
            return Err(invalid());
        };
        self.charge_text(text.len())?;
        // Syntax errors belong to the caller. An exception after parsing,
        // including an explicit SyntaxError, crosses as a TypeError.
        let source = Source::from_utf16(&text).map_err(|_| Fault::Limit("realm source"))?;
        let unit = Self::compile_realm(&source)?;
        let result = self
            .in_realm(inner, |rt| rt.run_eval_unit(unit, 0, None))
            .map_err(boundary)?;
        self.wrap_value(result)
    }

    fn wrap_value(&mut self, value: V) -> Js<V> {
        let target = match value {
            V::Object(k) if self.callable(&value) => k,
            V::Undefined
            | V::Null
            | V::Bool(_)
            | V::Number(_)
            | V::Big(_)
            | V::String(_)
            | V::Symbol(_) => return Ok(value),
            _ => return Err(invalid()),
        };
        let proto = self.intrinsic("Function.prototype")?;
        let obj = JsObject::new(Some(proto), ObjectKind::WrappedFunction(target));
        let wrapper = self.alloc(Cell::Object(obj))?;
        self.copy_function_metadata(wrapper, target, None)
            .map_err(boundary)?;
        Ok(V::Object(wrapper))
    }

    pub(super) fn call_wrapped(&mut self, target: Key, receiver: V, args: &[V]) -> Js<V> {
        let inner = self.function_realm(target).map_err(boundary)?;
        let result = self
            .in_realm(inner, |rt| {
                let args = args
                    .iter()
                    .cloned()
                    .map(|v| rt.wrap_value(v))
                    .collect::<Js<Vec<_>>>()?;
                let this = rt.wrap_value(receiver)?;
                rt.invoke(V::Object(target), this, &args, false)
            })
            .map_err(boundary)?;
        self.wrap_value(result)
    }
}

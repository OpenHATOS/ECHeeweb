//! An agent shares its heap, quotas and symbol registry across realms.
//! Keep inactive globals rooted until agent teardown. Only the host can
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

    fn new_realm(&mut self, host_cells: usize) -> Js<usize> {
        // Check capacity before adding any permanent intrinsic roots.
        if self.heap.capacity() - self.heap.len() < self.realm_cells + host_cells {
            return Err(Fault::Limit("live cells"));
        }
        let before = self.heap.len();
        let global = self.alloc(Cell::Object(JsObject::new(None, ObjectKind::Ordinary)))?;
        let lexical = self.alloc(Cell::Environment(Environment {
            eval_context: None,
            with_object: None,
            outer: Some(global),
            slots: HashMap::new(),
        }))?;
        let id = self.realms.len();
        self.realms.push(Some(Context {
            global,
            lexical,
            intrinsics: HashMap::new(),
        }));
        self.in_realm(id, |rt| rt.initialize_realm())?;
        debug_assert_eq!(self.heap.len() - before, self.realm_cells);
        self.heap.finish_install();
        Ok(id)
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
        let id = self.new_realm(3)?; // Host object and two methods.
        self.in_realm(id, |rt| rt.test_host())
    }

    pub(super) fn realm_script(&mut self, source: V) -> Js<V> {
        let text = self.units(source)?;
        self.charge_text(text.len())?;
        let input = Source::from_utf16(&text).map_err(|_| Fault::Limit("realm source"))?;
        let unit = compile(&input, Goal::Script).map_err(|e| match e {
            Error::Syntax { .. } => Fault::Native(NativeError::Syntax, "Invalid script"),
            Error::Limit { resource, .. } => Fault::Limit(resource),
            _ => Fault::Internal,
        })?;
        self.interpret(Rc::new(unit))
    }
}

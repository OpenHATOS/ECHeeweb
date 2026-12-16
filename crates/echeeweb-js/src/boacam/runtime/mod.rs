//! Opt-in classic-script interpreter. The browser host still selects Boa.
//! The only execution entry point accepts an immutable, verified unit.
#[cfg(any(test, feature = "test262-agents"))]
mod agents;
mod arrays;
#[cfg(test)]
mod async_tests;
mod bigint;
mod buffer;
mod builtin;
mod classes;
mod collections;
mod control;
mod errors;
mod eval;
use errors::NativeError;
mod date;
mod disposable;
mod math;
mod object;
mod patterns;
mod promise;
mod proxy;
mod realms;
mod reflect;
mod regexp;
mod strings;
mod symbols;
mod temporal;
mod unicode;
use object::{Kind as ObjectKind, Object as JsObject, Property};
mod functions;
mod generator;
mod heap;
mod intl;
mod iterator;
mod json;
mod uri;
mod value;
mod views;
mod vm;
use super::{Bytecode, Error, Goal, Source, bytecode::*, compile};
use crate::{
    Exception, ExceptionKind, Realm, ScriptValue,
    engine::{Completion, Engine, Run},
    roots::{RootKey, Slots},
};
use heap::{Arena, Key, Trace};
use std::{
    collections::HashMap,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use value::{Fault, Result as Js, Value as V};
use vm::{Frame, Move};

/// Per-realm fuel and allocation quotas. The wall clock applies per script.
/// A host callback cooperates with cancellation and must return promptly.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub instructions: usize,
    pub calls: usize,
    /// Reentrant callbacks use the native stack. Capped at 16.
    pub nested_callbacks: usize,
    pub frames: usize,
    pub loop_iterations: usize,
    pub live_cells: usize,
    pub roots: usize,
    pub operands: usize,
    /// Cumulative budget in UTF-16 units for input and generated texts.
    pub text_units: usize,
    /// Cumulative budget for binding and property slots.
    pub entries: usize,
    pub buffer_bytes: usize,
    pub timeout: Duration,
    pub stress_gc: bool,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            instructions: 1_000_000,
            calls: 64,
            nested_callbacks: 12,
            frames: 2048,
            loop_iterations: 10_000,
            live_cells: 16384,
            roots: 4096,
            operands: 65536,
            text_units: 4 * 1024 * 1024,
            entries: 131072,
            buffer_bytes: 16 * 1024 * 1024,
            timeout: Duration::from_secs(10),
            stress_gc: false,
        }
    }
}

#[derive(Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    /// Permanently stop the associated context at the next safe point.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    /// Name of an uncaught intrinsic error from the last script, if any.
    /// A parse failure or a script that throws a string has no such name.
    pub uncaught_native: Option<&'static str>,
    pub steps: usize,
    pub collections: usize,
    pub reclaimed: usize,
    pub live_cells: usize,
    pub text_units: usize,
    pub entries: usize,
    pub buffer_bytes: usize,
    pub peak_frames: usize,
    /// Jobs run by the agent across all its realms.
    pub jobs_run: usize,
    pub pending_jobs: usize,
    /// Rejections without a handler at the end of a checkpoint.
    pub unhandled_rejections: usize,
    /// Previously reported rejections that acquired a handler later.
    pub handled_late: usize,
}
#[derive(Clone, Default)]
pub struct Monitor(Rc<std::cell::Cell<Stats>>);
impl Monitor {
    pub fn stats(&self) -> Stats {
        self.0.get()
    }
}

/// A host result can forward a live argument without converting its identity.
pub enum Response {
    Argument(usize),
    Throw(usize),
    Primitive(ScriptValue),
}
pub struct Callback<'a> {
    heap: &'a mut Arena<Cell>,
    args: &'a [V],
    roots: Vec<Key>,
    stats: &'a mut Stats,
    cancellation: Cancellation,
}
impl Callback<'_> {
    pub fn argument(&self, index: usize) -> Option<ScriptValue> {
        self.args.get(index).map(V::snapshot)
    }
    pub fn cancelled(&self) -> bool {
        self.cancellation.cancelled()
    }
    pub fn collect(&mut self) -> usize {
        let freed = self.heap.collect(self.roots.iter().copied());
        self.stats.collections += 1;
        self.stats.reclaimed += freed;
        freed
    }
}
type Native = Box<dyn FnMut(&mut Callback<'_>) -> Response>;

#[derive(Clone)]
struct Slot {
    deletable: bool,
    value: V,
    mutable: bool,
    lexical: bool,
}
struct Environment {
    eval_context: Option<eval::Context>,
    with_object: Option<Key>,
    outer: Option<Key>,
    slots: HashMap<Rc<str>, Slot>,
}
enum Cell {
    Environment(Environment),
    Function {
        unit: Rc<Bytecode>,
        id: u32,
        source_id: u32,
        env: Key,
        receiver: Option<V>,
        properties: JsObject,
    },
    Object(JsObject),
    Native(usize, JsObject),
}
impl Trace for Cell {
    fn has_weak_edges(&self) -> bool {
        matches!(self,Self::Object(o) if o.kind.has_weak_edges())
    }
    fn ephemerons(&self, visit: &mut dyn FnMut(Key, Key)) {
        if let Self::Object(o) = self {
            o.kind.ephemerons(visit)
        }
    }
    fn clear_dead(&mut self, live: &dyn Fn(Key) -> bool) {
        if let Self::Object(o) = self {
            o.kind.clear_dead(live)
        }
    }
    fn trace(&self, visit: &mut dyn FnMut(Key)) {
        match self {
            Cell::Environment(e) => {
                if let Some(k) = e.with_object {
                    visit(k)
                }
                if let Some(k) = e.outer {
                    visit(k)
                }
                for s in e.slots.values() {
                    s.value.trace(visit);
                }
            }
            Cell::Function {
                env,
                receiver,
                properties,
                ..
            } => {
                properties.trace(visit);
                visit(*env);
                if let Some(v) = receiver {
                    v.trace(visit);
                }
            }
            Cell::Object(properties) | Cell::Native(_, properties) => properties.trace(visit),
        }
    }
}

/// Configure the experimental backend before installing it in a Realm.
pub struct Runtime {
    limits: Limits,
    cancellation: Cancellation,
    monitor: Monitor,
    stats: Stats,
    heap: Arena<Cell>,
    realms: Vec<Option<realms::Context>>,
    realm_cells: usize,
    realm_callers: Vec<Key>,
    roots: Slots<V>,
    global: Key,
    lexical: Key,
    natives: Vec<Native>,
    random: std::hash::RandomState,
    started: Instant,
    next_collection: usize,
    calls: usize,
    intrinsics: HashMap<&'static str, Key>,
    templates: functions::TemplateSites,
    frames: Vec<Frame>,
    visible_from: usize,
    temporary: Vec<Key>,
    nested: usize,
    active_arguments: Vec<Vec<Key>>,
    active_operands: usize,
    joining: Vec<Key>,
    kept: std::collections::HashSet<Key>,
    jobs: promise::Queue,
    can_block: bool,
    #[cfg(any(test, feature = "test262-agents"))]
    agents: Option<Box<agents::Host>>,
    registries: Vec<Key>,
    private_extensibility: bool,
    preserve_zone_links: bool,
    await_dictionary: bool,
    symbols: symbols::Symbols,
}
impl Runtime {
    pub fn new(limits: Limits) -> Result<Self, Exception> {
        Self::configured(limits, false)
    }

    /// Configure an isolated Test262 worker thread. Browser agents use
    /// Runtime::new and cannot block on a shared buffer.
    #[cfg(any(test, feature = "test262-agents"))]
    pub fn test262_worker(limits: Limits) -> Result<Self, Exception> {
        let mut rt = Self::new(limits)?;
        rt.can_block = true;
        Ok(rt)
    }

    /// Opt in to the Test262 await-dictionary proposal for this agent.
    /// This installs Promise.allKeyed and Promise.allSettledKeyed in each realm.
    pub fn with_await_dictionary_proposal(limits: Limits) -> Result<Self, Exception> {
        Self::configured(limits, true)
    }

    fn configured(limits: Limits, await_dictionary: bool) -> Result<Self, Exception> {
        let mut heap = Arena::new(limits.live_cells);
        let global = heap
            .alloc(Cell::Object(JsObject::new(None, ObjectKind::Ordinary)))
            .ok_or_else(|| {
                Exception::new(ExceptionKind::Limit, "No room for the global environment")
            })?;
        // Classic scripts share a declarative scope above the global object.
        // Top-level let and const bindings are never properties of this.
        let lexical = heap
            .alloc(Cell::Environment(Environment {
                eval_context: None,
                with_object: None,
                outer: Some(global),
                slots: HashMap::new(),
            }))
            .ok_or_else(|| {
                Exception::new(ExceptionKind::Limit, "No room for global lexical bindings")
            })?;
        let mut engine = Self {
            lexical,
            limits,
            global,
            heap,
            realms: vec![None],
            realm_cells: 0,
            realm_callers: Vec::new(),
            roots: Slots::new(),
            cancellation: Cancellation::default(),
            monitor: Monitor::default(),
            stats: Stats::default(),
            natives: Vec::new(),
            random: std::hash::RandomState::new(),
            started: Instant::now(),
            next_collection: 64,
            calls: 0,
            intrinsics: HashMap::new(),
            templates: HashMap::new(),
            frames: Vec::new(),
            visible_from: 0,
            temporary: Vec::new(),
            nested: 0,
            active_arguments: Vec::new(),
            active_operands: 0,
            joining: Vec::new(),
            kept: Default::default(),
            jobs: promise::Queue::default(),
            can_block: false,
            #[cfg(any(test, feature = "test262-agents"))]
            agents: None,
            registries: Vec::new(),
            private_extensibility: false,
            preserve_zone_links: false,
            await_dictionary,
            symbols: Default::default(),
        };
        engine.initialize_realm().map_err(Fault::exception)?;
        engine.realm_cells = engine.heap.len() - engine.symbols.well_known_count();
        engine.heap.finish_install();
        engine.publish();
        Ok(engine)
    }
    pub fn cancellation(&self) -> Cancellation {
        self.cancellation.clone()
    }
    pub fn monitor(&self) -> Monitor {
        self.monitor.clone()
    }
    pub fn register(
        &mut self,
        name: &str,
        callback: impl FnMut(&mut Callback<'_>) -> Response + 'static,
    ) -> Result<(), Exception> {
        let field = V::text(name).property_key().map_err(Fault::exception)?;
        if self
            .object(self.global)
            .map_err(Fault::exception)?
            .fields()
            .contains_key(field.as_str())
        {
            return Err(Exception::new(ExceptionKind::Engine, "Duplicate host name"));
        }
        if self.stats.entries >= self.limits.entries {
            return Err(Fault::Limit("binding and property slots").exception());
        }
        if name.encode_utf16().count()
            > self.limits.text_units.saturating_sub(self.stats.text_units)
        {
            return Err(Fault::Limit("text units").exception());
        }
        let key = self
            .alloc(Cell::Native(
                self.natives.len(),
                JsObject::new(
                    Some(self.intrinsics["Function.prototype"]),
                    ObjectKind::Ordinary,
                ),
            ))
            .map_err(Fault::exception)?;
        // Registration precedes script execution on the ordinary global.
        // Count the original UTF-16 units, excluding internal key escapes.
        self.charge_slot(name).map_err(Fault::exception)?;
        self.object_mut(self.global)
            .map_err(Fault::exception)?
            .insert(field.into(), Property::fixed(V::Object(key)));
        self.natives.push(Box::new(callback));
        self.publish();
        Ok(())
    }
    pub fn into_realm(self) -> Realm {
        Realm::with_engine(Box::new(self))
    }
    fn publish(&mut self) {
        self.stats.live_cells = self.heap.len();
        self.stats.pending_jobs = self.jobs.len();
        self.monitor.0.set(self.stats);
    }
    fn alloc(&mut self, cell: Cell) -> Js<Key> {
        let key = self.heap.alloc(cell).ok_or(Fault::Limit("live cells"))?;
        if self.nested > 0 {
            self.temporary.push(key)
        }
        Ok(key)
    }
    fn charge_text(&mut self, n: usize) -> Js<()> {
        if n > self.limits.text_units.saturating_sub(self.stats.text_units) {
            return Err(Fault::Limit("text units"));
        }
        self.stats.text_units += n;
        Ok(())
    }
    fn charge_slot(&mut self, name: &str) -> Js<()> {
        if self.stats.entries >= self.limits.entries {
            return Err(Fault::Limit("binding and property slots"));
        }
        self.charge_text(name.encode_utf16().count())?;
        self.stats.entries += 1;
        Ok(())
    }
    fn interrupt(&self) -> Js<()> {
        if self.cancellation.cancelled() {
            return Err(Fault::Limit("cancelled"));
        }
        if self.started.elapsed() >= self.limits.timeout {
            return Err(Fault::Limit("script time"));
        }
        Ok(())
    }
    fn tick(&mut self) -> Js<()> {
        self.interrupt()?;
        if self.stats.steps >= self.limits.instructions {
            return Err(Fault::Limit("instructions"));
        }
        self.stats.steps += 1;
        Ok(())
    }
    fn root_set(&self, frames: &[Frame]) -> Vec<Key> {
        let mut keys = vec![self.lexical];
        // Inactive contexts are traced through their live objects.
        keys.extend(self.realm_callers.iter().copied());
        keys.extend(self.temporary.iter().copied());
        keys.extend(self.active_arguments.iter().flatten().copied());
        keys.extend(self.kept.iter().copied());
        keys.extend(self.templates.values().map(|(_, key)| *key));
        self.jobs.trace(&mut |k| keys.push(k));
        #[cfg(any(test, feature = "test262-agents"))]
        if let Some(host) = &self.agents {
            host.trace(&mut |k| keys.push(k));
        }
        self.symbols.roots(&mut keys);
        for frame in &self.frames {
            frame.trace(&mut |key| keys.push(key))
        }
        for value in self.roots.values() {
            value.trace(&mut |k| keys.push(k));
        }
        for frame in frames {
            frame.trace(&mut |k| keys.push(k));
        }
        keys
    }
    // Native loops can run for many steps without returning to dispatch.
    // Drop each iteration's scratch roots after its result has a durable owner.
    fn finish_iteration(&mut self, mark: usize) {
        self.temporary.truncate(mark);
        if self.heap.len() >= self.next_collection || self.heap.len() == self.heap.capacity() {
            self.collect(&[]);
        }
    }

    fn collect(&mut self, frames: &[Frame]) {
        self.templates
            .retain(|_, (unit, _)| unit.strong_count() != 0);
        let roots = self.root_set(frames);
        self.stats.reclaimed += self.heap.collect(roots);
        self.prune_realms();
        self.stats.collections += 1;
        // A full live heap needs another trace only when roots change.
        self.next_collection = if self.heap.len() == self.heap.capacity() {
            usize::MAX
        } else {
            self.heap
                .len()
                .saturating_mul(2)
                .max(64)
                .min(self.heap.capacity())
        };
    }
    fn execute(&mut self, source: &str, retain: bool) -> Result<Completion, Exception> {
        self.started = Instant::now();
        self.stats.uncaught_native = None;
        self.calls = 0;
        self.interrupt().map_err(Fault::exception)?;
        self.charge_text(source.encode_utf16().count())
            .map_err(Fault::exception)?;
        let input = Source::from_utf8(source.as_bytes())
            .map_err(|e| Exception::new(ExceptionKind::InputTooLarge, e.to_string()))?;
        let unit = compile(&input, Goal::Script).map_err(|e| match e {
            Error::Syntax { message, .. } => Exception::new(ExceptionKind::Syntax, message),
            Error::Limit { resource, .. } => Fault::Limit(resource).exception(),
            _ => Exception::new(ExceptionKind::Engine, format!("{e:?}")),
        })?;
        let value = self.interpret(Rc::new(unit)).map_err(|fault| {
            if let Fault::Native(kind, _) = &fault {
                self.stats.uncaught_native = Some(kind.name());
            }
            fault.exception()
        })?;
        self.interrupt().map_err(Fault::exception)?;
        let snapshot = value.snapshot();
        let root = if retain && matches!(snapshot, ScriptValue::Object | ScriptValue::String(_)) {
            Some(self.roots.insert(value))
        } else {
            None
        };
        Ok(Completion {
            value: snapshot,
            root,
        })
    }
}

impl Engine for Runtime {
    fn run(&mut self, source: &str, retain: bool, start: &mut dyn FnMut()) -> Run {
        if retain && self.roots.len() >= self.limits.roots {
            return Run::Refused(Fault::Limit("root handles").exception());
        }
        if self.cancellation.cancelled() {
            return Run::Refused(Fault::Limit("cancelled").exception());
        }
        if self.budget_remaining() == 0 {
            return Run::Refused(Fault::Limit("instructions").exception());
        }
        start();
        let result = self.execute(source, retain);
        self.frames.clear();
        self.temporary.clear();
        self.active_operands = 0;
        self.collect(&[]);
        self.symbols.prune(&self.heap);
        self.registries.retain(|k| self.heap.get(*k).is_some());
        self.publish();
        Run::Ran(result)
    }
    fn checkpoint(&mut self) -> Result<(), Exception> {
        // The host can pause at CheckpointStart. Charge only execution
        // time here, without resetting instruction or allocation budgets.
        self.started = Instant::now();
        let mut first_error = None;
        let result = self
            .drain_jobs(&mut first_error)
            .and_then(|()| self.cleanup_registries())
            .and_then(|()| self.drain_jobs(&mut first_error));
        #[cfg(any(test, feature = "test262-agents"))]
        let result = result.and_then(|()| self.run_agent_tasks(&mut first_error));
        self.publish();
        result.map_err(Fault::exception)?;
        first_error.map_or(Ok(()), Err)
    }
    fn budget_remaining(&self) -> usize {
        self.limits.instructions.saturating_sub(self.stats.steps)
    }
    fn release(&mut self, key: RootKey) {
        self.roots.remove(key);
    }
    fn rooted_count(&self) -> usize {
        self.roots.len()
    }
    fn is_rooted(&self, key: RootKey) -> bool {
        self.roots.get(key).is_some()
    }
    fn identical(&self, a: RootKey, b: RootKey) -> bool {
        matches!((self.roots.get(a),self.roots.get(b)),(Some(x),Some(y)) if x==y)
    }
    fn evaluate_module(&mut self, _: &str) -> Result<ScriptValue, Exception> {
        Err(Exception::new(
            ExceptionKind::Unsupported,
            "Boacam module evaluation requires a module loader",
        ))
    }
}

#[cfg(test)]
mod tests;

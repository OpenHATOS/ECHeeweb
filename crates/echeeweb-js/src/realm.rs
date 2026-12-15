//! The backend-neutral realm: script policy, host-job ordering, hooks and
//! rooted handles. Engines do the work through [`Engine`].

use std::{
    cell::RefCell,
    mem,
    rc::{Rc, Weak},
};

use crate::{
    ScriptValue,
    engine::{Completion, Engine, Run},
    roots::RootKey,
};

/// The largest script that a realm accepts, in bytes.
const MAX_SCRIPT_BYTES: usize = 128 * 1024;

/// The state that a realm and its handles share.
struct Core {
    engine: RefCell<Box<dyn Engine>>,
    /// Keys of handles that dropped. A handle may drop while the engine is
    /// busy, so the release waits here until the realm drains the queue.
    dropped: RefCell<Vec<RootKey>>,
}

/// The kind of a failure that a realm reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExceptionKind {
    /// The script did not parse.
    Syntax,
    /// The script threw a value.
    Thrown,
    /// A runtime limit stopped the script: loops, recursion, stack or the
    /// instruction budget of the realm.
    Limit,
    /// The engine failed internally.
    Engine,
    /// The script is larger than the accepted size.
    InputTooLarge,
    /// A script was started while another script runs on this thread.
    Reentrant,
    /// The feature is not supported yet.
    Unsupported,
    /// A handle belongs to another realm.
    WrongRealm,
    /// The value of a handle was released while the handle was in use.
    Released,
}

/// A typed failure of a realm.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exception {
    kind: ExceptionKind,
    message: String,
}

impl Exception {
    pub(crate) fn new(kind: ExceptionKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn kind(&self) -> ExceptionKind {
        self.kind
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for Exception {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Exception {}

/// How a script ended, as seen by a [`DebugHook`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Returned,
    Threw(ExceptionKind),
}

/// A step of a realm that a [`DebugHook`] sees, in order.
///
/// A refused script causes no event. A script that runs causes
/// `ScriptStart`, `ScriptEnd`, `CheckpointStart` and `CheckpointEnd`.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub enum DebugEvent<'a> {
    ScriptStart { source: &'a str },
    ScriptEnd { outcome: Outcome },
    CheckpointStart,
    CheckpointEnd { error: Option<ExceptionKind> },
}

/// Observes the steps of a realm. It can not change them.
pub trait DebugHook {
    fn event(&self, event: DebugEvent<'_>);
}

/// A value that a realm keeps alive until the handle drops.
///
/// A handle works only with the realm that made it. When the realm drops
/// first, the handle does nothing.
pub struct Rooted {
    core: Weak<Core>,
    value: ScriptValue,
    root: Option<RootKey>,
}

impl Drop for Rooted {
    fn drop(&mut self) {
        if let (Some(key), Some(core)) = (self.root, self.core.upgrade()) {
            if let Ok(mut engine) = core.engine.try_borrow_mut() {
                engine.release(key);
            } else {
                // A debugger hook or DOM callback can drop a handle mid-task.
                core.dropped.borrow_mut().push(key);
            }
        }
    }
}

/// A JavaScript realm with the DOM bindings of a page.
pub struct Realm {
    core: Rc<Core>,
    hook: Option<Rc<dyn DebugHook>>,
}

// A host callback must not use a second realm to recurse on the native
// stack and evade the frame and call limits of the first realm.
thread_local! {
    static ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
struct ScriptScope;
impl Drop for ScriptScope {
    fn drop(&mut self) {
        ACTIVE.set(false);
    }
}

impl Realm {
    pub(crate) fn with_engine(engine: Box<dyn Engine>) -> Self {
        Self {
            core: Rc::new(Core {
                engine: RefCell::new(engine),
                dropped: RefCell::new(Vec::new()),
            }),
            hook: None,
        }
    }

    /// Set or remove the debug hook of this realm.
    pub fn set_debug_hook(&mut self, hook: Option<Rc<dyn DebugHook>>) {
        self.hook = hook;
    }

    /// Run one classic script and its host jobs.
    ///
    /// The checkpoint runs after the script returns or throws. If the script
    /// throws, its exception is returned, and an error of the checkpoint is
    /// discarded.
    pub fn evaluate_script(&mut self, source: &str) -> Result<ScriptValue, Exception> {
        let completion = self.execute(source, false)?;
        if let Some(key) = completion.root {
            self.core.engine.borrow_mut().release(key);
        }
        Ok(completion.value)
    }

    /// Run one classic script, and keep its result alive in a handle.
    pub fn evaluate_rooted(&mut self, source: &str) -> Result<Rooted, Exception> {
        let completion = self.execute(source, true)?;
        Ok(Rooted {
            core: Rc::downgrade(&self.core),
            value: completion.value,
            root: completion.root,
        })
    }

    /// Evaluate module source. Modules are unsupported until #91, and the
    /// backend never runs the source as a script.
    pub fn evaluate_module(&mut self, source: &str) -> Result<ScriptValue, Exception> {
        self.drain();
        self.core.engine.borrow_mut().evaluate_module(source)
    }

    /// The value of a handle of this realm, while the handle is valid.
    pub fn inspect(&self, rooted: &Rooted) -> Result<ScriptValue, Exception> {
        self.check(rooted)?;
        Ok(rooted.value.clone())
    }

    /// Whether two handles of this realm hold the same object or primitive.
    pub fn same_object(&self, a: &Rooted, b: &Rooted) -> Result<bool, Exception> {
        self.check(a)?;
        self.check(b)?;
        Ok(match (a.root, b.root) {
            (Some(x), Some(y)) => self.core.engine.borrow().identical(x, y),
            (None, None) => a.value == b.value,
            _ => false,
        })
    }

    /// The number of values that this realm keeps alive.
    pub fn rooted_count(&self) -> usize {
        self.drain();
        self.core.engine.borrow().rooted_count()
    }

    /// Run one classic script. The error is the text of its exception.
    pub fn evaluate(&mut self, source: &str) -> Result<ScriptValue, String> {
        self.evaluate_script(source)
            .map_err(|error| error.message().to_owned())
    }

    /// Dispatch a DOM event to a node of the page.
    pub fn dispatch(&mut self, target: u64, event: &'static str) -> Result<(), String> {
        let script = format!("__echeewebDispatch('{target}', '{event}')");
        self.evaluate(&script).map(|_| ())
    }

    /// Run the timers that are due. Timers do nothing once the budget is spent.
    pub fn tick_timers(&mut self) -> Result<(), String> {
        if self.core.engine.borrow().budget_remaining() == 0 {
            return Ok(());
        }
        self.evaluate("__echeewebTimerTick()").map(|_| ())
    }

    fn check(&self, rooted: &Rooted) -> Result<(), Exception> {
        if Weak::ptr_eq(&rooted.core, &Rc::downgrade(&self.core)) {
            if rooted
                .root
                .is_some_and(|key| !self.core.engine.borrow().is_rooted(key))
            {
                return Err(released());
            }
            Ok(())
        } else {
            Err(Exception::new(
                ExceptionKind::WrongRealm,
                "The handle belongs to another realm",
            ))
        }
    }

    /// Release the keys of dropped handles. The engine must not be borrowed.
    fn drain(&self) {
        let keys = mem::take(&mut *self.core.dropped.borrow_mut());
        if keys.is_empty() {
            return;
        }
        let mut engine = self.core.engine.borrow_mut();
        for key in keys {
            engine.release(key);
        }
    }

    /// The host-job ordering of one script.
    ///
    /// The checkpoint runs whether the script returns or throws, as in the
    /// HTML clean-up after running a script. The result of the script wins
    /// over the checkpoint, so that a microtask cannot change it.
    fn execute(&mut self, source: &str, retain: bool) -> Result<Completion, Exception> {
        if ACTIVE.get() {
            return Err(Exception::new(
                ExceptionKind::Reentrant,
                "Nested script task",
            ));
        }
        self.drain();
        let outcome = self.run_steps(source, retain);
        self.drain();
        outcome
    }

    fn run_steps(&mut self, source: &str, retain: bool) -> Result<Completion, Exception> {
        if source.len() > MAX_SCRIPT_BYTES {
            return Err(Exception::new(
                ExceptionKind::InputTooLarge,
                "Script exceeds 128 KiB",
            ));
        }
        let hook = self.hook.clone();
        let mut engine = self.core.engine.borrow_mut();
        let run = {
            ACTIVE.set(true);
            let _scope = ScriptScope;
            engine.run(source, retain, &mut || {
                notify(&hook, DebugEvent::ScriptStart { source });
            })
        };
        let result = match run {
            Run::Refused(error) => return Err(error),
            Run::Ran(result) => result,
        };
        notify(
            &hook,
            DebugEvent::ScriptEnd {
                outcome: match &result {
                    Ok(_) => Outcome::Returned,
                    Err(error) => Outcome::Threw(error.kind()),
                },
            },
        );
        notify(&hook, DebugEvent::CheckpointStart);
        let checkpoint = {
            ACTIVE.set(true);
            let _scope = ScriptScope;
            engine.checkpoint()
        };
        notify(
            &hook,
            DebugEvent::CheckpointEnd {
                error: checkpoint.as_ref().err().map(Exception::kind),
            },
        );
        match (result, checkpoint) {
            (Err(error), _) => Err(error),
            (Ok(completion), Ok(())) => Ok(completion),
            (Ok(completion), Err(error)) => {
                if let Some(key) = completion.root {
                    engine.release(key);
                }
                Err(error)
            }
        }
    }
}

fn released() -> Exception {
    Exception::new(
        ExceptionKind::Released,
        "The value of the handle was released",
    )
}

fn notify(hook: &Option<Rc<dyn DebugHook>>, event: DebugEvent<'_>) {
    if let Some(hook) = hook {
        hook.event(event);
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, rc::Rc};

    use super::*;
    use crate::{engine::Completion, tests::Recorder};

    #[derive(Default)]
    struct State {
        sources: Vec<String>,
        modules: usize,
        scripted: VecDeque<Run>,
        budget: usize,
        checkpoint_error: Option<Exception>,
        checkpoints: usize,
        rooted: Vec<RootKey>,
        released: Vec<RootKey>,
    }

    type Shared = Rc<RefCell<State>>;

    /// An engine that plays back scripted runs and records every call.
    struct Fake(Shared);

    impl Engine for Fake {
        fn run(&mut self, source: &str, _retain: bool, on_start: &mut dyn FnMut()) -> Run {
            let run = {
                let mut state = self.0.borrow_mut();
                state.sources.push(source.to_owned());
                let run = state
                    .scripted
                    .pop_front()
                    .unwrap_or_else(|| ran(ScriptValue::Undefined));
                if let Run::Ran(Ok(Completion {
                    root: Some(key), ..
                })) = &run
                {
                    state.rooted.push(*key);
                }
                run
            };
            if let Run::Ran(_) = run {
                on_start();
            }
            run
        }

        fn checkpoint(&mut self) -> Result<(), Exception> {
            let mut state = self.0.borrow_mut();
            state.checkpoints += 1;
            state.checkpoint_error.take().map_or(Ok(()), Err)
        }

        fn budget_remaining(&self) -> usize {
            self.0.borrow().budget
        }

        fn release(&mut self, key: RootKey) {
            let mut state = self.0.borrow_mut();
            if let Some(position) = state.rooted.iter().position(|held| *held == key) {
                state.rooted.remove(position);
                state.released.push(key);
            }
        }

        fn rooted_count(&self) -> usize {
            self.0.borrow().rooted.len()
        }

        fn is_rooted(&self, key: RootKey) -> bool {
            self.0.borrow().rooted.contains(&key)
        }

        fn identical(&self, a: RootKey, b: RootKey) -> bool {
            a == b
        }

        fn evaluate_module(&mut self, _source: &str) -> Result<ScriptValue, Exception> {
            self.0.borrow_mut().modules += 1;
            Err(Exception::new(
                ExceptionKind::Unsupported,
                "ES modules are not supported until #91",
            ))
        }
    }

    fn fake_realm() -> (Realm, Shared) {
        let state = Shared::default();
        let realm = Realm::with_engine(Box::new(Fake(state.clone())));
        (realm, state)
    }

    fn ran(value: ScriptValue) -> Run {
        Run::Ran(Ok(Completion { value, root: None }))
    }

    fn object(index: u32) -> Run {
        Run::Ran(Ok(Completion {
            value: ScriptValue::Object,
            root: Some(key(index)),
        }))
    }

    fn key(index: u32) -> RootKey {
        RootKey {
            index,
            generation: 0,
        }
    }

    #[test]
    fn script_size_limit_refuses_before_the_engine_runs() {
        let (mut realm, state) = fake_realm();
        let error = realm
            .evaluate_script(&"a".repeat(MAX_SCRIPT_BYTES + 1))
            .unwrap_err();
        assert_eq!(error.kind(), ExceptionKind::InputTooLarge);
        assert_eq!(error.message(), "Script exceeds 128 KiB");
        assert!(state.borrow().sources.is_empty());
    }

    #[test]
    fn script_at_the_size_limit_runs() {
        let (mut realm, state) = fake_realm();
        realm
            .evaluate_script(&"a".repeat(MAX_SCRIPT_BYTES))
            .unwrap();
        assert_eq!(state.borrow().sources.len(), 1);
    }

    #[test]
    fn refused_script_skips_the_checkpoint_and_the_hooks() {
        let (mut realm, state) = fake_realm();
        let recorder = Recorder::attach(&mut realm);
        state
            .borrow_mut()
            .scripted
            .push_back(Run::Refused(Exception::new(
                ExceptionKind::Reentrant,
                "Nested script task",
            )));
        let error = realm.evaluate_script("1").unwrap_err();
        assert_eq!(error.kind(), ExceptionKind::Reentrant);
        assert_eq!(error.message(), "Nested script task");
        assert_eq!(state.borrow().checkpoints, 0);
        assert!(recorder.events().is_empty());
    }

    #[test]
    fn checkpoint_runs_after_a_throw_and_the_script_error_wins() {
        let (mut realm, state) = fake_realm();
        {
            let mut state = state.borrow_mut();
            state.scripted.push_back(Run::Ran(Err(Exception::new(
                ExceptionKind::Thrown,
                "first",
            ))));
            state.checkpoint_error = Some(Exception::new(ExceptionKind::Limit, "second"));
        }
        let error = realm.evaluate_script("throw").unwrap_err();
        assert_eq!(error.kind(), ExceptionKind::Thrown);
        assert_eq!(error.message(), "first");
        assert_eq!(state.borrow().checkpoints, 1);
    }

    #[test]
    fn checkpoint_error_after_success_is_reported_and_releases_the_root() {
        let (mut realm, state) = fake_realm();
        {
            let mut state = state.borrow_mut();
            state.scripted.push_back(object(3));
            state.checkpoint_error = Some(Exception::new(ExceptionKind::Limit, "budget"));
        }
        let error = realm.evaluate_script("({})").unwrap_err();
        assert_eq!(error.kind(), ExceptionKind::Limit);
        assert_eq!(error.message(), "budget");
        assert_eq!(state.borrow().released, vec![key(3)]);
        assert_eq!(realm.rooted_count(), 0);
    }

    #[test]
    fn hooks_see_the_script_then_the_checkpoint_in_order() {
        let (mut realm, _state) = fake_realm();
        let recorder = Recorder::attach(&mut realm);
        realm.evaluate_script("1").unwrap();
        assert_eq!(
            recorder.events(),
            [
                "start 1",
                "end Returned",
                "checkpoint",
                "checkpoint-end None",
            ]
        );
    }

    #[test]
    fn hooks_see_a_throw_before_the_checkpoint() {
        let (mut realm, state) = fake_realm();
        let recorder = Recorder::attach(&mut realm);
        state
            .borrow_mut()
            .scripted
            .push_back(Run::Ran(Err(Exception::new(ExceptionKind::Thrown, "x"))));
        realm.evaluate_script("throw x").unwrap_err();
        assert_eq!(
            recorder.events(),
            [
                "start throw x",
                "end Threw(Thrown)",
                "checkpoint",
                "checkpoint-end None",
            ]
        );
    }

    #[test]
    fn hooks_report_a_checkpoint_error() {
        let (mut realm, state) = fake_realm();
        let recorder = Recorder::attach(&mut realm);
        state.borrow_mut().checkpoint_error = Some(Exception::new(ExceptionKind::Limit, "budget"));
        realm.evaluate_script("1").unwrap_err();
        assert_eq!(
            recorder.events().last().unwrap(),
            "checkpoint-end Some(Limit)"
        );
    }

    #[test]
    fn removing_the_hook_stops_the_events() {
        let (mut realm, _state) = fake_realm();
        let recorder = Recorder::attach(&mut realm);
        realm.set_debug_hook(None);
        realm.evaluate_script("1").unwrap();
        assert!(recorder.events().is_empty());
    }

    #[test]
    fn evaluate_keeps_the_error_text_and_releases_unused_roots() {
        let (mut realm, state) = fake_realm();
        {
            let mut state = state.borrow_mut();
            state.scripted.push_back(object(1));
            state
                .scripted
                .push_back(Run::Ran(Err(Exception::new(ExceptionKind::Thrown, "boom"))));
        }
        assert_eq!(realm.evaluate("({})"), Ok(ScriptValue::Object));
        assert_eq!(state.borrow().released, vec![key(1)]);
        assert_eq!(realm.evaluate("throw 1"), Err("boom".to_owned()));
    }

    #[test]
    fn rooted_handle_holds_its_root_until_dropped() {
        let (mut realm, state) = fake_realm();
        state.borrow_mut().scripted.push_back(object(2));
        let rooted = realm.evaluate_rooted("({})").unwrap();
        assert_eq!(realm.rooted_count(), 1);
        assert_eq!(realm.inspect(&rooted), Ok(ScriptValue::Object));
        assert!(state.borrow().released.is_empty());
        drop(rooted);
        assert_eq!(realm.rooted_count(), 0);
        assert_eq!(state.borrow().released, vec![key(2)]);
    }

    #[test]
    fn a_handle_dropped_by_a_hook_mid_script_is_still_released() {
        struct DropOnStart(RefCell<Option<Rooted>>);

        impl DebugHook for DropOnStart {
            fn event(&self, event: DebugEvent<'_>) {
                if let DebugEvent::ScriptStart { .. } = event {
                    let taken = self.0.borrow_mut().take();
                    drop(taken);
                }
            }
        }

        let (mut realm, state) = fake_realm();
        state.borrow_mut().scripted.push_back(object(1));
        let held = realm.evaluate_rooted("({})").unwrap();
        let hook: Rc<dyn DebugHook> = Rc::new(DropOnStart(RefCell::new(Some(held))));
        realm.set_debug_hook(Some(hook));
        realm.evaluate_script("2").unwrap();
        assert_eq!(realm.rooted_count(), 0);
        assert_eq!(state.borrow().released, vec![key(1)]);
    }

    #[test]
    fn rooted_value_is_valid_while_live_and_reports_release() {
        let (mut realm, state) = fake_realm();
        state.borrow_mut().scripted.push_back(object(4));
        let rooted = realm.evaluate_rooted("({})").unwrap();
        assert_eq!(realm.inspect(&rooted), Ok(ScriptValue::Object));
        assert_eq!(realm.same_object(&rooted, &rooted), Ok(true));
        state.borrow_mut().rooted.clear();
        assert_eq!(
            realm.same_object(&rooted, &rooted).unwrap_err().kind(),
            ExceptionKind::Released
        );
        assert_eq!(
            realm.inspect(&rooted).unwrap_err().kind(),
            ExceptionKind::Released
        );
    }

    #[test]
    fn identity_compares_objects_and_primitives() {
        let (mut realm, state) = fake_realm();
        {
            let mut state = state.borrow_mut();
            state.scripted.push_back(object(1));
            state.scripted.push_back(object(2));
            state.scripted.push_back(ran(ScriptValue::Number(1.0)));
            state.scripted.push_back(ran(ScriptValue::Number(1.0)));
        }
        let a = realm.evaluate_rooted("a").unwrap();
        let b = realm.evaluate_rooted("b").unwrap();
        assert_eq!(realm.same_object(&a, &b), Ok(false));
        let c = realm.evaluate_rooted("1").unwrap();
        let d = realm.evaluate_rooted("1").unwrap();
        assert_eq!(realm.same_object(&c, &d), Ok(true));
        assert_eq!(realm.same_object(&a, &c), Ok(false));
    }

    #[test]
    fn rooted_number_needs_no_root() {
        let (mut realm, state) = fake_realm();
        state
            .borrow_mut()
            .scripted
            .push_back(ran(ScriptValue::Number(2.0)));
        let rooted = realm.evaluate_rooted("2").unwrap();
        assert_eq!(realm.rooted_count(), 0);
        assert_eq!(realm.inspect(&rooted), Ok(ScriptValue::Number(2.0)));
    }

    #[test]
    fn rooted_handle_from_another_realm_is_refused() {
        let (mut first, first_state) = fake_realm();
        let (second, _) = fake_realm();
        first_state.borrow_mut().scripted.push_back(object(1));
        let rooted = first.evaluate_rooted("({})").unwrap();
        let error = second.inspect(&rooted).unwrap_err();
        assert_eq!(error.kind(), ExceptionKind::WrongRealm);
        assert_eq!(second.rooted_count(), 0);
        drop(rooted);
        assert_eq!(first.rooted_count(), 0);
        assert_eq!(first_state.borrow().released, vec![key(1)]);
    }

    #[test]
    fn rooted_handle_outliving_its_realm_does_nothing() {
        let (mut realm, state) = fake_realm();
        state.borrow_mut().scripted.push_back(object(1));
        let rooted = realm.evaluate_rooted("({})").unwrap();
        drop(realm);
        drop(rooted);
        assert!(state.borrow().released.is_empty());
    }

    #[test]
    fn dispatch_builds_the_event_script_and_runs_the_checkpoint() {
        let (mut realm, state) = fake_realm();
        realm.dispatch(7, "load").unwrap();
        let state = state.borrow();
        assert_eq!(state.sources, ["__echeewebDispatch('7', 'load')"]);
        assert_eq!(state.checkpoints, 1);
    }

    #[test]
    fn timer_tick_is_skipped_when_the_budget_is_spent() {
        let (mut realm, state) = fake_realm();
        realm.tick_timers().unwrap();
        assert!(state.borrow().sources.is_empty());
    }

    #[test]
    fn timer_tick_runs_while_the_budget_remains() {
        let (mut realm, state) = fake_realm();
        state.borrow_mut().budget = 5;
        realm.tick_timers().unwrap();
        assert_eq!(state.borrow().sources, ["__echeewebTimerTick()"]);
    }

    #[test]
    fn module_evaluation_is_delegated_and_never_runs_a_script() {
        let (mut realm, state) = fake_realm();
        let recorder = Recorder::attach(&mut realm);
        let error = realm.evaluate_module("export const x = 1").unwrap_err();
        assert_eq!(error.kind(), ExceptionKind::Unsupported);
        assert!(error.message().contains("#91"));
        let state = state.borrow();
        assert_eq!(state.modules, 1);
        assert!(state.sources.is_empty());
        assert_eq!(state.checkpoints, 0);
        assert!(recorder.events().is_empty());
    }

    #[test]
    fn engine_trait_is_object_safe() {
        let state = Shared::default();
        let _: Box<dyn Engine> = Box::new(Fake(state));
    }
}

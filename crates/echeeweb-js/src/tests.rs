//! Behaviour of the realm on the Boa backend, through the public API only.

use std::{cell::RefCell, rc::Rc};

use crate::{DebugEvent, DebugHook, DomHost, Exception, ExceptionKind, Realm, ScriptValue};

pub(crate) struct EmptyDocument;

impl DomHost for EmptyDocument {
    fn location(&self) -> [String; 9] {
        Default::default()
    }
    fn navigate(&self, _: &str, _: bool) -> Result<(), &'static str> {
        Ok(())
    }
    fn element_by_id(&self, _: &str) -> Option<u64> {
        None
    }
    fn set_attribute(&self, _: u64, _: &str, _: &str) {}
    fn bounding_rect(&self, _: u64) -> Option<[f64; 4]> {
        None
    }
    fn query_selector(&self, _: &str) -> Option<u64> {
        None
    }
    fn text_content(&self, _: u64) -> Option<String> {
        None
    }
    fn set_text_content(&self, _: u64, _: &str) {}
}

/// A host that records navigations and can run a script on a second realm.
#[derive(Default)]
struct Nester {
    navigated: RefCell<Vec<String>>,
    other: RefCell<Option<Realm>>,
    outcome: RefCell<Option<Result<ScriptValue, Exception>>>,
}

impl DomHost for Nester {
    fn location(&self) -> [String; 9] {
        Default::default()
    }
    fn navigate(&self, target: &str, _: bool) -> Result<(), &'static str> {
        self.navigated.borrow_mut().push(target.to_owned());
        if let Some(other) = self.other.borrow_mut().as_mut() {
            *self.outcome.borrow_mut() = Some(other.evaluate_script("1"));
        }
        Ok(())
    }
    fn element_by_id(&self, _: &str) -> Option<u64> {
        None
    }
    fn set_attribute(&self, _: u64, _: &str, _: &str) {}
    fn bounding_rect(&self, _: u64) -> Option<[f64; 4]> {
        None
    }
    fn query_selector(&self, _: &str) -> Option<u64> {
        None
    }
    fn text_content(&self, _: u64) -> Option<String> {
        None
    }
    fn set_text_content(&self, _: u64, _: &str) {}
}

/// Records the steps of a realm as short labels.
#[derive(Default)]
pub(crate) struct Recorder {
    events: RefCell<Vec<String>>,
}

impl Recorder {
    pub(crate) fn attach(realm: &mut Realm) -> Rc<Self> {
        let recorder = Rc::new(Self::default());
        realm.set_debug_hook(Some(recorder.clone()));
        recorder
    }

    pub(crate) fn events(&self) -> Vec<String> {
        self.events.borrow().clone()
    }
}

impl DebugHook for Recorder {
    fn event(&self, event: DebugEvent<'_>) {
        let label = match event {
            DebugEvent::ScriptStart { source } => format!("start {source}"),
            DebugEvent::ScriptEnd { outcome } => format!("end {outcome:?}"),
            DebugEvent::CheckpointStart => "checkpoint".to_owned(),
            DebugEvent::CheckpointEnd { error } => format!("checkpoint-end {error:?}"),
        };
        self.events.borrow_mut().push(label);
    }
}

fn realm() -> Realm {
    Realm::new(Rc::new(EmptyDocument)).unwrap()
}

#[test]
fn nested_expressions_report_an_error() {
    std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(|| {
            let mut realm = realm();
            let expression = format!("{}0{}", "(".repeat(250), ")".repeat(250));
            assert!(
                realm
                    .evaluate(&expression)
                    .unwrap_err()
                    .contains("nesting limit")
            );
            assert!(matches!(
                realm.evaluate("1 + 2"),
                Ok(ScriptValue::Number(3.0))
            ));
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn zero_delay_timeout_runs_on_timer_tick() {
    let mut realm = realm();
    realm
        .evaluate("let value = 0; setTimeout((next) => { value = next; }, 0, 42);")
        .unwrap();
    assert!(matches!(
        realm.evaluate("value"),
        Ok(ScriptValue::Number(0.0))
    ));
    realm.tick_timers().unwrap();
    assert!(matches!(
        realm.evaluate("value"),
        Ok(ScriptValue::Number(42.0))
    ));
}

#[test]
fn microtask_checkpoint_runs_after_a_throwing_script() {
    let mut realm = realm();
    let error = realm
        .evaluate("var x = 0; Promise.resolve().then(() => x = 1); throw Error('oops');")
        .unwrap_err();
    assert!(error.contains("oops"), "{error}");
    assert!(matches!(realm.evaluate("x"), Ok(ScriptValue::Number(1.0))));
}

#[test]
fn microtask_checkpoint_runs_after_a_successful_script() {
    let mut realm = realm();
    realm
        .evaluate("var x = 0; Promise.resolve().then(() => x = 1);")
        .unwrap();
    assert!(matches!(realm.evaluate("x"), Ok(ScriptValue::Number(1.0))));
}

#[test]
fn microtask_checkpoint_runs_each_callback_once() {
    let mut realm = realm();
    realm
        .evaluate("var n = 0; Promise.resolve().then(() => n++); throw Error('oops');")
        .unwrap_err();
    assert!(matches!(realm.evaluate("n"), Ok(ScriptValue::Number(1.0))));
    assert!(matches!(realm.evaluate("n"), Ok(ScriptValue::Number(1.0))));
    realm
        .evaluate("Promise.resolve().then(() => n++);")
        .unwrap();
    assert!(matches!(realm.evaluate("n"), Ok(ScriptValue::Number(2.0))));
}

#[test]
fn checkpoint_keeps_the_original_script_error() {
    let mut realm = realm();
    let error = realm
        .evaluate("Promise.resolve().then(() => { while (true) {} }); throw Error('first');")
        .unwrap_err();
    assert!(error.contains("first"), "{error}");
    assert!(matches!(
        realm.evaluate("1 + 2"),
        Ok(ScriptValue::Number(3.0))
    ));
}

#[test]
fn thrown_error_text_is_captured_before_the_checkpoint() {
    let mut realm = realm();
    let error = realm
        .evaluate(
            "var e = Error('first'); Promise.resolve().then(() => e.message = 'changed'); throw e;",
        )
        .unwrap_err();
    assert!(error.contains("first"), "{error}");
    match realm.evaluate("e.message") {
        Ok(ScriptValue::String(message)) => assert_eq!(message, "changed"),
        other => panic!("unexpected result: {other:?}"),
    }
}

#[test]
fn errors_are_typed_by_their_source() {
    let mut realm = realm();
    let kind = |realm: &mut Realm, source: &str| realm.evaluate_script(source).unwrap_err().kind();
    assert_eq!(kind(&mut realm, "throw Error('x')"), ExceptionKind::Thrown);
    assert_eq!(kind(&mut realm, "("), ExceptionKind::Syntax);
    assert_eq!(kind(&mut realm, "eval('(')"), ExceptionKind::Thrown);
    assert_eq!(kind(&mut realm, "while (true) {}"), ExceptionKind::Limit);
    assert_eq!(
        kind(&mut realm, "function f() { return f(); } f()"),
        ExceptionKind::Limit
    );
}

#[test]
fn instruction_budget_stops_scripts_and_timers_for_good() {
    let mut realm = realm();
    let mut limited = None;
    for _ in 0..1_000 {
        if let Err(error) = realm.evaluate_script("for (let i = 0; i < 9000; i++) {}") {
            limited = Some(error);
            break;
        }
    }
    assert_eq!(
        limited.expect("the budget runs out").kind(),
        ExceptionKind::Limit
    );
    assert_eq!(
        realm.evaluate_script("1").unwrap_err().kind(),
        ExceptionKind::Limit
    );
    realm.tick_timers().unwrap();
}

#[test]
fn rooted_objects_are_held_until_the_handle_drops() {
    let mut realm = realm();
    let rooted = realm.evaluate_rooted("({ a: 1 })").unwrap();
    assert_eq!(realm.rooted_count(), 1);
    assert_eq!(realm.inspect(&rooted), Ok(ScriptValue::Object));
    drop(rooted);
    assert_eq!(realm.rooted_count(), 0);
}

#[test]
fn rooted_numbers_need_no_root() {
    let mut realm = realm();
    let rooted = realm.evaluate_rooted("1 + 2").unwrap();
    assert_eq!(realm.rooted_count(), 0);
    assert_eq!(realm.inspect(&rooted), Ok(ScriptValue::Number(3.0)));
}

#[test]
fn rooted_handles_compare_object_identity() {
    let mut realm = realm();
    let shared = realm.evaluate_rooted("globalThis.shared = {}").unwrap();
    let same = realm.evaluate_rooted("globalThis.shared").unwrap();
    let other = realm.evaluate_rooted("({})").unwrap();
    assert_eq!(realm.same_object(&shared, &same), Ok(true));
    assert_eq!(realm.same_object(&shared, &other), Ok(false));
}

#[test]
fn rooted_handles_belong_to_their_realm() {
    let mut first = realm();
    let second = realm();
    let rooted = first.evaluate_rooted("({})").unwrap();
    assert_eq!(
        second.inspect(&rooted).unwrap_err().kind(),
        ExceptionKind::WrongRealm
    );
    assert_eq!(second.rooted_count(), 0);
    drop(rooted);
    assert_eq!(first.rooted_count(), 0);
}

#[test]
fn dropping_the_realm_leaves_its_handles_inert() {
    let host = Rc::new(EmptyDocument);
    let weak = Rc::downgrade(&host);
    let mut first = Realm::boa(host).unwrap();
    let rooted = first
        .evaluate_rooted("globalThis.privateValue = { a: [1, 2] }")
        .unwrap();
    assert!(weak.upgrade().is_some());
    drop(first);
    assert!(weak.upgrade().is_none());
    let mut next = realm();
    assert_eq!(
        next.inspect(&rooted).unwrap_err().kind(),
        ExceptionKind::WrongRealm
    );
    assert_eq!(
        next.evaluate_script("typeof privateValue"),
        Ok(ScriptValue::String("undefined".into()))
    );
    drop(rooted);
}

#[test]
fn a_script_cannot_start_another_script_from_a_host_callback() {
    let host = Rc::new(Nester::default());
    let mut outer = Realm::new(host.clone()).unwrap();
    *host.other.borrow_mut() = Some(realm());
    outer.evaluate("location.assign('inner')").unwrap();
    let error = host.outcome.borrow_mut().take().unwrap().unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::Reentrant);
    assert_eq!(error.message(), "Nested script task");
}

#[test]
fn host_callbacks_work_in_jobs_run_by_the_checkpoint() {
    let host = Rc::new(Nester::default());
    let mut realm = Realm::new(host.clone()).unwrap();
    realm
        .evaluate("Promise.resolve().then(() => location.assign('job'))")
        .unwrap();
    assert_eq!(*host.navigated.borrow(), ["job"]);
}

#[test]
fn hooks_see_a_throw_before_the_checkpoint() {
    let mut realm = realm();
    let recorder = Recorder::attach(&mut realm);
    realm.evaluate_script("throw Error('x')").unwrap_err();
    assert_eq!(
        recorder.events(),
        [
            "start throw Error('x')",
            "end Threw(Thrown)",
            "checkpoint",
            "checkpoint-end None",
        ]
    );
}

#[test]
fn modules_are_unsupported_until_issue_91_and_never_run_as_scripts() {
    let mut realm = realm();
    let error = realm.evaluate_module("globalThis.ran = true;").unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::Unsupported);
    assert!(error.message().contains("Module execution"));
    assert_eq!(
        realm.evaluate("typeof ran"),
        Ok(ScriptValue::String("undefined".to_owned()))
    );
}

#[test]
fn string_handles_compare_original_utf16_units() {
    let mut realm = realm();
    let surrogate = realm.evaluate_rooted(r#"'\uD800'"#).unwrap();
    let equal = realm
        .evaluate_rooted("String.fromCharCode(0xd800)")
        .unwrap();
    let literal = realm.evaluate_rooted(r#"'\\uD800'"#).unwrap();
    // Display text is escaped for the existing browser protocol.
    assert_eq!(realm.inspect(&surrogate), realm.inspect(&literal));
    assert_eq!(realm.same_object(&surrogate, &equal), Ok(true));
    assert_eq!(realm.same_object(&surrogate, &literal), Ok(false));
    drop((surrogate, equal, literal));
    assert_eq!(realm.rooted_count(), 0);
}

#[test]
fn boa_callback_cannot_start_boacam() {
    let host = Rc::new(Nester::default());
    let mut outer = Realm::new(host.clone()).unwrap();
    *host.other.borrow_mut() = Some(
        crate::boacam::runtime::Runtime::new(Default::default())
            .unwrap()
            .into_realm(),
    );
    outer.evaluate("location.assign('nested')").unwrap();
    assert_eq!(
        host.outcome
            .borrow_mut()
            .take()
            .unwrap()
            .unwrap_err()
            .kind(),
        ExceptionKind::Reentrant
    );
}

#[test]
fn debugger_can_run_another_realm_after_checkpoint() {
    struct Probe(
        RefCell<Realm>,
        RefCell<Option<Result<ScriptValue, Exception>>>,
    );
    impl DebugHook for Probe {
        fn event(&self, event: DebugEvent<'_>) {
            if matches!(event, DebugEvent::CheckpointEnd { .. }) {
                *self.1.borrow_mut() = Some(self.0.borrow_mut().evaluate_script("42"));
            }
        }
    }
    let mut outer = realm();
    let hook = Rc::new(Probe(RefCell::new(realm()), RefCell::default()));
    outer.set_debug_hook(Some(hook.clone()));
    outer.evaluate_script("1").unwrap();
    assert_eq!(
        hook.1.borrow_mut().take().unwrap(),
        Ok(ScriptValue::Number(42.))
    );
}

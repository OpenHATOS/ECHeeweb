//! The Boa realm and a narrow host interface for the live DOM.

use std::{cell::RefCell, rc::Rc};

use boa_engine::{Context, JsNativeError, JsResult, JsValue, NativeFunction, Source, js_string};

pub trait DomHost {
    fn location(&self) -> [String; 9];
    fn navigate(&self, target: &str, replace: bool) -> Result<(), &'static str>;
    fn element_by_id(&self, name: &str) -> Option<u64>;
    fn set_attribute(&self, node: u64, name: &str, value: &str);
    fn bounding_rect(&self, id: u64) -> Option<[f64; 4]>;
    fn query_selector(&self, selector: &str) -> Option<u64>;
    fn text_content(&self, id: u64) -> Option<String>;
    fn set_text_content(&self, id: u64, value: &str);
}

thread_local! {
    static ACTIVE_HOST: RefCell<Option<Rc<dyn DomHost>>> = const { RefCell::new(None) };
}

struct HostScope;

impl Drop for HostScope {
    fn drop(&mut self) {
        ACTIVE_HOST.take();
    }
}

pub struct Realm {
    context: Context,
    host: Rc<dyn DomHost>,
}

impl Realm {
    pub fn new(host: Rc<dyn DomHost>) -> Result<Self, String> {
        let mut context = Context::builder()
            .can_block(false)
            .instructions_remaining(1_000_000)
            .build()
            .map_err(|error| error.to_string())?;
        context
            .runtime_limits_mut()
            .set_loop_iteration_limit(10_000);
        context.runtime_limits_mut().set_recursion_limit(64);
        for (name, arity, function) in [
            ("__location", 0, NativeFunction::from_fn_ptr(location)),
            ("__navigate", 2, NativeFunction::from_fn_ptr(navigate)),
            ("__byId", 1, NativeFunction::from_fn_ptr(by_id)),
            ("__setAttr", 3, NativeFunction::from_fn_ptr(set_attr)),
            ("__rect", 1, NativeFunction::from_fn_ptr(rect)),
            ("__query", 1, NativeFunction::from_fn_ptr(query)),
            ("__getText", 1, NativeFunction::from_fn_ptr(get_text)),
            ("__setText", 2, NativeFunction::from_fn_ptr(set_text)),
        ] {
            context
                .register_global_builtin_callable(js_string!(name), arity, function)
                .map_err(|error| error.to_string())?;
        }
        context
            .eval(Source::from_bytes(include_str!("dom.js")))
            .map_err(|error| error.to_string())?;
        Ok(Self { context, host })
    }

    pub fn dispatch(&mut self, target: u64, event: &'static str) -> Result<(), String> {
        let script = format!("__echeewebDispatch('{target}', '{event}')");
        self.evaluate(&script).map(|_| ())
    }

    pub fn tick_timers(&mut self) -> Result<(), String> {
        if self.context.instructions_remaining() == 0 {
            return Ok(());
        }
        self.evaluate("__echeewebTimerTick()").map(|_| ())
    }

    /// Evaluate one script and run its queued microtasks on the page thread.
    ///
    /// The microtask checkpoint runs whether the script returns or throws, as
    /// in the HTML clean-up after running script. If the script throws, its
    /// error is returned and an error from the checkpoint is discarded. The
    /// instruction and loop limits of the context apply to the checkpoint too.
    pub fn evaluate(&mut self, source: &str) -> Result<ScriptValue, String> {
        if source.len() > 128 * 1024 {
            return Err("Script exceeds 128 KiB".into());
        }
        let _scope = ACTIVE_HOST.with_borrow_mut(|active| {
            if active.is_some() {
                return Err("Nested script task");
            }
            *active = Some(self.host.clone());
            Ok(HostScope)
        })?;
        // Capture the error text before the checkpoint, so that microtasks
        // cannot change the message of a thrown error object.
        let result = self
            .context
            .eval(Source::from_bytes(source))
            .map_err(|error| error.to_string());
        let checkpoint = self.context.run_jobs();
        let value = result?;
        checkpoint.map_err(|error| error.to_string())?;
        Ok(ScriptValue::from(value))
    }
}

#[derive(Debug)]
pub enum ScriptValue {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(String),
    Object,
}

impl From<JsValue> for ScriptValue {
    fn from(value: JsValue) -> Self {
        if value.is_undefined() {
            Self::Undefined
        } else if value.is_null() {
            Self::Null
        } else if let Some(value) = value.as_boolean() {
            Self::Boolean(value)
        } else if let Some(value) = value.as_number() {
            Self::Number(value)
        } else if let Some(value) = value.as_string() {
            Self::String(value.to_std_string_escaped())
        } else {
            Self::Object
        }
    }
}

fn host<T>(action: impl FnOnce(&dyn DomHost) -> T) -> JsResult<T> {
    ACTIVE_HOST.with_borrow(|host| {
        host.as_deref()
            .map(action)
            .ok_or_else(|| JsNativeError::typ().with_message("No page DOM").into())
    })
}

fn text(value: Option<&JsValue>) -> JsResult<String> {
    value
        .and_then(JsValue::as_string)
        .map(|value| value.to_std_string_escaped())
        .ok_or_else(|| {
            JsNativeError::typ()
                .with_message("Expected a string")
                .into()
        })
}

fn id(value: Option<&JsValue>) -> JsResult<u64> {
    text(value)?
        .parse()
        .map_err(|_| JsNativeError::typ().with_message("Invalid DOM node").into())
}

fn location(_: &JsValue, _: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let parts = host(|host| host.location())?;
    Ok(boa_engine::object::builtins::JsArray::from_iter(
        parts.map(|part| JsValue::from(js_string!(part))),
        context,
    )
    .into())
}

fn navigate(_: &JsValue, args: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    let target = text(args.first())?;
    let replace = args.get(1).and_then(JsValue::as_boolean).unwrap_or(false);
    host(|host| host.navigate(&target, replace))?
        .map_err(|message| JsNativeError::typ().with_message(message))?;
    Ok(JsValue::undefined())
}

fn by_id(_: &JsValue, args: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    let name = text(args.first())?;
    Ok(host(|host| host.element_by_id(&name))?
        .map_or(JsValue::null(), |id| js_string!(id.to_string()).into()))
}

fn set_attr(_: &JsValue, args: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    let id = id(args.first())?;
    let name = text(args.get(1))?;
    let value = text(args.get(2))?;
    if name.is_empty()
        || name
            .chars()
            .any(|ch| ch.is_whitespace() || matches!(ch, '\0' | '/' | '=' | '>' | '<' | '"' | '\''))
    {
        return Err(JsNativeError::typ()
            .with_message("Invalid attribute name")
            .into());
    }
    if name.len() > 1024 || value.len() > 128 * 1024 {
        return Err(JsNativeError::range()
            .with_message("Attribute exceeds the size limit")
            .into());
    }
    host(|host| host.set_attribute(id, &name, &value))?;
    Ok(JsValue::undefined())
}

fn rect(_: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let id = id(args.first())?;
    let values = host(|host| host.bounding_rect(id))?.unwrap_or_default();
    Ok(boa_engine::object::builtins::JsArray::from_iter(values.map(JsValue::from), context).into())
}

fn query(_: &JsValue, args: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    let selector = text(args.first())?;
    Ok(host(|host| host.query_selector(&selector))?
        .map_or(JsValue::null(), |id| js_string!(id.to_string()).into()))
}

fn get_text(_: &JsValue, args: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    let id = id(args.first())?;
    Ok(host(|host| host.text_content(id))?
        .map_or(JsValue::null(), |value| js_string!(value).into()))
}

fn set_text(_: &JsValue, args: &[JsValue], _: &mut Context) -> JsResult<JsValue> {
    let id = id(args.first())?;
    let value = text(args.get(1))?;
    if value.len() > 128 * 1024 {
        return Err(JsNativeError::range()
            .with_message("DOM text exceeds 128 KiB")
            .into());
    }
    host(|host| host.set_text_content(id, &value))?;
    Ok(JsValue::undefined())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct EmptyDocument;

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

    #[test]
    fn nested_expressions_report_an_error() {
        std::thread::Builder::new()
            .stack_size(64 * 1024 * 1024)
            .spawn(|| {
                let mut realm = Realm::new(Rc::new(EmptyDocument)).unwrap();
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
        let mut realm = Realm::new(Rc::new(EmptyDocument)).unwrap();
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
        let mut realm = Realm::new(Rc::new(EmptyDocument)).unwrap();
        let error = realm
            .evaluate("var x = 0; Promise.resolve().then(() => x = 1); throw Error('oops');")
            .unwrap_err();
        assert!(error.contains("oops"), "{error}");
        assert!(matches!(realm.evaluate("x"), Ok(ScriptValue::Number(1.0))));
    }

    #[test]
    fn microtask_checkpoint_runs_after_a_successful_script() {
        let mut realm = Realm::new(Rc::new(EmptyDocument)).unwrap();
        realm
            .evaluate("var x = 0; Promise.resolve().then(() => x = 1);")
            .unwrap();
        assert!(matches!(realm.evaluate("x"), Ok(ScriptValue::Number(1.0))));
    }

    #[test]
    fn microtask_checkpoint_runs_each_callback_once() {
        let mut realm = Realm::new(Rc::new(EmptyDocument)).unwrap();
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
        let mut realm = Realm::new(Rc::new(EmptyDocument)).unwrap();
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
        let mut realm = Realm::new(Rc::new(EmptyDocument)).unwrap();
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
}

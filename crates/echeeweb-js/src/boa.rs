//! The Boa backend. Boa types do not leave this module.

use std::{cell::RefCell, rc::Rc};

use boa_engine::{
    Context, JsError, JsNativeError, JsValue, NativeFunction, Source, error::EngineError,
    js_string, object::builtins::JsArray,
};

use crate::{
    DomHost, ScriptValue,
    engine::{Completion, Engine, Run},
    realm::{Exception, ExceptionKind},
    roots::{RootKey, Slots},
};

thread_local! {
    static ACTIVE_HOST: RefCell<Option<Rc<dyn DomHost>>> = const { RefCell::new(None) };
}

/// Keeps the page host bound to this thread, and unbinds it on drop.
struct HostScope;

impl HostScope {
    fn bind(host: &Rc<dyn DomHost>) -> Self {
        ACTIVE_HOST.with_borrow_mut(|active| *active = Some(host.clone()));
        Self
    }
}

impl Drop for HostScope {
    fn drop(&mut self) {
        ACTIVE_HOST.take();
    }
}

pub(crate) struct BoaEngine {
    // Declared first, so that the rooted values drop before the context.
    roots: Slots<JsValue>,
    context: Context,
    host: Rc<dyn DomHost>,
}

impl BoaEngine {
    pub(crate) fn new(host: Rc<dyn DomHost>) -> Result<Self, Exception> {
        let mut context = Context::builder()
            .can_block(false)
            .instructions_remaining(1_000_000)
            .build()
            .map_err(|error| Exception::new(ExceptionKind::Engine, error.to_string()))?;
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
                .map_err(|error| Exception::new(ExceptionKind::Engine, error.to_string()))?;
        }
        context
            .eval(Source::from_bytes(include_str!("dom.js")))
            .map_err(|error| exception(&error))?;
        Ok(Self {
            roots: Slots::new(),
            context,
            host,
        })
    }

    fn completion(&mut self, value: JsValue) -> Completion {
        let script = script_value(&value);
        // Display strings escape unpaired surrogates. Keep the original code
        // units for strict equality, just as we keep the original object.
        let root = matches!(script, ScriptValue::Object | ScriptValue::String(_))
            .then(|| self.roots.insert(value));
        Completion {
            value: script,
            root,
        }
    }
}

impl Engine for BoaEngine {
    fn run(&mut self, source: &str, _retain: bool, on_start: &mut dyn FnMut()) -> Run {
        if ACTIVE_HOST.with_borrow(Option::is_some) {
            return Run::Refused(Exception::new(
                ExceptionKind::Reentrant,
                "Nested script task",
            ));
        }
        let _scope = HostScope::bind(&self.host);
        on_start();
        // A SyntaxError from eval() inside a valid script is a runtime throw.
        let script =
            match boa_engine::Script::parse(Source::from_bytes(source), None, &mut self.context) {
                Ok(script) => script,
                Err(error) if error.as_native().is_some_and(JsNativeError::is_syntax) => {
                    return Run::Ran(Err(Exception::new(
                        ExceptionKind::Syntax,
                        error.to_string(),
                    )));
                }
                Err(error) => return Run::Ran(Err(exception(&error))),
            };
        match script.evaluate(&mut self.context) {
            Ok(value) => Run::Ran(Ok(self.completion(value))),
            Err(error) => Run::Ran(Err(exception(&error))),
        }
    }

    fn checkpoint(&mut self) -> Result<(), Exception> {
        // Jobs call the host too, so the host stays bound during the checkpoint.
        let _scope = HostScope::bind(&self.host);
        self.context.run_jobs().map_err(|error| exception(&error))
    }

    fn budget_remaining(&self) -> usize {
        self.context.instructions_remaining()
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
        match (self.roots.get(a), self.roots.get(b)) {
            (Some(a), Some(b)) => JsValue::strict_equals(a, b),
            _ => false,
        }
    }

    fn evaluate_module(&mut self, _source: &str) -> Result<ScriptValue, Exception> {
        // Modules are not run as scripts. The source is not evaluated here.
        Err(Exception::new(
            ExceptionKind::Unsupported,
            "Module execution is unavailable in this adapter",
        ))
    }
}

/// Map a Boa error to a typed exception. The message is the Boa text, as before.
fn exception(error: &JsError) -> Exception {
    let kind = match error.as_engine() {
        Some(EngineError::Panic(_)) => ExceptionKind::Engine,
        // Runtime limits and the instruction budget.
        Some(_) => ExceptionKind::Limit,
        None => ExceptionKind::Thrown,
    };
    Exception::new(kind, error.to_string())
}

fn script_value(value: &JsValue) -> ScriptValue {
    if value.is_undefined() {
        ScriptValue::Undefined
    } else if value.is_null() {
        ScriptValue::Null
    } else if let Some(value) = value.as_boolean() {
        ScriptValue::Boolean(value)
    } else if let Some(value) = value.as_number() {
        ScriptValue::Number(value)
    } else if let Some(value) = value.as_string() {
        ScriptValue::String(value.to_std_string_escaped())
    } else {
        ScriptValue::Object
    }
}

fn host<T>(action: impl FnOnce(&dyn DomHost) -> T) -> boa_engine::JsResult<T> {
    ACTIVE_HOST.with_borrow(|host| {
        host.as_deref()
            .map(action)
            .ok_or_else(|| JsNativeError::typ().with_message("No page DOM").into())
    })
}

fn text(value: Option<&JsValue>) -> boa_engine::JsResult<String> {
    value
        .and_then(JsValue::as_string)
        .map(|value| value.to_std_string_escaped())
        .ok_or_else(|| {
            JsNativeError::typ()
                .with_message("Expected a string")
                .into()
        })
}

fn id(value: Option<&JsValue>) -> boa_engine::JsResult<u64> {
    text(value)?
        .parse()
        .map_err(|_| JsNativeError::typ().with_message("Invalid DOM node").into())
}

fn location(_: &JsValue, _: &[JsValue], context: &mut Context) -> boa_engine::JsResult<JsValue> {
    let parts = host(|host| host.location())?;
    Ok(JsArray::from_iter(parts.map(|part| JsValue::from(js_string!(part))), context).into())
}

fn navigate(_: &JsValue, args: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
    let target = text(args.first())?;
    let replace = args.get(1).and_then(JsValue::as_boolean).unwrap_or(false);
    host(|host| host.navigate(&target, replace))?
        .map_err(|message| JsNativeError::typ().with_message(message))?;
    Ok(JsValue::undefined())
}

fn by_id(_: &JsValue, args: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
    let name = text(args.first())?;
    Ok(host(|host| host.element_by_id(&name))?
        .map_or(JsValue::null(), |id| js_string!(id.to_string()).into()))
}

fn set_attr(_: &JsValue, args: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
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

fn rect(_: &JsValue, args: &[JsValue], context: &mut Context) -> boa_engine::JsResult<JsValue> {
    let id = id(args.first())?;
    let values = host(|host| host.bounding_rect(id))?.unwrap_or_default();
    Ok(JsArray::from_iter(values.map(JsValue::from), context).into())
}

fn query(_: &JsValue, args: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
    let selector = text(args.first())?;
    Ok(host(|host| host.query_selector(&selector))?
        .map_or(JsValue::null(), |id| js_string!(id.to_string()).into()))
}

fn get_text(_: &JsValue, args: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
    let id = id(args.first())?;
    Ok(host(|host| host.text_content(id))?
        .map_or(JsValue::null(), |value| js_string!(value).into()))
}

fn set_text(_: &JsValue, args: &[JsValue], _: &mut Context) -> boa_engine::JsResult<JsValue> {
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

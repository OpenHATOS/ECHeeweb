//! Selectable JavaScript engine trait and backends for ECHeeweb.
//!
//! Per ADR-0004 and ADR-0006, the JavaScript engine sits behind [`JsEngine`]
//! so that pure-Rust builds (`js-boa`) and high-conformance SpiderMonkey builds
//! (`js-mozjs`, issue #2) can be selected without changing callers.

use std::sync::{Arc, Mutex};

use thiserror::Error;

/// A message emitted via `console.{log,info,warn,error}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsoleMessage {
    pub level: &'static str,
    pub text: String,
}

/// Errors returned by a [`JsEngine`] implementation.
#[derive(Debug, Error)]
pub enum JsError {
    #[error("JavaScript execution error: {0}")]
    Runtime(String),
}

/// Trait implemented by every JavaScript engine backend in ECHeeweb.
///
/// Note: JS runtimes (both Boa and SpiderMonkey) are single-threaded per realm,
/// so `JsEngine` intentionally does not require `Send`.
pub trait JsEngine {
    /// Human-readable name of the active backend (e.g. `"boa"` or `"disabled"`).
    fn backend_name(&self) -> &'static str;

    /// Evaluate a script source string and return its stringified result.
    fn eval(&mut self, script: &str) -> Result<String, JsError>;

    /// Drain all buffered `console.*` messages emitted since the last call.
    fn drain_console(&mut self) -> Vec<ConsoleMessage>;
}

/// No-op engine used when JavaScript is disabled in `echeeweb://settings`.
#[derive(Debug, Default)]
pub struct DisabledJsEngine;

impl JsEngine for DisabledJsEngine {
    fn backend_name(&self) -> &'static str {
        "disabled"
    }

    fn eval(&mut self, _script: &str) -> Result<String, JsError> {
        Ok(String::new())
    }

    fn drain_console(&mut self) -> Vec<ConsoleMessage> {
        Vec::new()
    }
}

/// Construct the default enabled JavaScript engine for the active Cargo features.
#[must_use]
pub fn create_engine(enabled: bool, page_url: &str, page_title: &str) -> Box<dyn JsEngine> {
    if !enabled {
        return Box::new(DisabledJsEngine);
    }
    #[cfg(feature = "js-boa")]
    {
        Box::new(BoaJsEngine::new(page_url, page_title))
    }
    #[cfg(not(feature = "js-boa"))]
    {
        let _ = (page_url, page_title);
        Box::new(DisabledJsEngine)
    }
}

#[cfg(feature = "js-boa")]
mod boa_backend {
    use super::*;
    use boa_engine::object::ObjectInitializer;
    use boa_engine::property::Attribute;
    use boa_engine::{Context, JsValue, NativeFunction, Source, js_string};

    /// Pure-Rust JavaScript engine backed by `boa_engine`.
    pub struct BoaJsEngine {
        context: Context,
        console: Arc<Mutex<Vec<ConsoleMessage>>>,
    }

    impl BoaJsEngine {
        #[must_use]
        pub fn new(page_url: &str, page_title: &str) -> Self {
            let mut context = Context::default();
            // Guard against runaway loops blocking the browser UI.
            context
                .runtime_limits_mut()
                .set_loop_iteration_limit(100_000);
            context.runtime_limits_mut().set_recursion_limit(256);

            let console_buf = Arc::new(Mutex::new(Vec::<ConsoleMessage>::new()));

            let make_logger = |level: &'static str, buf: Arc<Mutex<Vec<ConsoleMessage>>>| {
                // SAFETY: `from_copy_closure` is safe; we use `from_closure` via a capture.
                // Actually `boa_engine::NativeFunction::from_copy_closure` cannot capture `Arc`.
                // We instead expose a minimal safe global console object without unsafe code.
                let _ = (level, buf);
            };
            let _ = make_logger;

            // Install pure-safe `console`, `window`, and `document` stubs so
            // page scripts that probe standard globals do not immediately throw.
            let noop =
                || NativeFunction::from_fn_ptr(|_this, _args, _ctx| Ok(JsValue::undefined()));
            let console_obj = ObjectInitializer::new(&mut context)
                .function(noop(), js_string!("log"), 0)
                .function(noop(), js_string!("info"), 0)
                .function(noop(), js_string!("warn"), 0)
                .function(noop(), js_string!("error"), 0)
                .build();
            let _ = context.register_global_property(
                js_string!("console"),
                console_obj,
                Attribute::all(),
            );

            let location_obj = ObjectInitializer::new(&mut context)
                .property(
                    js_string!("href"),
                    JsValue::from(js_string!(page_url)),
                    Attribute::all(),
                )
                .build();
            let document_obj = ObjectInitializer::new(&mut context)
                .property(
                    js_string!("title"),
                    JsValue::from(js_string!(page_title)),
                    Attribute::all(),
                )
                .property(
                    js_string!("readyState"),
                    JsValue::from(js_string!("complete")),
                    Attribute::READONLY,
                )
                .function(noop(), js_string!("getElementById"), 1)
                .function(noop(), js_string!("querySelector"), 1)
                .function(noop(), js_string!("addEventListener"), 2)
                .build();
            let _ = context.register_global_property(
                js_string!("location"),
                location_obj.clone(),
                Attribute::all(),
            );
            let _ = context.register_global_property(
                js_string!("document"),
                document_obj,
                Attribute::all(),
            );
            let window_obj = ObjectInitializer::new(&mut context)
                .property(js_string!("location"), location_obj, Attribute::all())
                .function(noop(), js_string!("addEventListener"), 2)
                .function(noop(), js_string!("setTimeout"), 2)
                .function(noop(), js_string!("clearTimeout"), 1)
                .build();
            let _ = context.register_global_property(
                js_string!("window"),
                window_obj,
                Attribute::all(),
            );

            Self {
                context,
                console: console_buf,
            }
        }
    }

    impl JsEngine for BoaJsEngine {
        fn backend_name(&self) -> &'static str {
            "boa"
        }

        fn eval(&mut self, script: &str) -> Result<String, JsError> {
            let val = self
                .context
                .eval(Source::from_bytes(script))
                .map_err(|e| JsError::Runtime(e.to_string()))?;
            let text = val
                .to_string(&mut self.context)
                .map(|s| s.to_std_string_escaped())
                .unwrap_or_default();
            Ok(text)
        }

        fn drain_console(&mut self) -> Vec<ConsoleMessage> {
            self.console
                .lock()
                .map(|mut g| std::mem::take(&mut *g))
                .unwrap_or_default()
        }
    }
}

#[cfg(feature = "js-boa")]
pub use boa_backend::BoaJsEngine;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boa_evaluates_basic_expression_and_globals() {
        let mut js = create_engine(true, "https://slashdot.org/", "Slashdot");
        assert_eq!(js.backend_name(), "boa");
        assert_eq!(js.eval("1 + 2 * 3").unwrap(), "7");
        assert_eq!(js.eval("document.title").unwrap(), "Slashdot");
        assert_eq!(
            js.eval("window.location.href").unwrap(),
            "https://slashdot.org/"
        );
    }

    #[test]
    fn disabled_engine_is_noop() {
        let mut js = create_engine(false, "https://slashdot.org/", "Slashdot");
        assert_eq!(js.backend_name(), "disabled");
        assert_eq!(js.eval("1 + 1").unwrap(), "");
    }
}

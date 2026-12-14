//! Experimental host for compatibility tooling.
//! It runs one local script or module, with an optional prelude. It is not yet
//! a Test262 runner: it has no harness of its own and no `$262` object.

use boa_engine::{
    Context, JsError, JsNativeError, JsNativeErrorKind, JsResult, JsValue, Module, NativeFunction,
    Script, Source,
    builtins::promise::PromiseState,
    js_string,
    module::{ModuleLoader, ModuleRequest, Referrer},
};
use std::{
    cell::RefCell,
    collections::HashMap,
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    rc::Rc,
};

/// Instruction budget of the shipped Boa backend.
const INSTRUCTION_LIMIT: usize = 1_000_000;

#[derive(Clone, Copy, Debug, Default)]
struct Options {
    module: bool,
    async_mode: bool,
}

/// Completion record of the `print` calls seen by the `--async` mode.
#[derive(Default)]
struct AsyncLog {
    completed: usize,
    failed: bool,
}

thread_local! {
    static ASYNC_LOG: RefCell<AsyncLog> = RefCell::new(AsyncLog::default());
}

fn report_ctor(stage: &str, ctor: Option<&str>) {
    println!(
        "@@STAGE {stage} throw {}",
        serde_json::json!({"ctor": ctor})
    );
}

fn report_error(stage: &str, error: JsError, context: &mut Context) {
    let ctor = error.try_native(context).ok().and_then(|e| match e.kind() {
        JsNativeErrorKind::Syntax => Some("SyntaxError"),
        JsNativeErrorKind::Type => Some("TypeError"),
        JsNativeErrorKind::Reference => Some("ReferenceError"),
        JsNativeErrorKind::Range => Some("RangeError"),
        JsNativeErrorKind::Eval => Some("EvalError"),
        JsNativeErrorKind::Uri => Some("URIError"),
        JsNativeErrorKind::Error => Some("Error"),
        _ => None,
    });
    report_ctor(stage, ctor);
}

/// `gc()`: runs a full collection of the Boa heap.
fn collect(_this: &JsValue, _args: &[JsValue], _context: &mut Context) -> JsResult<JsValue> {
    boa_engine::gc::force_collect();
    Ok(JsValue::undefined())
}

/// `print(message)`: records the message for `--async`. It writes to stderr,
/// because stdout carries the stage protocol.
fn print(_this: &JsValue, args: &[JsValue], context: &mut Context) -> JsResult<JsValue> {
    let message = args
        .first()
        .cloned()
        .unwrap_or_default()
        .to_string(context)?
        .to_std_string_escaped();
    ASYNC_LOG.with(|log| {
        let mut log = log.borrow_mut();
        if message == "Test262:AsyncTestComplete" {
            log.completed += 1;
        } else if message.starts_with("Test262:AsyncTestFailure") {
            log.failed = true;
        }
    });
    eprintln!("{message}");
    Ok(JsValue::undefined())
}

/// Loads `./` and `../` imports, and only files under `root`.
/// Bare specifiers, absolute paths and import attributes are rejected.
struct FixtureLoader {
    root: PathBuf,
    modules: RefCell<HashMap<PathBuf, Module>>,
}

impl FixtureLoader {
    /// Caches the entry module under its canonical path, so an import that
    /// leads back to the entry gets this instance and not a second copy.
    fn insert_entry(&self, path: PathBuf, module: Module) {
        self.modules.borrow_mut().insert(path, module);
    }
}

impl ModuleLoader for FixtureLoader {
    async fn load_imported_module(
        self: Rc<Self>,
        referrer: Referrer,
        request: ModuleRequest,
        context: &RefCell<&mut Context>,
    ) -> JsResult<Module> {
        let specifier = request.specifier().to_std_string_escaped();
        if !(specifier.starts_with("./") || specifier.starts_with("../")) {
            return Err(JsNativeError::typ()
                .with_message(format!("module specifier `{specifier}` must be relative"))
                .into());
        }
        if !request.attributes().is_empty() {
            return Err(JsNativeError::typ()
                .with_message("import attributes are not supported")
                .into());
        }
        let base = referrer.path().and_then(Path::parent).unwrap_or(&self.root);
        let path = base.join(&specifier).canonicalize().map_err(|error| {
            JsNativeError::typ()
                .with_message(format!("could not open module `{specifier}`"))
                .with_cause(JsError::from_rust(error))
        })?;
        if !path.starts_with(&self.root) {
            return Err(JsNativeError::typ()
                .with_message(format!(
                    "module `{specifier}` is outside the fixture directory"
                ))
                .into());
        }
        if let Some(module) = self.modules.borrow().get(&path) {
            return Ok(module.clone());
        }
        let source = Source::from_filepath(&path).map_err(|error| {
            JsNativeError::typ()
                .with_message(format!("could not read module `{specifier}`"))
                .with_cause(JsError::from_rust(error))
        })?;
        let module = Module::parse(source, None, &mut context.borrow_mut()).map_err(|error| {
            JsNativeError::syntax()
                .with_message(format!("could not parse module `{specifier}`"))
                .with_cause(error)
        })?;
        self.modules.borrow_mut().insert(path, module.clone());
        Ok(module)
    }
}

/// Paths for module mode: the entry file and the fixture directory.
struct ModuleSetup {
    entry: PathBuf,
    root: PathBuf,
}

fn run(options: Options, setup: Option<ModuleSetup>, source: &str, prelude: &str) {
    let loader = setup.as_ref().map(|setup| {
        Rc::new(FixtureLoader {
            root: setup.root.clone(),
            modules: RefCell::default(),
        })
    });
    let mut builder = Context::builder().instructions_remaining(INSTRUCTION_LIMIT);
    if let Some(loader) = &loader {
        builder = builder.module_loader(loader.clone());
    }
    let mut context = builder.build().expect("create Boa context");
    context
        .register_global_callable(js_string!("gc"), 0, NativeFunction::from_fn_ptr(collect))
        .expect("register gc");
    if options.async_mode {
        context
            .register_global_callable(js_string!("print"), 1, NativeFunction::from_fn_ptr(print))
            .expect("register print");
    }
    if let Err(e) = context.eval(Source::from_bytes(prelude)) {
        report_error("prelude", e, &mut context);
        return;
    }
    if options.async_mode {
        if let Err(error) = context.run_jobs() {
            report_error("prelude", error, &mut context);
            return;
        }
        if ASYNC_LOG.with(|log| {
            let log = log.borrow();
            log.failed || log.completed != 0
        }) {
            report_ctor("prelude", Some("Test262Error"));
            return;
        }
    }
    println!("@@STAGE prelude ok");

    if let (Some(setup), Some(loader)) = (&setup, &loader) {
        let entry = Source::from_bytes(source).with_path(&setup.entry);
        let module = match Module::parse(entry, None, &mut context) {
            Ok(module) => {
                println!("@@STAGE parse-root ok");
                module
            }
            Err(error) => {
                report_error("parse-root", error, &mut context);
                return;
            }
        };
        loader.insert_entry(setup.entry.clone(), module.clone());
        let loading = module.load(&mut context);
        if let Err(error) = context.run_jobs() {
            report_error("resolution", error, &mut context);
            return;
        }
        match loading.state() {
            PromiseState::Fulfilled(_) => {}
            PromiseState::Rejected(reason) => {
                report_error("resolution", JsError::from_opaque(reason), &mut context);
                return;
            }
            PromiseState::Pending => {
                report_ctor("resolution", None);
                return;
            }
        }
        if let Err(error) = module.link(&mut context) {
            report_error("resolution", error, &mut context);
            return;
        }
        println!("@@STAGE resolution ok");
        let promise = match module.evaluate(&mut context) {
            Ok(promise) => promise,
            Err(error) => {
                report_error("evaluate", error, &mut context);
                return;
            }
        };
        // `evaluate ok` means the module settled. A pending module never passes.
        if let Err(error) = context.run_jobs() {
            report_error("evaluate", error, &mut context);
            return;
        }
        match promise.state() {
            PromiseState::Fulfilled(_) => println!("@@STAGE evaluate ok"),
            PromiseState::Rejected(reason) => {
                report_error("evaluate", JsError::from_opaque(reason), &mut context);
                return;
            }
            PromiseState::Pending => {
                report_ctor("evaluate", None);
                return;
            }
        }
    } else {
        let script = match Script::parse(Source::from_bytes(source), None, &mut context) {
            Ok(script) => {
                println!("@@STAGE parse-root ok");
                script
            }
            Err(error) => {
                report_error("parse-root", error, &mut context);
                return;
            }
        };
        if let Err(error) = script.evaluate(&mut context) {
            report_error("evaluate", error, &mut context);
            return;
        }
        println!("@@STAGE evaluate ok");
    }
    if let Err(error) = context.run_jobs() {
        report_error("jobs", error, &mut context);
        return;
    }
    if options.async_mode {
        let complete = ASYNC_LOG.with(|log| {
            let log = log.borrow();
            !log.failed && log.completed == 1
        });
        if !complete {
            report_ctor("jobs", Some("Test262Error"));
            return;
        }
    }
    println!("@@STAGE jobs ok");
    println!("@@DONE {{}}");
}

fn main() -> ExitCode {
    let mut args: Vec<OsString> = env::args_os().skip(1).collect();
    if args.len() == 1 && args[0] == "--build-info" {
        println!(
            "{} target={} profile={} opt-level={}",
            env!("SHELL_RUSTC"),
            env!("SHELL_TARGET"),
            env!("SHELL_PROFILE"),
            env!("SHELL_OPT_LEVEL")
        );
        return ExitCode::SUCCESS;
    }
    if args.len() == 1 && args[0] == "--version" {
        println!("compat-boa-shell 0.1.0");
        return ExitCode::SUCCESS;
    }
    let mut options = Options::default();
    while let Some(flag) = args.first().and_then(|arg| arg.to_str()) {
        match flag {
            "--module" => options.module = true,
            "--async" => options.async_mode = true,
            _ => break,
        }
        args.remove(0);
    }
    if args.is_empty() || args.len() > 2 {
        eprintln!("usage: compat-boa-shell [--module] [--async] SCRIPT [PRELUDE]");
        return ExitCode::from(2);
    }
    let script = PathBuf::from(&args[0]);
    let source = match fs::read_to_string(&script) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("cannot read script: {error}");
            return ExitCode::FAILURE;
        }
    };
    let prelude = if args.len() == 2 {
        match fs::read_to_string(&args[1]) {
            Ok(value) => value,
            Err(error) => {
                eprintln!("cannot read prelude: {error}");
                return ExitCode::FAILURE;
            }
        }
    } else {
        String::new()
    };
    let setup = if options.module {
        let Some(entry) = script.canonicalize().ok() else {
            eprintln!("cannot resolve script path");
            return ExitCode::FAILURE;
        };
        let Some(root) = entry.parent().map(Path::to_path_buf) else {
            eprintln!("cannot resolve fixture directory");
            return ExitCode::FAILURE;
        };
        Some(ModuleSetup { entry, root })
    } else {
        None
    };
    run(options, setup, &source, &prelude);
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    #[test]
    fn engine_features_match_shipped_js() {
        let metadata = cargo_metadata::MetadataCommand::new()
            .no_deps()
            .other_options(vec!["--offline".into()])
            .exec()
            .unwrap();
        let dependency = |name: &str| {
            let package = metadata.packages.iter().find(|p| p.name == name).unwrap();
            package
                .dependencies
                .iter()
                .find(|d| d.name == "echeeweb_engine")
                .unwrap()
        };
        let shipped = dependency("echeeweb-js");
        let host = dependency("compat-boa-shell");
        assert_eq!(host.features, shipped.features);
        assert_eq!(host.uses_default_features, shipped.uses_default_features);
        assert_eq!(host.req, shipped.req);
        assert_eq!(host.path, shipped.path);
    }
}

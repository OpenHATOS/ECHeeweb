//! Experimental, script-only host for compatibility tooling.
//! This is not yet a Test262 runner: it has no harness or module support.

use boa_engine::{Context, JsError, JsNativeErrorKind, Script, Source};
use std::{env, fs, process::ExitCode};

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
    println!(
        "@@STAGE {stage} throw {}",
        serde_json::json!({"ctor": ctor})
    );
}

fn run(source: &str, prelude: &str) {
    // Match the instruction budget of the shipped Boa backend.
    let mut context = Context::builder()
        .instructions_remaining(1_000_000)
        .build()
        .expect("create Boa context");
    if let Err(e) = context.eval(Source::from_bytes(prelude)) {
        report_error("prelude", e, &mut context);
        return;
    }
    println!("@@STAGE prelude ok");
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
    if let Err(error) = context.run_jobs() {
        report_error("jobs", error, &mut context);
        return;
    }
    println!("@@STAGE jobs ok");
    println!("@@DONE {{}}");
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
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
    if args.is_empty() || args.len() > 2 {
        eprintln!("usage: compat-boa-shell SCRIPT [PRELUDE]");
        return ExitCode::from(2);
    }
    match fs::read_to_string(&args[0]) {
        Ok(source) => {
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
            run(&source, &prelude);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("cannot read script: {error}");
            ExitCode::FAILURE
        }
    }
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

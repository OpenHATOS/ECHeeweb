//! Build and check tasks for ECHeeweb. This is tooling and is not shipped,
//! so it may start other programs. See AGENTS.md, rule 1.

#![allow(clippy::disallowed_methods)]
// xtask is tooling, out of pure-Rust scope

mod check;
mod compat;
mod compat_run;
mod model;
mod register;
mod report;
mod rules;

use std::path::PathBuf;
use std::process::ExitCode;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("compat-pins")
            if args.get(1).map(String::as_str) == Some("--check") && args.len() == 2 =>
        {
            match compat::check() {
                Ok(()) => {
                    println!("compat-pins: ok (offline)");
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("{err}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("compat-validate") if args.len() == 2 => {
            match std::fs::read_to_string(&args[1])
                .map_err(|e| e.to_string())
                .and_then(|s| compat::validate_log(&s))
            {
                Ok(()) => {
                    println!("compat-validate: ok");
                    ExitCode::SUCCESS
                }
                Err(err) => {
                    eprintln!("{err}");
                    ExitCode::FAILURE
                }
            }
        }
        Some("compat-run") => match compat_run::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("compat-run: {err}");
                ExitCode::FAILURE
            }
        },
        Some("native-check") => native_check(),
        Some("native-report") => native_report(args.get(1).map(String::as_str) == Some("--check")),
        Some("crate-rules") => crate_rules(),
        _ => {
            eprintln!(
                "usage: cargo xtask compat-pins --check | compat-validate FILE | native-check | native-report [--check] | crate-rules"
            );
            ExitCode::from(2)
        }
    }
}

/// Compare `native-exceptions.toml` with the dependency graph of every
/// supported target.
fn native_check() -> ExitCode {
    let root = workspace_root();
    let reg = match register::load(&root.join("native-exceptions.toml")) {
        Ok(reg) => reg,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let mut problems = reg.validate();

    let mut per_target = Vec::new();
    for target in check::SUPPORTED_TARGETS {
        let meta = cargo_metadata::MetadataCommand::new()
            .manifest_path(root.join("Cargo.toml"))
            .other_options(vec!["--filter-platform".to_string(), target.to_string()])
            .exec();
        match meta {
            Ok(meta) => per_target.push((*target, meta)),
            Err(err) => {
                eprintln!("cargo metadata failed for {target}: {err}");
                return ExitCode::FAILURE;
            }
        }
    }
    let Some((_, first)) = per_target.first() else {
        return ExitCode::FAILURE;
    };
    // Only these named packages are tooling; all other members remain roots.
    let roots: Vec<&str> = first
        .workspace_members
        .iter()
        .filter_map(|id| first.packages.iter().find(|p| &p.id == id))
        .map(|p| p.name.as_str())
        .filter(|name| !rules::is_tooling(name))
        .collect();

    problems.extend(check::check(&per_target, &reg, &roots));
    problems.extend(check::unsafe_problems(first, &reg, &roots));

    for p in &problems {
        println!("{p}");
    }
    if problems.is_empty() {
        println!("native-check: ok ({} targets)", per_target.len());
        ExitCode::SUCCESS
    } else {
        println!("native-check: {} problem(s)", problems.len());
        ExitCode::FAILURE
    }
}

/// Check the crate structure and dependency rules of RFC-0001.
fn crate_rules() -> ExitCode {
    let meta = match cargo_metadata::MetadataCommand::new()
        .manifest_path(workspace_root().join("Cargo.toml"))
        .no_deps()
        .exec()
    {
        Ok(meta) => meta,
        Err(err) => {
            eprintln!("cargo metadata failed: {err}");
            return ExitCode::FAILURE;
        }
    };
    let problems = rules::check(&rules::members(&meta));
    for p in &problems {
        println!("{p}");
    }
    if problems.is_empty() {
        println!("crate-rules: ok ({} crates)", rules::REQUIRED.len());
        ExitCode::SUCCESS
    } else {
        println!("crate-rules: {} problem(s)", problems.len());
        ExitCode::FAILURE
    }
}

/// Write the native-code register page. With `check`, compare instead and
/// fail when the committed page is out of date.
fn native_report(check: bool) -> ExitCode {
    let root = workspace_root();
    let reg = match register::load(&root.join("native-exceptions.toml")) {
        Ok(reg) => reg,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let page = root.join(report::PAGE);
    if check {
        match report::is_current(&page, &reg) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) | Err(_) => {
                eprintln!(
                    "{} is out of date; run cargo xtask native-report",
                    report::PAGE
                );
                ExitCode::FAILURE
            }
        }
    } else {
        match report::write(&page, &reg) {
            Ok(()) => {
                println!("wrote {}", report::PAGE);
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("cannot write {}: {err}", report::PAGE);
                ExitCode::FAILURE
            }
        }
    }
}

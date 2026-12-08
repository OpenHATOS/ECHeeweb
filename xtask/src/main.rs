//! Build and check tasks for ECHeeweb. This is tooling and is not shipped,
//! so it may start other programs. See AGENTS.md, rule 1.

#![allow(clippy::disallowed_methods)]
// xtask is tooling, out of pure-Rust scope
// The report command (Task 6) reads the rest of the register fields.
#![allow(dead_code)]

mod check;
mod model;
mod register;

use std::path::PathBuf;
use std::process::ExitCode;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("native-check") => native_check(),
        _ => {
            eprintln!("usage: cargo xtask native-check");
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
    // Shipped roots: the workspace members, except xtask (tooling).
    let roots: Vec<&str> = first
        .workspace_members
        .iter()
        .filter_map(|id| first.packages.iter().find(|p| &p.id == id))
        .map(|p| p.name.as_str())
        .filter(|name| *name != "xtask")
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

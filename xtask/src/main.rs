//! Build and check tasks for ECHeeweb. This is tooling and is not shipped,
//! so it may start other programs. See AGENTS.md, rule 1.

#![allow(clippy::disallowed_methods)]
// xtask is tooling, out of pure-Rust scope
// The check and report commands (Tasks 5 and 6) read the rest of these items.
#![allow(dead_code)]

mod model;
mod register;

use std::path::PathBuf;
use std::process::ExitCode;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn main() -> ExitCode {
    let path = workspace_root().join("native-exceptions.toml");
    let reg = match register::load(&path) {
        Ok(reg) => reg,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::FAILURE;
        }
    };
    let problems = reg.validate();
    for p in &problems {
        eprintln!("{p}");
    }
    if problems.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

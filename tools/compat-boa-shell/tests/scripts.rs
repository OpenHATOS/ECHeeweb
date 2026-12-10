#![allow(clippy::disallowed_methods)] // Tooling tests may start the host.

use std::{fs, process::Command};

fn execute(name: &str, source: &str) -> String {
    let dir = std::env::temp_dir().join(format!("compat-boa-{}-{name}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let script = dir.join("case.js");
    fs::write(&script, source).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_compat-boa-shell"))
        .arg(&script)
        .output()
        .unwrap();
    fs::remove_dir_all(dir).unwrap();
    assert!(result.status.success());
    String::from_utf8(result.stdout).unwrap()
}

#[test]
fn script_success_and_parse_failure_are_staged() {
    let success = execute("success", "let x = 1 + 2;");
    assert!(success.contains(
        "@@STAGE prelude ok\n@@STAGE parse-root ok\n@@STAGE evaluate ok\n@@STAGE jobs ok\n@@DONE {}"
    ));
    let failure = execute("parse", "let = ;");
    assert!(failure.starts_with("@@STAGE prelude ok\n@@STAGE parse-root throw "));
    assert!(!failure.contains("@@DONE"));
}

#[test]
fn runtime_throw_is_not_misclassified_by_message() {
    let output = execute("runtime", "throw new SyntaxError('parse error');");
    assert!(
        output.starts_with("@@STAGE prelude ok\n@@STAGE parse-root ok\n@@STAGE evaluate throw ")
    );
    assert!(!output.contains("@@DONE"));
}

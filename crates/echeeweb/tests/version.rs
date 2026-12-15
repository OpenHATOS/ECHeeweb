#![allow(clippy::disallowed_methods)] // test harness, out of pure-Rust scope

use std::process::Command;

#[test]
fn prints_name_and_version() {
    let out = Command::new(env!("CARGO_BIN_EXE_echeeweb"))
        .arg("--version")
        .output()
        .expect("run echeeweb");
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).expect("utf-8 output"),
        format!("echeeweb {}\n", env!("CARGO_PKG_VERSION"))
    );
}

#[cfg(not(feature = "compat-fixtures"))]
#[test]
fn standard_build_rejects_fixture_backend_selection() {
    let out = Command::new(env!("CARGO_BIN_EXE_echeeweb"))
        .args(["--compat-backend", "boa", "--version"])
        .output()
        .expect("run echeeweb");
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
}

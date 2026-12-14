//! Identify the compiler and target of the supplied shell, even on another host.
#![allow(clippy::disallowed_methods)] // Build tooling can invoke rustc.
use std::{env, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let output = Command::new(env::var_os("RUSTC").expect("Cargo sets RUSTC"))
        .arg("--version")
        .output()
        .expect("run rustc --version");
    assert!(output.status.success());
    let version = String::from_utf8(output.stdout).expect("rustc version");
    println!("cargo:rustc-env=SHELL_RUSTC={}", version.trim());
    for name in ["PROFILE", "TARGET", "OPT_LEVEL"] {
        println!("cargo:rustc-env=SHELL_{name}={}", env::var(name).unwrap());
    }
}

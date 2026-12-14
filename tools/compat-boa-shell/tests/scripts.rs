#![allow(clippy::disallowed_methods)] // Tooling tests may start the host.

use std::{fs, path::PathBuf, process::Command};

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

/// Test262 `doneprintHandle.js`, as the prelude of an async test.
const DONE_PRINT_HANDLE: &str = "function $DONE(error) {\n\
  if (error) { print('Test262:AsyncTestFailure:Test262Error: ' + error); }\n\
  else { print('Test262:AsyncTestComplete'); }\n\
}\n";

/// A fixture directory that is removed when the test ends, even after a panic.
struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("compat-boa-{}-{name}", std::process::id()));
        fs::create_dir_all(root.join("fixtures")).unwrap();
        Self { root }
    }

    /// Writes `source` at `path` under the fixture root and returns the path.
    fn write(&self, path: &str, source: &str) -> PathBuf {
        let file = self.root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, source).unwrap();
        file
    }

    /// Runs the shell with `args`, returning the exit code, stdout and stderr.
    fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let result = Command::new(env!("CARGO_BIN_EXE_compat-boa-shell"))
            .args(args)
            .output()
            .unwrap();
        (
            result.status.code(),
            String::from_utf8(result.stdout).unwrap(),
            String::from_utf8(result.stderr).unwrap(),
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

const MODULE_HEAD: &str = "@@STAGE prelude ok\n@@STAGE parse-root ok\n";

#[test]
fn build_info_and_version_are_unchanged() {
    let fixture = Fixture::new("info");
    let (code, stdout, _) = fixture.run(&["--version"]);
    assert_eq!(code, Some(0));
    assert_eq!(stdout, "compat-boa-shell 0.1.0\n");
    let (code, stdout, _) = fixture.run(&["--build-info"]);
    assert_eq!(code, Some(0));
    assert!(stdout.contains(" target=") && stdout.contains(" profile="));
}

#[test]
fn missing_arguments_are_usage_errors() {
    let fixture = Fixture::new("usage");
    let (code, _, stderr) = fixture.run(&[]);
    assert_eq!(code, Some(2));
    assert!(stderr.starts_with("usage: compat-boa-shell [--module] [--async] SCRIPT"));
    let (code, _, _) = fixture.run(&["--module", "--async"]);
    assert_eq!(code, Some(2));
}

#[test]
fn print_and_gc_globals_follow_the_flags() {
    let fixture = Fixture::new("globals");
    let script = fixture.write("fixtures/print.js", "print('x');");
    let (code, stdout, _) = fixture.run(&[script.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    assert!(stdout.ends_with("@@STAGE evaluate throw {\"ctor\":\"ReferenceError\"}\n"));
    let script = fixture.write("fixtures/gc.js", "gc(); let kept = { a: [1, 2] };");
    let (_, stdout, _) = fixture.run(&[script.to_str().unwrap()]);
    assert_eq!(
        stdout,
        "@@STAGE prelude ok\n@@STAGE parse-root ok\n@@STAGE evaluate ok\n@@STAGE jobs ok\n@@DONE {}\n"
    );
}

#[test]
fn module_imports_resolve_inside_the_fixture_directory() {
    let fixture = Fixture::new("module-ok");
    fixture.write(
        "fixtures/dep.js",
        "export const v = 40; export function f() { return 2; }",
    );
    let entry = fixture.write(
        "fixtures/main.js",
        "import { v, f } from './dep.js';\nimport './dep.js';\nif (v + f() !== 42) throw new TypeError('bad');\ngc();",
    );
    let (code, stdout, _) = fixture.run(&["--module", entry.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    assert_eq!(
        stdout,
        format!(
            "{MODULE_HEAD}@@STAGE resolution ok\n@@STAGE evaluate ok\n@@STAGE jobs ok\n@@DONE {{}}\n"
        )
    );
}

#[test]
fn module_imports_outside_the_fixture_directory_are_rejected() {
    let fixture = Fixture::new("module-escape");
    fixture.write("escape.js", "export default 1;");
    let entry = fixture.write("fixtures/main.js", "import '../escape.js';");
    let (code, stdout, _) = fixture.run(&["--module", entry.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    assert_eq!(
        stdout,
        format!("{MODULE_HEAD}@@STAGE resolution throw {{\"ctor\":\"TypeError\"}}\n")
    );
}

#[test]
fn bare_and_attributed_imports_are_rejected() {
    let fixture = Fixture::new("module-bare");
    let bare = fixture.write("fixtures/bare.js", "import 'lodash';");
    let (_, stdout, _) = fixture.run(&["--module", bare.to_str().unwrap()]);
    assert_eq!(
        stdout,
        format!("{MODULE_HEAD}@@STAGE resolution throw {{\"ctor\":\"TypeError\"}}\n")
    );
    let attributed = fixture.write(
        "fixtures/attr.js",
        "import './dep.js' with { type: 'json' };",
    );
    let (_, stdout, _) = fixture.run(&["--module", attributed.to_str().unwrap()]);
    assert_eq!(
        stdout,
        format!("{MODULE_HEAD}@@STAGE resolution throw {{\"ctor\":\"TypeError\"}}\n")
    );
}

#[test]
fn module_parse_and_evaluation_errors_are_staged() {
    let fixture = Fixture::new("module-errors");
    let parse = fixture.write("fixtures/parse.js", "let = ;");
    let (_, stdout, _) = fixture.run(&["--module", parse.to_str().unwrap()]);
    assert_eq!(
        stdout,
        "@@STAGE prelude ok\n@@STAGE parse-root throw {\"ctor\":\"SyntaxError\"}\n"
    );
    let throws = fixture.write("fixtures/throws.js", "throw new TypeError('boom');");
    let (_, stdout, _) = fixture.run(&["--module", throws.to_str().unwrap()]);
    assert_eq!(
        stdout,
        format!(
            "{MODULE_HEAD}@@STAGE resolution ok\n@@STAGE evaluate throw {{\"ctor\":\"TypeError\"}}\n"
        )
    );
}

#[test]
fn pending_module_never_passes_even_with_async_success() {
    let fixture = Fixture::new("pending");
    let prelude = fixture.write("fixtures/prelude.js", DONE_PRINT_HANDLE);
    let prelude = prelude.to_str().unwrap();
    let plain = fixture.write("fixtures/plain.js", "await new Promise(() => {});");
    let (_, stdout, _) = fixture.run(&["--module", plain.to_str().unwrap()]);
    assert_eq!(
        stdout,
        format!("{MODULE_HEAD}@@STAGE resolution ok\n@@STAGE evaluate throw {{\"ctor\":null}}\n")
    );
    let pending = fixture.write(
        "fixtures/pending.js",
        "$DONE(); await new Promise(() => {});",
    );
    let (_, stdout, _) = fixture.run(&["--module", "--async", pending.to_str().unwrap(), prelude]);
    assert_eq!(
        stdout,
        format!("{MODULE_HEAD}@@STAGE resolution ok\n@@STAGE evaluate throw {{\"ctor\":null}}\n")
    );
}

#[test]
fn module_cycle_back_to_entry_reuses_the_entry_instance() {
    let fixture = Fixture::new("cycle");
    fixture.write("fixtures/b.js", "import './main.js';\nexport const b = 1;");
    let entry = fixture.write(
        "fixtures/main.js",
        "import './b.js';\nglobalThis.count = (globalThis.count || 0) + 1;\nif (globalThis.count !== 1) throw new TypeError('entry evaluated twice');",
    );
    let (code, stdout, _) = fixture.run(&["--module", entry.to_str().unwrap()]);
    assert_eq!(code, Some(0));
    assert_eq!(
        stdout,
        format!(
            "{MODULE_HEAD}@@STAGE resolution ok\n@@STAGE evaluate ok\n@@STAGE jobs ok\n@@DONE {{}}\n"
        )
    );
}

#[test]
fn async_completion_is_checked_before_done() {
    let fixture = Fixture::new("async");
    let prelude = fixture.write("fixtures/prelude.js", DONE_PRINT_HANDLE);
    let prelude = prelude.to_str().unwrap();
    let done = "@@STAGE prelude ok\n@@STAGE parse-root ok\n@@STAGE evaluate ok\n@@STAGE jobs ok\n@@DONE {}\n";
    let failed = "@@STAGE prelude ok\n@@STAGE parse-root ok\n@@STAGE evaluate ok\n@@STAGE jobs throw {\"ctor\":\"Test262Error\"}\n";

    let ok = fixture.write("fixtures/ok.js", "Promise.resolve(1).then(() => $DONE());");
    let (code, stdout, stderr) = fixture.run(&["--async", ok.to_str().unwrap(), prelude]);
    assert_eq!(code, Some(0));
    assert_eq!(stdout, done);
    assert_eq!(stderr, "Test262:AsyncTestComplete\n");

    let missing = fixture.write("fixtures/missing.js", "Promise.resolve(1);");
    assert_eq!(
        fixture
            .run(&["--async", missing.to_str().unwrap(), prelude])
            .1,
        failed
    );

    for signal in ["$DONE();", "Promise.resolve().then(() => $DONE());"] {
        let early = fixture.write(
            "fixtures/early.js",
            &format!("{DONE_PRINT_HANDLE}\n{signal}"),
        );
        let (_, stdout, _) = fixture.run(&[
            "--async",
            missing.to_str().unwrap(),
            early.to_str().unwrap(),
        ]);
        assert_eq!(
            stdout,
            "@@STAGE prelude throw {\"ctor\":\"Test262Error\"}\n"
        );
    }
    let twice = fixture.write("fixtures/twice.js", "$DONE(); $DONE();");
    assert_eq!(
        fixture
            .run(&["--async", twice.to_str().unwrap(), prelude])
            .1,
        failed
    );

    let error = fixture.write("fixtures/error.js", "$DONE(new Error('x'));");
    assert_eq!(
        fixture
            .run(&["--async", error.to_str().unwrap(), prelude])
            .1,
        failed
    );
}

#[test]
fn async_module_uses_the_same_completion_rule() {
    let fixture = Fixture::new("async-module");
    let prelude = fixture.write("fixtures/prelude.js", DONE_PRINT_HANDLE);
    let prelude = prelude.to_str().unwrap();
    fixture.write("fixtures/dep.js", "export const v = 1;");
    let ok = fixture.write("fixtures/ok.js", "import './dep.js'; await 0; $DONE();");
    let (code, stdout, _) = fixture.run(&["--module", "--async", ok.to_str().unwrap(), prelude]);
    assert_eq!(code, Some(0));
    assert_eq!(
        stdout,
        format!(
            "{MODULE_HEAD}@@STAGE resolution ok\n@@STAGE evaluate ok\n@@STAGE jobs ok\n@@DONE {{}}\n"
        )
    );
    let missing = fixture.write("fixtures/missing.js", "import './dep.js';");
    let (_, stdout, _) = fixture.run(&["--module", "--async", missing.to_str().unwrap(), prelude]);
    assert_eq!(
        stdout,
        format!(
            "{MODULE_HEAD}@@STAGE resolution ok\n@@STAGE evaluate ok\n@@STAGE jobs throw {{\"ctor\":\"Test262Error\"}}\n"
        )
    );
}

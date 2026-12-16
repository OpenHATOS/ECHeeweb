//! Bounded, offline shell characterization. Unsupported cases fail closed.
#[cfg(test)]
mod frontend;
#[cfg(test)]
mod interpreter;
mod suite;
use crate::compat;
use crate::compat::hash;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const MAX_OUTPUT: usize = 128 * 1024;
const TIMEOUT: Duration = Duration::from_secs(10);
const CALIBRATION: [(&str, &str, &str, &str); 16] = [
    (
        "module-import",
        "import {value} from './dep.js'; if(value!==42 || this!==undefined) throw new Error();",
        "",
        "done",
    ),
    ("module-parse", "export const = ;", "", "parse-root"),
    (
        "module-resolution",
        "import {absent} from './dep.js';",
        "",
        "resolution",
    ),
    (
        "module-runtime",
        "export {}; throw new SyntaxError();",
        "",
        "evaluate",
    ),
    (
        "async-success",
        "Promise.resolve().then(()=>print('Test262:AsyncTestComplete'));",
        "",
        "done",
    ),
    (
        "async-prelude",
        "void 0;",
        "print('Test262:AsyncTestComplete');",
        "prelude",
    ),
    (
        "async-prelude-job",
        "void 0;",
        "Promise.resolve().then(()=>print('Test262:AsyncTestComplete'));",
        "prelude",
    ),
    ("async-missing", "void 0;", "", "jobs"),
    (
        "async-failure",
        "print('Test262:AsyncTestFailure:Error: fail'); print('Test262:AsyncTestComplete');",
        "",
        "jobs",
    ),
    (
        "async-duplicate",
        "print('Test262:AsyncTestComplete'); Promise.resolve().then(()=>print('Test262:AsyncTestComplete'));",
        "",
        "jobs",
    ),
    ("parse", "let = ;", "", "parse-root"),
    (
        "runtime",
        "throw new SyntaxError('parse error');",
        "",
        "evaluate",
    ),
    (
        "declaration",
        "var conflict;",
        "let conflict;",
        "declaration",
    ),
    (
        "prelude-delivery",
        "if (delivery !== 42 || lexical !== 43) throw new Error();",
        "var delivery = 42; let lexical = 43;",
        "done",
    ),
    (
        "strict-global-var",
        "\"use strict\";\nvar x = 1;\nif (globalThis.x !== 1) throw new Error();",
        "",
        "done",
    ),
    (
        "nonconfigurable-global-var",
        "var y;\nif (delete globalThis.y) throw new Error();",
        "",
        "done",
    ),
];
/// Whether one calibration probe observed its expected behavior.
/// A combined d8 stage can prove a declaration conflict, but never a parse or runtime phase.
fn probe_passed(observed: &Stage, healthy: bool, expected: &str) -> bool {
    healthy
        && match (observed, expected) {
            (Stage::Done, "done") => true,
            (Stage::Throw(st, Some(ctor)), "prelude") => st == "prelude" && ctor == "Test262Error",
            (Stage::Throw(st, Some(ctor)), "jobs") => st == "jobs" && ctor == "Test262Error",
            (Stage::Throw(st, Some(ctor)), "declaration") => {
                matches!(st.as_str(), "parse-root" | "evaluate" | "parse-or-evaluate")
                    && ctor == "SyntaxError"
            }
            (Stage::Throw(st, Some(ctor)), phase) => st == phase && ctor == "SyntaxError",
            _ => false,
        }
}
#[derive(Debug, PartialEq, Eq)]
struct Verdict {
    /// Global Script semantics: strict var on globalThis, non-configurable var, declaration conflicts.
    script: bool,
    /// Parse and runtime phase separation. Never true for d8.
    phase: bool,
    delivery: bool,
}
fn verdict(runner: &str, results: &[(&str, bool)]) -> Verdict {
    let passed = |probe| results.contains(&(probe, true));
    Verdict {
        script: passed("strict-global-var")
            && passed("nonconfigurable-global-var")
            && passed("declaration"),
        // d8 reports a combined stage even when a syntax error occurs at runtime.
        phase: runner != "d8" && passed("parse") && passed("runtime"),
        delivery: passed("prelude-delivery"),
    }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn now() -> Result<String, String> {
    let output = Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%SZ"])
        .output()
        .map_err(err)?;
    if !output.status.success() {
        return Err("date failed".into());
    }
    Ok(String::from_utf8(output.stdout).map_err(err)?.trim().into())
}
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .arg("--no-replace-objects")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .map_err(err)?;
    if !out.status.success() {
        return Err(format!("git {} failed", args.join(" ")));
    }
    Ok(String::from_utf8(out.stdout).map_err(err)?.trim().into())
}
fn tracked_input(repo: &Path, relative: &Path) -> Result<Vec<u8>, String> {
    let path = repo.join(relative);
    if !fs::symlink_metadata(&path)
        .map_err(err)?
        .file_type()
        .is_file()
    {
        return Err(format!(
            "Test262 input is not a regular file: {}",
            relative.display()
        ));
    }
    let bytes = fs::read(&path).map_err(err)?;
    let spec = format!(
        "HEAD:{}",
        relative
            .to_str()
            .ok_or("non-UTF8 input path")?
            .replace('\\', "/")
    );
    let blob = Command::new("git")
        .arg("--no-replace-objects")
        .arg("-C")
        .arg(repo)
        .args(["show", &spec])
        .stdin(Stdio::null())
        .output()
        .map_err(err)?;
    if !blob.status.success() || blob.stdout != bytes {
        return Err(format!(
            "Test262 input does not match tracked blob: {}",
            relative.display()
        ));
    }
    Ok(bytes)
}
#[derive(Default, Debug)]
struct Meta {
    flags: Vec<String>,
    features: Vec<String>,
    includes: Vec<String>,
    negative: Option<(String, String)>,
}
fn list(s: &str) -> Result<Vec<String>, String> {
    let s = s.trim();
    if !s.starts_with('[') || !s.ends_with(']') {
        return Err("expected flow list".into());
    }
    let inner = &s[1..s.len() - 1];
    if inner.trim().is_empty() {
        return Ok(vec![]);
    }
    inner
        .split(',')
        .map(|v| {
            let v = v.trim().trim_matches(['\'', '"']);
            if v.is_empty()
                || !v
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-.$/".contains(&c))
            {
                return Err("invalid list item".into());
            }
            Ok(v.to_string())
        })
        .collect()
}
fn metadata(source: &str) -> Result<Meta, String> {
    let (_, body) = source.split_once("/*---").ok_or("missing frontmatter")?;
    let (body, rest) = body.split_once("---*/").ok_or("unterminated frontmatter")?;
    if rest.contains("/*---") {
        return Err("multiple frontmatter blocks".into());
    }
    let mut m = Meta::default();
    let mut seen = BTreeSet::new();
    let mut key = "";
    let mut phase = None;
    let mut typ = None;
    // CR-only frontmatter occurs in source-preservation tests. Leave the
    // script unchanged, including all original line endings.
    let lines = || body.split(['\r', '\n']);
    let indent = lines()
        .filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|l| l.len() - l.trim_start_matches(' ').len())
        .min()
        .unwrap_or(0);
    for line in lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let line = &line[indent..];
        if line.starts_with(' ') {
            let t = line.trim();
            match key {
                "negative" => {
                    let (k, v) = t.split_once(':').ok_or("bad negative")?;
                    let slot = match k {
                        "phase" => &mut phase,
                        "type" => &mut typ,
                        _ => return Err("unknown negative key".into()),
                    };
                    if slot.replace(v.trim().to_owned()).is_some() {
                        return Err("duplicate negative key".into());
                    }
                }
                "flags" | "features" | "includes" => {
                    let v = t.strip_prefix("- ").ok_or("invalid block list")?.trim();
                    let parsed = list(&format!("[{v}]"))?;
                    match key {
                        "flags" => &mut m.flags,
                        "features" => &mut m.features,
                        _ => &mut m.includes,
                    }
                    .extend(parsed);
                }
                "description" | "info" => (),
                _ => return Err("unexpected indentation".into()),
            }
        } else {
            let (k, v) = line.split_once(':').ok_or("invalid key")?;
            key = k.trim();
            let v = v.trim();
            if !seen.insert(key) {
                return Err("duplicate key".into());
            }
            match key {
                "flags" | "features" | "includes" => {
                    if !v.is_empty() {
                        let parsed = list(v)?;
                        match key {
                            "flags" => &mut m.flags,
                            "features" => &mut m.features,
                            _ => &mut m.includes,
                        }
                        .extend(parsed);
                    }
                }
                "negative" => {
                    if !v.is_empty() {
                        return Err("invalid negative map".into());
                    }
                }
                "description" | "info" | "esid" | "es5id" | "es6id" | "locale" | "author"
                | "defines" => (),
                _ => return Err(format!("unknown metadata key {key}")),
            }
        }
    }
    for flag in &m.flags {
        if ![
            "onlyStrict",
            "noStrict",
            "module",
            "raw",
            "async",
            "generated",
            "CanBlockIsFalse",
            "CanBlockIsTrue",
            "non-deterministic",
        ]
        .contains(&flag.as_str())
        {
            return Err(format!("unknown flag {flag}"));
        }
    }
    if m.flags.contains(&"onlyStrict".into()) && m.flags.contains(&"noStrict".into()) {
        return Err("conflicting strict flags".into());
    }
    if seen.contains("negative") {
        let p = phase.ok_or("missing negative phase")?;
        let t = typ.ok_or("missing negative type")?;
        if !["parse", "resolution", "runtime"].contains(&p.as_str()) || t.is_empty() {
            return Err("invalid negative".into());
        }
        m.negative = Some((p, t));
    }
    Ok(m)
}
fn glob(pattern: &str, value: &str) -> bool {
    let (p, s) = (pattern.as_bytes(), value.as_bytes());
    let (mut i, mut j, mut star, mut back) = (0, 0, None, 0);
    while j < s.len() {
        if i < p.len() && p[i] == s[j] {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == b'*' {
            star = Some(i);
            i += 1;
            back = j;
        } else if let Some(k) = star {
            back += 1;
            j = back;
            i = k + 1;
        } else {
            return false;
        }
    }
    while i < p.len() && p[i] == b'*' {
        i += 1;
    }
    i == p.len()
}
fn files(dir: &Path, root: &Path, out: &mut Vec<String>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(err)? {
        let e = entry.map_err(err)?;
        let t = e.file_type().map_err(err)?;
        if t.is_symlink() {
            continue;
        }
        let path = e.path();
        if t.is_dir() {
            files(&path, root, out)?;
        } else if t.is_file()
            && path.extension().is_some_and(|e| e == "js")
            && !path.to_string_lossy().ends_with("_FIXTURE.js")
        {
            out.push(
                path.strip_prefix(root)
                    .map_err(err)?
                    .to_str()
                    .ok_or("non-UTF8 test path")?
                    .replace('\\', "/"),
            );
        }
    }
    Ok(())
}
struct Output {
    status: Option<std::process::ExitStatus>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    overflow: bool,
    timed_out: bool,
}
impl Output {
    fn healthy(&self) -> bool {
        !self.timed_out && !self.overflow && self.status.is_some_and(|s| s.success())
    }
}
fn process(binary: &Path, args: &[&Path], cwd: &Path) -> Result<Output, String> {
    process_with_timeout(binary, args, cwd, TIMEOUT)
}
fn process_with_timeout(
    binary: &Path,
    args: &[&Path],
    cwd: &Path,
    timeout: Duration,
) -> Result<Output, String> {
    let mut c = Command::new(binary);
    c.args(args)
        .current_dir(cwd)
        .env_clear()
        .env("TZ", "UTC")
        .env("LC_ALL", "C.UTF-8")
        .env("HOME", cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = c.spawn().map_err(err)?;
    let reader = |mut r: Box<dyn Read + Send>| {
        thread::spawn(move || {
            let mut out = Vec::new();
            let mut buf = [0; 8192];
            let mut overflow = false;
            loop {
                match r.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let keep = n.min(MAX_OUTPUT.saturating_sub(out.len()));
                        out.extend_from_slice(&buf[..keep]);
                        overflow |= keep < n;
                    }
                }
            }
            (out, overflow)
        })
    };
    let a = reader(Box::new(child.stdout.take().ok_or("stdout")?));
    let b = reader(Box::new(child.stderr.take().ok_or("stderr")?));
    let start = Instant::now();
    let (status, timed_out) = loop {
        if let Some(status) = child.try_wait().map_err(err)? {
            break (Some(status), false);
        }
        if start.elapsed() >= timeout {
            child.kill().map_err(err)?;
            break (Some(child.wait().map_err(err)?), true);
        }
        thread::sleep(Duration::from_millis(10));
    };
    let (stdout, ov1) = a.join().map_err(|_| "stdout reader failed")?;
    let (stderr, ov2) = b.join().map_err(|_| "stderr reader failed")?;
    Ok(Output {
        status,
        stdout,
        stderr,
        overflow: ov1 || ov2,
        timed_out,
    })
}
fn version(runner: &compat::Runner, output: &str) -> bool {
    let expected = &runner.version;
    match runner.id.as_str() {
        "spidermonkey" => output.trim() == format!("JavaScript-C{expected}"),
        "d8" => output.trim() == expected || output.trim() == format!("V8 version {expected}"),
        "boa" => output.trim() == "compat-boa-shell 0.1.0",
        _ => false,
    }
}

fn verify_d8(
    binary: &Path,
    runner: &compat::Runner,
    recipe: &compat::D8Build,
) -> Result<(), String> {
    let build = binary.parent().ok_or("missing d8 build directory")?;
    let source = build
        .parent()
        .and_then(Path::parent)
        .ok_or("missing V8 checkout")?;
    if git(source, &["rev-parse", "HEAD"])? != runner.revision {
        return Err("V8 revision mismatch".into());
    }
    if !git(
        source,
        &[
            "status",
            "--porcelain",
            "--untracked-files=no",
            "--",
            "include/v8-version.h",
        ],
    )?
    .is_empty()
    {
        return Err("V8 version header is dirty".into());
    }
    let header = fs::read_to_string(source.join("include/v8-version.h")).map_err(err)?;
    let fields = [
        "MAJOR_VERSION",
        "MINOR_VERSION",
        "BUILD_NUMBER",
        "PATCH_LEVEL",
    ];
    if runner.version.split('.').count() != fields.len() {
        return Err("invalid d8 version".into());
    }
    for (field, number) in fields.into_iter().zip(runner.version.split('.')) {
        let line = format!("#define V8_{field} {number}");
        if !header.lines().any(|l| l.trim() == line) {
            return Err("V8 version header mismatch".into());
        }
    }
    let args = fs::read_to_string(build.join("args.gn")).map_err(err)?;
    let args: Vec<String> = args
        .lines()
        .map(|line| line.chars().filter(|c| !c.is_whitespace()).collect())
        .filter(|line: &String| !line.is_empty())
        .collect();
    let expected: Vec<_> = recipe.gn_args.split_whitespace().collect();
    if args.len() != expected.len() || expected.iter().any(|e| !args.iter().any(|a| a == e)) {
        return Err("d8 GN arguments mismatch".into());
    }
    Ok(())
}
#[derive(Debug)]
enum Stage {
    Done,
    Throw(String, Option<String>),
    Bad,
}
fn stage(output: &[u8], module: bool) -> Stage {
    let Ok(s) = std::str::from_utf8(output) else {
        return Stage::Bad;
    };
    let mut lines = s.lines();
    let Some(first) = lines.next() else {
        return Stage::Bad;
    };
    let parse_throw = |l: &str| -> Option<(String, Option<String>)> {
        let x = l.strip_prefix("@@STAGE ")?;
        let (st, data) = x.split_once(" throw ")?;
        let v: Value = serde_json::from_str(data).ok()?;
        Some((
            st.into(),
            v.get("ctor").and_then(Value::as_str).map(str::to_owned),
        ))
    };
    if let Some((st, ctor)) = parse_throw(first) {
        return if st == "prelude" && lines.next().is_none() {
            Stage::Throw(st, ctor)
        } else {
            Stage::Bad
        };
    }
    if first != "@@STAGE prelude ok" {
        return Stage::Bad;
    }
    let Some(line) = lines.next() else {
        return Stage::Bad;
    };
    if let Some((st, ctor)) = parse_throw(line) {
        return if matches!(st.as_str(), "parse-root" | "parse-or-evaluate")
            && lines.next().is_none()
        {
            Stage::Throw(st, ctor)
        } else {
            Stage::Bad
        };
    }
    if line == "@@STAGE parse-or-evaluate ok" {
        return match (lines.next(), lines.next()) {
            (Some("@@DONE {}"), None) => Stage::Done,
            (Some(line), None) => match parse_throw(line) {
                Some((st, ctor)) if st == "jobs" => Stage::Throw(st, ctor),
                _ => Stage::Bad,
            },
            _ => Stage::Bad,
        };
    }
    if line != "@@STAGE parse-root ok" {
        return Stage::Bad;
    }
    for name in module
        .then_some("resolution")
        .into_iter()
        .chain(["evaluate", "jobs"])
    {
        let Some(l) = lines.next() else {
            return Stage::Bad;
        };
        if let Some((st, ctor)) = parse_throw(l) {
            return if st == name && lines.next().is_none() {
                Stage::Throw(st, ctor)
            } else {
                Stage::Bad
            };
        }
        if l != format!("@@STAGE {name} ok") {
            return Stage::Bad;
        }
    }
    if lines.next() == Some("@@DONE {}") && lines.next().is_none() {
        Stage::Done
    } else {
        Stage::Bad
    }
}
/// The recorded command is the same template that launches the shell.
/// Only fixture paths are substituted, so no local paths enter the log.
fn command(runner: &str) -> (compat::SeedPolicy, Vec<String>, Vec<String>) {
    let mut args = vec!["$BINARY".into()];
    let mut flags = Vec::new();
    let seed = if runner == "d8" {
        let value = 1;
        flags.push(format!("--random-seed={value}"));
        flags.push("--expose-gc".into());
        compat::SeedPolicy::Configured { value }
    } else {
        compat::SeedPolicy::Uncontrolled {}
    };
    args.extend(flags.iter().cloned());
    if runner != "boa" {
        args.push("$DRIVER".into());
    }
    if runner == "d8" {
        args.push("--".into());
    }
    args.extend(["$TEST".into(), "$PRELUDE".into()]);
    (seed, flags, args)
}

fn shell_host() -> Value {
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease").ok();
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").ok();
    let cpu = cpuinfo.as_deref().and_then(|text| {
        text.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key.trim() == "model name").then_some(value.trim())
        })
    });
    let libc = if cfg!(target_os = "linux") {
        Command::new("getconf")
            .arg("GNU_LIBC_VERSION")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|v| v.trim().to_owned())
            .filter(|v| {
                v.strip_prefix("glibc ").is_some_and(|version| {
                    version
                        .split('.')
                        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
                })
            })
            .unwrap_or_else(|| "unknown".into())
    } else {
        "unknown".into()
    };
    json!({
        "os":std::env::consts::OS,"arch":std::env::consts::ARCH,
        "kernel":kernel.as_deref().unwrap_or("unknown").trim(),
        "cpu":cpu.unwrap_or("unknown"),"libc":libc,"display":"none",
        "viewport":null,"dpr":null,"color_scheme":null,"font_set_sha256":null
    })
}

#[derive(Default)]
struct Mode {
    entry: Option<String>,
    module: bool,
    asynchronous: bool,
    dependencies: BTreeMap<String, Vec<u8>>,
}
impl Mode {
    fn directory(&self) -> &'static str {
        match (self.module, self.asynchronous) {
            (true, true) => "module-async",
            (true, false) => "module",
            (false, true) => "script-async",
            (false, false) => "script",
        }
    }
    fn template(&self, runner: &str) -> Vec<String> {
        let (_, _, mut args) = command(runner);
        if runner == "boa" {
            if self.asynchronous {
                args.insert(1, "--async".into());
            }
            if self.module {
                args.insert(1, "--module".into());
            }
        }
        args
    }
}
fn invoke_source(
    binary: &Path,
    runner: &str,
    driver: &Path,
    root: &Path,
    source: &str,
    prelude: &str,
    mode: &Mode,
) -> Result<Output, String> {
    let cwd = root.join(mode.directory());
    fs::create_dir(&cwd).map_err(err)?;
    let test = cwd.join(mode.entry.as_deref().unwrap_or("test.js"));
    let pre = cwd.join("prelude.harness");
    fs::write(&test, source).map_err(err)?;
    fs::write(&pre, prelude).map_err(err)?;
    for (file, bytes) in &mode.dependencies {
        fs::write(cwd.join(file), bytes).map_err(err)?;
    }
    let template = mode.template(runner);
    let args: Vec<_> = template[1..]
        .iter()
        .map(|arg| match arg.as_str() {
            "$DRIVER" => driver,
            "$TEST" => test.as_path(),
            "$PRELUDE" => pre.as_path(),
            literal => Path::new(literal),
        })
        .collect();
    let result = process(binary, &args, &cwd);
    fs::remove_dir_all(&cwd).map_err(err)?;
    result
}
fn retain(out: &Path, bytes: &[u8]) -> Result<String, String> {
    let h = hash(bytes);
    fs::write(out.join("inputs").join(&h), bytes).map_err(err)?;
    Ok(h)
}
/// Record the protocol completion flag, not an invented JavaScript return
/// value. Only accepted stage names and a hash of the constructor may leave
/// the child. The original stage order matters even when the test passes.
fn completion(output: &Output, module: bool) -> Result<(Value, Value, Vec<Value>), String> {
    let result = stage(&output.stdout, module);
    if !output.healthy() || matches!(result, Stage::Bad) {
        return Ok((Value::Null, Value::Null, vec![]));
    }
    let graph = json!({"objects":[],"symbols":[],"root":{"kind":"boolean","value":matches!(result,Stage::Done)}});
    let digest = hash(&compat::canonical_bytes(graph.clone())?);
    let mut events = vec![];
    for line in std::str::from_utf8(&output.stdout).map_err(err)?.lines() {
        if line == "@@DONE {}" {
            events.push(json!({"event":"done"}));
        } else if let Some(rest) = line.strip_prefix("@@STAGE ")
            && let Some((name, status)) = rest.split_once(' ')
        {
            if status == "ok" {
                events.push(json!({"event":name,"result":"ok"}));
            } else if let Stage::Throw(_, ctor) = &result {
                events.push(json!({"event":name,"result":"throw","constructor_sha256":ctor.as_ref().map(|s|hash(s.as_bytes()))}));
            }
        }
    }
    Ok((graph, json!(digest), events))
}

fn classify(
    output: Output,
    negative: Option<&(String, String)>,
    calibrated: bool,
    module: bool,
) -> (&'static str, &'static str, Option<String>) {
    if output.overflow {
        return ("fixture_failure", "none", Some("limit: output".into()));
    }
    if output.timed_out {
        return ("timeout", "none", None);
    }
    if !output.status.is_some_and(|s| s.success()) {
        return ("crash", "none", Some("shell exited unsuccessfully".into()));
    }
    let stage = stage(&output.stdout, module);
    if matches!(&stage, Stage::Throw(s,_) if s=="prelude") {
        return ("fixture_failure", "none", Some("prelude".into()));
    }
    if negative.is_some() && !calibrated {
        return (
            "fixture_failure",
            "none",
            Some("phase-unclassifiable: calibration".into()),
        );
    }
    // A harness completion failure cannot satisfy a negative runtime test.
    if matches!(&stage,Stage::Throw(st,Some(ctor)) if st=="jobs" && ctor=="Test262Error") {
        return (
            "incorrect_result",
            "runtime",
            Some("async completion failed".into()),
        );
    }
    match (stage, negative) {
        (Stage::Done, None) => ("pass", "none", None),
        (Stage::Done, Some(_)) => ("incorrect_result", "none", None),
        (Stage::Throw(s, c), n)
            if s == "parse-root" || s == "resolution" || s == "evaluate" || s == "jobs" =>
        {
            let phase = if s == "parse-root" {
                "parse"
            } else if s == "resolution" {
                "resolution"
            } else {
                "runtime"
            };
            if let Some((expected, typ)) = n {
                if c.is_none() {
                    return (
                        "fixture_failure",
                        phase,
                        Some("error constructor unavailable".into()),
                    );
                }
                if phase == expected && c.as_ref() == Some(typ) {
                    return ("pass", phase, None);
                }
            }
            ("incorrect_result", phase, None)
        }
        (Stage::Throw(s, _), _) if s == "prelude" => {
            ("fixture_failure", "none", Some("prelude".into()))
        }
        (Stage::Throw(s, _), None) if s == "parse-or-evaluate" => {
            ("incorrect_result", "none", None)
        }
        _ => (
            "fixture_failure",
            "none",
            Some("phase-unclassifiable: protocol".into()),
        ),
    }
}
struct Case {
    mode: Mode,
    id: String,
    strict: bool,
    flags: Vec<String>,
    features: Vec<String>,
    source: String,
    prelude: String,
    negative: Option<(String, String)>,
    failure: Option<String>,
    fixture: String,
}
fn host_requirements(source: &str, requirements: &mut BTreeSet<&'static str>) {
    for (token, capability) in [
        ("$262", "$262"),
        ("$262.agent", "agents"),
        ("$262.createRealm", "realms"),
        ("$262.gc", "gc"),
    ] {
        if source.contains(token) {
            requirements.insert(capability);
        }
    }
}
fn variants(flags: &[String]) -> Vec<bool> {
    let has = |flag: &str| flags.iter().any(|f| f == flag);
    if has("raw") {
        vec![false]
    } else if has("module") || has("onlyStrict") {
        vec![true]
    } else if has("noStrict") {
        vec![false]
    } else {
        vec![false, true]
    }
}
fn test_source(source: &str, strict: bool, module: bool) -> String {
    let mut test = String::new();
    if strict && !module {
        test.push_str("\"use strict\";\n");
    }
    test.push_str(source);
    test
}
struct Options {
    cache: Option<PathBuf>,
    runner: String,
    binary: PathBuf,
    corpus: PathBuf,
    out: PathBuf,
    selects: Vec<String>,
    max: usize,
}
fn argmap(args: &[String]) -> Result<Options, String> {
    if args.first().map(String::as_str) != Some("shell") {
        return Err("expected shell".into());
    }
    let mut opts: BTreeMap<&str, String> = BTreeMap::new();
    let mut selects = vec![];
    let mut i = 1;
    while i < args.len() {
        let key = args[i].as_str();
        i += 1;
        let value = args.get(i).ok_or("missing option value")?.clone();
        i += 1;
        if key == "--select" {
            selects.push(value);
        } else if [
            "--runner",
            "--binary",
            "--test262",
            "--suite",
            "--out",
            "--max-cases",
            "--repetitions",
        ]
        .contains(&key)
        {
            if opts.insert(key, value).is_some() {
                return Err(format!("duplicate {key}"));
            }
        } else {
            return Err(format!("unsupported option {key}"));
        }
    }
    let runner = opts.remove("--runner").ok_or("missing --runner")?;
    if !["boa", "d8", "spidermonkey"].contains(&runner.as_str()) {
        return Err("unknown runner".into());
    }
    let binary = PathBuf::from(opts.remove("--binary").ok_or("missing --binary")?);
    let test262 = PathBuf::from(opts.remove("--test262").ok_or("missing --test262")?);
    let out = PathBuf::from(opts.remove("--out").ok_or("missing --out")?);
    let cache = opts.remove("--suite").map(PathBuf::from);
    if cache.is_some() {
        if !selects.is_empty() {
            return Err("choose --suite or --select".into());
        }
        selects = suite::Suite::load()?.test262;
    }
    if selects.is_empty() {
        return Err("at least one --select is required in this bounded slice".into());
    }
    let max = opts
        .remove("--max-cases")
        .ok_or("--max-cases is required")?
        .parse::<usize>()
        .map_err(err)?;
    if max == 0 || max > 3000 {
        return Err("--max-cases must be 1..=3000".into());
    }
    if opts.remove("--repetitions").is_some_and(|v| v != "3") {
        return Err("exactly three repetitions are required".into());
    }
    Ok(Options {
        cache,
        runner,
        binary,
        corpus: test262,
        out,
        selects,
        max,
    })
}
pub fn run(args: &[String]) -> Result<(), String> {
    let pins = compat::pins()?;
    let pin = pins
        .corpus
        .iter()
        .find(|c| c.id == "test262")
        .ok_or("missing Test262")?;
    run_at_pin(args, &pin.revision)
}
fn run_at_pin(args: &[String], pin: &str) -> Result<(), String> {
    let Options {
        cache,
        runner,
        binary,
        corpus,
        out,
        selects,
        max,
    } = argmap(args)?;
    let binary = fs::canonicalize(binary).map_err(err)?;
    if !binary.is_file() {
        return Err("binary must be a regular file".into());
    }
    let pins = compat::pins()?;
    let reference = pins
        .runner
        .iter()
        .find(|r| r.id == runner)
        .ok_or("unconfigured runner")?;
    if runner == "d8" {
        verify_d8(&binary, reference, &pins.d8_build)?;
    }
    let corpus = fs::canonicalize(corpus).map_err(err)?;
    if git(&corpus, &["rev-parse", "HEAD"])? != pin {
        return Err("Test262 revision mismatch".into());
    }
    if !git(
        &corpus,
        &[
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--",
            "test",
            "harness",
        ],
    )?
    .is_empty()
    {
        return Err("Test262 inputs are dirty".into());
    }
    if out.exists() {
        return Err("output directory already exists".into());
    }
    fs::create_dir_all(&out).map_err(err)?;
    let out = fs::canonicalize(out).map_err(err)?;
    fs::create_dir(out.join("inputs")).map_err(err)?;
    let work = out.join(".work");
    fs::create_dir(&work).map_err(err)?;
    let vp = process(&binary, &[Path::new("--version")], &work)?;
    let probe = String::from_utf8(vp.stdout).map_err(err)?;
    if vp.timed_out
        || vp.overflow
        || !vp.status.is_some_and(|s| s.success())
        || !version(reference, &probe)
    {
        return Err(format!(
            "runner version mismatch for {runner}: {:?}",
            probe.trim()
        ));
    }
    let toolchain = if runner == "boa" {
        let build = process(&binary, &[Path::new("--build-info")], &work)?;
        let text = std::str::from_utf8(&build.stdout).map_err(err)?.trim();
        if build.timed_out
            || build.overflow
            || !build.status.is_some_and(|s| s.success())
            || !text.starts_with("rustc ")
            || !text.contains(" target=")
            || !text.contains(" profile=")
            || !text.contains(" opt-level=")
            || text.len() > 256
            || !text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b" ._()-=".contains(&b))
        {
            return Err("missing or invalid --build-info, rebuild compat-boa-shell".into());
        }
        Some(text.to_owned())
    } else {
        None
    };
    let binary_hash = hash(&fs::read(&binary).map_err(err)?);
    let driver_content = if runner == "spidermonkey" {
        include_bytes!("../compat/harness/driver-spidermonkey.js").as_slice()
    } else if runner == "d8" {
        include_bytes!("../compat/harness/driver-d8.js").as_slice()
    } else {
        b""
    };
    let driver = work.join("driver.js");
    fs::write(&driver, driver_content).map_err(err)?;
    let driver_hash = retain(&out, driver_content)?;
    let allowed: BTreeSet<String> = pins.test262_features.into_iter().map(|f| f.name).collect();
    let mut paths = vec![];
    files(&corpus.join("test"), &corpus.join("test"), &mut paths)?;
    paths.sort();
    let mut cases = vec![];
    let license = tracked_input(&corpus, Path::new("LICENSE"))?;
    let license_hash = retain(&out, &license)?;
    fs::write(out.join("LICENSE-Test262"), license).map_err(err)?;
    let mut selection_report = vec![];
    let mut excluded = 0u64;
    let mut matched = 0u64;
    let mut omitted_paths = 0u64;
    let mut omitted_variants = 0u64;
    let mut truncated = false;
    for path in paths.iter().filter(|p| selects.iter().any(|s| glob(s, p))) {
        matched += 1;
        let source = String::from_utf8(tracked_input(&corpus, &Path::new("test").join(path))?)
            .map_err(err)?;
        let meta = metadata(&source);
        let (flags, features, includes, negative, mut failure) = match meta {
            Ok(m) => (m.flags, m.features, m.includes, m.negative, None),
            Err(e) => (vec![], vec![], vec![], None, Some(format!("metadata: {e}"))),
        };
        let has = |s: &str| flags.iter().any(|f| f == s);
        let mut requirements = BTreeSet::new();
        for key in ["module", "async", "CanBlockIsFalse", "CanBlockIsTrue"] {
            if has(key) {
                requirements.insert(key);
            }
        }
        host_requirements(&source, &mut requirements);
        let unknown: Vec<_> = features.iter().filter(|f| !allowed.contains(*f)).collect();
        let skip = failure.is_none() && (!unknown.is_empty() || path.starts_with("staging/"));
        let mut report = json!({"path":path,"features":features,"unknown_features":unknown,
            "flags":flags,"includes":includes,"negative":negative,"requirements":requirements,
            "staging":path.starts_with("staging/"),"excluded":skip});
        if skip {
            selection_report.push(report);
            excluded += 1;
            continue;
        }
        if has("raw")
            && (has("module") || has("onlyStrict") || has("async") || !includes.is_empty())
        {
            failure = Some("metadata: raw requires an unmodified script".into());
        }
        if has("CanBlockIsFalse") || has("CanBlockIsTrue") {
            failure = Some("capability missing: CanBlock".into());
        }
        let variants = variants(&flags);
        if truncated || cases.len() + variants.len() > max {
            report["omitted"] = json!(true);
            selection_report.push(report);
            truncated = true;
            omitted_paths += 1;
            omitted_variants += variants.len() as u64;
            continue;
        }
        let mut prelude = String::new();
        let mut parts = vec![];
        if !has("raw") {
            for name in ["assert.js", "sta.js"]
                .into_iter()
                .chain(has("async").then_some("doneprintHandle.js"))
                .chain(includes.iter().map(String::as_str))
            {
                if name.contains('/') || name.contains('\\') || name == "." || name == ".." {
                    failure = Some("metadata: unsafe include".into());
                    continue;
                }
                let bytes = tracked_input(&corpus, &Path::new("harness").join(name))?;
                host_requirements(&String::from_utf8_lossy(&bytes), &mut requirements);
                let h = retain(&out, &bytes)?;
                parts.push(json!(["harness", name, h]));
                match String::from_utf8(bytes) {
                    Ok(s) => {
                        prelude.push_str(&s);
                        prelude.push('\n');
                    }
                    Err(_) => failure = Some("harness is not UTF-8".into()),
                }
            }
        }
        let mut dependencies = BTreeMap::new();
        let entry = has("module").then(|| path.rsplit('/').next().unwrap_or(path).to_owned());
        if has("module") {
            let dir = Path::new(path).parent().ok_or("missing parent")?;
            // Stage the pinned sibling fixtures referenced by the root or another fixture.
            let mut pending = vec![source.clone()];
            while let Some(text) = pending.pop() {
                for part in text.split(['\'', '"', '`']) {
                    let Some(file) = part.strip_prefix("./") else {
                        continue;
                    };
                    if Some(file) == entry.as_deref() || dependencies.contains_key(file) {
                        continue;
                    }
                    if !file.ends_with("_FIXTURE.js")
                        || !file
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
                    {
                        failure = Some("unsupported module dependency".into());
                        continue;
                    }
                    let relative = dir.join(file);
                    let data = tracked_input(&corpus, &Path::new("test").join(&relative))?;
                    host_requirements(&String::from_utf8_lossy(&data), &mut requirements);
                    pending.push(String::from_utf8(data.clone()).map_err(err)?);
                    parts.push(json!(["module", relative, retain(&out, &data)?]));
                    dependencies.insert(file.to_owned(), data);
                }
            }
        }
        if requirements.contains("$262") {
            failure = Some("capability missing: $262".into());
        }
        report["requirements"] = json!(requirements);
        selection_report.push(report);
        let src_hash = retain(&out, source.as_bytes())?;
        for strict in variants {
            let test = test_source(&source, strict, has("module"));
            let mut composition = parts.clone();
            if strict && !has("module") {
                composition.push(json!([
                    "prefix",
                    "strict",
                    retain(&out, b"\"use strict\";\n")?
                ]));
            }
            composition.push(json!(["test", path, src_hash]));
            let fixture_bytes = serde_json::to_vec(&composition).map_err(err)?;
            let fixture = retain(&out, &fixture_bytes)?;
            cases.push(Case {
                mode: Mode {
                    entry: entry.clone(),
                    module: has("module"),
                    asynchronous: has("async"),
                    dependencies: dependencies.clone(),
                },
                id: format!(
                    "test262/{path}#{}",
                    if strict { "strict" } else { "sloppy" }
                ),
                strict,
                flags: flags.clone(),
                features: features.clone(),
                source: test,
                prelude: prelude.clone(),
                negative: negative.clone(),
                failure: failure.clone(),
                fixture,
            });
        }
    }
    let mut notices = format!(
        "Retained Test262 files: BSD-3-Clause, https://github.com/tc39/test262/tree/{pin}. See LICENSE-Test262.\nDrivers, roots.js, regression preludes and generated strict prefix: MIT OR Apache-2.0.\n"
    );
    if let Some(dir) = &cache {
        cases.extend(suite::Suite::load()?.cases(dir, &out, &mut notices)?);
        if matched != selects.len() as u64 || excluded != 0 || truncated || cases.len() > max {
            return Err("incomplete shell suite: check --max-cases and Test262 selection".into());
        }
    }
    fs::write(out.join("NOTICE.md"), notices).map_err(err)?;
    if matched == 0 {
        return Err("selection matched no test files".into());
    }
    if cases.is_empty() {
        return Err("selection produced no cases within the limit".into());
    }
    let project = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("workspace root")?;
    let revision = git(project, &["rev-parse", "HEAD"])?;
    let dirty = !git(project, &["status", "--porcelain"])?.is_empty();
    let (seed, flags, command) = command(&runner);
    let host = shell_host();
    let environment = json!({"HOME":"$TMP","LC_ALL":"C.UTF-8","TZ":"UTC"});
    let source_rev = if runner == "boa" {
        // A user-supplied shell need not be built from the current checkout.
        "unknown"
    } else {
        &reference.revision
    };
    let info = json!({
        "id":runner, "version":probe.trim(), "source_rev":source_rev,
        "artifact_sha256":binary_hash,"flags":flags,"version_probe":probe.trim(),"toolchain":toolchain
    });
    let config = json!({
        "schema":"echeeweb.compat.shell-input/2","suite":cache.as_ref().map(|_|suite::MANIFEST), "pins_toml":compat::MANIFEST,
        "candidate_rev":revision,"dirty":dirty,"runner":info,
        "command":command,"seed":seed,"host":host,"driver_sha256":driver_hash,
        "test262_revision":pin,"test262_license_sha256":license_hash,"paths":selection_report,"selection":selects,"max_cases":max,
        "excluded":excluded,"matched_paths":matched,"truncated":truncated,
        "omitted_paths":omitted_paths,"omitted_variants":omitted_variants,
        "repetitions":3,"timeout_ms":TIMEOUT.as_millis(),"output_limit":MAX_OUTPUT,
        "features":allowed,"calibration":CALIBRATION,"environment":environment,
        "cases":cases.iter().map(|c|json!({"id":c.id,"fixture_sha256":c.fixture,"failure":c.failure,"command":c.mode.template(&runner),"directory":c.mode.directory(),"entry":c.mode.entry.as_deref().unwrap_or("test.js"),"features":c.features,"flags":c.flags,"negative":c.negative})).collect::<Vec<_>>()
    });
    let input = compat::canonical_bytes(config)?;
    let input_hash = hash(&input);
    fs::write(out.join("input.json"), &input).map_err(err)?;
    let mut capabilities = vec![];
    let mut previous_calibration = None;
    for repetition in 1..=3 {
        let started = now()?;
        let mut results = Vec::new();
        let mut probes = Vec::new();
        for (name, src, pre, expected) in CALIBRATION {
            let module = name.starts_with("module-");
            let mut mode = Mode {
                module,
                asynchronous: name.starts_with("async-"),
                ..Mode::default()
            };
            if module {
                mode.dependencies
                    .insert("dep.js".into(), b"export const value=42;".to_vec());
            }
            let o = invoke_source(&binary, &runner, &driver, &work, src, pre, &mode)?;
            let observed = stage(&o.stdout, module);
            let passed = probe_passed(&observed, o.healthy(), expected);
            results.push((name, passed));
            let observed_phase = match &observed {
                Stage::Done => "done",
                Stage::Throw(st, _) => st.as_str(),
                Stage::Bad => "invalid",
            };
            probes.push(json!({"probe":name,"passed":passed,"observed_stage":observed_phase,
                "constructor_sha256":match &observed { Stage::Throw(_, Some(ctor)) => Some(hash(ctor.as_bytes())), _ => None },
                "stdout_sha256":hash(&o.stdout),"stderr_sha256":hash(&o.stderr),
                "output_limit":o.overflow,"timeout":o.timed_out,"exit_success":o.status.is_some_and(|s|s.success())}));
        }
        let Verdict {
            script: script_ok,
            phase: phase_ok,
            delivery: delivery_ok,
        } = verdict(&runner, &results);
        if previous_calibration
            .as_ref()
            .is_some_and(|previous| previous != &probes)
        {
            return Err("capability drift: shell calibration changed".into());
        }
        previous_calibration = Some(probes.clone());
        let passed = |name| results.contains(&(name, true));
        let module_ok = passed("module-import");
        let module_phase = module_ok
            && runner != "d8"
            && passed("module-parse")
            && passed("module-resolution")
            && passed("module-runtime");
        let async_ok = passed("async-success")
            && passed("async-failure")
            && passed("async-prelude")
            && passed("async-prelude-job")
            && passed("async-missing")
            && passed("async-duplicate");
        capabilities.push(json!({
            "repetition": repetition,
            "script_phase_calibrated": phase_ok,
            "script_semantics_calibrated": script_ok,
            "prelude_delivery_calibrated": delivery_ok,
            "probes": probes, "module_phase_calibrated":module_phase,"module":module_ok, "async":async_ok
        }));
        let mut records = vec![];
        let mut counts: BTreeMap<String, u64> = BTreeMap::new();
        for c in &cases {
            let t = Instant::now();
            let (mut observation, mut observation_sha256, mut trace) =
                (Value::Null, Value::Null, vec![]);
            let (outcome, phase, detail) = if let Some(f) = &c.failure {
                ("fixture_failure", "none", Some(f.clone()))
            } else if !script_ok {
                (
                    "fixture_failure",
                    "none",
                    Some("calibration: script semantics not calibrated".into()),
                )
            } else if !delivery_ok {
                (
                    "fixture_failure",
                    "none",
                    Some("prelude delivery calibration failed".into()),
                )
            } else if (c.mode.module && !module_ok) || (c.mode.asynchronous && !async_ok) {
                (
                    "fixture_failure",
                    "none",
                    Some("calibration: required execution mode unavailable".into()),
                )
            } else {
                let output = invoke_source(
                    &binary, &runner, &driver, &work, &c.source, &c.prelude, &c.mode,
                )?;
                (observation, observation_sha256, trace) = completion(&output, c.mode.module)?;
                let evidence = format!(
                    "stdout_sha256={} stderr_sha256={}",
                    hash(&output.stdout),
                    hash(&output.stderr)
                );
                let (outcome, phase, detail) = classify(
                    output,
                    c.negative.as_ref(),
                    if c.mode.module {
                        module_phase
                    } else {
                        phase_ok
                    },
                    c.mode.module,
                );
                let detail = if outcome == "pass" {
                    detail
                } else {
                    Some(format!(
                        "{}{}",
                        detail.map_or(String::new(), |d| format!("{d}; ")),
                        evidence
                    ))
                };
                (outcome, phase, detail)
            };
            *counts.entry(outcome.into()).or_default() += 1;
            let (exp, kind) = c
                .negative
                .as_ref()
                .map_or(("none", None), |(p, t)| (p.as_str(), Some(t)));
            records.push(json!({"record":"case","case_id":c.id,"variant":{"kind":"shell","goal":if c.flags.iter().any(|f|f=="module") {"module"} else {"script"},"strict":c.strict,"flags":c.flags},"features":c.features,"fixture_sha256":c.fixture,"expected":{"phase":exp,"error_type":kind,"assertion":null},"observed_phase":phase,"outcome":outcome,"detail":detail,"duration_ms":t.elapsed().as_millis(),"observation":observation,"observation_sha256":observation_sha256,"trace":trace,"artifacts":[]}));
        }
        let finished = now()?;
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(err)?
            .as_nanos();
        let header = json!({
            "record":"run","schema":compat::RUN_SCHEMA,
            "run_id":format!("{}-{}-{unique}-{repetition}",&input_hash[..16],std::process::id()),
            "runner":info,"mode":"shell","repetition":repetition,"seed":seed,
            "candidate_rev":revision,"dirty":dirty,"input_sha256":input_hash,
            "command":command,"env":environment,"host":host,"started_at":started,"finished_at":finished
        });
        let mut log = serde_json::to_string(&header).map_err(err)?;
        log.push('\n');
        for r in records {
            log.push_str(&serde_json::to_string(&r).map_err(err)?);
            log.push('\n');
        }
        log.push_str(
            &serde_json::to_string(&json!({"record":"summary","counts":counts})).map_err(err)?,
        );
        log.push('\n');
        compat::validate_log(&log)?;
        fs::write(out.join(format!("rep-{repetition}.jsonl")), log).map_err(err)?;
    }
    fs::write(
        out.join("capabilities.json"),
        serde_json::to_vec_pretty(&capabilities).map_err(err)?,
    )
    .map_err(err)?;
    fs::remove_dir_all(work).map_err(err)?;
    println!(
        "compat-run: {} variants, {excluded} excluded, {omitted_paths} paths / {omitted_variants} variants omitted; truncated={truncated}; input {input_hash}",
        cases.len()
    );
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn command_records_match_the_shell_protocol() {
        let (seed, flags, args) = command("d8");
        assert_eq!(seed, compat::SeedPolicy::Configured { value: 1 });
        assert_eq!(flags, ["--random-seed=1", "--expose-gc"]);
        assert_eq!(
            args,
            [
                "$BINARY",
                "--random-seed=1",
                "--expose-gc",
                "$DRIVER",
                "--",
                "$TEST",
                "$PRELUDE"
            ]
        );
        let (seed, flags, args) = command("spidermonkey");
        assert_eq!(seed, compat::SeedPolicy::Uncontrolled {});
        assert!(flags.is_empty());
        assert_eq!(args, ["$BINARY", "$DRIVER", "$TEST", "$PRELUDE"]);
    }
    #[test]
    fn versions_are_exact() {
        let pins = compat::pins().unwrap();
        let d8 = pins.runner.iter().find(|r| r.id == "d8").unwrap();
        assert!(version(d8, "V8 version 15.9.128.52\n"));
        assert!(!version(d8, "V8 version 15.9.128.520"));
        assert!(!version(d8, "V8 version 15.9"));
    }
    #[test]
    fn metadata_variants_and_failure() {
        let m = metadata(
            "/*---\nflags: [onlyStrict]\nnegative:\n  phase: parse\n  type: SyntaxError\n---*/",
        )
        .unwrap();
        assert_eq!(m.flags, ["onlyStrict"]);
        assert_eq!(
            metadata("/*---\rincludes: [nativeFunctionMatcher.js]\r---*/")
                .unwrap()
                .includes,
            ["nativeFunctionMatcher.js"]
        );
        assert_eq!(m.negative.unwrap().0, "parse");
        assert!(metadata("/*---\nflags: [unknown]\n---*/").is_err());
    }
    #[test]
    fn variant_rules_and_strict_prefix() {
        assert_eq!(variants(&[]), [false, true]);
        assert_eq!(variants(&["onlyStrict".into()]), [true]);
        assert_eq!(variants(&["noStrict".into()]), [false]);
        assert_eq!(variants(&["raw".into()]), [false]);
        assert_eq!(variants(&["module".into()]), [true]);
        assert_eq!(
            test_source("let x;", true, false),
            "\"use strict\";\nlet x;"
        );
        assert_eq!(test_source("let x;", true, true), "let x;");
    }
    #[test]
    fn protocol_does_not_use_message() {
        assert!(
            matches!(stage(b"@@STAGE prelude ok\n@@STAGE parse-root ok\n@@STAGE evaluate throw {\"ctor\":\"SyntaxError\",\"message\":\"parse error\"}\n",false),Stage::Throw(s,_) if s=="evaluate")
        );
    }
    #[test]
    fn module_resolution_requires_a_parsed_root_and_module_goal() {
        let output=b"@@STAGE prelude ok\n@@STAGE parse-root ok\n@@STAGE resolution throw {\"ctor\":\"SyntaxError\"}\n";
        assert!(
            matches!(stage(output,true),Stage::Throw(st,Some(ctor)) if st=="resolution" && ctor=="SyntaxError")
        );
        assert!(matches!(stage(output, false), Stage::Bad));
        assert!(matches!(
            stage(b"@@STAGE prelude ok\n@@STAGE resolution throw {}\n", true),
            Stage::Bad
        ));
        let mode = Mode {
            module: true,
            asynchronous: true,
            ..Mode::default()
        };
        assert_eq!(
            mode.template("boa"),
            ["$BINARY", "--module", "--async", "$TEST", "$PRELUDE"]
        );
    }
    #[test]
    fn glob_selection() {
        assert!(glob("built-ins/Array/**", "built-ins/Array/prototype/a.js"));
        assert!(!glob("language/**", "built-ins/a.js"));
    }
    #[test]
    #[ignore = "requires ECHEEWEB_D8 in the pinned V8 checkout"]
    fn pinned_d8_classic_scripts() {
        let binary = fs::canonicalize(std::env::var_os("ECHEEWEB_D8").unwrap()).unwrap();
        let pins = compat::pins().unwrap();
        let runner = pins.runner.iter().find(|r| r.id == "d8").unwrap();
        verify_d8(&binary, runner, &pins.d8_build).unwrap();
        let root = std::env::temp_dir().join(format!("echeeweb-d8-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let driver = Path::new(env!("CARGO_MANIFEST_DIR")).join("compat/harness/driver-d8.js");
        let version_probe = process(&binary, &[Path::new("--version")], &root).unwrap();
        assert!(
            version_probe.healthy()
                && version(runner, std::str::from_utf8(&version_probe.stdout).unwrap())
        );
        let mut results = Vec::new();
        for (name, src, pre, expected) in CALIBRATION {
            if name.starts_with("module-") || name.starts_with("async-") {
                continue;
            }
            let output =
                invoke_source(&binary, "d8", &driver, &root, src, pre, &Mode::default()).unwrap();
            let observed = stage(&output.stdout, false);
            let healthy = output.healthy();
            let passed = probe_passed(&observed, healthy, expected);
            println!("{name}: {observed:?}");
            results.push((name, passed));
            if matches!(name, "parse" | "runtime") {
                assert!(
                    healthy
                        && matches!(observed, Stage::Throw(ref s, Some(ref ctor))
                    if s == "parse-or-evaluate" && ctor == "SyntaxError")
                );
            }
        }
        fs::remove_dir(root).unwrap();
        assert_eq!(
            verdict("d8", &results),
            Verdict {
                script: true,
                delivery: true,
                phase: false
            }
        );
    }

    #[test]
    fn d8_combined_declaration_conflict_calibrates_as_syntax_error() {
        let combined = Stage::Throw("parse-or-evaluate".into(), Some("SyntaxError".into()));
        assert!(probe_passed(&combined, true, "declaration"));
        let wrong_ctor = Stage::Throw("parse-or-evaluate".into(), Some("Error".into()));
        assert!(!probe_passed(&wrong_ctor, true, "declaration"));
    }
    #[test]
    fn script_probes_require_exact_observations() {
        // The eval-based driver keeps `var` local, so the globalThis check throws Error.
        let thrown = Stage::Throw("parse-or-evaluate".into(), Some("Error".into()));
        assert!(!probe_passed(&thrown, true, "done"));
        assert!(probe_passed(&Stage::Done, true, "done"));
        assert!(!probe_passed(&Stage::Done, false, "done"));
    }
    #[test]
    fn phase_and_script_checks_are_independent() {
        let results = CALIBRATION.map(|(name, ..)| (name, true));
        assert!(verdict("boa", &results).phase);
        assert!(!verdict("d8", &results).phase);
        assert!(verdict("d8", &results).script);
        for failed in [
            "strict-global-var",
            "nonconfigurable-global-var",
            "declaration",
        ] {
            let probes = results.map(|(name, _)| (name, name != failed));
            let v = verdict("boa", &probes);
            assert!(!v.script);
            assert!(v.phase && v.delivery);
        }
        let missing = verdict("boa", &[]);
        assert!(!missing.script && !missing.phase && !missing.delivery);
    }
    #[test]
    fn combined_d8_stage_never_classifies_a_negative_as_pass() {
        let out = Output {
            status: Some(std::process::ExitStatus::default()),
            stdout:
                b"@@STAGE prelude ok\n@@STAGE parse-or-evaluate throw {\"ctor\":\"SyntaxError\"}\n"
                    .to_vec(),
            stderr: vec![],
            overflow: false,
            timed_out: false,
        };
        let negative = ("parse".to_owned(), "SyntaxError".to_owned());
        assert_eq!(
            classify(out, Some(&negative), true, false).0,
            "fixture_failure"
        );
    }
    #[cfg(unix)]
    #[test]
    fn process_timeout_kills_child() {
        let o = process_with_timeout(
            Path::new("/bin/sleep"),
            &[Path::new("2")],
            Path::new("/tmp"),
            Duration::from_millis(50),
        )
        .unwrap();
        assert!(o.timed_out);
        assert_eq!(classify(o, None, false, false).0, "timeout");
    }
    #[cfg(unix)]
    #[test]
    fn output_limit_is_not_a_pass() {
        let o = process_with_timeout(
            Path::new("/usr/bin/head"),
            &[Path::new("-c"), Path::new("200000"), Path::new("/dev/zero")],
            Path::new("/tmp"),
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(o.overflow);
        assert_eq!(classify(o, None, false, false).0, "fixture_failure");
    }
    #[cfg(unix)]
    #[test]
    fn offline_mini_corpus_runs_three_valid_repetitions() {
        use std::os::unix::fs::PermissionsExt;
        let root =
            std::env::temp_dir().join(format!("echeeweb-compat-mini-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).unwrap();
        }
        let repo = root.join("corpus");
        fs::create_dir_all(repo.join("test")).unwrap();
        fs::create_dir_all(repo.join("harness")).unwrap();
        fs::write(repo.join("LICENSE"), "fixture").unwrap();
        fs::write(repo.join("harness/assert.js"), "// assert fixture\n").unwrap();
        fs::write(repo.join("harness/sta.js"), "// sta fixture\n").unwrap();
        fs::write(
            repo.join("test/negative.js"),
            "/*---\nnegative:\n  phase: parse\n  type: SyntaxError\n---*/\nlet = ;\n",
        )
        .unwrap();
        fs::write(repo.join("test/mixed.js"), "/*---\nfeatures: [Promise, unknown]\nflags: [async, CanBlockIsTrue]\n---*/\n$262.agent.start(); $262.createRealm();").unwrap();
        fs::write(
            repo.join("test/positive.js"),
            "/*---\nfeatures: [BigInt, Promise]\n---*/\nlet ok = 1;",
        )
        .unwrap();
        let raw_source = "/*---\nflags: [raw]\n---*/\nvoid 0;";
        fs::write(repo.join("test/raw.js"), raw_source).unwrap();
        for args in [
            &["init", "-q"][..],
            &["add", "."][..],
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "fixture",
            ][..],
        ] {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(&repo)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let revision = git(&repo, &["rev-parse", "HEAD"]).unwrap();
        // Replacement refs in a local checkout must not affect pinned reads.
        let sta = git(&repo, &["rev-parse", "HEAD:harness/sta.js"]).unwrap();
        let replacement = git(&repo, &["rev-parse", "HEAD:harness/assert.js"]).unwrap();
        git(&repo, &["replace", &sta, &replacement]).unwrap();
        assert_eq!(
            interpreter::pinned_input(&repo, &revision, "harness/sta.js").unwrap(),
            "// sta fixture\n"
        );
        assert_eq!(
            git(&repo, &["show", "HEAD:harness/sta.js"]).unwrap(),
            "// sta fixture"
        );
        assert_eq!(
            tracked_input(&repo, Path::new("harness/sta.js")).unwrap(),
            b"// sta fixture\n"
        );
        git(&repo, &["replace", "-d", &sta]).unwrap();
        let shell = root.join("fake-shell");
        fs::write(&shell, r##"#!/bin/sh
if [ "$1" = --version ]; then echo 'compat-boa-shell 0.1.0'; exit; fi
if [ "$1" = --build-info ]; then echo 'rustc 1.100.0 target=test profile=debug opt-level=0'; exit; fi
src=$(/bin/cat "$1")
echo '@@STAGE prelude ok'
case "$src" in
  *'let = ;'*) echo '@@STAGE parse-root throw {"ctor":"SyntaxError"}';;
  *'throw new SyntaxError'*|*'var conflict;'*) echo '@@STAGE parse-root ok'; echo '@@STAGE evaluate throw {"ctor":"SyntaxError"}';;
  *) echo '@@STAGE parse-root ok'; echo '@@STAGE evaluate ok'; echo '@@STAGE jobs ok'; echo '@@DONE {}';;
esac
"##).unwrap();
        fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
        let output = root.join("output");
        let args = [
            "shell",
            "--runner",
            "boa",
            "--binary",
            shell.to_str().unwrap(),
            "--test262",
            repo.to_str().unwrap(),
            "--select",
            "*",
            "--max-cases",
            "4",
            "--out",
            output.to_str().unwrap(),
        ]
        .map(str::to_owned);
        run_at_pin(&args, &revision).unwrap();
        for rep in 1..=3 {
            let log = fs::read_to_string(output.join(format!("rep-{rep}.jsonl"))).unwrap();
            compat::validate_log(&log).unwrap();
            let records: Vec<Value> = log
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert_eq!(records.len(), 6);
            let bytes = fs::read(output.join("input.json")).unwrap();
            let config: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(records[0]["input_sha256"], hash(&bytes));
            assert_eq!(config["excluded"], 1);
            assert_eq!(config["paths"][0]["unknown_features"], json!(["unknown"]));
            assert_eq!(
                config["paths"][0]["requirements"],
                json!(["$262", "CanBlockIsTrue", "agents", "async", "realms"])
            );
            assert_eq!(config["cases"][2]["features"], json!(["BigInt", "Promise"]));
            assert_eq!(config["cases"][2]["id"], "test262/positive.js#sloppy");
            assert_eq!(config["cases"][3]["id"], "test262/positive.js#strict");
            assert_eq!(config["schema"], "echeeweb.compat.shell-input/2");
            assert_eq!(records[0]["schema"], compat::RUN_SCHEMA);
            for key in ["seed", "host", "runner", "command"] {
                assert_eq!(config[key], records[0][key]);
            }
            assert_eq!(config["seed"], json!({"mode":"uncontrolled"}));
            assert_eq!(config["command"], json!(["$BINARY", "$TEST", "$PRELUDE"]));
            assert_eq!(
                config["runner"]["artifact_sha256"],
                hash(&fs::read(&shell).unwrap())
            );
            assert_eq!(config["runner"]["source_rev"], "unknown");
            assert_eq!(
                config["runner"]["toolchain"],
                "rustc 1.100.0 target=test profile=debug opt-level=0"
            );
            assert_eq!(records[0]["env"], config["environment"]);
            assert!(!log.contains(root.to_str().unwrap()));
            assert!(compat::validate_log(&log.replace("\"pass\":4", "\"pass\":5")).is_err());
            assert_eq!(records.last().unwrap()["counts"]["pass"], 4);
            for case in &records[1..5] {
                assert!(
                    output
                        .join("inputs")
                        .join(case["fixture_sha256"].as_str().unwrap())
                        .is_file()
                );
            }
        }
        let mut limited = args.to_vec();
        let max_index = limited.iter().position(|v| v == "--max-cases").unwrap() + 1;
        limited[max_index] = "3".into();
        let out_index = limited.iter().position(|v| v == "--out").unwrap() + 1;
        limited[out_index] = root.join("limited").to_str().unwrap().into();
        run_at_pin(&limited, &revision).unwrap();
        let cfg: Value =
            serde_json::from_slice(&fs::read(root.join("limited/input.json")).unwrap()).unwrap();
        assert_eq!(cfg["truncated"], true);
        assert_eq!(cfg["omitted_paths"], 2);
        assert_eq!(cfg["omitted_variants"], 3);
        assert_eq!(cfg["cases"].as_array().unwrap().len(), 2);
        let mut absent = limited.clone();
        let select_index = absent.iter().position(|v| v == "--select").unwrap() + 1;
        absent[select_index] = "no-such-test".into();
        absent[out_index] = root.join("absent").to_str().unwrap().into();
        assert!(
            run_at_pin(&absent, &revision)
                .unwrap_err()
                .contains("matched no test")
        );
        let mut raw = args.clone();
        let raw_out = root.join("raw");
        raw[select_index] = "raw.js".into();
        raw[out_index] = raw_out.to_str().unwrap().into();
        run_at_pin(&raw, &revision).unwrap();
        let cfg: Value =
            serde_json::from_slice(&fs::read(raw_out.join("input.json")).unwrap()).unwrap();
        assert_eq!(cfg["cases"].as_array().unwrap().len(), 1);
        let fixture = cfg["cases"][0]["fixture_sha256"].as_str().unwrap();
        let parts: Value =
            serde_json::from_slice(&fs::read(raw_out.join("inputs").join(fixture)).unwrap())
                .unwrap();
        assert_eq!(
            parts,
            json!([["test", "raw.js", hash(raw_source.as_bytes())]])
        );
        // Fail only the strict global check. Neither positive nor negative
        // cases may pass, even with delivery and phase probes intact.
        let fake = fs::read_to_string(&shell).unwrap();
        fs::write(&shell, fake.replace("case \"$src\" in", r#"case "$src" in
  *'globalThis.x'*) echo '@@STAGE parse-root ok'; echo '@@STAGE evaluate throw {"ctor":"Error"}';;"#)).unwrap();
        let mut broken = args.clone();
        let failed = root.join("failed");
        broken[out_index] = failed.to_str().unwrap().into();
        run_at_pin(&broken, &revision).unwrap();
        let capabilities: Vec<Value> =
            serde_json::from_slice(&fs::read(failed.join("capabilities.json")).unwrap()).unwrap();
        assert_eq!(capabilities.len(), 3);
        for (rep, probes) in capabilities.iter().enumerate() {
            assert_eq!(probes["script_semantics_calibrated"], false);
            assert_eq!(probes["script_phase_calibrated"], true);
            assert_eq!(probes["prelude_delivery_calibrated"], true);
            let log = fs::read_to_string(failed.join(format!("rep-{}.jsonl", rep + 1))).unwrap();
            let records: Vec<Value> = log
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect();
            assert_eq!(records[5]["counts"]["fixture_failure"], 4);
            for case in &records[1..5] {
                assert_eq!(case["outcome"], "fixture_failure");
                assert!(
                    case["detail"]
                        .as_str()
                        .unwrap()
                        .contains("script semantics")
                );
            }
        }
        fs::write(repo.join("harness/untracked.js"), "secret").unwrap();
        let mut dirty = limited.clone();
        dirty[out_index] = root.join("dirty").to_str().unwrap().into();
        assert!(run_at_pin(&dirty, &revision).unwrap_err().contains("dirty"));
        fs::remove_file(repo.join("harness/untracked.js")).unwrap();
        fs::write(repo.join("harness/.gitignore"), "ignored.js\n").unwrap();
        fs::write(repo.join("harness/ignored.js"), "secret").unwrap();
        assert!(tracked_input(&repo, Path::new("harness/ignored.js")).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}

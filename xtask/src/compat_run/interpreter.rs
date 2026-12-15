//! A fixed suite of classic scripts with synchronous Test262 assertions.
//! Any unsupported operation, failed harness load or exception fails the gate.
use super::{compat, git, metadata, test_source, variants};
use echeeweb_js::boacam::runtime::{Limits, Runtime};
use std::{env, fs, io::Write, path::PathBuf};

const CASES: &[&str] = &[
    "expressions/arrow-function/empty-function-body-returns-undefined.js",
    "expressions/function/S10.1.1_A1_T2.js",
    "expressions/logical-and/S11.11.1_A2.1_T4.js",
    "expressions/strict-equals/S11.9.4_A2.4_T1.js",
    "statements/block/scope-lex-close.js",
    "statements/block/scope-var-none.js",
    "statements/break/12.8-1.js",
    "statements/break/S12.8_A3.js",
    "statements/continue/12.7-1.js",
    "statements/continue/S12.7_A9_T1.js",
    "statements/continue/S12.7_A9_T2.js",
    "statements/for/12.6.3_2-3-a-ii-1.js",
    "statements/for/12.6.3_2-3-a-ii-11.js",
    "statements/for/12.6.3_2-3-a-ii-12.js",
    "statements/return/12.9-1.js",
    "statements/return/S12.9_A3.js",
    "statements/throw/S12.13_A1.js",
    "statements/throw/S12.13_A2_T1.js",
    "statements/throw/S12.13_A2_T2.js",
    "statements/try/12.14-10.js",
    "statements/try/12.14-11.js",
    "statements/try/12.14-12.js",
    "statements/while/S12.6.2_A1.js",
    "statements/while/S12.6.2_A10.js",
    "statements/while/S12.6.2_A11.js",
];

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_interpreter() -> Result<(), String> {
    let pins = compat::pins()?;
    let revision = &pins
        .corpus
        .iter()
        .find(|c| c.id == "test262")
        .unwrap()
        .revision;
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    assert_eq!(git(&repo, &["rev-parse", "HEAD"])?, *revision);
    let mut report = fs::File::create_new(
        env::var_os("BOACAM_RUNTIME_REPORT").ok_or("set BOACAM_RUNTIME_REPORT")?,
    )
    .map_err(super::err)?;
    writeln!(report, "revision\t{revision}").map_err(super::err)?;
    let read = |path: &str| {
        String::from_utf8(super::tracked_input(&repo, path.as_ref())?).map_err(super::err)
    };
    let sta = read("harness/sta.js")?;
    let assert_js = read("harness/assert.js")?;
    let mut count = 0;
    let mut failures = 0;
    for path in CASES {
        let source = read(&format!("test/language/{path}"))?;
        let meta = metadata(&source)?;
        assert!(
            meta.negative.is_none()
                && meta.includes.is_empty()
                && meta
                    .flags
                    .iter()
                    .all(|f| matches!(f.as_str(), "onlyStrict" | "noStrict")),
            "unsupported metadata for {path}"
        );
        for strict in variants(&meta.flags) {
            let input = test_source(&source, strict, false);
            for stress_gc in [false, true] {
                let runtime = Runtime::new(Limits {
                    stress_gc,
                    ..Limits::default()
                })
                .unwrap();
                let monitor = runtime.monitor();
                let mut realm = runtime.into_realm();
                let mut status = "pass";
                for (phase, script) in [("sta", &sta), ("assert", &assert_js), ("runtime", &input)]
                {
                    if let Err(e) = realm.evaluate_script(script) {
                        eprintln!("{path} {phase} strict={strict} stress={stress_gc}: {e:?}");
                        failures += 1;
                        status = phase;
                        break;
                    }
                }
                let stats = monitor.stats();
                writeln!(report,"{status}\t{path}\tstrict={strict}\tstress={stress_gc}\tsteps={}\tcollections={}",stats.steps,stats.collections).map_err(super::err)?;
                count += 1;
            }
        }
    }
    println!(
        "Test262 interpreter: {} scripts, {count} runs, {failures} failures",
        CASES.len()
    );
    assert_eq!(count, 100);
    assert_eq!(failures, 0);
    Ok(())
}

//! Compile and verify Test262 gate. An expected runtime or resolution failure still
//! requires verified bytecode. Never execute tests or preload the harness.
use super::{compat, git, metadata, test_source, variants};
use echeeweb_js::boacam::{Error, Goal, Source, compile};
use std::{
    collections::BTreeMap,
    env, fs,
    io::{BufWriter, Write},
    path::PathBuf,
};

#[test]
#[ignore = "requires the pinned Test262 checkout"]
fn boacam_test262() -> Result<(), String> {
    let pins = compat::pins()?;
    let revision = &pins
        .corpus
        .iter()
        .find(|c| c.id == "test262")
        .unwrap()
        .revision;
    let repo = PathBuf::from(env::var_os("ECHEEWEB_TEST262").ok_or("set ECHEEWEB_TEST262")?);
    assert_eq!(git(&repo, &["rev-parse", "HEAD"])?, *revision);
    assert!(git(&repo, &["status", "--porcelain", "--", "test"])?.is_empty());
    let output = PathBuf::from(env::var_os("BOACAM_REPORT").ok_or("set BOACAM_REPORT")?);
    let mut report = BufWriter::new(fs::File::create_new(output).map_err(super::err)?);
    let mut totals = BTreeMap::new();
    let mut failures = 0;
    let mut paths = 0;
    let mut selected = 0;
    let mut negative_count = 0;
    let mut count = 0;
    let mut verified = 0;
    let mut instructions = 0u64;
    let names = git(&repo, &["ls-tree", "-rz", "--name-only", "HEAD", "test"])?;
    for path in names
        .split_terminator('\0')
        .filter(|p| p.ends_with(".js") && !p.ends_with("_FIXTURE.js"))
    {
        paths += 1;
        let bytes = fs::read(repo.join(path)).map_err(super::err)?;
        let text = std::str::from_utf8(&bytes).map_err(|e| format!("{path}: {e}"))?;
        let meta = match metadata(text) {
            Ok(m) => m,
            Err(error) => {
                writeln!(report, "metadata\t{path}\t{error}").map_err(super::err)?;
                failures += 1;
                continue;
            }
        };
        if let Some(tag) = meta
            .features
            .iter()
            .find(|tag| !pins.test262_features.iter().any(|f| f.name == **tag))
        {
            *totals.entry(tag.clone()).or_insert(0usize) += 1;
            writeln!(report, "excluded\t{path}\t{tag}").map_err(super::err)?;
            continue;
        }
        selected += 1;
        let module = meta.flags.iter().any(|f| f == "module");
        let goal = if module { Goal::Module } else { Goal::Script };
        let negative = meta
            .negative
            .as_ref()
            .is_some_and(|(phase, _)| phase == "parse");
        for strict in variants(&meta.flags) {
            count += 1;
            negative_count += usize::from(negative);
            let input = test_source(text, strict, module);
            let source = match Source::from_utf8(input.as_bytes()) {
                Ok(source) => source,
                Err(error) => {
                    failures += 1;
                    writeln!(
                        report,
                        "fixture-failure\t{path}\t{goal:?}\t{strict}\t{negative}\t{error}"
                    )
                    .map_err(super::err)?;
                    continue;
                }
            };
            let result = compile(&source, goal);
            let status = match &result {
                Ok(unit) if !negative => {
                    verified += 1;
                    instructions += unit
                        .blocks()
                        .iter()
                        .map(|b| b.code.len() as u64)
                        .sum::<u64>();
                    "pass"
                }
                Err(Error::Syntax { .. })
                    if negative && meta.negative.as_ref().unwrap().1 == "SyntaxError" =>
                {
                    "pass"
                }
                Ok(_) => "accepted-invalid",
                Err(Error::Syntax { .. }) => "rejected-valid",
                Err(Error::Verification(_)) => "verification-failure",
                Err(Error::Internal(_)) => "internal-error",
                Err(Error::Limit { .. }) => "resource-limit",
            };
            if status != "pass" {
                failures += 1;
            }
            writeln!(
                report,
                "{status}\t{path}\t{goal:?}\t{strict}\t{negative}\t{:?}",
                result.err()
            )
            .map_err(super::err)?;
        }
    }
    let excluded: usize = totals.values().sum();
    writeln!(report,"summary\t{revision}\tpaths={paths}\tselected={selected}\texcluded={excluded}\tvariants={count}\tnegative={negative_count}\tverified={verified}\tinstructions={instructions}\tfailures={failures}").map_err(super::err)?;
    report.flush().map_err(super::err)?;
    println!(
        "Test262 {revision}: {paths} paths, {selected} selected, {excluded} excluded, {count} variants, {negative_count} negatives, {verified} verified, {instructions} instructions, {failures} failures"
    );
    assert!(count > 0 && negative_count > 0);
    assert_eq!(paths, selected + excluded);
    assert_eq!(failures, 0);
    assert_eq!(verified + negative_count, count);
    assert!(instructions > 0);
    Ok(())
}

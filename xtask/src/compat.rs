//! Offline compatibility pin validation and result records.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pins {
    schema: String,
    ecmascript: String,
    spec_tag: String,
    test262_untagged: String,
    test262_features: Vec<Feature>,
    runner: Vec<Runner>,
    corpus: Vec<Corpus>,
    d8_build: D8Build,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct D8Build {
    depot_tools_revision: String,
    gn_args: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Feature {
    name: String,
    reason: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Runner {
    id: String,
    kind: String,
    role: String,
    version: String,
    source: String,
    revision: String,
    platform: String,
    artifact: String,
    integrity: String,
    sha256: Option<String>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Corpus {
    id: String,
    repo: String,
    revision: String,
    license: String,
}
fn hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn validate_pins(input: &str) -> Result<(), String> {
    let p: Pins = toml::from_str(input).map_err(|e| format!("invalid pins: {e}"))?;
    if p.schema != "echeeweb.compat.pins/1"
        || p.ecmascript != "ES2026"
        || p.spec_tag.is_empty()
        || p.test262_untagged != "include"
    {
        return Err("invalid pins header".into());
    }
    if !hex(&p.d8_build.depot_tools_revision, 40) || p.d8_build.gn_args.is_empty() {
        return Err("invalid d8 build recipe".into());
    }
    let mut names = BTreeSet::new();
    for f in &p.test262_features {
        if f.name.is_empty() || f.reason.is_empty() || !names.insert(&f.name) {
            return Err("invalid or duplicate feature".into());
        }
    }
    let mut names = BTreeSet::new();
    for r in &p.runner {
        if !names.insert(&r.id)
            || r.id.is_empty()
            || !["shell", "browser"].contains(&r.kind.as_str())
            || !["reference", "candidate"].contains(&r.role.as_str())
            || r.version.is_empty()
            || r.source.is_empty()
            || r.platform.is_empty()
            || r.artifact.is_empty()
        {
            return Err("invalid runner".into());
        }
        if r.role == "reference" && !hex(&r.revision, 40) {
            return Err("invalid reference revision".into());
        }
        match r.integrity.as_str() {
            "mozilla-signed-sums" if r.sha256.as_deref().is_some_and(|s| hex(s, 64)) => (),
            "local-observation" if r.sha256.as_deref().is_none_or(|s| hex(s, 64)) => (),
            "build-observation" if r.sha256.is_none() => (),
            _ => return Err("invalid integrity policy".into()),
        }
    }
    for id in ["chrome", "d8", "firefox", "spidermonkey", "boa", "echeeweb"] {
        if !names.contains(&id.to_owned()) {
            return Err(format!("missing runner {id}"));
        }
    }
    let mut names = BTreeSet::new();
    for c in &p.corpus {
        if c.id.is_empty()
            || !names.insert(&c.id)
            || !hex(&c.revision, 40)
            || c.repo.is_empty()
            || c.license.is_empty()
        {
            return Err("invalid corpus".into());
        }
    }
    for id in ["test262", "wpt", "wasm-spec"] {
        if !names.contains(&id.to_owned()) {
            return Err(format!("missing corpus {id}"));
        }
    }
    Ok(())
}
pub fn check() -> Result<(), String> {
    validate_pins(include_str!("../compat/pins.toml"))
}

/// Wire records are versioned and reject unknown fields.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "record", rename_all = "snake_case", deny_unknown_fields)]
pub enum Record {
    Run {
        schema: String,
        run_id: String,
        runner: Box<RunnerInfo>,
        mode: Mode,
        repetition: u8,
        seed: u64,
        candidate_rev: String,
        dirty: bool,
        input_sha256: String,
        command: Vec<String>,
        env: std::collections::BTreeMap<String, String>,
        host: Box<Host>,
        started_at: String,
        finished_at: String,
    },
    Case {
        case_id: String,
        variant: Variant,
        features: Vec<String>,
        fixture_sha256: String,
        expected: Expectation,
        observed_phase: Phase,
        outcome: Outcome,
        detail: Option<String>,
        duration_ms: u64,
        observation: Option<serde_json::Value>,
        observation_sha256: Option<String>,
        trace: Vec<serde_json::Value>,
        artifacts: Vec<Artifact>,
    },
    Summary {
        counts: std::collections::BTreeMap<String, u64>,
    },
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct RunnerInfo {
    pub id: String,
    pub version: String,
    pub source_rev: String,
    pub artifact_sha256: String,
    pub flags: Vec<String>,
    pub version_probe: String,
    pub toolchain: Option<String>,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Host {
    pub os: String,
    pub kernel: String,
    pub cpu: String,
    pub arch: String,
    pub libc: String,
    pub display: String,
    pub viewport: Option<String>,
    pub dpr: Option<String>,
    pub color_scheme: Option<String>,
    pub font_set_sha256: Option<String>,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Variant {
    Shell {
        goal: String,
        strict: bool,
        flags: Vec<String>,
    },
    Browser {
        name: String,
        parameters: std::collections::BTreeMap<String, String>,
    },
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    pub phase: Phase,
    pub error_type: Option<String>,
    pub assertion: Option<String>,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Artifact {
    pub kind: String,
    pub path: String,
    pub sha256: String,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Shell,
    Headless,
    Headed,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    None,
    Parse,
    Resolution,
    Runtime,
    Fetch,
    HtmlParse,
    ScriptParse,
    ScriptRuntime,
    EventDispatch,
    Navigation,
    Paint,
    Interaction,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    IncorrectResult,
    UnsupportedFeature,
    ExpectedFailure,
    Crash,
    Timeout,
    FixtureFailure,
    Unavailable,
}

/// Validate one complete repetition without running any test cases.
pub fn validate_log(input: &str) -> Result<(), String> {
    let mut records = Vec::new();
    for line in input.lines() {
        if line.trim().is_empty() {
            return Err("empty record".into());
        }
        records.push(serde_json::from_str::<Record>(line).map_err(|e| e.to_string())?);
    }
    let Some(Record::Run {
        schema,
        runner,
        repetition,
        input_sha256,
        ..
    }) = records.first()
    else {
        return Err("first record must be run".into());
    };
    if schema != "echeeweb.compat.run/1"
        || !(1..=3).contains(repetition)
        || !hex(input_sha256, 64)
        || !hex(&runner.artifact_sha256, 64)
        || runner.version.is_empty()
        || runner.source_rev.is_empty()
        || runner.version_probe.is_empty()
    {
        return Err("invalid run header".into());
    }
    if !matches!(records.last(), Some(Record::Summary { .. })) || records.len() < 2 {
        return Err("last record must be summary".into());
    }
    let mut ids = BTreeSet::new();
    for record in &records[1..records.len() - 1] {
        let Record::Case {
            case_id,
            fixture_sha256,
            observation,
            observation_sha256,
            outcome,
            detail,
            artifacts,
            ..
        } = record
        else {
            return Err("expected case record".into());
        };
        if case_id.is_empty() || !ids.insert(case_id) || !hex(fixture_sha256, 64) {
            return Err("invalid or duplicate case".into());
        }
        if observation.is_some() != observation_sha256.is_some()
            || observation_sha256.as_deref().is_some_and(|s| !hex(s, 64))
        {
            return Err("invalid observation digest".into());
        }
        if matches!(outcome, Outcome::FixtureFailure | Outcome::Unavailable)
            && detail.as_deref().is_none_or(str::is_empty)
        {
            return Err("inconclusive outcome requires detail".into());
        }
        for artifact in artifacts {
            if !hex(&artifact.sha256, 64)
                || artifact.path.is_empty()
                || std::path::Path::new(&artifact.path)
                    .components()
                    .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                return Err("invalid artifact".into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn log_rejects_wrong_major_and_order() {
        assert!(validate_log(r#"{"record":"summary","counts":{}}"#).is_err());
        let header = r#"{"record":"run","schema":"echeeweb.compat.run/2","run_id":"x","runner":{"id":"d8","version":"x","source_rev":"x","artifact_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","flags":[],"version_probe":"x","toolchain":null},"mode":"shell","repetition":1,"seed":0,"candidate_rev":"x","dirty":false,"input_sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","command":[],"env":{},"host":{"os":"x","kernel":"x","cpu":"x","arch":"x","libc":"x","display":"none","viewport":null,"dpr":null,"color_scheme":null,"font_set_sha256":null},"started_at":"x","finished_at":"x"}"#;
        let log = format!("{header}\n{{\"record\":\"summary\",\"counts\":{{}}}}");
        assert!(validate_log(&log).is_err());
        assert!(validate_log(&log.replace("run/2", "run/1")).is_ok());
        let valid = log.replace("run/2", "run/1");
        for field in ["version", "source_rev", "version_probe"] {
            assert!(
                validate_log(
                    &valid.replace(&format!("\"{field}\":\"x\""), &format!("\"{field}\":\"\""))
                )
                .is_err(),
                "{field}"
            );
        }
        assert!(validate_log(&valid.replace("\"artifact_sha256\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"", "\"artifact_sha256\":\"bad\"")).is_err());
    }
    #[test]
    fn pins_are_valid_offline() {
        assert!(check().is_ok());
    }
    #[test]
    fn invalid_pins_fail() {
        let pins = include_str!("../compat/pins.toml").replace("\r\n", "\n");
        let chrome_hash =
            "sha256 = \"90a50ae501264dcba9ebacf3986475a8ca4fc42c455d06e431da85bea4cca423\"\n";
        assert!(validate_pins(&pins.replace(chrome_hash, "")).is_ok());
        assert!(validate_pins(&pins.replace(chrome_hash, "sha256 = \"BAD\"\n")).is_err());
        assert!(
            validate_pins(&pins.replace("echeeweb.compat.pins/1", "echeeweb.compat.pins/2"))
                .is_err()
        );
        assert!(
            validate_pins(&pins.replace(
                "54b20bfc52a41ef85f4da963c93fdbbed20502be863ede8b92b2b9f12ffddf66",
                "bad"
            ))
            .is_err()
        );
    }
    #[test]
    fn variants_round_trip_and_reject_unknown() {
        let v = Variant::Browser {
            name: "resize".into(),
            parameters: Default::default(),
        };
        let json = serde_json::to_string(&v).unwrap();
        assert_eq!(serde_json::from_str::<Variant>(&json).unwrap(), v);
        assert!(
            serde_json::from_str::<Variant>(
                r#"{"kind":"browser","name":"x","parameters":{},"extra":1}"#
            )
            .is_err()
        );
        assert!(serde_json::from_str::<Outcome>("\"unavailable\"").is_ok());
    }
}

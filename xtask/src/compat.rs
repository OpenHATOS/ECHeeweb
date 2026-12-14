//! Offline compatibility pin validation and result records.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod graph_tests;
mod observation;

pub const RUN_SCHEMA: &str = "echeeweb.compat.run/2";

/// Schema 1 had no way to distinguish a placeholder zero from a real seed.
#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum Seed {
    Legacy(u64),
    Policy(SeedPolicy),
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum SeedPolicy {
    Configured { value: u64 },
    Uncontrolled {},
}

pub fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn canonical_bytes(mut value: serde_json::Value) -> Result<Vec<u8>, String> {
    value.sort_all_objects();
    serde_json::to_vec(&value).map_err(|e| e.to_string())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Pins {
    schema: String,
    ecmascript: String,
    spec_tag: String,
    test262_untagged: String,
    pub(crate) test262_features: Vec<Feature>,
    pub(crate) runner: Vec<Runner>,
    pub(crate) corpus: Vec<Corpus>,
    pub(crate) d8_build: D8Build,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct D8Build {
    depot_tools_revision: String,
    pub(crate) gn_args: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Feature {
    pub(crate) name: String,
    reason: String,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Runner {
    pub(crate) id: String,
    kind: String,
    role: String,
    pub(crate) version: String,
    source: String,
    pub(crate) revision: String,
    platform: String,
    artifact: String,
    integrity: String,
    sha256: Option<String>,
}
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Corpus {
    pub(crate) id: String,
    repo: String,
    pub(crate) revision: String,
    license: String,
}
fn hex(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn validate_pins(input: &str) -> Result<Pins, String> {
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
        let policy = match r.id.as_str() {
            "chrome" => ("browser", "reference", "local-observation"),
            "firefox" => ("browser", "reference", "mozilla-signed-sums"),
            "spidermonkey" => ("shell", "reference", "mozilla-signed-sums"),
            "d8" => ("shell", "reference", "build-observation"),
            "boa" => ("shell", "candidate", "build-observation"),
            "echeeweb" => ("browser", "candidate", "build-observation"),
            _ => return Err("unknown runner".into()),
        };
        if (r.kind.as_str(), r.role.as_str(), r.integrity.as_str()) != policy {
            return Err(format!(
                "incorrect role, kind or integrity policy for {}",
                r.id
            ));
        }
        if !names.insert(&r.id)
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
    Ok(p)
}

pub const MANIFEST: &str = include_str!("../compat/pins.toml");

pub fn pins() -> Result<Pins, String> {
    validate_pins(MANIFEST)
}
pub fn check() -> Result<(), String> {
    pins().map(|_| ())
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
        seed: Seed,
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
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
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
        seed,
        mode,
        command,
        runner,
        repetition,
        input_sha256,
        ..
    }) = records.first()
    else {
        return Err("first record must be run".into());
    };
    let v2 = match (schema.as_str(), seed) {
        ("echeeweb.compat.run/1", Seed::Legacy(_)) => false,
        (RUN_SCHEMA, Seed::Policy(_)) => true,
        _ => return Err("unsupported run schema or seed policy".into()),
    };
    if v2 && (command.is_empty() || command.iter().any(String::is_empty)) {
        return Err("missing command".into());
    }
    if v2 && matches!(mode, Mode::Shell) {
        if command.first().map(String::as_str) != Some("$BINARY")
            || !command[1..].starts_with(&runner.flags)
        {
            return Err("shell command does not match flags".into());
        }
        if runner.id == "d8" {
            // Only accept the canonical v2 invocation. Other V8 spellings
            // (including split arguments) cannot silently override the seed.
            let operands = &command[1 + runner.flags.len()..];
            if operands != ["$DRIVER", "--", "$TEST", "$PRELUDE"] {
                return Err("invalid d8 operands".into());
            }
            let valid = match seed {
                Seed::Policy(SeedPolicy::Configured { value })
                    if (1..=i32::MAX as u64).contains(value) =>
                {
                    runner.flags == [format!("--random-seed={value}")]
                        || runner.flags == [format!("--random-seed={value}"), "--expose-gc".into()]
                }
                Seed::Policy(SeedPolicy::Uncontrolled {}) => runner.flags.is_empty(),
                _ => false,
            };
            if !valid {
                return Err("d8 seed does not match command".into());
            }
        }
    }
    if !(1..=3).contains(repetition)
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
    let mut totals = BTreeMap::new();
    for record in &records[1..records.len() - 1] {
        let Record::Case {
            case_id,
            fixture_sha256,
            observed_phase,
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
        if v2 {
            let key = serde_json::to_value(outcome).map_err(|e| e.to_string())?;
            *totals
                .entry(key.as_str().ok_or("invalid outcome")?.to_owned())
                .or_insert(0u64) += 1;
            if let Some(graph) = observation {
                observation::validate(graph, observed_phase)?;
                let digest = hash(&canonical_bytes(graph.clone())?);
                if observation_sha256.as_ref() != Some(&digest) {
                    return Err("observation digest mismatch".into());
                }
            }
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
    if v2 && !matches!(records.last(), Some(Record::Summary { counts }) if counts == &totals) {
        return Err("summary counts do not match cases".into());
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
        assert!(
            validate_pins(&pins.replacen("role = \"reference\"", "role = \"candidate\"", 1))
                .is_err()
        );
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
    #[test]
    fn version_two_graph_round_trip_and_tamper_checks() {
        use serde_json::json;
        let graph = json!({
            "root":{"kind":"throw", "phase":"runtime", "error_type":"TypeError",
                    "value":{"kind":"object","id":0}},
            "objects":[{"prototype":{"kind":"null"}, "properties":[
                {"key":{"kind":"string","value":"d800"},"descriptor":{
                    "kind":"data","value":{"kind":"number","value":"-0"},
                    "enumerable":true,"writable":false,"configurable":false}},
                {"key":{"kind":"symbol","id":0},"descriptor":{
                    "kind":"accessor","get":{"kind":"object","id":0},"set":{"kind":"undefined"},
                    "enumerable":false,"configurable":true}}
            ]}],
            "symbols":[{"description":null}]
        });
        let digest = hash(&canonical_bytes(graph.clone()).unwrap());
        let sha = "a".repeat(64);
        let header = json!({
            "record":"run","schema":RUN_SCHEMA,"run_id":"test",
            "runner":{"id":"d8","version":"x","source_rev":"x","artifact_sha256":sha,
                "flags":["--random-seed=1"],"version_probe":"x","toolchain":null},
            "mode":"shell","repetition":1,"seed":{"mode":"configured","value":1},
            "candidate_rev":"x","dirty":false,"input_sha256":sha,
            "command":["$BINARY","--random-seed=1","$DRIVER","--","$TEST","$PRELUDE"],"env":{},
            "host":{"os":"x","kernel":"x","cpu":"x","arch":"x","libc":"x","display":"none"},
            "started_at":"x","finished_at":"x"
        });
        let case = json!({
            "record":"case","case_id":"test262/example.js#strict","fixture_sha256":sha,
            "variant":{"kind":"shell","goal":"script","strict":true,"flags":[]},
            "expected":{"phase":"runtime","error_type":"TypeError","assertion":null},
            "features":[],"outcome":"pass","observed_phase":"runtime","detail":null,
            "duration_ms":2,"observation":graph,"observation_sha256":digest,"trace":[],"artifacts":[]
        });
        let summary = json!({"record":"summary","counts":{"pass":1}});
        let log = format!("{header}\n{case}\n{summary}");
        validate_log(&log).unwrap();
        let record: Record = serde_json::from_value(case.clone()).unwrap();
        assert_eq!(serde_json::to_value(record).unwrap(), case);
        assert!(validate_log(&log.replace(&digest, &sha)).is_err());
        assert!(validate_log(&log.replace("d800", "d801")).is_err());
        assert!(validate_log(&log.replace("run/2", "run/3")).is_err());
        assert!(validate_log(&log.replace("run/2", "run/1")).is_err());
        assert!(validate_log(&log.replace("configured", "uncontrolled")).is_err());
        assert!(validate_log(&log.replace("--random-seed=1", "--random-seed=9")).is_err());
        let mut altered = header.clone();
        altered["runner"]["flags"] = json!(["--random-seed", "7"]);
        altered["command"] = json!([
            "$BINARY",
            "--random-seed",
            "7",
            "$DRIVER",
            "--",
            "$TEST",
            "$PRELUDE"
        ]);
        altered["seed"] = json!({"mode":"uncontrolled"});
        assert!(validate_log(&format!("{altered}\n{case}\n{summary}")).is_err());
        altered["runner"]["flags"] = json!([]);
        altered["command"] = json!(["$BINARY", "$DRIVER", "--", "$TEST", "$PRELUDE"]);
        validate_log(&format!("{altered}\n{case}\n{summary}")).unwrap();
        altered["command"] = json!([
            "$BINARY",
            "$DRIVER",
            "--",
            "--random-seed=7",
            "$TEST",
            "$PRELUDE"
        ]);
        altered["seed"] = json!({"mode":"configured","value":7});
        assert!(validate_log(&format!("{altered}\n{case}\n{summary}")).is_err());

        assert!(
            validate_log(&log.replace(
                "\"observed_phase\":\"runtime\"",
                "\"observed_phase\":\"parse\""
            ))
            .is_err()
        );
    }
}

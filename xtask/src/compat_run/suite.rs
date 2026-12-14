//! Reviewed external scripts are read from an offline cache. Keep their exact
//! source and notices in the run directory, outside the shipped workspace.
use super::{Case, Mode, err, hash, json, retain};
use serde::Deserialize;
use std::{fs, path::Path};

pub(super) const MANIFEST: &str = include_str!("../../compat/shell.toml");

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Suite {
    pub test262: Vec<String>,
    regression: Vec<Regression>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Regression {
    runner: String,
    path: String,
    sha256: String,
    feature: String,
    assertion: String,
    license: String,
    notice: Option<String>,
    notice_sha256: Option<String>,
    prelude: String,
}

fn verified(cache: &Path, path: &str, expected: &str) -> Result<Vec<u8>, String> {
    let file = Path::new(path)
        .file_name()
        .ok_or("invalid regression path")?;
    let bytes = fs::read(cache.join(file)).map_err(|e| format!("{path}: {e}"))?;
    if hash(&bytes) != expected {
        return Err(format!("SHA-256 mismatch for {path}"));
    }
    Ok(bytes)
}

impl Suite {
    pub fn load() -> Result<Self, String> {
        toml::from_str(MANIFEST).map_err(err)
    }
    pub fn cases(
        &self,
        cache: &Path,
        out: &Path,
        notices: &mut String,
    ) -> Result<Vec<Case>, String> {
        let mut cases = vec![];
        for r in &self.regression {
            let bytes = verified(cache, &r.path, &r.sha256)?;
            let source_hash = retain(out, &bytes)?;
            let prelude_hash = retain(out, r.prelude.as_bytes())?;
            let mut composition = vec![
                json!(["harness", "assertions", prelude_hash]),
                json!(["test", r.path, source_hash]),
            ];
            notices.push_str(&format!(
                "\n{} ({} in pins.toml), {}. Source: inputs/{}.\n",
                r.path, r.runner, r.license, r.sha256
            ));
            match (&r.notice, &r.notice_sha256) {
                (Some(path), Some(expected)) => {
                    let license = verified(cache, path, expected)?;
                    composition.push(json!(["license", path, retain(out, &license)?]));
                    notices.push_str(&format!("License: inputs/{expected} ({path}).\n"));
                }
                (None, None) => (),
                _ => return Err("incomplete regression license".into()),
            }
            composition.push(json!(["assertion", r.assertion]));
            cases.push(Case {
                id: format!("{}/{}#sloppy", r.runner, r.path),
                mode: Mode::default(),
                strict: false,
                flags: vec![],
                features: vec![r.feature.clone()],
                source: String::from_utf8(bytes).map_err(err)?,
                prelude: r.prelude.clone(),
                negative: None,
                failure: None,
                fixture: retain(out, &serde_json::to_vec(&composition).map_err(err)?)?,
            });
        }
        let source = include_str!("../../compat/harness/roots.js");
        let composition = json!([["test", "roots.js", retain(out, source.as_bytes())?]]);
        cases.push(Case {
            id: "echeeweb/roots.js#sloppy".into(),
            mode: Mode {
                asynchronous: true,
                ..Mode::default()
            },
            strict: false,
            flags: vec!["async".into()],
            features: vec!["gc".into(), "Promise".into()],
            source: source.into(),
            prelude: String::new(),
            negative: None,
            failure: None,
            fixture: retain(out, &serde_json::to_vec(&composition).map_err(err)?)?,
        });
        Ok(cases)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suite_requires_verified_sources_and_notices() {
        let suite = Suite::load().unwrap();
        assert!(!suite.test262.is_empty());
        for runner in ["spidermonkey", "d8"] {
            let case = suite
                .regression
                .iter()
                .find(|r| r.runner == runner)
                .unwrap();
            assert_eq!(case.sha256.len(), 64);
            assert!(case.notice.is_some() || case.license.contains("embedded"));
        }
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("compat");
        assert_eq!(
            verified(&dir, "shell.toml", &hash(MANIFEST.as_bytes())).unwrap(),
            MANIFEST.as_bytes()
        );
        assert!(
            verified(&dir, "shell.toml", "wrong")
                .unwrap_err()
                .contains("mismatch")
        );
    }
}

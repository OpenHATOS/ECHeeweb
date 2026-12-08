//! The native-code register: `native-exceptions.toml`, the source of truth
//! for native (non-Rust) code in ECHeeweb.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

use semver::VersionReq;
use serde::Deserialize;

use crate::model::{Graph, Signal};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Register {
    pub schema: u32,
    #[serde(default)]
    pub exception: Vec<Exception>,
    #[serde(default, rename = "not-native")]
    pub not_native: Vec<NotNative>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
// `replacement` and `added` are kept for reviewers and are not shown on the page.
#[allow(dead_code)]
pub struct Exception {
    pub id: String,
    #[serde(rename = "crate")]
    pub krate: String,
    pub versions: VersionReq,
    pub kind: Kind,
    pub platforms: Vec<String>,
    pub reason: String,
    #[serde(default)]
    pub issue: Option<String>,
    pub replacement: String,
    pub added: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    CSource,
    Asm,
    SystemLib,
    PlatformApi,
    Ffi,
    Subprocess,
    Tooling,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotNative {
    #[serde(rename = "crate")]
    pub krate: String,
    pub reason: String,
}

/// A problem found in the register itself. Used by `validate`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    BadSchema {
        found: u32,
    },
    BadId {
        id: String,
    },
    DuplicateId {
        id: String,
    },
    MissingIssue {
        id: String,
    },
    Unlisted {
        krate: String,
        version: String,
        target: String,
        graph: Graph,
        signals: Vec<Signal>,
    },
    Stale {
        id: String,
    },
    UnsafeNotForbidden {
        krate: String,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::BadSchema { found } => {
                write!(f, "register schema must be 1, found {found}")
            }
            Problem::BadId { id } => write!(f, "exception id {id:?} must match NX-NNNN"),
            Problem::DuplicateId { id } => write!(f, "exception id {id} is used more than once"),
            Problem::MissingIssue { id } => {
                write!(
                    f,
                    "{id} has no issue URL (required unless kind is platform-api or tooling)"
                )
            }
            Problem::Unlisted {
                krate,
                version,
                target,
                graph,
                signals,
            } => {
                let why: Vec<String> = signals.iter().map(ToString::to_string).collect();
                write!(
                    f,
                    "unlisted native code: {krate} {version} in the {graph} graph for {target} ({})",
                    why.join(", ")
                )
            }
            Problem::Stale { id } => write!(f, "{id} matches no package in any target (stale)"),
            Problem::UnsafeNotForbidden { krate } => write!(
                f,
                "shipped crate {krate} does not inherit workspace lints (unsafe_code = forbid) and has no self: entry"
            ),
        }
    }
}

/// Why the register file could not be read or parsed.
#[derive(Debug)]
pub enum RegisterError {
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
}

impl fmt::Display for RegisterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegisterError::Read { path, source } => {
                write!(f, "cannot read register {}: {source}", path.display())
            }
            RegisterError::Parse { path, source } => {
                write!(f, "invalid register {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for RegisterError {}

/// Read and parse the register at `path`.
pub fn load(path: &Path) -> Result<Register, RegisterError> {
    let text = std::fs::read_to_string(path).map_err(|source| RegisterError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    parse(&text, path)
}

/// Parse register text. `path` is used only in error messages.
pub fn parse(text: &str, path: &Path) -> Result<Register, RegisterError> {
    toml::from_str(text).map_err(|source| RegisterError::Parse {
        path: path.to_path_buf(),
        source,
    })
}

fn is_valid_id(id: &str) -> bool {
    id.strip_prefix("NX-")
        .is_some_and(|digits| digits.len() == 4 && digits.bytes().all(|b| b.is_ascii_digit()))
}

impl Register {
    /// Check the register's own rules. It does not look at the dependency tree.
    pub fn validate(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        if self.schema != 1 {
            out.push(Problem::BadSchema { found: self.schema });
        }
        let mut seen = BTreeSet::new();
        for e in &self.exception {
            if !is_valid_id(&e.id) {
                out.push(Problem::BadId { id: e.id.clone() });
            }
            if !seen.insert(e.id.as_str()) {
                out.push(Problem::DuplicateId { id: e.id.clone() });
            }
            let needs_issue = !matches!(e.kind, Kind::PlatformApi | Kind::Tooling);
            if needs_issue && e.issue.is_none() {
                out.push(Problem::MissingIssue { id: e.id.clone() });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_ok(text: &str) -> Register {
        parse(text, Path::new("native-exceptions.toml")).expect("valid register")
    }

    #[test]
    fn loads_empty_register() {
        let reg = parse_ok("schema = 1");
        assert!(reg.exception.is_empty());
        assert!(reg.validate().is_empty());
    }

    #[test]
    fn rejects_unknown_kind() {
        let text = r#"
schema = 1
[[exception]]
id = "NX-0001"
crate = "ring"
versions = "*"
kind = "magic"
platforms = ["all"]
reason = "r"
replacement = "none known"
added = "2026-12-08"
"#;
        let err = parse(text, Path::new("native-exceptions.toml")).unwrap_err();
        assert!(err.to_string().contains("native-exceptions.toml"), "{err}");
    }

    #[test]
    fn rejects_unknown_field() {
        let err = parse(
            "schema = 1\ncolour = 1\n",
            Path::new("native-exceptions.toml"),
        );
        assert!(err.is_err());
    }

    const ENTRY_NO_ISSUE: &str = r#"
schema = 1
[[exception]]
id = "NX-0001"
crate = "foo-sys"
versions = "*"
kind = "c-source"
platforms = ["all"]
reason = "r"
replacement = "none known"
added = "2026-12-08"
"#;

    #[test]
    fn missing_issue_reported() {
        let problems = parse_ok(ENTRY_NO_ISSUE).validate();
        assert!(
            problems.contains(&Problem::MissingIssue {
                id: "NX-0001".into()
            }),
            "{problems:?}"
        );
    }

    #[test]
    fn platform_api_needs_no_issue() {
        let text = ENTRY_NO_ISSUE.replace("c-source", "platform-api");
        assert!(parse_ok(&text).validate().is_empty());
    }

    #[test]
    fn duplicate_id_reported() {
        let text = format!(
            "{ENTRY_NO_ISSUE}\n[[exception]]\nid = \"NX-0001\"\ncrate = \"bar-sys\"\nversions = \"*\"\nkind = \"platform-api\"\nplatforms = [\"all\"]\nreason = \"r\"\nreplacement = \"none known\"\nadded = \"2026-12-08\"\n"
        );
        let problems = parse_ok(&text).validate();
        assert!(
            problems
                .iter()
                .any(|p| matches!(p, Problem::DuplicateId { .. })),
            "{problems:?}"
        );
    }

    #[test]
    fn bad_id_reported() {
        let text = ENTRY_NO_ISSUE.replace("NX-0001", "NX-1");
        let problems = parse_ok(&text).validate();
        assert!(
            problems.iter().any(|p| matches!(p, Problem::BadId { .. })),
            "{problems:?}"
        );
    }
}

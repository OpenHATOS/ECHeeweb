//! `cargo xtask crate-rules`: the crate structure and dependency rules of
//! RFC-0001 (headless engine architecture), section 6.2.

use std::collections::BTreeMap;
use std::fmt;

use cargo_metadata::{DependencyKind, Metadata};

/// Workspace packages that are tooling rather than browser crates.
pub fn is_tooling(name: &str) -> bool {
    matches!(name, "xtask" | "compat-boa-shell")
}

/// The crates that RFC-0001-R1 requires in the workspace.
pub const REQUIRED: &[&str] = &[
    "echeeweb",
    "echeeweb-engine",
    "echeeweb-js",
    "echeeweb-net",
    "echeeweb-paint",
    "echeeweb-fonts",
    "echeeweb-bidi",
    "echeeweb-mcp",
];

/// The ECHeeweb crates that each crate may depend on. A crate that is not in
/// this table may not depend on another ECHeeweb crate.
const ALLOWED_INTERNAL: &[(&str, &[&str])] = &[
    (
        "echeeweb",
        &[
            "echeeweb-engine",
            "echeeweb-bidi",
            "echeeweb-mcp",
            "echeeweb-net",
            "echeeweb-paint",
            "echeeweb-fonts",
        ],
    ),
    (
        "echeeweb-engine",
        &[
            "echeeweb-js",
            "echeeweb-net",
            "echeeweb-paint",
            "echeeweb-fonts",
        ],
    ),
    ("echeeweb-bidi", &["echeeweb-engine"]),
    ("echeeweb-mcp", &["echeeweb-engine"]),
];

/// Third-party crate families that only one ECHeeweb crate may use directly.
/// ECHeeweb's Boa forks belong to the same family as the upstream packages.
const OWNED_FAMILIES: &[(&str, &str, &str)] = &[
    ("blitz-", "echeeweb-engine", "RFC-0001-R2, ADR-0007"),
    (
        "echeeweb-blitz-",
        "echeeweb-engine",
        "RFC-0001-R2, ADR-0007, ADR-0010",
    ),
    ("boa_", "echeeweb-js", "RFC-0001-R4, ADR-0009"),
    ("echeeweb_engine", "echeeweb-js", "RFC-0001-R4, ADR-0009"),
    ("echeeweb_parser", "echeeweb-js", "RFC-0001-R4, ADR-0009"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// A crate that RFC-0001-R1 requires is not a workspace member.
    Missing { krate: String },
    /// A crate depends on an ECHeeweb crate that the rules do not allow.
    Internal { from: String, to: String },
    /// A crate uses a third-party crate that belongs to another ECHeeweb crate.
    Owned {
        from: String,
        to: String,
        owner: String,
        rule: String,
    },
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Missing { krate } => {
                write!(f, "crate {krate} is not in the workspace (RFC-0001-R1)")
            }
            Problem::Internal { from, to } => {
                write!(f, "{from} must not depend on {to} (RFC-0001, section 6.2)")
            }
            Problem::Owned {
                from,
                to,
                owner,
                rule,
            } => {
                write!(
                    f,
                    "{from} must not depend on {to}: only {owner} may ({rule})"
                )
            }
        }
    }
}

/// Check the rules. `members` maps each workspace member to the names of its
/// direct normal and build dependencies. Dev-dependencies are not checked,
/// because tests may use any crate.
pub fn check(members: &BTreeMap<String, Vec<String>>) -> Vec<Problem> {
    let mut problems: Vec<Problem> = REQUIRED
        .iter()
        .filter(|r| !members.contains_key(**r))
        .map(|r| Problem::Missing {
            krate: (*r).to_string(),
        })
        .collect();

    for (from, deps) in members {
        let allowed: &[&str] = ALLOWED_INTERNAL
            .iter()
            .find(|(k, _)| k == from)
            .map(|(_, v)| *v)
            .unwrap_or(&[]);
        for to in deps {
            if REQUIRED.contains(&to.as_str()) && !allowed.contains(&to.as_str()) {
                problems.push(Problem::Internal {
                    from: from.clone(),
                    to: to.clone(),
                });
            }
            for (prefix, owner, rule) in OWNED_FAMILIES {
                if to.starts_with(prefix) && from != owner {
                    problems.push(Problem::Owned {
                        from: from.clone(),
                        to: to.clone(),
                        owner: (*owner).to_string(),
                        rule: (*rule).to_string(),
                    });
                }
            }
        }
    }
    problems
}

/// The direct normal and build dependencies of each workspace member, except
/// the explicitly named tooling packages.
pub fn members(meta: &Metadata) -> BTreeMap<String, Vec<String>> {
    meta.workspace_members
        .iter()
        .filter_map(|id| meta.packages.iter().find(|p| &p.id == id))
        .filter(|p| !is_tooling(p.name.as_str()))
        .map(|p| {
            let deps = p
                .dependencies
                .iter()
                .filter(|d| d.kind != DependencyKind::Development)
                .map(|d| d.name.clone())
                .collect();
            (p.name.to_string(), deps)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(entries: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
        let mut m: BTreeMap<String, Vec<String>> = REQUIRED
            .iter()
            .map(|r| ((*r).to_string(), vec![]))
            .collect();
        for (k, deps) in entries {
            m.insert(
                (*k).to_string(),
                deps.iter().map(|d| (*d).to_string()).collect(),
            );
        }
        m
    }

    #[test]
    fn rfc_layout_passes() {
        let m = ws(&[
            (
                "echeeweb",
                &["echeeweb-engine", "echeeweb-bidi", "echeeweb-mcp", "clap"],
            ),
            (
                "echeeweb-engine",
                &[
                    "echeeweb-js",
                    "echeeweb-net",
                    "echeeweb-paint",
                    "echeeweb-fonts",
                    "blitz-dom",
                ],
            ),
            ("echeeweb-js", &["boa_engine", "boa_gc"]),
            ("echeeweb-bidi", &["echeeweb-engine", "serde_json"]),
            ("echeeweb-mcp", &["echeeweb-engine"]),
        ]);
        assert_eq!(check(&m), vec![]);
    }

    #[test]
    fn tooling_exclusion_is_narrow() {
        assert!(is_tooling("xtask"));
        assert!(is_tooling("compat-boa-shell"));
        assert!(!is_tooling("compat-boa-shell-other"));
        assert!(!is_tooling("echeeweb-js"));
    }

    #[test]
    fn missing_crate_is_reported() {
        let mut m = ws(&[]);
        m.remove("echeeweb-fonts");
        assert_eq!(
            check(&m),
            vec![Problem::Missing {
                krate: "echeeweb-fonts".into()
            }]
        );
    }

    #[test]
    fn js_must_not_depend_on_engine() {
        let m = ws(&[("echeeweb-js", &["echeeweb-engine"])]);
        assert_eq!(
            check(&m),
            vec![Problem::Internal {
                from: "echeeweb-js".into(),
                to: "echeeweb-engine".into()
            }]
        );
    }

    #[test]
    fn bidi_and_mcp_use_only_the_engine() {
        let m = ws(&[("echeeweb-bidi", &["echeeweb-mcp", "echeeweb-net"])]);
        assert_eq!(check(&m).len(), 2);
    }

    #[test]
    fn blitz_only_in_engine() {
        let m = ws(&[("echeeweb-paint", &["blitz-paint"])]);
        assert!(
            matches!(&check(&m)[..], [Problem::Owned { owner, .. }] if owner == "echeeweb-engine")
        );
    }

    #[test]
    fn boa_forks_only_in_js() {
        for package in ["echeeweb_engine", "echeeweb_parser"] {
            assert!(check(&ws(&[("echeeweb-js", &[package])])).is_empty());
            let m = ws(&[("echeeweb-net", &[package])]);
            assert!(matches!(&check(&m)[..], [Problem::Owned { from, to, .. }]
                    if from == "echeeweb-net" && to == package));
        }
    }

    #[test]
    fn boa_only_in_js() {
        let m = ws(&[("echeeweb-engine", &["boa_engine"])]);
        assert!(matches!(&check(&m)[..], [Problem::Owned { owner, .. }] if owner == "echeeweb-js"));
    }
}

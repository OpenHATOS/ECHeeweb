//! `cargo xtask native-check`: compare the register with the dependency graph
//! of each supported target. See the wiki page ADR-0002 and plan section 7.2.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use cargo_metadata::{DependencyKind, Metadata, Package, PackageId};

use crate::model::{Graph, Signal};
use crate::register::{Kind, Problem, Register};

/// The target triples that the shipped binaries support.
pub const SUPPORTED_TARGETS: &[&str] = &[
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-pc-windows-msvc",
    "aarch64-pc-windows-msvc",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
];

/// Build-dependencies that show that a package builds native code.
const NATIVE_BUILD_DEPS: &[&str] = &[
    "cc",
    "cmake",
    "bindgen",
    "pkg-config",
    "vcpkg",
    "system-deps",
    "autotools",
];

/// The native-build signals of one package.
pub fn signals(pkg: &Package) -> Vec<Signal> {
    let mut out = Vec::new();
    if let Some(links) = &pkg.links {
        out.push(Signal::LinksKey(links.clone()));
    }
    for dep in &pkg.dependencies {
        if dep.kind == DependencyKind::Build && NATIVE_BUILD_DEPS.contains(&dep.name.as_str()) {
            out.push(Signal::NativeBuildDep(dep.name.clone()));
        }
    }
    if pkg.name.ends_with("-sys") {
        out.push(Signal::SysName);
    }
    out
}

/// True when `dep_name` is an active dependency of `pkg` given `active_features`.
///
/// `cargo metadata` includes weak-optional dependency edges (`dep?/feat`) in
/// `resolve.nodes[].deps` even when the optional dependency is never activated
/// and never compiled. For non-optional dependencies this always returns `true`.
/// For optional dependencies it returns `true` only when an active feature
/// explicitly activates the dependency (`dep:<name>`, `<name>`, or `<name>/<f>`
/// without `?`).
fn is_dep_active(
    pkg: &Package,
    active_features: &[cargo_metadata::FeatureName],
    dep_name: &str,
) -> bool {
    let mut saw_any = false;
    let mut all_optional = true;
    let mut keys = Vec::new();
    for d in &pkg.dependencies {
        if d.kind != DependencyKind::Normal {
            continue;
        }
        let key = d.rename.as_deref().unwrap_or(d.name.as_str());
        if d.name == dep_name || key == dep_name {
            saw_any = true;
            if !d.optional {
                all_optional = false;
            }
            keys.push(key);
        }
    }
    if !saw_any || !all_optional {
        return true;
    }
    for feat in active_features {
        let feat_str = feat.as_str();
        if keys.contains(&feat_str) {
            return true;
        }
        if let Some(enables) = pkg.features.get(feat_str) {
            for item in enables {
                for key in &keys {
                    if item == key
                        || item.strip_prefix("dep:") == Some(*key)
                        || item
                            .strip_prefix(key)
                            .is_some_and(|rest| rest.starts_with('/'))
                    {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Split the resolved packages into the shipped graph and the tooling graph.
/// The shipped graph is every package reachable from `shipped_roots` (package
/// names) through active normal (runtime) dependency edges. The tooling graph
/// is every other package reachable from any workspace member through active
/// edges (build/dev dependencies and non-shipped workspace members such as
/// `xtask`). Inactive weak-optional packages present only in `Cargo.lock` are
/// in neither graph.
pub fn graphs(
    meta: &Metadata,
    shipped_roots: &[&str],
) -> (BTreeSet<PackageId>, BTreeSet<PackageId>) {
    let Some(resolve) = &meta.resolve else {
        return (BTreeSet::new(), BTreeSet::new());
    };
    let pkgs: HashMap<&PackageId, &Package> = meta.packages.iter().map(|p| (&p.id, p)).collect();
    let nodes: HashMap<&PackageId, _> = resolve.nodes.iter().map(|n| (&n.id, n)).collect();

    let mut stack: Vec<&PackageId> = meta
        .workspace_members
        .iter()
        .filter(|id| {
            pkgs.get(id)
                .is_some_and(|p| shipped_roots.contains(&p.name.as_str()))
        })
        .collect();
    let mut shipped = BTreeSet::new();
    while let Some(id) = stack.pop() {
        if shipped.contains(id) {
            continue;
        }
        shipped.insert(id.clone());
        if let Some(node) = nodes.get(id) {
            let parent_pkg = pkgs.get(id).copied();
            for dep in &node.deps {
                let is_normal = dep
                    .dep_kinds
                    .iter()
                    .any(|k| k.kind == DependencyKind::Normal);
                if !is_normal {
                    continue;
                }
                let dep_name = pkgs
                    .get(&dep.pkg)
                    .map(|p| p.name.as_str())
                    .unwrap_or(dep.name.as_str());
                let active = parent_pkg.is_none_or(|p| is_dep_active(p, &node.features, dep_name));
                if active {
                    stack.push(&dep.pkg);
                }
            }
        }
    }

    // Walk all active edges (normal, build, dev) from all workspace members to
    // determine the reachable tooling graph, excluding inactive weak-optional
    // nodes that cargo metadata emits when a crate appears only in Cargo.lock.
    let mut all_reachable = BTreeSet::new();
    let mut reach_stack: Vec<&PackageId> = meta.workspace_members.iter().collect();
    while let Some(id) = reach_stack.pop() {
        if !all_reachable.insert(id.clone()) {
            continue;
        }
        if let Some(node) = nodes.get(id) {
            let parent_pkg = pkgs.get(id).copied();
            for dep in &node.deps {
                let dep_name = pkgs
                    .get(&dep.pkg)
                    .map(|p| p.name.as_str())
                    .unwrap_or(dep.name.as_str());
                let active = parent_pkg.is_none_or(|p| is_dep_active(p, &node.features, dep_name));
                if active {
                    reach_stack.push(&dep.pkg);
                }
            }
        }
    }
    let tooling = all_reachable.difference(&shipped).cloned().collect();
    (shipped, tooling)
}

/// The crate name of a register entry. `self:<name>` entries cover our own crates.
fn entry_name(krate: &str) -> &str {
    krate.strip_prefix("self:").unwrap_or(krate)
}

/// Compare the register with every target. Returns the unlisted native
/// packages and the stale exception entries.
pub fn check(
    per_target: &[(&str, Metadata)],
    reg: &Register,
    shipped_roots: &[&str],
) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut used = vec![false; reg.exception.len()];

    for (target, meta) in per_target {
        let Some(resolve) = &meta.resolve else {
            continue;
        };
        let (shipped, tooling) = graphs(meta, shipped_roots);
        let by_id: HashMap<&PackageId, &Package> =
            meta.packages.iter().map(|p| (&p.id, p)).collect();

        for node in &resolve.nodes {
            let graph = if shipped.contains(&node.id) {
                Graph::Shipped
            } else if tooling.contains(&node.id) {
                Graph::Tooling
            } else {
                continue;
            };
            let Some(pkg) = by_id.get(&node.id) else {
                continue;
            };
            let name: &str = pkg.name.as_str();

            for (i, e) in reg.exception.iter().enumerate() {
                if entry_name(&e.krate) == name && e.versions.matches(&pkg.version) {
                    used[i] = true;
                }
            }

            let sigs = signals(pkg);
            if sigs.is_empty() {
                continue;
            }
            let matches_pkg = |e: &&crate::register::Exception| {
                e.krate == name && e.versions.matches(&pkg.version)
            };
            let listed = match graph {
                // Shipped code needs a real exception. A tooling entry is not enough.
                Graph::Shipped => reg
                    .exception
                    .iter()
                    .filter(matches_pkg)
                    .any(|e| e.kind != Kind::Tooling),
                Graph::Tooling => reg
                    .exception
                    .iter()
                    .filter(matches_pkg)
                    .any(|e| e.kind == Kind::Tooling),
            } || reg.not_native.iter().any(|n| n.krate == name);

            if !listed {
                problems.push(Problem::Unlisted {
                    krate: name.to_string(),
                    version: pkg.version.to_string(),
                    target: target.to_string(),
                    graph,
                    signals: sigs,
                });
            }
        }
    }

    for (i, e) in reg.exception.iter().enumerate() {
        if !used[i] {
            problems.push(Problem::Stale { id: e.id.clone() });
        }
    }
    problems
}

/// True when the manifest sets `[lints] workspace = true`, so that the crate
/// inherits `unsafe_code = "forbid"`.
pub fn inherits_workspace_lints(manifest: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(manifest) else {
        return false;
    };
    let Ok(table) = text.parse::<toml::Table>() else {
        return false;
    };
    table
        .get("lints")
        .and_then(|l| l.get("workspace"))
        .and_then(toml::Value::as_bool)
        == Some(true)
}

/// Shipped workspace members must inherit the workspace lints, or have a
/// `self:<name>` entry in the register.
pub fn unsafe_problems(meta: &Metadata, reg: &Register, shipped_roots: &[&str]) -> Vec<Problem> {
    meta.workspace_members
        .iter()
        .filter_map(|id| meta.packages.iter().find(|p| &p.id == id))
        .filter(|p| shipped_roots.contains(&p.name.as_str()))
        .filter(|p| {
            let self_entry = format!("self:{}", p.name);
            !reg.exception.iter().any(|e| e.krate == self_entry)
        })
        .filter(|p| !inherits_workspace_lints(p.manifest_path.as_std_path()))
        .map(|p| Problem::UnsafeNotForbidden {
            krate: p.name.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::register::parse;
    use serde_json::{Value, json};

    /// A package for a test fixture: name, version, `links` key and dependencies
    /// as (package name, "normal" | "build" | "dev").
    struct P {
        name: &'static str,
        version: &'static str,
        links: Option<&'static str>,
        deps: Vec<(&'static str, &'static str)>,
    }

    fn p(name: &'static str, deps: Vec<(&'static str, &'static str)>) -> P {
        P {
            name,
            version: "1.0.0",
            links: None,
            deps,
        }
    }

    fn id_of(pkgs: &[P], name: &str) -> String {
        let pkg = pkgs
            .iter()
            .find(|p| p.name == name)
            .expect("fixture package");
        format!(
            "{} {} (path+file:///ws/{})",
            pkg.name, pkg.version, pkg.name
        )
    }

    fn kind_json(kind: &str) -> Value {
        match kind {
            "normal" => Value::Null,
            other => json!(other),
        }
    }

    /// Build a `cargo metadata` document for a fixture and deserialize it.
    fn meta(members: &[&str], pkgs: &[P]) -> Metadata {
        let packages: Vec<Value> = pkgs
            .iter()
            .map(|pkg| {
                let deps: Vec<Value> = pkg
                    .deps
                    .iter()
                    .map(|(dn, kind)| {
                        json!({
                            "name": dn, "source": null, "req": "*", "kind": kind_json(kind),
                            "optional": false, "uses_default_features": true, "features": [],
                            "target": null, "rename": null, "registry": null, "path": null
                        })
                    })
                    .collect();
                json!({
                    "name": pkg.name, "version": pkg.version, "id": id_of(pkgs, pkg.name),
                    "source": null, "dependencies": deps, "targets": [], "features": {},
                    "manifest_path": format!("/ws/{}/Cargo.toml", pkg.name),
                    "authors": [], "categories": [], "keywords": [], "edition": "2024",
                    "links": pkg.links, "publish": null, "license": null
                })
            })
            .collect();
        let nodes: Vec<Value> = pkgs
            .iter()
            .map(|pkg| {
                let deps: Vec<Value> = pkg
                    .deps
                    .iter()
                    .map(|(dn, kind)| {
                        json!({
                            "name": dn, "pkg": id_of(pkgs, dn),
                            "dep_kinds": [{ "kind": kind_json(kind), "target": null }]
                        })
                    })
                    .collect();
                let dependencies: Vec<String> =
                    pkg.deps.iter().map(|(dn, _)| id_of(pkgs, dn)).collect();
                json!({ "id": id_of(pkgs, pkg.name), "deps": deps, "dependencies": dependencies, "features": [] })
            })
            .collect();
        let members: Vec<String> = members.iter().map(|m| id_of(pkgs, m)).collect();
        let doc = json!({
            "packages": packages,
            "workspace_members": members,
            "resolve": { "nodes": nodes, "root": null },
            "workspace_root": "/ws",
            "target_directory": "/ws/target",
            "version": 1
        });
        serde_json::from_value(doc).expect("fixture is valid cargo metadata")
    }

    fn reg(entries: &str) -> Register {
        parse(&format!("schema = 1\n{entries}"), Path::new("test.toml")).expect("test register")
    }

    fn exc(id: &str, krate: &str, versions: &str, kind: &str, issue: bool) -> String {
        let issue_line = if issue {
            "issue = \"https://github.com/OpenHATOS/ECHeeweb/issues/1\"\n"
        } else {
            ""
        };
        format!(
            "[[exception]]\nid = \"{id}\"\ncrate = \"{krate}\"\nversions = \"{versions}\"\nkind = \"{kind}\"\nplatforms = [\"all\"]\nreason = \"r\"\n{issue_line}replacement = \"none known\"\nadded = \"2026-12-08\"\n"
        )
    }

    const LINUX: &str = "x86_64-unknown-linux-gnu";
    const WINDOWS: &str = "x86_64-pc-windows-msvc";

    fn unlisted(problems: &[Problem]) -> Vec<&Problem> {
        problems
            .iter()
            .filter(|p| matches!(p, Problem::Unlisted { .. }))
            .collect()
    }

    #[test]
    fn links_key_is_signal() {
        let mut pkg = p("libfoo", vec![]);
        pkg.links = Some("foo");
        let m = meta(&["libfoo"], &[pkg]);
        assert!(signals(&m.packages[0]).contains(&Signal::LinksKey("foo".into())));
    }

    #[test]
    fn cc_build_dep_is_signal() {
        let m = meta(&["x"], &[p("x", vec![("cc", "build")]), p("cc", vec![])]);
        let pkg = m.packages.iter().find(|p| p.name == "x").unwrap();
        assert!(signals(pkg).contains(&Signal::NativeBuildDep("cc".into())));
    }

    #[test]
    fn sys_suffix_is_signal() {
        let m = meta(&["foo-sys"], &[p("foo-sys", vec![])]);
        assert!(signals(&m.packages[0]).contains(&Signal::SysName));
    }

    #[test]
    fn unlisted_shipped_native_fails() {
        let pkgs = [
            p("echeeweb", vec![("foo-sys", "normal")]),
            p("foo-sys", vec![]),
        ];
        let problems = check(
            &[(LINUX, meta(&["echeeweb"], &pkgs))],
            &reg(""),
            &["echeeweb"],
        );
        assert!(
            problems.iter().any(|p| matches!(p,
            Problem::Unlisted { krate, graph: Graph::Shipped, .. } if krate == "foo-sys")),
            "{problems:?}"
        );
    }

    #[test]
    fn shipped_crate_with_cc_build_dep_flagged() {
        let pkgs = [p("echeeweb", vec![("cc", "build")]), p("cc", vec![])];
        let problems = check(
            &[(LINUX, meta(&["echeeweb"], &pkgs))],
            &reg(""),
            &["echeeweb"],
        );
        assert!(
            problems.iter().any(|p| matches!(p,
            Problem::Unlisted { krate, graph: Graph::Shipped, .. } if krate == "echeeweb")),
            "{problems:?}"
        );
    }

    #[test]
    fn native_only_on_windows_target_caught() {
        let linux = [p("echeeweb", vec![])];
        let windows = [
            p("echeeweb", vec![("win-sys", "normal")]),
            p("win-sys", vec![]),
        ];
        let per_target = [
            (LINUX, meta(&["echeeweb"], &linux)),
            (WINDOWS, meta(&["echeeweb"], &windows)),
        ];
        let problems = check(&per_target, &reg(""), &["echeeweb"]);
        let found = unlisted(&problems);
        assert_eq!(found.len(), 1, "{problems:?}");
        assert!(matches!(found[0], Problem::Unlisted { target, .. } if target == WINDOWS));
    }

    #[test]
    fn tooling_entry_not_enough_for_shipped() {
        let pkgs = [
            p("echeeweb", vec![("foo-sys", "normal")]),
            p("foo-sys", vec![]),
        ];
        let r = reg(&exc("NX-0001", "foo-sys", "*", "tooling", false));
        let problems = check(&[(LINUX, meta(&["echeeweb"], &pkgs))], &r, &["echeeweb"]);
        assert_eq!(unlisted(&problems).len(), 1, "{problems:?}");
    }

    #[test]
    fn tooling_graph_accepts_tooling_entry() {
        // xtask is not a shipped root, so build-helper is in the tooling graph.
        let pkgs = [
            p("echeeweb", vec![]),
            p("xtask", vec![("build-helper", "normal")]),
            p("build-helper", vec![("cc", "build")]),
            p("cc", vec![]),
        ];
        let r = reg(&exc("NX-0001", "build-helper", "*", "tooling", false));
        let problems = check(
            &[(LINUX, meta(&["echeeweb", "xtask"], &pkgs))],
            &r,
            &["echeeweb"],
        );
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn version_mismatch_is_unlisted_and_stale() {
        let pkgs = [
            p("echeeweb", vec![("foo-sys", "normal")]),
            p("foo-sys", vec![]),
        ];
        let r = reg(&exc("NX-0001", "foo-sys", "<1", "c-source", true));
        let problems = check(&[(LINUX, meta(&["echeeweb"], &pkgs))], &r, &["echeeweb"]);
        assert_eq!(unlisted(&problems).len(), 1, "{problems:?}");
        assert!(
            problems.contains(&Problem::Stale {
                id: "NX-0001".into()
            }),
            "{problems:?}"
        );
    }

    #[test]
    fn not_native_suppresses() {
        let pkgs = [
            p("echeeweb", vec![("linux-raw-sys", "normal")]),
            p("linux-raw-sys", vec![]),
        ];
        let r = reg("[[not-native]]\ncrate = \"linux-raw-sys\"\nreason = \"pure Rust\"\n");
        let problems = check(&[(LINUX, meta(&["echeeweb"], &pkgs))], &r, &["echeeweb"]);
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn member_without_workspace_lints_flagged() {
        let dir = std::env::temp_dir().join(format!("xtask-lints-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("Cargo.toml");
        let mut m = meta(&["echeeweb"], &[p("echeeweb", vec![])]);
        m.packages[0].manifest_path =
            cargo_metadata::camino::Utf8PathBuf::from_path_buf(manifest.clone()).unwrap();

        std::fs::write(&manifest, "[package]\nname = \"echeeweb\"\n").unwrap();
        let flagged = unsafe_problems(&m, &reg(""), &["echeeweb"]);
        assert_eq!(
            flagged,
            vec![Problem::UnsafeNotForbidden {
                krate: "echeeweb".into()
            }]
        );

        std::fs::write(
            &manifest,
            "[package]\nname = \"echeeweb\"\n\n[lints]\nworkspace = true\n",
        )
        .unwrap();
        assert!(unsafe_problems(&m, &reg(""), &["echeeweb"]).is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }
}

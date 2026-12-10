//! `cargo xtask native-check`: compare the register with the dependency graph
//! of each supported target. See the wiki page ADR-0002 and plan section 7.2.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use cargo_metadata::{DependencyKind, FeatureName, Metadata, Package, PackageId};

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

/// The native-build signals of one package. `build_deps` are the names of the
/// build-dependencies that Cargo really builds (see [`active_deps`]), so an
/// optional build-dependency that no feature turns on is not a signal.
pub fn signals(pkg: &Package, build_deps: &[&str]) -> Vec<Signal> {
    let mut out = Vec::new();
    if let Some(links) = &pkg.links {
        out.push(Signal::LinksKey(links.clone()));
    }
    for name in build_deps {
        if NATIVE_BUILD_DEPS.contains(name) {
            out.push(Signal::NativeBuildDep((*name).to_string()));
        }
    }
    if pkg.name.ends_with("-sys") {
        out.push(Signal::SysName);
    }
    out
}

/// True when a feature value of `pkg` turns on the optional dependency `key`
/// (the dependency name, or its rename). `dep:key`, `key` and `key/feature`
/// turn it on. The weak form `key?/feature` does not.
fn feature_value_enables(value: &str, key: &str) -> bool {
    value == key
        || value.strip_prefix("dep:") == Some(key)
        || value.split_once('/').is_some_and(|(dep, _)| dep == key)
}

/// True when Cargo builds the dependency edge from `pkg` (with the enabled
/// features `enabled`) to the package named `dep_name`, for this kind.
///
/// `cargo metadata` lists some optional dependencies in the resolve that Cargo
/// does not build. One case is a weak feature (`ring?/alloc`): the optional
/// dependency is in `Cargo.lock` and in the resolve, but no feature turns it
/// on (spike M0.5). Thus an optional dependency counts only when an enabled
/// feature turns it on.
fn edge_is_active(
    pkg: &Package,
    enabled: &[FeatureName],
    dep_name: &str,
    kind: DependencyKind,
) -> bool {
    let decls: Vec<_> = pkg
        .dependencies
        .iter()
        .filter(|d| d.name == dep_name && d.kind == kind)
        .collect();
    if decls.is_empty() {
        // Not declared with this name (for example a renamed package). Trust the resolve.
        return true;
    }
    decls.iter().any(|d| {
        if !d.optional {
            return true;
        }
        let key = d.rename.as_deref().unwrap_or(&d.name);
        enabled.iter().map(|f| f.as_ref()).any(|f: &str| {
            f == key
                || pkg
                    .features
                    .get(f)
                    .is_some_and(|values| values.iter().any(|v| feature_value_enables(v, key)))
        })
    })
}

/// The dependencies of one resolved node that Cargo builds, with the kind of
/// each edge.
fn active_deps<'a>(
    node: &'a cargo_metadata::Node,
    pkg: &Package,
    names: &HashMap<&PackageId, &'a str>,
) -> Vec<(&'a PackageId, DependencyKind)> {
    let mut out = Vec::new();
    for dep in &node.deps {
        let Some(dep_name) = names.get(&dep.pkg) else {
            continue;
        };
        for k in &dep.dep_kinds {
            if edge_is_active(pkg, &node.features, dep_name, k.kind) {
                out.push((&dep.pkg, k.kind));
            }
        }
    }
    out
}

/// Split the resolved packages into the shipped graph and the tooling graph.
/// The shipped graph is every package reachable from `shipped_roots` (package
/// names) through normal (runtime) dependency edges. The tooling graph is every
/// other package reachable from a workspace member through any edge. Only the
/// edges that Cargo builds count (see [`edge_is_active`]), so a package that is
/// in the resolve but never built is in neither graph.
pub fn graphs(
    meta: &Metadata,
    shipped_roots: &[&str],
) -> (BTreeSet<PackageId>, BTreeSet<PackageId>) {
    let Some(resolve) = &meta.resolve else {
        return (BTreeSet::new(), BTreeSet::new());
    };
    let names: HashMap<&PackageId, &str> = meta
        .packages
        .iter()
        .map(|p| (&p.id, p.name.as_str()))
        .collect();
    let pkgs: HashMap<&PackageId, &Package> = meta.packages.iter().map(|p| (&p.id, p)).collect();
    let nodes: HashMap<&PackageId, _> = resolve.nodes.iter().map(|n| (&n.id, n)).collect();

    let reach = |roots: Vec<&PackageId>, only_normal: bool| {
        let mut stack = roots;
        let mut seen = BTreeSet::new();
        while let Some(id) = stack.pop() {
            if !seen.insert(id.clone()) {
                continue;
            }
            let (Some(node), Some(pkg)) = (nodes.get(id), pkgs.get(id)) else {
                continue;
            };
            for (dep, kind) in active_deps(node, pkg, &names) {
                if !only_normal || kind == DependencyKind::Normal {
                    stack.push(dep);
                }
            }
        }
        seen
    };

    let shipped_start = meta
        .workspace_members
        .iter()
        .filter(|id| names.get(id).is_some_and(|n| shipped_roots.contains(n)))
        .collect();
    let shipped = reach(shipped_start, true);
    let all = reach(meta.workspace_members.iter().collect(), false);
    let tooling = all.difference(&shipped).cloned().collect();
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
        let names: HashMap<&PackageId, &str> = meta
            .packages
            .iter()
            .map(|p| (&p.id, p.name.as_str()))
            .collect();

        for node in &resolve.nodes {
            if !shipped.contains(&node.id) && !tooling.contains(&node.id) {
                // In the resolve, but Cargo does not build it.
                continue;
            }
            let Some(pkg) = by_id.get(&node.id) else {
                continue;
            };
            let name: &str = pkg.name.as_str();

            for (i, e) in reg.exception.iter().enumerate() {
                if entry_name(&e.krate) == name && e.versions.matches(&pkg.version) {
                    used[i] = true;
                }
            }

            let build_deps: Vec<&str> = active_deps(node, pkg, &names)
                .into_iter()
                .filter(|(_, kind)| *kind == DependencyKind::Build)
                .filter_map(|(id, _)| names.get(id).copied())
                .collect();
            let sigs = signals(pkg, &build_deps);
            if sigs.is_empty() {
                continue;
            }
            let graph = if shipped.contains(&node.id) {
                Graph::Shipped
            } else {
                Graph::Tooling
            };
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
        /// Names in `deps` that are optional.
        optional: Vec<&'static str>,
        /// The `[features]` table.
        features: Vec<(&'static str, Vec<&'static str>)>,
        /// The features that the resolve turns on.
        enabled: Vec<&'static str>,
    }

    fn p(name: &'static str, deps: Vec<(&'static str, &'static str)>) -> P {
        P {
            name,
            version: "1.0.0",
            links: None,
            deps,
            optional: vec![],
            features: vec![],
            enabled: vec![],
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
                            "optional": pkg.optional.contains(dn), "uses_default_features": true, "features": [],
                            "target": null, "rename": null, "registry": null, "path": null
                        })
                    })
                    .collect();
                let features: serde_json::Map<String, Value> = pkg
                    .features
                    .iter()
                    .map(|(f, vals)| ((*f).to_string(), json!(vals)))
                    .collect();
                json!({
                    "name": pkg.name, "version": pkg.version, "id": id_of(pkgs, pkg.name),
                    "source": null, "dependencies": deps, "targets": [], "features": features,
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
                json!({ "id": id_of(pkgs, pkg.name), "deps": deps, "dependencies": dependencies, "features": pkg.enabled })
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
        assert!(signals(&m.packages[0], &[]).contains(&Signal::LinksKey("foo".into())));
    }

    #[test]
    fn cc_build_dep_is_signal() {
        let m = meta(&["x"], &[p("x", vec![("cc", "build")]), p("cc", vec![])]);
        let pkg = m.packages.iter().find(|p| p.name == "x").unwrap();
        assert!(signals(pkg, &["cc"]).contains(&Signal::NativeBuildDep("cc".into())));
    }

    /// Spike M0.1: stylo has an optional build-dependency on bindgen for a
    /// feature that is off. It is not a signal.
    #[test]
    fn optional_build_dep_that_is_off_is_not_signal() {
        let mut x = p("echeeweb", vec![("bindgen", "build")]);
        x.optional = vec!["bindgen"];
        x.features = vec![("gecko", vec!["dep:bindgen"])];
        let pkgs = [x, p("bindgen", vec![])];
        let problems = check(
            &[(LINUX, meta(&["echeeweb"], &pkgs))],
            &reg(""),
            &["echeeweb"],
        );
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn optional_build_dep_that_is_on_is_signal() {
        let mut x = p("echeeweb", vec![("bindgen", "build")]);
        x.optional = vec!["bindgen"];
        x.features = vec![("gecko", vec!["dep:bindgen"])];
        x.enabled = vec!["gecko"];
        let pkgs = [x, p("bindgen", vec![])];
        let problems = check(
            &[(LINUX, meta(&["echeeweb"], &pkgs))],
            &reg(""),
            &["echeeweb"],
        );
        assert_eq!(unlisted(&problems).len(), 1, "{problems:?}");
    }

    /// Spike M0.5: rustls-webpki has the weak feature `ring?/alloc`. `ring` is in
    /// the resolve, but Cargo does not build it.
    #[test]
    fn weak_feature_does_not_ship_optional_dep() {
        let mut webpki = p("webpki", vec![("ring", "normal")]);
        webpki.optional = vec!["ring"];
        webpki.features = vec![("alloc", vec!["ring?/alloc"]), ("ring", vec!["dep:ring"])];
        webpki.enabled = vec!["alloc"];
        let pkgs = [
            p("echeeweb", vec![("webpki", "normal")]),
            webpki,
            p("ring", vec![("cc", "build")]),
            p("cc", vec![]),
        ];
        let m = meta(&["echeeweb"], &pkgs);
        let (shipped, tooling) = graphs(&m, &["echeeweb"]);
        assert!(
            !shipped
                .iter()
                .chain(&tooling)
                .any(|id| id.repr.starts_with("ring "))
        );
        let problems = check(&[(LINUX, m)], &reg(""), &["echeeweb"]);
        assert!(problems.is_empty(), "{problems:?}");
    }

    #[test]
    fn optional_dep_on_through_feature_ships() {
        for value in ["dep:ring", "ring", "ring/alloc"] {
            let mut webpki = p("webpki", vec![("ring", "normal")]);
            webpki.optional = vec!["ring"];
            webpki.features = vec![("crypto", vec![value])];
            webpki.enabled = vec!["crypto"];
            let pkgs = [
                p("echeeweb", vec![("webpki", "normal")]),
                webpki,
                p("ring", vec![("cc", "build")]),
                p("cc", vec![]),
            ];
            let problems = check(
                &[(LINUX, meta(&["echeeweb"], &pkgs))],
                &reg(""),
                &["echeeweb"],
            );
            assert!(
                problems.iter().any(|p| matches!(p,
                    Problem::Unlisted { krate, graph: Graph::Shipped, .. } if krate == "ring")),
                "{value}: {problems:?}"
            );
        }
    }

    /// An optional dependency with no explicit feature has an implicit feature
    /// with its own name.
    #[test]
    fn implicit_feature_ships_optional_dep() {
        let mut webpki = p("webpki", vec![("ring-sys", "normal")]);
        webpki.optional = vec!["ring-sys"];
        webpki.enabled = vec!["ring-sys"];
        let pkgs = [
            p("echeeweb", vec![("webpki", "normal")]),
            webpki,
            p("ring-sys", vec![]),
        ];
        let problems = check(
            &[(LINUX, meta(&["echeeweb"], &pkgs))],
            &reg(""),
            &["echeeweb"],
        );
        assert_eq!(unlisted(&problems).len(), 1, "{problems:?}");
    }

    #[test]
    fn sys_suffix_is_signal() {
        let m = meta(&["foo-sys"], &[p("foo-sys", vec![])]);
        assert!(signals(&m.packages[0], &[]).contains(&Signal::SysName));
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

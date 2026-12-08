//! Types shared by the register (`register.rs`) and the native-code check (`check.rs`).

use std::fmt;

/// The dependency graph in which a package is found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Graph {
    /// Runtime dependencies of the shipped crates. This graph ships.
    Shipped,
    /// Build and dev dependencies, and xtask. This graph does not ship.
    Tooling,
}

impl fmt::Display for Graph {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Graph::Shipped => write!(f, "shipped"),
            Graph::Tooling => write!(f, "tooling"),
        }
    }
}

/// Why a package looks native.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signal {
    /// The package declares a `links` key with this value.
    LinksKey(String),
    /// The package has a build-dependency on this crate.
    NativeBuildDep(String),
    /// The package name ends in `-sys`.
    SysName,
}

impl fmt::Display for Signal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Signal::LinksKey(v) => write!(f, "links = \"{v}\""),
            Signal::NativeBuildDep(d) => write!(f, "build-dependency on {d}"),
            Signal::SysName => write!(f, "name ends in -sys"),
        }
    }
}

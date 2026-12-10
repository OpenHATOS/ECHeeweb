//! The WebDriver BiDi server of ECHeeweb. It starts only on an explicit flag,
//! binds to loopback and requires a token (AGENTS.md rule 3). It controls the
//! browser only through the `Browser` API of `echeeweb-engine`
//! (RFC-0001-R5).
//!
//! The API is empty. RFC-0001 (headless engine architecture) gives the design,
//! and plan milestones M1 to M4 add the code.

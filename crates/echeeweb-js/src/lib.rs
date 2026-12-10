//! The JavaScript engine of ECHeeweb: the `JsEngine` and `DomHost` traits, the
//! Boa backend and the DOM bindings. It reaches the DOM only through `DomHost`
//! (RFC-0001-R3), and it is the only crate that uses the Boa crates
//! (ADR-0009, RFC-0001-R4).
//!
//! The API is empty. RFC-0001 (headless engine architecture) gives the design,
//! and plan milestones M1 to M4 add the code.

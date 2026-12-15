//! The realm of ECHeeweb: a backend-neutral facade over a JavaScript engine,
//! with the Boa backend and the DOM bindings of the page.
//!
//! Boa types never leave the private `boa` module. Callers use [`Realm`],
//! its typed [`Exception`]s, [`ScriptValue`] snapshots, [`Rooted`] handles
//! and [`DebugHook`]s.

mod boa;
pub mod boacam;
mod engine;
mod realm;
mod roots;
#[cfg(test)]
mod tests;

use std::rc::Rc;

pub use realm::{DebugEvent, DebugHook, Exception, ExceptionKind, Outcome, Realm, Rooted};

/// The page side of the realm: location, navigation and the live DOM.
pub trait DomHost {
    fn location(&self) -> [String; 9];
    fn navigate(&self, target: &str, replace: bool) -> Result<(), &'static str>;
    fn element_by_id(&self, name: &str) -> Option<u64>;
    fn set_attribute(&self, node: u64, name: &str, value: &str);
    fn bounding_rect(&self, id: u64) -> Option<[f64; 4]>;
    fn query_selector(&self, selector: &str) -> Option<u64>;
    fn text_content(&self, id: u64) -> Option<String>;
    fn set_text_content(&self, id: u64, value: &str);
}

/// A snapshot of a script value. An object is not read: it stays in the realm.
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptValue {
    Undefined,
    Null,
    Boolean(bool),
    Number(f64),
    String(String),
    Object,
}

impl Realm {
    /// Create a realm on the default backend, which is Boa.
    pub fn new(host: Rc<dyn DomHost>) -> Result<Self, String> {
        Self::boa(host)
    }

    /// Create a realm on the Boa backend.
    pub fn boa(host: Rc<dyn DomHost>) -> Result<Self, String> {
        let engine = boa::BoaEngine::new(host).map_err(|error| error.message().to_owned())?;
        Ok(Self::with_engine(Box::new(engine)))
    }
}

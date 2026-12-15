//! The internal, object-safe contract between the realm facade and a backend.

use crate::{ScriptValue, realm::Exception, roots::RootKey};

/// A script result. Keep a root if a snapshot cannot preserve strict equality.
pub(crate) struct Completion {
    pub(crate) value: ScriptValue,
    pub(crate) root: Option<RootKey>,
}

/// The result of asking a backend to run one classic script.
pub(crate) enum Run {
    /// The script never started, for example because a script is already
    /// running on this thread. No hook event and no checkpoint follow.
    Refused(Exception),
    /// The script ran. `Err` is the exception that it threw.
    Ran(Result<Completion, Exception>),
}

/// A JavaScript engine that a [`crate::Realm`] drives.
pub(crate) trait Engine {
    /// Run one classic script, without the host-job checkpoint.
    ///
    /// Only a caller that requests retention needs a persistent root.
    /// The backend calls `on_start` once, after it accepts the script and
    /// before the first instruction runs. It does not call `on_start` when it
    /// returns [`Run::Refused`].
    fn run(&mut self, source: &str, retain: bool, on_start: &mut dyn FnMut()) -> Run;

    /// Run the queued host jobs, such as promise reactions.
    fn checkpoint(&mut self) -> Result<(), Exception>;

    /// The instructions that the realm may still run. Zero when it is spent.
    fn budget_remaining(&self) -> usize;

    /// Release the value of `key`. A stale key does nothing.
    fn release(&mut self, key: RootKey);

    /// The number of values that the realm keeps alive.
    fn rooted_count(&self) -> usize;

    /// Whether `key` still holds a value.
    fn is_rooted(&self, key: RootKey) -> bool;

    /// Compare the original values of two live keys with JavaScript strict equality.
    fn identical(&self, a: RootKey, b: RootKey) -> bool;

    /// Evaluate module source. A backend without modules returns
    /// [`crate::ExceptionKind::Unsupported`] and does not run the source as a script.
    fn evaluate_module(&mut self, source: &str) -> Result<ScriptValue, Exception>;
}

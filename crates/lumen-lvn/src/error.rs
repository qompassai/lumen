//! Named refusals. Every failure an LVN compiler or evaluator
//! can produce carries one of the refusal names fixed by the
//! `lvn-script/1` specification (§12) — never a silent
//! degradation, never an unnamed panic.

use std::fmt;

/// A named LVN refusal with bounded human-readable context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LvnError {
    /// The refusal name, exactly as the spec spells it.
    pub name: &'static str,
    /// Bounded context (statement id, variable name, …).
    pub context: String,
}

impl LvnError {
    /// Build a refusal with formatted context.
    pub fn new(name: &'static str, context: impl Into<String>) -> Self {
        LvnError {
            name,
            context: context.into(),
        }
    }
}

impl fmt::Display for LvnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name, self.context)
    }
}

impl std::error::Error for LvnError {}

/// Result alias for LVN operations.
pub type LvnResult<T> = Result<T, LvnError>;

/// Shorthand for building a refusal.
pub fn refuse<T>(name: &'static str, context: impl Into<String>) -> LvnResult<T> {
    Err(LvnError::new(name, context))
}

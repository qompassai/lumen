//! The cel core's typed errors: a stable machine code
//! plus a human message, in the fleet's typed-error
//! idiom. Kept in its own module so every path in this
//! crate is a submodule path — the vendoring discipline
//! the root package's shared cores follow (the same
//! sources compile standalone and as a module of the
//! root package).

use std::fmt;

/// A cel error: a stable machine code plus a human
/// message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CelError {
    /// Stable code, e.g. `LMN-CEL-005`.
    pub code: &'static str,
    /// Human-readable refusal or finding detail.
    pub message: String,
}

impl fmt::Display for CelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for CelError {}

/// The cel core's result type.
pub type CelResult<T> = Result<T, CelError>;

pub(crate) fn err(code: &'static str, message: impl Into<String>) -> CelError {
    CelError {
        code,
        message: message.into(),
    }
}

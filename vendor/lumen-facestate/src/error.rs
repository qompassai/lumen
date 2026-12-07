//! The facestate surface's one typed error: a stable `TG-`
//! code plus a human message. Lifted from torogao-format's
//! crate error for lumen's bundle of the shared core
//! (2026-12-07) with the type renamed — the codes and
//! messages are the format's own and are NOT renamed, so a
//! facestate refusal reads identically in both engines.
//! Errors are values, never panics, on every path that
//! touches untrusted input.

use std::fmt;

/// A typed failure: stable code, human message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FacestateError {
    code: String,
    message: String,
}

impl FacestateError {
    /// Builds an error from its stable code and message.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> FacestateError {
        FacestateError {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The stable machine-readable code (for example
    /// `TG-FACESTATE-REFUSED`).
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for FacestateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for FacestateError {}

/// The result type every fallible facestate operation
/// returns.
pub type FacestateResult<T> = Result<T, FacestateError>;

#[cfg(test)]
mod tests {
    use super::FacestateError;

    #[test]
    fn error_carries_code_and_message() {
        let err = FacestateError::new("TG-TEST", "a message");
        assert_eq!(err.code(), "TG-TEST");
        assert_eq!(err.message(), "a message");
        assert_eq!(err.to_string(), "TG-TEST: a message");
    }
}

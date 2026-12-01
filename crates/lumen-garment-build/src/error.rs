//! Builder refusals (design §3.9). Every refusal names its
//! GWB-* code and the panel / field / number that tripped it;
//! a refusal aborts the build with no partial GLB.

use std::fmt;

#[derive(Debug)]
pub struct GwbError {
    /// The refusal code, e.g. "GWB-FREEZE". Internal parse
    /// failures use "GWB-FIELD".
    pub code: &'static str,
    pub detail: String,
}

impl GwbError {
    pub fn new(code: &'static str, detail: String) -> Self {
        GwbError { code, detail }
    }

    pub fn field(detail: String) -> Self {
        GwbError::new("GWB-FIELD", detail)
    }

    pub fn freeze(detail: String) -> Self {
        GwbError::new("GWB-FREEZE", detail)
    }
}

impl fmt::Display for GwbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.detail)
    }
}

impl std::error::Error for GwbError {}

pub type GwbResult<T> = Result<T, GwbError>;

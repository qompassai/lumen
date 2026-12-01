//! LVN — `lvn-script/1`, lumen's deterministic visual-novel
//! script format. Reference compiler and evaluator.
//!
//! The frozen specification lives in `SPEC.md` beside this
//! crate (SHA-256 pinned as
//! [`compile::SPEC_SHA256`], the canon pin). The pipeline:
//!
//! ```text
//! .lvn sources ──parse──▶ AST ──compile──▶ frozen story document
//!                                              │
//!                                              └──▶ Evaluator (deterministic)
//! ```
//!
//! Contract highlights (spec §1): everything enumerable,
//! saves bound to the frozen build's hash, total determinism
//! (twin runs byte-identical), seeded variation only
//! (save-visible RNG state), anchors-only saves — no rollback
//! in v1, no ink importer, no escape hatch.

#![forbid(unsafe_code)]

pub mod canon;
pub mod compile;
pub mod error;
pub mod eval;
pub mod parse;
pub mod rng;

pub use compile::{FrozenDoc, compile};
pub use error::{LvnError, LvnResult};
pub use eval::{Evaluator, Event, Input, Stage, Value};
pub use parse::{Project, parse_project};

/// Compile `.lvn` sources (file name, text) directly to a
/// frozen build — the one-call path most hosts want.
pub fn compile_sources(files: &[(&str, &str)]) -> LvnResult<FrozenDoc> {
    let project = parse_project(files)?;
    compile(&project)
}

#[cfg(test)]
mod tests {
    use super::compile::{SPEC_SHA256, SPEC_TEXT, sha256_hex};

    #[test]
    fn spec_canon_pin_matches_embedded_spec() {
        // Positive control for the canon pin: the embedded
        // frozen spec must hash to the pinned constant. If the
        // spec text changes, this fails and the pin must be
        // re-cut deliberately, never silently.
        assert_eq!(sha256_hex(SPEC_TEXT.as_bytes()), SPEC_SHA256);
    }
}

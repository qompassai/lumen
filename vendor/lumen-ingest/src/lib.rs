//! lumen-ingest — the retarget core of the format-ingest
//! programme (format-ingest plan, Phase 0; INGEST-PLAN.md §3).
//!
//! One shared layer, consumed identically by lumen and (as
//! SFW mechanism under Bloch law) torogao: versioned
//! **skeleton profiles** as data, hash-pinned **mapping
//! documents** between a profile and an estate rig,
//! **unmapped-joint refusal** (a motion carrying a joint with
//! no mapping entry and no authored drop-list entry is
//! refused by name — route-table gap H5, closed here),
//! **world-space rest-delta retargeting**, and **resampling
//! as a pure function** onto the `torogao-motion-clip/2`
//! integer-frame grid with per-channel deviation bounds that
//! refuse rather than ship a quiet approximation.
//!
//! Phase 0 carried no format parser; Phase 2 adds the
//! first two native readers — [`bvh`] and [`asfamc`] — which
//! read foreign bytes into a [`motion::SourceMotion`] and
//! call [`retarget::ingest`] (SMD and VMD remain later
//! phases). The FBX rung adds [`fbx`], a scene reader:
//! hierarchy, geometry, materials, skinning, and animation
//! curves into a typed scene plus its census record.
//! Ingestion is not canonisation: the only output is a frozen
//! motion-clip/2 document plus its ingest record.
//!
//! The canonical frame, declared once for the whole estate
//! ingest layer: **x = the character's left, y = up,
//! z = the character's forward; right-handed; metres.** Every
//! profile document declares its own frame in those semantic
//! direction words plus its handedness, and the crate derives
//! (and consistency-checks) the basis matrix from the
//! declaration — a profile whose declared handedness
//! contradicts its derived basis determinant does not parse.

pub mod asfamc;
pub mod bvh;
pub mod census;
pub mod export;
pub mod fbx;
pub mod mapping;
pub mod math;
pub mod mocap;
pub mod motion;
pub mod pptr_clip;
pub mod profile;
pub mod retarget;
pub mod smd;
pub mod vmd;

use std::fmt;

/// The retarget core's adapter identity, pinned into every
/// ingest record.
pub const ADAPTER_ID: &str = "lumen-ingest-retarget-core/1";

/// A typed refusal from the ingest layer: a stable code plus
/// a human message. Refusals name the offending joint,
/// channel, or document field — named gaps are refusals,
/// recorded, never routed around.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestError {
    code: &'static str,
    message: String,
}

impl IngestError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> IngestError {
        IngestError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for IngestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for IngestError {}

/// The result type every ingest operation returns.
pub type IngestResult<T> = Result<T, IngestError>;

pub(crate) fn malformed(message: impl Into<String>) -> IngestError {
    IngestError::new("LMN-ING-DOC", message)
}

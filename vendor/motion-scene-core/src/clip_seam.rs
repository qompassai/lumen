//! The clip seam: everything the state and scene layers need
//! from an engine's motion-clip stack, and nothing more. The
//! crate defines the seam; each engine implements it over its
//! own parser, canonical writer, and sampler. No engine's clip
//! code enters this crate.

use std::fmt;

use serde_json::Value;

/// Maximum document size, in bytes (16 MiB): the format law's
/// bound, identical in every engine that carries the format.
pub const INPUT_BYTES_MAX: usize = 16_777_216;

/// A clip stack's typed refusal, carried through the seam with
/// its stable code and message intact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipFault {
    code: String,
    message: String,
}

impl ClipFault {
    /// Wraps an engine's refusal.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> ClipFault {
        ClipFault {
            code: code.into(),
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ClipFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ClipFault {}

/// What a validated clip document establishes about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipFacts {
    /// The clip's name.
    pub name: String,
    /// The target rig identity (lowercase hex SHA-256).
    pub rig: String,
    /// The recorded freeze hash, when the document is frozen.
    pub freeze_sha256: Option<String>,
}

/// What a clip channel drives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelKind {
    /// A rig joint.
    Joint,
    /// A morph weight.
    Morph,
    /// A named parameter.
    Parameter,
    /// A part-set selection.
    PartSet,
}

/// One numeric channel's identity and width.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelHead {
    /// Target kind.
    pub kind: ChannelKind,
    /// Target name.
    pub name: String,
    /// Target property.
    pub property: String,
    /// Components per sample (1, 3, or 4).
    pub components: usize,
}

/// An opened clip: an immutable, deterministic function of the
/// frame. `Send + Sync` so a player stays as movable as the
/// plain data it replaces.
pub trait ClipPlayback: fmt::Debug + Send + Sync {
    /// First and last frame of the clip range, inclusive.
    fn frame_span(&self) -> (i64, i64);
    /// Whether the document declares its own loop range.
    fn has_loop(&self) -> bool;
    /// The frame an unbounded integer playhead evaluates: wraps
    /// in a declared loop range, else clamps into the range.
    fn effective_frame(&self, frame: i64) -> i64;
    /// The numeric channels, in document order.
    fn channels(&self) -> &[ChannelHead];
    /// Samples channel `channel` (an index into
    /// [`channels`](Self::channels)) at resolved frame `t`.
    fn sample(&self, channel: usize, t: f64) -> Vec<f64>;
}

/// One engine's motion-clip stack.
pub trait ClipEngine {
    /// Lowercase hex SHA-256 of the document's canonical form
    /// without its freeze block.
    fn freeze_hash(&self, doc: &Value) -> String;
    /// Validates a clip document and reports its identity.
    fn inspect_clip(&self, bytes: &[u8]) -> Result<ClipFacts, ClipFault>;
    /// Opens a clip document for sampling.
    fn open_clip(&self, bytes: &[u8]) -> Result<Box<dyn ClipPlayback>, ClipFault>;
}

//! lumen-game3d — `game3d/1`, lumen's 3D game layer.
//!
//! The layer between a 3D renderer and a 3D game, implementing
//! the shared `game3d/1` spec (c6 schema home,
//! `game3d-1.md`): scene / anim / staging / profile / savestate
//! documents in canonical field-strict JSON, a fixed 1/60 s
//! tick with the spec's seven-step simulation order, and a
//! per-tick state hash over the canonical savestate. The
//! §10 addendum is implemented: the `hitstop` staging
//! verb, its freeze semantics, and the `hitstop_ticks`
//! savestate field. The same
//! spec is implemented independently in torogao's tree; the
//! two implementations share no code (engine separation).
//!
//! Lumen-side surfaces the layer stands on: GLB models and
//! mesh sources load through this crate's bounded loader
//! ([`glb`]); skeletal clips are motion-clip documents in
//! lumen's clip format of record, parsed by `lumen_engine`'s
//! clip parser and sampled here by bone name ([`clip`]);
//! posed world-space geometry is emitted as [`anim::DrawItem`]s
//! for any renderer, and the bundled deterministic CPU
//! rasterizer ([`raster`]) is the headless proof surface
//! (spec §8: the spec fixes simulation, not pixels).
//!
//! # Contract
//!
//! - Determinism is the law: the simulation is a pure function
//!   of (documents, assets, input log). Simulation math is
//!   f64 in the spec's fixed order; keyed tables iterate in
//!   sorted-key order; entity iteration is document order. No
//!   wall clock, no randomness. Identical inputs produce an
//!   identical state-hash chain on any machine.
//! - Every invalid or unsupported input fails with a typed
//!   [`Game3dError`] carrying a stable `LG3-` code. Nothing is
//!   silently degraded or defaulted beyond the spec's stated
//!   defaults.
//! - All work is bounded by [`limits`] and the spec §1 bounds;
//!   a document over a bound is refused whole, never truncated.
//! - Named readings of spec-silent points (recorded in the
//!   lane account): a staging `hitbox_on` step's `collider`
//!   names an entity id whose hitbox collider toggles; a hit
//!   fires once per (hitbox, hurtbox) pair per activation;
//!   the `look` input orbits the follow camera's offset;
//!   camera position is not savestate state (the §7 document
//!   carries `camera_mode` only) and snaps to the follow
//!   solution on load; movement resolution treats sphere
//!   colliders by their bounding AABB (overlap tests use true
//!   sphere math). Saves reproduce the hash chain under the
//!   at-rest invariant the save-point design implies:
//!   velocities, dash, crossfades, profile state timers and
//!   running stagings are runtime state the §7 document does
//!   not carry.
//! - GLB scope, named: node transforms are TRS only (a node
//!   `matrix` refuses by name); sparse accessors refuse by
//!   name; morph targets are not evaluated; textures are not
//!   sampled (materials contribute base colour only); GLB
//!   animations are parsed by the loader but never sampled —
//!   clips come from motion-clip documents.

#![forbid(unsafe_code)]

pub mod anim;
pub mod camera;
pub mod clip;
pub mod collision;
pub mod glb;
#[cfg(feature = "gpu")]
pub mod gpu;
pub mod math;
pub mod raster;
pub mod save;
pub mod spec;
pub mod staging;
pub mod world;

/// Hard bounds for every load and evaluation in this crate.
pub mod limits {
    /// Largest GLB byte length accepted.
    pub const MAX_GLB_BYTES: usize = 64 * 1024 * 1024;
    /// Largest node count in one GLB.
    pub const MAX_NODES: usize = 8_192;
    /// Largest element count in one accessor.
    pub const MAX_ACCESSOR_ELEMENTS: usize = 4_194_304;
    /// Largest total vertex count across all primitives.
    pub const MAX_TOTAL_VERTICES: usize = 2_097_152;
    /// Largest animation count in one GLB.
    pub const MAX_ANIMATIONS: usize = 256;
    /// Largest channel count across all GLB animations.
    pub const MAX_CHANNELS: usize = 4_096;
    /// Largest keyframe count in one sampler.
    pub const MAX_KEYFRAMES: usize = 65_536;
    /// Deepest GLB node hierarchy walked during evaluation.
    pub const MAX_NODE_DEPTH: usize = 256;
    /// Largest byte length of one game3d/1 document.
    pub const MAX_DOC_BYTES: usize = 16 * 1024 * 1024;
    /// Spec §1: entities per scene.
    pub const MAX_ENTITIES: usize = 4_096;
    /// Spec §1: static pieces per scene.
    pub const MAX_PIECES: usize = 8_192;
    /// Spec §1: steps per staging document.
    pub const MAX_STAGING_STEPS: usize = 10_000;
    /// Spec §1: states per anim / profile document.
    pub const MAX_DOC_STATES: usize = 256;
    /// Spec §1: byte length of a string id.
    pub const MAX_ID_BYTES: usize = 128;
    /// Spec §2: entity parent-chain depth.
    pub const MAX_PARENT_DEPTH: usize = 32;
}

/// A typed refusal. `code` is stable across releases; `message`
/// is human context and may be reworded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Game3dError {
    code: &'static str,
    message: String,
}

impl Game3dError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Game3dError {
            code,
            message: message.into(),
        }
    }

    /// The stable `LG3-` code for this refusal.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// Human-readable context for the refusal.
    pub fn message(&self) -> &str {
        &self.message
    }

    /// The refusal a host's [`world::Assets`] implementation
    /// returns for a path it cannot supply (LG3-404).
    pub fn missing_asset(path: &str) -> Self {
        Self::new("LG3-404", format!("asset `{path}` not found"))
    }
}

impl std::fmt::Display for Game3dError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Game3dError {}

pub type Game3dResult<T> = Result<T, Game3dError>;

pub(crate) fn err<T>(code: &'static str, message: impl Into<String>) -> Game3dResult<T> {
    Err(Game3dError::new(code, message))
}

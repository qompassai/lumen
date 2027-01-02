//! lumen-rig-core — parser, validator, motion evaluator,
//! pose/physics runtime, and CPU rasteriser for the Lumen
//! native rig format.
//!
//! The format is specified in `SPEC.md` beside this crate.
//! This crate is the R2 stage of the rig runtime: it parses a
//! model asset (SPEC sections 1–3), validates it completely,
//! and emits it in canonical JSON form (the R1 surface); it
//! parses a motion asset against its model (section 4, 6.1)
//! with the loader-side checks the format demands, and it
//! evaluates motions exactly as sections 4.2 and 4.3 specify
//! — the iteration counts in the cubic solver are part of the
//! format, so evaluated frames are byte-stable across repeat
//! runs and across conforming machines. On top of the
//! R1/R2 surface, the runtime stages land here: pose
//! evaluation (lattice interpolation, warp and rotation
//! deformer application, BIND-1 part translations —
//! [`pose`]), the section 5 Verlet physics simulation
//! ([`physics`]), the [`runtime::Rig`] that keeps
//! parameters, physics, and geometry in step, and
//! RENDER-1, the CPU software rasteriser ([`render`])
//! that turns a posed model into a PNG frame with no GPU
//! dependency. The puppet stage (section 13) IS present:
//! the [`puppet`] asset, its [`puppet_eval`] evaluator
//! with a deterministic CPU rasterizer, and the [`inp`]
//! INP1 importer that produces native assets from INP1
//! files. The VRMC_springBone evaluator ([`spring_bone`])
//! is a separate surface: it implements the VRM 1.0
//! spring-chain extension, an external glTF-side spec,
//! under the same determinism law; it is not the section 5
//! strand physics. Expression assets (section 4.5) remain
//! a later stage — absent, not stubbed.
//!
//! Contract summary (SPEC.md sections 7–9):
//! - Parsing is a pure function of the input bytes.
//! - Every invalid or unsupported condition fails with a
//!   typed [`ParseError`] carrying a stable `LRF-` code.
//!   Nothing is silently degraded, defaulted beyond the
//!   spec's resolved defaults, or clamped, except the two
//!   evaluation-time clamps named in SPEC section 9.3 (which
//!   live in the evaluator, not here).
//! - All work is bounded by the limits in [`limits`]; inputs
//!   beyond them fail before or during parsing.
//! - A validated [`Model`] re-emits to canonical JSON and
//!   re-parses to an identical value (round-trip law).
//!
//! The crate is content-free and lane-neutral: it knows the
//! format's identifiers and nothing about any artwork,
//! character, or consumer.

#![forbid(unsafe_code)]

pub mod automesh;
pub mod error;
pub mod evaluate;
pub mod inp;
pub mod limits;
pub mod model;
pub mod motion;
pub mod pen3;
pub mod physics;
pub mod pose;
pub mod puppet;
pub mod puppet_eval;
pub mod render;
pub mod runtime;
pub mod spring_bone;
pub mod twobody;

mod raw;
mod validate;
mod validate_motion;

pub use automesh::{AutoMesh, PartClass, Placement, auto_mesh, ellipse_squash, place, sphere_turn};
pub use error::ParseError;
pub use evaluate::{EvaluatedContribution, MotionPlayer, curve_value_at};
pub use inp::{ImportError, ImportReport, ImportedPuppet, ImportedTexture, import_inp};
pub use model::{
    Anchor, AnchorKind, BlendMode, CombinedParameter, CombinedTerm, Deformer, FORMAT_VERSION,
    Lattice, Mesh, MeshForm, Model, Parameter, Part, Particle, PhysicsGroup, PhysicsInput,
    PhysicsOutput, RotationDeformer, RotationForm, ScalarParameter, Strand, Texture,
    TranslationForm, WarpDeformer, WarpForm,
};
pub use motion::{
    ArcKind, BakedCurveSet, BakedProvenance, Contribution, Curve, FathomArc, FathomBinding,
    FathomPhase, Interpolation, Keyframe, Motion, PhaseProvenance, ProvenanceKind,
};
pub use physics::PhysicsSim;
// pose::EvaluatedMesh is not re-exported at the root: that name
// belongs to twobody::EvaluatedMesh. Reach the pose evaluator's
// mesh type as pose::EvaluatedMesh.
pub use pose::{ParameterValues, evaluate_pose};
pub use puppet::{
    PuppetBinding, PuppetBindingKind, PuppetBindingValues, PuppetBlendMode, PuppetDrawable,
    PuppetError, PuppetInterpolate, PuppetMapMode, PuppetMask, PuppetMaskMode, PuppetMesh,
    PuppetNode, PuppetNodeKind, PuppetParameter, PuppetPhysics, PuppetPhysicsModel,
    PuppetPhysicsNode, PuppetProvenance, PuppetStage, PuppetTexture, PuppetTransform, parse_puppet,
};
#[cfg(feature = "oracle")]
pub use puppet_eval::{OracleNodeState, OracleState};
pub use puppet_eval::{PuppetEval, RgbaImage};
// render::RgbaImage is not re-exported at the root: the root
// name above is puppet_eval::RgbaImage. Reach the rasteriser's
// image type as render::RgbaImage.
pub use render::{FrameMapping, RenderError, decode_png, encode_png, render_frame};
pub use runtime::Rig;
pub use spring_bone::{
    ColliderDef, ColliderShape, Frame, JointDef, JointParams, Quat, SpringChainDef, SpringConfig,
    SpringError, SpringSystem, SpringSystemDef, TimeMode, Vec3,
};
// twobody::Placement is not re-exported at the root: that name
// belongs to automesh::Placement. Consumers import it as
// lumen_rig_core::twobody::Placement (as the branch's own
// examples and tests already do).
pub use twobody::{
    ContactDef, ContactEndpoint, ContactRead, EvaluatedMesh, FrameInput, FrameRead, ProbeDef,
    Scene, TwoBodyError, evaluate_frame, evaluate_frame_with_geometry, evaluate_model,
    resolve_parameters,
};
pub use validate::parse_model;
pub use validate_motion::parse_motion;

//! combat-data — TRANCHE-1 "attack-as-data" (remake-adaptation
//! programme, 2026-12-03; PATTERNS §8.2).
//!
//! A self-contained shared-core-style crate: no torogao or lumen
//! runtime dependency — per the independence ruling each engine
//! bundles its own copy of the shared core, and this crate is written
//! to be bundled that way. Zero external dependencies.
//!
//! Contents:
//! - [`attack`] — the `attack/1` record format: the Pure Onyx
//!   `DBAttackData` field set (MEC-1) with the canonical hit window
//!   carried on the record (MEC-3) and telegraph defaults from
//!   Kotama's measured phase medians (MEC-4).
//! - [`collider`] — `collider-set/1`: named hitbox/hurtbox preset
//!   sets the record's windows reference.
//! - [`templates`] — `state-templates/1`: the MEC-6 actor-state
//!   vocabulary as parameterised data templates.
//! - [`combo`] — `combo-graph/1`: follow-up edges with forgiveness
//!   windows, as data beside the record set (MEC-10).
//! - [`lane`] — `clip-events/1`: the motion-clip/2 event lane as an
//!   authoring surface only; a compiler lowers it into `attack/1`
//!   windows. The runtime never reads the lane — the record is the
//!   one deterministic runtime path.
//! - [`validate`] — binding validation of a record's references
//!   against clip / collider-set / template registries.
//!
//! API: [`parse_attack`] / [`serialize_attack`] /
//! [`AttackRecord::phase_at`] / [`AttackRecord::windows_at`] /
//! [`ComboGraph::followups`] — all pure and deterministic.
//!
//! FLOAT POLICY: no floating-point values exist in these formats or
//! in any resolution path. Frames are `u32` counts at the record's
//! declared rate; continuous quantities are [`Milli`] fixed-point
//! (thousandths). Evaluation is integer comparison only.

#![forbid(unsafe_code)]

pub mod attack;
pub mod collider;
pub mod combo;
pub(crate) mod doc;
pub mod error;
pub mod json;
pub mod lane;
pub mod model;
pub mod templates;
pub mod validate;

pub use attack::{parse_attack, serialize_attack, validate_shape, FORMAT as ATTACK_FORMAT};
pub use collider::{
    parse_collider_set, serialize_collider_set, ColliderSet, HitboxPreset, Shape,
    FORMAT as COLLIDER_SET_FORMAT,
};
pub use combo::{
    parse_combo_graph, serialize_combo_graph, validate_combo_graph, ComboEdge, ComboGraph,
    FORMAT as COMBO_GRAPH_FORMAT,
};
pub use error::CombatError;
pub use lane::{
    compile_attack, compile_lane, parse_lane, serialize_lane, ClipEvent, ClipEventKind,
    ClipEventLane, CompiledLane, FORMAT as CLIP_EVENTS_FORMAT,
};
pub use model::{
    defaults, AttackRecord, AttackType, BodyLocation, CollisionType, DamageFlag, DamageType,
    HitWindow, Hitstop, Knockback, KnockdownPolicy, Milli, Phase, ProjectileSpec, ReactionCell,
    ReactionDirection, ReactionSeverity, RecordKind, Shake, Telegraph,
};
pub use templates::{
    builtin_library, parse_library, serialize_library, StateKind, StateTemplate,
    StateTemplateLibrary, FORMAT as STATE_TEMPLATES_FORMAT,
};
pub use validate::{validate_bindings, Registry};

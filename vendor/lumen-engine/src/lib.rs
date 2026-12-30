//! lumen-engine — the shared animation core of lumen, torogao's
//! SFW sibling engine (Owner ruling 2026-11-29; DESIGN
//! `lumen-engine-upgrade-20261129` sections 3-6, stage U1).
//!
//! Mechanisms carried across the Bloch wall as SFW mechanism
//! extracts, each implemented independently here from the
//! specifications and contract documents of record — no torogao
//! source, fixture, character, rig, or clip is copied:
//!
//! - M1 (`clip`): the `torogao-motion-clip/2` document format —
//!   canonical JSON, freeze hash, typed `TG-CLIP-*` refusals,
//!   normative bounds (specification of record:
//!   `torogao-format`'s `FORMATS.md` registry entry plus its
//!   `limits.rs` bound table).
//! - M2 (`eval`): the evaluator frame lifecycle and fixed-step
//!   determinism discipline (contract of record: `torogao-rig`
//!   crate docs, D-869/D-876).
//! - M3 (`rig`): the constraint model — ride + two-bone IK,
//!   versioned declaration JSON under lumen's own key
//!   (`ai.qompass.lumen.constraints`), TRG-EXT-style validation
//!   posture with lumen's own `LMN-EXT-*` codes.
//! - M4 (`face`): facestate — the clip's face group (`Fac_*`
//!   panel morph channels plus the closed `mat.*` material
//!   table) solved per frame into channel values consumed by
//!   `eval` (specification of record: `torogao-format`'s
//!   `FORMATS.md` `fac` entry plus the facetrack taxonomy in
//!   `torogao-motion-clip`).
//! - (`param_binding`, the M4 companion): the clip
//!   grammar's 22 expression parameters
//!   (`moondeep-rig-hierarchy/1`) bound to named runtime
//!   mechanisms — panel morphs, material uniforms, bone
//!   and root offsets, derived oscillators, canon-held
//!   parameters — evaluated as a pure function of
//!   (parameters, integer frame, integer rate)
//!   (specification of record: the Solenne hand-off,
//!   2026-11-30 item 1, plus the binding contract stated
//!   in torogao's G-3 lane record, 2026-12-11; implemented
//!   independently here under Bloch law).
//! - M5: the post-physics pass slot exists in the lifecycle as an
//!   explicit no-op hook; no physics content is carried.
//! - M7 (`multiplane`): the `lumen-multiplane/1` 2D
//!   multiplane stack — named pegbars (registration anchor
//!   sets), an animatable camera with physical settings,
//!   and layers with parallax factors and keyframed
//!   pegbar-style transforms, frozen under the same
//!   canonical-form law and resolved as a pure function of
//!   (document, frame) (specification of record: the
//!   OpenToonz adaptation inventory section 2.6, Owner
//!   ruling 2026-12-01).
//! - M6 (`blend`): the `lumen-blend-graph/1` blend-composition
//!   format — layers with masks, per-layer state graphs,
//!   pose-source graphs, and the rule/weight/index parameter
//!   vocabulary, frozen under the same canonical-form law and
//!   evaluated by deterministic replay (specification of
//!   record: the Fyrox adaptation review's C1 spec; the model
//!   is Fyrox's documented ABSM, adapted clean-room — no
//!   Fyrox code is carried).
//! - M8 (`lumen-exposure`, consumed by M1/M2): the
//!   exposure-sheet track model — discrete cell assignments
//!   (asset id + hold span) carried as a clip document's
//!   `exposure` section, censused at validation/freeze time
//!   and resolved per frame by the evaluator (OpenToonz
//!   adaptation Item 1, Owner ruling 2026-12-01). The model
//!   lives in the self-contained `lumen-exposure` crate so
//!   each engine bundles it on its own; neither engine is a
//!   dependency of the other.
//!
//! Equivalence with the torogao implementation is proven by the
//! cross-check harness (`tests/clip_golden.rs`, env-gated, plus
//! the recorded manual gate), never assumed.

pub mod blend;
pub mod blend_build;
pub mod canonical;
pub mod clip;
pub mod eval;
pub mod face;
pub mod faceseat;
pub mod multiplane;
pub mod param_binding;
pub mod rig;
pub mod rigdrive;

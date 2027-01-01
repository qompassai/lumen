//! `lumen-facestate` — the facestate shared core, bundled
//! by lumen: `fac-panel-census/1` panel censuses,
//! `facestate-recipes/1` expression recipes with their
//! apply protocol and blink suppression, and
//! `facestate-lipsync/1` baked per-line lip-sync assets
//! with their dumb deterministic player.
//!
//! The Owner ruled the facestate production home
//! 2026-12-07: one implementation in `torogao-format` as
//! shared-core, bundled independently by each engine (the
//! independence ruling — lumen never depends on torogao).
//! This crate is lumen's bundle, lifted from
//! torogao-format for the F4 in-engine hookup (2026-12-07).
//! The lift is mechanical and its substitutions are named:
//! the error type is [`FacestateError`] (torogao-format's
//! crate error, renamed; its codes and messages are the
//! format's and are unchanged), and `limits` carries only
//! the facestate bounds. Everything else — checks, problem
//! strings, refusal messages, canonical hashes — is the
//! shared surface, unchanged. The crate's golden suite
//! re-proves the fixture hashes of record (panel census
//! `ebd0616f…`, baked line `bf96476e…`) over the same
//! fixture bytes torogao-format gates on, so drift between
//! the two engines' bundles fails a gate instead of
//! shipping.
//!
//! The `rigdrive` module is not part of the lifted core: it
//! is lumen's own authoring of the `estate-rigmap/1`
//! pose/hand rig contract (the item 3 follow-on), written
//! against the format document in this tree, with its map
//! data carried under `data/` beside the module's home.
//!
//! The crate also carries lumen's own implementations of
//! the two DFEC mechanisms (gesture-matrix generation,
//! [`gesture_matrix`], and the affected-vertex thumbnail
//! mask, [`affected_mask`]) from the DFEC lane's spec of
//! record (Owner ruling D14, 2026-12-19), written for
//! lumen under the engine separation doctrine
//! (2026-12-19): the spec is the shared contract, the
//! implementations are separate, and this bundle depends
//! on no other engine's tree. Equivalence with the
//! torogao-side build is proven by gate, not by sharing
//! code: the matrix canonical-text freeze hash and the
//! mask's bit-exact oracle agreement reproduce the
//! torogao-side numbers exactly.

pub mod affected_mask;
pub mod error;
pub mod faceparams;
pub mod facestate;
pub mod gesture_matrix;
pub mod limits;
pub mod rigdrive;

pub use affected_mask::{
    DARKEN_FLOOR, FULL_WEIGHT_FRACTION, INSIDE_TOLERANCE, MIN_DOUBLE_AREA, MaskField, MaskInput,
    RECT_FRACTION, ViewportRect, WEIGHT_DEAD_ZONE, ZOOM_PADDING, affected_rect, composite_in_place,
    compute_mask, darken_factor, vertex_weights, zoom_rect,
};
pub use error::{FacestateError, FacestateResult};
pub use faceparams::{
    AppliedFaceFrame, ChannelSpec, FACE_PARAM_MAP, FACE_PARAM_SPEC, FACEPARAMS_FORMAT,
    FACEPARAMS_FRAMES_MAX, FaceFrame, FaceHeader, FaceMapping, FaceTake, GESTURE_EVENT_TYPES,
    GROUP_SPEC, GestureEvent, GroupSpec, apply_face_frame, parse_faceparams_stream,
};
pub use facestate::{
    BakedLine, BlinkDeclaration, BlinkRule, LIPSYNC_FORMAT, LineSequence, LipsyncAsset, LipsyncKey,
    LipsyncManifest, PANEL_CENSUS_FORMAT, PanelCensus, PanelChannel, RECIPES_FORMAT, Recipe,
    RecipeProtocol, RecipeTable, ScalarChannel, VisemeAnchor, apply_recipe, bake_line,
    blink_suppressed, canonical_json, census_from_glb, parse_baked_line, parse_line_sequence,
    parse_panel_census, parse_recipe_table, player_load, player_sample, q6, require_valid,
    value_sha256, verify_table,
};
pub use gesture_matrix::{
    CELL_COUNT, Condition, ExistingParam, GESTURE_COUNT, GESTURE_NAMES, GestureGrid,
    LAYER_BASE_NAME, LayerSpec, MatrixConfig, PARAM_LEFT, PARAM_RIGHT, ParamKind, STATE_STEP_X,
    STATE_STEP_Y, StateSpec, TransitionSpec, canonical_index, cell_index, generate_layer,
    unique_layer_name,
};
pub use rigdrive::{
    Endpoint, LM_RD_FORMAT, LM_RD_HEADER, LM_RD_MAP, LM_RD_NO_GROUPS, LM_RD_RANGE, LM_RD_TYPE,
    LM_RD_UNKNOWN_CHANNEL, LM_RD_UNKNOWN_GROUP, RIG_GROUPS, RIGDRIVE_FORMAT,
    RIGDRIVE_REPORT_FORMAT, RIGMAP_FORMAT, RigBone, RigDrive, RigFinding, RigMap, default_rigmap,
    drive_take, group_channels, group_landmarks, load_rigmap,
};

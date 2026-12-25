//! Shot execution binding (anime-studio quality plan Q1,
//! 2026-12-25): shot records stop being paperwork — a shot, or an
//! ordered scene of shots, compiles to the deterministic frame
//! schedule the execution steps consume.
//!
//! Production workflow adapted from anime-studio by seeconever
//! (MIT).
//!
//! The compiler is stateless, in lumen's document-in/report-out
//! idiom: the request carries the scene's shot records (id, route,
//! identity reference, declared frame and drawing counts, key
//! poses, hold spans) and the report carries the execution
//! document (`shot-execution/1`) as canonical JSON text plus its
//! SHA-256, so any surface can verify a compilation mechanically.
//! Compiling the same scene twice yields byte-identical documents.
//!
//! Routes are the production workflow's three: `layered_code`
//! (frames annotated as layer-stack frames), `spec_timeline`
//! (frames annotated with the shot's key placements), and
//! `stage3d` (frames annotated as layout frames). Route dispatch
//! is by route label; an uncarried label refuses by name, never a
//! silent substitution of another route.
//!
//! Hold spans are the timing law's own type
//! (`crate::timing::HoldSpan`, landed with the shot timing
//! instruments): one span type serves the check, the presets,
//! and this compiler. Span roles are the timing check's
//! concern, not the compiler's: a role on an input span is
//! accepted and not carried into the execution document.
//!
//! Every refusal is a named code (`E_SHOTBIND_*`); a compilation
//! either returns the whole document or refuses by name, never a
//! partial schedule. All arithmetic is integer-only with checked
//! accumulation; every collection is bounded before it is built.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::Deserialize;

use crate::timing::HoldSpan;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Format tag of the execution document this module emits.
pub const EXECUTION_FORMAT: &str = "shot-execution/1";

/// Most hold spans one shot may declare (the timing law's
/// bound, `crate::timing::MAX_SPANS`).
pub const MAX_SPANS_PER_SHOT: usize = 4096;
/// Most frames one shot may run: 600 s at 24 fps, the timing
/// instruments' shot bound in frame terms.
pub const MAX_SHOT_FRAMES: u32 = 14_400;
/// Most shots one scene compilation may bind.
pub const MAX_SCENE_SHOTS: usize = 512;
/// Most frames one scene compilation may schedule: one hour at
/// 24 fps.
pub const MAX_SCENE_FRAMES: u64 = 86_400;

/// The routes a shot may name, for refusal messages.
pub const ROUTES: &[&str] = &["layered_code", "spec_timeline", "stage3d"];

/// The key kinds a shot may declare, for refusal messages.
pub const KEY_KINDS: &[&str] = &["first", "extreme", "last"];

// ---------------------------------------------------------------------------
// Requests
// ---------------------------------------------------------------------------

/// One key pose of a shot. `first` annotates the shot's frame 0,
/// `last` its final frame, and `extreme` the first frame of the
/// hold span holding `drawing` (required for `extreme`). Keys are
/// annotated on `spec_timeline` shots; on other routes they are
/// carried but not annotated.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ShotKey {
    /// Key kind: first, extreme, or last. Unique per shot.
    pub kind: String,
    /// Drawing the key poses; required for `extreme`.
    pub drawing: Option<u32>,
}

/// One shot record of the scene.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ShotDef {
    /// Shot identifier; unique within the scene.
    pub id: String,
    /// Motion route: layered_code, spec_timeline, or stage3d.
    pub route: String,
    /// The keeper identity the shot performs; must be non-empty.
    pub identity_ref: String,
    /// The shot's total frame count; its hold spans must sum to
    /// it exactly.
    pub frames: u32,
    /// Declared distinct-drawing count: the compiler measures the
    /// distinct drawings across the shot's hold spans and refuses
    /// by name when the measurement differs.
    pub drawings: u32,
    /// The shot's key poses; kinds unique.
    #[serde(default)]
    pub keys: Vec<ShotKey>,
    /// The shot's hold spans, in frame order.
    pub holds: Vec<HoldSpan>,
}

/// Request for `shot_execute`: an ordered scene of shot records.
/// A single shot is a one-shot scene.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ShotExecuteReq {
    /// The scene's shots, in execution order.
    pub shots: Vec<ShotDef>,
}

// ---------------------------------------------------------------------------
// Canonical serialisation (the house form: sorted keys, compact
// separators, one trailing newline — the same writer the run/wave
// declarations use, so byte-stability is a property of one form)
// ---------------------------------------------------------------------------

fn canonical_json(value: &Value) -> String {
    crate::run_wave::canonical_json(value)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

// ---------------------------------------------------------------------------
// The compiler
// ---------------------------------------------------------------------------

/// Validate one shot's own fields and spans, returning its
/// measured distinct-drawing count. Scene-level checks (duplicate
/// ids, totals) live in `execute_scene`.
fn validate_shot(shot: &ShotDef) -> Result<u32, String> {
    if shot.id.is_empty() {
        return Err("E_SHOTBIND_SHOT_ID: a shot id must be non-empty".to_string());
    }
    if !ROUTES.contains(&shot.route.as_str()) {
        return Err(format!(
            "E_SHOTBIND_NO_ROUTE: shot {:?}: unknown route {:?}; routes: {}",
            shot.id,
            shot.route,
            ROUTES.join(", ")
        ));
    }
    if shot.identity_ref.is_empty() {
        return Err(format!(
            "E_SHOTBIND_IDENTITY_REF: shot {:?}: identity_ref must be non-empty",
            shot.id
        ));
    }
    if shot.frames == 0 || shot.frames > MAX_SHOT_FRAMES {
        return Err(format!(
            "E_SHOTBIND_SHOT_FRAMES: shot {:?}: frames {} outside 1..={MAX_SHOT_FRAMES}",
            shot.id, shot.frames
        ));
    }
    if shot.holds.len() > MAX_SPANS_PER_SHOT {
        return Err(format!(
            "E_SHOTBIND_SPAN_COUNT: shot {:?}: {} hold spans exceeds the \
             {MAX_SPANS_PER_SHOT}-span bound",
            shot.id,
            shot.holds.len()
        ));
    }
    let mut cursor: u64 = 0;
    let mut drawings: BTreeSet<u32> = BTreeSet::new();
    for (index, span) in shot.holds.iter().enumerate() {
        if span.frames == 0 {
            return Err(format!(
                "E_SHOTBIND_SPAN_FRAMES: shot {:?}: span {index} (drawing {}) \
                 lasts 0 frames; a hold lasts at least 1",
                shot.id, span.drawing
            ));
        }
        if u64::from(span.from_frame) != cursor {
            return Err(format!(
                "E_SHOTBIND_HOLD_TILING: shot {:?}: span {index} starts at \
                 frame {} but the previous span ends at {cursor}; spans \
                 must tile from frame 0 without gaps or overlaps",
                shot.id, span.from_frame
            ));
        }
        cursor += u64::from(span.frames);
        drawings.insert(span.drawing);
    }
    if cursor != u64::from(shot.frames) {
        return Err(format!(
            "E_SHOTBIND_HOLD_TILING: shot {:?}: hold spans sum to {cursor} \
             frames but the shot declares {}; spans must sum exactly",
            shot.id, shot.frames
        ));
    }
    let measured = u32::try_from(drawings.len()).unwrap_or(u32::MAX);
    if measured != shot.drawings {
        return Err(format!(
            "E_SHOTBIND_DRAWING_COUNT: shot {:?}: measured {measured} \
             distinct drawings across its hold spans but the shot \
             declares {}; measured must equal declared",
            shot.id, shot.drawings
        ));
    }
    let mut kinds: BTreeSet<&str> = BTreeSet::new();
    for key in &shot.keys {
        if !KEY_KINDS.contains(&key.kind.as_str()) {
            return Err(format!(
                "E_SHOTBIND_KEY_KIND: shot {:?}: unknown key kind {:?}; \
                 kinds: {}",
                shot.id,
                key.kind,
                KEY_KINDS.join(", ")
            ));
        }
        if !kinds.insert(key.kind.as_str()) {
            return Err(format!(
                "E_SHOTBIND_KEY_KIND: shot {:?}: key kind {:?} declared \
                 twice; kinds are unique per shot",
                shot.id, key.kind
            ));
        }
        if key.kind == "extreme" && key.drawing.is_none() {
            return Err(format!(
                "E_SHOTBIND_KEY_DRAWING: shot {:?}: the extreme key must \
                 name the drawing it poses",
                shot.id
            ));
        }
    }
    // The extreme key's span check runs where the annotation is
    // emitted (spec_timeline); the other routes carry keys
    // unannotated, as torogao's compile does.
    if shot.route == "spec_timeline" {
        for key in &shot.keys {
            if key.kind == "extreme" {
                let drawing = key.drawing.unwrap_or(0);
                if !shot.holds.iter().any(|span| span.drawing == drawing) {
                    return Err(format!(
                        "E_SHOTBIND_NO_SPAN_FOR_KEY: shot {:?}: the extreme \
                         key names drawing {drawing} but no hold span \
                         holds it",
                        shot.id
                    ));
                }
            }
        }
    }
    Ok(measured)
}

/// The frame a shot's key annotates, if the key annotates `local`
/// under the collision law: annotations are laid in the order
/// extreme, last, first, and a later placement overwrites an
/// earlier one on the same frame, so on a shared frame `first`
/// wins over `last`, and `last` over `extreme`.
fn key_annotation(shot: &ShotDef, local: u32) -> Option<&'static str> {
    let mut winner: Option<&'static str> = None;
    for kind in ["extreme", "last", "first"] {
        if key_annotation_is(shot, local, kind) {
            winner = Some(kind);
        }
    }
    winner
}

fn key_annotation_is(shot: &ShotDef, local: u32, kind: &str) -> bool {
    shot.keys.iter().filter(|key| key.kind == kind).any(|key| {
        let at = match kind {
            "extreme" => key.drawing.and_then(|drawing| {
                shot.holds
                    .iter()
                    .find(|span| span.drawing == drawing)
                    .map(|span| span.from_frame)
            }),
            "last" => Some(shot.frames - 1),
            _ => Some(0),
        };
        at == Some(local)
    })
}

/// Compile a scene of shot records to its execution document.
///
/// # Errors
/// Refuses by name (`E_SHOTBIND_*`) when the scene or any shot is
/// malformed: an empty or over-bound scene, a duplicate shot id,
/// an unknown route, an empty identity reference, hold spans that
/// do not tile the shot exactly, a measured drawing count that
/// differs from the declared one, a malformed key set, or a
/// `spec_timeline` extreme key naming a drawing no span holds.
pub fn execute_scene(req: &ShotExecuteReq) -> Result<Value, String> {
    if req.shots.is_empty() {
        return Err(
            "E_SHOTBIND_SCENE_EMPTY: a scene compilation names at least one shot".to_string(),
        );
    }
    if req.shots.len() > MAX_SCENE_SHOTS {
        return Err(format!(
            "E_SHOTBIND_SCENE_SHOTS: {} shots exceeds the {MAX_SCENE_SHOTS}-shot bound",
            req.shots.len()
        ));
    }
    let mut ids: BTreeSet<&str> = BTreeSet::new();
    let mut total_frames: u64 = 0;
    let mut measured_total: u64 = 0;
    let mut shot_rows: Vec<Value> = Vec::with_capacity(req.shots.len());
    let mut frame_rows: Vec<Value> = Vec::new();
    for shot in &req.shots {
        if !ids.insert(shot.id.as_str()) {
            return Err(format!(
                "E_SHOTBIND_DUPLICATE_SHOT: shot {:?} appears twice in the scene",
                shot.id
            ));
        }
        let measured = validate_shot(shot)?;
        total_frames += u64::from(shot.frames);
        if total_frames > MAX_SCENE_FRAMES {
            return Err(format!(
                "E_SHOTBIND_SCENE_FRAMES: the scene's shots sum past \
                 {MAX_SCENE_FRAMES} frames at shot {:?}",
                shot.id
            ));
        }
        measured_total += u64::from(measured);
        shot_rows.push(json!({
            "id": shot.id,
            "route": shot.route,
            "identity_ref": shot.identity_ref,
            "frames": shot.frames,
            "drawings_measured": measured,
            "spans": shot.holds.len(),
        }));
        for (span_index, span) in shot.holds.iter().enumerate() {
            for offset in 0..span.frames {
                let local = span.from_frame + offset;
                let mut row = json!({
                    "frame": frame_rows.len(),
                    "shot": shot.id,
                    "index": local,
                    "drawing": span.drawing,
                    "span": span_index,
                });
                match shot.route.as_str() {
                    "layered_code" => {
                        row["layer_stack"] = json!(true);
                    }
                    "stage3d" => {
                        row["layout"] = json!(true);
                    }
                    "spec_timeline" => {
                        if let Some(kind) = key_annotation(shot, local) {
                            row["key"] = json!(kind);
                        }
                    }
                    _ => {}
                }
                frame_rows.push(row);
            }
        }
    }
    let document = json!({
        "format": EXECUTION_FORMAT,
        "shots": shot_rows,
        "frames": frame_rows,
        "totals": {
            "shots": req.shots.len(),
            "frames": total_frames,
            "drawings_measured": measured_total,
        },
    });
    let canonical = canonical_json(&document);
    Ok(json!({
        "format": EXECUTION_FORMAT,
        "document": canonical,
        "sha256": sha256_hex(canonical.as_bytes()),
        "summary": {
            "shots": req.shots.len(),
            "frames": total_frames,
            "drawings_measured": measured_total,
        },
    }))
}

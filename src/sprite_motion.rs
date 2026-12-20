//! Sprite-motion host workflow: lumen's live wiring over its in-tree
//! sprite-motion crates (G-38, Owner ruling 2026-12-20).
//!
//! The 2026-12-19 fleet fold landed `crates/sprite-motion-core` and
//! `crates/lumen-sprite-motion` as workspace members, but no lumen
//! workflow called them: the SFW host's production path never
//! exercised the folded core. This module is that wiring. One
//! workflow entry point, [`run_sprite_motion`], drives the full
//! adapter workflow of record (skill `game-2d-operate-sprite-motion`
//! SS4-SS5) through the crates:
//!
//! 1. obtain a candidate clip — a built-in preset (the upstream-
//!    authored preset clips carried as mechanism data, e.g. `Run`)
//!    or a project-relative clips JSON document in the loose form
//!    the sprite-motion CLI reads;
//! 2. freeze and admit it through `lumen_sprite_motion::LumenProject`
//!    (`freeze_and_admit` — the core's named-refusal freeze path plus
//!    the adapter's canonical round-trip revalidation);
//! 3. sample the admitted clip fractionally through the core's
//!    Fritsch–Butland `between` sampler, including the loop seam;
//! 4. build the meister-spine `Registration` for the character from
//!    the project's admitted assets (SFW only, by construction).
//!
//! Contract summary:
//! - Accepted: exactly one of `preset` / `clips_path`; `progress`
//!   finite in [0, 1]; `frame` inside the clip's frame count;
//!   `rig_hash` and every `art_hashes` entry a SHA-256 hex digest
//!   (enforced by `Registration::new`, refused by name).
//! - Failure behavior: every refusal is a typed `LumenError` raised
//!   before any result is produced; the workflow writes nothing to
//!   disk. Core refusals surface unchanged in the error text.
//! - Bounds: a clips document is capped at `CLIPS_DOC_MAX_BYTES`;
//!   sampling is one pose (channel count of the clip, <= 24 by the
//!   core's own model).

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use lumen_sprite_motion::LumenProject;
use sprite_motion_core::freeze::clip_from_value;
use sprite_motion_core::json::{self, Value};
use sprite_motion_core::pose::{self, Clip};
use sprite_motion_core::{animal, frozen};

use crate::LumenError;

/// Largest clips JSON document the workflow will read.
pub const CLIPS_DOC_MAX_BYTES: u64 = 16 * 1024 * 1024;

// ---------------------------------------------------------------------------
// Request and result
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SpriteMotionRunRequest {
    /// Character the clip is admitted for.
    pub character_id: String,
    /// Built-in preset clip name (Idle, Walk, Run, Jump, Attack, or an
    /// animal preset). Exactly one of `preset` / `clips_path` is set.
    pub preset: Option<String>,
    /// Project-relative clips JSON document (one clip object or an
    /// array; the first clip is run). Exactly one of `preset` /
    /// `clips_path` is set.
    pub clips_path: Option<String>,
    /// Whole-frame index to sample at, inside the clip's frame count.
    pub frame: u32,
    /// Sub-frame progress in [0, 1] for the fractional sampler.
    pub progress: f64,
    /// SHA-256 (lowercase hex) of the character rig's canonical form.
    pub rig_hash: String,
    /// SHA-256 (lowercase hex) of each source-art artefact.
    #[serde(default)]
    pub art_hashes: Vec<String>,
    /// Freeze-chain provenance recorded on the registration.
    pub provenance: String,
}

/// What one sprite-motion workflow run produced.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct SpriteMotionRunResult {
    /// Character the clip was admitted for.
    pub character_id: String,
    /// Clip name from the candidate document / preset.
    pub clip_name: String,
    /// `sprite-motion/1` spec hash of the frozen, admitted clip.
    pub spec_hash: String,
    /// Frame count in the frozen window.
    pub frames: usize,
    /// Clip frame rate.
    pub fps: f64,
    /// Pose channel count.
    pub channels: usize,
    /// The whole-frame index that was sampled.
    pub sampled_frame: u32,
    /// The sub-frame progress that was sampled.
    pub progress: f64,
    /// The fractionally sampled pose (one value per channel).
    pub pose: Vec<f64>,
    /// The meister-spine registration manifest (`Registration::to_value`).
    pub registration: serde_json::Value,
}

// ---------------------------------------------------------------------------
// Clip loading
// ---------------------------------------------------------------------------

/// Resolve a project-relative `.json` path under `root`, refusing
/// absolute paths, escapes, and non-JSON extensions by name.
fn resolve_clips_path(root: &Path, user_path: &str) -> Result<PathBuf, LumenError> {
    if user_path.is_empty() {
        return Err(LumenError::PathRejected("empty path".to_string()));
    }
    let root = root
        .canonicalize()
        .map_err(|e| LumenError::PathRejected(format!("project root not accessible: {e}")))?;
    if Path::new(user_path).is_absolute() {
        return Err(LumenError::PathRejected(
            "absolute paths are not accepted; use a project-relative path".to_string(),
        ));
    }
    let candidate = root.join(user_path);
    let canonical = candidate.canonicalize().map_err(|_| {
        LumenError::PathRejected("file does not exist inside the project".to_string())
    })?;
    if !canonical.starts_with(&root) {
        return Err(LumenError::PathRejected(
            "path escapes the project root".to_string(),
        ));
    }
    match canonical.extension().and_then(|e| e.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("json") => Ok(canonical),
        _ => Err(LumenError::PathRejected(
            "only .json clip documents are accepted".to_string(),
        )),
    }
}

/// Parse a loose clips document (one clip object or an array; missing
/// `start`/`end`/`blend` default to the full range with no blend) —
/// the same loose form the sprite-motion CLI's `loose_clips` accepts.
fn loose_first_clip(value: &Value) -> Result<Clip, LumenError> {
    let item = match value {
        Value::Arr(items) => items
            .first()
            .ok_or_else(|| LumenError::DocInvalid("clip document holds no clips".to_string()))?,
        Value::Obj(_) => value,
        _ => {
            return Err(LumenError::DocInvalid(
                "clip document must be a clip object or an array of clips".to_string(),
            ));
        }
    };
    let mut pairs: Vec<(String, Value)> = match item {
        Value::Obj(pairs) => pairs.clone(),
        _ => {
            return Err(LumenError::DocInvalid(
                "each clip must be an object".to_string(),
            ));
        }
    };
    let frames_len = pairs
        .iter()
        .find(|(k, _)| k == "frames")
        .and_then(|(_, v)| v.as_arr())
        .map_or(0, |frames| frames.len());
    for (key, default) in [
        ("start", 0.0),
        ("end", frames_len.saturating_sub(1) as f64),
        ("blend", 0.0),
    ] {
        if !pairs.iter().any(|(k, _)| k == key) {
            pairs.push((key.to_string(), Value::Num(default)));
        }
    }
    clip_from_value(&Value::Obj(pairs)).map_err(|e| LumenError::DocInvalid(e.to_string()))
}

fn load_candidate(root: &Path, req: &SpriteMotionRunRequest) -> Result<Clip, LumenError> {
    match (&req.preset, &req.clips_path) {
        (Some(_), Some(_)) => Err(LumenError::BadParam(
            "set exactly one of preset / clips_path, not both".to_string(),
        )),
        (None, None) => Err(LumenError::BadParam(
            "one of preset / clips_path is required".to_string(),
        )),
        (Some(name), None) => pose::examples()
            .into_iter()
            .chain(animal::animal_examples())
            .find(|clip| clip.name == *name)
            .ok_or_else(|| LumenError::BadParam(format!("unknown sprite-motion preset: {name}"))),
        (None, Some(path)) => {
            let resolved = resolve_clips_path(root, path)?;
            let meta = std::fs::metadata(&resolved).map_err(LumenError::from)?;
            if meta.len() > CLIPS_DOC_MAX_BYTES {
                return Err(LumenError::PathRejected(format!(
                    "file larger than {CLIPS_DOC_MAX_BYTES} bytes"
                )));
            }
            let text =
                std::fs::read_to_string(&resolved).map_err(|e| LumenError::Io(e.to_string()))?;
            let value = json::parse(&text).map_err(|e| LumenError::DocInvalid(e.to_string()))?;
            loose_first_clip(&value)
        }
    }
}

// ---------------------------------------------------------------------------
// The workflow
// ---------------------------------------------------------------------------

/// Run the sprite-motion workflow end to end: load a candidate clip,
/// freeze and admit it through the lumen adapter, sample it
/// fractionally through the core sampler, and build the character's
/// meister registration from the admitted assets.
pub fn run_sprite_motion(
    root: &Path,
    req: &SpriteMotionRunRequest,
) -> Result<SpriteMotionRunResult, LumenError> {
    if req.character_id.trim().is_empty() {
        return Err(LumenError::BadParam("character_id is empty".to_string()));
    }
    if !req.progress.is_finite() || !(0.0..=1.0).contains(&req.progress) {
        return Err(LumenError::BadParam(
            "progress must lie in [0, 1]".to_string(),
        ));
    }
    let clip = load_candidate(root, req)?;
    if clip.frames.is_empty() {
        return Err(LumenError::DocInvalid(
            "candidate clip holds no frames".to_string(),
        ));
    }
    let frame = req.frame as usize;
    if frame >= clip.frames.len() {
        return Err(LumenError::BadParam(format!(
            "frame {} is outside the clip's {} frames",
            req.frame,
            clip.frames.len()
        )));
    }
    let mut project = LumenProject::new();
    let spec_hash = project
        .freeze_and_admit(&req.character_id, &clip)
        .map_err(|e| LumenError::DocInvalid(e.to_string()))?;
    let sampled = pose::between(&clip, frame, req.progress, true);
    let registration = project
        .registration(
            &req.character_id,
            &req.rig_hash,
            req.art_hashes.clone(),
            &req.provenance,
        )
        .map_err(|e| LumenError::BadParam(e.to_string()))?;
    let registration_json = json::write_compact(&registration.to_value());
    let registration_value: serde_json::Value = serde_json::from_str(&registration_json)
        .map_err(|e| LumenError::DocInvalid(format!("registration render: {e}")))?;
    Ok(SpriteMotionRunResult {
        character_id: req.character_id.clone(),
        clip_name: clip.name.clone(),
        spec_hash,
        frames: clip.frames.len(),
        fps: clip.fps,
        channels: sampled.len(),
        sampled_frame: req.frame,
        progress: req.progress,
        pose: sampled,
        registration: registration_value,
    })
}

/// Freeze a candidate clip and report its spec hash without the
/// sampling/registration legs — the admission half of the workflow,
/// kept separate so callers that only need the frozen form do not
/// pay for a registration they will not file.
pub fn freeze_admit(root: &Path, req: &SpriteMotionRunRequest) -> Result<String, LumenError> {
    let clip = load_candidate(root, req)?;
    let frozen_clip =
        frozen::freeze_clip(&clip).map_err(|e| LumenError::DocInvalid(e.to_string()))?;
    let mut project = LumenProject::new();
    project
        .admit(&req.character_id, &frozen_clip)
        .map_err(|e| LumenError::DocInvalid(e.to_string()))
}

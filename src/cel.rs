//! Cel shading (SK-0702) — lumen's native cel route, at
//! the MCP layer.
//!
//! The capability itself lives in the cel core
//! (`vendor/lumen-cel/src/`, compiled into this package as
//! `crate::cel_core` and standalone as the `lumen-cel`
//! workspace crate): the frozen `lumen-cel-spec/1` and
//! `lumen-cel-scene/1` documents, the deterministic
//! rasterizer, the section-9 census. This module is the
//! server wiring in the
//! house idiom: project-relative document paths resolved
//! inside the project root, typed `LumenError` refusals,
//! outputs written atomically. Two FULL-profile tools:
//!
//! - `cel_render` — render a scene under a spec, write
//!   the PNG, and return the frame hash WITH the census
//!   verdict over the frame just rendered (a render that
//!   fails its census says so in its own result).
//! - `cel_census` — judge an existing PNG against a spec
//!   (the scene document supplies the background the
//!   subject is measured against).
//!
//! Both judge by the one law: the cel crate's `validate()`
//! and census, unchanged. A spec or scene that fails
//! validation is refused before anything renders.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::cel_core::census::{CensusReport, census_frame, census_png};
use crate::cel_core::cel_error::CelError;
use crate::cel_core::render::{RenderOptions, render};
use crate::cel_core::scene::CelScene;
use crate::cel_core::spec::CelSpec;
use crate::{LumenError, resolve_sprite_path, resolve_write_path};

/// Largest cel document (spec or scene JSON) accepted.
pub const CEL_DOC_BYTES_MAX: u64 = 64 * 1024 * 1024;

/// Largest PNG accepted by `cel_census`.
pub const CEL_PNG_BYTES_MAX: u64 = 256 * 1024 * 1024;

fn cel_failed(e: CelError) -> LumenError {
    LumenError::DocInvalid(e.to_string())
}

/// Resolve a project-relative `.json` document path
/// inside the project root (the `resolve_vrm_path`
/// pattern, for cel documents).
fn resolve_cel_doc_path(
    user_path: &str,
    root: &Path,
    what: &str,
) -> Result<PathBuf, LumenError> {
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
        _ => Err(LumenError::PathRejected(format!(
            "only .json {what} documents are accepted"
        ))),
    }
}

fn read_cel_doc(root: &Path, user_path: &str, what: &str) -> Result<String, LumenError> {
    let path = resolve_cel_doc_path(user_path, root, what)?;
    let metadata = std::fs::metadata(&path)?;
    if metadata.len() > CEL_DOC_BYTES_MAX {
        return Err(LumenError::DocInvalid(format!(
            "{what} document is {} bytes; the limit is {CEL_DOC_BYTES_MAX}",
            metadata.len()
        )));
    }
    std::fs::read_to_string(&path).map_err(LumenError::from)
}

fn load_spec(root: &Path, user_path: &str) -> Result<CelSpec, LumenError> {
    let text = read_cel_doc(root, user_path, "spec")?;
    CelSpec::parse(&text).map_err(cel_failed)
}

fn load_scene(root: &Path, user_path: &str, spec: &CelSpec) -> Result<CelScene, LumenError> {
    let text = read_cel_doc(root, user_path, "scene")?;
    CelScene::parse(&text, spec.materials.len()).map_err(cel_failed)
}

/// Write `contents` to `path` via a sibling temp file +
/// rename, so a crash never leaves a torn frame behind.
fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), LumenError> {
    let tmp = path.with_extension("png.tmp");
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// Request for `cel_render`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct CelRenderReq {
    /// Project-relative `lumen-cel-scene/1` JSON document.
    pub scene: String,
    /// Project-relative `lumen-cel-spec/1` JSON document.
    pub spec: String,
    /// Project-relative output `.png` path.
    pub out: String,
}

/// The `cel_render` result: the frame's identity and the
/// section-9 census verdict over it.
#[derive(Debug, Serialize)]
pub struct CelRenderResult {
    /// The output path as requested.
    pub out: String,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// SHA-256 of the frame's RGBA8 bytes.
    pub frame_sha256: String,
    /// The census verdict over the rendered frame.
    pub census: CensusReport,
}

/// Render one cel still: scene + spec in, PNG out, census
/// verdict returned with the frame.
pub async fn cel_render(root: &Path, req: CelRenderReq) -> Result<CelRenderResult, LumenError> {
    let spec = load_spec(root, &req.spec)?;
    let scene = load_scene(root, &req.scene, &spec)?;
    let frame = render(&scene, &spec, &RenderOptions::default()).map_err(cel_failed)?;
    let png = frame.to_png().map_err(cel_failed)?;
    let out_path = resolve_write_path(&req.out, root, &["png"])?;
    write_atomic(&out_path, &png)?;
    let census = census_frame(&frame, &spec, scene.background);
    Ok(CelRenderResult {
        out: req.out,
        width: frame.width,
        height: frame.height,
        frame_sha256: frame.sha256_hex(),
        census,
    })
}

/// Request for `cel_census`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct CelCensusReq {
    /// Project-relative `.png` frame to judge.
    pub png: String,
    /// Project-relative `lumen-cel-spec/1` JSON document
    /// the frame is judged against.
    pub spec: String,
    /// Project-relative `lumen-cel-scene/1` JSON document
    /// (supplies the background the subject is measured
    /// against).
    pub scene: String,
}

/// Judge an existing PNG frame by the section-9 census.
pub async fn cel_census(root: &Path, req: CelCensusReq) -> Result<CensusReport, LumenError> {
    let spec = load_spec(root, &req.spec)?;
    let scene = load_scene(root, &req.scene, &spec)?;
    let png_path = resolve_sprite_path(&req.png, root)?;
    let metadata = std::fs::metadata(&png_path)?;
    if metadata.len() > CEL_PNG_BYTES_MAX {
        return Err(LumenError::DocInvalid(format!(
            "frame is {} bytes; the limit is {CEL_PNG_BYTES_MAX}",
            metadata.len()
        )));
    }
    let png = std::fs::read(&png_path)?;
    census_png(&png, &spec, scene.background).map_err(cel_failed)
}

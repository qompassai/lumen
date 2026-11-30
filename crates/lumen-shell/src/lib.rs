//! lumen-shell core — the playback half of lumen's U4 game
//! shell (DESIGN `lumen-engine-upgrade-20261129` section 5).
//!
//! A *project* is a directory holding a `lumen-stage/1`
//! document (`stage.json`): the rig path, the frozen clip
//! path, the render stage (canvas, background, scale, origin),
//! the atlas grid geometry, and identity pins. Loading a
//! project verifies every pin before anything plays: the rig
//! file's SHA-256, the clip's freeze hash (recomputed by
//! `lumen-engine`'s own validator during load), the hierarchy
//! hash the clip names, and each atlas file's SHA-256. A pin
//! mismatch is a refusal, never a warning.
//!
//! [`Playback`] is the shell's single playback core: the
//! Slint window and the headless `--verify` mode drive the
//! same `Playback`, so there is no second playback path to
//! drift. Playback wraps one `lumen-engine` session loaded
//! with the project's frozen clip; at the clip's end it holds
//! the last frame (the U4 fixture clips declare no loop).
//!
//! The stage document is a shell-side format: the rig format
//! declares an atlas's cell *count* per binding, and the grid
//! *shape* (columns) is presentation geometry, so it lives
//! here rather than in the rig.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::{Component, Path, PathBuf};

use lumen_engine::canonical::sha256_hex;
use lumen_engine::clip::Clip;
use lumen_engine::eval::EngineSession;
use lumen_engine::eval::Pose;
use lumen_render::{AtlasImage, FrameBuffer, Scene, Stage};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The stage document format this shell loads.
pub const STAGE_FORMAT: &str = "lumen-stage/1";

/// A typed refusal from the shell core: a stable code plus a
/// human message, in the lumen-engine style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellError {
    code: &'static str,
    message: String,
}

impl ShellError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> ShellError {
        ShellError {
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

impl fmt::Display for ShellError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ShellError {}

/// The result type every shell-core operation returns.
pub type ShellResult<T> = Result<T, ShellError>;

fn malformed(message: impl Into<String>) -> ShellError {
    ShellError::new("LMN-SHL-001", message)
}

fn io_error(context: &str, path: &Path, error: std::io::Error) -> ShellError {
    ShellError::new(
        "LMN-SHL-002",
        format!("{context} {} failed: {error}", path.display()),
    )
}

fn pin_error(message: impl Into<String>) -> ShellError {
    ShellError::new("LMN-SHL-003", message)
}

/// Identity pins a stage document may declare. Every declared
/// pin is checked at load; undeclared pins are simply absent
/// (the fixture project declares all of them).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pins {
    /// SHA-256 of the rig file's bytes.
    pub rig_sha256: Option<String>,
    /// The clip's freeze hash.
    pub clip_freeze: Option<String>,
    /// The hierarchy hash the clip must name.
    pub clip_rig: Option<String>,
    /// SHA-256 per atlas path.
    pub atlas_sha256: Vec<(String, String)>,
}

/// A parsed `lumen-stage/1` document.
#[derive(Debug, Clone, PartialEq)]
pub struct StageDoc {
    /// Project-relative rig path.
    pub rig: String,
    /// Project-relative clip path.
    pub clip: String,
    /// The render stage.
    pub stage: Stage,
    /// Grid columns per atlas path.
    pub atlas_columns: Vec<(String, u32)>,
    /// Declared identity pins.
    pub pins: Pins,
}

fn get_str<'a>(object: &'a serde_json::Map<String, Value>, key: &str) -> ShellResult<&'a str> {
    object
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| malformed(format!("stage field {key:?} is missing or not a string")))
}

fn get_u32(object: &serde_json::Map<String, Value>, key: &str) -> ShellResult<u32> {
    let value = object
        .get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| malformed(format!("stage field {key:?} is missing or not an integer")))?;
    u32::try_from(value).map_err(|_| malformed(format!("stage field {key:?}={value} exceeds u32")))
}

fn get_f32(object: &serde_json::Map<String, Value>, key: &str) -> ShellResult<f32> {
    let value = object
        .get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| malformed(format!("stage field {key:?} is missing or not a number")))?;
    Ok(value as f32)
}

impl StageDoc {
    /// Parses a stage document from its bytes.
    pub fn parse(bytes: &[u8]) -> ShellResult<StageDoc> {
        let doc: Value = serde_json::from_slice(bytes)
            .map_err(|error| malformed(format!("stage document is not valid JSON: {error}")))?;
        let object = doc
            .as_object()
            .ok_or_else(|| malformed("stage document is not a JSON object"))?;
        let format = get_str(object, "format")?;
        if format != STAGE_FORMAT {
            return Err(malformed(format!(
                "stage format {format:?} is not {STAGE_FORMAT:?}"
            )));
        }
        let canvas = object
            .get("canvas")
            .and_then(Value::as_object)
            .ok_or_else(|| malformed("stage field \"canvas\" is missing or not an object"))?;
        let background = object
            .get("background")
            .and_then(Value::as_array)
            .ok_or_else(|| malformed("stage field \"background\" is missing or not an array"))?;
        if background.len() != 4 {
            return Err(malformed("stage background must have exactly 4 components"));
        }
        let mut background_rgba = [0u8; 4];
        for (index, component) in background.iter().enumerate() {
            let value = component.as_u64().ok_or_else(|| {
                malformed("stage background components must be integers in 0..=255")
            })?;
            background_rgba[index] = u8::try_from(value).map_err(|_| {
                malformed("stage background components must be integers in 0..=255")
            })?;
        }
        let origin = object
            .get("origin")
            .and_then(Value::as_array)
            .ok_or_else(|| malformed("stage field \"origin\" is missing or not an array"))?;
        if origin.len() != 2 {
            return Err(malformed("stage origin must have exactly 2 components"));
        }
        let origin = [
            origin[0]
                .as_f64()
                .ok_or_else(|| malformed("stage origin must be numeric"))? as f32,
            origin[1]
                .as_f64()
                .ok_or_else(|| malformed("stage origin must be numeric"))? as f32,
        ];
        let stage = Stage::new(
            get_u32(canvas, "width")?,
            get_u32(canvas, "height")?,
            background_rgba,
            get_f32(object, "pixels_per_unit")?,
            origin,
        )
        .map_err(|error| malformed(error.message().to_string()))?;
        let atlases = object
            .get("atlases")
            .and_then(Value::as_object)
            .ok_or_else(|| malformed("stage field \"atlases\" is missing or not an object"))?;
        let mut atlas_columns = Vec::new();
        for (path, spec) in atlases {
            let spec = spec
                .as_object()
                .ok_or_else(|| malformed(format!("atlas {path:?} spec is not an object")))?;
            atlas_columns.push((path.clone(), get_u32(spec, "columns")?));
        }
        let mut pins = Pins::default();
        if let Some(pin_object) = object.get("pins").and_then(Value::as_object) {
            if let Some(value) = pin_object.get("rig_sha256") {
                pins.rig_sha256 = Some(
                    value
                        .as_str()
                        .ok_or_else(|| malformed("pin rig_sha256 is not a string"))?
                        .to_string(),
                );
            }
            if let Some(value) = pin_object.get("clip_freeze") {
                pins.clip_freeze = Some(
                    value
                        .as_str()
                        .ok_or_else(|| malformed("pin clip_freeze is not a string"))?
                        .to_string(),
                );
            }
            if let Some(value) = pin_object.get("clip_rig") {
                pins.clip_rig = Some(
                    value
                        .as_str()
                        .ok_or_else(|| malformed("pin clip_rig is not a string"))?
                        .to_string(),
                );
            }
            if let Some(atlas_pins) = pin_object.get("atlas_sha256").and_then(Value::as_object) {
                for (path, value) in atlas_pins {
                    let hash = value.as_str().ok_or_else(|| {
                        malformed(format!("pin for atlas {path:?} is not a string"))
                    })?;
                    pins.atlas_sha256.push((path.clone(), hash.to_string()));
                }
            }
        }
        Ok(StageDoc {
            rig: get_str(object, "rig")?.to_string(),
            clip: get_str(object, "clip")?.to_string(),
            stage,
            atlas_columns,
            pins,
        })
    }
}

/// Resolves a project-relative path, refusing anything that
/// would escape the project directory.
fn project_path(project_dir: &Path, relative: &str) -> ShellResult<PathBuf> {
    let path = Path::new(relative);
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            _ => {
                return Err(malformed(format!(
                    "project path {relative:?} is not a clean relative path"
                )));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(malformed(format!("project path {relative:?} is empty")));
    }
    Ok(project_dir.join(clean))
}

/// Reads one project file, mapping failures to a refusal.
fn read_project_file(project_dir: &Path, relative: &str) -> ShellResult<Vec<u8>> {
    let path = project_path(project_dir, relative)?;
    std::fs::read(&path).map_err(|error| io_error("reading", &path, error))
}

/// A loaded project in playback: one engine session plus the
/// render scene, with the current frame rendered on demand.
pub struct Playback {
    stage_doc: StageDoc,
    session: EngineSession,
    scene: Scene,
    clip: Clip,
    rendered: Option<(i64, FrameBuffer)>,
}

impl Playback {
    /// Loads a project directory: parses the stage document,
    /// verifies every declared pin, opens the engine session,
    /// loads the frozen clip, and builds the render scene.
    pub fn load(project_dir: &Path) -> ShellResult<Playback> {
        let stage_bytes = read_project_file(project_dir, "stage.json")?;
        let stage_doc = StageDoc::parse(&stage_bytes)?;

        let rig_bytes = read_project_file(project_dir, &stage_doc.rig)?;
        if let Some(expected) = &stage_doc.pins.rig_sha256 {
            let actual = sha256_hex(&rig_bytes);
            if actual != *expected {
                return Err(pin_error(format!(
                    "rig file hash {actual} does not match the stage pin {expected}"
                )));
            }
        }
        let rig = lumen_engine::rig::Rig::parse(&rig_bytes)
            .map_err(|error| ShellError::new("LMN-SHL-004", format!("rig rejected: {error}")))?;

        let clip_bytes = read_project_file(project_dir, &stage_doc.clip)?;
        let mut session = EngineSession::new(rig.clone());
        let clip = session
            .load_clip(&clip_bytes)
            .map_err(|error| ShellError::new("LMN-SHL-004", format!("clip rejected: {error}")))?;
        if let Some(expected) = &stage_doc.pins.clip_freeze {
            match &clip.freeze_sha256 {
                Some(actual) if actual == expected => {}
                Some(actual) => {
                    return Err(pin_error(format!(
                        "clip freeze hash {actual} does not match the stage pin {expected}"
                    )));
                }
                None => {
                    return Err(pin_error(
                        "stage pins a clip freeze hash but the clip is not frozen",
                    ));
                }
            }
        }
        if let Some(expected) = &stage_doc.pins.clip_rig
            && clip.rig != *expected
        {
            return Err(pin_error(format!(
                "clip names hierarchy {} but the stage pins {expected}",
                clip.rig
            )));
        }

        let mut scene = Scene::new(stage_doc.stage.clone());
        for binding in &rig.sprites {
            let columns = stage_doc
                .atlas_columns
                .iter()
                .find(|(path, _)| path == &binding.atlas)
                .map(|(_, columns)| *columns)
                .ok_or_else(|| {
                    malformed(format!(
                        "stage declares no grid for atlas {:?}",
                        binding.atlas
                    ))
                })?;
            let atlas_bytes = read_project_file(project_dir, &binding.atlas)?;
            if let Some((_, expected)) = stage_doc
                .pins
                .atlas_sha256
                .iter()
                .find(|(path, _)| path == &binding.atlas)
            {
                let actual = sha256_hex(&atlas_bytes);
                if actual != *expected {
                    return Err(pin_error(format!(
                        "atlas {:?} hash {actual} does not match the stage pin {expected}",
                        binding.atlas
                    )));
                }
            }
            let image = AtlasImage::decode_png(&atlas_bytes).map_err(|error| {
                ShellError::new("LMN-SHL-004", format!("atlas rejected: {error}"))
            })?;
            scene
                .add_atlas(&binding.atlas, image, columns)
                .map_err(|error| {
                    ShellError::new("LMN-SHL-004", format!("scene rejected: {error}"))
                })?;
        }

        Ok(Playback {
            stage_doc,
            session,
            scene,
            clip,
            rendered: None,
        })
    }

    /// The loaded stage document.
    pub fn stage_doc(&self) -> &StageDoc {
        &self.stage_doc
    }

    /// The loaded clip's typed model.
    pub fn clip(&self) -> &Clip {
        &self.clip
    }

    /// The rig's display name.
    pub fn rig_name(&self) -> &str {
        self.session.rig().name.as_str()
    }

    /// The clip's frame range `(start, end)`.
    pub fn range(&self) -> (i64, i64) {
        (self.clip.range_start, self.clip.range_end)
    }

    /// The current frame.
    pub fn frame(&self) -> i64 {
        self.session.frame()
    }

    /// The current evaluated pose.
    pub fn pose(&self) -> &Pose {
        self.session.pose()
    }

    /// The current pose's canonical hash.
    pub fn pose_hash(&self) -> String {
        self.session.pose().hash()
    }

    /// Advances one frame, holding at the clip's end.
    pub fn advance(&mut self) -> ShellResult<&Pose> {
        if self.session.frame() < self.clip.range_end {
            self.session.step(1).map_err(|error| {
                ShellError::new("LMN-SHL-004", format!("step rejected: {error}"))
            })?;
        }
        Ok(self.session.pose())
    }

    /// Seeks to a frame, clamped into the clip's range.
    pub fn seek(&mut self, frame: i64) -> ShellResult<&Pose> {
        let target = frame.clamp(self.clip.range_start, self.clip.range_end);
        self.session
            .seek(target)
            .map_err(|error| ShellError::new("LMN-SHL-004", format!("seek rejected: {error}")))?;
        Ok(self.session.pose())
    }

    /// Renders the current frame (cached per frame: the pose
    /// is a pure function of the frame under a fixed clip).
    pub fn render(&mut self) -> ShellResult<&FrameBuffer> {
        let frame = self.session.frame();
        if self.rendered.as_ref().map(|(at, _)| *at) != Some(frame) {
            let rendered = self
                .scene
                .render(self.session.rig(), self.session.pose())
                .map_err(|error| {
                    ShellError::new("LMN-SHL-004", format!("render rejected: {error}"))
                })?;
            self.rendered = Some((frame, rendered));
        }
        Ok(&self.rendered.as_ref().expect("just rendered").1)
    }

    /// One digest line for the current frame:
    /// `{frame} {pose_hash} {frame_hash}`.
    pub fn digest_line(&mut self) -> ShellResult<String> {
        let frame_hash = self.render()?.hash();
        Ok(format!(
            "{} {} {}",
            self.session.frame(),
            self.pose_hash(),
            frame_hash
        ))
    }

    /// The sequence digest over a run of digest lines: SHA-256
    /// of the lines joined with `\n`, each line terminated.
    pub fn sequence_digest(lines: &[String]) -> String {
        let mut hasher = Sha256::new();
        for line in lines {
            hasher.update(line.as_bytes());
            hasher.update(b"\n");
        }
        format!("{:x}", hasher.finalize())
    }
}

/// Composes a horizontal contact sheet from rendered frames
/// with a fixed gap, encoded as PNG bytes.
pub fn contact_sheet(
    frames: &[&FrameBuffer],
    gap: u32,
    gap_colour: [u8; 4],
) -> ShellResult<Vec<u8>> {
    if frames.is_empty() {
        return Err(malformed("contact sheet needs at least one frame"));
    }
    let height = frames[0].height();
    if frames.iter().any(|frame| frame.height() != height) {
        return Err(malformed("contact sheet frames differ in height"));
    }
    let width =
        frames.iter().map(|frame| frame.width()).sum::<u32>() + gap * (frames.len() as u32 - 1);
    let mut rgba = Vec::with_capacity((width as usize) * (height as usize) * 4);
    for y in 0..height {
        let mut x_cursor = 0usize;
        for (index, frame) in frames.iter().enumerate() {
            if index > 0 {
                for _ in 0..gap {
                    rgba.extend_from_slice(&gap_colour);
                }
                x_cursor += gap as usize;
            }
            let row_start = (y as usize) * (frame.width() as usize) * 4;
            let row = &frame.pixels()[row_start..row_start + (frame.width() as usize) * 4];
            rgba.extend_from_slice(row);
            x_cursor += frame.width() as usize;
        }
        debug_assert_eq!(x_cursor, width as usize);
    }
    let image = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| malformed("contact sheet buffer does not match its dimensions"))?;
    let mut bytes = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(|error| {
            ShellError::new(
                "LMN-SHL-005",
                format!("contact sheet encode failed: {error}"),
            )
        })?;
    Ok(bytes.into_inner())
}

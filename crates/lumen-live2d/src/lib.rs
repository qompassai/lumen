//! lumen-live2d — Live2D Cubism runtime and editing, in
//! lumen's own tree.
//!
//! The crate reads moc3 version 5 (the layout recovered by
//! the estate's format census; see `moc3`), evaluates flat
//! rigs — parameters with their bindings and per-keyform
//! geometry, draw-order groups, and the physics3 / motion3 /
//! exp3 companions where a model carries them (`eval`) —
//! renders the posed meshes through `lumen-render`'s mesh
//! route (`render`), and authors rigs in the estate flat-rig
//! spec form: the same JSON shape fathom's writer consumes,
//! validated by the same rules, emitted by this crate's own
//! writer (`spec`, `write`).
//!
//! # The envelope, named
//!
//! Flat rigs (art-mesh keyforms) are the proven envelope.
//! **Deformers are refused by name** wherever posing or
//! authoring would need them: the deformer table is read and
//! counted, but the warp/rotation keyform *data* sections are
//! not covered by the recovered format evidence, so a rig
//! whose deformers this crate cannot pose is never silently
//! approximated. A drawable whose parent deformer is set
//! renders its stored keyform positions unwarped. Clipping
//! masks and drawable flag bits are carried end-to-end and
//! not applied by the v1 raster path. Commercial-runtime
//! loadability is unverified estate-wide; the gate of record
//! is this reader and fathom's reader agreeing.
//!
//! # Binding keys (a recovery this crate adds)
//!
//! The binding key *values* sit at offset-table entry 77,
//! with per-binding begins at entry 75 and counts at entry
//! 76 — verified firsthand on the census corpus specimen
//! atomholly (entry 75 is exactly the cumulative sum of the
//! counts in binding order; the entry-77 groups parse 36/36
//! in-range and non-decreasing). The reader recovers keys
//! when those sections validate and the writer emits them.
//! A binary without key sections (everything fathom's writer
//! has emitted) evaluates with keys evenly spaced over each
//! parameter's range — exact for specs whose keys are evenly
//! spaced, and the named estate convention for keyless files.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::{Path, PathBuf};

use serde_json::Value;

pub mod drive;
pub mod emotion;
pub mod eval;
pub mod moc3;
pub mod render;
pub mod spec;
pub mod write;

pub use moc3::Moc3Model;

/// A typed refusal: a stable code plus a human message, in
/// the lumen-engine style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Live2dError {
    code: &'static str,
    message: String,
}

impl Live2dError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> Live2dError {
        Live2dError {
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

impl fmt::Display for Live2dError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for Live2dError {}

/// The result type every crate operation returns.
pub type Live2dResult<T> = Result<T, Live2dError>;

pub(crate) fn malformed(message: impl Into<String>) -> Live2dError {
    Live2dError::new("LMN-L2D-001", message)
}

pub(crate) fn unsupported(message: impl Into<String>) -> Live2dError {
    Live2dError::new("LMN-L2D-002", message)
}

pub(crate) fn io_failed(message: impl Into<String>) -> Live2dError {
    Live2dError::new("LMN-L2D-003", message)
}

/// One motion companion of a model set: its group, the file
/// it was loaded from, and the parsed motion3 document.
#[derive(Debug, Clone, PartialEq)]
pub struct MotionDoc {
    /// The motion group (model3 Motions key).
    pub group: String,
    /// The file name inside the model directory.
    pub file: String,
    /// The motion3 document.
    pub document: Value,
}

/// One expression companion of a model set.
#[derive(Debug, Clone, PartialEq)]
pub struct ExpressionDoc {
    /// The expression name (model3 Expressions entry).
    pub name: String,
    /// The file name inside the model directory.
    pub file: String,
    /// The exp3 document.
    pub document: Value,
}

/// A loaded model set: the parsed moc3 plus everything its
/// model3.json references, resolved inside one directory.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelSet {
    /// The directory the set was loaded from.
    pub dir: PathBuf,
    /// The moc3 file name inside the directory.
    pub moc_file: String,
    /// The parsed moc3.
    pub moc: Moc3Model,
    /// Texture paths, relative to the directory, in
    /// FileReferences order (drawable texture numbers index
    /// this list).
    pub textures: Vec<String>,
    /// The physics3 document and its file name, when the
    /// model carries one.
    pub physics: Option<(String, Value)>,
    /// Motion companions, in model3 order.
    pub motions: Vec<MotionDoc>,
    /// Expression companions, in model3 order.
    pub expressions: Vec<ExpressionDoc>,
    /// Parameter groups from model3 (EyeBlink / LipSync):
    /// (group name, parameter IDs).
    pub groups: Vec<(String, Vec<String>)>,
}

/// Loads one JSON document from a file inside a directory.
fn load_json(dir: &Path, file: &str) -> Live2dResult<Value> {
    let path = dir.join(file);
    let bytes = std::fs::read(&path)
        .map_err(|error| io_failed(format!("cannot read {}: {error}", path.display())))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| malformed(format!("{} is not valid JSON: {error}", path.display())))
}

/// Loads a model set from a directory holding a
/// `.model3.json`: the model3 document names the moc3, the
/// textures, and the companions; every named file must
/// exist and parse. A directory with exactly one
/// `.model3.json` is unambiguous; more than one is a named
/// refusal (name the file through [`load_model_set_named`]).
pub fn load_model_set(dir: &Path) -> Live2dResult<ModelSet> {
    let mut model3_files: Vec<PathBuf> = Vec::new();
    let entries = std::fs::read_dir(dir)
        .map_err(|error| io_failed(format!("cannot list {}: {error}", dir.display())))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| io_failed(format!("cannot list {}: {error}", dir.display())))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".model3.json") {
            model3_files.push(entry.path());
        }
    }
    model3_files.sort();
    match model3_files.len() {
        0 => Err(malformed(format!("no .model3.json in {}", dir.display()))),
        1 => {
            let name = model3_files[0]
                .file_name()
                .expect("listed file has a name")
                .to_string_lossy()
                .into_owned();
            load_model_set_named(dir, &name)
        }
        _ => Err(malformed(format!(
            "{} holds {} .model3.json files; name one explicitly",
            dir.display(),
            model3_files.len()
        ))),
    }
}

/// Loads the model set named by one `.model3.json` file
/// inside `dir`.
pub fn load_model_set_named(dir: &Path, model3_file: &str) -> Live2dResult<ModelSet> {
    let document = load_json(dir, model3_file)?;
    let refs = document
        .get("FileReferences")
        .and_then(Value::as_object)
        .ok_or_else(|| malformed(format!("{model3_file} carries no FileReferences object")))?;
    let moc_file = refs
        .get("Moc")
        .and_then(Value::as_str)
        .ok_or_else(|| malformed(format!("{model3_file} FileReferences.Moc is missing")))?
        .to_string();
    let moc_path = dir.join(&moc_file);
    let moc_bytes = std::fs::read(&moc_path)
        .map_err(|error| io_failed(format!("cannot read {}: {error}", moc_path.display())))?;
    let moc = moc3::parse_moc3(&moc_bytes)?;
    let textures: Vec<String> = refs
        .get("Textures")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let physics = match refs.get("Physics").and_then(Value::as_str) {
        Some(file) => Some((file.to_string(), load_json(dir, file)?)),
        None => None,
    };
    let mut motions = Vec::new();
    if let Some(groups) = refs.get("Motions").and_then(Value::as_object) {
        for (group, entries) in groups {
            if let Some(entries) = entries.as_array() {
                for entry in entries {
                    if let Some(file) = entry.get("File").and_then(Value::as_str) {
                        motions.push(MotionDoc {
                            group: group.clone(),
                            file: file.to_string(),
                            document: load_json(dir, file)?,
                        });
                    }
                }
            }
        }
    }
    let mut expressions = Vec::new();
    if let Some(entries) = refs.get("Expressions").and_then(Value::as_array) {
        for entry in entries {
            let name = entry.get("Name").and_then(Value::as_str).unwrap_or("");
            if let Some(file) = entry.get("File").and_then(Value::as_str) {
                expressions.push(ExpressionDoc {
                    name: name.to_string(),
                    file: file.to_string(),
                    document: load_json(dir, file)?,
                });
            }
        }
    }
    let mut groups = Vec::new();
    if let Some(entries) = document.get("Groups").and_then(Value::as_array) {
        for entry in entries {
            let name = entry
                .get("Name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let ids: Vec<String> = entry
                .get("Ids")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            groups.push((name, ids));
        }
    }
    Ok(ModelSet {
        dir: dir.to_path_buf(),
        moc_file,
        moc,
        textures,
        physics,
        motions,
        expressions,
        groups,
    })
}

//! The multiplane staging editor core: a
//! `lumen-multiplane/1` scene document under edit, and the
//! command stack every mutation flows through.
//!
//! Built to the estate editor command-stack standard
//! (2026-11-30): all mutations flow through named commands;
//! no direct-mutation path exists. The stack machinery is
//! the shared [`lumen_editor_core`] protocol —
//! clone-validate-commit execution, exact undo/redo, an
//! inspectable stack — and this crate supplies the two
//! things that are the staging editor's own: the scene
//! document type and the staging command vocabulary.
//!
//! A command is data — targets, before-values, after-values,
//! whole sub-document fragments for structural edits — never
//! a closure, so the stack is inspectable and serialisable.
//! Widgets render state and issue commands; they hold no
//! write path of their own. A command whose result would
//! fail the multiplane validator is refused and the document
//! is left untouched: the validator is the editor's
//! invariant, checked on every execute, undo, and redo.
//!
//! The document is the `lumen-multiplane/1` scene — the
//! same format `lumen-engine` validates, freezes, and
//! resolves. Editing thaws: the first executed command
//! drops the freeze block, and an explicit freeze re-freezes
//! through the module's own freeze path. There is no second
//! format, and the document's untouched fragments are
//! preserved byte-for-byte: the editor holds the document
//! itself, not a re-serialisation of the typed model, so a
//! save with no edits is the input's canonical bytes.

#![forbid(unsafe_code)]

use std::fmt;

use lumen_editor_core::{CommandStack, StackEntry};
use lumen_engine::multiplane::{self, CameraKey, LayerKey, Multiplane, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// A typed refusal from the editor layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorError {
    message: String,
}

impl EditorError {
    fn new(message: impl Into<String>) -> EditorError {
        EditorError {
            message: message.into(),
        }
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for EditorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for EditorError {}

impl From<multiplane::MpError> for EditorError {
    fn from(error: multiplane::MpError) -> Self {
        EditorError::new(error.to_string())
    }
}

impl From<serde_json::Error> for EditorError {
    fn from(error: serde_json::Error) -> Self {
        EditorError::new(format!("document is not JSON: {error}"))
    }
}

/// The result type every editor operation returns.
pub type EditorResult<T> = Result<T, EditorError>;

/// A multiplane scene document under edit: the document
/// itself (the working state every command mutates) and the
/// typed model the validator builds from it (the read model
/// the surface renders and the builders read before-values
/// from). The typed model is refreshed from the document
/// after every committed edit; it is never written back, so
/// nothing the validator normalised — an omitted `interp`,
/// a field's spelling — is ever silently rewritten.
#[derive(Debug, Clone, PartialEq)]
pub struct Stage {
    document: Value,
    scene: Multiplane,
}

impl Stage {
    /// Opens a scene document (working or frozen) for
    /// editing. The document must pass the multiplane
    /// validator in full.
    pub fn open(bytes: &[u8]) -> EditorResult<Stage> {
        let scene = multiplane::parse_scene(bytes)?;
        let document: Value = serde_json::from_slice(bytes)?;
        Ok(Stage { document, scene })
    }

    /// The typed scene model, current as of the last
    /// committed edit.
    pub fn scene(&self) -> &Multiplane {
        &self.scene
    }

    /// The document under edit.
    pub fn document(&self) -> &Value {
        &self.document
    }

    /// Whether the document still carries its freeze block
    /// (no command has executed since it was opened).
    pub fn is_frozen(&self) -> bool {
        self.document.get("freeze").is_some()
    }

    /// The working document's canonical bytes: the freeze
    /// block absent (an edited document is a working
    /// document until re-frozen).
    pub fn to_bytes(&self) -> String {
        multiplane::canonical_bytes(&self.document)
    }

    /// Freezes the edited document through the multiplane
    /// freeze path and returns the frozen canonical bytes.
    /// The stage itself stays a working document.
    pub fn freeze_bytes(&self) -> EditorResult<String> {
        let mut working = self.document.clone();
        if let Some(object) = working.as_object_mut() {
            object.remove("freeze");
        }
        let frozen = multiplane::freeze_scene(&working)?;
        Ok(lumen_engine::canonical::to_canonical_json(&frozen))
    }

    /// The module's human-legible staging sheet over the
    /// current scene — the same rendering the code surface
    /// reads a staging by.
    pub fn staging_sheet(&self) -> String {
        multiplane::staging_sheet(&self.scene)
    }

    /// Rebuilds the typed model from the document. Called
    /// by the editor after every committed stack operation.
    fn refresh(&mut self) -> EditorResult<()> {
        self.scene = multiplane::validate_document(&self.document)?;
        Ok(())
    }
}

impl lumen_editor_core::Document for Stage {
    type Error = EditorError;

    fn validate(&self) -> EditorResult<()> {
        multiplane::validate_document(&self.document)?;
        Ok(())
    }

    fn thaw(&mut self) {
        if let Some(object) = self.document.as_object_mut() {
            object.remove("freeze");
        }
    }
}

// ---------------------------------------------------------------------
// Document machinery. These are the only write paths to the
// document, and only Command::apply_direction calls them.
// ---------------------------------------------------------------------

fn root_mut(document: &mut Value) -> &mut Map<String, Value> {
    document
        .as_object_mut()
        .expect("a validated scene document is an object")
}

fn pegbars_mut(document: &mut Value) -> EditorResult<&mut Vec<Value>> {
    root_mut(document)
        .get_mut("pegbars")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| EditorError::new("the document carries no pegbar array"))
}

fn layers_mut(document: &mut Value) -> EditorResult<&mut Vec<Value>> {
    root_mut(document)
        .get_mut("layers")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| EditorError::new("the document carries no layer array"))
}

fn camera_mut(document: &mut Value) -> EditorResult<&mut Map<String, Value>> {
    root_mut(document)
        .get_mut("camera")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| EditorError::new("the document carries no camera object"))
}

fn name_of(item: &Value) -> Option<&str> {
    item.get("name").and_then(Value::as_str)
}

fn find_named(items: &[Value], name: &str, what: &str) -> EditorResult<usize> {
    items
        .iter()
        .position(|item| name_of(item) == Some(name))
        .ok_or_else(|| EditorError::new(format!("no {what} named {name:?}")))
}

fn pegbar_mut<'a>(document: &'a mut Value, name: &str) -> EditorResult<&'a mut Map<String, Value>> {
    let pegbars = pegbars_mut(document)?;
    let index = find_named(pegbars, name, "pegbar")?;
    pegbars[index]
        .as_object_mut()
        .ok_or_else(|| EditorError::new(format!("pegbar {name:?} is not an object")))
}

fn layer_mut<'a>(document: &'a mut Value, name: &str) -> EditorResult<&'a mut Map<String, Value>> {
    let layers = layers_mut(document)?;
    let index = find_named(layers, name, "layer")?;
    layers[index]
        .as_object_mut()
        .ok_or_else(|| EditorError::new(format!("layer {name:?} is not an object")))
}

fn keys_mut<'a>(owner: &'a mut Map<String, Value>, what: &str) -> EditorResult<&'a mut Vec<Value>> {
    owner
        .get_mut("keys")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| EditorError::new(format!("{what} carries no key array")))
}

fn insert_at(items: &mut Vec<Value>, index: usize, item: Value, what: &str) -> EditorResult<()> {
    if index > items.len() {
        return Err(EditorError::new(format!(
            "{what} index {index} is past the end ({})",
            items.len()
        )));
    }
    items.insert(index, item);
    Ok(())
}

fn remove_at(items: &mut Vec<Value>, index: usize, what: &str) -> EditorResult<Value> {
    if index >= items.len() {
        return Err(EditorError::new(format!(
            "{what} index {index} does not exist ({})",
            items.len()
        )));
    }
    Ok(items.remove(index))
}

fn replace_at(items: &mut [Value], index: usize, item: Value, what: &str) -> EditorResult<()> {
    if index >= items.len() {
        return Err(EditorError::new(format!(
            "{what} index {index} does not exist ({})",
            items.len()
        )));
    }
    items[index] = item;
    Ok(())
}

fn set_field(owner: &mut Map<String, Value>, field: &str, value: Value) {
    owner.insert(field.to_string(), value);
}

fn vec2_value(point: Vec2) -> Value {
    json!([point[0], point[1]])
}

/// The document fragment for one camera key, spelled as
/// the format's field set.
pub fn camera_key_value(key: &CameraKey) -> Value {
    json!({
        "frame": key.frame,
        "centre": vec2_value(key.centre),
        "zoom": key.zoom,
        "rotation_deg": key.rotation_deg,
        "interp": key.interp,
    })
}

/// The document fragment for one layer key, spelled as
/// the format's field set.
pub fn layer_key_value(key: &LayerKey) -> Value {
    json!({
        "frame": key.frame,
        "position": vec2_value(key.position),
        "rotation_deg": key.rotation_deg,
        "scale": vec2_value(key.scale),
        "shear": vec2_value(key.shear),
        "interp": key.interp,
    })
}

// ---------------------------------------------------------------------
// The staging command vocabulary. Every field of the
// lumen-multiplane/1 document is reachable by exactly one
// command class; a command carries the before-values its
// revert restores and the after-values its apply writes.
// ---------------------------------------------------------------------

/// One named staging edit, carried as data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Rename the scene.
    SetName {
        /// The name before the edit.
        before: String,
        /// The name after the edit.
        after: String,
    },
    /// Set the frame rate (numerator, denominator).
    SetRate {
        /// The rate before the edit.
        before: (u64, u64),
        /// The rate after the edit.
        after: (u64, u64),
    },
    /// Set the scene's frame range (start, end).
    SetRange {
        /// The range before the edit.
        before: (i64, i64),
        /// The range after the edit.
        after: (i64, i64),
    },
    /// Insert a pegbar at `index`.
    AddPegbar {
        /// Where the pegbar lands in the pegbar list.
        index: usize,
        /// The pegbar's document fragment.
        pegbar: Value,
    },
    /// Remove the pegbar at `index`.
    RemovePegbar {
        /// Where the pegbar sat in the pegbar list.
        index: usize,
        /// The removed pegbar's document fragment.
        pegbar: Value,
    },
    /// Rename a pegbar; `layers` names every layer that
    /// registers to it, whose references move with the name.
    RenamePegbar {
        /// The name before the edit.
        before: String,
        /// The name after the edit.
        after: String,
        /// Layers referencing the pegbar, in document order.
        layers: Vec<String>,
    },
    /// Move a pegbar's origin.
    SetPegbarOrigin {
        /// The pegbar's name.
        pegbar: String,
        /// The origin before the edit.
        before: Vec2,
        /// The origin after the edit.
        after: Vec2,
    },
    /// Insert a registration anchor into a pegbar at
    /// `index`.
    AddAnchor {
        /// The pegbar's name.
        pegbar: String,
        /// Where the anchor lands in the anchor list.
        index: usize,
        /// The anchor's document fragment.
        anchor: Value,
    },
    /// Remove the anchor at `index` from a pegbar.
    RemoveAnchor {
        /// The pegbar's name.
        pegbar: String,
        /// Where the anchor sat in the anchor list.
        index: usize,
        /// The removed anchor's document fragment.
        anchor: Value,
    },
    /// Rename one of a pegbar's anchors.
    RenameAnchor {
        /// The pegbar's name.
        pegbar: String,
        /// The anchor name before the edit.
        before: String,
        /// The anchor name after the edit.
        after: String,
    },
    /// Move one of a pegbar's anchors.
    SetAnchorPoint {
        /// The pegbar's name.
        pegbar: String,
        /// The anchor's name.
        anchor: String,
        /// The point before the edit.
        before: Vec2,
        /// The point after the edit.
        after: Vec2,
    },
    /// Set the camera's physical field size (width, height)
    /// in millimetres.
    SetCameraField {
        /// The field size before the edit.
        before: (f64, f64),
        /// The field size after the edit.
        after: (f64, f64),
    },
    /// Set the camera's rasterisation density, in DPI.
    SetCameraDpi {
        /// The density before the edit.
        before: f64,
        /// The density after the edit.
        after: f64,
    },
    /// Insert a camera key at `index` in the camera track.
    AddCameraKey {
        /// Where the key lands in the track.
        index: usize,
        /// The key's document fragment.
        key: Value,
    },
    /// Remove the camera key at `index`.
    RemoveCameraKey {
        /// Where the key sat in the track.
        index: usize,
        /// The removed key's document fragment.
        key: Value,
    },
    /// Replace the camera key at `index` wholesale.
    SetCameraKey {
        /// The key's position in the track.
        index: usize,
        /// The key before the edit.
        before: Value,
        /// The key after the edit.
        after: Value,
    },
    /// Insert a layer at `index` in the stack (the index is
    /// the Z order: 0 is the back).
    AddLayer {
        /// Where the layer lands in the stack.
        index: usize,
        /// The layer's document fragment.
        layer: Value,
    },
    /// Remove the layer at `index` from the stack.
    RemoveLayer {
        /// Where the layer sat in the stack.
        index: usize,
        /// The removed layer's document fragment.
        layer: Value,
    },
    /// Rename a layer.
    RenameLayer {
        /// The name before the edit.
        before: String,
        /// The name after the edit.
        after: String,
    },
    /// Set a layer's plate asset identifier.
    SetLayerAsset {
        /// The layer's name.
        layer: String,
        /// The asset before the edit.
        before: String,
        /// The asset after the edit.
        after: String,
    },
    /// Register a layer to a different pegbar.
    SetLayerPegbar {
        /// The layer's name.
        layer: String,
        /// The pegbar name before the edit.
        before: String,
        /// The pegbar name after the edit.
        after: String,
    },
    /// Set a layer's registration offset from its pegbar
    /// origin.
    SetLayerPegOffset {
        /// The layer's name.
        layer: String,
        /// The offset before the edit.
        before: Vec2,
        /// The offset after the edit.
        after: Vec2,
    },
    /// Set a layer's parallax factor.
    SetLayerParallax {
        /// The layer's name.
        layer: String,
        /// The factor before the edit.
        before: f64,
        /// The factor after the edit.
        after: f64,
    },
    /// Move a layer within the stack: the Z order is the
    /// staging's depth, so this is a depth edit.
    MoveLayer {
        /// The layer's name.
        layer: String,
        /// The stack index before the edit.
        from: usize,
        /// The stack index after the edit.
        to: usize,
    },
    /// Insert a key into a layer's track at `index`.
    AddLayerKey {
        /// The layer's name.
        layer: String,
        /// Where the key lands in the track.
        index: usize,
        /// The key's document fragment.
        key: Value,
    },
    /// Remove the key at `index` from a layer's track.
    RemoveLayerKey {
        /// The layer's name.
        layer: String,
        /// Where the key sat in the track.
        index: usize,
        /// The removed key's document fragment.
        key: Value,
    },
    /// Replace the key at `index` in a layer's track
    /// wholesale.
    SetLayerKey {
        /// The layer's name.
        layer: String,
        /// The key's position in the track.
        index: usize,
        /// The key before the edit.
        before: Value,
        /// The key after the edit.
        after: Value,
    },
    /// A group of commands executed as one stack entry —
    /// one user-level act, one undo step.
    Composite {
        /// The group's display name.
        label: String,
        /// The grouped commands, in execution order.
        commands: Vec<Command>,
    },
}

impl Command {
    fn pick<T: Clone>(forward: bool, before: &T, after: &T) -> T {
        if forward {
            after.clone()
        } else {
            before.clone()
        }
    }

    fn apply_direction(&self, stage: &mut Stage, forward: bool) -> EditorResult<()> {
        // A composite recurses over the whole stage, so it is
        // dispatched before the document borrow below.
        if let Command::Composite { commands, .. } = self {
            // Undo replays the group in reverse order; each
            // member restores its own before-values exactly.
            if forward {
                for command in commands {
                    command.apply_direction(stage, true)?;
                }
            } else {
                for command in commands.iter().rev() {
                    command.apply_direction(stage, false)?;
                }
            }
            return Ok(());
        }
        let document = &mut stage.document;
        match self {
            Command::SetName { before, after } => {
                let name = Command::pick(forward, before, after);
                set_field(root_mut(document), "name", json!(name));
                Ok(())
            }
            Command::SetRate { before, after } => {
                let (num, den) = Command::pick(forward, before, after);
                set_field(root_mut(document), "rate", json!({"num": num, "den": den}));
                Ok(())
            }
            Command::SetRange { before, after } => {
                let (start, end) = Command::pick(forward, before, after);
                set_field(
                    root_mut(document),
                    "range",
                    json!({"start": start, "end": end}),
                );
                Ok(())
            }
            Command::AddPegbar { index, pegbar } => {
                if forward {
                    insert_at(pegbars_mut(document)?, *index, pegbar.clone(), "pegbar")
                } else {
                    remove_at(pegbars_mut(document)?, *index, "pegbar").map(|_| ())
                }
            }
            Command::RemovePegbar { index, pegbar } => {
                if forward {
                    remove_at(pegbars_mut(document)?, *index, "pegbar").map(|_| ())
                } else {
                    insert_at(pegbars_mut(document)?, *index, pegbar.clone(), "pegbar")
                }
            }
            Command::RenamePegbar {
                before,
                after,
                layers,
            } => {
                let (from, to) = if forward {
                    (before, after)
                } else {
                    (after, before)
                };
                set_field(pegbar_mut(document, from)?, "name", json!(to));
                for layer_name in layers {
                    set_field(layer_mut(document, layer_name)?, "pegbar", json!(to));
                }
                Ok(())
            }
            Command::SetPegbarOrigin {
                pegbar,
                before,
                after,
            } => {
                let point = Command::pick(forward, before, after);
                set_field(pegbar_mut(document, pegbar)?, "origin", vec2_value(point));
                Ok(())
            }
            Command::AddAnchor {
                pegbar,
                index,
                anchor,
            } => {
                let owner = pegbar_mut(document, pegbar)?;
                let anchors = owner
                    .get_mut("anchors")
                    .and_then(Value::as_array_mut)
                    .ok_or_else(|| EditorError::new(format!("pegbar {pegbar:?} has no anchors")))?;
                if forward {
                    insert_at(anchors, *index, anchor.clone(), "anchor")
                } else {
                    remove_at(anchors, *index, "anchor").map(|_| ())
                }
            }
            Command::RemoveAnchor {
                pegbar,
                index,
                anchor,
            } => {
                let owner = pegbar_mut(document, pegbar)?;
                let anchors = owner
                    .get_mut("anchors")
                    .and_then(Value::as_array_mut)
                    .ok_or_else(|| EditorError::new(format!("pegbar {pegbar:?} has no anchors")))?;
                if forward {
                    remove_at(anchors, *index, "anchor").map(|_| ())
                } else {
                    insert_at(anchors, *index, anchor.clone(), "anchor")
                }
            }
            Command::RenameAnchor {
                pegbar,
                before,
                after,
            } => {
                let (from, to) = if forward {
                    (before, after)
                } else {
                    (after, before)
                };
                let owner = pegbar_mut(document, pegbar)?;
                let anchors = owner
                    .get_mut("anchors")
                    .and_then(Value::as_array_mut)
                    .ok_or_else(|| EditorError::new(format!("pegbar {pegbar:?} has no anchors")))?;
                let index = find_named(anchors, from, "anchor")?;
                let anchor = anchors[index]
                    .as_object_mut()
                    .ok_or_else(|| EditorError::new(format!("anchor {from:?} is not an object")))?;
                set_field(anchor, "name", json!(to));
                Ok(())
            }
            Command::SetAnchorPoint {
                pegbar,
                anchor,
                before,
                after,
            } => {
                let point = Command::pick(forward, before, after);
                let owner = pegbar_mut(document, pegbar)?;
                let anchors = owner
                    .get_mut("anchors")
                    .and_then(Value::as_array_mut)
                    .ok_or_else(|| EditorError::new(format!("pegbar {pegbar:?} has no anchors")))?;
                let index = find_named(anchors, anchor, "anchor")?;
                let item = anchors[index].as_object_mut().ok_or_else(|| {
                    EditorError::new(format!("anchor {anchor:?} is not an object"))
                })?;
                set_field(item, "point", vec2_value(point));
                Ok(())
            }
            Command::SetCameraField { before, after } => {
                let (width, height) = Command::pick(forward, before, after);
                let camera = camera_mut(document)?;
                set_field(camera, "field_width_mm", json!(width));
                set_field(camera, "field_height_mm", json!(height));
                Ok(())
            }
            Command::SetCameraDpi { before, after } => {
                let dpi = Command::pick(forward, before, after);
                set_field(camera_mut(document)?, "dpi", json!(dpi));
                Ok(())
            }
            Command::AddCameraKey { index, key } => {
                let camera = camera_mut(document)?;
                let keys = keys_mut(camera, "camera")?;
                if forward {
                    insert_at(keys, *index, key.clone(), "camera key")
                } else {
                    remove_at(keys, *index, "camera key").map(|_| ())
                }
            }
            Command::RemoveCameraKey { index, key } => {
                let camera = camera_mut(document)?;
                let keys = keys_mut(camera, "camera")?;
                if forward {
                    remove_at(keys, *index, "camera key").map(|_| ())
                } else {
                    insert_at(keys, *index, key.clone(), "camera key")
                }
            }
            Command::SetCameraKey {
                index,
                before,
                after,
            } => {
                let key = Command::pick(forward, before, after);
                let camera = camera_mut(document)?;
                let keys = keys_mut(camera, "camera")?;
                replace_at(keys, *index, key, "camera key")
            }
            Command::AddLayer { index, layer } => {
                if forward {
                    insert_at(layers_mut(document)?, *index, layer.clone(), "layer")
                } else {
                    remove_at(layers_mut(document)?, *index, "layer").map(|_| ())
                }
            }
            Command::RemoveLayer { index, layer } => {
                if forward {
                    remove_at(layers_mut(document)?, *index, "layer").map(|_| ())
                } else {
                    insert_at(layers_mut(document)?, *index, layer.clone(), "layer")
                }
            }
            Command::RenameLayer { before, after } => {
                let (from, to) = if forward {
                    (before, after)
                } else {
                    (after, before)
                };
                set_field(layer_mut(document, from)?, "name", json!(to));
                Ok(())
            }
            Command::SetLayerAsset {
                layer,
                before,
                after,
            } => {
                let asset = Command::pick(forward, before, after);
                set_field(layer_mut(document, layer)?, "asset", json!(asset));
                Ok(())
            }
            Command::SetLayerPegbar {
                layer,
                before,
                after,
            } => {
                let pegbar = Command::pick(forward, before, after);
                set_field(layer_mut(document, layer)?, "pegbar", json!(pegbar));
                Ok(())
            }
            Command::SetLayerPegOffset {
                layer,
                before,
                after,
            } => {
                let offset = Command::pick(forward, before, after);
                set_field(
                    layer_mut(document, layer)?,
                    "peg_offset",
                    vec2_value(offset),
                );
                Ok(())
            }
            Command::SetLayerParallax {
                layer,
                before,
                after,
            } => {
                let parallax = Command::pick(forward, before, after);
                set_field(layer_mut(document, layer)?, "parallax", json!(parallax));
                Ok(())
            }
            Command::MoveLayer { layer, from, to } => {
                let (from, to) = if forward { (*from, *to) } else { (*to, *from) };
                let layers = layers_mut(document)?;
                if from >= layers.len() || to >= layers.len() {
                    return Err(EditorError::new(format!(
                        "layer move {from} -> {to} is outside the stack ({})",
                        layers.len()
                    )));
                }
                if name_of(&layers[from]) != Some(layer.as_str()) {
                    return Err(EditorError::new(format!(
                        "stack position {from} does not hold layer {layer:?}"
                    )));
                }
                let item = layers.remove(from);
                layers.insert(to, item);
                Ok(())
            }
            Command::AddLayerKey { layer, index, key } => {
                let owner = layer_mut(document, layer)?;
                let keys = keys_mut(owner, "layer")?;
                if forward {
                    insert_at(keys, *index, key.clone(), "layer key")
                } else {
                    remove_at(keys, *index, "layer key").map(|_| ())
                }
            }
            Command::RemoveLayerKey { layer, index, key } => {
                let owner = layer_mut(document, layer)?;
                let keys = keys_mut(owner, "layer")?;
                if forward {
                    remove_at(keys, *index, "layer key").map(|_| ())
                } else {
                    insert_at(keys, *index, key.clone(), "layer key")
                }
            }
            Command::SetLayerKey {
                layer,
                index,
                before,
                after,
            } => {
                let key = Command::pick(forward, before, after);
                let owner = layer_mut(document, layer)?;
                let keys = keys_mut(owner, "layer")?;
                replace_at(keys, *index, key, "layer key")
            }
            // Dispatched at the head of apply_direction,
            // before the document borrow.
            Command::Composite { .. } => Ok(()),
        }
    }
}

impl lumen_editor_core::Command<Stage> for Command {
    fn name(&self) -> String {
        match self {
            Command::SetName { .. } => "set-name".to_string(),
            Command::SetRate { .. } => "set-rate".to_string(),
            Command::SetRange { .. } => "set-range".to_string(),
            Command::AddPegbar { .. } => "add-pegbar".to_string(),
            Command::RemovePegbar { .. } => "remove-pegbar".to_string(),
            Command::RenamePegbar { .. } => "rename-pegbar".to_string(),
            Command::SetPegbarOrigin { .. } => "set-pegbar-origin".to_string(),
            Command::AddAnchor { .. } => "add-anchor".to_string(),
            Command::RemoveAnchor { .. } => "remove-anchor".to_string(),
            Command::RenameAnchor { .. } => "rename-anchor".to_string(),
            Command::SetAnchorPoint { .. } => "set-anchor-point".to_string(),
            Command::SetCameraField { .. } => "set-camera-field".to_string(),
            Command::SetCameraDpi { .. } => "set-camera-dpi".to_string(),
            Command::AddCameraKey { .. } => "add-camera-key".to_string(),
            Command::RemoveCameraKey { .. } => "remove-camera-key".to_string(),
            Command::SetCameraKey { .. } => "set-camera-key".to_string(),
            Command::AddLayer { .. } => "add-layer".to_string(),
            Command::RemoveLayer { .. } => "remove-layer".to_string(),
            Command::RenameLayer { .. } => "rename-layer".to_string(),
            Command::SetLayerAsset { .. } => "set-layer-asset".to_string(),
            Command::SetLayerPegbar { .. } => "set-layer-pegbar".to_string(),
            Command::SetLayerPegOffset { .. } => "set-layer-peg-offset".to_string(),
            Command::SetLayerParallax { .. } => "set-layer-parallax".to_string(),
            Command::MoveLayer { .. } => "move-layer".to_string(),
            Command::AddLayerKey { .. } => "add-layer-key".to_string(),
            Command::RemoveLayerKey { .. } => "remove-layer-key".to_string(),
            Command::SetLayerKey { .. } => "set-layer-key".to_string(),
            Command::Composite { label, .. } => label.clone(),
        }
    }

    fn apply(&self, stage: &mut Stage) -> EditorResult<()> {
        self.apply_direction(stage, true)
    }

    fn revert(&self, stage: &mut Stage) -> EditorResult<()> {
        self.apply_direction(stage, false)
    }
}

// ---------------------------------------------------------------------
// The editor: a stage plus its command stack. Every edit the
// surface offers is a method here that builds the command
// (reading the before-values off the stage) and executes it
// through the stack — the one path edits take.
// ---------------------------------------------------------------------

/// The staging editor: a [`Stage`] plus its command stack.
#[derive(Debug, Clone, PartialEq)]
pub struct Editor {
    stage: Stage,
    stack: CommandStack<Stage, Command>,
}

impl Editor {
    /// Opens a scene document in a fresh editor.
    pub fn open(bytes: &[u8]) -> EditorResult<Editor> {
        Ok(Editor {
            stage: Stage::open(bytes)?,
            stack: CommandStack::new(),
        })
    }

    /// The stage under edit.
    pub fn stage(&self) -> &Stage {
        &self.stage
    }

    /// The stack as an artefact: every command in order,
    /// with the undo/redo cursor as the applied boundary.
    pub fn stack_view(&self) -> Vec<StackEntry> {
        self.stack.view()
    }

    /// Whether there is a command to undo.
    pub fn can_undo(&self) -> bool {
        self.stack.can_undo()
    }

    /// Whether there is an undone command to redo.
    pub fn can_redo(&self) -> bool {
        self.stack.can_redo()
    }

    /// Executes a caller-built command (including
    /// composites) through the stack — the same public path
    /// the editor's own edits and any automation take.
    pub fn execute(&mut self, command: Command) -> EditorResult<()> {
        self.stack.execute(&mut self.stage, command)?;
        self.stage.refresh()
    }

    /// Groups commands into one composite and executes it
    /// as a single stack entry (one undo step).
    pub fn execute_group(
        &mut self,
        label: impl Into<String>,
        commands: Vec<Command>,
    ) -> EditorResult<()> {
        self.execute(Command::Composite {
            label: label.into(),
            commands,
        })
    }

    /// Undoes the last command. Returns `false` when there
    /// is nothing to undo.
    pub fn undo(&mut self) -> EditorResult<bool> {
        let undone = self.stack.undo(&mut self.stage)?;
        if undone {
            self.stage.refresh()?;
        }
        Ok(undone)
    }

    /// Redoes the last undone command. Returns `false` when
    /// there is nothing to redo.
    pub fn redo(&mut self) -> EditorResult<bool> {
        let redone = self.stack.redo(&mut self.stage)?;
        if redone {
            self.stage.refresh()?;
        }
        Ok(redone)
    }

    // -- Scene -----------------------------------------------------

    /// Renames the scene.
    pub fn set_name(&mut self, after: &str) -> EditorResult<()> {
        let before = self.stage.scene().name.clone();
        self.execute(Command::SetName {
            before,
            after: after.to_string(),
        })
    }

    /// Sets the frame rate.
    pub fn set_rate(&mut self, num: u64, den: u64) -> EditorResult<()> {
        let scene = self.stage.scene();
        let before = (scene.rate_num, scene.rate_den);
        self.execute(Command::SetRate {
            before,
            after: (num, den),
        })
    }

    /// Sets the scene's frame range.
    pub fn set_range(&mut self, start: i64, end: i64) -> EditorResult<()> {
        let scene = self.stage.scene();
        let before = (scene.range_start, scene.range_end);
        self.execute(Command::SetRange {
            before,
            after: (start, end),
        })
    }

    // -- Pegbars ---------------------------------------------------

    /// Appends a pegbar with the given origin and named
    /// anchors.
    pub fn add_pegbar(
        &mut self,
        name: &str,
        origin: Vec2,
        anchors: &[(&str, Vec2)],
    ) -> EditorResult<()> {
        let fragment = json!({
            "name": name,
            "origin": vec2_value(origin),
            "anchors": anchors
                .iter()
                .map(|(anchor_name, point)| json!({"name": anchor_name, "point": vec2_value(*point)}))
                .collect::<Vec<_>>(),
        });
        let index = self.stage.scene().pegbars.len();
        self.execute(Command::AddPegbar {
            index,
            pegbar: fragment,
        })
    }

    /// Removes a pegbar. Refused by the validator while any
    /// layer still registers to it.
    pub fn remove_pegbar(&mut self, name: &str) -> EditorResult<()> {
        let index = self.pegbar_index(name)?;
        let fragment = self.stage.document()["pegbars"][index].clone();
        self.execute(Command::RemovePegbar {
            index,
            pegbar: fragment,
        })
    }

    /// Renames a pegbar; every layer registering to it has
    /// its reference moved in the same command.
    pub fn rename_pegbar(&mut self, before: &str, after: &str) -> EditorResult<()> {
        self.pegbar_index(before)?;
        let layers = self
            .stage
            .scene()
            .layers
            .iter()
            .filter(|layer| layer.pegbar == before)
            .map(|layer| layer.name.clone())
            .collect();
        self.execute(Command::RenamePegbar {
            before: before.to_string(),
            after: after.to_string(),
            layers,
        })
    }

    /// Moves a pegbar's origin.
    pub fn set_pegbar_origin(&mut self, pegbar: &str, after: Vec2) -> EditorResult<()> {
        let before = self.pegbar(pegbar)?.origin;
        self.execute(Command::SetPegbarOrigin {
            pegbar: pegbar.to_string(),
            before,
            after,
        })
    }

    /// Appends a named anchor to a pegbar.
    pub fn add_anchor(&mut self, pegbar: &str, name: &str, point: Vec2) -> EditorResult<()> {
        let index = self.pegbar(pegbar)?.anchors.len();
        self.execute(Command::AddAnchor {
            pegbar: pegbar.to_string(),
            index,
            anchor: json!({"name": name, "point": vec2_value(point)}),
        })
    }

    /// Removes one of a pegbar's anchors.
    pub fn remove_anchor(&mut self, pegbar: &str, name: &str) -> EditorResult<()> {
        let pegbar_index = self.pegbar_index(pegbar)?;
        let anchor_index = self
            .pegbar(pegbar)?
            .anchors
            .iter()
            .position(|anchor| anchor.name == name)
            .ok_or_else(|| EditorError::new(format!("pegbar {pegbar:?} has no anchor {name:?}")))?;
        let fragment =
            self.stage.document()["pegbars"][pegbar_index]["anchors"][anchor_index].clone();
        self.execute(Command::RemoveAnchor {
            pegbar: pegbar.to_string(),
            index: anchor_index,
            anchor: fragment,
        })
    }

    /// Renames one of a pegbar's anchors.
    pub fn rename_anchor(&mut self, pegbar: &str, before: &str, after: &str) -> EditorResult<()> {
        if !self
            .pegbar(pegbar)?
            .anchors
            .iter()
            .any(|anchor| anchor.name == before)
        {
            return Err(EditorError::new(format!(
                "pegbar {pegbar:?} has no anchor {before:?}"
            )));
        }
        self.execute(Command::RenameAnchor {
            pegbar: pegbar.to_string(),
            before: before.to_string(),
            after: after.to_string(),
        })
    }

    /// Moves one of a pegbar's anchors.
    pub fn set_anchor_point(
        &mut self,
        pegbar: &str,
        anchor: &str,
        after: Vec2,
    ) -> EditorResult<()> {
        let before = self
            .pegbar(pegbar)?
            .anchors
            .iter()
            .find(|item| item.name == anchor)
            .map(|item| item.point)
            .ok_or_else(|| {
                EditorError::new(format!("pegbar {pegbar:?} has no anchor {anchor:?}"))
            })?;
        self.execute(Command::SetAnchorPoint {
            pegbar: pegbar.to_string(),
            anchor: anchor.to_string(),
            before,
            after,
        })
    }

    // -- Camera ----------------------------------------------------

    /// Sets the camera's physical field size, in
    /// millimetres.
    pub fn set_camera_field(&mut self, width_mm: f64, height_mm: f64) -> EditorResult<()> {
        let camera = &self.stage.scene().camera;
        let before = (camera.field_width_mm, camera.field_height_mm);
        self.execute(Command::SetCameraField {
            before,
            after: (width_mm, height_mm),
        })
    }

    /// Sets the camera's rasterisation density, in DPI.
    pub fn set_camera_dpi(&mut self, after: f64) -> EditorResult<()> {
        let before = self.stage.scene().camera.dpi;
        self.execute(Command::SetCameraDpi { before, after })
    }

    /// Inserts a camera key at its frame position in the
    /// track.
    pub fn add_camera_key(&mut self, key: CameraKey) -> EditorResult<()> {
        let index = self
            .stage
            .scene()
            .camera
            .keys
            .iter()
            .position(|existing| existing.frame > key.frame)
            .unwrap_or(self.stage.scene().camera.keys.len());
        self.execute(Command::AddCameraKey {
            index,
            key: camera_key_value(&key),
        })
    }

    /// Removes the camera key at `frame`.
    pub fn remove_camera_key(&mut self, frame: i64) -> EditorResult<()> {
        let index = self.camera_key_index(frame)?;
        let fragment = self.stage.document()["camera"]["keys"][index].clone();
        self.execute(Command::RemoveCameraKey {
            index,
            key: fragment,
        })
    }

    /// Replaces the camera key at `frame` wholesale (the
    /// replacement may itself sit at a different frame).
    pub fn set_camera_key(&mut self, frame: i64, key: CameraKey) -> EditorResult<()> {
        let index = self.camera_key_index(frame)?;
        let before = self.stage.document()["camera"]["keys"][index].clone();
        self.execute(Command::SetCameraKey {
            index,
            before,
            after: camera_key_value(&key),
        })
    }

    // -- Layers ----------------------------------------------------

    /// Appends a layer at the front of the stack, with its
    /// transform keys.
    pub fn add_layer(
        &mut self,
        name: &str,
        asset: &str,
        pegbar: &str,
        peg_offset: Vec2,
        parallax: f64,
        keys: &[LayerKey],
    ) -> EditorResult<()> {
        let fragment = json!({
            "name": name,
            "asset": asset,
            "pegbar": pegbar,
            "peg_offset": vec2_value(peg_offset),
            "parallax": parallax,
            "keys": keys.iter().map(layer_key_value).collect::<Vec<_>>(),
        });
        let index = self.stage.scene().layers.len();
        self.execute(Command::AddLayer {
            index,
            layer: fragment,
        })
    }

    /// Removes a layer from the stack.
    pub fn remove_layer(&mut self, name: &str) -> EditorResult<()> {
        let index = self.layer_index(name)?;
        let fragment = self.stage.document()["layers"][index].clone();
        self.execute(Command::RemoveLayer {
            index,
            layer: fragment,
        })
    }

    /// Renames a layer.
    pub fn rename_layer(&mut self, before: &str, after: &str) -> EditorResult<()> {
        self.layer_index(before)?;
        self.execute(Command::RenameLayer {
            before: before.to_string(),
            after: after.to_string(),
        })
    }

    /// Sets a layer's plate asset identifier.
    pub fn set_layer_asset(&mut self, layer: &str, after: &str) -> EditorResult<()> {
        let before = self.layer(layer)?.asset.clone();
        self.execute(Command::SetLayerAsset {
            layer: layer.to_string(),
            before,
            after: after.to_string(),
        })
    }

    /// Registers a layer to a different pegbar.
    pub fn set_layer_pegbar(&mut self, layer: &str, after: &str) -> EditorResult<()> {
        let before = self.layer(layer)?.pegbar.clone();
        self.execute(Command::SetLayerPegbar {
            layer: layer.to_string(),
            before,
            after: after.to_string(),
        })
    }

    /// Sets a layer's registration offset from its pegbar
    /// origin.
    pub fn set_layer_peg_offset(&mut self, layer: &str, after: Vec2) -> EditorResult<()> {
        let before = self.layer(layer)?.peg_offset;
        self.execute(Command::SetLayerPegOffset {
            layer: layer.to_string(),
            before,
            after,
        })
    }

    /// Sets a layer's parallax factor.
    pub fn set_layer_parallax(&mut self, layer: &str, after: f64) -> EditorResult<()> {
        let before = self.layer(layer)?.parallax;
        self.execute(Command::SetLayerParallax {
            layer: layer.to_string(),
            before,
            after,
        })
    }

    /// Moves a layer to a new stack position (its Z order).
    pub fn move_layer(&mut self, layer: &str, to: usize) -> EditorResult<()> {
        let from = self.layer_index(layer)?;
        self.execute(Command::MoveLayer {
            layer: layer.to_string(),
            from,
            to,
        })
    }

    /// Inserts a key into a layer's track at its frame
    /// position.
    pub fn add_layer_key(&mut self, layer: &str, key: LayerKey) -> EditorResult<()> {
        let keys = &self.layer(layer)?.keys;
        let index = keys
            .iter()
            .position(|existing| existing.frame > key.frame)
            .unwrap_or(keys.len());
        self.execute(Command::AddLayerKey {
            layer: layer.to_string(),
            index,
            key: layer_key_value(&key),
        })
    }

    /// Removes the key at `frame` from a layer's track.
    pub fn remove_layer_key(&mut self, layer: &str, frame: i64) -> EditorResult<()> {
        let layer_index = self.layer_index(layer)?;
        let key_index = self.layer_key_index(layer, frame)?;
        let fragment = self.stage.document()["layers"][layer_index]["keys"][key_index].clone();
        self.execute(Command::RemoveLayerKey {
            layer: layer.to_string(),
            index: key_index,
            key: fragment,
        })
    }

    /// Replaces the key at `frame` in a layer's track
    /// wholesale (the replacement may itself sit at a
    /// different frame).
    pub fn set_layer_key(&mut self, layer: &str, frame: i64, key: LayerKey) -> EditorResult<()> {
        let layer_index = self.layer_index(layer)?;
        let key_index = self.layer_key_index(layer, frame)?;
        let before = self.stage.document()["layers"][layer_index]["keys"][key_index].clone();
        self.execute(Command::SetLayerKey {
            layer: layer.to_string(),
            index: key_index,
            before,
            after: layer_key_value(&key),
        })
    }

    // -- Lookups ---------------------------------------------------

    fn pegbar(&self, name: &str) -> EditorResult<&multiplane::Pegbar> {
        self.stage
            .scene()
            .pegbars
            .iter()
            .find(|pegbar| pegbar.name == name)
            .ok_or_else(|| EditorError::new(format!("no pegbar named {name:?}")))
    }

    fn pegbar_index(&self, name: &str) -> EditorResult<usize> {
        self.stage
            .scene()
            .pegbars
            .iter()
            .position(|pegbar| pegbar.name == name)
            .ok_or_else(|| EditorError::new(format!("no pegbar named {name:?}")))
    }

    fn layer(&self, name: &str) -> EditorResult<&multiplane::Layer> {
        self.stage
            .scene()
            .layers
            .iter()
            .find(|layer| layer.name == name)
            .ok_or_else(|| EditorError::new(format!("no layer named {name:?}")))
    }

    fn layer_index(&self, name: &str) -> EditorResult<usize> {
        self.stage
            .scene()
            .layers
            .iter()
            .position(|layer| layer.name == name)
            .ok_or_else(|| EditorError::new(format!("no layer named {name:?}")))
    }

    fn camera_key_index(&self, frame: i64) -> EditorResult<usize> {
        self.stage
            .scene()
            .camera
            .keys
            .iter()
            .position(|key| key.frame == frame)
            .ok_or_else(|| {
                EditorError::new(format!("the camera track has no key at frame {frame}"))
            })
    }

    fn layer_key_index(&self, layer: &str, frame: i64) -> EditorResult<usize> {
        self.layer(layer)?
            .keys
            .iter()
            .position(|key| key.frame == frame)
            .ok_or_else(|| EditorError::new(format!("layer {layer:?} has no key at frame {frame}")))
    }
}

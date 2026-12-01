//! lumen-rig-editor — the command-stack core of the Slint
//! hand editor for lumen rig models (`lumen-rig-model`,
//! format v1, lumen-rig-core).
//!
//! Built under the estate editor command-stack standard
//! (EDITOR-COMMAND-STACK-STANDARD.md) on the shared
//! scaffolding in [`lumen_editor_core`]:
//!
//! - **All mutations flow through named commands.** The
//!   [`Document`] has no public mutation path except
//!   [`Command::execute`] via [`Stack::execute`]; the Slint
//!   surface issues commands through the stack exactly as
//!   scripted automation would. There is no back door.
//! - **Commands carry data, not closures** — the rig-core
//!   element values themselves, before-values included — so
//!   the stack is inspectable, and undo restores the exact
//!   prior state. (The command enum derives Serialize: the
//!   stack writes out as the session's edit history.
//!   Read-back is not offered: rig-core's validated element
//!   types are Serialize-only by design — a `Model` is proof
//!   of validation — so stack persistence is write-out only
//!   in this editor; see the build record.)
//! - **Parity (dual-usability doctrine):** the vocabulary
//!   covers every element and field of the model format —
//!   parameters, parts, textures, deformers, meshes (down to
//!   single-vertex edits), and physics groups (down to
//!   single-particle edits) — through add / remove /
//!   replace-wholesale commands plus the fine-grained
//!   setters. Hand authoring is not a subset of code
//!   authoring.
//! - **The document is the format's own data.** The editor
//!   holds rig-core's validated element types; freezing a
//!   document is `lumen_rig_core::parse_model` over its own
//!   serialization, and the canonical save is the frozen
//!   model's `to_canonical_json` — byte-for-byte the text a
//!   code author produces. A document may be
//!   work-in-progress (invalid) while editing: the lenient
//!   loader opens it, and [`Document::freeze`] names the
//!   defect with rig-core's own `LRF-` codes.

#![forbid(unsafe_code)]

mod builders;
mod load;

use lumen_rig_core::{
    Deformer, FORMAT_VERSION, Mesh, Model, Parameter, Part, Particle, PhysicsGroup, Texture,
};
use serde::Serialize;

pub use load::{
    deformer_from_json, mesh_from_json, parameter_from_json, part_from_json,
    physics_group_from_json, texture_from_json,
};
/// The shared command stack over this editor's
/// document and command vocabulary.
pub type Stack = lumen_editor_core::CommandStack<Document, Command>;

/// The document under edit: a rig model's collections,
/// mutated only through [`Command::execute`]. Field values
/// are the format's resolved values (defaults already
/// applied, exactly as a validated [`Model`] stores them).
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    id: String,
    generator: Option<String>,
    parameters: Vec<Parameter>,
    parts: Vec<Part>,
    textures: Vec<Texture>,
    deformers: Vec<Deformer>,
    meshes: Vec<Mesh>,
    physics: Vec<PhysicsGroup>,
}

/// Serialization view emitting the document with the format
/// header fields first, in canonical order — the same view
/// rig-core's own canonical emitter uses, over the same
/// element types, so a valid document's text is the
/// canonical text.
#[derive(Serialize)]
struct DocumentOut<'a> {
    format: &'static str,
    format_version: u32,
    id: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    generator: &'a Option<String>,
    parameters: &'a [Parameter],
    parts: &'a [Part],
    textures: &'a [Texture],
    deformers: &'a [Deformer],
    meshes: &'a [Mesh],
    physics: &'a [PhysicsGroup],
}

impl Document {
    /// An empty work-in-progress document: no elements, an
    /// empty id. Freezing refuses until commands build a
    /// real model.
    pub fn empty() -> Document {
        Document {
            id: String::new(),
            generator: None,
            parameters: Vec::new(),
            parts: Vec::new(),
            textures: Vec::new(),
            deformers: Vec::new(),
            meshes: Vec::new(),
            physics: Vec::new(),
        }
    }

    /// Wraps a validated model as a document. Every element
    /// carries over unchanged, so a document built this way
    /// serializes to the model's canonical text.
    pub fn from_model(model: &Model) -> Document {
        Document {
            id: model.id.clone(),
            generator: model.generator.clone(),
            parameters: model.parameters.clone(),
            parts: model.parts.clone(),
            textures: model.textures.clone(),
            deformers: model.deformers.clone(),
            meshes: model.meshes.clone(),
            physics: model.physics.clone(),
        }
    }

    /// Loads a document strictly: the text must be a valid
    /// model under `lumen_rig_core::parse_model`.
    ///
    /// # Errors
    /// Propagates rig-core's typed `ParseError` (its `LRF-`
    /// code and message) as an [`EditorError`].
    pub fn load_strict(text: &str) -> Result<Document, EditorError> {
        let model = lumen_rig_core::parse_model(text.as_bytes())
            .map_err(|e| EditorError::new(e.code(), e.to_string()))?;
        Ok(Document::from_model(&model))
    }

    /// Loads a document leniently: shape and field types are
    /// checked and the format's defaults are resolved exactly
    /// as the validator resolves them, but cross-references,
    /// ranges, and lattice completeness are NOT — a
    /// work-in-progress model opens, and [`Document::freeze`]
    /// reports what still refuses. Unknown fields and unknown
    /// blend modes still refuse here: they are format errors,
    /// not states.
    ///
    /// # Errors
    /// Returns `model_format` for shape errors and `LRF-405`
    /// for an unknown blend mode.
    pub fn load_lenient(text: &str) -> Result<Document, EditorError> {
        load::load_lenient(text)
    }

    /// Serializes the document to model JSON in canonical
    /// field order. For a document that freezes, this text
    /// is byte-identical to the frozen model's canonical
    /// text.
    pub fn to_json(&self) -> String {
        let out = DocumentOut {
            format: "lumen-rig-model",
            format_version: FORMAT_VERSION,
            id: &self.id,
            generator: &self.generator,
            parameters: &self.parameters,
            parts: &self.parts,
            textures: &self.textures,
            deformers: &self.deformers,
            meshes: &self.meshes,
            physics: &self.physics,
        };
        // Serializing this plain-data view cannot fail: every
        // type is a struct/enum of strings, numbers, bools,
        // and vecs with derived Serialize and no custom
        // implementations (the same argument rig-core's own
        // canonical emitter makes).
        let mut text =
            serde_json::to_string_pretty(&out).expect("serializing a rig document is infallible");
        text.push('\n');
        text
    }

    /// The freeze gate: validates the document through
    /// rig-core's own parser and returns the validated
    /// model, or refuses with rig-core's typed error.
    ///
    /// # Errors
    /// Propagates the `LRF-` refusal from `parse_model`.
    pub fn freeze(&self) -> Result<Model, EditorError> {
        lumen_rig_core::parse_model(self.to_json().as_bytes())
            .map_err(|e| EditorError::new(e.code(), e.to_string()))
    }

    /// The canonical save: freezes, then emits the validated
    /// model's canonical text — byte-for-byte what a code
    /// author produces from the same model. An invalid
    /// document refuses here; [`Document::to_json`] remains
    /// available for work-in-progress saves.
    ///
    /// # Errors
    /// Propagates [`Document::freeze`]'s refusal.
    pub fn save_canonical(&self) -> Result<String, EditorError> {
        Ok(self.freeze()?.to_canonical_json())
    }

    /// The model id.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The generator string, if any.
    pub fn generator(&self) -> Option<&str> {
        self.generator.as_deref()
    }

    /// The parameters, in document order.
    pub fn parameters(&self) -> &[Parameter] {
        &self.parameters
    }

    /// The parts, in document order.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The textures, in document order.
    pub fn textures(&self) -> &[Texture] {
        &self.textures
    }

    /// The deformers, in document order.
    pub fn deformers(&self) -> &[Deformer] {
        &self.deformers
    }

    /// The meshes, in document order.
    pub fn meshes(&self) -> &[Mesh] {
        &self.meshes
    }

    /// The physics groups, in document order.
    pub fn physics(&self) -> &[PhysicsGroup] {
        &self.physics
    }
}

/// One named edit. Every variant carries the data its
/// execute, undo, and redo need — before-values included —
/// as plain serialisable values (the rig-core element types
/// themselves).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "command", rename_all = "snake_case")]
// Commands are stack-owned data payloads, constructed once
// per edit and moved by value only into the stack; the
// replace-variants carry before/after element pairs, so the
// enum is sized by its largest payload. Boxing the payloads
// would tax every constructor on both surfaces (hand and
// code) for no measured benefit at edit rates.
#[allow(clippy::large_enum_variant)]
pub enum Command {
    /// Sets the model id.
    SetModelId {
        /// The previous id.
        before: String,
        /// The new id.
        after: String,
    },
    /// Sets (or clears, with `None`) the generator string.
    SetGenerator {
        /// The previous generator.
        before: Option<String>,
        /// The new generator.
        after: Option<String>,
    },
    /// Adds a parameter. Refuses when the id already exists.
    AddParameter {
        /// The parameter to add.
        parameter: Parameter,
    },
    /// Removes a parameter, captured with its index so undo
    /// restores the exact document.
    RemoveParameter {
        /// The removed parameter (before-value).
        parameter: Parameter,
        /// Its index in the collection (before-value).
        index: usize,
    },
    /// Replaces the parameter named by `id` wholesale — the
    /// parameter IS its parameter set (range, default, terms,
    /// offset), as plain data.
    ReplaceParameter {
        /// The parameter's id at execute time (lookup key).
        id: String,
        /// The previous parameter (before-value).
        before: Parameter,
        /// The new parameter.
        after: Parameter,
    },
    /// Adds a part. Refuses when the id already exists.
    AddPart {
        /// The part to add.
        part: Part,
    },
    /// Removes a part, captured with its index.
    RemovePart {
        /// The removed part (before-value).
        part: Part,
        /// Its index in the collection (before-value).
        index: usize,
    },
    /// Replaces the part named by `id` wholesale (parent,
    /// opacity).
    ReplacePart {
        /// The part's id at execute time (lookup key).
        id: String,
        /// The previous part (before-value).
        before: Part,
        /// The new part.
        after: Part,
    },
    /// Adds a texture. Refuses when the id already exists.
    AddTexture {
        /// The texture to add.
        texture: Texture,
    },
    /// Removes a texture, captured with its index.
    RemoveTexture {
        /// The removed texture (before-value).
        texture: Texture,
        /// Its index in the collection (before-value).
        index: usize,
    },
    /// Replaces the texture named by `id` wholesale (source).
    ReplaceTexture {
        /// The texture's id at execute time (lookup key).
        id: String,
        /// The previous texture (before-value).
        before: Texture,
        /// The new texture.
        after: Texture,
    },
    /// Adds a deformer. Refuses when the id already exists.
    AddDeformer {
        /// The deformer to add.
        deformer: Deformer,
    },
    /// Removes a deformer, captured with its index.
    RemoveDeformer {
        /// The removed deformer (before-value).
        deformer: Deformer,
        /// Its index in the collection (before-value).
        index: usize,
    },
    /// Replaces the deformer named by `id` wholesale —
    /// origin, base angle, grid, rest positions, and keyform
    /// lattices are all data on the deformer value.
    ReplaceDeformer {
        /// The deformer's id at execute time (lookup key).
        id: String,
        /// The previous deformer (before-value).
        before: Deformer,
        /// The new deformer.
        after: Deformer,
    },
    /// Adds a mesh. Refuses when the id already exists.
    AddMesh {
        /// The mesh to add.
        mesh: Mesh,
    },
    /// Removes a mesh, captured with its index.
    RemoveMesh {
        /// The removed mesh (before-value).
        mesh: Mesh,
        /// Its index in the collection (before-value).
        index: usize,
    },
    /// Replaces the mesh named by `id` wholesale — geometry,
    /// uvs, indices, draw state, and keyforms are all data on
    /// the mesh value.
    ReplaceMesh {
        /// The mesh's id at execute time (lookup key).
        id: String,
        /// The previous mesh (before-value).
        before: Mesh,
        /// The new mesh.
        after: Mesh,
    },
    /// Moves one vertex of one mesh — the fine-grained
    /// geometry edit, for hand placement at surgical
    /// precision without replacing the whole mesh.
    SetMeshVertex {
        /// The mesh whose vertex moves.
        mesh_id: String,
        /// The vertex's index in the mesh.
        vertex_index: usize,
        /// The previous position (before-value).
        before: [f32; 2],
        /// The new position.
        after: [f32; 2],
    },
    /// Adds a physics group. Refuses when the id exists.
    AddPhysicsGroup {
        /// The group to add.
        group: PhysicsGroup,
    },
    /// Removes a physics group, captured with its index.
    RemovePhysicsGroup {
        /// The removed group (before-value).
        group: PhysicsGroup,
        /// Its index in the collection (before-value).
        index: usize,
    },
    /// Replaces the physics group named by `id` wholesale —
    /// gravity, wind, turbulence, inputs, and strands are
    /// all data on the group value.
    ReplacePhysicsGroup {
        /// The group's id at execute time (lookup key).
        id: String,
        /// The previous group (before-value).
        before: PhysicsGroup,
        /// The new group.
        after: PhysicsGroup,
    },
    /// Retunes one particle of one strand — the fine-grained
    /// physics edit (length, radius, mobility, delay,
    /// damping as one particle value).
    SetParticle {
        /// The group holding the strand.
        group_id: String,
        /// The strand holding the particle.
        strand_id: String,
        /// The particle's index in the strand.
        particle_index: usize,
        /// The previous particle (before-value).
        before: Particle,
        /// The new particle.
        after: Particle,
    },
    /// A composite: several commands executed as one stack
    /// entry and undone as one step.
    Composite {
        /// The user-level name of the grouped act.
        label: String,
        /// The grouped commands, in execution order.
        commands: Vec<Command>,
    },
}

fn missing(code: &'static str, what: &str, key: &str) -> EditorError {
    EditorError::new(code, format!("{what} {key:?} does not exist"))
}

fn duplicate(what: &str, id: &str) -> EditorError {
    EditorError::new("duplicate_id", format!("{what} id {id:?} already exists"))
}

fn index_out_of_range(what: &str, index: usize, len: usize) -> EditorError {
    EditorError::new(
        "index_out_of_range",
        format!("{what} index {index} is out of range (len {len})"),
    )
}

/// Adds `item` to `items`, refusing a duplicate id.
fn add_unique<T>(
    items: &mut Vec<T>,
    item: T,
    id_of: impl Fn(&T) -> &str,
    what: &str,
) -> Result<(), EditorError> {
    if items.iter().any(|existing| id_of(existing) == id_of(&item)) {
        return Err(duplicate(what, id_of(&item)));
    }
    items.push(item);
    Ok(())
}

/// Removes the element at `index` after checking it equals
/// the captured before-value — the stack-discipline check
/// that keeps undo/redo honest.
fn remove_captured<T: PartialEq>(
    items: &mut Vec<T>,
    index: usize,
    captured: &T,
    what: &str,
) -> Result<(), EditorError> {
    let Some(found) = items.get(index) else {
        return Err(index_out_of_range(what, index, items.len()));
    };
    if found != captured {
        return Err(EditorError::new(
            "stack_out_of_order",
            format!("{what} at index {index} is not the captured before-value"),
        ));
    }
    items.remove(index);
    Ok(())
}

/// Inserts `item` at `index`, clamped to the list length (a
/// stack driven in order always lands exactly; the clamp
/// keeps a hand-built command from panicking).
fn insert_at<T>(items: &mut Vec<T>, index: usize, item: T) {
    let at = index.min(items.len());
    items.insert(at, item);
}

/// Undo of an add: removes the element carrying `id`.
fn remove_by_id<T>(items: &mut Vec<T>, id: &str, id_of: impl Fn(&T) -> &str) {
    items.retain(|existing| id_of(existing) != id);
}

/// Execute of a replace: finds by the lookup key and swaps
/// in `after`.
fn replace_by_key<T>(
    items: &mut [T],
    key: &str,
    after: T,
    id_of: impl Fn(&T) -> &str,
    code: &'static str,
    what: &str,
) -> Result<(), EditorError> {
    let Some(found) = items.iter_mut().find(|existing| id_of(existing) == key) else {
        return Err(missing(code, what, key));
    };
    *found = after;
    Ok(())
}

/// Undo of a replace: finds the element equal to `after`
/// (the post-execute value, rename-proof) and restores
/// `before`.
fn replace_undo<T: PartialEq>(
    items: &mut [T],
    after: &T,
    before: T,
    code: &'static str,
    what: &str,
    key: &str,
) -> Result<(), EditorError> {
    let Some(found) = items.iter_mut().find(|existing| *existing == after) else {
        return Err(missing(code, what, key));
    };
    *found = before;
    Ok(())
}

/// The editor layer's typed refusal: a stable code plus a
/// message. Each editor surface carries its own error type
/// as its document's `lumen_editor_core::Document::Error`
/// — the pattern the staging editor set when the shared
/// core landed on main.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorError {
    code: &'static str,
    message: String,
}

impl EditorError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> EditorError {
        EditorError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl std::fmt::Display for EditorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for EditorError {}

/// Checks one element kind's ids for a duplicate.
fn check_unique<'a>(ids: impl Iterator<Item = &'a str>, what: &str) -> Result<(), EditorError> {
    let mut seen: Vec<&str> = Vec::new();
    for id in ids {
        if seen.contains(&id) {
            return Err(duplicate(what, id));
        }
        seen.push(id);
    }
    Ok(())
}

impl lumen_editor_core::Document for Document {
    type Error = EditorError;

    /// The working-document invariant the stack checks on
    /// every committed state: element ids stay unique
    /// within each kind. Referential integrity — meshes
    /// pointing at parts that exist, deformer targets,
    /// physics references — is the freeze gate, not a
    /// per-step invariant: a rig under authoring, and a
    /// leniently loaded work-in-progress under repair, are
    /// legitimately referentially broken between commands.
    fn validate(&self) -> Result<(), EditorError> {
        check_unique(self.parameters.iter().map(|p| p.id()), "parameter")?;
        check_unique(self.parts.iter().map(|p| p.id.as_str()), "part")?;
        check_unique(self.textures.iter().map(|t| t.id.as_str()), "texture")?;
        check_unique(self.deformers.iter().map(|d| d.id()), "deformer")?;
        check_unique(self.meshes.iter().map(|m| m.id.as_str()), "mesh")?;
        check_unique(self.physics.iter().map(|g| g.id.as_str()), "physics group")?;
        Ok(())
    }

    /// The rig format carries no freeze block; freezing is
    /// the export act (`Document::freeze`), outside the
    /// stack.
    fn thaw(&mut self) {}
}

impl lumen_editor_core::Command<Document> for Command {
    fn name(&self) -> String {
        match self {
            Command::SetModelId { .. } => "set-model-id".to_string(),
            Command::SetGenerator { .. } => "set-generator".to_string(),
            Command::AddParameter { .. } => "add-parameter".to_string(),
            Command::RemoveParameter { .. } => "remove-parameter".to_string(),
            Command::ReplaceParameter { .. } => "replace-parameter".to_string(),
            Command::AddPart { .. } => "add-part".to_string(),
            Command::RemovePart { .. } => "remove-part".to_string(),
            Command::ReplacePart { .. } => "replace-part".to_string(),
            Command::AddTexture { .. } => "add-texture".to_string(),
            Command::RemoveTexture { .. } => "remove-texture".to_string(),
            Command::ReplaceTexture { .. } => "replace-texture".to_string(),
            Command::AddDeformer { .. } => "add-deformer".to_string(),
            Command::RemoveDeformer { .. } => "remove-deformer".to_string(),
            Command::ReplaceDeformer { .. } => "replace-deformer".to_string(),
            Command::AddMesh { .. } => "add-mesh".to_string(),
            Command::RemoveMesh { .. } => "remove-mesh".to_string(),
            Command::ReplaceMesh { .. } => "replace-mesh".to_string(),
            Command::SetMeshVertex { .. } => "set-mesh-vertex".to_string(),
            Command::AddPhysicsGroup { .. } => "add-physics-group".to_string(),
            Command::RemovePhysicsGroup { .. } => "remove-physics-group".to_string(),
            Command::ReplacePhysicsGroup { .. } => "replace-physics-group".to_string(),
            Command::SetParticle { .. } => "set-particle".to_string(),
            Command::Composite { label, .. } => format!("composite:{label}"),
        }
    }

    fn apply(&self, doc: &mut Document) -> Result<(), EditorError> {
        match self {
            Command::SetModelId { after, .. } => doc.id = after.clone(),
            Command::SetGenerator { after, .. } => doc.generator = after.clone(),
            Command::AddParameter { parameter } => {
                add_unique(
                    &mut doc.parameters,
                    parameter.clone(),
                    Parameter::id,
                    "parameter",
                )?;
            }
            Command::RemoveParameter { parameter, index } => {
                remove_captured(&mut doc.parameters, *index, parameter, "parameter")?;
            }
            Command::ReplaceParameter { id, after, .. } => {
                replace_by_key(
                    &mut doc.parameters,
                    id,
                    after.clone(),
                    Parameter::id,
                    "missing_parameter",
                    "parameter",
                )?;
            }
            Command::AddPart { part } => {
                add_unique(&mut doc.parts, part.clone(), |p| p.id.as_str(), "part")?;
            }
            Command::RemovePart { part, index } => {
                remove_captured(&mut doc.parts, *index, part, "part")?;
            }
            Command::ReplacePart { id, after, .. } => {
                replace_by_key(
                    &mut doc.parts,
                    id,
                    after.clone(),
                    |p| p.id.as_str(),
                    "missing_part",
                    "part",
                )?;
            }
            Command::AddTexture { texture } => {
                add_unique(
                    &mut doc.textures,
                    texture.clone(),
                    |t| t.id.as_str(),
                    "texture",
                )?;
            }
            Command::RemoveTexture { texture, index } => {
                remove_captured(&mut doc.textures, *index, texture, "texture")?;
            }
            Command::ReplaceTexture { id, after, .. } => {
                replace_by_key(
                    &mut doc.textures,
                    id,
                    after.clone(),
                    |t| t.id.as_str(),
                    "missing_texture",
                    "texture",
                )?;
            }
            Command::AddDeformer { deformer } => {
                add_unique(
                    &mut doc.deformers,
                    deformer.clone(),
                    Deformer::id,
                    "deformer",
                )?;
            }
            Command::RemoveDeformer { deformer, index } => {
                remove_captured(&mut doc.deformers, *index, deformer, "deformer")?;
            }
            Command::ReplaceDeformer { id, after, .. } => {
                replace_by_key(
                    &mut doc.deformers,
                    id,
                    after.clone(),
                    Deformer::id,
                    "missing_deformer",
                    "deformer",
                )?;
            }
            Command::AddMesh { mesh } => {
                add_unique(&mut doc.meshes, mesh.clone(), |m| m.id.as_str(), "mesh")?;
            }
            Command::RemoveMesh { mesh, index } => {
                remove_captured(&mut doc.meshes, *index, mesh, "mesh")?;
            }
            Command::ReplaceMesh { id, after, .. } => {
                replace_by_key(
                    &mut doc.meshes,
                    id,
                    after.clone(),
                    |m| m.id.as_str(),
                    "missing_mesh",
                    "mesh",
                )?;
            }
            Command::SetMeshVertex {
                mesh_id,
                vertex_index,
                after,
                ..
            } => {
                let Some(mesh) = doc.meshes.iter_mut().find(|m| m.id == *mesh_id) else {
                    return Err(missing("missing_mesh", "mesh", mesh_id));
                };
                let Some(vertex) = mesh.vertices.get_mut(*vertex_index) else {
                    return Err(index_out_of_range(
                        "vertex",
                        *vertex_index,
                        mesh.vertices.len(),
                    ));
                };
                *vertex = *after;
            }
            Command::AddPhysicsGroup { group } => {
                add_unique(
                    &mut doc.physics,
                    group.clone(),
                    |g| g.id.as_str(),
                    "physics group",
                )?;
            }
            Command::RemovePhysicsGroup { group, index } => {
                remove_captured(&mut doc.physics, *index, group, "physics group")?;
            }
            Command::ReplacePhysicsGroup { id, after, .. } => {
                replace_by_key(
                    &mut doc.physics,
                    id,
                    after.clone(),
                    |g| g.id.as_str(),
                    "missing_physics_group",
                    "physics group",
                )?;
            }
            Command::SetParticle {
                group_id,
                strand_id,
                particle_index,
                after,
                ..
            } => {
                let particle = find_particle_mut(doc, group_id, strand_id, *particle_index)?;
                *particle = after.clone();
            }
            Command::Composite { commands, .. } => {
                for command in commands {
                    command.apply(doc)?;
                }
            }
        }
        Ok(())
    }

    fn revert(&self, doc: &mut Document) -> Result<(), EditorError> {
        match self {
            Command::SetModelId { before, .. } => doc.id = before.clone(),
            Command::SetGenerator { before, .. } => doc.generator = before.clone(),
            Command::AddParameter { parameter } => {
                remove_by_id(&mut doc.parameters, parameter.id(), Parameter::id);
            }
            Command::RemoveParameter { parameter, index } => {
                insert_at(&mut doc.parameters, *index, parameter.clone());
            }
            Command::ReplaceParameter { id, before, after } => {
                replace_undo(
                    &mut doc.parameters,
                    after,
                    before.clone(),
                    "missing_parameter",
                    "parameter",
                    id,
                )?;
            }
            Command::AddPart { part } => {
                remove_by_id(&mut doc.parts, &part.id, |p| p.id.as_str());
            }
            Command::RemovePart { part, index } => {
                insert_at(&mut doc.parts, *index, part.clone());
            }
            Command::ReplacePart { id, before, after } => {
                replace_undo(
                    &mut doc.parts,
                    after,
                    before.clone(),
                    "missing_part",
                    "part",
                    id,
                )?;
            }
            Command::AddTexture { texture } => {
                remove_by_id(&mut doc.textures, &texture.id, |t| t.id.as_str());
            }
            Command::RemoveTexture { texture, index } => {
                insert_at(&mut doc.textures, *index, texture.clone());
            }
            Command::ReplaceTexture { id, before, after } => {
                replace_undo(
                    &mut doc.textures,
                    after,
                    before.clone(),
                    "missing_texture",
                    "texture",
                    id,
                )?;
            }
            Command::AddDeformer { deformer } => {
                remove_by_id(&mut doc.deformers, deformer.id(), Deformer::id);
            }
            Command::RemoveDeformer { deformer, index } => {
                insert_at(&mut doc.deformers, *index, deformer.clone());
            }
            Command::ReplaceDeformer { id, before, after } => {
                replace_undo(
                    &mut doc.deformers,
                    after,
                    before.clone(),
                    "missing_deformer",
                    "deformer",
                    id,
                )?;
            }
            Command::AddMesh { mesh } => {
                remove_by_id(&mut doc.meshes, &mesh.id, |m| m.id.as_str());
            }
            Command::RemoveMesh { mesh, index } => {
                insert_at(&mut doc.meshes, *index, mesh.clone());
            }
            Command::ReplaceMesh { id, before, after } => {
                replace_undo(
                    &mut doc.meshes,
                    after,
                    before.clone(),
                    "missing_mesh",
                    "mesh",
                    id,
                )?;
            }
            Command::SetMeshVertex {
                mesh_id,
                vertex_index,
                before,
                ..
            } => {
                let Some(mesh) = doc.meshes.iter_mut().find(|m| m.id == *mesh_id) else {
                    return Err(missing("missing_mesh", "mesh", mesh_id));
                };
                let Some(vertex) = mesh.vertices.get_mut(*vertex_index) else {
                    return Err(index_out_of_range(
                        "vertex",
                        *vertex_index,
                        mesh.vertices.len(),
                    ));
                };
                *vertex = *before;
            }
            Command::AddPhysicsGroup { group } => {
                remove_by_id(&mut doc.physics, &group.id, |g| g.id.as_str());
            }
            Command::RemovePhysicsGroup { group, index } => {
                insert_at(&mut doc.physics, *index, group.clone());
            }
            Command::ReplacePhysicsGroup { id, before, after } => {
                replace_undo(
                    &mut doc.physics,
                    after,
                    before.clone(),
                    "missing_physics_group",
                    "physics group",
                    id,
                )?;
            }
            Command::SetParticle {
                group_id,
                strand_id,
                particle_index,
                before,
                ..
            } => {
                let particle = find_particle_mut(doc, group_id, strand_id, *particle_index)?;
                *particle = before.clone();
            }
            Command::Composite { commands, .. } => {
                for command in commands.iter().rev() {
                    command.revert(doc)?;
                }
            }
        }
        Ok(())
    }
}

/// Locates one particle for a fine-grained edit, naming the
/// missing link (group, strand, or index) in the refusal.
fn find_particle_mut<'a>(
    doc: &'a mut Document,
    group_id: &str,
    strand_id: &str,
    particle_index: usize,
) -> Result<&'a mut Particle, EditorError> {
    let Some(group) = doc.physics.iter_mut().find(|g| g.id == group_id) else {
        return Err(missing("missing_physics_group", "physics group", group_id));
    };
    let Some(strand) = group.strands.iter_mut().find(|s| s.id == strand_id) else {
        return Err(missing("missing_strand", "strand", strand_id));
    };
    let len = strand.particles.len();
    strand
        .particles
        .get_mut(particle_index)
        .ok_or_else(|| index_out_of_range("particle", particle_index, len))
}

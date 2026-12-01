//! The hand authoring surface for `lumen-plastic` puppets.
//!
//! Built to the estate editor command-stack standard: **all
//! mutations flow through named commands; no direct-mutation
//! path exists.** A command is a named, self-contained unit of
//! edit carrying data payloads — targets, before-values,
//! after-values — never closures. The stack is inspectable (the
//! surface renders it; [`Editor::stack_view`] is the read-back)
//! and serialisable in principle, because commands are data.
//!
//! The public execute path is the only way in: the Slint
//! surface's gestures issue commands through [`Editor::execute`],
//! and so does any automation. Scripted and manual edits are
//! indistinguishable on the stack, which is the point.
//!
//! Parity contract (dual-usability doctrine): every field of the
//! `lumen-plastic/1` document is reachable by a command here,
//! and every command's effect is expressible as data through
//! `lumen-plastic` itself. The trial test in this crate proves
//! the two authoring paths freeze byte-identically.

#![forbid(unsafe_code)]

use lumen_plastic::{
    AngleKey, Animation, Bone, BoneTrack, Mesh, PlasticError, PlasticResult, Puppet, RootKey,
    SourceBinding, VertexWeights, WeightEntry,
};
use serde::{Deserialize, Serialize};

/// The coupled state a mesh replacement carries: the mesh plus
/// the per-vertex arrays whose length is the vertex count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshState {
    pub mesh: Mesh,
    pub weights: Vec<VertexWeights>,
    pub rigidity: Vec<f64>,
}

impl MeshState {
    pub fn capture(doc: &Puppet) -> MeshState {
        MeshState {
            mesh: doc.mesh.clone(),
            weights: doc.weights.clone(),
            rigidity: doc.rigidity.clone(),
        }
    }

    fn apply_to(&self, doc: &mut Puppet) {
        doc.mesh = self.mesh.clone();
        doc.weights = self.weights.clone();
        doc.rigidity = self.rigidity.clone();
    }
}

/// One named edit. Every variant carries the data its execute
/// and undo need — before-values and after-values as plain
/// values. Undo restores the exact prior state, never an
/// approximation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    /// Rename the puppet.
    SetName { before: String, after: String },
    /// Rebind the source document.
    SetSource {
        before: SourceBinding,
        after: SourceBinding,
    },
    /// Generate a grid mesh over a rectangle (the parameters are
    /// part of the payload, so the stack records the act exactly).
    GenerateGridMesh {
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        cols: u32,
        rows: u32,
        before: MeshState,
        after: MeshState,
    },
    /// Append one vertex (with an empty weight list and rigidity
    /// 0). Undo removes the last vertex triple.
    AddVertex { at: [f64; 2] },
    /// Remove one vertex. Triangle lists before/after are part
    /// of the payload because removal renumbers the triangles
    /// that referenced later vertices.
    RemoveVertex {
        index: u32,
        vertex: [f64; 2],
        weights: VertexWeights,
        rigidity: f64,
        triangles_before: Vec<[u32; 3]>,
        triangles_after: Vec<[u32; 3]>,
    },
    /// Move one vertex to an exact position.
    MoveVertex {
        index: u32,
        before: [f64; 2],
        after: [f64; 2],
    },
    /// Append one triangle. Undo removes the last triangle.
    AddTriangle { tri: [u32; 3] },
    /// Remove the triangle at `index`. Undo reinserts it there.
    RemoveTriangle { index: u32, tri: [u32; 3] },
    /// Append one bone. Undo removes the last bone; stack order
    /// guarantees anything referencing it was undone first.
    AddBone { bone: Bone },
    /// Remove one bone. The bone list, weight lists, and angle
    /// tracks before / after are all payload, because removal
    /// renumbers bone references in all three — and renumbering
    /// (including children reparented to the removed bone's
    /// parent) is not invertible from the removed bone alone.
    RemoveBone {
        index: u32,
        bones_before: Vec<Bone>,
        bones_after: Vec<Bone>,
        weights_before: Vec<VertexWeights>,
        weights_after: Vec<VertexWeights>,
        tracks_before: Vec<BoneTrack>,
        tracks_after: Vec<BoneTrack>,
    },
    /// Replace a bone's rest definition (head, angle, length —
    /// and, deliberately, its id: a rename is this command with
    /// only the id changed).
    SetBoneRest {
        index: u32,
        before: Bone,
        after: Bone,
    },
    /// Set a bone's angle limits.
    SetBoneLimits {
        index: u32,
        before: [f64; 2],
        after: [f64; 2],
    },
    /// Set a bone's parent.
    SetBoneParent {
        index: u32,
        before: Option<u32>,
        after: Option<u32>,
    },
    /// Replace one vertex's whole skin-weight list.
    SetVertexWeights {
        vertex: u32,
        before: VertexWeights,
        after: VertexWeights,
    },
    /// Set one vertex's rigidity.
    SetRigidity {
        vertex: u32,
        before: f64,
        after: f64,
    },
    /// One rigidity brush stroke: (vertex, before, after)
    /// triples, applied and undone as a single step.
    PaintRigidityStroke { changes: Vec<(u32, f64, f64)> },
    /// Set, move, or remove one angle key. `after: None` removes
    /// the key; `before: None` records that the key is new.
    SetAngleKey {
        bone: u32,
        frame: i64,
        before: Option<f64>,
        after: Option<f64>,
    },
    /// Set, move, or remove one root-track key.
    SetRootKey {
        frame: i64,
        before: Option<[f64; 2]>,
        after: Option<[f64; 2]>,
    },
    /// A group of commands executed as one user-level act: one
    /// stack entry, one undo step.
    Composite {
        name: String,
        commands: Vec<Command>,
    },
}

impl Command {
    /// The command's stable, human-readable name — part of the
    /// editor's public surface (stack viewer, briefs, logs).
    pub fn name(&self) -> &str {
        match self {
            Command::SetName { .. } => "set-name",
            Command::SetSource { .. } => "set-source",
            Command::GenerateGridMesh { .. } => "generate-grid-mesh",
            Command::AddVertex { .. } => "add-vertex",
            Command::RemoveVertex { .. } => "remove-vertex",
            Command::MoveVertex { .. } => "move-vertex",
            Command::AddTriangle { .. } => "add-triangle",
            Command::RemoveTriangle { .. } => "remove-triangle",
            Command::AddBone { .. } => "add-bone",
            Command::RemoveBone { .. } => "remove-bone",
            Command::SetBoneRest { .. } => "set-bone-rest",
            Command::SetBoneLimits { .. } => "set-bone-limits",
            Command::SetBoneParent { .. } => "set-bone-parent",
            Command::SetVertexWeights { .. } => "set-vertex-weights",
            Command::SetRigidity { .. } => "set-rigidity",
            Command::PaintRigidityStroke { .. } => "paint-rigidity-stroke",
            Command::SetAngleKey { .. } => "set-angle-key",
            Command::SetRootKey { .. } => "set-root-key",
            Command::Composite { name, .. } => name,
        }
    }

    fn apply(&self, doc: &mut Puppet) -> PlasticResult<()> {
        match self {
            Command::SetName { after, .. } => doc.name = after.clone(),
            Command::SetSource { after, .. } => doc.source = after.clone(),
            Command::GenerateGridMesh { after, .. } => after.apply_to(doc),
            Command::AddVertex { at } => {
                doc.mesh.vertices.push(*at);
                doc.weights.push(VertexWeights { entries: vec![] });
                doc.rigidity.push(0.0);
            }
            Command::RemoveVertex {
                index,
                triangles_after,
                ..
            } => {
                let i = *index as usize;
                doc.mesh.vertices.remove(i);
                doc.weights.remove(i);
                doc.rigidity.remove(i);
                doc.mesh.triangles = triangles_after.clone();
            }
            Command::MoveVertex { index, after, .. } => {
                doc.mesh.vertices[*index as usize] = *after;
            }
            Command::AddTriangle { tri } => doc.mesh.triangles.push(*tri),
            Command::RemoveTriangle { index, .. } => {
                doc.mesh.triangles.remove(*index as usize);
            }
            Command::AddBone { bone } => doc.bones.push(bone.clone()),
            Command::RemoveBone {
                bones_after,
                weights_after,
                tracks_after,
                ..
            } => {
                doc.bones = bones_after.clone();
                doc.weights = weights_after.clone();
                doc.animation.bone_tracks = tracks_after.clone();
            }
            Command::SetBoneRest { index, after, .. } => {
                doc.bones[*index as usize] = after.clone();
            }
            Command::SetBoneLimits { index, after, .. } => {
                let bone = &mut doc.bones[*index as usize];
                bone.angle_min = after[0];
                bone.angle_max = after[1];
            }
            Command::SetBoneParent { index, after, .. } => {
                doc.bones[*index as usize].parent = *after;
            }
            Command::SetVertexWeights { vertex, after, .. } => {
                doc.weights[*vertex as usize] = after.clone();
            }
            Command::SetRigidity { vertex, after, .. } => {
                doc.rigidity[*vertex as usize] = *after;
            }
            Command::PaintRigidityStroke { changes } => {
                for (vertex, _, after) in changes {
                    doc.rigidity[*vertex as usize] = *after;
                }
            }
            Command::SetAngleKey {
                bone, frame, after, ..
            } => set_angle_key(doc, *bone, *frame, *after),
            Command::SetRootKey { frame, after, .. } => set_root_key(doc, *frame, *after),
            Command::Composite { commands, .. } => {
                for command in commands {
                    command.apply(doc)?;
                }
            }
        }
        Ok(())
    }

    fn revert(&self, doc: &mut Puppet) -> PlasticResult<()> {
        match self {
            Command::SetName { before, .. } => doc.name = before.clone(),
            Command::SetSource { before, .. } => doc.source = before.clone(),
            Command::GenerateGridMesh { before, .. } => before.apply_to(doc),
            Command::AddVertex { .. } => {
                doc.mesh.vertices.pop();
                doc.weights.pop();
                doc.rigidity.pop();
            }
            Command::RemoveVertex {
                index,
                vertex,
                weights,
                rigidity,
                triangles_before,
                ..
            } => {
                let i = *index as usize;
                doc.mesh.vertices.insert(i, *vertex);
                doc.weights.insert(i, weights.clone());
                doc.rigidity.insert(i, *rigidity);
                doc.mesh.triangles = triangles_before.clone();
            }
            Command::MoveVertex { index, before, .. } => {
                doc.mesh.vertices[*index as usize] = *before;
            }
            Command::AddTriangle { .. } => {
                doc.mesh.triangles.pop();
            }
            Command::RemoveTriangle { index, tri } => {
                doc.mesh.triangles.insert(*index as usize, *tri);
            }
            Command::AddBone { .. } => {
                doc.bones.pop();
            }
            Command::RemoveBone {
                bones_before,
                weights_before,
                tracks_before,
                ..
            } => {
                doc.bones = bones_before.clone();
                doc.weights = weights_before.clone();
                doc.animation.bone_tracks = tracks_before.clone();
            }
            Command::SetBoneRest { index, before, .. } => {
                doc.bones[*index as usize] = before.clone();
            }
            Command::SetBoneLimits { index, before, .. } => {
                let bone = &mut doc.bones[*index as usize];
                bone.angle_min = before[0];
                bone.angle_max = before[1];
            }
            Command::SetBoneParent { index, before, .. } => {
                doc.bones[*index as usize].parent = *before;
            }
            Command::SetVertexWeights { vertex, before, .. } => {
                doc.weights[*vertex as usize] = before.clone();
            }
            Command::SetRigidity { vertex, before, .. } => {
                doc.rigidity[*vertex as usize] = *before;
            }
            Command::PaintRigidityStroke { changes } => {
                for (vertex, before, _) in changes {
                    doc.rigidity[*vertex as usize] = *before;
                }
            }
            Command::SetAngleKey {
                bone,
                frame,
                before,
                ..
            } => set_angle_key(doc, *bone, *frame, *before),
            Command::SetRootKey { frame, before, .. } => set_root_key(doc, *frame, *before),
            Command::Composite { commands, .. } => {
                for command in commands.iter().rev() {
                    command.revert(doc)?;
                }
            }
        }
        Ok(())
    }
}

/// Sets (or, with `None`, removes) one angle key, maintaining
/// the track invariants: keys sorted by frame, an emptied track
/// removed, a missing track created on insert. Shared by apply
/// and revert — the operation is its own inverse given the
/// recorded before-value.
fn set_angle_key(doc: &mut Puppet, bone: u32, frame: i64, value: Option<f64>) {
    let tracks = &mut doc.animation.bone_tracks;
    match tracks.iter_mut().find(|t| t.bone == bone) {
        Some(track) => {
            match track.keys.iter().position(|k| k.frame == frame) {
                Some(pos) => match value {
                    Some(offset) => track.keys[pos].offset = offset,
                    None => {
                        track.keys.remove(pos);
                    }
                },
                None => {
                    if let Some(offset) = value {
                        let pos = track.keys.partition_point(|k| k.frame < frame);
                        track.keys.insert(pos, AngleKey { frame, offset });
                    }
                }
            }
            if track.keys.is_empty() {
                tracks.retain(|t| t.bone != bone);
            }
        }
        None => {
            if let Some(offset) = value {
                tracks.push(BoneTrack {
                    bone,
                    keys: vec![AngleKey { frame, offset }],
                });
                tracks.sort_by_key(|t| t.bone);
            }
        }
    }
}

fn set_root_key(doc: &mut Puppet, frame: i64, value: Option<[f64; 2]>) {
    let keys = &mut doc.animation.root_keys;
    match keys.iter().position(|k| k.frame == frame) {
        Some(pos) => match value {
            Some(offset) => keys[pos].offset = offset,
            None => {
                keys.remove(pos);
            }
        },
        None => {
            if let Some(offset) = value {
                let pos = keys.partition_point(|k| k.frame < frame);
                keys.insert(pos, RootKey { frame, offset });
            }
        }
    }
}

/// One row of the stack read-back: the command's name and
/// whether it is currently applied (at or below the cursor).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StackEntry {
    pub name: String,
    pub applied: bool,
}

/// The editor: a document plus its command stack. The document
/// is only reachable through [`Editor::execute`],
/// [`Editor::undo`], and [`Editor::redo`] — there is no mutable
/// accessor, by design.
pub struct Editor {
    doc: Puppet,
    stack: Vec<Command>,
    cursor: usize,
}

impl Editor {
    pub fn new(doc: Puppet) -> Editor {
        Editor {
            doc,
            stack: Vec::new(),
            cursor: 0,
        }
    }

    pub fn document(&self) -> &Puppet {
        &self.doc
    }

    pub fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_redo(&self) -> bool {
        self.cursor < self.stack.len()
    }

    /// The stack as an artefact: every command in order, with
    /// the undo/redo cursor visible as the applied boundary.
    pub fn stack_view(&self) -> Vec<StackEntry> {
        self.stack
            .iter()
            .enumerate()
            .map(|(i, command)| StackEntry {
                name: command.name().to_string(),
                applied: i < self.cursor,
            })
            .collect()
    }

    /// Executes one command through the public path. The
    /// resulting document is validated before it is committed:
    /// a command that would produce an invalid document is
    /// refused with the validation error and the document is
    /// untouched. A successful edit clears any freeze block —
    /// a frozen document that changes no longer verifies, so
    /// the freeze must be re-taken explicitly.
    pub fn execute(&mut self, command: Command) -> PlasticResult<()> {
        let mut next = self.doc.clone();
        command.apply(&mut next)?;
        next.validate()?;
        next.freeze = None;
        self.doc = next;
        self.stack.truncate(self.cursor);
        self.stack.push(command);
        self.cursor += 1;
        Ok(())
    }

    /// Groups commands into one composite and executes it as a
    /// single stack entry (one undo step).
    pub fn execute_group(
        &mut self,
        name: impl Into<String>,
        commands: Vec<Command>,
    ) -> PlasticResult<()> {
        self.execute(Command::Composite {
            name: name.into(),
            commands,
        })
    }

    pub fn undo(&mut self) -> PlasticResult<bool> {
        if !self.can_undo() {
            return Ok(false);
        }
        let command = self.stack[self.cursor - 1].clone();
        let mut next = self.doc.clone();
        command.revert(&mut next)?;
        next.validate()?;
        next.freeze = None;
        self.doc = next;
        self.cursor -= 1;
        Ok(true)
    }

    pub fn redo(&mut self) -> PlasticResult<bool> {
        if !self.can_redo() {
            return Ok(false);
        }
        let command = self.stack[self.cursor].clone();
        let mut next = self.doc.clone();
        command.apply(&mut next)?;
        next.validate()?;
        next.freeze = None;
        self.doc = next;
        self.cursor += 1;
        Ok(true)
    }

    /// Freezes the current document (see [`Puppet::freeze`]).
    /// Not a command: freezing is a pipeline act over the
    /// document, not an edit to it.
    pub fn freeze(&mut self) -> PlasticResult<()> {
        self.doc.freeze()
    }
}

// ---------------------------------------------------------------------
// Gesture-level command builders.
//
// The surface's gestures and any scripted authoring both build
// commands through these helpers: each reads the document's
// current state to fill in before-values, so the resulting
// command is exact. A helper never mutates the document itself.
// ---------------------------------------------------------------------

/// Builds the grid-generation command over a rectangle.
pub fn cmd_generate_grid(
    doc: &Puppet,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    cols: u32,
    rows: u32,
) -> Command {
    let mesh = lumen_plastic::grid_mesh(x, y, width, height, cols, rows);
    let count = mesh.vertices.len();
    Command::GenerateGridMesh {
        x,
        y,
        width,
        height,
        cols,
        rows,
        before: MeshState::capture(doc),
        after: MeshState {
            weights: (0..count)
                .map(|_| VertexWeights { entries: vec![] })
                .collect(),
            rigidity: vec![0.0; count],
            mesh,
        },
    }
}

/// Builds the command that removes vertex `index`, renumbering
/// the triangles that referenced later vertices and dropping
/// triangles that referenced the removed vertex.
pub fn cmd_remove_vertex(doc: &Puppet, index: u32) -> Command {
    let i = index as usize;
    let triangles_before = doc.mesh.triangles.clone();
    let triangles_after: Vec<[u32; 3]> = triangles_before
        .iter()
        .filter(|tri| !tri.contains(&index))
        .map(|tri| tri.map(|v| if v > index { v - 1 } else { v }))
        .collect();
    Command::RemoveVertex {
        index,
        vertex: doc.mesh.vertices[i],
        weights: doc.weights[i].clone(),
        rigidity: doc.rigidity[i],
        triangles_before,
        triangles_after,
    }
}

/// Builds the command that removes bone `index`, renumbering
/// bone references in the bone list (parents), weight lists,
/// and angle tracks. Children of the removed bone are
/// reparented to the removed bone's parent. Vertices whose
/// weights named the removed bone lose that entry and are
/// renormalized proportionally; a vertex left with no entries
/// becomes unskinned (pinned). Every affected list is recorded
/// before/after in the payload, so undo is lossless.
pub fn cmd_remove_bone(doc: &Puppet, index: u32) -> Command {
    let removed = &doc.bones[index as usize];
    let bones_after: Vec<Bone> = doc
        .bones
        .iter()
        .enumerate()
        .filter(|(i, _)| *i as u32 != index)
        .map(|(_, b)| {
            let mut bone = b.clone();
            bone.parent = match bone.parent {
                Some(p) if p == index => removed.parent.map(|g| if g > index { g - 1 } else { g }),
                Some(p) if p > index => Some(p - 1),
                other => other,
            };
            bone
        })
        .collect();
    let weights_after: Vec<VertexWeights> = doc
        .weights
        .iter()
        .map(|vw| {
            let mut entries: Vec<WeightEntry> = vw
                .entries
                .iter()
                .filter(|e| e.bone != index)
                .map(|e| WeightEntry {
                    bone: if e.bone > index { e.bone - 1 } else { e.bone },
                    weight: e.weight,
                })
                .collect();
            let sum: f64 = entries.iter().map(|e| e.weight).sum();
            if !entries.is_empty() && (sum - 1.0).abs() > 1e-9 {
                for entry in &mut entries {
                    entry.weight /= sum;
                }
            }
            VertexWeights { entries }
        })
        .collect();
    let tracks_after: Vec<BoneTrack> = doc
        .animation
        .bone_tracks
        .iter()
        .filter(|t| t.bone != index)
        .map(|t| BoneTrack {
            bone: if t.bone > index { t.bone - 1 } else { t.bone },
            keys: t.keys.clone(),
        })
        .collect();
    Command::RemoveBone {
        index,
        bones_before: doc.bones.clone(),
        bones_after,
        weights_before: doc.weights.clone(),
        weights_after,
        tracks_before: doc.animation.bone_tracks.clone(),
        tracks_after,
    }
}

/// Builds the weight-paint command: set vertex `vertex`'s weight
/// on `bone` to `value`, rescaling the vertex's other weights
/// proportionally so the list still sums to 1. Painting to 1
/// leaves the single entry; painting a vertex with no other
/// entries to less than 1 is refused (there is nothing to
/// distribute the remainder to — an exactness refusal, not a
/// silent normalization).
pub fn cmd_paint_weight(
    doc: &Puppet,
    vertex: u32,
    bone: u32,
    value: f64,
) -> PlasticResult<Command> {
    if !(0.0..=1.0).contains(&value) {
        return Err(PlasticError::new(
            "PLASTIC-PAINT",
            format!("paint value {value} is outside [0, 1]"),
        ));
    }
    let before = doc.weights[vertex as usize].clone();
    let others: Vec<WeightEntry> = before
        .entries
        .iter()
        .filter(|e| e.bone != bone)
        .cloned()
        .collect();
    let other_sum: f64 = others.iter().map(|e| e.weight).sum();
    let remainder = 1.0 - value;
    let mut entries: Vec<WeightEntry> = Vec::new();
    if value > 0.0 {
        entries.push(WeightEntry {
            bone,
            weight: value,
        });
    }
    if remainder > 0.0 {
        if other_sum <= 0.0 {
            if entries.is_empty() {
                // Painting 0 onto a vertex that does not name the
                // bone: an exact no-op, not an error.
                return Ok(Command::SetVertexWeights {
                    vertex,
                    before: before.clone(),
                    after: before,
                });
            }
            return Err(PlasticError::new(
                "PLASTIC-PAINT",
                "cannot paint a partial weight onto a vertex with no other weights to hold the remainder",
            ));
        }
        for entry in &others {
            let scaled = entry.weight * (remainder / other_sum);
            if scaled > 0.0 {
                entries.push(WeightEntry {
                    bone: entry.bone,
                    weight: scaled,
                });
            }
        }
    }
    entries.sort_by_key(|e| e.bone);
    Ok(Command::SetVertexWeights {
        vertex,
        before,
        after: VertexWeights { entries },
    })
}

/// Builds the rigidity-paint command for one vertex.
pub fn cmd_paint_rigidity(doc: &Puppet, vertex: u32, value: f64) -> Command {
    Command::SetRigidity {
        vertex,
        before: doc.rigidity[vertex as usize],
        after: value,
    }
}

/// Builds the angle-key command for the key at (`bone`, `frame`)
/// — `after: None` removes the key.
pub fn cmd_set_angle_key(doc: &Puppet, bone: u32, frame: i64, after: Option<f64>) -> Command {
    let before = doc
        .animation
        .bone_tracks
        .iter()
        .find(|t| t.bone == bone)
        .and_then(|t| t.keys.iter().find(|k| k.frame == frame))
        .map(|k| k.offset);
    Command::SetAngleKey {
        bone,
        frame,
        before,
        after,
    }
}

/// Builds the root-key command for `frame`.
pub fn cmd_set_root_key(doc: &Puppet, frame: i64, after: Option<[f64; 2]>) -> Command {
    let before = doc
        .animation
        .root_keys
        .iter()
        .find(|k| k.frame == frame)
        .map(|k| k.offset);
    Command::SetRootKey {
        frame,
        before,
        after,
    }
}

/// Re-exported so surface code names one error vocabulary.
pub type EditorResult<T> = PlasticResult<T>;

/// Keeps the `Animation` import meaningful for surface code
/// that constructs animation payloads.
pub fn empty_animation() -> Animation {
    Animation::default()
}

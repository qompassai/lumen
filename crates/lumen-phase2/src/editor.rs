//! The editor core: document, named commands, delta undo/redo,
//! op-log, persistent state (cross-process continuity).
//!
//! Cure C-1 (Phase 2 grill, 2026-12-25):
//! (a) Undo records are DELTA records: each command stores the
//!     minimal before/after image of the fields it touches, not
//!     a document clone; undo applies the inverse delta, redo
//!     the forward delta. `MAX_UNDO` now bounds delta records.
//! (b) Document identity is an INCREMENTAL DIGEST: per-section
//!     digests (rig / weights / correctives / IK / blend layer)
//!     are maintained as commands dirty sections and recomposed
//!     into the document hash. A section digest is an
//!     LtHash-style wrapping sum of per-entry SHA-256 digests
//!     over the section's canonical fragments (for the blend
//!     layer, a single value, the SHA-256 of its canonical
//!     fragment); the document hash is the SHA-256 of the five
//!     section digests in canonical field order, prefixed by
//!     the format digest. The canonical serialisation of the
//!     document does not change (`canonical_bytes` is
//!     untouched); only the digest's computation cost changes
//!     — a command recomputes only the entries it touches.
//!     A monolithic SHA-256 over the canonical bytes cannot
//!     serve as the per-command digest at factory scale: it
//!     measures 450 us/op over the 828,334-byte factory
//!     document on primo, a ~2,200 ops/s ceiling against the
//!     falsifier leg's 10,000 ops/s bar.
//!
//! Profile cure (2026-12-25, torogao-parity commission):
//! a measured profile of the post-C-1 editor on the factory
//! document put a single-entry paint at 1.0 us/op — except
//! when the named bone sits late in the rig, where the
//! linear bone-existence scan added ~3.2 us (4.2 us/op
//! total). The scan is replaced by a name->index cache
//! (`EditorDoc::bone_lookup`): bones are only appended and
//! popped at the end of the rig, so the cache is maintained
//! exactly at those points and rebuilt wherever the digest
//! is refreshed. The cache is never serialised, so the
//! canonical bytes and the document identity are unchanged;
//! a lookup miss falls back to the scan, so a stale cache
//! could only cost speed, never correctness. The digest
//! equivalence this cache must never disturb is pinned by
//! `tests/digest_equivalence.rs`.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use lumen_phase1::blend::{BlendMode, BlendSpec, Clip, Key, Track};

/// The editor command census. Every face (code, CLI, TUI, GUI,
/// MCP) must enumerate exactly these names.
pub const CAPABILITIES: [&str; 8] = [
    "editor.rig-variant",
    "editor.gizmo-transform",
    "editor.weight-paint",
    "editor.corrective-author",
    "editor.ik-author",
    "editor.blend-retime",
    "editor.undo",
    "editor.redo",
];

/// Bounded undo depth (Tiger Style: bounded work). Bounds
/// delta records since cure C-1.
pub const MAX_UNDO: usize = 128;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bone {
    pub name: String,
    pub parent: Option<String>,
    /// Gizmo transform offset, milli-units.
    pub offset_milli: [i64; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Corrective {
    pub pose: String,
    pub channel: String,
    pub delta_milli: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IkAuth {
    pub name: String,
    pub target_milli: [i64; 3],
}

/// A 256-bit digest accumulator (four wrapping u64 lanes).
type Acc = [u64; 4];

fn leaf_digest(fragment: &[u8]) -> Acc {
    let d = Sha256::digest(fragment);
    let mut out = [0u64; 4];
    for (i, lane) in out.iter_mut().enumerate() {
        *lane = u64::from_be_bytes(d[i * 8..i * 8 + 8].try_into().expect("digest lane"));
    }
    out
}

fn acc_add(acc: &mut Acc, leaf: &Acc) {
    for i in 0..4 {
        acc[i] = acc[i].wrapping_add(leaf[i]);
    }
}

fn acc_sub(acc: &mut Acc, leaf: &Acc) {
    for i in 0..4 {
        acc[i] = acc[i].wrapping_sub(leaf[i]);
    }
}

/// Index-bound leaf for ordered (Vec) sections: the leaf binds
/// the entry's position as well as its canonical fragment, so
/// reordering a section changes its digest.
fn indexed_leaf(index: usize, fragment: &[u8]) -> Acc {
    let mut buf = Vec::with_capacity(8 + fragment.len());
    buf.extend_from_slice(&(index as u64).to_be_bytes());
    buf.extend_from_slice(fragment);
    leaf_digest(&buf)
}

fn fragment<T: Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_string(value).expect("section value serialises").into_bytes()
}

/// The canonical fragment of one weights entry, exactly as it
/// appears inside the weights object's canonical serialisation
/// (`"key":value`).
fn weight_fragment(key: &str, value: i64) -> Vec<u8> {
    let mut f = serde_json::to_string(key).expect("key serialises").into_bytes();
    f.push(b':');
    f.extend_from_slice(value.to_string().as_bytes());
    f
}

/// Per-section digests of the document, maintained
/// incrementally by the editor (cure C-1b). Not serialised:
/// the state file stores the document and the delta stacks;
/// digests are recomputed in full on load (a cold path).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DocDigest {
    pub valid: bool,
    pub rig: Acc,
    pub weights: Acc,
    pub correctives: Acc,
    pub ik: Acc,
    pub blend: [u8; 32],
    pub hash: String,
}

impl DocDigest {
    /// Recompose the document hash from the section digests.
    fn recompose(&mut self) {
        let mut h = Sha256::new();
        h.update(Sha256::digest(DOC_FORMAT.as_bytes()));
        for acc in [&self.rig, &self.weights, &self.correctives, &self.ik] {
            for lane in acc {
                h.update(lane.to_be_bytes());
            }
        }
        h.update(self.blend);
        self.hash = format!("{:x}", h.finalize());
    }
}

/// The editor document: rig + weights + correctives + IK
/// authoring + the Phase 1 blend layer as data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EditorDoc {
    pub format: String,
    pub bones: Vec<Bone>,
    /// key "v<vertex>:<bone>" -> weight milli 0..=1000.
    pub weights: BTreeMap<String, i64>,
    pub correctives: Vec<Corrective>,
    pub ik: Vec<IkAuth>,
    pub blend: BlendSpec,
    /// Incremental digest cache (cure C-1b); never serialised,
    /// so the canonical bytes are unchanged.
    #[serde(skip)]
    pub digest: DocDigest,
    /// Bone name -> index cache (profile cure, 2026-12-25);
    /// never serialised, so the canonical bytes are unchanged.
    /// Maintained at the rig's append/pop points and rebuilt
    /// by `refresh_digest` (the cold path).
    #[serde(skip)]
    pub bone_lookup: HashMap<String, usize>,
}

pub const DOC_FORMAT: &str = "lumen-editor-doc/1";

fn default_blend() -> BlendSpec {
    let mut ch = BTreeMap::new();
    ch.insert(
        "arm.l".to_string(),
        vec![
            Key { t_us: 0, v_milli: 100 },
            Key { t_us: 100_000, v_milli: 300 },
        ],
    );
    ch.insert(
        "foot.contact".to_string(),
        vec![
            Key { t_us: 0, v_milli: 1000 },
            Key { t_us: 100_000, v_milli: 1000 },
        ],
    );
    BlendSpec {
        format: "lumen-blend-spec/1".to_string(),
        duration_us: 200_000,
        clips: vec![Clip { name: "idle".to_string(), channels: ch }],
        tracks: vec![Track {
            clip: "idle".to_string(),
            start_us: 0,
            weight: vec![Key { t_us: 0, v_milli: 1000 }],
            mode: BlendMode::Normal,
            transition: None,
        }],
        ik: vec![],
    }
}

impl Default for EditorDoc {
    fn default() -> Self {
        let mut doc = EditorDoc {
            format: DOC_FORMAT.to_string(),
            bones: vec![
                Bone { name: "root".into(), parent: None, offset_milli: [0, 0, 0] },
                Bone {
                    name: "shoulder.L".into(),
                    parent: Some("root".into()),
                    offset_milli: [100, 200, 0],
                },
            ],
            weights: BTreeMap::new(),
            correctives: vec![],
            ik: vec![],
            blend: default_blend(),
            digest: DocDigest::default(),
            bone_lookup: HashMap::new(),
        };
        doc.refresh_digest();
        doc
    }
}

impl EditorDoc {
    pub fn canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_string(self).expect("doc serialises").into_bytes()
    }

    /// Compute every section digest from the document content
    /// (the cold path: construction and state load).
    fn compute_sections(&self) -> DocDigest {
        let mut d = DocDigest { valid: true, ..Default::default() };
        for (i, b) in self.bones.iter().enumerate() {
            acc_add(&mut d.rig, &indexed_leaf(i, &fragment(b)));
        }
        for (k, v) in &self.weights {
            acc_add(&mut d.weights, &leaf_digest(&weight_fragment(k, *v)));
        }
        for (i, c) in self.correctives.iter().enumerate() {
            acc_add(&mut d.correctives, &indexed_leaf(i, &fragment(c)));
        }
        for (i, a) in self.ik.iter().enumerate() {
            acc_add(&mut d.ik, &indexed_leaf(i, &fragment(a)));
        }
        d.blend = Sha256::digest(fragment(&self.blend)).into();
        d.recompose();
        d
    }

    /// Recompute and store all section digests from content.
    /// Also rebuilds the bone lookup cache: this is the cold
    /// path every document construction and state load takes.
    pub fn refresh_digest(&mut self) {
        self.bone_lookup.clear();
        for (i, b) in self.bones.iter().enumerate() {
            self.bone_lookup.insert(b.name.clone(), i);
        }
        self.digest = self.compute_sections();
    }

    /// The index of the bone named `name`, if any. Cache hit
    /// first; a miss falls back to the linear scan, so the
    /// result is the scan's result whether or not the cache
    /// is warm.
    fn lookup_bone(&self, name: &str) -> Option<usize> {
        match self.bone_lookup.get(name) {
            Some(&i) => Some(i),
            None => self.bones.iter().position(|b| b.name == name),
        }
    }

    /// The document hash: the recomposed incremental digest
    /// (cure C-1b). O(1) for editor-maintained documents; a
    /// document whose cache was never built (e.g. freshly
    /// deserialised outside `Editor::load_state`) computes the
    /// same recomposition from content on the spot.
    pub fn hash(&self) -> String {
        if self.digest.valid {
            self.digest.hash.clone()
        } else {
            self.compute_sections().hash
        }
    }

    // -- Incremental digest updates (cure C-1b). Each adjusts
    // only the section the mutation dirtied, then recomposes.
    // No-ops when the cache was never built; `hash()` then
    // computes the same value from content.

    fn digest_bone_appended(&mut self, index: usize, bone: &Bone) {
        if self.digest.valid {
            acc_add(&mut self.digest.rig, &indexed_leaf(index, &fragment(bone)));
            self.digest.recompose();
        }
    }
    fn digest_bone_removed(&mut self, index: usize, bone: &Bone) {
        if self.digest.valid {
            acc_sub(&mut self.digest.rig, &indexed_leaf(index, &fragment(bone)));
            self.digest.recompose();
        }
    }
    fn digest_bone_changed(&mut self, index: usize, before: &Bone, after: &Bone) {
        if self.digest.valid {
            acc_sub(&mut self.digest.rig, &indexed_leaf(index, &fragment(before)));
            acc_add(&mut self.digest.rig, &indexed_leaf(index, &fragment(after)));
            self.digest.recompose();
        }
    }
    fn digest_weight_changed(&mut self, key: &str, before: Option<i64>, after: Option<i64>) {
        if self.digest.valid {
            if let Some(b) = before {
                acc_sub(&mut self.digest.weights, &leaf_digest(&weight_fragment(key, b)));
            }
            if let Some(a) = after {
                acc_add(&mut self.digest.weights, &leaf_digest(&weight_fragment(key, a)));
            }
            self.digest.recompose();
        }
    }
    fn digest_corrective_appended(&mut self, index: usize, c: &Corrective) {
        if self.digest.valid {
            acc_add(&mut self.digest.correctives, &indexed_leaf(index, &fragment(c)));
            self.digest.recompose();
        }
    }
    fn digest_corrective_removed(&mut self, index: usize, c: &Corrective) {
        if self.digest.valid {
            acc_sub(&mut self.digest.correctives, &indexed_leaf(index, &fragment(c)));
            self.digest.recompose();
        }
    }
    fn digest_ik_appended(&mut self, index: usize, a: &IkAuth) {
        if self.digest.valid {
            acc_add(&mut self.digest.ik, &indexed_leaf(index, &fragment(a)));
            self.digest.recompose();
        }
    }
    fn digest_ik_removed(&mut self, index: usize, a: &IkAuth) {
        if self.digest.valid {
            acc_sub(&mut self.digest.ik, &indexed_leaf(index, &fragment(a)));
            self.digest.recompose();
        }
    }
    fn digest_blend_changed(&mut self) {
        if self.digest.valid {
            self.digest.blend = Sha256::digest(fragment(&self.blend)).into();
            self.digest.recompose();
        }
    }

    /// The viewport MODEL (GUI face): bones with gizmo offsets
    /// as data. No rasterisation is claimed.
    pub fn viewport_model(&self) -> String {
        let v = serde_json::json!({
            "format": "lumen-editor-viewport-model/1",
            "doc_hash": self.hash(),
            "gizmos": self.bones.iter().map(|b| serde_json::json!({
                "bone": b.name, "parent": b.parent, "offset_milli": b.offset_milli
            })).collect::<Vec<_>>(),
            "weights": self.weights.len(),
            "correctives": self.correctives.len(),
            "ik": self.ik.len(),
        });
        serde_json::to_string(&v).expect("viewport serialises")
    }
}

/// One named editor command (data payload only; no direct
/// mutation path exists outside `Editor::execute`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "kebab-case")]
pub enum EditorCommand {
    RigVariant { bone: String, parent: Option<String> },
    GizmoTransform { bone: String, delta_milli: [i64; 3] },
    WeightPaint { vertex: u32, bone: String, weight_milli: i64 },
    CorrectiveAuthor { pose: String, channel: String, delta_milli: i64 },
    IkAuthor { name: String, target_milli: [i64; 3] },
    BlendRetime { track: usize, start_us: i64 },
    Undo,
    Redo,
}

impl EditorCommand {
    pub fn name(&self) -> &'static str {
        match self {
            EditorCommand::RigVariant { .. } => "editor.rig-variant",
            EditorCommand::GizmoTransform { .. } => "editor.gizmo-transform",
            EditorCommand::WeightPaint { .. } => "editor.weight-paint",
            EditorCommand::CorrectiveAuthor { .. } => "editor.corrective-author",
            EditorCommand::IkAuthor { .. } => "editor.ik-author",
            EditorCommand::BlendRetime { .. } => "editor.blend-retime",
            EditorCommand::Undo => "editor.undo",
            EditorCommand::Redo => "editor.redo",
        }
    }
}

/// A delta undo record (cure C-1a): the minimal before/after
/// image of the fields one command touched. Undo applies the
/// before-image, redo the after-image; neither clones the
/// document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Delta {
    /// A bone was appended; undo removes it, redo re-appends.
    BoneAdded { bone: Bone },
    /// A bone's gizmo offset changed in place.
    BoneOffset { index: usize, before: [i64; 3], after: [i64; 3] },
    /// One weight entry was set; `before` is its prior value
    /// (`None` = the entry did not exist).
    WeightSet { key: String, before: Option<i64>, after: i64 },
    /// A corrective was appended; undo removes it.
    CorrectiveAdded { value: Corrective },
    /// An IK authoring entry was appended; undo removes it.
    IkAdded { value: IkAuth },
    /// A blend track's start changed.
    TrackStart { track: usize, before: i64, after: i64 },
}

/// The editor: document + bounded delta undo/redo + op-log.
/// The whole struct is the persistent state file's content
/// (since cure C-1 the stacks store delta records, not
/// document clones).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Editor {
    pub doc: EditorDoc,
    pub undo_stack: Vec<Delta>,
    pub redo_stack: Vec<Delta>,
    pub op_log: Vec<String>,
}

impl Default for Editor {
    fn default() -> Self {
        Editor { doc: EditorDoc::default(), undo_stack: vec![], redo_stack: vec![], op_log: vec![] }
    }
}

impl Editor {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn capabilities(&self) -> [&'static str; 8] {
        CAPABILITIES
    }
    fn bone_index(&self, name: &str) -> Result<usize, String> {
        self.doc
            .lookup_bone(name)
            .ok_or_else(|| format!("EditorUnknownBone: bone {name:?} is not in the document"))
    }

    /// Validate and apply one authoring command, returning its
    /// delta record. Refusals are by name and are raised before
    /// any mutation, so a refused command leaves the document
    /// and its digest untouched.
    fn apply(&mut self, cmd: &EditorCommand) -> Result<Delta, String> {
        match cmd {
            EditorCommand::RigVariant { bone, parent } => {
                if self.doc.lookup_bone(bone).is_some() {
                    return Err(format!("EditorDuplicateBone: bone {bone:?} already exists"));
                }
                if let Some(p) = parent
                    && self.doc.lookup_bone(p).is_none()
                {
                    return Err(format!("EditorUnknownBone: parent {p:?} is not in the document"));
                }
                let b = Bone { name: bone.clone(), parent: parent.clone(), offset_milli: [0, 0, 0] };
                let index = self.doc.bones.len();
                self.doc.digest_bone_appended(index, &b);
                self.doc.bones.push(b.clone());
                self.doc.bone_lookup.insert(b.name.clone(), index);
                Ok(Delta::BoneAdded { bone: b })
            }
            EditorCommand::GizmoTransform { bone, delta_milli } => {
                let index = self.bone_index(bone)?;
                let before_bone = self.doc.bones[index].clone();
                let mut after_bone = before_bone.clone();
                for i in 0..3 {
                    after_bone.offset_milli[i] += delta_milli[i];
                }
                let (before, after) = (before_bone.offset_milli, after_bone.offset_milli);
                self.doc.digest_bone_changed(index, &before_bone, &after_bone);
                self.doc.bones[index] = after_bone;
                Ok(Delta::BoneOffset { index, before, after })
            }
            EditorCommand::WeightPaint { vertex, bone, weight_milli } => {
                if !(0..=1000).contains(weight_milli) {
                    return Err(format!(
                        "EditorWeightOutOfRange: weight {weight_milli} outside 0..=1000 milli"
                    ));
                }
                if self.doc.lookup_bone(bone).is_none() {
                    return Err(format!("EditorUnknownBone: bone {bone:?} is not in the document"));
                }
                let key = format!("v{vertex}:{bone}");
                let before = self.doc.weights.get(&key).copied();
                self.doc.digest_weight_changed(&key, before, Some(*weight_milli));
                self.doc.weights.insert(key.clone(), *weight_milli);
                Ok(Delta::WeightSet { key, before, after: *weight_milli })
            }
            EditorCommand::CorrectiveAuthor { pose, channel, delta_milli } => {
                let c = Corrective { pose: pose.clone(), channel: channel.clone(), delta_milli: *delta_milli };
                let index = self.doc.correctives.len();
                self.doc.digest_corrective_appended(index, &c);
                self.doc.correctives.push(c.clone());
                Ok(Delta::CorrectiveAdded { value: c })
            }
            EditorCommand::IkAuthor { name, target_milli } => {
                if self.doc.ik.iter().any(|c| &c.name == name) {
                    return Err(format!("EditorDuplicateIk: constraint {name:?} already exists"));
                }
                let a = IkAuth { name: name.clone(), target_milli: *target_milli };
                let index = self.doc.ik.len();
                self.doc.digest_ik_appended(index, &a);
                self.doc.ik.push(a.clone());
                Ok(Delta::IkAdded { value: a })
            }
            EditorCommand::BlendRetime { track, start_us } => {
                let before = {
                    let t = self.doc.blend.tracks.get(*track).ok_or_else(|| {
                        format!("EditorUnknownTrack: track index {track} out of range")
                    })?;
                    if *start_us < 0 || *start_us > self.doc.blend.duration_us {
                        return Err(format!(
                            "EditorRetimeOutOfRange: start {start_us} outside the blend duration"
                        ));
                    }
                    t.start_us
                };
                // Validate the would-be spec before mutating, so
                // a refusal leaves the document untouched.
                let mut probe = self.doc.blend.clone();
                probe.tracks[*track].start_us = *start_us;
                probe.validate().map_err(|r| r.to_string())?;
                self.doc.blend.tracks[*track].start_us = *start_us;
                self.doc.digest_blend_changed();
                Ok(Delta::TrackStart { track: *track, before, after: *start_us })
            }
            EditorCommand::Undo | EditorCommand::Redo => {
                Err("EditorInternal: undo/redo route through execute".to_string())
            }
        }
    }

    /// Apply a delta record in the undo direction (restore the
    /// before-image of the fields it touches).
    fn apply_inverse(&mut self, delta: &Delta) -> Result<(), String> {
        match delta {
            Delta::BoneAdded { bone } => {
                let popped = self.doc.bones.pop().ok_or("EditorInternal: delta undo on an empty rig")?;
                if popped.name != bone.name {
                    return Err("EditorInternal: delta undo bone mismatch".to_string());
                }
                let index = self.doc.bones.len();
                self.doc.digest_bone_removed(index, &popped);
                self.doc.bone_lookup.remove(&popped.name);
                Ok(())
            }
            Delta::BoneOffset { index, before, .. } => {
                let cur = self.doc.bones.get(*index).ok_or("EditorInternal: delta undo bone index")?.clone();
                let mut restored = cur.clone();
                restored.offset_milli = *before;
                self.doc.digest_bone_changed(*index, &cur, &restored);
                self.doc.bones[*index] = restored;
                Ok(())
            }
            Delta::WeightSet { key, before, .. } => {
                let cur = self.doc.weights.get(key).copied();
                self.doc.digest_weight_changed(key, cur, *before);
                match before {
                    Some(v) => {
                        self.doc.weights.insert(key.clone(), *v);
                    }
                    None => {
                        self.doc.weights.remove(key);
                    }
                }
                Ok(())
            }
            Delta::CorrectiveAdded { value } => {
                let popped = self.doc.correctives.pop().ok_or("EditorInternal: delta undo on empty correctives")?;
                if popped != *value {
                    return Err("EditorInternal: delta undo corrective mismatch".to_string());
                }
                let index = self.doc.correctives.len();
                self.doc.digest_corrective_removed(index, &popped);
                Ok(())
            }
            Delta::IkAdded { value } => {
                let popped = self.doc.ik.pop().ok_or("EditorInternal: delta undo on empty ik")?;
                if popped != *value {
                    return Err("EditorInternal: delta undo ik mismatch".to_string());
                }
                let index = self.doc.ik.len();
                self.doc.digest_ik_removed(index, &popped);
                Ok(())
            }
            Delta::TrackStart { track, before, .. } => {
                let t = self.doc.blend.tracks.get_mut(*track).ok_or("EditorInternal: delta undo track")?;
                t.start_us = *before;
                self.doc.digest_blend_changed();
                Ok(())
            }
        }
    }

    /// Apply a delta record in the redo direction (restore the
    /// after-image of the fields it touches).
    fn apply_forward(&mut self, delta: &Delta) -> Result<(), String> {
        match delta {
            Delta::BoneAdded { bone } => {
                let index = self.doc.bones.len();
                self.doc.digest_bone_appended(index, bone);
                self.doc.bones.push(bone.clone());
                self.doc.bone_lookup.insert(bone.name.clone(), index);
                Ok(())
            }
            Delta::BoneOffset { index, after, .. } => {
                let cur = self.doc.bones.get(*index).ok_or("EditorInternal: delta redo bone index")?.clone();
                let mut next = cur.clone();
                next.offset_milli = *after;
                self.doc.digest_bone_changed(*index, &cur, &next);
                self.doc.bones[*index] = next;
                Ok(())
            }
            Delta::WeightSet { key, after, .. } => {
                let cur = self.doc.weights.get(key).copied();
                self.doc.digest_weight_changed(key, cur, Some(*after));
                self.doc.weights.insert(key.clone(), *after);
                Ok(())
            }
            Delta::CorrectiveAdded { value } => {
                let index = self.doc.correctives.len();
                self.doc.digest_corrective_appended(index, value);
                self.doc.correctives.push(value.clone());
                Ok(())
            }
            Delta::IkAdded { value } => {
                let index = self.doc.ik.len();
                self.doc.digest_ik_appended(index, value);
                self.doc.ik.push(value.clone());
                Ok(())
            }
            Delta::TrackStart { track, after, .. } => {
                let t = self.doc.blend.tracks.get_mut(*track).ok_or("EditorInternal: delta redo track")?;
                t.start_us = *after;
                self.doc.digest_blend_changed();
                Ok(())
            }
        }
    }

    /// Execute one named command on the stack. Returns the
    /// resulting document hash. Refusals are by name and leave
    /// the document and op-log untouched.
    pub fn execute(&mut self, cmd: &EditorCommand) -> Result<String, String> {
        match cmd {
            EditorCommand::Undo => {
                let delta = self
                    .undo_stack
                    .pop()
                    .ok_or("EditorNothingToUndo: the undo stack is empty")?;
                if let Err(e) = self.apply_inverse(&delta) {
                    self.undo_stack.push(delta);
                    return Err(e);
                }
                self.redo_stack.push(delta);
            }
            EditorCommand::Redo => {
                let delta = self
                    .redo_stack
                    .pop()
                    .ok_or("EditorNothingToRedo: the redo stack is empty")?;
                if let Err(e) = self.apply_forward(&delta) {
                    self.redo_stack.push(delta);
                    return Err(e);
                }
                self.undo_stack.push(delta);
            }
            _ => {
                let delta = self.apply(cmd)?;
                self.undo_stack.push(delta);
                if self.undo_stack.len() > MAX_UNDO {
                    self.undo_stack.remove(0);
                }
                self.redo_stack.clear();
            }
        }
        let hash = self.doc.hash();
        self.op_log.push(format!("{} {}", cmd.name(), hash));
        Ok(hash)
    }

    /// Serialise the full state (document + delta stacks +
    /// op-log).
    pub fn save_state(&self) -> String {
        serde_json::to_string(self).expect("editor state serialises")
    }
    /// Resume from a state file written by any process. The
    /// document digest cache is rebuilt from content on load.
    pub fn load_state(text: &str) -> Result<Editor, String> {
        let mut ed: Editor =
            serde_json::from_str(text).map_err(|e| format!("EditorStateParse: {e}"))?;
        ed.doc.refresh_digest();
        Ok(ed)
    }
}

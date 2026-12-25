//! The editor core: document, named commands, undo/redo,
//! op-log, persistent state (cross-process continuity).

use std::collections::BTreeMap;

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

/// Bounded undo depth (Tiger Style: bounded work).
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
        EditorDoc {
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
        }
    }
}

impl EditorDoc {
    pub fn canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_string(self).expect("doc serialises").into_bytes()
    }
    pub fn hash(&self) -> String {
        let mut h = Sha256::new();
        h.update(self.canonical_bytes());
        format!("{:x}", h.finalize())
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

/// The editor: document + bounded undo/redo + op-log. The whole
/// struct is the persistent state file's content.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Editor {
    pub doc: EditorDoc,
    pub undo_stack: Vec<EditorDoc>,
    pub redo_stack: Vec<EditorDoc>,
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
    fn bone_mut(&mut self, name: &str) -> Result<&mut Bone, String> {
        self.doc
            .bones
            .iter_mut()
            .find(|b| b.name == name)
            .ok_or_else(|| format!("EditorUnknownBone: bone {name:?} is not in the document"))
    }
    fn apply(&mut self, cmd: &EditorCommand) -> Result<(), String> {
        match cmd {
            EditorCommand::RigVariant { bone, parent } => {
                if self.doc.bones.iter().any(|b| &b.name == bone) {
                    return Err(format!("EditorDuplicateBone: bone {bone:?} already exists"));
                }
                if let Some(p) = parent
                    && !self.doc.bones.iter().any(|b| &b.name == p)
                {
                    return Err(format!("EditorUnknownBone: parent {p:?} is not in the document"));
                }
                self.doc.bones.push(Bone {
                    name: bone.clone(),
                    parent: parent.clone(),
                    offset_milli: [0, 0, 0],
                });
                Ok(())
            }
            EditorCommand::GizmoTransform { bone, delta_milli } => {
                let b = self.bone_mut(bone)?;
                for i in 0..3 {
                    b.offset_milli[i] += delta_milli[i];
                }
                Ok(())
            }
            EditorCommand::WeightPaint { vertex, bone, weight_milli } => {
                if !(0..=1000).contains(weight_milli) {
                    return Err(format!(
                        "EditorWeightOutOfRange: weight {weight_milli} outside 0..=1000 milli"
                    ));
                }
                if !self.doc.bones.iter().any(|b| &b.name == bone) {
                    return Err(format!("EditorUnknownBone: bone {bone:?} is not in the document"));
                }
                self.doc.weights.insert(format!("v{vertex}:{bone}"), *weight_milli);
                Ok(())
            }
            EditorCommand::CorrectiveAuthor { pose, channel, delta_milli } => {
                self.doc.correctives.push(Corrective {
                    pose: pose.clone(),
                    channel: channel.clone(),
                    delta_milli: *delta_milli,
                });
                Ok(())
            }
            EditorCommand::IkAuthor { name, target_milli } => {
                if self.doc.ik.iter().any(|c| &c.name == name) {
                    return Err(format!("EditorDuplicateIk: constraint {name:?} already exists"));
                }
                self.doc.ik.push(IkAuth { name: name.clone(), target_milli: *target_milli });
                Ok(())
            }
            EditorCommand::BlendRetime { track, start_us } => {
                let t = self.doc.blend.tracks.get_mut(*track).ok_or_else(|| {
                    format!("EditorUnknownTrack: track index {track} out of range")
                })?;
                if *start_us < 0 || *start_us > self.doc.blend.duration_us {
                    return Err(format!(
                        "EditorRetimeOutOfRange: start {start_us} outside the blend duration"
                    ));
                }
                t.start_us = *start_us;
                self.doc.blend.validate().map_err(|r| r.to_string())?;
                Ok(())
            }
            EditorCommand::Undo | EditorCommand::Redo => {
                Err("EditorInternal: undo/redo route through execute".to_string())
            }
        }
    }

    /// Execute one named command on the stack. Returns the
    /// resulting document hash. Refusals are by name and leave
    /// the document and op-log untouched.
    pub fn execute(&mut self, cmd: &EditorCommand) -> Result<String, String> {
        match cmd {
            EditorCommand::Undo => {
                let prev = self
                    .undo_stack
                    .pop()
                    .ok_or("EditorNothingToUndo: the undo stack is empty")?;
                let cur = std::mem::replace(&mut self.doc, prev);
                self.redo_stack.push(cur);
            }
            EditorCommand::Redo => {
                let next = self
                    .redo_stack
                    .pop()
                    .ok_or("EditorNothingToRedo: the redo stack is empty")?;
                let cur = std::mem::replace(&mut self.doc, next);
                self.undo_stack.push(cur);
            }
            _ => {
                let before = self.doc.clone();
                self.apply(cmd)?;
                self.undo_stack.push(before);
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

    /// Serialise the full state (document + stacks + op-log).
    pub fn save_state(&self) -> String {
        serde_json::to_string(self).expect("editor state serialises")
    }
    /// Resume from a state file written by any process.
    pub fn load_state(text: &str) -> Result<Editor, String> {
        serde_json::from_str(text).map_err(|e| format!("EditorStateParse: {e}"))
    }
}

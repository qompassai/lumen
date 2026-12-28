//! Animation: the anim state machine (spec §3), pose
//! sampling over the clip bank, and CPU skinning of GLB
//! models into posed world-space [`DrawItem`]s.
//!
//! A machine's pose is a pure function of (anim document,
//! clips, state, state tick): transitions evaluate once per
//! tick in document order, first match wins; a transition
//! crossfades from the pose sampled on the previous tick over
//! `blend_ticks`. Bones a clip does not name hold the
//! skeleton's rest pose.

use std::collections::BTreeMap;
use std::ops::{Add, Mul, Sub};
use std::rc::Rc;

use crate::clip::ClipBank;
use crate::glb::{Primitive, Scene};
use crate::limits::MAX_NODE_DEPTH;
use crate::math::{Aabb, Mat4, Quat, Vec3};
use crate::spec::{AnimCond, AnimDoc, FlagVal};
use crate::{Game3dResult, err};

/// A full local transform for one node or joint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trs {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Trs {
    pub fn from_node(n: &crate::glb::Node) -> Trs {
        Trs {
            translation: n.translation,
            rotation: n.rotation,
            scale: n.scale,
        }
    }

    pub fn to_mat4(self) -> Mat4 {
        Mat4::from_trs(self.translation, self.rotation, self.scale)
    }

    /// Blend toward `rhs` by `u` in 0..=1 (TRS lerp, slerp).
    pub fn blend(self, rhs: Trs, u: f64) -> Trs {
        Trs {
            translation: self
                .translation
                .add(rhs.translation.sub(self.translation).scale(u)),
            rotation: self.rotation.slerp(rhs.rotation, u),
            scale: self.scale.add(rhs.scale.sub(self.scale).scale(u)),
        }
    }
}

/// One posed, world-space primitive ready for any renderer.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawItem {
    pub positions: Vec<Vec3>,
    pub indices: Vec<u32>,
    pub color: [f64; 4],
    /// Toon finish binding from the item's material (E4);
    /// `None` renders on the legacy continuous path.
    pub toon: Option<crate::spec::ToonFinish>,
}

/// A model's skin, addressed by bone name.
#[derive(Debug, Clone)]
pub struct Skeleton {
    /// GLB node index per joint slot, in skin order.
    pub joints: Vec<usize>,
    /// Bone name per joint slot (empty when the node is
    /// unnamed; an unnamed bone is never clip-addressed and
    /// always holds its rest pose).
    pub names: Vec<String>,
    /// Rest local TRS per joint slot.
    pub rest: Vec<Trs>,
}

impl Skeleton {
    pub fn of(glb: &Scene, skin: usize) -> Game3dResult<Skeleton> {
        let sk = glb.skins.get(skin).ok_or_else(|| {
            crate::Game3dError::new("LG3-404", format!("skin index {skin} out of range"))
        })?;
        let mut joints = Vec::with_capacity(sk.joints.len());
        let mut names = Vec::with_capacity(sk.joints.len());
        let mut rest = Vec::with_capacity(sk.joints.len());
        for &node in &sk.joints {
            joints.push(node);
            names.push(glb.nodes[node].name.clone().unwrap_or_default());
            rest.push(Trs::from_node(&glb.nodes[node]));
        }
        Ok(Skeleton {
            joints,
            names,
            rest,
        })
    }

    /// The rest pose, one TRS per joint slot.
    pub fn rest_pose(&self) -> Vec<Trs> {
        self.rest.clone()
    }
}

/// One actor's animation state machine.
pub struct AnimMachine {
    doc: Rc<AnimDoc>,
    conds: Vec<AnimCond>,
    pub state: String,
    pub state_tick: u64,
    blend_from: Option<Vec<Trs>>,
    blend_elapsed: u64,
    /// The pose sampled on the most recent advance (rest pose
    /// before the first).
    pub pose: Vec<Trs>,
}

impl AnimMachine {
    pub fn new(doc: Rc<AnimDoc>, skeleton: &Skeleton) -> Game3dResult<AnimMachine> {
        let mut conds = Vec::with_capacity(doc.transitions.len());
        for transition in &doc.transitions {
            conds.push(crate::spec::parse_anim_cond(&transition.on)?);
        }
        Ok(AnimMachine {
            state: doc.initial.clone(),
            doc,
            conds,
            state_tick: 0,
            blend_from: None,
            blend_elapsed: 0,
            pose: skeleton.rest_pose(),
        })
    }

    pub fn doc(&self) -> &AnimDoc {
        &self.doc
    }

    /// Direct state set (staging `play`, profile entry):
    /// restarts the state and crossfades from the current
    /// pose, exactly like a transition into it.
    pub fn set_state(&mut self, name: &str) {
        if self.doc.blend_ticks > 0 {
            self.blend_from = Some(self.pose.clone());
        }
        self.blend_elapsed = 0;
        self.state = name.to_string();
        self.state_tick = 0;
    }

    /// Restore from a savestate: named state at a named tick,
    /// no crossfade in flight, pose back to rest until the
    /// next advance samples it.
    pub fn restore(&mut self, state: &str, tick: u64, skeleton: &Skeleton) {
        self.state = state.to_string();
        self.state_tick = tick;
        self.blend_from = None;
        self.blend_elapsed = 0;
        self.pose = skeleton.rest_pose();
    }

    /// Seconds the current state plays before it ends, or
    /// `None` for a looping state (which never ends).
    fn duration_sec(&self, bank: &ClipBank, state: &str) -> Game3dResult<Option<f64>> {
        let def = self.doc.state(state).ok_or_else(|| {
            crate::Game3dError::new("LG3-405", format!("anim state `{state}` does not exist"))
        })?;
        if def.is_loop {
            return Ok(None);
        }
        if let Some(clip_id) = &def.clip {
            let span = bank.span_frames(clip_id)?;
            let fps = bank.fps(clip_id)?;
            return Ok(Some(span / fps));
        }
        let chain_name = def
            .segments
            .as_deref()
            .expect("validated: clip xor segments");
        let chain = &self.doc.segments[chain_name];
        let mut total = 0.0;
        for segment in chain {
            total += (segment.to - segment.from) as f64 / bank.fps(&segment.clip)?;
        }
        Ok(Some(total))
    }

    /// Whether the current state has finished (the `end`
    /// condition). A pure function of (state, state tick).
    pub fn ended(&self, bank: &ClipBank) -> Game3dResult<bool> {
        match self.duration_sec(bank, &self.state)? {
            None => Ok(false),
            Some(duration) => Ok(self.state_tick as f64 / 60.0 >= duration),
        }
    }

    /// Spec §6 step 4 for one actor: evaluate transitions
    /// (document order, first match), advance the state tick,
    /// sample the pose, apply any crossfade in flight.
    pub fn advance(
        &mut self,
        bank: &ClipBank,
        skeleton: &Skeleton,
        triggers: &[String],
        speed: f64,
        flags: &BTreeMap<String, FlagVal>,
    ) -> Game3dResult<()> {
        let ended = self.ended(bank)?;
        for (i, transition) in self.doc.transitions.iter().enumerate() {
            let from_ok = transition.from == self.state
                || (transition.from == "*" && transition.to != self.state);
            if !from_ok {
                continue;
            }
            let cond_ok = match &self.conds[i] {
                AnimCond::Trigger(name) => triggers.iter().any(|t| t == name),
                AnimCond::End => ended,
                AnimCond::SpeedGt(v) => speed > *v,
                AnimCond::SpeedLe(v) => speed <= *v,
                AnimCond::Flag(name) => flags.get(name).map(|f| f.is_set()).unwrap_or(false),
                AnimCond::NoFlag(name) => !flags.get(name).map(|f| f.is_set()).unwrap_or(false),
            };
            if cond_ok {
                let to = transition.to.clone();
                self.set_state(&to);
                break;
            }
        }
        self.state_tick += 1;
        let elapsed = self.state_tick as f64 / 60.0;
        let mut pose = self.sample_state(bank, skeleton, &self.state.clone(), elapsed)?;
        if let Some(from) = &self.blend_from {
            self.blend_elapsed += 1;
            let u = self.blend_elapsed as f64 / self.doc.blend_ticks.max(1) as f64;
            if u >= 1.0 {
                self.blend_from = None;
            } else {
                pose = from
                    .iter()
                    .zip(pose.iter())
                    .map(|(a, b)| a.blend(*b, u))
                    .collect();
            }
        }
        self.pose = pose;
        Ok(())
    }

    fn sample_state(
        &self,
        bank: &ClipBank,
        skeleton: &Skeleton,
        state: &str,
        elapsed_sec: f64,
    ) -> Game3dResult<Vec<Trs>> {
        let def = self.doc.state(state).ok_or_else(|| {
            crate::Game3dError::new("LG3-405", format!("anim state `{state}` does not exist"))
        })?;
        // Resolve the state to (clip id, frame) once; every
        // bone samples the same frame.
        let (clip_id, frame) = if let Some(clip_id) = &def.clip {
            let fps = bank.fps(clip_id)?;
            let start = bank.start_frame(clip_id)?;
            let span = bank.span_frames(clip_id)?;
            let pos = elapsed_sec * fps;
            let local = if def.is_loop && span > 0.0 {
                pos % span
            } else {
                pos.min(span)
            };
            (clip_id.clone(), start + local)
        } else {
            let chain_name = def
                .segments
                .as_deref()
                .expect("validated: clip xor segments");
            let chain = &self.doc.segments[chain_name];
            let mut spans = Vec::with_capacity(chain.len());
            let mut total = 0.0;
            for segment in chain {
                let dur = (segment.to - segment.from) as f64 / bank.fps(&segment.clip)?;
                spans.push(dur);
                total += dur;
            }
            let mut pos = elapsed_sec;
            if def.is_loop && total > 0.0 {
                pos %= total;
            }
            let mut chosen = chain.len() - 1;
            let mut local = spans[chosen];
            let mut acc = 0.0;
            for (i, dur) in spans.iter().enumerate() {
                if pos < acc + *dur || i == chain.len() - 1 {
                    chosen = i;
                    local = pos - acc;
                    break;
                }
                acc += *dur;
            }
            let segment = &chain[chosen];
            let fps = bank.fps(&segment.clip)?;
            let frame = segment.from as f64 + (local * fps).min((segment.to - segment.from) as f64);
            (segment.clip.clone(), frame)
        };
        let mut pose = skeleton.rest.clone();
        for (slot, name) in skeleton.names.iter().enumerate() {
            if name.is_empty() {
                continue;
            }
            let sampled = bank.sample(&clip_id, name, frame)?;
            if let Some(t) = sampled.t {
                pose[slot].translation = t;
            }
            if let Some(r) = sampled.r {
                pose[slot].rotation = r;
            }
            if let Some(s) = sampled.s {
                pose[slot].scale = s;
            }
        }
        Ok(pose)
    }
}

// ---------- pose evaluation over a GLB model ----------

/// Per-node local transforms at rest (the GLB defaults).
pub fn rest_locals(glb: &Scene) -> Vec<Trs> {
    glb.nodes.iter().map(Trs::from_node).collect()
}

/// Node world matrices for the given per-node locals.
pub fn world_matrices(glb: &Scene, locals: &[Trs]) -> Game3dResult<Vec<Mat4>> {
    fn walk(
        glb: &Scene,
        locals: &[Trs],
        out: &mut Vec<Option<Mat4>>,
        node: usize,
        parent: Mat4,
        depth: usize,
    ) -> Game3dResult<()> {
        if depth > MAX_NODE_DEPTH {
            return err("LG3-013", "node hierarchy exceeds the depth limit (cycle?)");
        }
        if out[node].is_some() {
            return err("LG3-013", "node reached twice (hierarchy is not a tree)");
        }
        let world = parent.mul(locals[node].to_mat4());
        out[node] = Some(world);
        for &c in &glb.nodes[node].children {
            walk(glb, locals, out, c, world, depth + 1)?;
        }
        Ok(())
    }
    let mut out: Vec<Option<Mat4>> = vec![None; glb.nodes.len()];
    for &r in &glb.roots {
        walk(glb, locals, &mut out, r, Mat4::IDENTITY, 0)?;
    }
    Ok(out
        .into_iter()
        .enumerate()
        .map(|(i, m)| m.unwrap_or_else(|| locals[i].to_mat4()))
        .collect())
}

/// Pose a whole model: skinning where a node carries a skin,
/// rigid transform otherwise. Returns world-space primitives
/// in node order.
pub fn pose_model(glb: &Scene, locals: &[Trs]) -> Game3dResult<Vec<DrawItem>> {
    let worlds = world_matrices(glb, locals)?;
    let mut skin_mats: Vec<Vec<Mat4>> = Vec::with_capacity(glb.skins.len());
    for skin in &glb.skins {
        let mut v = Vec::with_capacity(skin.joints.len());
        for (k, &joint) in skin.joints.iter().enumerate() {
            v.push(worlds[joint].mul(skin.inverse_bind[k]));
        }
        skin_mats.push(v);
    }
    let mut items = Vec::new();
    for (ni, node) in glb.nodes.iter().enumerate() {
        let Some(mi) = node.mesh else { continue };
        for prim in &glb.meshes[mi].primitives {
            items.push(pose_primitive(
                prim,
                worlds[ni],
                node.skin.map(|si| &skin_mats[si]),
            ));
        }
    }
    Ok(items)
}

/// The draw items of one mesh of a model under a world
/// transform (the `mesh` geometry path: rigid, unskinned).
pub fn mesh_items(glb: &Scene, mesh: usize, world: Mat4) -> Game3dResult<Vec<DrawItem>> {
    let m = glb.meshes.get(mesh).ok_or_else(|| {
        crate::Game3dError::new("LG3-404", format!("mesh index {mesh} out of range"))
    })?;
    Ok(m.primitives
        .iter()
        .map(|prim| pose_primitive(prim, world, None))
        .collect())
}

/// The local AABB of one mesh's vertices (all primitives).
pub fn mesh_aabb(glb: &Scene, mesh: usize) -> Game3dResult<Aabb> {
    let m = glb.meshes.get(mesh).ok_or_else(|| {
        crate::Game3dError::new("LG3-404", format!("mesh index {mesh} out of range"))
    })?;
    let mut points = Vec::new();
    for prim in &m.primitives {
        points.extend_from_slice(&prim.positions);
    }
    if points.is_empty() {
        return err("LG3-014", "mesh carries no vertices");
    }
    Ok(Aabb::from_points(&points))
}

fn pose_primitive(prim: &Primitive, world: Mat4, skin_mats: Option<&Vec<Mat4>>) -> DrawItem {
    let positions = match (skin_mats, &prim.joints, &prim.weights) {
        (Some(mats), Some(joints), Some(weights)) => {
            let mut out = Vec::with_capacity(prim.positions.len());
            for (vi, &p) in prim.positions.iter().enumerate() {
                let mut acc = Vec3::ZERO;
                for k in 0..4 {
                    let w = weights[vi][k];
                    if w == 0.0 {
                        continue;
                    }
                    let m = mats[joints[vi][k] as usize];
                    acc = acc.add(m.transform_point(p).scale(w));
                }
                out.push(acc);
            }
            out
        }
        _ => prim
            .positions
            .iter()
            .map(|&p| world.transform_point(p))
            .collect(),
    };
    DrawItem {
        positions,
        indices: prim.indices.clone(),
        color: prim.color,
        toon: None,
    }
}

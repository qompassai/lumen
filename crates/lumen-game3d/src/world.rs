//! The simulation: [`Sim::step`] implements spec §6 in its
//! exact order — input, profiles, staging, animation,
//! movement + collision, overlaps, camera, hash. The sim is
//! a pure function of (documents, assets, input log): f64
//! math, document-order entity iteration, sorted-key tables.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Add, Mul, Sub};
use std::rc::Rc;

use crate::anim::{AnimMachine, DrawItem, Skeleton};
use crate::camera::{CameraMode, CameraState, LOOK_RATE, PITCH_LIMIT};
use crate::clip::ClipBank;
use crate::collision::{WorldShape, overlaps, sweep_axis};
use crate::glb::{self, Scene as GlbScene};
use crate::math::{Aabb, Mat4, Quat, Vec3};
use crate::spec::{
    AnimDoc, CameraCfg, ColliderMode, Component, FlagVal, Geometry, PieceCollider, ProfileCond,
    ProfileDoc, SceneDoc, Shape, StagingDoc, Transform, parse_anim, parse_profile, parse_scene,
    parse_staging,
};
use crate::staging::{Effect, RunningStaging};
use crate::{Game3dResult, err};

/// The simulation tick: 1/60 s (spec §1).
pub const DT: f64 = 1.0 / 60.0;

/// Host-supplied asset resolution: models and clip documents
/// are fetched by their document-relative path.
pub trait Assets {
    fn bytes(&self, path: &str) -> Game3dResult<Vec<u8>>;
}

/// One tick of player input (spec §6 step 1). `mv` is the
/// ground-plane axes pair (x, z), each in −1..=1 by host
/// contract; `look` is the camera orbit pair.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Input {
    pub mv: [f64; 2],
    pub look: [f64; 2],
    pub jump: bool,
    pub dash: bool,
    pub attack: bool,
    pub interact: bool,
}

/// One event of a tick, in contract order (spec §6).
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Hit {
        tick: u64,
        source: String,
        target: String,
        damage: i64,
    },
    TriggerEnter {
        trigger: String,
        entity: String,
    },
    TriggerExit {
        trigger: String,
        entity: String,
    },
    /// A staging `event` step's named event.
    Named(String),
}

pub(crate) struct ColliderRt {
    pub shape: Shape,
    pub mode: ColliderMode,
    pub active: bool,
    pub damage: i64,
    /// Hurtbox entity indices already hit by this activation.
    pub spent: BTreeSet<usize>,
}

pub(crate) struct ActorRt {
    pub glb: Rc<GlbScene>,
    pub skeleton: Skeleton,
    pub machine: AnimMachine,
    pub bank: Rc<ClipBank>,
    /// The anim state the staging-binding scan last saw;
    /// entering a state with a bound staging starts it.
    pub last_anim_state: String,
}

pub(crate) struct ProfileRt {
    pub doc: Rc<ProfileDoc>,
    pub conds: Vec<ProfileCond>,
    pub state: String,
    pub state_tick: u64,
    pub hp: i64,
    pub hit_taken: bool,
}

pub(crate) struct EntityRt {
    pub id: String,
    pub parent: Option<usize>,
    pub local: Transform,
    pub vel: Vec3,
    pub desired: Vec3,
    pub grounded: bool,
    pub speed: f64,
    pub facing: Option<f64>,
    pub active: bool,
    pub alive: bool,
    pub dash_left: u64,
    pub dash_dir: Vec3,
    pub is_player: bool,
    pub has_save_point: bool,
    pub colliders: Vec<ColliderRt>,
    pub actor: Option<ActorRt>,
    pub profile: Option<ProfileRt>,
    /// Mesh component draw source: (model, mesh index).
    pub mesh: Option<(Rc<GlbScene>, usize)>,
    /// Box-geometry mesh component size.
    pub mesh_box: Option<[f64; 3]>,
    pub mesh_albedo: [f64; 3],
    pub mesh_toon: Option<crate::spec::ToonFinish>,
    pub pending_triggers: Vec<String>,
}

pub(crate) struct PieceRt {
    pub aabb: Option<Aabb>,
    pub items: Vec<DrawItem>,
}

/// A loaded scene and its full simulation state.
pub struct Sim {
    pub(crate) scene: Rc<SceneDoc>,
    pub(crate) entities: Vec<EntityRt>,
    pub(crate) pieces: Vec<PieceRt>,
    pub(crate) flags: BTreeMap<String, FlagVal>,
    pub(crate) tick: u64,
    pub(crate) player: usize,
    pub(crate) camera: CameraState,
    pub(crate) stagings: Vec<RunningStaging>,
    /// Frozen ticks remaining under a `hitstop` freeze
    /// (spec §10); while > 0 at a tick's start, that
    /// tick's staging and animation phases do not run.
    pub(crate) hitstop_left: u32,
    pub(crate) staging_docs: BTreeMap<String, Rc<StagingDoc>>,
    pub(crate) trigger_pairs: BTreeSet<(usize, usize)>,
    pub(crate) world_mats: Vec<Mat4>,
    attack_trigger: bool,
    /// Whether the player stood in a save point's trigger at
    /// the last overlap pass (saving is armed there, §2).
    pub save_armed: bool,
}

type ModelCache = BTreeMap<String, Rc<GlbScene>>;

fn load_model(
    path: &str,
    assets: &dyn Assets,
    models: &mut ModelCache,
) -> Game3dResult<Rc<GlbScene>> {
    if let Some(m) = models.get(path) {
        return Ok(m.clone());
    }
    let bytes = assets.bytes(path)?;
    let loaded = Rc::new(glb::load_glb(&bytes)?);
    models.insert(path.to_string(), loaded.clone());
    Ok(loaded)
}

fn resolve_mesh(
    src: &str,
    assets: &dyn Assets,
    models: &mut ModelCache,
) -> Game3dResult<(Rc<GlbScene>, usize)> {
    let (path, name) = src
        .split_once('#')
        .expect("mesh refs are shape-checked at parse");
    let model = load_model(path, assets, models)?;
    let idx = model
        .meshes
        .iter()
        .position(|m| m.name.as_deref() == Some(name))
        .ok_or_else(|| {
            crate::Game3dError::new("LG3-404", format!("mesh `{name}` not found in `{path}`"))
        })?;
    Ok((model, idx))
}

/// The 24 corners of a centred box, as triangle positions
/// with a matching index list (the box geometry path).
fn box_geometry(size: [f64; 3]) -> (Vec<Vec3>, Vec<u32>) {
    let (hx, hy, hz) = (size[0] / 2.0, size[1] / 2.0, size[2] / 2.0);
    // Faces: +x, -x, +y, -y, +z, -z; 4 corners each.
    let faces: [[Vec3; 4]; 6] = [
        [
            Vec3::new(hx, -hy, -hz),
            Vec3::new(hx, hy, -hz),
            Vec3::new(hx, hy, hz),
            Vec3::new(hx, -hy, hz),
        ],
        [
            Vec3::new(-hx, -hy, hz),
            Vec3::new(-hx, hy, hz),
            Vec3::new(-hx, hy, -hz),
            Vec3::new(-hx, -hy, -hz),
        ],
        [
            Vec3::new(-hx, hy, -hz),
            Vec3::new(-hx, hy, hz),
            Vec3::new(hx, hy, hz),
            Vec3::new(hx, hy, -hz),
        ],
        [
            Vec3::new(-hx, -hy, hz),
            Vec3::new(-hx, -hy, -hz),
            Vec3::new(hx, -hy, -hz),
            Vec3::new(hx, -hy, hz),
        ],
        [
            Vec3::new(-hx, -hy, hz),
            Vec3::new(hx, -hy, hz),
            Vec3::new(hx, hy, hz),
            Vec3::new(-hx, hy, hz),
        ],
        [
            Vec3::new(hx, -hy, -hz),
            Vec3::new(-hx, -hy, -hz),
            Vec3::new(-hx, hy, -hz),
            Vec3::new(hx, hy, -hz),
        ],
    ];
    let mut positions = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for face in faces {
        let base = positions.len() as u32;
        positions.extend_from_slice(&face);
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (positions, indices)
}

fn geometry_items(
    geometry: &Geometry,
    albedo: &[f64; 3],
    toon: Option<crate::spec::ToonFinish>,
    world: Mat4,
    assets: &dyn Assets,
    models: &mut ModelCache,
) -> Game3dResult<Vec<DrawItem>> {
    match geometry {
        Geometry::Box(size) => {
            let (positions, indices) = box_geometry(*size);
            Ok(vec![DrawItem {
                positions: positions
                    .iter()
                    .map(|&p| world.transform_point(p))
                    .collect(),
                indices,
                color: [albedo[0], albedo[1], albedo[2], 1.0],
                toon,
            }])
        }
        Geometry::Mesh(src) => {
            let (model, idx) = resolve_mesh(src, assets, models)?;
            crate::anim::mesh_items(&model, idx, world)
        }
    }
}

fn geometry_aabb(
    geometry: &Geometry,
    world: Mat4,
    assets: &dyn Assets,
    models: &mut ModelCache,
) -> Game3dResult<Aabb> {
    match geometry {
        Geometry::Box(size) => Ok(Aabb::new(
            Vec3::new(-size[0] / 2.0, -size[1] / 2.0, -size[2] / 2.0),
            Vec3::new(size[0] / 2.0, size[1] / 2.0, size[2] / 2.0),
        )
        .transformed(world)),
        Geometry::Mesh(src) => {
            let (model, idx) = resolve_mesh(src, assets, models)?;
            Ok(crate::anim::mesh_aabb(&model, idx)?.transformed(world))
        }
    }
}

impl Sim {
    /// Load a scene with its anim / staging / profile
    /// documents (JSON texts) and the assets they reference.
    /// All cross-document references resolve here, by name.
    pub fn load(
        scene_text: &str,
        anim_texts: &[&str],
        staging_texts: &[&str],
        profile_texts: &[&str],
        assets: &dyn Assets,
    ) -> Game3dResult<Sim> {
        let scene = Rc::new(parse_scene(scene_text)?);
        let mut anim_docs: BTreeMap<String, Rc<AnimDoc>> = BTreeMap::new();
        for text in anim_texts {
            let doc = parse_anim(text)?;
            anim_docs.insert(doc.id.clone(), Rc::new(doc));
        }
        let mut staging_docs: BTreeMap<String, Rc<StagingDoc>> = BTreeMap::new();
        for text in staging_texts {
            let doc = parse_staging(text)?;
            staging_docs.insert(doc.id.clone(), Rc::new(doc));
        }
        let mut profile_docs: BTreeMap<String, Rc<ProfileDoc>> = BTreeMap::new();
        for text in profile_texts {
            let doc = parse_profile(text)?;
            profile_docs.insert(doc.id.clone(), Rc::new(doc));
        }
        // Clip banks, one per anim document.
        let mut banks: BTreeMap<String, Rc<ClipBank>> = BTreeMap::new();
        for (id, doc) in &anim_docs {
            banks.insert(id.clone(), Rc::new(ClipBank::load(doc, assets)?));
        }
        let mut models: ModelCache = BTreeMap::new();

        // Pieces: static geometry, precomputed once.
        let mut pieces = Vec::with_capacity(scene.pieces.len());
        for piece in &scene.pieces {
            let world = piece.transform.to_mat4();
            let items = geometry_items(
                &piece.geometry,
                &piece.material.albedo,
                piece.material.toon,
                world,
                assets,
                &mut models,
            )?;
            let aabb = match piece.collider {
                PieceCollider::Box => {
                    Some(geometry_aabb(&piece.geometry, world, assets, &mut models)?)
                }
                PieceCollider::None => None,
            };
            pieces.push(PieceRt { aabb, items });
        }

        // Entities.
        let mut entities: Vec<EntityRt> = Vec::with_capacity(scene.entities.len());
        let mut player = usize::MAX;
        for (idx, entity) in scene.entities.iter().enumerate() {
            let parent = entity
                .parent
                .as_ref()
                .map(|p| {
                    scene.entity_index(p).ok_or_else(|| {
                        crate::Game3dError::new("LG3-305", format!("missing parent `{p}`"))
                    })
                })
                .transpose()?;
            let mut rt = EntityRt {
                id: entity.id.clone(),
                parent,
                local: entity.transform,
                vel: Vec3::ZERO,
                desired: Vec3::ZERO,
                grounded: false,
                speed: 0.0,
                facing: None,
                active: true,
                alive: true,
                dash_left: 0,
                dash_dir: Vec3::ZERO,
                is_player: false,
                has_save_point: false,
                colliders: Vec::new(),
                actor: None,
                profile: None,
                mesh: None,
                mesh_box: None,
                mesh_albedo: [1.0, 1.0, 1.0],
                mesh_toon: None,
                pending_triggers: Vec::new(),
            };
            for component in &entity.components {
                match component {
                    Component::Player => {
                        rt.is_player = true;
                        player = idx;
                    }
                    Component::SavePoint => rt.has_save_point = true,
                    Component::Collider { shape, mode } => rt.colliders.push(ColliderRt {
                        shape: *shape,
                        mode: *mode,
                        active: *mode != ColliderMode::Hitbox,
                        damage: 10,
                        spent: BTreeSet::new(),
                    }),
                    Component::SkinnedActor { model, anim } => {
                        let model_rc = load_model(model, assets, &mut models)?;
                        if model_rc.skins.is_empty() {
                            return err(
                                "LG3-404",
                                format!("model `{model}` carries no skin for a skinned_actor"),
                            );
                        }
                        let doc = anim_docs.get(anim).ok_or_else(|| {
                            crate::Game3dError::new(
                                "LG3-305",
                                format!("skinned_actor names missing anim document `{anim}`"),
                            )
                        })?;
                        let skeleton = Skeleton::of(&model_rc, 0)?;
                        let machine = AnimMachine::new(doc.clone(), &skeleton)?;
                        let last_anim_state = machine.state.clone();
                        rt.actor = Some(ActorRt {
                            glb: model_rc,
                            skeleton,
                            machine,
                            bank: banks[anim].clone(),
                            last_anim_state,
                        });
                    }
                    Component::Mesh { geometry, material } => {
                        rt.mesh_albedo = material.albedo;
                        rt.mesh_toon = material.toon;
                        match geometry {
                            Geometry::Box(size) => rt.mesh_box = Some(*size),
                            Geometry::Mesh(src) => {
                                let (m, mi) = resolve_mesh(src, assets, &mut models)?;
                                rt.mesh = Some((m, mi));
                            }
                        }
                    }
                    Component::Behaviour { profile } => {
                        let doc = profile_docs.get(profile).ok_or_else(|| {
                            crate::Game3dError::new(
                                "LG3-305",
                                format!("behaviour names missing profile document `{profile}`"),
                            )
                        })?;
                        let mut conds = Vec::with_capacity(doc.transitions.len());
                        for t in &doc.transitions {
                            conds.push(crate::spec::parse_profile_cond(&t.on)?);
                        }
                        rt.profile = Some(ProfileRt {
                            state: doc.initial.clone(),
                            doc: doc.clone(),
                            conds,
                            state_tick: 0,
                            hp: doc.hp,
                            hit_taken: false,
                        });
                    }
                }
            }
            entities.push(rt);
        }
        // Profile initial anim, applied once at load so an
        // actor's first pose matches its profile (stagings
        // start on transitions, not at load).
        for rt in &mut entities {
            let initial_anim = rt
                .profile
                .as_ref()
                .and_then(|p| p.doc.state(&p.state))
                .and_then(|s| s.anim.clone());
            if let (Some(anim_name), Some(actor)) = (initial_anim, rt.actor.as_mut()) {
                actor.machine.set_state(&anim_name);
            }
        }
        // Cross-checks that need every entity built.
        for doc in anim_docs.values() {
            for state in &doc.states {
                if let Some(staging_id) = &state.staging
                    && !staging_docs.contains_key(staging_id)
                {
                    return err(
                        "LG3-305",
                        format!("anim state names missing staging `{staging_id}`"),
                    );
                }
            }
        }
        for rt in &entities {
            if let Some(profile) = &rt.profile {
                for state in &profile.doc.states {
                    if let Some(staging_id) = &state.staging
                        && !staging_docs.contains_key(staging_id)
                    {
                        return err(
                            "LG3-305",
                            format!("profile state names missing staging `{staging_id}`"),
                        );
                    }
                    if let Some(movement) = &state.movement
                        && movement.toward != "target"
                        && scene.entity_index(&movement.toward).is_none()
                    {
                        return err(
                            "LG3-305",
                            format!("profile move names missing entity `{}`", movement.toward),
                        );
                    }
                    if let (Some(anim_name), Some(actor)) = (&state.anim, &rt.actor)
                        && actor.machine.doc().state(anim_name).is_none()
                    {
                        return err(
                            "LG3-305",
                            format!(
                                "profile state names anim state `{anim_name}` the actor does not have"
                            ),
                        );
                    }
                }
            }
        }
        for doc in staging_docs.values() {
            for step in &doc.steps {
                match step.verb.as_str() {
                    "hitbox_on" | "hitbox_off" => {
                        let collider_id = step.collider.as_deref().unwrap_or_default();
                        let idx = scene.entity_index(collider_id).ok_or_else(|| {
                            crate::Game3dError::new(
                                "LG3-305",
                                format!("staging names missing hitbox entity `{collider_id}`"),
                            )
                        })?;
                        if !entities[idx]
                            .colliders
                            .iter()
                            .any(|c| c.mode == ColliderMode::Hitbox)
                        {
                            return err(
                                "LG3-307",
                                format!("entity `{collider_id}` carries no hitbox collider"),
                            );
                        }
                    }
                    "spawn" | "despawn" | "play" => {
                        let target = step.target.as_deref().unwrap_or("self");
                        if target != "self" && scene.entity_index(target).is_none() {
                            return err(
                                "LG3-305",
                                format!("staging step names missing entity `{target}`"),
                            );
                        }
                    }
                    "camera" => {
                        if let Some(keys) = &step.keys {
                            for key in keys {
                                if let crate::spec::LookTarget::Entity(id) = &key.look_at
                                    && id != "self"
                                    && scene.entity_index(id).is_none()
                                {
                                    return err(
                                        "LG3-305",
                                        format!("camera key names missing entity `{id}`"),
                                    );
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        let target_pos = match &scene.camera {
            CameraCfg::Follow { target, .. } => scene
                .entity_index(target)
                .map(|i| entities[i].local.t)
                .map(|t| Vec3::new(t[0], t[1], t[2]))
                .unwrap_or(Vec3::ZERO),
            CameraCfg::Fixed { .. } => Vec3::ZERO,
        };
        let camera = CameraState::new(&scene.camera, target_pos);
        let mut sim = Sim {
            scene,
            entities,
            pieces,
            flags: BTreeMap::new(),
            tick: 0,
            player,
            camera,
            stagings: Vec::new(),
            hitstop_left: 0,
            staging_docs,
            trigger_pairs: BTreeSet::new(),
            world_mats: Vec::new(),
            attack_trigger: false,
            save_armed: false,
        };
        sim.refresh_world();
        Ok(sim)
    }

    /// The current tick (completed ticks since load).
    pub fn tick(&self) -> u64 {
        self.tick
    }

    /// A game flag's value, if set.
    pub fn flag(&self, name: &str) -> Option<FlagVal> {
        self.flags.get(name).copied()
    }

    /// Set a game flag from the host (progression, unlocks).
    pub fn set_flag(&mut self, name: &str, value: FlagVal) {
        self.flags.insert(name.to_string(), value);
    }

    /// The world position of an entity, if it exists.
    pub fn entity_pos(&self, id: &str) -> Option<Vec3> {
        let idx = self.scene.entity_index(id)?;
        Some(self.world_mats[idx].translation())
    }

    /// An actor entity's current anim state name.
    pub fn anim_state(&self, id: &str) -> Option<&str> {
        let idx = self.scene.entity_index(id)?;
        self.entities[idx]
            .actor
            .as_ref()
            .map(|a| a.machine.state.as_str())
    }

    /// A profile entity's current profile state name.
    pub fn profile_state(&self, id: &str) -> Option<&str> {
        let idx = self.scene.entity_index(id)?;
        self.entities[idx]
            .profile
            .as_ref()
            .map(|p| p.state.as_str())
    }

    /// A profile entity's current hit points.
    pub fn hp(&self, id: &str) -> Option<i64> {
        let idx = self.scene.entity_index(id)?;
        self.entities[idx].profile.as_ref().map(|p| p.hp)
    }

    /// Whether an entity is alive.
    pub fn alive(&self, id: &str) -> Option<bool> {
        let idx = self.scene.entity_index(id)?;
        Some(self.entities[idx].alive)
    }

    /// The camera's current (position, look target, mode).
    pub fn camera(&self) -> (Vec3, Vec3, CameraMode) {
        (self.camera.pos, self.camera.look, self.camera.mode)
    }

    /// The named spawn point's transform.
    pub fn spawn_transform(&self, id: &str) -> Option<Transform> {
        self.scene
            .spawns
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.transform)
    }

    pub(crate) fn refresh_world(&mut self) {
        let mut out: Vec<Option<Mat4>> = vec![None; self.entities.len()];
        for i in 0..self.entities.len() {
            self.compute_world(i, &mut out);
        }
        self.world_mats = out
            .into_iter()
            .map(|m| m.expect("parent chains are acyclic"))
            .collect();
    }

    fn compute_world(&self, idx: usize, out: &mut Vec<Option<Mat4>>) -> Mat4 {
        if let Some(m) = out[idx] {
            return m;
        }
        let e = &self.entities[idx];
        let mut local = e.local;
        if let Some(yaw) = e.facing {
            let q = Quat::from_axis_y(yaw);
            local.r = [q.x, q.y, q.z, q.w];
        }
        let local_mat = local.to_mat4();
        let world = match e.parent {
            None => local_mat,
            Some(p) => {
                let parent_world = self.compute_world(p, out);
                parent_world.mul(local_mat)
            }
        };
        out[idx] = Some(world);
        world
    }

    /// Recompute `grounded` for every mover by a short
    /// downward probe (used after a savestate restore, where
    /// the document carries no grounded bit).
    pub(crate) fn probe_grounded(&mut self) {
        let mut statics: Vec<Aabb> = Vec::new();
        for piece in &self.pieces {
            if let Some(aabb) = piece.aabb {
                statics.push(aabb);
            }
        }
        for (idx, e) in self.entities.iter().enumerate() {
            if !e.active {
                continue;
            }
            for c in &e.colliders {
                if c.mode == ColliderMode::Static {
                    statics.push(c.shape.local_aabb().transformed(self.world_mats[idx]));
                }
            }
        }
        for idx in 0..self.entities.len() {
            if !self.entities[idx].active {
                continue;
            }
            let Some(b) = self.mover_box(idx, self.world_mats[idx]) else {
                continue;
            };
            let (_, contact) = sweep_axis(b, 1, -0.01, &statics);
            self.entities[idx].grounded = contact;
        }
    }

    fn root_of(&self, mut idx: usize) -> usize {
        while let Some(p) = self.entities[idx].parent {
            idx = p;
        }
        idx
    }

    /// Start a staging bound to an actor, replacing any
    /// staging that actor is running (spec §5).
    fn start_staging(&mut self, staging_id: &str, actor: usize) -> Game3dResult<()> {
        let doc = self.staging_docs.get(staging_id).ok_or_else(|| {
            crate::Game3dError::new(
                "LG3-305",
                format!("missing staging document `{staging_id}`"),
            )
        })?;
        self.stagings.retain(|s| s.actor != actor);
        self.stagings.push(RunningStaging::new(doc.clone(), actor));
        Ok(())
    }

    /// Advance the simulation one tick (spec §6, in order).
    pub fn step(&mut self, input: &Input) -> Game3dResult<Vec<Event>> {
        if !input
            .mv
            .iter()
            .chain(input.look.iter())
            .all(|v| v.is_finite())
        {
            return err("LG3-101", "input axes must be finite");
        }
        self.tick += 1;
        let tick = self.tick;
        let mut events: Vec<Event> = Vec::new();

        // ---- 1. input ----
        self.step_input(input);

        // ---- 2. profiles ----
        self.step_profiles()?;

        let frozen = self.hitstop_left > 0;
        if !frozen {
            // ---- 3. staging ----
            // Anim-state staging bindings (§6 step 1): an actor
            // that entered a state with a bound staging since
            // the last tick starts that staging now.
            for idx in 0..self.entities.len() {
                let entered = match &self.entities[idx].actor {
                    Some(actor) if actor.machine.state != actor.last_anim_state => actor
                        .machine
                        .doc()
                        .state(&actor.machine.state)
                        .and_then(|s| s.staging.clone()),
                    _ => None,
                };
                if let Some(actor) = self.entities[idx].actor.as_mut() {
                    actor.last_anim_state = actor.machine.state.clone();
                }
                if let Some(staging_id) = entered {
                    self.start_staging(&staging_id, idx)?;
                }
            }
            let mut effects: Vec<(usize, Effect)> = Vec::new();
            for staging in &mut self.stagings {
                let actor = staging.actor;
                for effect in staging.advance() {
                    effects.push((actor, effect));
                }
            }
            self.stagings.retain(|s| !s.finished());
            for (actor, effect) in effects {
                self.apply_effect(actor, effect, &mut events)?;
            }

            // ---- 4. animation ----
            for idx in 0..self.entities.len() {
                if !self.entities[idx].active || !self.entities[idx].alive {
                    // Dead actors hold the pose their profile's
                    // death state set; triggers drain unspent.
                    self.entities[idx].pending_triggers.clear();
                    continue;
                }
                let mut triggers = std::mem::take(&mut self.entities[idx].pending_triggers);
                if idx == self.player && self.attack_trigger {
                    triggers.push("attack".to_string());
                }
                if self.entities[idx].actor.is_none() {
                    continue;
                }
                let speed = self.entities[idx].speed;
                let bank = self.entities[idx]
                    .actor
                    .as_ref()
                    .expect("checked")
                    .bank
                    .clone();
                let skeleton = self.entities[idx]
                    .actor
                    .as_ref()
                    .expect("checked")
                    .skeleton
                    .clone();
                let actor = self.entities[idx].actor.as_mut().expect("checked");
                actor
                    .machine
                    .advance(&bank, &skeleton, &triggers, speed, &self.flags)?;
            }
            self.attack_trigger = false;
        }

        // ---- 5. movement + collision ----
        self.step_movement();

        // ---- 6. overlaps ----
        self.step_overlaps(tick, &mut events);

        // ---- 7. camera ----
        self.step_camera();

        // ---- 8. hash: exposed via state_hash() ----
        // A frozen tick spends one freeze tick here, so the
        // savestate hashed on it carries the remainder after
        // that tick (spec §10).
        if frozen {
            self.hitstop_left -= 1;
        }
        Ok(events)
    }

    fn step_input(&mut self, input: &Input) {
        // The look input orbits the follow camera.
        self.camera.yaw += input.look[0] * LOOK_RATE;
        self.camera.pitch =
            (self.camera.pitch + input.look[1] * LOOK_RATE).clamp(-PITCH_LIMIT, PITCH_LIMIT);
        let p = self.player;
        let tuning = self.scene.player;
        let e = &mut self.entities[p];
        if input.dash && e.dash_left == 0 {
            let dir = if input.mv != [0.0, 0.0] {
                Vec3::new(input.mv[0], 0.0, input.mv[1]).normalize()
            } else {
                let yaw = e.facing.unwrap_or(0.0);
                Vec3::new(-yaw.sin(), 0.0, -yaw.cos())
            };
            e.dash_dir = dir;
            e.dash_left = tuning.dash_ticks;
        }
        e.desired = if e.dash_left > 0 {
            e.dash_left -= 1;
            e.dash_dir.scale(tuning.dash_speed)
        } else {
            Vec3::new(input.mv[0], 0.0, input.mv[1]).scale(tuning.speed)
        };
        if input.jump && e.grounded {
            e.vel.y = tuning.jump_speed;
        }
        if input.attack {
            self.attack_trigger = true;
        }
        // `interact` has no v1 consumer inside the layer:
        // save points arm by standing (§2), and hosts read
        // the input record themselves. Named, not hidden.
    }

    fn step_profiles(&mut self) -> Game3dResult<()> {
        for idx in 0..self.entities.len() {
            if !self.entities[idx].active || !self.entities[idx].alive {
                continue;
            }
            if self.entities[idx].profile.is_none() {
                continue;
            }
            let (state, state_tick, hp, hit_taken) = {
                let p = self.entities[idx].profile.as_ref().expect("checked");
                (p.state.clone(), p.state_tick, p.hp, p.hit_taken)
            };
            let doc = self.entities[idx]
                .profile
                .as_ref()
                .expect("checked")
                .doc
                .clone();
            let current = doc.state(&state).expect("profile state exists");
            // The profile's target for distance conditions:
            // the current state's move target when it names
            // one, else the player (§4).
            let target_idx = match current.movement.as_ref().map(|m| m.toward.as_str()) {
                Some("target") | None => self.player,
                Some(id) => self.scene.entity_index(id).unwrap_or(self.player),
            };
            let dist = self.world_mats[idx]
                .translation()
                .sub(self.world_mats[target_idx].translation())
                .length();
            let anim_end = match &self.entities[idx].actor {
                Some(actor) => actor.machine.ended(&actor.bank)?,
                None => false,
            };
            let flags = &self.flags;
            let conds = &self.entities[idx].profile.as_ref().expect("checked").conds;
            let mut entered: Option<String> = None;
            for (i, transition) in doc.transitions.iter().enumerate() {
                let from_ok = transition.from == state || transition.from == "*";
                if !from_ok {
                    continue;
                }
                let cond_ok = match &conds[i] {
                    ProfileCond::DistLt(v) => dist < *v,
                    ProfileCond::DistGt(v) => dist > *v,
                    ProfileCond::Timer(n) => state_tick >= *n,
                    ProfileCond::AnimEnd => anim_end,
                    ProfileCond::HitTaken => hit_taken,
                    ProfileCond::HpLe(v) => hp <= *v,
                    ProfileCond::HpGt(v) => hp > *v,
                    ProfileCond::Flag(name) => flags.get(name).map(|f| f.is_set()).unwrap_or(false),
                    ProfileCond::NoFlag(name) => {
                        !flags.get(name).map(|f| f.is_set()).unwrap_or(false)
                    }
                };
                if cond_ok {
                    entered = Some(transition.to.clone());
                    break;
                }
            }
            let did_enter = entered.is_some();
            let profile = self.entities[idx].profile.as_mut().expect("checked");
            profile.hit_taken = false;
            if let Some(to) = entered {
                profile.state = to;
                profile.state_tick = 0;
            } else {
                profile.state_tick += 1;
            }
            let now = self.entities[idx]
                .profile
                .as_ref()
                .expect("checked")
                .state
                .clone();
            let now_def = doc.state(&now).expect("profile state exists").clone();
            if did_enter {
                // Entry actions: anim, then staging.
                if let Some(anim_name) = &now_def.anim
                    && let Some(actor) = self.entities[idx].actor.as_mut()
                {
                    actor.machine.set_state(anim_name);
                }
                if let Some(staging_id) = &now_def.staging {
                    let staging_id = staging_id.clone();
                    self.start_staging(&staging_id, idx)?;
                }
            }
            // Death: a profile at hp <= 0 stops living at
            // the end of its evaluation — its transitions
            // (the hp_le:0 line) have had their tick to move
            // it into its death state first.
            if self.entities[idx].profile.as_ref().expect("checked").hp <= 0 {
                self.entities[idx].alive = false;
            }
            // The current state's move directive.
            self.entities[idx].desired = match &now_def.movement {
                Some(movement) => {
                    let target = if movement.toward == "target" {
                        self.player
                    } else {
                        self.scene
                            .entity_index(&movement.toward)
                            .unwrap_or(self.player)
                    };
                    let to = self.world_mats[target]
                        .translation()
                        .sub(self.world_mats[idx].translation());
                    let flat = Vec3::new(to.x, 0.0, to.z);
                    if flat.length() > 1e-9 {
                        flat.normalize().scale(movement.speed)
                    } else {
                        Vec3::ZERO
                    }
                }
                None => Vec3::ZERO,
            };
        }
        Ok(())
    }

    fn apply_effect(
        &mut self,
        actor: usize,
        effect: Effect,
        events: &mut Vec<Event>,
    ) -> Game3dResult<()> {
        match effect {
            Effect::Play { target, state } => {
                let idx = self.resolve_target(actor, &target)?;
                if let Some(actor_rt) = self.entities[idx].actor.as_mut() {
                    if actor_rt.machine.doc().state(&state).is_none() {
                        return err(
                            "LG3-405",
                            format!("play names anim state `{state}` the target does not have"),
                        );
                    }
                    actor_rt.machine.set_state(&state);
                }
            }
            Effect::Hitbox {
                collider,
                on,
                damage,
            } => {
                let idx = self.scene.entity_index(&collider).ok_or_else(|| {
                    crate::Game3dError::new(
                        "LG3-305",
                        format!("hitbox entity `{collider}` missing"),
                    )
                })?;
                for c in &mut self.entities[idx].colliders {
                    if c.mode == ColliderMode::Hitbox {
                        c.active = on;
                        if on {
                            c.damage = damage;
                            c.spent.clear();
                        }
                    }
                }
            }
            Effect::Camera { .. } => {
                // The running staging holds its track; step 7
                // reads it from there.
            }
            Effect::Spawn { target } => {
                let idx = self.resolve_target(actor, &target)?;
                self.entities[idx].active = true;
            }
            Effect::Despawn { target } => {
                let idx = self.resolve_target(actor, &target)?;
                self.entities[idx].active = false;
            }
            Effect::Event { name } => events.push(Event::Named(name)),
            Effect::SetFlag { name } => {
                self.flags.insert(name, FlagVal::Bool(true));
            }
            Effect::ClearFlag { name } => {
                self.flags.remove(&name);
            }
            Effect::Hitstop { ticks } => {
                self.hitstop_left = self.hitstop_left.max(ticks);
            }
        }
        Ok(())
    }

    fn resolve_target(&self, actor: usize, target: &str) -> Game3dResult<usize> {
        if target == "self" {
            Ok(actor)
        } else {
            self.scene.entity_index(target).ok_or_else(|| {
                crate::Game3dError::new("LG3-305", format!("target `{target}` missing"))
            })
        }
    }

    /// The first dynamic collider's world AABB for an entity
    /// at a given world matrix.
    fn mover_box(&self, idx: usize, world: Mat4) -> Option<Aabb> {
        self.entities[idx]
            .colliders
            .iter()
            .find(|c| c.mode == ColliderMode::Dynamic)
            .map(|c| c.shape.local_aabb().transformed(world))
    }

    fn step_movement(&mut self) {
        let gravity = self.scene.world.gravity;
        // Static obstacles: piece colliders + static-mode
        // entity colliders at their current world matrices.
        let mut statics: Vec<Aabb> = Vec::new();
        for piece in &self.pieces {
            if let Some(aabb) = piece.aabb {
                statics.push(aabb);
            }
        }
        for (idx, e) in self.entities.iter().enumerate() {
            if !e.active {
                continue;
            }
            for c in &e.colliders {
                if c.mode == ColliderMode::Static {
                    statics.push(c.shape.local_aabb().transformed(self.world_mats[idx]));
                }
            }
        }
        for idx in 0..self.entities.len() {
            let is_mover = self.entities[idx].active
                && self.entities[idx].alive
                && self.entities[idx]
                    .colliders
                    .iter()
                    .any(|c| c.mode == ColliderMode::Dynamic);
            if !is_mover {
                continue;
            }
            // Obstacles: statics + every other mover's box at
            // its current position (earlier movers this tick
            // have already been placed).
            let mut obstacles = statics.clone();
            for (other, e) in self.entities.iter().enumerate() {
                if other == idx || !e.active {
                    continue;
                }
                if let Some(b) = self.mover_box(other, self.world_mats[other]) {
                    obstacles.push(b);
                }
            }
            let desired = self.entities[idx].desired;
            let mut vel = self.entities[idx].vel;
            vel.x = desired.x;
            vel.z = desired.z;
            vel.y += gravity * DT;
            let mut grounded = false;
            let mut applied = Vec3::ZERO;
            // Axis order is contractual: X, then Z, then Y.
            for axis in [0usize, 2, 1] {
                let delta = match axis {
                    0 => vel.x * DT,
                    1 => vel.y * DT,
                    _ => vel.z * DT,
                };
                if delta == 0.0 {
                    continue;
                }
                let world = self.world_mats[idx];
                let Some(moving) = self.mover_box(idx, world) else {
                    break;
                };
                let (allowed, contact) = sweep_axis(moving, axis, delta, &obstacles);
                if allowed != 0.0 {
                    // Move in world space, write back to the
                    // local transform through the parent.
                    let mut new_world_pos = world.translation();
                    match axis {
                        0 => new_world_pos.x += allowed,
                        1 => new_world_pos.y += allowed,
                        _ => new_world_pos.z += allowed,
                    }
                    match axis {
                        0 => applied.x = allowed,
                        1 => applied.y = allowed,
                        _ => applied.z = allowed,
                    }
                    self.set_world_translation(idx, new_world_pos);
                    self.refresh_world();
                }
                if axis == 1 && contact {
                    if delta < 0.0 {
                        grounded = true;
                    }
                    vel.y = 0.0;
                }
            }
            let e = &mut self.entities[idx];
            e.vel = vel;
            e.grounded = grounded;
            e.speed = Vec3::new(applied.x, 0.0, applied.z).length() / DT;
            if applied.x != 0.0 || applied.z != 0.0 {
                e.facing = Some((-applied.x).atan2(-applied.z));
            }
        }
        self.refresh_world();
    }

    /// Place an entity's world translation, converting back
    /// through its parent chain (parents are static in
    /// practice; the conversion is exact regardless).
    fn set_world_translation(&mut self, idx: usize, world_pos: Vec3) {
        let local_pos = match self.entities[idx].parent {
            None => world_pos,
            Some(p) => {
                let parent_world = self.world_mats[p];
                match parent_world.inverse() {
                    Some(inv) => inv.transform_point(world_pos),
                    None => world_pos,
                }
            }
        };
        self.entities[idx].local.t = [local_pos.x, local_pos.y, local_pos.z];
    }

    fn step_overlaps(&mut self, tick: u64, events: &mut Vec<Event>) {
        // World shapes per entity collider, post-movement.
        let shapes: Vec<Vec<Option<WorldShape>>> = self
            .entities
            .iter()
            .enumerate()
            .map(|(idx, e)| {
                e.colliders
                    .iter()
                    .map(|c| {
                        if e.active {
                            Some(WorldShape::of(&c.shape, self.world_mats[idx]))
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .collect();
        // Hitbox x hurtbox, entity document order then
        // component order (the contract's event order).
        for a in 0..self.entities.len() {
            if !self.entities[a].active || !self.entities[a].alive {
                continue;
            }
            for ci in 0..self.entities[a].colliders.len() {
                if self.entities[a].colliders[ci].mode != ColliderMode::Hitbox
                    || !self.entities[a].colliders[ci].active
                {
                    continue;
                }
                let Some(shape_a) = shapes[a][ci] else {
                    continue;
                };
                for b in 0..self.entities.len() {
                    if b == a || !self.entities[b].active || !self.entities[b].alive {
                        continue;
                    }
                    // A hitbox never strikes its own actor:
                    // pairs are (hitbox, hurtbox root), and the
                    // source's root is excluded (§6.6 reading).
                    let source_root = self.root_of(a);
                    let target_root = self.root_of(b);
                    if target_root == source_root {
                        continue;
                    }
                    if self.entities[a].colliders[ci].spent.contains(&target_root) {
                        continue;
                    }
                    let mut hit = false;
                    for cj in 0..self.entities[b].colliders.len() {
                        if self.entities[b].colliders[cj].mode != ColliderMode::Hurtbox {
                            continue;
                        }
                        let Some(shape_b) = shapes[b][cj] else {
                            continue;
                        };
                        if overlaps(&shape_a, &shape_b) {
                            hit = true;
                            break;
                        }
                    }
                    if hit {
                        let damage = self.entities[a].colliders[ci].damage;
                        events.push(Event::Hit {
                            tick,
                            source: self.entities[source_root].id.clone(),
                            target: self.entities[target_root].id.clone(),
                            damage,
                        });
                        self.entities[a].colliders[ci].spent.insert(target_root);
                        // Damage + the hit reaction land now,
                        // on the hurtbox's root actor; profiles
                        // and anim machines consume them next
                        // tick (§6.6).
                        if let Some(profile) = self.entities[target_root].profile.as_mut() {
                            profile.hp -= damage;
                            profile.hit_taken = true;
                        }
                        self.entities[target_root]
                            .pending_triggers
                            .push("hit".to_string());
                    }
                }
            }
        }
        // Trigger x dynamic pairs: enter / exit by set
        // difference against last tick's pairs.
        let mut current: BTreeSet<(usize, usize)> = BTreeSet::new();
        for t in 0..self.entities.len() {
            if !self.entities[t].active {
                continue;
            }
            for (ci, c) in self.entities[t].colliders.iter().enumerate() {
                if c.mode != ColliderMode::Trigger {
                    continue;
                }
                let Some(shape_t) = shapes[t][ci] else {
                    continue;
                };
                for d in 0..self.entities.len() {
                    if d == t || !self.entities[d].active {
                        continue;
                    }
                    for (cj, cd) in self.entities[d].colliders.iter().enumerate() {
                        if cd.mode != ColliderMode::Dynamic {
                            continue;
                        }
                        let Some(shape_d) = shapes[d][cj] else {
                            continue;
                        };
                        if overlaps(&shape_t, &shape_d) {
                            current.insert((t, d));
                        }
                    }
                }
            }
        }
        for &(t, d) in &current {
            if !self.trigger_pairs.contains(&(t, d)) {
                events.push(Event::TriggerEnter {
                    trigger: self.entities[t].id.clone(),
                    entity: self.entities[d].id.clone(),
                });
            }
        }
        for &(t, d) in &self.trigger_pairs {
            if !current.contains(&(t, d)) {
                events.push(Event::TriggerExit {
                    trigger: self.entities[t].id.clone(),
                    entity: self.entities[d].id.clone(),
                });
            }
        }
        self.save_armed = current
            .iter()
            .any(|&(t, d)| d == self.player && self.entities[t].has_save_point);
        self.trigger_pairs = current;
    }

    fn step_camera(&mut self) {
        // A running staging's camera track wins (§6.7); the
        // last-started staging with an active track decides.
        let mut staging_pose: Option<(Vec3, crate::spec::LookTarget, usize)> = None;
        for staging in &self.stagings {
            if let Some((pos, look)) = staging.camera_pose() {
                staging_pose = Some((pos, look, staging.actor));
            }
        }
        if let Some((pos, look_target, actor)) = staging_pose {
            let look = match &look_target {
                crate::spec::LookTarget::Point(p) => Vec3::new(p[0], p[1], p[2]),
                crate::spec::LookTarget::Entity(id) => {
                    let idx = if id == "self" {
                        actor
                    } else {
                        self.scene.entity_index(id).unwrap_or(actor)
                    };
                    self.world_mats[idx].translation()
                }
            };
            self.camera.pos = pos;
            self.camera.look = look;
            self.camera.mode = CameraMode::Staging;
            return;
        }
        match &self.scene.camera {
            CameraCfg::Follow { target, lerp, .. } => {
                let target_idx = self.scene.entity_index(target).unwrap_or(self.player);
                let target_pos = self.world_mats[target_idx].translation();
                let (desired_pos, desired_look) =
                    self.camera.follow_desired(&self.scene.camera, target_pos);
                self.camera.pos = self
                    .camera
                    .pos
                    .add(desired_pos.sub(self.camera.pos).scale(*lerp));
                self.camera.look = desired_look;
                self.camera.mode = CameraMode::Follow;
            }
            CameraCfg::Fixed { pos, look_at, .. } => {
                self.camera.pos = Vec3::new(pos[0], pos[1], pos[2]);
                self.camera.look = Vec3::new(look_at[0], look_at[1], look_at[2]);
                self.camera.mode = CameraMode::Fixed;
            }
        }
    }

    /// All draw items for the current state, plus the view
    /// and projection matrices of the game camera (spec §8).
    pub fn render_frame(&self, width: u32, height: u32) -> (Vec<DrawItem>, Mat4, Mat4) {
        let mut items: Vec<DrawItem> = Vec::new();
        for piece in &self.pieces {
            items.extend(piece.items.iter().cloned());
        }
        for (idx, e) in self.entities.iter().enumerate() {
            if !e.active {
                continue;
            }
            let world = self.world_mats[idx];
            if let Some(actor) = &e.actor {
                let mut locals = crate::anim::rest_locals(&actor.glb);
                for (slot, &node) in actor.skeleton.joints.iter().enumerate() {
                    locals[node] = actor.machine.pose[slot];
                }
                if let Ok(mut posed) = crate::anim::pose_model(&actor.glb, &locals) {
                    for item in &mut posed {
                        item.positions = item
                            .positions
                            .iter()
                            .map(|&p| world.transform_point(p))
                            .collect();
                    }
                    items.extend(posed);
                }
            }
            if let Some(size) = e.mesh_box {
                let (positions, indices) = box_geometry(size);
                items.push(DrawItem {
                    positions: positions
                        .iter()
                        .map(|&p| world.transform_point(p))
                        .collect(),
                    indices,
                    color: [e.mesh_albedo[0], e.mesh_albedo[1], e.mesh_albedo[2], 1.0],
                    toon: e.mesh_toon,
                });
            }
            if let Some((model, mesh_idx)) = &e.mesh
                && let Ok(mut mesh_items) = crate::anim::mesh_items(model, *mesh_idx, world)
            {
                items.append(&mut mesh_items);
            }
        }
        let view = self.camera.view();
        let aspect = width as f64 / height.max(1) as f64;
        let proj = Mat4::perspective(
            self.scene.camera.fov_y_deg().to_radians(),
            aspect,
            0.1,
            200.0,
        );
        (items, view, proj)
    }
}

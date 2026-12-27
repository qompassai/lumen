//! Staging assets (spec §5): timeline documents where hit
//! timing, camera work, spawns and events live — never in
//! clips. A running staging advances one tick per sim tick;
//! due steps fire in document order and are returned as
//! [`Effect`]s for the world to apply (the world owns the
//! state the effects touch).

use std::rc::Rc;

use crate::math::Vec3;
use crate::spec::{CamKey, LookTarget, StagingDoc};

/// One fired step, ready to apply.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Set an actor's anim state (`play`).
    Play { target: String, state: String },
    /// Activate / deactivate a hitbox entity's collider.
    Hitbox {
        collider: String,
        on: bool,
        damage: i64,
    },
    /// The staging camera takes over with this key track.
    Camera { keys: Vec<CamKey> },
    /// Activate an entity (`spawn`).
    Spawn { target: String },
    /// Deactivate an entity (`despawn`).
    Despawn { target: String },
    /// Raise a named game event (event log + host).
    Event { name: String },
    /// Set a game flag to true.
    SetFlag { name: String },
    /// Clear a game flag.
    ClearFlag { name: String },
    /// Freeze staging + animation advance for `ticks` ticks
    /// after the firing tick (spec §10, `hitstop`).
    Hitstop { ticks: u32 },
}

/// A staging document running against one binding actor.
pub struct RunningStaging {
    pub doc: Rc<StagingDoc>,
    /// Entity index of the actor the staging is bound to
    /// (`self` in its steps).
    pub actor: usize,
    /// The next local tick to fire.
    tick: u64,
    /// The local tick most recently fired (camera sampling).
    fired_tick: u64,
    /// The active camera key track, once a camera step fired.
    cam_keys: Option<Vec<CamKey>>,
}

impl RunningStaging {
    pub fn new(doc: Rc<StagingDoc>, actor: usize) -> RunningStaging {
        RunningStaging {
            doc,
            actor,
            tick: 0,
            fired_tick: 0,
            cam_keys: None,
        }
    }

    pub fn finished(&self) -> bool {
        self.tick >= self.doc.duration_ticks
    }

    /// Advance one tick: fire the steps due at the current
    /// local tick, in document order.
    pub fn advance(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        if self.finished() {
            return effects;
        }
        self.fired_tick = self.tick;
        for step in &self.doc.steps {
            if step.at != self.tick {
                continue;
            }
            let target = step.target.clone().unwrap_or_else(|| "self".to_string());
            match step.verb.as_str() {
                "play" => effects.push(Effect::Play {
                    target,
                    state: step.state.clone().unwrap_or_default(),
                }),
                "hitbox_on" => effects.push(Effect::Hitbox {
                    collider: step.collider.clone().unwrap_or_default(),
                    on: true,
                    damage: step.damage.unwrap_or(10),
                }),
                "hitbox_off" => effects.push(Effect::Hitbox {
                    collider: step.collider.clone().unwrap_or_default(),
                    on: false,
                    damage: 0,
                }),
                "camera" => {
                    let keys = step.keys.clone().unwrap_or_default();
                    self.cam_keys = Some(keys.clone());
                    effects.push(Effect::Camera { keys });
                }
                "spawn" => effects.push(Effect::Spawn { target }),
                "despawn" => effects.push(Effect::Despawn { target }),
                "event" => effects.push(Effect::Event {
                    name: step.name.clone().unwrap_or_default(),
                }),
                "flag" => effects.push(Effect::SetFlag {
                    name: step.name.clone().unwrap_or_default(),
                }),
                "unflag" => effects.push(Effect::ClearFlag {
                    name: step.name.clone().unwrap_or_default(),
                }),
                "hitstop" => effects.push(Effect::Hitstop {
                    ticks: step.ticks.unwrap_or(0),
                }),
                _ => unreachable!("verbs are validated at parse"),
            }
        }
        self.tick += 1;
        effects
    }

    /// The staging camera's (pos, look target) at the most
    /// recently fired tick, when a camera track is active.
    /// Positions interpolate linearly between keys; before
    /// the first key and after the last, the end keys hold.
    pub fn camera_pose(&self) -> Option<(Vec3, LookTarget)> {
        let keys = self.cam_keys.as_ref()?;
        let t = self.fired_tick;
        let first = &keys[0];
        if t <= first.tick {
            return Some((
                Vec3::new(first.pos[0], first.pos[1], first.pos[2]),
                first.look_at.clone(),
            ));
        }
        let last = &keys[keys.len() - 1];
        if t >= last.tick {
            return Some((
                Vec3::new(last.pos[0], last.pos[1], last.pos[2]),
                last.look_at.clone(),
            ));
        }
        for pair in keys.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            if t >= a.tick && t <= b.tick {
                let u = (t - a.tick) as f64 / (b.tick - a.tick) as f64;
                let pos = Vec3::new(
                    a.pos[0] + (b.pos[0] - a.pos[0]) * u,
                    a.pos[1] + (b.pos[1] - a.pos[1]) * u,
                    a.pos[2] + (b.pos[2] - a.pos[2]) * u,
                );
                // The look target resolves from the earlier
                // key (targets are entities / points, resolved
                // by the world per tick).
                return Some((pos, a.look_at.clone()));
            }
        }
        None
    }
}

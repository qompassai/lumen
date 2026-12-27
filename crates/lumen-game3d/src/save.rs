//! The savestate document (spec §7): built from the live
//! sim, hashed over its canonical form with the `hash`
//! field omitted, verified whole on load before any state
//! is touched.
//!
//! The saved transform is the entity's *effective* transform
//! (movement facing applied). Runtime state the document
//! does not carry — velocities, dash, crossfades, profile
//! state timers, running stagings — resets on load (the
//! hitstop freeze remainder is the exception: it is carried
//! as `hitstop_ticks`, spec §10); the
//! layer's gate saves under the at-rest invariant the
//! save-point design implies (see the crate docs).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::camera::CameraState;
use crate::limits::MAX_DOC_BYTES;
use crate::math::{Quat, Vec3};
use crate::spec::{FORMAT, FlagVal, Transform, canonical_json, sha256_hex};
use crate::world::Sim;
use crate::{Game3dResult, err};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveEntity {
    transform: Transform,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anim_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    anim_tick: Option<u64>,
    alive: bool,
    active: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    profile_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hp: Option<i64>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveDoc {
    format: String,
    kind: String,
    scene: String,
    tick: u64,
    entities: BTreeMap<String, SaveEntity>,
    flags: BTreeMap<String, FlagVal>,
    camera_mode: String,
    hitstop_ticks: u32,
    #[serde(default)]
    hash: String,
}

impl Sim {
    /// The savestate document as a JSON value, `hash`
    /// omitted — the exact value the state hash covers.
    fn save_value(&self) -> Value {
        let mut entities = BTreeMap::new();
        for e in &self.entities {
            let mut transform = e.local;
            if let Some(yaw) = e.facing {
                let q = Quat::from_axis_y(yaw);
                transform.r = [q.x, q.y, q.z, q.w];
            }
            entities.insert(
                e.id.clone(),
                SaveEntity {
                    transform,
                    anim_state: e.actor.as_ref().map(|a| a.machine.state.clone()),
                    anim_tick: e.actor.as_ref().map(|a| a.machine.state_tick),
                    alive: e.alive,
                    active: e.active,
                    profile_state: e.profile.as_ref().map(|p| p.state.clone()),
                    hp: e.profile.as_ref().map(|p| p.hp),
                },
            );
        }
        let doc = SaveDoc {
            format: FORMAT.to_string(),
            kind: "savestate".to_string(),
            scene: self.scene.id.clone(),
            tick: self.tick,
            entities,
            flags: self.flags.clone(),
            camera_mode: self.camera.mode.as_str().to_string(),
            hitstop_ticks: self.hitstop_left,
            hash: String::new(),
        };
        let mut value = serde_json::to_value(&doc).expect("savestate serialises");
        value
            .as_object_mut()
            .expect("savestate is an object")
            .remove("hash");
        value
    }

    /// The per-tick state hash (spec §1): SHA-256 of the
    /// canonical savestate with its `hash` field omitted.
    pub fn state_hash(&self) -> String {
        sha256_hex(canonical_json(&self.save_value()).as_bytes())
    }

    /// Serialise the current state as a savestate document
    /// (canonical form, hash pinned). Armed at save points
    /// or callable by the host at any tick boundary (§7).
    pub fn save(&self) -> Game3dResult<String> {
        let mut value = self.save_value();
        let hash = sha256_hex(canonical_json(&value).as_bytes());
        value
            .as_object_mut()
            .expect("savestate is an object")
            .insert("hash".to_string(), Value::String(hash));
        Ok(canonical_json(&value))
    }

    /// Restore a savestate document. The hash verifies and
    /// the scene / entity ids match before anything is
    /// restored; any mismatch refuses whole (LG3-202/203).
    pub fn load_save(&mut self, text: &str) -> Game3dResult<()> {
        if text.len() > MAX_DOC_BYTES {
            return err("LG3-204", "savestate exceeds the byte bound");
        }
        let mut value: Value = serde_json::from_str(text).map_err(|e| {
            crate::Game3dError::new("LG3-201", format!("savestate does not parse: {e}"))
        })?;
        let pinned = value
            .as_object_mut()
            .ok_or_else(|| crate::Game3dError::new("LG3-201", "savestate is not an object"))?
            .remove("hash")
            .and_then(|h| h.as_str().map(str::to_owned))
            .ok_or_else(|| crate::Game3dError::new("LG3-201", "savestate carries no hash field"))?;
        let computed = sha256_hex(canonical_json(&value).as_bytes());
        if computed != pinned {
            return err("LG3-202", "savestate hash does not verify");
        }
        let doc: SaveDoc = serde_json::from_value(value).map_err(|e| {
            crate::Game3dError::new("LG3-201", format!("savestate shape is wrong: {e}"))
        })?;
        if doc.format != FORMAT || doc.kind != "savestate" {
            return err("LG3-201", "savestate format/kind token is wrong");
        }
        if doc.scene != self.scene.id {
            return err(
                "LG3-203",
                format!(
                    "savestate is for scene `{}`, this sim runs `{}`",
                    doc.scene, self.scene.id
                ),
            );
        }
        if doc.entities.len() != self.entities.len() {
            return err("LG3-203", "savestate entity set does not match the scene");
        }
        self.tick = doc.tick;
        self.hitstop_left = doc.hitstop_ticks;
        for e in &mut self.entities {
            let se = doc.entities.get(&e.id).ok_or_else(|| {
                crate::Game3dError::new(
                    "LG3-203",
                    format!("savestate is missing entity `{}`", e.id),
                )
            })?;
            e.local = se.transform;
            e.facing = None;
            e.vel = Vec3::ZERO;
            e.desired = Vec3::ZERO;
            e.dash_left = 0;
            e.speed = 0.0;
            e.grounded = false;
            e.alive = se.alive;
            e.active = se.active;
            e.pending_triggers.clear();
            if let Some(actor) = e.actor.as_mut() {
                let (Some(state), Some(anim_tick)) = (se.anim_state.clone(), se.anim_tick) else {
                    return err(
                        "LG3-201",
                        format!("savestate omits the anim state of actor `{}`", e.id),
                    );
                };
                if actor.machine.doc().state(&state).is_none() {
                    return err(
                        "LG3-203",
                        format!("savestate names unknown anim state `{state}`"),
                    );
                }
                let skeleton = actor.skeleton.clone();
                actor.machine.restore(&state, anim_tick, &skeleton);
                actor.last_anim_state = state;
            } else if se.anim_state.is_some() {
                return err(
                    "LG3-203",
                    format!("savestate gives an anim state to non-actor `{}`", e.id),
                );
            }
            if let Some(profile) = e.profile.as_mut() {
                let Some(state) = se.profile_state.clone() else {
                    return err(
                        "LG3-201",
                        format!("savestate omits the profile state of `{}`", e.id),
                    );
                };
                if profile.doc.state(&state).is_none() {
                    return err(
                        "LG3-203",
                        format!("savestate names unknown profile state `{state}`"),
                    );
                }
                profile.state = state;
                profile.hp = se.hp.ok_or_else(|| {
                    crate::Game3dError::new(
                        "LG3-201",
                        format!("savestate omits the hp of `{}`", e.id),
                    )
                })?;
                profile.state_tick = 0;
                profile.hit_taken = false;
            } else if se.profile_state.is_some() {
                return err(
                    "LG3-203",
                    format!("savestate gives a profile state to `{}`", e.id),
                );
            }
            for c in &mut e.colliders {
                if c.mode == crate::spec::ColliderMode::Hitbox {
                    c.active = false;
                    c.spent.clear();
                }
            }
        }
        self.flags = doc.flags;
        self.stagings.clear();
        self.trigger_pairs.clear();
        self.save_armed = false;
        // Camera: the document carries the mode only; the
        // position snaps to the scene camera's solution.
        self.refresh_world();
        let target_pos = match &self.scene.camera {
            crate::spec::CameraCfg::Follow { target, .. } => self
                .scene
                .entity_index(target)
                .map(|i| self.world_mats[i].translation())
                .unwrap_or(Vec3::ZERO),
            crate::spec::CameraCfg::Fixed { .. } => Vec3::ZERO,
        };
        self.camera = CameraState::new(&self.scene.camera, target_pos);
        self.probe_grounded();
        Ok(())
    }
}

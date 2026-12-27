//! The game camera (spec §6 step 7): scene follow / fixed,
//! with staging camera tracks on top (staging.rs owns the
//! tracks; this module owns the persistent camera state).
//!
//! The `look` input orbits the follow offset: yaw rotates it
//! around the target, pitch raises/lowers the eye (both are
//! layer readings of a spec-silent point — see the crate
//! docs). Camera position is runtime state only; the
//! savestate carries `camera_mode` (spec §7).

use crate::math::{Mat4, Vec3};
use crate::spec::CameraCfg;
use std::ops::Add;

/// Per-tick orbit rate of the `look` input, radians.
pub const LOOK_RATE: f64 = 0.05;
/// Pitch clamp for the orbited follow offset, radians.
pub const PITCH_LIMIT: f64 = 1.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraMode {
    Follow,
    Fixed,
    Staging,
}

impl CameraMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            CameraMode::Follow => "follow",
            CameraMode::Fixed => "fixed",
            CameraMode::Staging => "staging",
        }
    }
}

#[derive(Debug, Clone)]
pub struct CameraState {
    pub pos: Vec3,
    pub look: Vec3,
    pub yaw: f64,
    pub pitch: f64,
    pub mode: CameraMode,
}

impl CameraState {
    /// Initialise at the camera's rest solution (follow:
    /// target + offset, no lerp-in from the origin).
    pub fn new(cfg: &CameraCfg, target_pos: Vec3) -> CameraState {
        let (pos, look, mode) = match cfg {
            CameraCfg::Follow {
                offset,
                look_offset,
                ..
            } => (
                target_pos.add(Vec3::new(offset[0], offset[1], offset[2])),
                target_pos.add(Vec3::new(look_offset[0], look_offset[1], look_offset[2])),
                CameraMode::Follow,
            ),
            CameraCfg::Fixed { pos, look_at, .. } => (
                Vec3::new(pos[0], pos[1], pos[2]),
                Vec3::new(look_at[0], look_at[1], look_at[2]),
                CameraMode::Fixed,
            ),
        };
        CameraState {
            pos,
            look,
            yaw: 0.0,
            pitch: 0.0,
            mode,
        }
    }

    /// The desired (eye, look) of the follow camera for this
    /// tick, with the orbit offsets applied.
    pub fn follow_desired(&self, cfg: &CameraCfg, target_pos: Vec3) -> (Vec3, Vec3) {
        match cfg {
            CameraCfg::Follow {
                offset,
                look_offset,
                ..
            } => {
                let base = Vec3::new(offset[0], offset[1], offset[2]);
                let dist = Vec3::new(base.x, 0.0, base.z).length();
                let (sin, cos) = self.yaw.sin_cos();
                let rotated = Vec3::new(
                    base.x * cos - base.z * sin,
                    base.y + self.pitch.sin() * dist,
                    base.x * sin + base.z * cos,
                );
                (
                    target_pos.add(rotated),
                    target_pos.add(Vec3::new(look_offset[0], look_offset[1], look_offset[2])),
                )
            }
            CameraCfg::Fixed { .. } => (self.pos, self.look),
        }
    }

    pub fn view(&self) -> Mat4 {
        Mat4::look_at(self.pos, self.look, Vec3::new(0.0, 1.0, 0.0))
    }
}

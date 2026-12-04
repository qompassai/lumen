//! `clip-events/1` — the motion-clip/2 event lane as an AUTHORING
//! SURFACE ONLY (MEC-2/MEC-3).
//!
//! Authors may place named events on a clip timeline —
//! `hit_detect_on` / `hit_detect_off` (Pure Onyx's `ToggleHitDetect`),
//! `hitbox_swap` (`SwapHitboxPreset`), `interrupt_check`
//! (`CheckAttackInterrupt`), `fire_projectile`
//! (`FireProjectileFromLastAttack`) — and this compiler lowers them
//! into the canonical `attack/1` hit windows. The runtime never reads
//! the lane: the record is the one deterministic runtime path, and a
//! lane-compiled record is byte-identical to the same attack authored
//! directly as a record (gate: Planted Control B).

use crate::attack::validate_shape;
use crate::doc::Obj;
use crate::error::CombatError;
use crate::json::{self, Value};
use crate::model::{AttackRecord, HitWindow};

/// The format name carried in every clip-event lane document.
pub const FORMAT: &str = "clip-events/1";

const CTX: &str = "clip-events/1";

/// Maximum events in one lane document.
pub const MAX_EVENTS: usize = 512;

/// The named event vocabulary of the lane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipEventKind {
    /// Open a hit window with the named preset (`ToggleHitDetect` on).
    HitDetectOn { preset: String },
    /// Close the open hit window (`ToggleHitDetect` off).
    HitDetectOff,
    /// Close the open window and immediately open one with a new
    /// preset (`SwapHitboxPreset`).
    HitboxSwap { preset: String },
    /// Mark an interrupt-check point (authoring annotation; carried
    /// through compilation as a marker, not a window).
    InterruptCheck,
    /// Mark a projectile firing point (authoring annotation).
    FireProjectile,
}

/// One timed event on the clip timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipEvent {
    pub frame: u32,
    pub kind: ClipEventKind,
}

/// One `clip-events/1` document: the event lane for one clip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipEventLane {
    pub clip_ref: String,
    pub fps: u32,
    pub events: Vec<ClipEvent>,
}

/// The result of compiling a lane: canonical windows plus the
/// non-window markers, in frame order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledLane {
    pub windows: Vec<HitWindow>,
    pub interrupt_frames: Vec<u32>,
    pub projectile_frames: Vec<u32>,
}

/// Parse a `clip-events/1` document.
/// # Errors
///
/// Returns a [`CombatError`] naming the first refusal.
pub fn parse_lane(text: &str) -> Result<ClipEventLane, CombatError> {
    let value = json::parse(text)?;
    let mut obj = Obj::new(CTX, &value)?;
    obj.check_format(FORMAT)?;
    let clip_ref = obj.req_id("clip_ref")?;
    let fps = obj.req_count("fps")?;
    let items = obj.req_array("events")?;
    obj.finish()?;
    if items.len() > MAX_EVENTS {
        return Err(CombatError::TooManyEntries {
            field: "events",
            count: items.len(),
            max: MAX_EVENTS,
        });
    }
    let mut events = Vec::new();
    for item in &items {
        events.push(parse_event(item)?);
    }
    Ok(ClipEventLane {
        clip_ref,
        fps,
        events,
    })
}

fn parse_event(value: &Value) -> Result<ClipEvent, CombatError> {
    let mut obj = Obj::new("clip-events/1.events[]", value)?;
    let frame = obj.req_frames("frame")?;
    let kind_name = obj.req_string("kind")?;
    let kind = match kind_name.as_str() {
        "hit_detect_on" => ClipEventKind::HitDetectOn {
            preset: obj.req_id("preset")?,
        },
        "hit_detect_off" => ClipEventKind::HitDetectOff,
        "hitbox_swap" => ClipEventKind::HitboxSwap {
            preset: obj.req_id("preset")?,
        },
        "interrupt_check" => ClipEventKind::InterruptCheck,
        "fire_projectile" => ClipEventKind::FireProjectile,
        _ => {
            return Err(CombatError::UnknownEnumValue {
                field: "kind",
                value: kind_name,
            });
        }
    };
    obj.finish()?;
    Ok(ClipEvent { frame, kind })
}

/// Serialise a lane in canonical form.
#[must_use]
pub fn serialize_lane(lane: &ClipEventLane) -> String {
    json::write(&lane_value(lane))
}

/// The canonical JSON value of a lane.
#[must_use]
pub fn lane_value(lane: &ClipEventLane) -> Value {
    Value::Object(vec![
        ("format".into(), Value::Str(FORMAT.to_owned())),
        ("clip_ref".into(), Value::Str(lane.clip_ref.clone())),
        ("fps".into(), Value::Int(i64::from(lane.fps))),
        (
            "events".into(),
            Value::Array(
                lane.events
                    .iter()
                    .map(|e| {
                        let mut fields = vec![
                            ("frame".into(), Value::Int(i64::from(e.frame))),
                            ("kind".into(), Value::Str(event_kind_name(&e.kind).into())),
                        ];
                        if let Some(preset) = event_preset(&e.kind) {
                            fields.push(("preset".into(), Value::Str(preset.to_owned())));
                        }
                        Value::Object(fields)
                    })
                    .collect(),
            ),
        ),
    ])
}

fn event_kind_name(kind: &ClipEventKind) -> &'static str {
    match kind {
        ClipEventKind::HitDetectOn { .. } => "hit_detect_on",
        ClipEventKind::HitDetectOff => "hit_detect_off",
        ClipEventKind::HitboxSwap { .. } => "hitbox_swap",
        ClipEventKind::InterruptCheck => "interrupt_check",
        ClipEventKind::FireProjectile => "fire_projectile",
    }
}

fn event_preset(kind: &ClipEventKind) -> Option<&str> {
    match kind {
        ClipEventKind::HitDetectOn { preset } | ClipEventKind::HitboxSwap { preset } => {
            Some(preset)
        }
        _ => None,
    }
}

/// Compile a lane's events into canonical hit windows. Events must be
/// in non-decreasing frame order; every opened window must close.
/// # Errors
///
/// Returns a [`CombatError`] naming the first lane refusal (ordering, pairing, closure).
pub fn compile_lane(lane: &ClipEventLane) -> Result<CompiledLane, CombatError> {
    let mut windows: Vec<HitWindow> = Vec::new();
    let mut interrupt_frames: Vec<u32> = Vec::new();
    let mut projectile_frames: Vec<u32> = Vec::new();
    let mut open: Option<(u32, String)> = None;
    let mut previous_frame: Option<u32> = None;
    for (index, event) in lane.events.iter().enumerate() {
        if let Some(prev) = previous_frame {
            if event.frame < prev {
                return Err(CombatError::LaneEventOutOfOrder {
                    index,
                    frame: event.frame,
                    previous: prev,
                });
            }
        }
        previous_frame = Some(event.frame);
        match &event.kind {
            ClipEventKind::HitDetectOn { preset } => {
                if open.is_some() {
                    return Err(CombatError::LaneWindowAlreadyOpen { frame: event.frame });
                }
                open = Some((event.frame, preset.clone()));
            }
            ClipEventKind::HitDetectOff => {
                let (start, preset) = open
                    .take()
                    .ok_or(CombatError::LaneWindowWithoutOpen { frame: event.frame })?;
                windows.push(HitWindow {
                    start_frame: start,
                    end_frame: event.frame,
                    hitbox_preset: preset,
                });
            }
            ClipEventKind::HitboxSwap { preset } => {
                let (start, old_preset) = open
                    .take()
                    .ok_or(CombatError::LaneWindowWithoutOpen { frame: event.frame })?;
                windows.push(HitWindow {
                    start_frame: start,
                    end_frame: event.frame,
                    hitbox_preset: old_preset,
                });
                open = Some((event.frame, preset.clone()));
            }
            ClipEventKind::InterruptCheck => interrupt_frames.push(event.frame),
            ClipEventKind::FireProjectile => projectile_frames.push(event.frame),
        }
    }
    if let Some((opened_at, _)) = open {
        return Err(CombatError::LaneUnclosedWindow { opened_at });
    }
    Ok(CompiledLane {
        windows,
        interrupt_frames,
        projectile_frames,
    })
}

/// Compile a lane into a base record: the record's windows are
/// replaced by the lane's compiled windows and the result is
/// shape-validated. The lane must bind the same clip and rate as the
/// record. This is the MEC-3 reconciliation made mechanical: the
/// output is an ordinary `attack/1` record, byte-identical to the
/// same attack authored directly.
/// # Errors
///
/// Returns a [`CombatError`] naming the binding mismatch, lane refusal, or shape refusal.
pub fn compile_attack(
    base: &AttackRecord,
    lane: &ClipEventLane,
) -> Result<AttackRecord, CombatError> {
    if lane.clip_ref != base.clip_ref {
        return Err(CombatError::LaneBindingMismatch {
            field: "clip_ref",
            lane: lane.clip_ref.clone(),
            record: base.clip_ref.clone(),
        });
    }
    if lane.fps != base.fps {
        return Err(CombatError::LaneBindingMismatch {
            field: "fps",
            lane: lane.fps.to_string(),
            record: base.fps.to_string(),
        });
    }
    let compiled = compile_lane(lane)?;
    let mut record = base.clone();
    record.hit_windows = compiled.windows;
    validate_shape(&record)?;
    Ok(record)
}

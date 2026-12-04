//! `attack/1` — parse, canonical serialise, shape validation.
//!
//! One record per attack, transcribed from the measured Pure Onyx
//! `DBAttackData` field layout (MEC-1), with the canonical hit window
//! carried on the record (MEC-3) and telegraph defaults from Kotama's
//! measured phase medians (MEC-4).
//!
//! Parsing is field-strict and runs shape validation before
//! returning: a parsed [`AttackRecord`] always satisfies the shape
//! invariants (window ordering/containment, phase budget, knockdown
//! policy present, projectile block matching kind). Reference
//! *binding* against registries is a separate step
//! ([`crate::validate::validate_bindings`]).

use crate::doc::Obj;
use crate::error::CombatError;
use crate::json::{self, Value};
use crate::model::{
    AttackRecord, AttackType, BodyLocation, CollisionType, DamageFlag, DamageType, HitWindow,
    Hitstop, Knockback, KnockdownPolicy, Milli, ProjectileSpec, ReactionCell, ReactionDirection,
    ReactionSeverity, RecordKind, Shake, Telegraph, MAX_STATUS_EFFECTS, MAX_WINDOWS,
};

/// The format name carried in every attack document's `format` field.
pub const FORMAT: &str = "attack/1";

const CTX: &str = "attack/1";

/// Parse and shape-validate an `attack/1` document.
/// # Errors
///
/// Returns a [`CombatError`] naming the first refusal (document, field-shape, or shape-validation).
pub fn parse_attack(text: &str) -> Result<AttackRecord, CombatError> {
    let value = json::parse(text)?;
    parse_attack_value(&value)
}

/// Parse from an already-parsed JSON value (used by the lane compiler
/// and document bundles).
/// # Errors
///
/// Returns a [`CombatError`] naming the first refusal (field-shape or shape-validation).
#[allow(clippy::too_many_lines)] // linear field transcription of the 41-field record; splitting would scatter one format across functions
pub fn parse_attack_value(value: &Value) -> Result<AttackRecord, CombatError> {
    let mut obj = Obj::new(CTX, value)?;
    obj.check_format(FORMAT)?;
    let id = obj.req_id("id")?;
    let kind = obj.req_enum("kind", parse_kind)?;
    let attack_type = obj.req_enum("attack_type", parse_attack_type)?;
    let collision_type = obj.req_enum("collision_type", parse_collision_type)?;
    let damage_type = obj.req_enum("damage_type", parse_damage_type)?;
    let damage_flags = parse_flags(&mut obj)?;
    let target_location = obj.req_enum("target_location", parse_location)?;
    let receiver_look_location = obj.req_enum("receiver_look_location", parse_location)?;
    let reaction_cell = parse_reaction(&mut obj)?;
    let hp_damage = obj.req_i32_ranged("hp_damage", i64::from(i32::MIN), i64::from(i32::MAX))?;
    let poise_damage =
        obj.req_i32_ranged("poise_damage", i64::from(i32::MIN), i64::from(i32::MAX))?;
    let status_effects = parse_id_list(&mut obj, "status_effects", MAX_STATUS_EFFECTS)?;
    let hit_stun_frames = obj.req_frames("hit_stun_frames")?;
    let stamina_cost =
        obj.req_i32_ranged("stamina_cost", i64::from(i32::MIN), i64::from(i32::MAX))?;
    let cooldown_frames = obj.req_frames("cooldown_frames")?;
    let defence_break = obj.req_bool("defence_break")?;
    let hitstop = parse_hitstop(&mut obj)?;
    let shake = parse_shake(&mut obj, "shake")?;
    let camera_shake = parse_shake(&mut obj, "camera_shake")?;
    let impact_sound = obj.opt_id("impact_sound")?;
    let impact_fx = obj.opt_id("impact_fx")?;
    let impact_fx_location = match obj.take("impact_fx_location") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let raw = v.as_str().ok_or(CombatError::WrongType {
                context: CTX,
                field: "impact_fx_location",
                expected: "string or null",
            })?;
            Some(
                parse_location(raw).ok_or_else(|| CombatError::UnknownEnumValue {
                    field: "impact_fx_location",
                    value: raw.to_owned(),
                })?,
            )
        }
    };
    let start_sound = obj.opt_id("start_sound")?;
    let knockback = parse_knockback(&mut obj)?;
    // The knockdown policy has its own named refusal: absence is the
    // adversarial case the spec calls out, never a silent default.
    let knockdown_policy = match obj.take("knockdown_policy") {
        None => return Err(CombatError::MissingKnockdownPolicy),
        Some(v) => {
            let raw = v.as_str().ok_or(CombatError::WrongType {
                context: CTX,
                field: "knockdown_policy",
                expected: "string",
            })?;
            parse_knockdown(raw).ok_or_else(|| CombatError::UnknownEnumValue {
                field: "knockdown_policy",
                value: raw.to_owned(),
            })?
        }
    };
    let stops_movement = obj.req_bool("stops_movement")?;
    let pause_after_frames = obj.req_frames("pause_after_frames")?;
    let allow_multiple_hits = obj.req_bool("allow_multiple_hits")?;
    let ground_attack = obj.req_bool("ground_attack")?;
    let friendly_fire = obj.req_bool("friendly_fire")?;
    let hits_destructibles = obj.req_bool("hits_destructibles")?;
    let environment_splash = obj.opt_id("environment_splash")?;
    let prefab_ref = obj.opt_id("prefab_ref")?;
    let fps = obj.req_count("fps")?;
    let telegraph = parse_telegraph(&mut obj)?;
    let hit_windows = parse_windows(&mut obj)?;
    let clip_ref = obj.req_id("clip_ref")?;
    let state_template_ref = obj.req_id("state_template_ref")?;
    let collider_set_ref = obj.req_id("collider_set_ref")?;
    let projectile = parse_projectile(&mut obj)?;
    obj.finish()?;

    let record = AttackRecord {
        id,
        kind,
        attack_type,
        collision_type,
        damage_type,
        damage_flags,
        target_location,
        receiver_look_location,
        reaction_cell,
        hp_damage,
        poise_damage,
        status_effects,
        hit_stun_frames,
        stamina_cost,
        cooldown_frames,
        defence_break,
        hitstop,
        shake,
        camera_shake,
        impact_sound,
        impact_fx,
        impact_fx_location,
        start_sound,
        knockback,
        knockdown_policy,
        stops_movement,
        pause_after_frames,
        allow_multiple_hits,
        ground_attack,
        friendly_fire,
        hits_destructibles,
        environment_splash,
        prefab_ref,
        fps,
        telegraph,
        hit_windows,
        clip_ref,
        state_template_ref,
        collider_set_ref,
        projectile,
    };
    validate_shape(&record)?;
    Ok(record)
}

/// Shape validation: everything decidable from the record alone.
/// Runs at parse time and again after lane compilation.
/// # Errors
///
/// Returns a [`CombatError`] naming the first violated shape invariant.
///
/// # Panics
///
/// Panics only if the phase sum was verified and then cannot be
/// re-derived — an internal invariant, unreachable on any input.
pub fn validate_shape(record: &AttackRecord) -> Result<(), CombatError> {
    if record.fps == 0 || record.fps > 240 {
        return Err(CombatError::ValueOutOfRange {
            field: "fps",
            value: i64::from(record.fps),
            min: 1,
            max: 240,
        });
    }
    match (record.kind, record.projectile) {
        (RecordKind::Projectile, None) => return Err(CombatError::MissingProjectileSpec),
        (RecordKind::Melee, Some(_)) => return Err(CombatError::UnexpectedProjectileSpec),
        _ => {}
    }
    if let Some(kb) = record.knockback {
        if kb.travel_frames == 0 {
            return Err(CombatError::KnockbackTravelZero);
        }
    }
    let t = record.effective_telegraph();
    let total = t.total_frames().ok_or(CombatError::PhaseOverflow {
        anticipation: t.anticipation_frames,
        active: t.active_frames,
        recovery: t.recovery_frames,
    })?;
    if total > crate::model::MAX_TOTAL_FRAMES {
        return Err(CombatError::PhaseOverflow {
            anticipation: t.anticipation_frames,
            active: t.active_frames,
            recovery: t.recovery_frames,
        });
    }
    let active_end = t.active_end().expect("total checked above");
    let mut previous_end = 0u32;
    for (index, window) in record.hit_windows.iter().enumerate() {
        if window.end_frame < window.start_frame {
            return Err(CombatError::WindowEndBeforeStart {
                start: window.start_frame,
                end: window.end_frame,
            });
        }
        if window.end_frame == window.start_frame {
            return Err(CombatError::EmptyWindow {
                start: window.start_frame,
            });
        }
        if index > 0 && window.start_frame < previous_end {
            return Err(CombatError::WindowsOutOfOrder { index });
        }
        if window.start_frame < t.anticipation_frames {
            return Err(CombatError::WindowStartsInAnticipation {
                window_start: window.start_frame,
                anticipation_frames: t.anticipation_frames,
            });
        }
        if window.end_frame > active_end {
            return Err(CombatError::WindowEndsAfterActive {
                window_end: window.end_frame,
                active_end,
            });
        }
        previous_end = window.end_frame;
    }
    Ok(())
}

/// Serialise a record in canonical `attack/1` form. For any document
/// `d` in canonical form, `serialize_attack(parse_attack(d)) == d`.
#[must_use]
pub fn serialize_attack(record: &AttackRecord) -> String {
    json::write(&attack_value(record))
}

/// The canonical JSON value of a record (field order is the format's).
#[allow(clippy::too_many_lines)] // linear field transcription, the mirror of parse_attack_value
#[must_use]
pub fn attack_value(record: &AttackRecord) -> Value {
    let mut e: Vec<(String, Value)> = Vec::new();
    let mut push = |key: &str, val: Value| e.push((key.to_owned(), val));
    push("format", s(FORMAT));
    push("id", s(&record.id));
    push("kind", s(record.kind.as_str()));
    push("attack_type", s(record.attack_type.as_str()));
    push("collision_type", s(record.collision_type.as_str()));
    push("damage_type", s(record.damage_type.as_str()));
    push(
        "damage_flags",
        Value::Array(record.damage_flags.iter().map(|f| s(f.as_str())).collect()),
    );
    push("target_location", s(record.target_location.as_str()));
    push(
        "receiver_look_location",
        s(record.receiver_look_location.as_str()),
    );
    push(
        "reaction_cell",
        Value::Object(vec![
            (
                "direction".into(),
                s(record.reaction_cell.direction.as_str()),
            ),
            ("severity".into(), s(record.reaction_cell.severity.as_str())),
        ]),
    );
    push("hp_damage", Value::Int(i64::from(record.hp_damage)));
    push("poise_damage", Value::Int(i64::from(record.poise_damage)));
    push(
        "status_effects",
        Value::Array(record.status_effects.iter().map(|x| s(x)).collect()),
    );
    push(
        "hit_stun_frames",
        Value::Int(i64::from(record.hit_stun_frames)),
    );
    push("stamina_cost", Value::Int(i64::from(record.stamina_cost)));
    push(
        "cooldown_frames",
        Value::Int(i64::from(record.cooldown_frames)),
    );
    push("defence_break", Value::Bool(record.defence_break));
    push(
        "hitstop",
        Value::Object(vec![
            (
                "speed_milli".into(),
                Value::Int(i64::from(record.hitstop.speed.0)),
            ),
            (
                "duration_frames".into(),
                Value::Int(i64::from(record.hitstop.duration_frames)),
            ),
        ]),
    );
    push("shake", shake_value(record.shake));
    push("camera_shake", shake_value(record.camera_shake));
    push("impact_sound", opt_s(record.impact_sound.as_deref()));
    push("impact_fx", opt_s(record.impact_fx.as_deref()));
    push(
        "impact_fx_location",
        record
            .impact_fx_location
            .map_or(Value::Null, |l| s(l.as_str())),
    );
    push("start_sound", opt_s(record.start_sound.as_deref()));
    push(
        "knockback",
        record.knockback.map_or(Value::Null, |kb| {
            Value::Object(vec![
                ("force_milli".into(), Value::Int(i64::from(kb.force.0))),
                (
                    "travel_frames".into(),
                    Value::Int(i64::from(kb.travel_frames)),
                ),
                ("x_only".into(), Value::Bool(kb.x_only)),
            ])
        }),
    );
    push("knockdown_policy", s(record.knockdown_policy.as_str()));
    push("stops_movement", Value::Bool(record.stops_movement));
    push(
        "pause_after_frames",
        Value::Int(i64::from(record.pause_after_frames)),
    );
    push(
        "allow_multiple_hits",
        Value::Bool(record.allow_multiple_hits),
    );
    push("ground_attack", Value::Bool(record.ground_attack));
    push("friendly_fire", Value::Bool(record.friendly_fire));
    push("hits_destructibles", Value::Bool(record.hits_destructibles));
    push(
        "environment_splash",
        opt_s(record.environment_splash.as_deref()),
    );
    push("prefab_ref", opt_s(record.prefab_ref.as_deref()));
    push("fps", Value::Int(i64::from(record.fps)));
    push(
        "telegraph",
        record.telegraph.map_or(Value::Null, |t| {
            Value::Object(vec![
                (
                    "anticipation_frames".into(),
                    Value::Int(i64::from(t.anticipation_frames)),
                ),
                (
                    "active_frames".into(),
                    Value::Int(i64::from(t.active_frames)),
                ),
                (
                    "recovery_frames".into(),
                    Value::Int(i64::from(t.recovery_frames)),
                ),
                (
                    "hit_reaction_frames".into(),
                    Value::Int(i64::from(t.hit_reaction_frames)),
                ),
            ])
        }),
    );
    push(
        "hit_windows",
        Value::Array(
            record
                .hit_windows
                .iter()
                .map(|w| {
                    Value::Object(vec![
                        ("start_frame".into(), Value::Int(i64::from(w.start_frame))),
                        ("end_frame".into(), Value::Int(i64::from(w.end_frame))),
                        ("hitbox_preset".into(), s(&w.hitbox_preset)),
                    ])
                })
                .collect(),
        ),
    );
    push("clip_ref", s(&record.clip_ref));
    push("state_template_ref", s(&record.state_template_ref));
    push("collider_set_ref", s(&record.collider_set_ref));
    push(
        "projectile",
        record.projectile.map_or(Value::Null, |p| {
            Value::Object(vec![
                ("speed_milli".into(), Value::Int(i64::from(p.speed.0))),
                (
                    "lifetime_frames".into(),
                    Value::Int(i64::from(p.lifetime_frames)),
                ),
                ("max_hits".into(), Value::Int(i64::from(p.max_hits))),
            ])
        }),
    );
    Value::Object(e)
}

fn s(text: &str) -> Value {
    Value::Str(text.to_owned())
}

fn opt_s(text: Option<&str>) -> Value {
    text.map_or(Value::Null, s)
}

fn shake_value(shake: Shake) -> Value {
    Value::Object(vec![
        (
            "intensity_milli".into(),
            Value::Int(i64::from(shake.intensity.0)),
        ),
        (
            "duration_frames".into(),
            Value::Int(i64::from(shake.duration_frames)),
        ),
    ])
}

fn parse_flags(obj: &mut Obj) -> Result<Vec<DamageFlag>, CombatError> {
    let items = obj.req_array("damage_flags")?;
    let mut flags: Vec<DamageFlag> = Vec::new();
    for item in &items {
        let raw = item.as_str().ok_or(CombatError::WrongType {
            context: CTX,
            field: "damage_flags",
            expected: "string",
        })?;
        let flag = parse_flag(raw).ok_or_else(|| CombatError::UnknownEnumValue {
            field: "damage_flags",
            value: raw.to_owned(),
        })?;
        if flags.contains(&flag) {
            return Err(CombatError::DuplicateListEntry {
                field: "damage_flags",
                value: raw.to_owned(),
            });
        }
        flags.push(flag);
    }
    flags.sort();
    Ok(flags)
}

fn parse_id_list(
    obj: &mut Obj,
    field: &'static str,
    max: usize,
) -> Result<Vec<String>, CombatError> {
    let items = obj.req_array(field)?;
    if items.len() > max {
        return Err(CombatError::TooManyEntries {
            field,
            count: items.len(),
            max,
        });
    }
    let mut out: Vec<String> = Vec::new();
    for item in &items {
        let raw = item.as_str().ok_or(CombatError::WrongType {
            context: CTX,
            field,
            expected: "string",
        })?;
        if raw.is_empty() || raw.len() > crate::model::MAX_ID_BYTES {
            return Err(CombatError::IdTooLong {
                field,
                bytes: raw.len(),
            });
        }
        if out.iter().any(|x| x == raw) {
            return Err(CombatError::DuplicateListEntry {
                field,
                value: raw.to_owned(),
            });
        }
        out.push(raw.to_owned());
    }
    Ok(out)
}

fn parse_reaction(obj: &mut Obj) -> Result<ReactionCell, CombatError> {
    let value = obj.req_object("reaction_cell")?;
    let mut cell = Obj::new("attack/1.reaction_cell", &value)?;
    let direction = cell.req_enum("direction", parse_direction)?;
    let severity = cell.req_enum("severity", parse_severity)?;
    cell.finish()?;
    Ok(ReactionCell {
        direction,
        severity,
    })
}

fn parse_hitstop(obj: &mut Obj) -> Result<Hitstop, CombatError> {
    let value = obj.req_object("hitstop")?;
    let mut sub = Obj::new("attack/1.hitstop", &value)?;
    let speed = sub.req_milli("speed_milli")?;
    let duration_frames = sub.req_frames("duration_frames")?;
    sub.finish()?;
    if speed < Milli::ZERO {
        return Err(CombatError::NegativeValue {
            field: "hitstop.speed_milli",
            value: i64::from(speed.0),
        });
    }
    Ok(Hitstop {
        speed,
        duration_frames,
    })
}

fn parse_shake(obj: &mut Obj, field: &'static str) -> Result<Shake, CombatError> {
    let value = obj.req_object(field)?;
    let mut sub = Obj::new("attack/1.shake", &value)?;
    let intensity = sub.req_milli("intensity_milli")?;
    let duration_frames = sub.req_frames("duration_frames")?;
    sub.finish()?;
    Ok(Shake {
        intensity,
        duration_frames,
    })
}

fn parse_knockback(obj: &mut Obj) -> Result<Option<Knockback>, CombatError> {
    match obj.opt_object("knockback")? {
        None => Ok(None),
        Some(value) => {
            let mut sub = Obj::new("attack/1.knockback", &value)?;
            let force = sub.req_milli("force_milli")?;
            let travel_frames = sub.req_frames("travel_frames")?;
            let x_only = sub.req_bool("x_only")?;
            sub.finish()?;
            Ok(Some(Knockback {
                force,
                travel_frames,
                x_only,
            }))
        }
    }
}

fn parse_telegraph(obj: &mut Obj) -> Result<Option<Telegraph>, CombatError> {
    match obj.take("telegraph") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let mut sub = Obj::new("attack/1.telegraph", &value)?;
            let anticipation_frames = sub.req_frames("anticipation_frames")?;
            let active_frames = sub.req_frames("active_frames")?;
            let recovery_frames = sub.req_frames("recovery_frames")?;
            let hit_reaction_frames = sub.req_frames("hit_reaction_frames")?;
            sub.finish()?;
            Ok(Some(Telegraph {
                anticipation_frames,
                active_frames,
                recovery_frames,
                hit_reaction_frames,
            }))
        }
    }
}

fn parse_windows(obj: &mut Obj) -> Result<Vec<HitWindow>, CombatError> {
    let items = obj.req_array("hit_windows")?;
    if items.len() > MAX_WINDOWS {
        return Err(CombatError::TooManyEntries {
            field: "hit_windows",
            count: items.len(),
            max: MAX_WINDOWS,
        });
    }
    let mut windows = Vec::new();
    for item in &items {
        let mut sub = Obj::new("attack/1.hit_windows[]", item)?;
        let start_frame = sub.req_frames("start_frame")?;
        let end_frame = sub.req_frames("end_frame")?;
        let hitbox_preset = sub.req_id("hitbox_preset")?;
        sub.finish()?;
        windows.push(HitWindow {
            start_frame,
            end_frame,
            hitbox_preset,
        });
    }
    Ok(windows)
}

fn parse_projectile(obj: &mut Obj) -> Result<Option<ProjectileSpec>, CombatError> {
    match obj.opt_object("projectile")? {
        None => Ok(None),
        Some(value) => {
            let mut sub = Obj::new("attack/1.projectile", &value)?;
            let speed = sub.req_milli("speed_milli")?;
            let lifetime_frames = sub.req_frames("lifetime_frames")?;
            let max_hits = sub.req_count("max_hits")?;
            sub.finish()?;
            Ok(Some(ProjectileSpec {
                speed,
                lifetime_frames,
                max_hits,
            }))
        }
    }
}

fn parse_kind(raw: &str) -> Option<RecordKind> {
    match raw {
        "melee" => Some(RecordKind::Melee),
        "projectile" => Some(RecordKind::Projectile),
        _ => None,
    }
}

fn parse_attack_type(raw: &str) -> Option<AttackType> {
    match raw {
        "strike" => Some(AttackType::Strike),
        "sweep" => Some(AttackType::Sweep),
        "projectile" => Some(AttackType::Projectile),
        "grab" => Some(AttackType::Grab),
        "collision" => Some(AttackType::Collision),
        "environment" => Some(AttackType::Environment),
        _ => None,
    }
}

fn parse_collision_type(raw: &str) -> Option<CollisionType> {
    match raw {
        "weapon" => Some(CollisionType::Weapon),
        "body" => Some(CollisionType::Body),
        "projectile" => Some(CollisionType::Projectile),
        "zone" => Some(CollisionType::Zone),
        _ => None,
    }
}

fn parse_damage_type(raw: &str) -> Option<DamageType> {
    match raw {
        "blunt" => Some(DamageType::Blunt),
        "slash" => Some(DamageType::Slash),
        "pierce" => Some(DamageType::Pierce),
        "energy" => Some(DamageType::Energy),
        "none" => Some(DamageType::None),
        _ => None,
    }
}

fn parse_flag(raw: &str) -> Option<DamageFlag> {
    DamageFlag::ALL.iter().copied().find(|f| f.as_str() == raw)
}

fn parse_location(raw: &str) -> Option<BodyLocation> {
    match raw {
        "any" => Some(BodyLocation::Any),
        "front" => Some(BodyLocation::Front),
        "back" => Some(BodyLocation::Back),
        "head" => Some(BodyLocation::Head),
        "torso" => Some(BodyLocation::Torso),
        "legs" => Some(BodyLocation::Legs),
        _ => None,
    }
}

fn parse_direction(raw: &str) -> Option<ReactionDirection> {
    match raw {
        "any" => Some(ReactionDirection::Any),
        "front" => Some(ReactionDirection::Front),
        "back" => Some(ReactionDirection::Back),
        _ => None,
    }
}

fn parse_severity(raw: &str) -> Option<ReactionSeverity> {
    match raw {
        "light" => Some(ReactionSeverity::Light),
        "heavy" => Some(ReactionSeverity::Heavy),
        "launch" => Some(ReactionSeverity::Launch),
        "knockdown" => Some(ReactionSeverity::Knockdown),
        _ => None,
    }
}

fn parse_knockdown(raw: &str) -> Option<KnockdownPolicy> {
    match raw {
        "never" => Some(KnockdownPolicy::Never),
        "always" => Some(KnockdownPolicy::Always),
        "conditional" => Some(KnockdownPolicy::Conditional),
        _ => None,
    }
}

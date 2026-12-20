//! Lane L1 gate battery for the frozen spec (`sprite-motion/1`):
//! the design's headline bounds, exercised against the adopted
//! core. Upstream groups B4/F are ported in `battery.rs`; this file
//! adds their post-freeze forms plus the freeze discipline itself
//! (refusals by name, twin-run byte-identity, hash integrity).
//!
//! Sentinel discipline: `freeze_document_is_byte_identical_across_runs`
//! is the must-pass fixture; the tamper and refusal tests are the
//! must-fail fixtures. A run where either side misbehaves is
//! invalid, not failed.

use sprite_motion_core::animal::animal_examples;
use sprite_motion_core::frozen::{
    self, ClipSource, FrozenClip, PoseExt, RigKind, freeze_clip, freeze_document, frozen_hash,
    parse_frozen, thaw_to_candidate,
};
use sprite_motion_core::geom::{distance, wrap};
use sprite_motion_core::pose::{
    Clip, PARENTS, Pose, between, example, examples, make_clip, rest, solve, stance,
};

/// Every preset clip, human and animal, is a freeze must-pass
/// fixture: freeze, document, parse, and the spec hash must agree
/// at every step.
fn all_presets() -> Vec<Clip> {
    let mut clips = examples();
    clips.extend(animal_examples());
    clips
}

#[test]
fn freeze_presets_round_trip_within_half_a_quantum() {
    let half = 0.5 / 1000.0 + 1e-9;
    for clip in all_presets() {
        let frozen = freeze_clip(&clip).unwrap_or_else(|e| panic!("freeze {}: {e}", clip.name));
        let parsed = parse_frozen(&freeze_document(&frozen))
            .unwrap_or_else(|e| panic!("parse {}: {e}", clip.name));
        assert_eq!(parsed, frozen, "round trip {}", clip.name);
        let thawed = thaw_to_candidate(&parsed);
        assert_eq!(thawed.frames.len(), clip.frames.len());
        for (before, after) in clip.frames.iter().zip(thawed.frames.iter()) {
            assert_eq!(before.len(), after.len(), "layout {}", clip.name);
            for (channel, (&b, &a)) in before.iter().zip(after.iter()).enumerate() {
                let is_angle = !(channel < 2
                    || (channel == 22 && (before.len() == 23 || before.len() == 24))
                    || (before.len() == 24 && channel == 23));
                let drift = if is_angle {
                    wrap(a - b).abs()
                } else {
                    (a - b).abs()
                };
                assert!(
                    drift <= half,
                    "{} channel {channel} drifted {drift}",
                    clip.name
                );
            }
        }
    }
}

#[test]
fn frozen_kinds_sources_and_extensions() {
    let people = examples();
    let idle = freeze_clip(&people[0]).expect("idle freezes");
    assert_eq!(idle.kind, RigKind::Human19);
    assert_eq!(idle.source, ClipSource::Authored);
    assert!(matches!(idle.frames[0].ext, PoseExt::Cel { .. }));
    let walk_clip = make_clip("Walk", 24.0, vec![example("Walk", 0, 18)]);
    let walk = freeze_clip(&walk_clip).expect("walk frame freezes");
    assert!(matches!(walk.frames[0].ext, PoseExt::Stride { .. }));
    // A cel pose built on the Walk generator retains its stride
    // amount beneath the cel id, and freezing keeps it.
    let cel_walk = freeze_clip(&people[1]).expect("cel walk freezes");
    let PoseExt::Cel { stride, cel, .. } = cel_walk.frames[3].ext else {
        panic!("cel walk carries a cel extension");
    };
    assert_eq!(stride, 780);
    assert_eq!(cel, 13);
    let animals = animal_examples();
    let animal = freeze_clip(&animals[0]).expect("animal freezes");
    assert_eq!(animal.kind, RigKind::Animal23);
    assert!(matches!(animal.frames[0].ext, PoseExt::AnimalTail(_)));
    let mut tracked = make_clip("take", 30.0, vec![rest()]);
    tracked.source = Some("video".to_string());
    let frozen = freeze_clip(&tracked).expect("tracked freezes");
    assert_eq!(frozen.source, ClipSource::TrackedVideo);
    assert_eq!(frozen.fps_milli, 30_000);
}

/// Post-freeze form of upstream B4: bone lengths under FK on the
/// thawed frozen poses are exact — rotation-only FK preserves bind
/// lengths for any angles, so the bound is float noise, far inside
/// the design's "exact within quantum" requirement. One parity
/// exception, upstream's own semantics: the stride-view projection
/// (census A08) deliberately foreshortens the transverse bind
/// offsets of the shoulder/hip joints themselves (3, 7 at half
/// factor; 11, 15 at full), so on a strided pose those four
/// offsets are exempt — every limb segment distal to them stays
/// exact, which is what A08's "lengths stay rigid" covers.
#[test]
fn frozen_bone_lengths_are_exact_under_fk() {
    let rig = stance();
    for clip in all_presets() {
        if clip.frames[0].len() == 25 {
            continue; // animal FK is the animal module's gate (battery H5)
        }
        let frozen = freeze_clip(&clip).expect("freeze");
        let thawed = thaw_to_candidate(&frozen);
        for pose in &thawed.frames {
            let strided = pose.len() >= 23 && pose[22] > 0.0;
            let solved = solve(&rig, pose, 1200.0);
            for k in 1..19 {
                if strided && [3, 7, 11, 15].contains(&k) {
                    continue;
                }
                let j = PARENTS[k];
                let solved_len = distance(solved[j], solved[k]);
                let bind_len = distance(rig[j], rig[k]);
                assert!(
                    (solved_len - bind_len).abs() < 1e-9,
                    "{} joint {k}: {solved_len} vs {bind_len}",
                    clip.name
                );
            }
        }
    }
}

/// Post-freeze form of upstream F1: the ±pi seam clip still
/// interpolates across the seam after quantisation, within the
/// upstream tolerance plus half a quantum.
#[test]
// Frame indices here are tiny (< 8), exactly representable in f64.
#[allow(clippy::cast_precision_loss)]
fn frozen_seam_interpolation_stays_exact() {
    let frames: Vec<Pose> = [3.0, 3.1, -3.1, -3.0]
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let mut p = rest();
            p[0] = i as f64 * 0.02;
            p[4] = v;
            p
        })
        .collect();
    let clip = make_clip("seam", 12.0, frames);
    let frozen = freeze_clip(&clip).expect("seam clip freezes");
    let thawed = thaw_to_candidate(&frozen);
    let tween = between(&thawed, 1, 0.5, false);
    assert!(
        (tween[4].abs() - std::f64::consts::PI).abs() < 0.001 + 0.0005,
        "seam after freeze: {}",
        tween[4]
    );
    assert!((tween[0] - 0.03).abs() < 0.001, "root stays linear");
}

/// The determinism sentinel (must-pass): the same frozen clip
/// documents byte-identically twice, and a parsed document
/// re-documents to the same bytes.
#[test]
fn freeze_document_is_byte_identical_across_runs() {
    for clip in all_presets() {
        let frozen = freeze_clip(&clip).expect("freeze");
        let first = freeze_document(&frozen);
        let second = freeze_document(&frozen);
        assert_eq!(first, second, "twin run {}", clip.name);
        let parsed = parse_frozen(&first).expect("parse");
        assert_eq!(freeze_document(&parsed), first, "re-document {}", clip.name);
        assert_eq!(frozen_hash(&parsed), frozen_hash(&frozen));
    }
}

/// The integrity sentinel (must-fail): tampering with a frozen
/// document after the hash was stamped is refused on read — both
/// by editing a frame value under the recorded hash and by
/// forging the recorded hash itself.
#[test]
fn tampered_frozen_document_is_refused() {
    let clip = make_clip("take", 24.0, vec![example("Run", 3, 14)]);
    let frozen = freeze_clip(&clip).expect("freeze");
    let mut value = frozen::frozen_document_value(&frozen);
    let sprite_motion_core::json::Value::Obj(pairs) = &mut value else {
        panic!("document is an object");
    };
    for (key, field) in pairs.iter_mut() {
        if key == "frames" {
            let sprite_motion_core::json::Value::Arr(frames) = field else {
                panic!("frames is an array");
            };
            let sprite_motion_core::json::Value::Arr(channels) = &mut frames[0] else {
                panic!("frame is an array");
            };
            channels[4] = sprite_motion_core::json::Value::Num(999.0);
        }
    }
    let error = frozen::frozen_from_value(&value).unwrap_err();
    assert!(
        error.to_string().contains("freeze hash mismatch"),
        "frame tamper verdict: {error}"
    );

    let document = freeze_document(&frozen);
    let hash = frozen_hash(&frozen);
    let forged: String = hash
        .chars()
        .enumerate()
        .map(|(index, ch)| {
            if index == 0 {
                if ch == '0' { '1' } else { '0' }
            } else {
                ch
            }
        })
        .collect();
    let tampered = document.replacen(&hash, &forged, 1);
    assert_ne!(tampered, document);
    let error = parse_frozen(&tampered).unwrap_err();
    assert!(
        error.to_string().contains("freeze hash mismatch"),
        "hash tamper verdict: {error}"
    );
}

/// Every freeze refusal fires by name on its adversarial fixture.
#[test]
fn freeze_refusals_fire_by_name() {
    let cases: Vec<(Clip, &str)> = vec![
        (make_clip("empty", 24.0, vec![]), "no frames"),
        (
            {
                let mut c = make_clip("blend", 24.0, vec![rest(), rest(), rest()]);
                c.blend = 2;
                c
            },
            "blend exceeds half the trim window",
        ),
        (
            {
                let mut c = make_clip("window", 24.0, vec![rest(), rest()]);
                c.end = 5;
                c
            },
            "trim window lies outside the frames",
        ),
        (
            {
                let mut p = rest();
                p[4] = f64::NAN;
                make_clip("nan", 24.0, vec![p])
            },
            "not finite",
        ),
        (
            {
                let mut p = rest();
                p[0] = 4.5;
                make_clip("root", 24.0, vec![p])
            },
            "outside [-4, 4]",
        ),
        (
            {
                let mut p = rest();
                p.push(0.0);
                p.push(1.5);
                make_clip("stride", 24.0, vec![p])
            },
            "stride channel",
        ),
        (
            {
                let mut p = sprite_motion_core::pose::cel_pose(3);
                p[23] = 0.4;
                make_clip("cel", 10.0, vec![p])
            },
            "off the id grid",
        ),
        (
            {
                let mut c = make_clip("source", 24.0, vec![rest()]);
                c.source = Some("drone".to_string());
                c
            },
            "unknown clip source",
        ),
        (
            make_clip("fps", 0.0, vec![rest()]),
            "fps lies outside (0, 240]",
        ),
        (
            {
                let short = rest();
                let mut long = rest();
                long.push(0.0);
                make_clip("mixed", 24.0, vec![short, long])
            },
            "disagree on channel count",
        ),
    ];
    for (clip, needle) in cases {
        let error = freeze_clip(&clip).unwrap_err();
        assert!(
            error.to_string().contains(needle),
            "{}: expected refusal naming `{needle}`, got `{error}`",
            clip.name
        );
    }
}

/// A frozen document whose window or hash fields were edited after
/// the fact fails the frozen form's own validation on read.
#[test]
fn frozen_document_validation_refuses_bad_windows() {
    let clip = make_clip("take", 24.0, vec![rest(), rest(), rest()]);
    let frozen: FrozenClip = freeze_clip(&clip).expect("freeze");
    let mut value = frozen::frozen_document_value(&frozen);
    let sprite_motion_core::json::Value::Obj(pairs) = &mut value else {
        panic!("document is an object");
    };
    for (key, field) in pairs.iter_mut() {
        if key == "end" {
            *field = sprite_motion_core::json::Value::Num(9.0);
        }
    }
    let error = frozen::frozen_from_value(&value).unwrap_err();
    assert!(
        error.to_string().contains("trim window"),
        "window verdict: {error}"
    );
}

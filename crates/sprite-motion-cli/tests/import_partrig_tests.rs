//! Lane S1 Phase B battery: the PartRig importer over synthetic
//! fathom joined-values envelopes — the boyActions control gate,
//! loop-length resolution (Q2), and drift carried as named
//! refusals (Q3).

use sprite_motion_cli::import_partrig::run_import;
use sprite_motion_core::json::{self, Value};
use sprite_motion_core::partrig::{parse_frozen_pose, parse_reaction_table};

fn r4(value: f32) -> Value {
    Value::Obj(vec![(
        "@r4".to_string(),
        Value::Str(format!("{:08x}", value.to_bits())),
    )])
}

fn vec3(x: f32, y: f32, z: f32) -> Value {
    Value::Obj(vec![
        ("x".to_string(), r4(x)),
        ("y".to_string(), r4(y)),
        ("z".to_string(), r4(z)),
    ])
}

fn keyframe(phase: f32, ease: f32) -> Value {
    Value::Obj(vec![
        ("ease".to_string(), r4(ease)),
        ("easeBack".to_string(), r4(0.0)),
        ("localEulerAngles".to_string(), vec3(0.0, 0.0, 0.0)),
        ("localPosition".to_string(), vec3(0.0, 0.0, 0.0)),
        ("localScale".to_string(), vec3(0.0, 0.0, 1.0)),
        ("phase".to_string(), r4(phase)),
        ("uvX".to_string(), Value::Num(0.0)),
        ("uvY".to_string(), Value::Num(0.0)),
    ])
}

fn part(part_id: i32, label: &str, keys: Vec<Value>) -> Value {
    Value::Obj(vec![
        ("animated".to_string(), Value::Bool(true)),
        ("keyframes".to_string(), Value::Arr(keys)),
        ("label".to_string(), Value::Str(label.to_string())),
        ("loopLengthOverride".to_string(), r4(0.0)),
        ("partId".to_string(), Value::Num(f64::from(part_id))),
        ("trackType".to_string(), Value::Num(0.0)),
        ("uvIntervalX".to_string(), Value::Num(64.0)),
        ("uvIntervalY".to_string(), Value::Num(64.0)),
    ])
}

fn boy_action(name: &str) -> Value {
    let ids: Vec<i32> = (1001..=1010).chain(2001..=2010).collect();
    let parts: Vec<Value> = ids
        .iter()
        .map(|&id| {
            part(
                id,
                &format!("boy{id}"),
                vec![keyframe(0.0, 1.0), keyframe(0.5, 1.0), keyframe(1.0, 1.0)],
            )
        })
        .collect();
    Value::Obj(vec![
        ("actionName".to_string(), Value::Str(name.to_string())),
        ("parts".to_string(), Value::Arr(parts)),
    ])
}

fn pose(female_loop: f32, extra_clip_keys: Vec<Value>) -> Value {
    let mut clip_keys = vec![keyframe(0.0, 1.0), keyframe(1.0, 1.0)];
    clip_keys.extend(extra_clip_keys);
    let values = Value::Obj(vec![
        ("boyLoopLength".to_string(), r4(1000.0)),
        (
            "boyActions".to_string(),
            Value::Arr(vec![boy_action("stand"), boy_action("down")]),
        ),
        (
            "clips".to_string(),
            Value::Arr(vec![Value::Obj(vec![
                ("durationFrames".to_string(), Value::Num(200.0)),
                ("editorAnchorT".to_string(), r4(0.0)),
                (
                    "events".to_string(),
                    Value::Arr(vec![Value::Obj(vec![
                        ("param".to_string(), Value::Str("p".to_string())),
                        ("phase".to_string(), r4(0.0)),
                        ("type".to_string(), Value::Num(4.0)),
                        ("volume".to_string(), r4(1.0)),
                    ])]),
                ),
                ("name".to_string(), Value::Str("react".to_string())),
                (
                    "parts".to_string(),
                    Value::Arr(vec![part(1, "Body", clip_keys)]),
                ),
            ])]),
        ),
        (
            "eventTracks".to_string(),
            Value::Arr(vec![Value::Obj(vec![
                ("clock".to_string(), Value::Num(1.0)),
                (
                    "keys".to_string(),
                    Value::Arr(vec![Value::Obj(vec![
                        ("param".to_string(), Value::Str(String::new())),
                        ("phase".to_string(), r4(0.5)),
                        ("type".to_string(), Value::Num(1.0)),
                        ("volume".to_string(), r4(1.0)),
                    ])]),
                ),
                ("label".to_string(), Value::Str("events".to_string())),
            ])]),
        ),
        ("femaleLoopLength".to_string(), r4(female_loop)),
        ("flipY".to_string(), Value::Bool(false)),
        (
            "parts".to_string(),
            Value::Arr(vec![
                part(1, "Body", vec![keyframe(0.0, 1.0)]),
                part(2, "FBody", vec![keyframe(0.0, 1.0)]),
            ]),
        ),
        ("poseName".to_string(), Value::Str("pose-a".to_string())),
        (
            "reactionBindings".to_string(),
            Value::Arr(vec![Value::Obj(vec![
                ("clipName".to_string(), Value::Str("react".to_string())),
                ("trigger".to_string(), Value::Str("trig".to_string())),
            ])]),
        ),
    ]);
    Value::Obj(vec![
        (
            "class".to_string(),
            Value::Str("Assembly-CSharp:.SexPoseData".to_string()),
        ),
        (
            "file".to_string(),
            Value::Str("resources.assets".to_string()),
        ),
        ("path_id".to_string(), Value::Num(8602.0)),
        ("values".to_string(), values),
    ])
}

fn envelope(pose_value: Value) -> String {
    json::write_compact(&Value::Arr(vec![pose_value]))
}

#[test]
fn import_clean_pose_control_gate_exact() {
    let outcome = run_import(&envelope(pose(1000.0, vec![]))).expect("import");
    let names: Vec<&str> = outcome.files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["pose-8602.json", "reactions-8602.json"]);
    let totals = outcome.report.get("totals").expect("totals");
    assert_eq!(
        totals.get("refusals").and_then(Value::as_f64),
        Some(0.0),
        "clean fixture must carry no refusals"
    );
    let pose_report = &outcome
        .report
        .get("poses")
        .and_then(Value::as_arr)
        .expect("poses array")[0];
    let control = pose_report
        .get("boy_actions_control")
        .expect("control block");
    assert_eq!(control.get("exact").and_then(Value::as_bool), Some(true));
    // 2 actions x 20 parts x 3 keys.
    assert_eq!(
        control.get("checked_keys").and_then(Value::as_f64),
        Some(120.0)
    );
    // The frozen pose document parses and re-validates.
    let frozen = parse_frozen_pose(&outcome.files[0].1).expect("parse frozen pose");
    assert_eq!(frozen.clips.len(), 4); // base-female, 2 actions, 1 reaction (no boy parts in parts[])
    let boy = frozen
        .clips
        .iter()
        .find(|c| c.name == "stand")
        .expect("boy action clip");
    assert_eq!(boy.tracks.len(), 20);
    assert!(boy.tracks.iter().all(|t| t.keys.len() == 3));
    assert_eq!(boy.clock.tick_length, 1000);
    // Serialized femaleLoopLength 1000 governs over the 628 fallback.
    let female = frozen
        .clips
        .iter()
        .find(|c| c.name == "base-female")
        .expect("base female clip");
    assert_eq!(female.clock.tick_length, 1000);
    // The flip link was derived from the F-prefixed label.
    let fbody = frozen
        .sheet
        .parts
        .iter()
        .find(|p| p.name == "FBody")
        .expect("FBody part");
    assert_eq!(fbody.flip_of.as_deref(), Some("Body"));
    // The reaction table parses.
    let table = parse_reaction_table(&outcome.files[1].1).expect("parse reactions");
    assert_eq!(
        table.bindings,
        vec![("trig".to_string(), "react".to_string())]
    );
}

#[test]
fn import_loop_fallback_when_serialized_unset() {
    let outcome = run_import(&envelope(pose(0.0, vec![]))).expect("import");
    let frozen = parse_frozen_pose(&outcome.files[0].1).expect("parse");
    let female = frozen
        .clips
        .iter()
        .find(|c| c.name == "base-female")
        .expect("base female");
    assert_eq!(female.clock.tick_length, 628, "Q2 fallback");
}

#[test]
fn import_carries_drift_as_named_refusals() {
    // One key with a drifted phase (~1.38e27, the Q3 case) and one
    // with a NaN position: both keys dropped, both named.
    let mut drift_phase = keyframe(0.0, 1.0);
    if let Value::Obj(pairs) = &mut drift_phase {
        for (k, v) in pairs.iter_mut() {
            if k == "phase" {
                *v = r4(1.38e27);
            }
        }
    }
    let mut nan_pos = keyframe(0.5, 1.0);
    if let Value::Obj(pairs) = &mut nan_pos {
        for (k, v) in pairs.iter_mut() {
            if k == "localPosition" {
                *v = vec3(f32::NAN, 0.0, 0.0);
            }
        }
    }
    let outcome = run_import(&envelope(pose(1000.0, vec![drift_phase, nan_pos])))
        .expect("import must succeed with refusals carried");
    let refusals = outcome
        .report
        .get("refusals")
        .and_then(Value::as_arr)
        .expect("refusals array");
    assert_eq!(refusals.len(), 2, "refusals: {refusals:?}");
    let fields: Vec<&str> = refusals
        .iter()
        .map(|r| r.get("field").and_then(Value::as_str).unwrap_or(""))
        .collect();
    assert!(fields.contains(&"phase"), "{fields:?}");
    assert!(fields.contains(&"localPosition.0"), "{fields:?}");
    for refusal in refusals {
        assert_eq!(refusal.get("clip").and_then(Value::as_str), Some("react"));
        assert!(
            refusal
                .get("detector")
                .and_then(Value::as_str)
                .is_some_and(|d| !d.is_empty())
        );
    }
    // The surviving frozen reaction clip keeps only the clean keys.
    let frozen = parse_frozen_pose(&outcome.files[0].1).expect("parse");
    let react = frozen
        .clips
        .iter()
        .find(|c| c.name == "react")
        .expect("reaction clip");
    assert_eq!(react.tracks[0].keys.len(), 2);
}

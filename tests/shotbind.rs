//! Q1 gate (anime-studio quality plan, 2026-12-25): the shot
//! execution binding. A 3-shot scene with one shot per route
//! compiles end-to-end from shot records alone; the document is
//! byte-identical across two compiles; the measured drawing
//! count per shot equals the declared count; the frame schedule
//! carries the route annotations; and every refusal fires by
//! name. Fixture values are synthetic.

use lumen::shotbind::{ShotDef, ShotExecuteReq, ShotKey, execute_scene};
use lumen::timing::HoldSpan;
use serde_json::Value;

fn span(drawing: u32, from_frame: u32, frames: u32) -> HoldSpan {
    HoldSpan {
        drawing,
        from_frame,
        frames,
        role: None,
    }
}

fn key(kind: &str, drawing: Option<u32>) -> ShotKey {
    ShotKey {
        kind: kind.to_string(),
        drawing,
    }
}

/// The gate scene: one shot per route.
/// - "hit" (layered_code): the canonical 34-frame hit timing,
///   five drawings.
/// - "talk" (spec_timeline): a 12-frame mouth cycle on threes,
///   three distinct drawings, keys first/extreme/last.
/// - "wide" (stage3d): an 8-frame layout shot, two drawings.
fn gate_scene() -> ShotExecuteReq {
    ShotExecuteReq {
        shots: vec![
            ShotDef {
                id: "hit".to_string(),
                route: "layered_code".to_string(),
                identity_ref: "keeper/hero".to_string(),
                frames: 34,
                drawings: 5,
                keys: vec![],
                holds: vec![
                    span(1, 0, 8),
                    span(2, 8, 1),
                    span(3, 9, 2),
                    span(4, 11, 6),
                    span(5, 17, 17),
                ],
            },
            ShotDef {
                id: "talk".to_string(),
                route: "spec_timeline".to_string(),
                identity_ref: "keeper/hero".to_string(),
                frames: 12,
                drawings: 3,
                keys: vec![
                    key("first", Some(1)),
                    key("extreme", Some(3)),
                    key("last", Some(2)),
                ],
                holds: vec![span(1, 0, 3), span(2, 3, 3), span(3, 6, 3), span(2, 9, 3)],
            },
            ShotDef {
                id: "wide".to_string(),
                route: "stage3d".to_string(),
                identity_ref: "keeper/hero".to_string(),
                frames: 8,
                drawings: 2,
                keys: vec![],
                holds: vec![span(1, 0, 5), span(2, 5, 3)],
            },
        ],
    }
}

fn compile(req: &ShotExecuteReq) -> Value {
    execute_scene(req).expect("the gate scene compiles")
}

fn document(report: &Value) -> Value {
    let text = report["document"].as_str().expect("document text");
    serde_json::from_str(text).expect("the document is JSON")
}

#[test]
fn three_route_scene_compiles_with_measured_counts_equal_to_declared() {
    let report = compile(&gate_scene());
    assert_eq!(report["format"], "shot-execution/1");
    let doc = document(&report);
    assert_eq!(doc["format"], "shot-execution/1");
    let shots = doc["shots"].as_array().expect("shot rows");
    assert_eq!(shots.len(), 3);
    for (row, declared) in shots.iter().zip([5, 3, 2]) {
        assert_eq!(
            row["drawings_measured"].as_u64().expect("measured count"),
            declared,
            "measured must equal declared for shot {}",
            row["id"]
        );
    }
    assert_eq!(doc["totals"]["shots"], 3);
    assert_eq!(doc["totals"]["frames"], 54);
    assert_eq!(doc["totals"]["drawings_measured"], 10);
    assert_eq!(report["summary"]["frames"], 54);
}

#[test]
fn twin_compiles_are_byte_identical() {
    let first = compile(&gate_scene());
    let second = compile(&gate_scene());
    assert_eq!(first["document"], second["document"]);
    assert_eq!(first["sha256"], second["sha256"]);
    let digest = first["sha256"].as_str().expect("sha256 text");
    assert_eq!(digest.len(), 64);
}

#[test]
fn frame_schedule_is_continuous_and_annotated_by_route() {
    let report = compile(&gate_scene());
    let doc = document(&report);
    let frames = doc["frames"].as_array().expect("frame rows");
    assert_eq!(frames.len(), 54);
    for (position, row) in frames.iter().enumerate() {
        assert_eq!(
            row["frame"].as_u64().expect("global frame"),
            position as u64,
            "global frame indices are continuous"
        );
    }
    // layered_code: every frame of "hit" is a layer-stack frame.
    let hit = &frames[0..34];
    assert!(hit.iter().all(|row| row["shot"] == "hit"));
    assert!(hit.iter().all(|row| row["layer_stack"] == true));
    assert!(hit.iter().all(|row| row.get("key").is_none()));
    assert_eq!(hit[8]["drawing"], 2, "the smear span starts at frame 8");
    assert_eq!(hit[8]["span"], 1);
    assert_eq!(hit[33]["index"], 33);
    // spec_timeline: keys land on their frames; indices are local.
    let talk = &frames[34..46];
    assert!(talk.iter().all(|row| row["shot"] == "talk"));
    assert_eq!(talk[0]["index"], 0);
    assert_eq!(talk[0]["key"], "first");
    assert_eq!(talk[6]["key"], "extreme", "drawing 3's span starts at 6");
    assert_eq!(talk[6]["drawing"], 3);
    assert_eq!(talk[11]["key"], "last");
    assert!(
        talk.iter().filter(|row| row.get("key").is_some()).count() == 3,
        "exactly the three key frames are annotated"
    );
    // stage3d: every frame of "wide" is a layout frame.
    let wide = &frames[46..54];
    assert!(wide.iter().all(|row| row["shot"] == "wide"));
    assert!(wide.iter().all(|row| row["layout"] == true));
    assert_eq!(wide[5]["drawing"], 2);
    assert_eq!(wide[5]["span"], 1);
}

#[test]
fn refusals_fire_by_name() {
    let mut scene = gate_scene();
    scene.shots[0].route = "claymation".to_string();
    let err = execute_scene(&scene).expect_err("unknown route refuses");
    assert!(err.contains("E_SHOTBIND_NO_ROUTE"), "{err}");

    let mut scene = gate_scene();
    scene.shots[0].holds[1].from_frame = 9; // gap: span 0 ends at 8
    let err = execute_scene(&scene).expect_err("tiling gap refuses");
    assert!(err.contains("E_SHOTBIND_HOLD_TILING"), "{err}");

    let mut scene = gate_scene();
    scene.shots[0].holds[4].frames = 16; // sum 33 != 34
    let err = execute_scene(&scene).expect_err("sum mismatch refuses");
    assert!(err.contains("E_SHOTBIND_HOLD_TILING"), "{err}");

    let mut scene = gate_scene();
    scene.shots[0].drawings = 4; // measured is 5
    let err = execute_scene(&scene).expect_err("count mismatch refuses");
    assert!(err.contains("E_SHOTBIND_DRAWING_COUNT"), "{err}");

    let mut scene = gate_scene();
    scene.shots[2].id = "hit".to_string();
    let err = execute_scene(&scene).expect_err("duplicate id refuses");
    assert!(err.contains("E_SHOTBIND_DUPLICATE_SHOT"), "{err}");

    let mut scene = gate_scene();
    scene.shots[1].keys[1].drawing = Some(9); // no span holds drawing 9
    let err = execute_scene(&scene).expect_err("spanless key refuses");
    assert!(err.contains("E_SHOTBIND_NO_SPAN_FOR_KEY"), "{err}");

    let mut scene = gate_scene();
    scene.shots[0].holds[0].frames = 0;
    let err = execute_scene(&scene).expect_err("zero-length span refuses");
    assert!(err.contains("E_SHOTBIND_SPAN_FRAMES"), "{err}");

    let err = execute_scene(&ShotExecuteReq { shots: vec![] }).expect_err("empty scene refuses");
    assert!(err.contains("E_SHOTBIND_SCENE_EMPTY"), "{err}");
}

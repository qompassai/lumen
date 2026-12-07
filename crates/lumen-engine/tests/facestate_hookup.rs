//! F4 hookup gate (lumen side): Wrenna's baked fixture
//! line plays through the evaluator's facestate seat, and
//! the driven panel values match the shared core's dumb
//! player frame-for-frame — the player is the oracle; any
//! divergence is an adapter defect. Blink suppression and
//! the surface's refusals (protocol order, tampered line)
//! behave identically through the seat.
//!
//! The fixture is lumen-facestate's bundled golden
//! fixture — bytes identical to the ones torogao-format
//! gates on — and the rig is built from the fixture census
//! itself: every census channel becomes a face morph on
//! the rig's head node. The census is a mechanism fixture;
//! no game content ships (Bloch).

use lumen_engine::eval::Evaluator;
use lumen_engine::faceseat::FacestateSeat;
use lumen_engine::rig::Rig;
use lumen_facestate::facestate::{
    BakedLine, PanelCensus, RecipeTable, apply_recipe, parse_baked_line, parse_panel_census,
    parse_recipe_table, player_load, player_sample,
};
use serde_json::json;

fn golden_dir() -> String {
    format!(
        "{}/../lumen-facestate/tests/golden/facestate-1",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn read_text(name: &str) -> String {
    std::fs::read_to_string(format!("{}/{name}", golden_dir()))
        .unwrap_or_else(|_| panic!("golden fixture {name} readable"))
}

fn panel() -> PanelCensus {
    parse_panel_census(&read_text("panel-census.json")).expect("fixture census parses")
}

fn table() -> RecipeTable {
    parse_recipe_table(&read_text("recipes-wrenna.json")).expect("fixture table parses")
}

fn baked() -> BakedLine {
    parse_baked_line(&read_text("lipsync-wrenna-line-001.json")).expect("fixture line parses")
}

/// A rig whose head carries the census panel as face
/// morphs. `drop` names one channel to leave off the rig.
fn rig_for(panel: &PanelCensus, drop: Option<&str>) -> Rig {
    let morphs: Vec<serde_json::Value> = panel
        .channels
        .iter()
        .filter(|channel| Some(channel.name.as_str()) != drop)
        .map(|channel| json!({"id": channel.name, "node": "head", "face": true}))
        .collect();
    let doc = json!({
        "format": "lumen-rig/1",
        "name": "facestate-hookup",
        "nodes": [
            {"id": "root", "parent": null, "translation": [0.0, 0.0, 0.0]},
            {"id": "head", "parent": "root", "translation": [0.0, 1.0, 0.0]}
        ],
        "parameters": [],
        "morphs": morphs,
        "sprites": []
    });
    Rig::from_value(&doc).expect("hookup rig parses")
}

fn seat(panel: &PanelCensus, table: &RecipeTable) -> FacestateSeat {
    FacestateSeat::new(panel.clone(), table.clone(), 30).expect("seat binds")
}

fn face_value(pose: &lumen_engine::eval::Pose, channel: &str) -> Option<f32> {
    pose.face
        .iter()
        .find(|(name, _)| name == channel)
        .map(|(_, value)| *value)
}

fn morph_value(pose: &lumen_engine::eval::Pose, channel: &str) -> Option<f32> {
    pose.morphs
        .iter()
        .find(|(name, _)| name == channel)
        .map(|(_, value)| *value)
}

#[test]
fn baked_line_plays_frame_for_frame_against_the_player() {
    let census = panel();
    let line = baked();
    let mut evaluator = Evaluator::new(rig_for(&census, None));
    evaluator
        .set_facestate(seat(&census, &table()))
        .expect("seat installs");
    evaluator.load_facestate_line(baked()).expect("line loads");

    let mut checked = 0usize;
    let mut mismatches = 0usize;
    for frame in 0..49i64 {
        let oracle = player_sample(&line, frame as f64 / 30.0).expect("player samples");
        let pose = evaluator.evaluate(frame);
        // The seat drives exactly the line's channel set.
        assert_eq!(pose.face.len(), line.asset.channels.len());
        for channel in &line.asset.channels {
            let expected = oracle[channel] as f32;
            checked += 1;
            if face_value(&pose, channel) != Some(expected)
                || morph_value(&pose, channel) != Some(expected)
            {
                mismatches += 1;
            }
        }
    }
    assert_eq!(checked, 392);
    assert_eq!(mismatches, 0);
}

#[test]
fn blink_and_recipe_state_match_the_surface() {
    let census = panel();
    let recipes = table();
    let mut evaluator = Evaluator::new(rig_for(&census, None));
    evaluator
        .set_facestate(seat(&census, &recipes))
        .expect("seat installs");
    assert!(
        !evaluator
            .facestate()
            .expect("seat installed")
            .blink_suppressed()
    );
    evaluator
        .apply_facestate_recipe("Sad")
        .expect("Sad applies");
    assert!(
        evaluator
            .facestate()
            .expect("seat installed")
            .blink_suppressed()
    );
    // The composed pose carries exactly the surface's
    // recipe state (off-zero channels), cast to f32.
    let zero: std::collections::BTreeMap<String, f64> = census
        .channels
        .iter()
        .map(|channel| (channel.name.clone(), 0.0))
        .collect();
    let surface_state =
        apply_recipe(&zero, &census, &recipes, "Sad", true).expect("surface applies Sad");
    let pose = evaluator.evaluate(0);
    for (channel, value) in &surface_state {
        if *value != 0.0 {
            assert_eq!(
                face_value(&pose, channel),
                Some(*value as f32),
                "channel {channel}"
            );
            assert_eq!(
                morph_value(&pose, channel),
                Some(*value as f32),
                "channel {channel}"
            );
        }
    }
}

#[test]
fn composition_line_owns_its_channels_recipe_owns_the_rest() {
    let census = panel();
    let recipes = table();
    let line = baked();
    let mut evaluator = Evaluator::new(rig_for(&census, None));
    evaluator
        .set_facestate(seat(&census, &recipes))
        .expect("seat installs");
    evaluator
        .apply_facestate_recipe("Smile")
        .expect("Smile applies");
    evaluator.load_facestate_line(baked()).expect("line loads");

    let zero: std::collections::BTreeMap<String, f64> = census
        .channels
        .iter()
        .map(|channel| (channel.name.clone(), 0.0))
        .collect();
    let recipe_state =
        apply_recipe(&zero, &census, &recipes, "Smile", true).expect("surface applies Smile");
    for frame in [0i64, 7, 15, 30, 48] {
        let sample = player_sample(&line, frame as f64 / 30.0).expect("player samples");
        let pose = evaluator.evaluate(frame);
        for channel in census.channels.iter().map(|c| &c.name) {
            let expected = sample
                .get(channel)
                .copied()
                .unwrap_or_else(|| recipe_state[channel]);
            if expected != 0.0 {
                assert_eq!(
                    face_value(&pose, channel),
                    Some(expected as f32),
                    "channel {channel} at frame {frame}"
                );
            }
        }
    }
}

#[test]
fn protocol_refusal_is_the_surfaces_refusal() {
    let census = panel();
    let mut corrupted = table();
    corrupted.protocol.order = vec![
        "apply".to_string(),
        "reset".to_string(),
        "pause".to_string(),
    ];
    let mut evaluator = Evaluator::new(rig_for(&census, None));
    evaluator
        .set_facestate(seat(&census, &corrupted))
        .expect("seat installs");
    let driven_error = evaluator
        .apply_facestate_recipe("Sad")
        .expect_err("evaluator refuses the order");
    let zero: std::collections::BTreeMap<String, f64> = census
        .channels
        .iter()
        .map(|channel| (channel.name.clone(), 0.0))
        .collect();
    let surface_error = apply_recipe(&zero, &census, &corrupted, "Sad", true)
        .expect_err("surface refuses the order");
    assert_eq!(driven_error.code(), surface_error.code());
    assert_eq!(driven_error.message(), surface_error.message());
    assert_eq!(
        driven_error.message(),
        "protocol order must be [reset, pause, apply], got [\"apply\", \"reset\", \"pause\"]"
    );
}

#[test]
fn tampered_line_is_refused_with_the_surfaces_refusal() {
    let census = panel();
    let mut tampered = baked();
    tampered
        .asset
        .keys
        .get_mut(5)
        .expect("fixture has key 5")
        .weights
        .insert("Fac_Mth_Aa".to_string(), 0.999);
    let surface_error = player_load(&tampered).expect_err("player refuses the tamper");

    let mut evaluator = Evaluator::new(rig_for(&census, None));
    evaluator
        .set_facestate(seat(&census, &table()))
        .expect("seat installs");
    let driven_error = evaluator
        .load_facestate_line(tampered)
        .expect_err("evaluator refuses the tamper");
    assert_eq!(driven_error.code(), "TG-FACESTATE-REFUSED");
    assert_eq!(driven_error.code(), surface_error.code());
    assert_eq!(driven_error.message(), surface_error.message());
    // The refused load installed nothing.
    let pose = evaluator.evaluate(5);
    assert!(pose.face.is_empty());
}

#[test]
fn seat_channel_missing_from_the_rig_is_refused_at_install() {
    let census = panel();
    // Fac_Eye_L_Open is a blink-rule channel: the seat can
    // drive it, so a rig without it cannot take the seat.
    let mut evaluator = Evaluator::new(rig_for(&census, Some("Fac_Eye_L_Open")));
    let error = evaluator
        .set_facestate(seat(&census, &table()))
        .expect_err("install refuses");
    assert_eq!(error.code(), "LMN-EVAL-UNKNOWN-TARGET");
    assert!(
        error.message().contains("Fac_Eye_L_Open"),
        "refusal names the channel: {}",
        error.message()
    );
}

#[test]
fn line_load_without_a_seat_is_refused() {
    let census = panel();
    let mut evaluator = Evaluator::new(rig_for(&census, None));
    let error = evaluator
        .load_facestate_line(baked())
        .expect_err("load refuses without a seat");
    assert_eq!(error.code(), "LMN-EVAL-FACESTATE");
}

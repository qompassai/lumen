//! The F4 gates (a)–(g), carried into the Rust port's home
//! in `torogao-format` (Owner ruling 2026-12-07), plus the
//! port's adversarial controls — run here against lumen's
//! bundled copy of the shared core (lifted 2026-12-07 for
//! the F4 in-engine hookup), over fixture bytes identical
//! to torogao-format's golden fixture. Passing here is the
//! proof the two engines' bundles are the same surface. The fixture is the F4 lane's
//! banked Wrenna evidence (character-method-census-20261206/
//! followons/f4/evidence): a 36-channel panel census, a
//! 17-recipe table, one stated line sequence, and its baked
//! asset. The carrying proof is hash equality across
//! implementations — the port reproduces the Python
//! reference's canonical hashes exactly (panel census
//! `ebd0616f…`, baked line `bf96476e…`), so the fixture's
//! own manifest verifies under [`player_load`].
//!
//! Half validation, half adversarial, per the estate split:
//! gates (b), (f), (i), (j), (k), (l), (n) are planted
//! errors or refusals, each checked by name in the same run
//! as the clean-path gates it controls.

use std::collections::BTreeMap;

use lumen_facestate::facestate::{
    BakedLine, LineSequence, PanelCensus, RecipeTable, apply_recipe, bake_line, blink_suppressed,
    census_from_glb, parse_baked_line, parse_line_sequence, parse_panel_census, parse_recipe_table,
    player_load, player_sample, q6, require_valid, value_sha256, verify_table,
};

/// Canonical SHA-256 of the fixture panel census (F4 record).
const PANEL_SHA256: &str = "ebd0616f9ece0b32848020137d006d1b22183818b73ccdac0aa56edd9dd471bb";
/// Canonical SHA-256 of the banked baked line, whole object.
const BAKED_SHA256: &str = "bf96476e89a6923632df6a6df6e29b7e73e29c9750df1c76bc51a8aedd63d07d";

fn golden_dir() -> String {
    format!("{}/tests/golden/facestate-1", env!("CARGO_MANIFEST_DIR"))
}

fn read_text(name: &str) -> String {
    std::fs::read_to_string(format!("{}/{name}", golden_dir()))
        .unwrap_or_else(|error| panic!("read {name}: {error}"))
}

fn panel() -> PanelCensus {
    parse_panel_census(&read_text("panel-census.json"))
        .unwrap_or_else(|error| panic!("parse panel census: {error}"))
}

fn table() -> RecipeTable {
    parse_recipe_table(&read_text("recipes-wrenna.json"))
        .unwrap_or_else(|error| panic!("parse recipe table: {error}"))
}

fn sequence() -> LineSequence {
    parse_line_sequence(&read_text("seq-wrenna-line-001.json"))
        .unwrap_or_else(|error| panic!("parse line sequence: {error}"))
}

fn baked() -> BakedLine {
    parse_baked_line(&read_text("lipsync-wrenna-line-001.json"))
        .unwrap_or_else(|error| panic!("parse baked line: {error}"))
}

fn zero_state(panel: &PanelCensus) -> BTreeMap<String, f64> {
    panel
        .channels
        .iter()
        .map(|channel| (channel.name.clone(), 0.0))
        .collect()
}

// Gate (a): the fixture table verifies against the census
// with zero problems, and the census hash the table binds
// is the census hash of record.
#[test]
fn a_fixture_table_verifies_with_zero_problems() {
    let panel = panel();
    let table = table();
    assert_eq!(panel.channels.len(), 36);
    assert_eq!(table.recipes.len(), 17);
    let panel_value = serde_json::to_value(&panel).expect("panel serializes");
    assert_eq!(value_sha256(&panel_value), PANEL_SHA256);
    assert_eq!(table.panel_census_sha256, PANEL_SHA256);
    assert_eq!(verify_table(&panel, &table), Vec::<String>::new());
    assert!(require_valid(&panel, &table).is_ok());
}

// Gate (b): a planted dangling channel is refused BY NAME.
#[test]
fn b_planted_dangling_channel_is_refused_by_name() {
    let panel = panel();
    let mut table = table();
    table
        .recipes
        .get_mut("Happy")
        .expect("fixture carries Happy")
        .weights
        .insert("Fac_Mth_NoSuchKey".to_string(), 0.5);
    let problems = verify_table(&panel, &table);
    assert_eq!(
        problems,
        vec!["recipe Happy: dangling channel Fac_Mth_NoSuchKey".to_string()]
    );
    let error = require_valid(&panel, &table).expect_err("the planted table must refuse");
    assert!(error.message().contains("Fac_Mth_NoSuchKey"));
}

// Gate (c): blink suppression trips exactly at the declared
// thresholds — at the threshold it does not trip, one step
// past it, it does.
#[test]
fn c_blink_suppression_trips_exactly_at_thresholds() {
    let panel = panel();
    let table = table();
    let state_with = |channel: &str, weight: f64| {
        let mut state = zero_state(&panel);
        state.insert(channel.to_string(), weight);
        blink_suppressed(&state, &table)
    };
    assert!(!state_with("Fac_Ebr_Sad", 0.10));
    assert!(state_with("Fac_Ebr_Sad", 0.11));
    assert!(!state_with("Fac_Eye_L_Open", 0.12));
    assert!(state_with("Fac_Eye_L_Open", 0.13));
    let sad = apply_recipe(&zero_state(&panel), &panel, &table, "Sad", true).expect("Sad applies");
    assert!(blink_suppressed(&sad, &table));
    let smile =
        apply_recipe(&zero_state(&panel), &panel, &table, "Smile", true).expect("Smile applies");
    assert!(!blink_suppressed(&smile, &table));
}

// Gate (d): the reset-then-apply protocol leaves no
// residue; the direct path leaves the previous recipe
// behind — the control that proves the protocol matters.
#[test]
fn d_reset_then_apply_ordering_leaves_no_residue() {
    let panel = panel();
    let table = table();
    let first = apply_recipe(&zero_state(&panel), &panel, &table, "HeartEyes", true)
        .expect("HeartEyes applies");
    let direct =
        apply_recipe(&first, &panel, &table, "Default", false).expect("direct Default applies");
    let protocol =
        apply_recipe(&first, &panel, &table, "Default", true).expect("protocol Default applies");
    // Sum in panel order, as the reference's gate does.
    let residue = |state: &BTreeMap<String, f64>| {
        panel
            .channels
            .iter()
            .map(|channel| state.get(&channel.name).copied().unwrap_or(0.0).abs())
            .sum::<f64>()
    };
    let residue_direct = residue(&direct);
    assert!(residue_direct > 0.5, "direct residue {residue_direct}");
    assert!((residue_direct - 1.8).abs() < 1e-9);
    assert_eq!(residue(&protocol), 0.0);
}

// Gate (e): the bake is deterministic (twin-run
// byte-identical) AND reproduces the banked fixture the
// Python reference baked — the same canonical bytes, the
// same whole-object hash.
#[test]
fn e_bake_is_byte_identical_and_reproduces_the_banked_fixture() {
    let panel = panel();
    let seq = sequence();
    let run1 = bake_line(&panel, &seq).expect("bake run 1");
    let run2 = bake_line(&panel, &seq).expect("bake run 2");
    assert_eq!(run1, run2);
    let run1_value = serde_json::to_value(&run1).expect("baked line serializes");
    assert_eq!(value_sha256(&run1_value), BAKED_SHA256);
    let banked_value: serde_json::Value =
        serde_json::from_str(&read_text("lipsync-wrenna-line-001.json"))
            .expect("banked fixture parses as JSON");
    assert_eq!(
        lumen_facestate::facestate::canonical_json(&run1_value),
        lumen_facestate::facestate::canonical_json(&banked_value)
    );
    assert_eq!(run1.manifest.frames, 49);
    assert_eq!(
        run1.manifest.source_sequence_sha256,
        "0d775498b796b76c94044eb22b1063d3f48054836a6e2390cc095bab0adf0d75"
    );
    assert_eq!(
        run1.manifest.asset_sha256,
        "0d7995192124aee357f5dbea9a69c00a7fa6ce34d65445b7b3abae6d5228a516"
    );
}

// Gate (f): a tampered asset (one key altered) is refused
// by the manifest hash check, with the reference's exact
// refusal message.
#[test]
fn f_tampered_asset_is_refused_by_hash() {
    let mut tampered = baked();
    tampered.asset.keys[5]
        .weights
        .insert("Fac_Mth_Aa".to_string(), 0.999);
    let error = player_load(&tampered).expect_err("the tampered asset must refuse");
    assert_eq!(error.code(), "TG-FACESTATE-REFUSED");
    assert_eq!(
        error.message(),
        "asset hash mismatch: refused (manifest asset_sha256)"
    );
    // The untampered fixture loads clean in the same run.
    assert!(player_load(&baked()).is_ok());
}

// Gate (g): the dumb player reproduces the baker's weights
// exactly at every key — 392 values (49 keys x 8 channels),
// zero mismatches, counted mechanically.
#[test]
fn g_dumb_player_reproduces_the_baker_exactly() {
    let baked = baked();
    player_load(&baked).expect("fixture loads");
    let mut checked = 0usize;
    let mut mismatches = 0usize;
    for key in &baked.asset.keys {
        let got = player_sample(&baked, key.t).expect("sample at key time");
        for (channel, value) in &key.weights {
            checked += 1;
            if got.get(channel) != Some(value) {
                mismatches += 1;
            }
        }
    }
    assert_eq!(checked, 392);
    assert_eq!(mismatches, 0);
}

// Between keys the player is the linear blend of its
// neighbours, quantised — sampled here at the exact
// midpoint of the first span.
#[test]
fn h_player_interpolates_between_keys() {
    let baked = baked();
    let rate = f64::from(baked.asset.rate_hz);
    let mid = 0.5 / rate;
    let got = player_sample(&baked, mid).expect("midpoint sample");
    let (a, b) = (&baked.asset.keys[0].weights, &baked.asset.keys[1].weights);
    for channel in &baked.asset.channels {
        let expected = q6(a.get(channel).copied().unwrap_or(0.0) * 0.5
            + b.get(channel).copied().unwrap_or(0.0) * 0.5);
        assert_eq!(got.get(channel), Some(&expected), "channel {channel}");
    }
    // Past the last key the player holds the final weights.
    let held = player_sample(&baked, 60.0).expect("past-end sample");
    assert_eq!(held, baked.asset.keys[baked.asset.keys.len() - 1].weights);
}

// Adversarial: an unknown viseme is refused by name.
#[test]
fn i_unknown_viseme_is_refused_by_name() {
    let panel = panel();
    let mut seq = sequence();
    seq.visemes[1].viseme = "xx".to_string();
    let error = bake_line(&panel, &seq).expect_err("unknown viseme must refuse");
    assert_eq!(error.message(), "unknown viseme xx");
}

// Adversarial: a panel missing a viseme-map channel makes
// the bake refuse that channel by name.
#[test]
fn j_viseme_map_dangling_channel_is_refused_by_name() {
    let mut panel = panel();
    panel
        .channels
        .retain(|channel| channel.name != "Fac_Mth_Aa");
    let error = bake_line(&panel, &sequence()).expect_err("dangling channel must refuse");
    assert_eq!(error.message(), "viseme map: dangling channel Fac_Mth_Aa");
}

// Adversarial: a table bound to another census reports
// exactly the binding problem.
#[test]
fn k_panel_binding_mismatch_is_reported() {
    let panel = panel();
    let mut table = table();
    table.panel_census_sha256 = "0".repeat(64);
    assert_eq!(
        verify_table(&panel, &table),
        vec!["panel_census_sha256 mismatch".to_string()]
    );
}

// Adversarial: an out-of-range weight is reported with the
// reference's exact problem string.
#[test]
fn l_out_of_range_weight_is_reported_by_name() {
    let panel = panel();
    let mut table = table();
    table
        .recipes
        .get_mut("Smile")
        .expect("fixture carries Smile")
        .weights
        .insert("Fac_Mth_Smile".to_string(), 1.5);
    let problems = verify_table(&panel, &table);
    assert_eq!(
        problems,
        vec!["recipe Smile: channel Fac_Mth_Smile weight 1.5 out of range".to_string()]
    );
}

// The GLB census: a synthetic GLB carrying the fixture
// panel's target names reproduces the census channels and
// mesh name; a GLB with no target-bearing mesh refuses.
#[test]
fn m_census_from_a_synthetic_glb_recovers_the_panel() {
    let panel = panel();
    let names: Vec<&str> = panel
        .channels
        .iter()
        .map(|channel| channel.name.as_str())
        .collect();
    let names_json = names
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect::<Vec<_>>()
        .join(",");
    let json = format!(
        "{{\"meshes\":[{{\"name\":\"Wrenna_Body\",\"extras\":{{\"targetNames\":[{names_json}]}}}}]}}"
    );
    let mut glb = Vec::new();
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    let total = 12 + 8 + json.len() as u32;
    glb.extend_from_slice(&total.to_le_bytes());
    glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(json.as_bytes());
    let census = census_from_glb(&glb).expect("synthetic GLB censuses");
    assert_eq!(census.format, "fac-panel-census/1");
    assert_eq!(census.mesh.as_deref(), Some("Wrenna_Body"));
    assert_eq!(census.channels, panel.channels);
    // The census hash input is the whole GLB: a different
    // GLB (this synthetic) hashes differently from the
    // pinned original — the binding is to the bytes.
    assert_ne!(census.source_glb_sha256, panel.source_glb_sha256);
    assert_eq!(census.source_glb_sha256.len(), 64);
    // No target-bearing mesh: refused.
    let empty = b"glTF\x02\0\0\0\x1c\0\0\0\x0c\0\0\0JSON{\"meshes\":[]}";
    assert!(census_from_glb(empty).is_err());
    // Truncated input: refused, never a panic.
    assert!(census_from_glb(&glb[..10]).is_err());
}

// Port-decision control: the player refuses a negative
// sample time (the reference wraps negative indices; the
// port fails closed — see the module docs).
#[test]
fn n_sample_before_zero_is_refused() {
    let baked = baked();
    let error = player_sample(&baked, -0.5).expect_err("negative time must refuse");
    assert_eq!(error.code(), "TG-FACESTATE-REFUSED");
}

// Parse discipline: the wrong document in a parser refuses
// (format token and shape are checked at parse).
#[test]
fn o_parsers_refuse_the_wrong_documents() {
    assert!(parse_panel_census(&read_text("recipes-wrenna.json")).is_err());
    assert!(parse_recipe_table(&read_text("panel-census.json")).is_err());
    assert!(parse_baked_line(&read_text("seq-wrenna-line-001.json")).is_err());
    assert!(parse_line_sequence("{not json").is_err());
}

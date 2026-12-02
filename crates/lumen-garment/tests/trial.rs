//! Gates for lumen-garment: the seed catalogue validates and
//! freeze-verifies; the binding is deterministic; the
//! dual-usability doctrine trial (hand-authored document vs
//! code-authored builder value -> identical document and
//! identical resolution); and the planted controls (unknown
//! body quantity, missing body quantity, parameter range,
//! undeclared parameter, out-of-bounds declaration, unknown
//! field, tampered freeze) all trip.

use std::path::{Path, PathBuf};

use lumen_garment::{Body, Catalogue, Template, resolve, to_canonical_json};
use serde_json::{Map, Value, json};

fn catalogue_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("catalogue")
}

fn seed_body() -> Body {
    let text = std::fs::read_to_string(catalogue_dir().join("bodies/seed-body-generic.json"))
        .expect("seed body readable");
    Body::parse(&text).expect("seed body parses")
}

fn empty_assignment() -> Map<String, Value> {
    Map::new()
}

#[test]
fn seed_catalogue_validates_and_censuses() {
    let catalogue = Catalogue::open(&catalogue_dir()).expect("catalogue opens");
    let census = catalogue.validate().expect("seed catalogue validates");
    assert_eq!(census.entries, 2);
    assert_eq!(census.garments, 1);
    assert_eq!(census.hair, 1);
    assert!(census.style_ids.contains("brief-main"));
    assert!(census.style_ids.contains("hair-generic"));
}

#[test]
fn binding_is_deterministic_twin_run() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let body = seed_body();
    for id in ["classic-brief", "bob-generic"] {
        let template = catalogue.get(id).unwrap();
        let a = resolve(&template, &body, &empty_assignment()).unwrap();
        let b = resolve(&template, &body, &empty_assignment()).unwrap();
        assert_eq!(
            to_canonical_json(&a),
            to_canonical_json(&b),
            "{id} twin-run"
        );
    }
}

#[test]
fn brief_resolves_to_hand_computed_measurements() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let body = seed_body();
    let brief = catalogue.get("classic-brief").unwrap();
    let resolved = resolve(&brief, &body, &empty_assignment()).unwrap();
    assert_eq!(resolved["format"], "resolved-garment/1");
    let panels = resolved["panels"].as_array().unwrap();
    let waistband = &panels[0];
    // waist 0.68 * 1.0 - 0.01 = 0.67; band height const 0.025;
    // station_z waist 1.00 + offset -0.01 = 0.99.
    assert_eq!(waistband["circumference_m"].as_f64().unwrap(), 0.68 - 0.01);
    assert_eq!(waistband["height_m"].as_f64().unwrap(), 0.025);
    assert_eq!(waistband["anchor_z_m"].as_f64().unwrap(), 1.0 - 0.01);
    let front = &panels[1];
    // width = hip width 0.34 * 0.82; height = torso 0.58 * rise 0.45.
    assert_eq!(front["width_m"].as_f64().unwrap(), 0.34 * 0.82);
    assert_eq!(front["height_m"].as_f64().unwrap(), 0.58 * 0.45);
    // An assignment inside the declared range moves the height.
    let mut assignment = Map::new();
    assignment.insert("rise".into(), json!(0.8));
    let raised = resolve(&brief, &body, &assignment).unwrap();
    assert_eq!(
        raised["panels"][1]["height_m"].as_f64().unwrap(),
        0.58 * 0.8
    );
    assert_eq!(raised["parameters"]["rise"].as_f64().unwrap(), 0.8);
}

#[test]
fn bob_resolves_hem_on_the_body() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let body = seed_body();
    let bob = catalogue.get("bob-generic").unwrap();
    let resolved = resolve(&bob, &body, &empty_assignment()).unwrap();
    assert_eq!(resolved["format"], "resolved-hair/1");
    assert_eq!(resolved["hem_m"].as_f64().unwrap(), 1.68 * 0.87);
    assert!(
        resolved.get("physics").is_none(),
        "generic bob declares no pull response"
    );
}

/// The doctrine trial: the classic brief authored by hand as
/// a document (the shipped catalogue file) and authored
/// through code (the parsed structure's builder surface)
/// are the identical document, hash for hash, and resolve
/// identically on the same body.
#[test]
fn dual_usability_parity_hand_vs_code() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let hand = catalogue.get("classic-brief").unwrap();
    let authored = hand.authored_value();
    assert_eq!(
        to_canonical_json(&authored),
        to_canonical_json(&hand.to_value()),
        "builder value and hand document are the same bytes"
    );
    let code = Template::from_value(&authored).unwrap();
    assert_eq!(code.freeze_sha256(), hand.freeze_sha256());
    let body = seed_body();
    let a = resolve(&hand, &body, &empty_assignment()).unwrap();
    let b = resolve(&code, &body, &empty_assignment()).unwrap();
    assert_eq!(to_canonical_json(&a), to_canonical_json(&b));
}

fn brief_with(mutate: impl FnOnce(&mut Map<String, Value>)) -> Value {
    let text =
        std::fs::read_to_string(catalogue_dir().join("templates/classic-brief.json")).unwrap();
    let mut value: Value = serde_json::from_str(&text).unwrap();
    mutate(value.as_object_mut().unwrap());
    value
}

#[test]
fn planted_hip_bound_skirt_refused() {
    // E2E-4 control: rename the brief's waistband panel to
    // a skirt and bind its circumference to the hip — the
    // Prima F3 defect — and the parse must refuse with
    // GTM-STATION-BIND. The unrenamed waistband (a non-skirt
    // panel) sizing from another station still parses,
    // proven by brief_with's other controls and the seed
    // catalogue test.
    let value = brief_with(|obj| {
        obj["panels"][0]["name"] = json!("skirt");
        obj["panels"][0]["circumference"] = json!({
            "body": "circumference:hip", "scale": 1.02
        });
    });
    let err = Template::from_value(&value).unwrap_err();
    assert_eq!(err.code, "GTM-STATION-BIND", "{err}");
}

#[test]
fn planted_unknown_body_quantity_refused() {
    let value = brief_with(|obj| {
        obj["panels"][0]["circumference"] = json!({
            "body": "circumference:elbow", "scale": 1.0
        });
    });
    let err = Template::from_value(&value).unwrap_err();
    assert_eq!(err.code, "GTM-BODY-UNKNOWN", "{err}");
}

#[test]
fn planted_missing_body_quantity_refused() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let brief = catalogue.get("classic-brief").unwrap();
    // A body without width:hip — the brief's panels need it.
    let body = Body::parse(
        r#"{"format":"body-parameters/1","id":"no-hips",
            "quantities":{"height":1.7,"circumference:waist":0.7,"length:torso":0.6}}"#,
    )
    .unwrap();
    let err = resolve(&brief, &body, &empty_assignment()).unwrap_err();
    assert_eq!(err.code, "GTM-BODY-MISSING", "{err}");
    assert!(err.message.contains("width:hip"), "{err}");
}

#[test]
fn planted_assignment_out_of_range_refused() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let brief = catalogue.get("classic-brief").unwrap();
    let body = seed_body();
    let mut assignment = Map::new();
    assignment.insert("rise".into(), json!(1.5));
    let err = resolve(&brief, &body, &assignment).unwrap_err();
    assert_eq!(err.code, "GTM-PARAM-RANGE", "{err}");
}

#[test]
fn planted_assignment_unknown_parameter_refused() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let brief = catalogue.get("classic-brief").unwrap();
    let body = seed_body();
    let mut assignment = Map::new();
    assignment.insert("stretch".into(), json!(0.5));
    let err = resolve(&brief, &body, &assignment).unwrap_err();
    assert_eq!(err.code, "GTM-PARAM-UNKNOWN", "{err}");
}

#[test]
fn planted_scale_param_undeclared_refused() {
    let value = brief_with(|obj| {
        obj["panels"][1]["height"] = json!({
            "body": "length:torso", "scale_param": "drape"
        });
    });
    let err = Template::from_value(&value).unwrap_err();
    assert_eq!(err.code, "GTM-PARAM-UNKNOWN", "{err}");
}

#[test]
fn planted_parameter_default_out_of_bounds_refused() {
    let value = brief_with(|obj| {
        obj["parameters"][0]["default"] = json!(0.9);
        obj["parameters"][0]["max"] = json!(0.5);
    });
    let err = Template::from_value(&value).unwrap_err();
    assert_eq!(err.code, "GTM-BOUND", "{err}");
}

#[test]
fn planted_unknown_field_refused() {
    let value = brief_with(|obj| {
        obj.insert("sparkle".into(), json!(true));
    });
    let err = Template::from_value(&value).unwrap_err();
    assert_eq!(err.code, "GTM-FIELD", "{err}");
}

#[test]
fn planted_unknown_material_slot_refused() {
    let value = brief_with(|obj| {
        obj["panels"][0]["material"] = json!("trim");
    });
    let err = Template::from_value(&value).unwrap_err();
    assert_eq!(err.code, "GTM-MATERIAL-UNKNOWN", "{err}");
}

#[test]
fn planted_nonpositive_resolution_refused() {
    let catalogue = Catalogue::open(&catalogue_dir()).unwrap();
    let brief = catalogue.get("classic-brief").unwrap();
    // A waist so small the eased waistband resolves <= 0.
    let body = Body::parse(
        r#"{"format":"body-parameters/1","id":"tiny",
            "quantities":{"height":1.7,"circumference:waist":0.005,
                          "width:hip":0.3,"length:torso":0.6}}"#,
    )
    .unwrap();
    let err = resolve(&brief, &body, &empty_assignment()).unwrap_err();
    assert_eq!(err.code, "GTM-RESOLVE-NONPOS", "{err}");
}

#[test]
fn tampered_template_fails_freeze() {
    let src = catalogue_dir();
    let dst = std::env::temp_dir().join(format!("lumen-garment-tamper-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dst);
    std::fs::create_dir_all(dst.join("templates")).unwrap();
    std::fs::copy(src.join("catalogue.json"), dst.join("catalogue.json")).unwrap();
    for name in ["classic-brief.json", "bob-generic.json"] {
        std::fs::copy(
            src.join("templates").join(name),
            dst.join("templates").join(name),
        )
        .unwrap();
    }
    // Tamper: change the brief's rise default inside the file.
    let path = dst.join("templates/classic-brief.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let tampered = text.replace("\"default\":0.45", "\"default\":0.5");
    assert_ne!(text, tampered);
    std::fs::write(&path, tampered).unwrap();
    let catalogue = Catalogue::open(&dst).unwrap();
    let err = catalogue.validate().unwrap_err();
    assert_eq!(err.code, "GTM-FREEZE", "{err}");
    assert!(err.message.contains("classic-brief"), "{err}");
    let _ = std::fs::remove_dir_all(&dst);
}

#[test]
fn hair_physics_pull_resolves() {
    let text = r#"{
        "format": "hair-template/1", "id": "pull-test", "version": 1,
        "provenance": {"class": "authored", "source": "gate fixture"},
        "parameters": [],
        "hem": {"body": "height", "scale": 0.87},
        "volume_scale": 1.2, "parting": "left",
        "colour": {"main": "hair-x", "accent": "hair-y"},
        "physics": {"pull": {
            "displacement": {"const_m": 0.05},
            "settle_s": 1.2, "overshoot": true, "residual_disorder": 0.35
        }}
    }"#;
    let template = Template::parse(text).unwrap();
    let body = seed_body();
    let resolved = resolve(&template, &body, &empty_assignment()).unwrap();
    let pull = &resolved["physics"]["pull"];
    assert_eq!(pull["displacement_m"].as_f64().unwrap(), 0.05);
    assert_eq!(pull["settle_s"].as_f64().unwrap(), 1.2);
    assert!(pull["overshoot"].as_bool().unwrap());
    assert_eq!(pull["residual_disorder"].as_f64().unwrap(), 0.35);
    assert_eq!(resolved["colour"]["accent"], "hair-y");
}

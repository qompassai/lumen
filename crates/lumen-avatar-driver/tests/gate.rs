//! The crate gate: one character core, two real backends.
//!
//! The swap test applies one unchanged core first to a
//! Live2D moc3 model (built through lumen-live2d's own
//! spec/writer, the gate shape of that crate's own suite)
//! and then to a facestate panel, and checks each backend
//! posed under the same intent. The adversarial half plants
//! an unknown parameter mid-apply, a non-finite intent
//! value, and an out-of-range panel weight: each is refused
//! by name, the apply stops at the bad parameter, and no
//! later parameter is sent — no panic, no hang.

use std::collections::BTreeMap;
use std::path::PathBuf;

use lumen_avatar_driver::{AvatarDriver, CharacterCore, Live2dDriver, PanelDriver};
use lumen_facestate::{PANEL_CENSUS_FORMAT, PanelCensus, PanelChannel};
use lumen_live2d::load_model_set;
use lumen_live2d::spec::Spec;
use lumen_live2d::write::write_model_set;
use serde_json::{Value, json};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "lumen-avatar-driver-gate-{}-{name}",
        std::process::id()
    ));
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clear scratch");
    }
    std::fs::create_dir_all(&dir).expect("create scratch");
    dir
}

/// A one-drawable flat rig whose parameters are the shared
/// intent ids: `MouthOpen` (bound, two keyforms, the open
/// key shifted +0.5 in x) and `Smile` (unbound).
fn rig_spec() -> Value {
    let uvs = vec![0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
    let indices = vec![0, 1, 2, 0, 2, 3];
    let closed: Vec<f32> = vec![-0.3, -0.3, 0.3, -0.3, 0.3, 0.3, -0.3, 0.3];
    let open: Vec<f32> = closed
        .iter()
        .enumerate()
        .map(|(index, value)| if index % 2 == 0 { value + 0.5 } else { *value })
        .collect();
    json!({
        "name": "DriverRig",
        "canvas": {"pixels_per_unit": 100.0, "width": 200.0, "height": 200.0},
        "textures": ["DriverRig.1024/texture_00.png"],
        "parts": [{"id": "PartFace", "parent": -1}],
        "parameters": [
            {"id": "MouthOpen", "min": 0.0, "max": 1.0, "default": 0.0},
            {"id": "Smile", "min": 0.0, "max": 1.0, "default": 0.0}
        ],
        "drawables": [{
            "id": "ArtMeshFace", "part": 0, "texture": 0, "flags": 0,
            "uvs": uvs, "indices": indices, "masks": [],
            "keyforms": [
                {"positions": closed, "opacity": 1.0, "draw_order": 100.0},
                {"positions": open, "opacity": 1.0, "draw_order": 100.0}
            ]
        }],
        "bindings": [{"parameter": 0, "drawable": 0, "keys": [0.0, 1.0]}],
        "draw_order_groups": [
            {"min": 0, "max": 1000, "objects": [{"type": "drawable", "index": 0}]}
        ],
        "groups": {}
    })
}

fn live2d_driver(name: &str) -> Live2dDriver {
    let out = scratch(name).join("model");
    let spec = Spec::parse(&rig_spec()).expect("spec parses");
    write_model_set(&spec, &out).expect("write succeeds");
    let set = load_model_set(&out).expect("model loads");
    Live2dDriver::new(set)
}

fn panel_driver() -> PanelDriver {
    let channel = |name: &str| PanelChannel {
        name: name.to_string(),
        kind: "blendshape".to_string(),
        min: 0.0,
        max: 1.0,
    };
    PanelDriver::new(PanelCensus {
        format: PANEL_CENSUS_FORMAT.to_string(),
        mesh: Some("Face".to_string()),
        source_glb_sha256: "0".repeat(64),
        channels: vec![channel("MouthOpen"), channel("Smile")],
    })
}

fn core() -> CharacterCore {
    let mut core = CharacterCore::new();
    core.set("MouthOpen", 0.5).expect("intent sets");
    core.set("Smile", 0.25).expect("intent sets");
    core
}

#[test]
fn one_core_swaps_backends_without_changing() {
    let core = core();
    let intent_before = core.intent().clone();

    // Backend 1: Live2D moc3.
    let mut live2d = live2d_driver("swap-live2d");
    let rest = core.pose(&live2d).expect("rest pose");
    assert_eq!(rest.backend, "live2d-moc3");
    assert_eq!(rest.elements, 1);
    core.apply(&mut live2d).expect("core applies to live2d");
    let posed = core.pose(&live2d).expect("posed");
    assert_ne!(
        posed.checksum, rest.checksum,
        "MouthOpen 0.5 must move the bound drawable off its rest pose"
    );

    // Backend 2: the facestate panel — the same core,
    // unchanged, drives a different model class.
    let mut panel = panel_driver();
    core.apply(&mut panel).expect("core applies to panel");
    let panel_pose = core.pose(&panel).expect("panel pose");
    assert_eq!(panel_pose.backend, "facestate-panel");
    assert_eq!(panel_pose.elements, 2);
    let expected: BTreeMap<String, f64> =
        BTreeMap::from([("MouthOpen".to_string(), 0.5), ("Smile".to_string(), 0.25)]);
    assert_eq!(panel.state(), &expected);

    assert_eq!(
        core.intent(),
        &intent_before,
        "applying to two backends must not mutate the core"
    );
}

#[test]
fn unknown_parameter_is_refused_by_name_on_both_backends() {
    let mut bad = CharacterCore::new();
    bad.set("Nope", 1.0).expect("intent itself is well-formed");

    let mut live2d = live2d_driver("unknown-live2d");
    let error = bad.apply(&mut live2d).expect_err("live2d refuses");
    assert_eq!(error.code(), "LMN-AVD-002");
    assert!(error.message().contains("live2d-moc3"), "{error}");
    assert!(error.message().contains("Nope"), "{error}");

    let mut panel = panel_driver();
    let error = bad.apply(&mut panel).expect_err("panel refuses");
    assert_eq!(error.code(), "LMN-AVD-002");
    assert!(error.message().contains("facestate-panel"), "{error}");
    assert!(error.message().contains("Nope"), "{error}");
}

#[test]
fn backend_error_mid_apply_stops_the_apply() {
    // Sorted order: MouthOpen (applies), Nope (refused),
    // Smile (must never be sent).
    let mut core = CharacterCore::new();
    core.set("MouthOpen", 0.5).expect("intent sets");
    core.set("Nope", 1.0).expect("intent sets");
    core.set("Smile", 0.25).expect("intent sets");

    let mut panel = panel_driver();
    let error = core.apply(&mut panel).expect_err("apply stops");
    assert!(error.message().contains("Nope"), "{error}");
    assert_eq!(panel.state()["MouthOpen"], 0.5, "earlier parameter stands");
    assert_eq!(
        panel.state()["Smile"],
        0.0,
        "later parameter was never sent"
    );
}

#[test]
fn nonfinite_and_out_of_range_values_are_refused_by_name() {
    let mut core = CharacterCore::new();
    let error = core.set("MouthOpen", f32::NAN).expect_err("NaN refused");
    assert_eq!(error.code(), "LMN-AVD-001");
    assert!(core.intent().is_empty(), "refused intent is not recorded");

    let mut panel = panel_driver();
    let error = panel
        .set_parameter("MouthOpen", 1.5)
        .expect_err("out-of-range refused, not clamped");
    assert_eq!(error.code(), "LMN-AVD-003");
    assert!(error.message().contains("facestate-panel"), "{error}");
    assert_eq!(panel.state()["MouthOpen"], 0.0);

    let mut live2d = live2d_driver("nonfinite-live2d");
    let error = live2d
        .set_parameter("MouthOpen", f32::INFINITY)
        .expect_err("non-finite refused at the backend too");
    assert_eq!(error.code(), "LMN-AVD-001");
}

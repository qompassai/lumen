//! Register law battery: validation half (a valid spec per
//! register compiles) + adversarial half (each refusal has a
//! planted spec that must be refused, by name).
use lumen_phase1::register::{HairMode, ProductionSpec, Register};

fn base(reg: Register) -> ProductionSpec {
    let mut s: ProductionSpec = serde_json::from_str(&format!(
        r#"{{"format":"lumen-production-spec/1","register":"{}","title":"t","features":{{"sss_enabled":false,"band_quantisation":false,"ramp_set":null,"hair":"card"}},"materials":[],"scenes":[],"layers":[],"composite":null}}"#,
        reg.name()
    ))
    .unwrap();
    s.materials = vec![lumen_phase1::register::MaterialSet {
        name: "set".into(),
        register: reg,
    }];
    s
}

#[test]
fn valid_spec_per_register_compiles() {
    for reg in [Register::Cel, Register::StylisedReal, Register::Photoreal] {
        let mut s = base(reg);
        if reg == Register::StylisedReal {
            s.features.ramp_set = Some(vec!["key-ramp".to_string()]);
        }
        if reg == Register::Photoreal {
            s.features.hair = HairMode::StrandPhysical;
            s.features.sss_enabled = true;
        }
        let rec = s.validate().expect("valid spec compiles");
        assert_eq!(rec.register, reg);
        assert_eq!(rec.spec_hash, s.spec_hash());
    }
}

#[test]
fn fixture_specs_compile() {
    for f in ["spec-cel.json", "spec-stylised.json", "spec-photoreal.json"] {
        let text = std::fs::read_to_string(format!("tests/fixtures/{f}")).unwrap();
        ProductionSpec::parse(&text).unwrap_or_else(|r| panic!("{f}: {r}"));
    }
}

#[test]
fn missing_register_is_refused_by_name() {
    let text = r#"{"format":"lumen-production-spec/1","title":"t","features":{"sss_enabled":false,"band_quantisation":false,"ramp_set":null,"hair":"card"}}"#;
    let err = ProductionSpec::parse(text).unwrap_err();
    assert_eq!(err.code, "MissingRegister");
    assert!(err.message.contains("register"));
}

#[test]
fn register_is_part_of_the_hash() {
    let a = base(Register::Cel);
    let mut b = a.clone();
    b.register = Some(Register::Photoreal);
    b.materials[0].register = Register::Photoreal;
    b.features.hair = HairMode::StrandPhysical;
    assert_ne!(
        a.spec_hash(),
        b.spec_hash(),
        "changing only the register changes the hash"
    );
}

#[test]
fn refusal_a_cel_sss() {
    let mut s = base(Register::Cel);
    s.features.sss_enabled = true;
    let e = s.validate().unwrap_err();
    assert_eq!(e.code, "CelSssRefused");
    assert!(e.message.contains("cel") && e.message.contains("sss_enabled"));
}

#[test]
fn refusal_b_photoreal_band_quantisation() {
    let mut s = base(Register::Photoreal);
    s.features.hair = HairMode::StrandPhysical;
    s.features.band_quantisation = true;
    let e = s.validate().unwrap_err();
    assert_eq!(e.code, "PhotorealBandQuantisationRefused");
    assert!(e.message.contains("photoreal") && e.message.contains("band_quantisation"));
}

#[test]
fn refusal_c_stylised_real_unnamed_ramp() {
    for ramp in [None, Some(vec![]), Some(vec!["  ".to_string()])] {
        let mut s = base(Register::StylisedReal);
        s.features.ramp_set = ramp;
        let e = s.validate().unwrap_err();
        assert_eq!(e.code, "StylisedRealUnnamedRampSetRefused");
        assert!(e.message.contains("stylised-real") && e.message.contains("ramp_set"));
    }
}

#[test]
fn refusal_d_photoreal_palette_hair() {
    let mut s = base(Register::Photoreal);
    s.features.hair = HairMode::PaletteOnly;
    let e = s.validate().unwrap_err();
    assert_eq!(e.code, "PhotorealPaletteHairRefused");
    assert!(e.message.contains("photoreal") && e.message.contains("hair"));
}

#[test]
fn refusal_e_material_register_mismatch() {
    let mut s = base(Register::Cel);
    s.materials[0].register = Register::Photoreal;
    let e = s.validate().unwrap_err();
    assert_eq!(e.code, "MaterialRegisterMismatchRefused");
    assert!(e.message.contains("materials"));
}

#[test]
fn scene_override_is_named_and_recorded() {
    let mut s = base(Register::Cel);
    s.scenes = vec![lumen_phase1::register::SceneEntry {
        name: "plate-shot".into(),
        register_override: Some(Register::Photoreal),
    }];
    let rec = s.validate().expect("named override is lawful");
    assert_eq!(
        rec.scene_overrides,
        vec![("plate-shot".to_string(), Register::Photoreal)]
    );
}

#[test]
fn refusal_f_mixed_layers_without_composite() {
    let mut s = base(Register::Cel);
    s.layers = vec![
        lumen_phase1::register::LayerEntry {
            name: "char".into(),
            register: Register::Cel,
        },
        lumen_phase1::register::LayerEntry {
            name: "env".into(),
            register: Register::Photoreal,
        },
    ];
    let e = s.validate().unwrap_err();
    assert_eq!(e.code, "UndeclaredCrossRegisterLayersRefused");
    // With the composite declared and listing both layers: lawful.
    s.composite = Some(lumen_phase1::register::CompositeDecl {
        layers: vec!["char".into(), "env".into()],
    });
    let rec = s.validate().expect("declared composite is lawful");
    assert_eq!(rec.composite_layers.len(), 2);
    // A composite whose list omits a layer: refused.
    s.composite = Some(lumen_phase1::register::CompositeDecl {
        layers: vec!["char".into()],
    });
    assert_eq!(
        s.validate().unwrap_err().code,
        "CompositeLayerListIncompleteRefused"
    );
}

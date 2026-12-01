//! Gates for `lumen-style-table/1`: parsing, freeze
//! identity, layered resolution, the freeze census, and
//! animated-style evaluation. Every gate carries its
//! positive control: the planted unknown ID, the planted
//! duplicate, the malformed curve.

use lumen_style::{
    CurveKey, ResolvedStyle, Resolver, Scope, StyleDef, StyleKind, StyleTable, table_to_value,
};

fn color(id: &str, rgba: [f64; 4]) -> StyleDef {
    StyleDef {
        id: id.to_string(),
        kind: StyleKind::Color {
            color: rgba,
            curve: None,
        },
    }
}

fn studio_table() -> StyleTable {
    let value = table_to_value(
        "trial-studio",
        Scope::Studio,
        &[
            color("fur", [0.91, 0.58, 0.25, 1.0]),
            color("sky", [0.45, 0.68, 0.95, 1.0]),
            StyleDef {
                id: "costume.cloth".to_string(),
                kind: StyleKind::Texture {
                    texture: "cloth-weave-01".to_string(),
                },
            },
        ],
    );
    let text = serde_json::to_string(&value).expect("authored value serializes");
    StyleTable::parse(&text).expect("authored table passes the validation gate")
}

#[test]
fn authored_table_round_trips_and_freeze_is_a_fixpoint() {
    let table = studio_table();
    let frozen = table.freeze();
    // Re-parsing the frozen canonical bytes yields the same
    // canonical bytes and the same hash: freeze is a
    // fixpoint, not a one-way door.
    let reparsed = StyleTable::parse(&frozen.canonical).expect("frozen bytes re-parse");
    assert_eq!(reparsed.to_canonical_json(), frozen.canonical);
    assert_eq!(reparsed.document_hash(), frozen.hash);
    assert_eq!(frozen.hash.len(), 64);
}

#[test]
fn twin_parses_are_byte_identical() {
    let value = table_to_value("twin", Scope::Scene, &[color("a", [0.1, 0.2, 0.3, 1.0])]);
    let text = serde_json::to_string(&value).unwrap();
    let a = StyleTable::parse(&text).unwrap();
    let b = StyleTable::parse(&text).unwrap();
    assert_eq!(a.to_canonical_json(), b.to_canonical_json());
    assert_eq!(a.document_hash(), b.document_hash());
}

/// PLANTED CONTROL: an id no table carries must fail
/// resolution and the freeze census loudly, by name.
#[test]
fn unknown_style_id_fails_loudly() {
    let studio = studio_table();
    let resolver = Resolver::new(None, Some(&studio));

    let err = resolver.resolve("costume.missing", 0).unwrap_err();
    assert_eq!(err.code, "STY-201");
    assert!(err.message.contains("costume.missing"), "{}", err.message);

    let err = resolver
        .freeze_census(&["fur", "costume.missing"])
        .unwrap_err();
    assert_eq!(err.code, "STY-201");
    assert!(err.message.contains("costume.missing"), "{}", err.message);

    // The table's own resolution carries the same refusal.
    let err = studio.resolve("costume.missing", 0).unwrap_err();
    assert_eq!(err.code, "STY-201");
}

/// PLANTED CONTROL: a duplicated id in one table is a
/// refusal, never a silent shadow.
#[test]
fn duplicate_style_id_is_refused() {
    let text = r#"{"format":"lumen-style-table/1","name":"dup","scope":"studio","styles":[
        {"id":"fur","kind":"color","color":[1.0,0.0,0.0,1.0]},
        {"id":"fur","kind":"color","color":[0.0,1.0,0.0,1.0]}
    ]}"#;
    let err = StyleTable::parse(text).unwrap_err();
    assert_eq!(err.code, "STY-202");
    assert!(err.message.contains("fur"), "{}", err.message);
}

#[test]
fn malformed_documents_are_refused_with_their_codes() {
    // Wrong format stamp.
    let err = StyleTable::parse(
        r#"{"format":"lumen-style-table/9","name":"x","scope":"studio","styles":[]}"#,
    )
    .unwrap_err();
    assert_eq!(err.code, "STY-102");

    // Unknown field.
    let err = StyleTable::parse(
        r#"{"format":"lumen-style-table/1","name":"x","scope":"studio","styles":[],"bogus":1}"#,
    )
    .unwrap_err();
    assert_eq!(err.code, "STY-101");

    // Colour component out of range.
    let err = StyleTable::parse(
        r#"{"format":"lumen-style-table/1","name":"x","scope":"studio","styles":[
            {"id":"a","kind":"color","color":[1.5,0.0,0.0,1.0]}]}"#,
    )
    .unwrap_err();
    assert_eq!(err.code, "STY-205");

    // Colour with the wrong component count.
    let err = StyleTable::parse(
        r#"{"format":"lumen-style-table/1","name":"x","scope":"studio","styles":[
            {"id":"a","kind":"color","color":[1.0,0.0,0.0]}]}"#,
    )
    .unwrap_err();
    assert_eq!(err.code, "STY-205");

    // A texture style carrying a colour is a shape refusal.
    let err = StyleTable::parse(
        r#"{"format":"lumen-style-table/1","name":"x","scope":"studio","styles":[
            {"id":"a","kind":"texture","texture":"t-1","color":[1.0,0.0,0.0,1.0]}]}"#,
    )
    .unwrap_err();
    assert_eq!(err.code, "STY-101");

    // An empty texture reference names no asset.
    let err = StyleTable::parse(
        r#"{"format":"lumen-style-table/1","name":"x","scope":"studio","styles":[
            {"id":"a","kind":"texture","texture":""}]}"#,
    )
    .unwrap_err();
    assert_eq!(err.code, "STY-203");
}

/// PLANTED CONTROL: curve keys that do not strictly
/// increase (or a curve with a single key) are refusals —
/// the interpolation is never left to guess.
#[test]
fn malformed_curves_are_refused() {
    let unsorted = r#"{"format":"lumen-style-table/1","name":"x","scope":"scene","styles":[
        {"id":"sky","kind":"color","color":[0.0,0.0,0.0,1.0],"curve":{"keys":[
            {"frame":48,"color":[0.0,0.0,0.0,1.0]},
            {"frame":0,"color":[1.0,1.0,1.0,1.0]}]}}]}"#;
    let err = StyleTable::parse(unsorted).unwrap_err();
    assert_eq!(err.code, "STY-203");

    let single = r#"{"format":"lumen-style-table/1","name":"x","scope":"scene","styles":[
        {"id":"sky","kind":"color","color":[0.0,0.0,0.0,1.0],"curve":{"keys":[
            {"frame":0,"color":[1.0,1.0,1.0,1.0]}]}}]}"#;
    let err = StyleTable::parse(single).unwrap_err();
    assert_eq!(err.code, "STY-203");
}

fn animated_sky() -> StyleTable {
    let value = table_to_value(
        "grade-scene",
        Scope::Scene,
        &[StyleDef {
            id: "sky".to_string(),
            kind: StyleKind::Color {
                color: [0.5, 0.75, 1.0, 1.0],
                curve: Some(vec![
                    CurveKey {
                        frame: 0,
                        color: [0.5, 0.75, 1.0, 1.0],
                    },
                    CurveKey {
                        frame: 48,
                        color: [0.0, 0.25, 0.5, 1.0],
                    },
                ]),
            },
        }],
    );
    let text = serde_json::to_string(&value).unwrap();
    StyleTable::parse(&text).unwrap()
}

/// An animated style evaluates to the curve's values: the
/// exact key colours at the key frames, the exact linear
/// midpoint between them, and the held key colours outside
/// the key range.
#[test]
fn animated_style_evaluates_to_curve_values() {
    let table = animated_sky();
    let at = |frame: i64| match table.resolve("sky", frame).unwrap() {
        ResolvedStyle::Color(c) => c,
        other => panic!("sky must resolve to a colour, got {other:?}"),
    };
    assert_eq!(at(0), [0.5, 0.75, 1.0, 1.0]);
    assert_eq!(at(48), [0.0, 0.25, 0.5, 1.0]);
    // Frame 24 is t = 0.5 exactly: each component is the
    // arithmetic midpoint of the keys (binary-exact values,
    // so exact equality is the correct gate).
    assert_eq!(at(24), [0.25, 0.5, 0.75, 1.0]);
    // Outside the range the nearest key holds.
    assert_eq!(at(-120), [0.5, 0.75, 1.0, 1.0]);
    assert_eq!(at(960), [0.0, 0.25, 0.5, 1.0]);
    // Resolution is a pure function: a second evaluation is
    // the same value, bit for bit.
    assert_eq!(at(31), at(31));
}

#[test]
fn texture_style_resolves_to_its_reference() {
    let studio = studio_table();
    assert_eq!(
        studio.resolve("costume.cloth", 12).unwrap(),
        ResolvedStyle::Texture("cloth-weave-01".to_string())
    );
}

/// The scene layer shadows the studio layer by ID; the
/// studio layer still supplies what the scene does not
/// carry; the census counts which scope supplied each
/// reference.
#[test]
fn scene_shadows_studio_and_census_counts_scopes() {
    let studio = studio_table();
    let scene_value = table_to_value(
        "shot-12-scene",
        Scope::Scene,
        &[color("fur", [0.30, 0.22, 0.40, 1.0])],
    );
    let scene = StyleTable::parse(&serde_json::to_string(&scene_value).unwrap()).unwrap();
    let resolver = Resolver::new(Some(&scene), Some(&studio));

    assert_eq!(resolver.scope_of("fur"), Some(Scope::Scene));
    assert_eq!(resolver.scope_of("sky"), Some(Scope::Studio));
    assert_eq!(resolver.scope_of("nope"), None);

    assert_eq!(
        resolver.resolve("fur", 0).unwrap(),
        ResolvedStyle::Color([0.30, 0.22, 0.40, 1.0]),
        "the scene value, not the studio value"
    );
    assert_eq!(
        resolver.resolve("sky", 0).unwrap(),
        ResolvedStyle::Color([0.45, 0.68, 0.95, 1.0]),
        "the studio value, reached through the scene layer"
    );

    let census = resolver
        .freeze_census(&["fur", "sky", "fur", "costume.cloth"])
        .unwrap();
    assert_eq!(census.checked, 4);
    assert_eq!(census.from_scene, 2);
    assert_eq!(census.from_studio, 2);
}

//! End-to-end tests for the `torogao-pyoko/1` converter:
//! the shipped map's hash pin, the conversion of a
//! synthetic IR through the public surface, and the
//! planted controls — doctored IRs must be refused with
//! their `TP-` codes, never converted.

use lumen_viseme::error::VisemeError;
use lumen_viseme::pyoko_map::{PYOKO_MAP_JSON, PYOKO_MAP_JSON_SHA256};
use lumen_viseme::{PyokoMap, convert, parse_ir, sha256_hex};

fn ir(parameters: &[&str], keyframes: &str) -> Vec<u8> {
    let params: Vec<String> = parameters
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect();
    format!(
        "{{\"version\":1,\"ticks_per_second\":100,\"source_seconds\":2.0,\
         \"duration_seconds\":2.0,\"parameters\":[{}],\"keyframes\":[{keyframes}]}}",
        params.join(",")
    )
    .into_bytes()
}

const CANONICAL: [&str; 15] = [
    "jaw_open",
    "lip_seal",
    "a",
    "i",
    "u",
    "e",
    "o",
    "smile",
    "brow_raise",
    "brow_furrow",
    "blink",
    "breath",
    "head_pitch",
    "head_yaw",
    "eye_wide",
];

fn keyframe(tick: u64, values: &[f64; 15]) -> String {
    let rendered: Vec<String> = values.iter().map(|v| v.to_string()).collect();
    format!("{{\"tick\":{tick},\"values\":[{}]}}", rendered.join(","))
}

#[test]
fn shipped_map_data_hashes_to_the_recorded_constant() {
    assert_eq!(sha256_hex(PYOKO_MAP_JSON.as_bytes()), PYOKO_MAP_JSON_SHA256);
}

#[test]
fn conversion_names_the_unmapped_six() {
    let mut values = [0.0f64; 15];
    values[0] = 0.9; // jaw_open: strong, and homeless by the ledger
    values[2] = 0.8; // a
    let bytes = ir(&CANONICAL, &keyframe(0, &values));
    let document = parse_ir(&bytes).expect("IR parses");
    let track = convert(&document, &PyokoMap::load().expect("map"), "cd34", None)
        .expect("conversion succeeds");
    assert_eq!(
        track.report.parameters_unmapped,
        vec![
            "jaw_open",
            "lip_seal",
            "smile",
            "breath",
            "head_pitch",
            "head_yaw"
        ]
    );
    let parsed: serde_json::Value = serde_json::from_str(track.to_json()).expect("track parses");
    // jaw_open has no track anywhere in the document;
    // the only emitted track is Fac_Mth_Aa.
    let tracks = parsed["group"]["tracks"].as_array().expect("tracks");
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["channel"], "Fac_Mth_Aa");
    assert_eq!(parsed["provenance"]["converter"], "torogao-pyoko/1");
    assert_eq!(parsed["provenance"]["source_sha256"], "cd34");
}

#[test]
fn parameter_order_in_the_document_is_resolved_by_name() {
    // The same signal with the parameter list reversed
    // must convert identically: indices follow names.
    let mut values = [0.0f64; 15];
    values[2] = 0.8; // a, canonical order
    let forward = ir(&CANONICAL, &keyframe(0, &values));
    let mut reversed_names: Vec<&str> = CANONICAL.to_vec();
    reversed_names.reverse();
    let mut reversed_values = [0.0f64; 15];
    reversed_values[15 - 1 - 2] = 0.8; // a, reversed order
    let reversed = ir(&reversed_names, &keyframe(0, &reversed_values));
    let map = PyokoMap::load().expect("map");
    let a = convert(&parse_ir(&forward).expect("IR"), &map, "cd34", None).expect("convert");
    let b = convert(&parse_ir(&reversed).expect("IR"), &map, "cd34", None).expect("convert");
    assert_eq!(a.to_json(), b.to_json());
}

#[test]
fn planted_controls_are_refused() {
    let cases: Vec<(Vec<u8>, &str)> = vec![
        // A unit parameter doctored past 1.
        (
            ir(
                &CANONICAL,
                &keyframe(
                    0,
                    &[
                        0.0, 0.0, 1.7, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0,
                    ],
                ),
            ),
            "TP-IR-OUT-OF-RANGE",
        ),
        // A string in place of a number is a parse
        // failure (JSON has no NaN token to smuggle).
        (
            ir(
                &CANONICAL,
                "{\"tick\":0,\"values\":[0,0,\"x\",0,0,0,0,0,0,0,0,0,0,0,0]}",
            ),
            "TP-IR-MALFORMED",
        ),
        // An unknown parameter name.
        (
            ir(
                &[
                    "jaw_open",
                    "lip_seal",
                    "a",
                    "i",
                    "u",
                    "e",
                    "o",
                    "smirk",
                    "brow_raise",
                    "brow_furrow",
                    "blink",
                    "breath",
                    "head_pitch",
                    "head_yaw",
                    "eye_wide",
                ],
                &keyframe(0, &[0.0; 15]),
            ),
            "TP-IR-UNMAPPED-PARAMETER",
        ),
        // A missing canonical parameter.
        (
            ir(
                &[
                    "jaw_open",
                    "lip_seal",
                    "a",
                    "i",
                    "u",
                    "e",
                    "o",
                    "smile",
                    "brow_raise",
                    "brow_furrow",
                    "blink",
                    "breath",
                    "head_pitch",
                    "head_yaw",
                ],
                "{\"tick\":0,\"values\":[0,0,0,0,0,0,0,0,0,0,0,0,0,0]}",
            ),
            "TP-IR-MALFORMED",
        ),
    ];
    for (bytes, code) in cases {
        let err: VisemeError = parse_ir(&bytes).expect_err("doctored IR must refuse");
        assert_eq!(err.code(), code, "case expecting {code}");
    }
}

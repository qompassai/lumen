//! Item-3 gate (lumen leg): the extended
//! `estate-faceparams/1` reader, the governed
//! `Param*` -> `Fac_` mapping, group mapped-or-refused
//! reporting, and the gesture side channel.
//!
//! The fixture `fixture/faceparams-1/extended-take.jsonl`
//! was generated from the executable spec of record
//! (`facetrack/groups.py` `GROUP_SPEC` in the C4 lane) —
//! header groups and every group channel value come from
//! that spec, none invented here. It parses unchanged
//! through the spec lane's own Python reader
//! (`facetrack/stream.load_stream_extended`).

use lumen_facestate::FacestateError;
use lumen_facestate::faceparams::{
    FACE_PARAM_MAP, GROUP_SPEC, apply_face_frame, parse_faceparams_stream,
};

fn fixture() -> String {
    std::fs::read_to_string(format!(
        "{}/tests/fixture/faceparams-1/extended-take.jsonl",
        env!("CARGO_MANIFEST_DIR")
    ))
    .expect("extended take fixture readable")
}

fn refusal(text: &str) -> FacestateError {
    parse_faceparams_stream(text).expect_err("take must refuse")
}

#[test]
fn extended_take_parses_with_groups_and_gestures_intact() {
    let take = parse_faceparams_stream(&fixture()).expect("extended take parses");
    assert_eq!(take.header.params.len(), 11);
    assert_eq!(take.header.groups.len(), 3);
    assert_eq!(take.header.groups[0].channels.len(), 132);
    assert_eq!(take.header.groups[1].channels.len(), 63);
    assert_eq!(take.header.groups[2].channels.len(), 63);
    assert_eq!(take.frames.len(), 2);

    let frame = &take.frames[0];
    assert_eq!(frame.g["pose"].len(), 132);
    assert_eq!(frame.g["hand_left"].len(), 63);
    assert_eq!(frame.g["hand_right"].len(), 63);
    // Planted spot values, generated from GROUP_SPEC.
    assert_eq!(frame.g["pose"]["LeftShoulder_X"], 0.25);
    assert_eq!(frame.g["pose"]["LeftShoulder_Y"], 0.5);
    assert_eq!(frame.g["pose"]["LeftShoulder_Z"], -1.0);
    assert_eq!(frame.g["pose"]["LeftShoulder_V"], 0.9);
    assert_eq!(frame.g["hand_left"]["IndexFingerTip_Y"], 0.75);
    assert_eq!(frame.g["hand_right"]["PinkyTip_Z"], 1.5);
    assert_eq!(frame.aux["ear_l"], 0.21);

    // Gestures read back exactly, as discrete records.
    assert_eq!(frame.gestures.len(), 2);
    assert_eq!(frame.gestures[0].gesture_type, "Thumb_Up");
    assert_eq!(frame.gestures[0].hand, "R");
    assert_eq!(frame.gestures[0].t, 0.0);
    assert_eq!(frame.gestures[0].score, 0.87);
    assert_eq!(frame.gestures[1].gesture_type, "Victory");
    assert_eq!(frame.gestures[1].hand, "L");
    assert_eq!(frame.gestures[1].score, 0.5);

    // Second frame carries no group block and no gestures:
    // absent means not present, nothing invented.
    let plain = &take.frames[1];
    assert!(plain.g.is_empty());
    assert!(plain.gestures.is_empty());
}

#[test]
fn face_params_land_on_the_expected_fac_channels() {
    let take = parse_faceparams_stream(&fixture()).expect("extended take parses");
    let applied = apply_face_frame(&take.frames[0]);
    // Planted face set: EyeLOpen 0.25, EyeROpen 1.0,
    // BrowLY 0.6, BrowRY -0.4 (mean 0.1), MouthOpenY 0.8,
    // MouthForm -0.7.
    assert_eq!(applied.fac["Fac_Eye_L_Open"], 0.25);
    assert_eq!(applied.fac["Fac_Eye_R_Open"], 1.0);
    assert_eq!(applied.fac["Fac_Mth_Open"], 0.8);
    assert!((applied.fac["Fac_Ebr_Up"] - 0.1).abs() < 1e-9);
    assert_eq!(applied.fac["Fac_Ebr_Down"], 0.0);
    assert_eq!(applied.fac["Fac_Mth_Smile"], 0.0);
    assert_eq!(applied.fac["Fac_Mth_L_Up"], 0.0);
    assert_eq!(applied.fac["Fac_Mth_R_Up"], 0.0);
    assert_eq!(applied.fac["Fac_Mth_L_Down"], 0.7);
    assert_eq!(applied.fac["Fac_Mth_R_Down"], 0.7);
    assert_eq!(applied.fac.len(), 10);
    // The five params with no governed morph home are
    // named, not dropped.
    assert_eq!(
        applied.unmapped_params,
        [
            "ParamAngleX",
            "ParamAngleY",
            "ParamAngleZ",
            "ParamEyeBallX",
            "ParamEyeBallY"
        ]
    );
    // Gestures surface as event records, not channel data.
    assert_eq!(applied.gestures.len(), 2);
    assert_eq!(applied.gestures[0].gesture_type, "Thumb_Up");
    assert!(!applied.fac.keys().any(|name| name.contains("Thumb")));
}

#[test]
fn group_channels_are_refused_by_name_with_zero_silent_drops() {
    let take = parse_faceparams_stream(&fixture()).expect("extended take parses");
    let applied = apply_face_frame(&take.frames[0]);
    let total: usize = GROUP_SPEC.iter().map(|group| group.channels.len()).sum();
    assert_eq!(total, 258);
    assert_eq!(applied.refused_group_channels.len(), total);
    for name in [
        "pose/LeftShoulder_X",
        "pose/RightFootIndex_V",
        "hand_left/IndexFingerTip_Y",
        "hand_right/PinkyTip_Z",
    ] {
        assert!(
            applied
                .refused_group_channels
                .iter()
                .any(|entry| entry == name),
            "{name} named in the refused list"
        );
    }
    // No group channel leaked into the driven state.
    assert!(applied.fac.keys().all(|name| name.starts_with("Fac_")));
}

#[test]
fn face_only_legacy_take_still_parses() {
    let legacy = concat!(
        "{\"format\":\"estate-faceparams/1\",\"params\":[",
        "{\"id\":\"ParamEyeLOpen\",\"min\":0.0,\"max\":1.0,\"default\":1.0}]}\n",
        "{\"i\":0,\"t\":0.0,\"face\":true,\"p\":{\"ParamEyeLOpen\":0.5},\"aux\":{}}\n",
        "{\"i\":1,\"t\":0.033,\"face\":false,\"p\":{\"ParamEyeLOpen\":0.5},\"aux\":{}}\n"
    );
    let take = parse_faceparams_stream(legacy).expect("legacy take parses");
    assert!(take.header.groups.is_empty());
    assert_eq!(take.frames.len(), 2);
    let applied = apply_face_frame(&take.frames[0]);
    assert_eq!(applied.fac["Fac_Eye_L_Open"], 0.5);
    assert!(applied.refused_group_channels.is_empty());
}

#[test]
fn mapping_table_covers_all_eleven_params() {
    assert_eq!(FACE_PARAM_MAP.len(), 11);
    for row in FACE_PARAM_MAP {
        assert!(
            !row.rule.is_empty(),
            "{} carries a rule or reason",
            row.param
        );
        assert_eq!(row.mapped, !row.fac_channels.is_empty(), "{}", row.param);
    }
}

// ------------------------------------------------------------------
// Adversarial half: every refusal by name, no panic.
// ------------------------------------------------------------------

fn mutated(old: &str, new: &str) -> String {
    let text = fixture();
    assert!(text.contains(old), "fixture carries {old}");
    text.replacen(old, new, 1)
}

#[test]
fn unknown_group_id_refused_by_name() {
    let err = refusal(&mutated("\"pose\":", "\"torso\":"));
    assert!(err.message().contains("unknown_group_id: torso"), "{err}");
}

#[test]
fn unknown_group_channel_refused_by_name() {
    let err = refusal(&mutated("\"Nose_X\"", "\"Nose_W\""));
    assert!(
        err.message().contains("unknown_group_channel: pose/Nose_W"),
        "{err}"
    );
}

#[test]
fn group_channel_out_of_range_refused_by_name() {
    let err = refusal(&mutated(
        "\"LeftShoulder_X\": 0.25",
        "\"LeftShoulder_X\": 3.5",
    ));
    assert!(
        err.message()
            .contains("group_channel_out_of_range: pose/LeftShoulder_X"),
        "{err}"
    );
}

#[test]
fn unknown_face_param_refused_by_name() {
    let err = refusal(&mutated("\"ParamAngleX\": 10.0", "\"ParamAngleW\": 10.0"));
    assert!(
        err.message().contains("unknown_face_param: ParamAngleW"),
        "{err}"
    );
}

#[test]
fn face_param_out_of_range_refused_by_name() {
    let err = refusal(&mutated("\"ParamAngleX\": 10.0", "\"ParamAngleX\": 31.0"));
    assert!(
        err.message().contains("param_out_of_range: ParamAngleX"),
        "{err}"
    );
}

#[test]
fn unknown_gesture_type_refused_by_name() {
    let err = refusal(&mutated("\"Thumb_Up\"", "\"Wave\""));
    assert!(
        err.message().contains("unknown_gesture_type: Wave"),
        "{err}"
    );
}

#[test]
fn gesture_none_is_refused_as_not_an_event() {
    let err = refusal(&mutated("\"Thumb_Up\"", "\"None\""));
    assert!(err.message().contains("gesture_none_not_event"), "{err}");
}

#[test]
fn gesture_unknown_hand_and_bad_score_refused_by_name() {
    let err = refusal(&mutated("\"hand\": \"R\"", "\"hand\": \"X\""));
    assert!(err.message().contains("gesture_unknown_hand: X"), "{err}");
    let err = refusal(&mutated("\"score\": 0.87", "\"score\": 1.5"));
    assert!(
        err.message().contains("gesture_score_out_of_range"),
        "{err}"
    );
}

#[test]
fn malformed_streams_refuse_without_panic() {
    for text in [
        "",
        "not json\n",
        "{\"format\":\"other/9\"}\n",
        "{\"format\":\"estate-faceparams/1\"}\n{\"i\":0}\n",
        "{\"format\":\"estate-faceparams/1\"}\n{\"i\":0,\"t\":0.0,\"face\":true,\"p\":{\"ParamEyeLOpen\":\"wide\"}}\n",
    ] {
        let err = refusal(text);
        assert_eq!(err.code(), "TG-FACESTATE-MALFORMED", "{text:?} -> {err}");
    }
}

//! W1 remainders-lane controls (Mocap Transposition
//! Programme, 2026-11-30): the source-FK drop-fold cure.
//!
//! A drop-listed joint is not DRIVEN onto a target joint,
//! but its channel still composes into its mapped
//! descendants' world transforms — the source FK is a
//! measurement of the source motion, and the drop list
//! governs target driving, never the source's own
//! kinematics. The ASF mapping drop-lists the articulated
//! `upperback` and `lowerneck` segments; pre-cure, the
//! source FK froze drop-listed joints at rest, deleting
//! their motion from the source's world transforms (the
//! dominant term in the dance arm-direction error then
//! attributed to twist degradation: with the freeze, the
//! core's humerus segment direction sat 7.3 degrees off
//! the oracle's on the dance fixture).
//!
//! Gates, on the real CMU dance fixture (subject 05,
//! trial 05_02), crate reference rig:
//! - Direction mode (its solve reads source FK positions
//!   and world deltas): zeroing the drop-listed
//!   upperback/lowerneck channels must CHANGE the driven
//!   upper-body channels (head, upper_arm.L) and must
//!   NOT change the leg channels.
//! - Delta mode (locals are ancestor-invariant by
//!   construction — an ancestor's rotation cancels
//!   between parent and child world deltas): the same
//!   zeroing must change exactly the boundary channels
//!   whose target parent chain crosses the folded
//!   segments (chest, neck) and leave the arm channels
//!   invariant.
//! - Zeroing a drop-listed LEAF (lthumb — no descendants,
//!   nothing driven from it) must leave the clip
//!   byte-identical in both modes (drop semantics for
//!   target driving are preserved).

use lumen_engine::rig::Rig;
use lumen_ingest::asfamc::ingest_asfamc;
use lumen_ingest::mapping;
use lumen_ingest::retarget::{DeviationBounds, IngestOutput, IngestRequest, RotationMode};

fn corpus_file(subject: &str, file: &str) -> Vec<u8> {
    let dir = std::env::var("LUMEN_INGEST_CMU_DIR").unwrap_or_else(|_| {
        "/home/phaedrus/.local/share/pax/ingest-corpus-cmu-20261130/data/all_asfamc/subjects"
            .to_string()
    });
    let path = format!("{dir}/{subject}/{file}");
    std::fs::read(&path).unwrap_or_else(|e| panic!("corpus file {path} unreadable ({e})"))
}

/// Zeroes every AMC value on the named bones' lines (the
/// frame-number lines and headers carry no bone name and
/// are untouched).
fn zero_bones(amc: &[u8], bones: &[&str]) -> Vec<u8> {
    let text = String::from_utf8(amc.to_vec()).expect("amc is utf8");
    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some(name) if bones.contains(&name) => {
                let n = fields.count();
                out.push_str(name);
                for _ in 0..n {
                    out.push_str(" 0");
                }
                out.push('\n');
            }
            _ => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    out.into_bytes()
}

fn dance(amc: &[u8], mode: RotationMode) -> IngestOutput {
    let rig_doc = mapping::reference_rig_value();
    let rig = Rig::from_value(&rig_doc).expect("reference rig parses");
    let asf = corpus_file("05", "05.asf");
    let request = IngestRequest {
        clip_name: "remainders-dance".to_string(),
        rate_num: 120,
        rate_den: 1,
        bounds: DeviationBounds::default(),
        rotation_mode: mode,
        contact_lock: false,
    };
    let (out, _record, _profile, _mapping) =
        ingest_asfamc(&asf, amc, "05", &rig, &rig_doc, &request).expect("dance ingest");
    out
}

/// One channel's key values from a frozen clip document,
/// by target joint name + property.
fn channel(clip_bytes: &[u8], name: &str, property: &str) -> Vec<serde_json::Value> {
    let doc: serde_json::Value = serde_json::from_slice(clip_bytes).expect("clip document parses");
    for ch in doc["channels"].as_array().expect("channels list") {
        let target = &ch["target"];
        if target["name"] == name && target["property"] == property {
            return ch["keys"]
                .as_array()
                .expect("channel keys")
                .iter()
                .map(|k| k["value"].clone())
                .collect();
        }
    }
    panic!("channel {name}.{property} absent from clip");
}

#[test]
fn dropped_spine_channels_compose_in_direction_mode() {
    let amc = corpus_file("05", "05_02.amc");
    let full = dance(&amc, RotationMode::Direction);
    let folded = dance(
        &zero_bones(&amc, &["upperback", "lowerneck"]),
        RotationMode::Direction,
    );
    // The direction solve reads the source FK: the folded
    // segments' motion must reach the driven upper body.
    for name in ["head", "upper_arm.L"] {
        assert_ne!(
            channel(&full.clip_bytes, name, "rotation"),
            channel(&folded.clip_bytes, name, "rotation"),
            "{name} rotation must change when the drop-listed \
             upperback/lowerneck channels zero (their motion \
             composes into the source FK the solve reads)"
        );
    }
    // And it must NOT reach the legs.
    for name in ["upper_leg.L", "upper_leg.R"] {
        assert_eq!(
            channel(&full.clip_bytes, name, "rotation"),
            channel(&folded.clip_bytes, name, "rotation"),
            "{name} rotation must not depend on upper-body channels"
        );
    }
}

#[test]
fn dropped_spine_channels_move_delta_boundary_only() {
    let amc = corpus_file("05", "05_02.amc");
    let full = dance(&amc, RotationMode::WorldDelta);
    let folded = dance(
        &zero_bones(&amc, &["upperback", "lowerneck"]),
        RotationMode::WorldDelta,
    );
    // Delta locals are ancestor-invariant except at the
    // boundary: the mapped joints whose target parent
    // chain crosses a folded segment (chest rides the
    // folded back, neck rides the folded neck segment).
    for name in ["chest", "neck"] {
        assert_ne!(
            channel(&full.clip_bytes, name, "rotation"),
            channel(&folded.clip_bytes, name, "rotation"),
            "{name} rotation is a fold boundary and must change"
        );
    }
    for name in ["head", "upper_arm.L", "upper_leg.L"] {
        assert_eq!(
            channel(&full.clip_bytes, name, "rotation"),
            channel(&folded.clip_bytes, name, "rotation"),
            "{name} delta local is ancestor-invariant and must not change"
        );
    }
}

#[test]
fn dropped_leaf_channel_still_reaches_nothing() {
    let amc = corpus_file("05", "05_02.amc");
    for mode in [RotationMode::WorldDelta, RotationMode::Direction] {
        let full = dance(&amc, mode);
        let leaf = dance(&zero_bones(&amc, &["lthumb"]), mode);
        assert_eq!(
            full.clip_bytes, leaf.clip_bytes,
            "a drop-listed leaf with no driven descendants must \
             leave the clip byte-identical (drop semantics for \
             target driving are preserved)"
        );
    }
}

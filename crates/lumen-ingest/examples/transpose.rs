//! Phase C driver (Mocap Transposition Programme): one
//! transposition per invocation, through the shared core.
//!
//! Modes:
//!   asf  --asf F --amc F --subject NN
//!   bvh  --bvh F --profile-name NAME
//!   mocap --draft F
//! Common: --rig F --mapping F --name NAME --rate N (default
//! 60) --out DIR. Writes DIR/clip.json (the frozen clip
//! bytes), DIR/record.json (the ingest record), and prints a
//! one-line JSON summary. Refusals exit non-zero with the
//! typed refusal on stderr — fail-closed, named.

use std::process::ExitCode;

use lumen_engine::rig::Rig;
use lumen_ingest::asfamc::{parse_amc, parse_asf, profile_document};
use lumen_ingest::bvh::{parse_bvh, profile_document as bvh_profile_document, to_source_motion};
use lumen_ingest::mapping::Mapping;
use lumen_ingest::mocap::to_source_motion as mocap_to_source_motion;
use lumen_ingest::motion::SourceMotion;
use lumen_ingest::profile::{JointClass, Profile};
use lumen_ingest::retarget::{DeviationBounds, IngestRequest, RotationMode, ingest};
use serde_json::Value;

fn arg(args: &[String], key: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == key).map(|w| w[1].clone())
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().cloned().unwrap_or_default();
    let read = |key: &str| -> Result<String, String> {
        let path = arg(&args, key).ok_or_else(|| format!("missing {key}"))?;
        std::fs::read_to_string(&path).map_err(|e| format!("read {path}: {e}"))
    };
    let rig_doc: Value =
        serde_json::from_str(&read("--rig")?).map_err(|e| format!("rig parse: {e}"))?;
    let rig = Rig::from_value(&rig_doc).map_err(|e| format!("rig: {e}"))?;
    let mapping = Mapping::parse(read("--mapping")?.as_bytes()).map_err(|e| format!("{e}"))?;
    let rate: u64 = arg(&args, "--rate")
        .and_then(|s| s.parse().ok())
        .unwrap_or(60);

    let (profile, motion): (Profile, SourceMotion) = match mode.as_str() {
        "asf" => {
            let asf_path = arg(&args, "--asf").ok_or("missing --asf")?;
            let amc_path = arg(&args, "--amc").ok_or("missing --amc")?;
            let subject = arg(&args, "--subject").ok_or("missing --subject")?;
            let asf = std::fs::read(&asf_path).map_err(|e| format!("read asf: {e}"))?;
            let amc = std::fs::read(&amc_path).map_err(|e| format!("read amc: {e}"))?;
            let skel = parse_asf(&asf).map_err(|e| format!("{e}"))?;
            let profile = Profile::from_value(&profile_document(&skel, &subject))
                .map_err(|e| format!("{e}"))?;
            let mut motion = parse_amc(&amc, &skel).map_err(|e| format!("{e}"))?;
            motion.profile = profile.name.clone();
            (profile, motion)
        }
        "bvh" => {
            let bvh_path = arg(&args, "--bvh").ok_or("missing --bvh")?;
            let name = arg(&args, "--profile-name").ok_or("missing --profile-name")?;
            let bytes = std::fs::read(&bvh_path).map_err(|e| format!("read bvh: {e}"))?;
            let file = parse_bvh(&bytes).map_err(|e| format!("{e}"))?;
            let doc = bvh_profile_document(&file, &name, &|joint| {
                // Required = the ASF core chain (the joints a
                // mapping must carry); structural aggregates
                // (hip joints, wrists, finger/thumb stubs,
                // intermediate back/neck segments) are Optional
                // so a mapping may drop-list them by name, the
                // ASF adapter's own classification.
                const CORE: &[&str] = &[
                    "root",
                    "lowerback",
                    "thorax",
                    "upperneck",
                    "head",
                    "lclavicle",
                    "lhumerus",
                    "lradius",
                    "lhand",
                    "rclavicle",
                    "rhumerus",
                    "rradius",
                    "rhand",
                    "lfemur",
                    "ltibia",
                    "lfoot",
                    "ltoes",
                    "rfemur",
                    "rtibia",
                    "rfoot",
                    "rtoes",
                ];
                if CORE.contains(&joint) {
                    JointClass::Required
                } else {
                    JointClass::Optional
                }
            });
            let profile = Profile::from_value(&doc).map_err(|e| format!("{e}"))?;
            let motion = to_source_motion(&file, &profile).map_err(|e| format!("{e}"))?;
            (profile, motion)
        }
        "mocap" => {
            let draft_path = arg(&args, "--draft").ok_or("missing --draft")?;
            let bytes = std::fs::read(&draft_path).map_err(|e| format!("read draft: {e}"))?;
            let profile_doc: Value = serde_json::from_str(&read("--profile")?)
                .map_err(|e| format!("profile parse: {e}"))?;
            let profile = Profile::from_value(&profile_doc).map_err(|e| format!("{e}"))?;
            let (motion, _losses) =
                mocap_to_source_motion(&bytes, &profile).map_err(|e| format!("{e}"))?;
            (profile, motion)
        }
        other => return Err(format!("unknown mode {other:?}")),
    };

    let name = arg(&args, "--name").unwrap_or_else(|| "transposition".to_string());
    let out_dir = arg(&args, "--out").ok_or("missing --out")?;
    let mut bounds = DeviationBounds::default();
    if let Some(v) = arg(&args, "--bound-translation-m").and_then(|s| s.parse().ok()) {
        bounds.translation_m = v;
    }
    if let Some(v) = arg(&args, "--bound-rotation-deg").and_then(|s| s.parse().ok()) {
        bounds.rotation_deg = v;
    }
    let rotation_mode = match arg(&args, "--rotation-mode").as_deref() {
        None | Some("world-delta") => RotationMode::WorldDelta,
        Some("direction") => RotationMode::Direction,
        Some(other) => return Err(format!("unknown --rotation-mode {other:?}")),
    };
    let request = IngestRequest {
        clip_name: name,
        rate_num: rate,
        rate_den: 1,
        bounds,
        rotation_mode,
        contact_lock: args.iter().any(|a| a == "--contact-lock"),
    };
    let output = ingest(&profile, &mapping, &rig, &rig_doc, &motion, &request)
        .map_err(|e| format!("{e}"))?;
    std::fs::create_dir_all(&out_dir).map_err(|e| format!("mkdir: {e}"))?;
    std::fs::write(format!("{out_dir}/clip.json"), &output.clip_bytes)
        .map_err(|e| format!("write clip: {e}"))?;
    let record = serde_json::to_string_pretty(&output.record.to_value())
        .map_err(|e| format!("record: {e}"))?;
    std::fs::write(format!("{out_dir}/record.json"), record)
        .map_err(|e| format!("write record: {e}"))?;
    println!(
        "{{\"ok\":true,\"clip_bytes\":{},\"freeze\":{:?}}}",
        output.clip_bytes.len(),
        output.record.clip_freeze_sha256
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("REFUSAL {e}");
            ExitCode::FAILURE
        }
    }
}

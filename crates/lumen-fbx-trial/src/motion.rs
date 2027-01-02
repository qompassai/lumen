//! FBX animation -> motion-clip/2 via the Phase 0 retarget
//! core, for files whose skeleton matches a registered
//! profile (the trial exercises `mixamo`, the profile the
//! estate's Mixamo-rigged corpus files carry).
//!
//! Sampling: the loader's evaluator at 30 fps over the
//! default stack; local translations are converted from the
//! loader's metres into profile units (Mixamo: centimetres)
//! by the profile's own `unit_meters`. The core does the
//! retarget, the refusal discipline, and the freeze — this
//! module only adapts.

use serde_json::{json, Value};

use lumen_ingest::mapping::{reference_rig, reference_rig_value, registered_mapping};
use lumen_ingest::motion::{JointChannel, JointKey, RotationKey, SourceMotion};
use lumen_ingest::profile::registered_profile;
use lumen_ingest::retarget::{ingest, DeviationBounds, IngestRequest, RotationMode};

pub fn to_motion_clip(scene: &fbx_rs::Scene, profile_name: &str, clip_name: &str) -> Value {
    let profile = match registered_profile(profile_name) {
        Ok(p) => p,
        Err(e) => return json!({"error": format!("profile: {e}")}),
    };
    let mapping = match registered_mapping(profile_name) {
        Ok(m) => m,
        Err(e) => return json!({"error": format!("mapping: {e}")}),
    };
    let rig = reference_rig();
    let rig_doc = reference_rig_value();

    // The motion path takes the longest stack: in estate
    // files the default stack is routinely a static bind
    // take while the performance lives in a later stack.
    let stack_idx = match scene
        .animation_stacks()
        .iter()
        .enumerate()
        .max_by(|a, b| {
            (a.1.time_end - a.1.time_begin)
                .partial_cmp(&(b.1.time_end - b.1.time_begin))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(i, _)| i)
    {
        Some(i) => i,
        None => return json!({"error": "file has no animation stack"}),
    };
    let all_stacks: Vec<Value> = scene
        .animation_stacks()
        .iter()
        .map(|s| json!({"name": s.name, "duration_s": s.time_end - s.time_begin}))
        .collect();
    let stack = &scene.animation_stacks()[stack_idx];
    let duration = (stack.time_end - stack.time_begin).max(0.0);
    if duration <= 0.0 {
        return json!({"error": "default animation stack has zero duration"});
    }
    let fps = 30.0f64;
    let frames = ((duration * fps).ceil() as usize).min(3600);

    // Node lookup by name (first occurrence wins; duplicates
    // are reported).
    let mut by_name: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    let mut dupes: Vec<String> = Vec::new();
    for (i, n) in scene.nodes().iter().enumerate() {
        if by_name.insert(n.name(), i).is_some() {
            dupes.push(n.name().to_string());
        }
    }

    let mut found: Vec<String> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    let mut channels: Vec<JointChannel> = Vec::new();
    // Sample once per frame, then slice per joint.
    let mut evals: Vec<fbx_rs::EvaluatedScene> = Vec::with_capacity(frames + 1);
    for f in 0..=frames {
        let t = stack.time_begin + (f as f64) / fps;
        match scene.evaluate(Some(stack_idx), t) {
            Ok(ev) => evals.push(ev),
            Err(e) => return json!({"error": format!("evaluate at frame {f}: {e}")}),
        }
    }
    let unit = profile.unit_meters;
    for joint in &profile.joints {
        match by_name.get(joint.name.as_str()) {
            Some(&ni) => {
                found.push(joint.name.clone());
                let mut keys: Vec<JointKey> = Vec::with_capacity(frames + 1);
                for (f, ev) in evals.iter().enumerate() {
                    let lt = &ev.nodes[ni].local_transform;
                    keys.push(JointKey {
                        frame: f as i64,
                        translation: Some([
                            lt.translation[0] / unit,
                            lt.translation[1] / unit,
                            lt.translation[2] / unit,
                        ]),
                        rotation: Some(RotationKey::Quat(lt.rotation)),
                    });
                }
                channels.push(JointChannel {
                    joint: joint.name.clone(),
                    keys,
                });
            }
            None => missing.push(joint.name.clone()),
        }
    }

    let motion = SourceMotion {
        profile: profile.name.clone(),
        frame_time: 1.0 / fps,
        joints: channels,
        morphs: Vec::new(),
    };
    let request = IngestRequest {
        clip_name: clip_name.to_string(),
        rate_num: 30,
        rate_den: 1,
        bounds: DeviationBounds::default(),
        // Port cure (2027-01-01 landing): IngestRequest gained these
        // two fields on main after this crate's branch forked. The
        // values are main's own baseline at every call site of record
        // (WorldDelta; contact lock opt-in, default off), which is
        // the behaviour this crate had before the fields existed.
        rotation_mode: RotationMode::WorldDelta,
        contact_lock: false,
    };
    match ingest(&profile, &mapping, &rig, &rig_doc, &motion, &request) {
        Ok(out) => json!({
            "profile": profile_name,
            "stack": stack.name,
            "all_stacks": all_stacks,
            "duration_s": duration,
            "frames": frames + 1,
            "joints_found": found,
            "joints_missing": missing,
            "duplicate_node_names": dupes,
            "clip": out.clip_document,
            "record": out.record.to_value(),
        }),
        Err(e) => json!({
            "profile": profile_name,
            "stack": stack.name,
            "all_stacks": all_stacks,
            "duration_s": duration,
            "joints_found": found,
            "joints_missing": missing,
            "duplicate_node_names": dupes,
            "refusal": {"code": e.code(), "message": e.message()},
        }),
    }
}

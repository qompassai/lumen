//! Shader Naga gate gates (clip-validator parity cure,
//! 2026-12-20) — the lumen side of the `torogao-motion-clip/2`
//! shader contract now runs the full Naga parse + validation
//! torogao-format has run since its rung H6.
//!
//! Three claims, each gated below:
//!
//! 1. CROSS-ENGINE AGREEMENT: a frozen shader clip produced
//!    by torogao-format itself (its committed golden, carried
//!    here verbatim as an inline fixture on the
//!    segments-census precedent — cross-engine agreement is
//!    the fixture's whole purpose) validates in this core,
//!    its freeze hash reproduces, and this core's
//!    `shader_spirv_sha256` reproduces the SPIR-V hash
//!    torogao-format recorded for the module.
//! 2. THE MISS ENUMERATION: WGSL shapes the pre-gate
//!    validator provably passed — every contract check clean,
//!    every `var<uniform>` the source declares present in the
//!    module's contract list (proven mechanically below with
//!    a replica of the old substring scan) — refuse at the
//!    Naga gate as `TG-CLIP-SHADER-NAGA`. The classes:
//!    undeclared identifier, syntax error, type mismatch,
//!    duplicate definition, assignment to a uniform.
//! 3. THE TOROGAO MALFORMED FIXTURE: torogao's own
//!    `naga-invalid` golden case (the planted `param_Fluter`
//!    typo) refuses here with the same code.
//! 4. PROFILE INDEPENDENCE: the writer options are pinned
//!    in code (`spirv_options`), because Naga's
//!    `Options::default()` adds `WriterFlags::DEBUG` only
//!    under debug assertions — over the default, claim 1's
//!    reproduction held in debug builds and failed at
//!    every release-profile gate (root-caused 2026-12-25,
//!    gap item 11). This battery is therefore gate
//!    evidence in BOTH profiles; a green debug run alone
//!    does not discharge it.

use lumen_engine::clip::{shader_spirv_sha256, validate_document};
use serde_json::{Value, json};

/// The freeze hash torogao-format recorded for the frozen
/// shader golden below.
const TOROGAO_GOLDEN_FREEZE_SHA256: &str =
    "c56665d1db41173391277ee0bbbe6e11d8c514bd83c8eec4b95607c4b3832272";

/// The SPIR-V hash torogao-format recorded for the golden's
/// `hair_flutter` module in its `shader_spirv` freeze field.
const TOROGAO_GOLDEN_SPIRV_SHA256: &str =
    "0ce49337190556e02d54b187937bef82420e3ec29dfbfb9261557809c58e4c2c";

/// A frozen shader clip, byte for byte as torogao-format
/// froze it (its committed `shader.clip.json` golden, H6
/// form: the freeze block carries `shader_spirv`).
const TOROGAO_FROZEN_SHADER: &str = r##"{"channels":[{"keys":[{"frame":0,"interp":"linear","key_type":"keyframe","value":0.25},{"frame":48,"interp":"step","key_type":"keyframe","value":0.25}],"target":{"kind":"parameter","name":"Flutter","property":"value"}},{"keys":[{"frame":0,"interp":"step","key_type":"keyframe","value":[0.0,1.0,0.0]},{"frame":48,"interp":"step","key_type":"keyframe","value":[0.0,1.0,0.0]}],"target":{"kind":"joint","name":"Hips","property":"translation"}}],"format":"torogao-motion-clip\/2","freeze":{"band":"tier2-1e-6","compiler":"torogao-format motion_clip h0 (2026-11-27)","sha256":"c56665d1db41173391277ee0bbbe6e11d8c514bd83c8eec4b95607c4b3832272","shader_spirv":[{"module":"hair_flutter","sha256":"0ce49337190556e02d54b187937bef82420e3ec29dfbfb9261557809c58e4c2c"}]},"loop":{"end":48,"start":0},"name":"golden-shader","op_log":[{"actor":"human","op":"author shader golden","seq":0,"session":"h0-golden-authoring"},{"actor":"converter","op":"declare uniform contract","seq":1,"session":"h0-golden-authoring"}],"range":{"end":48,"start":0},"rate":{"den":1,"num":24},"rig":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","shaders":[{"hook":"post_skin_displacement","name":"hair_flutter","source":"\/\/ Hair flutter: a tick-driven wave over the skinned vertex,\n\/\/ scaled by the clip's Flutter parameter. The tick is the\n\/\/ only time this module ever reads.\nvar<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nvar<uniform> joint_matrices: array<mat4x4<f32>, 64>;\nvar<uniform> morph_weights: array<f32, 32>;\nfn flutter_phase() -> f32 {\n  return f32(tick % 48u) \/ 48.0 * param_Flutter;\n}\n","uniforms":[{"name":"tick","type":"u32"},{"name":"param:Flutter","type":"f32"},{"name":"joint_matrices","type":"mat4[]"},{"name":"morph_weights","type":"f32[]"}]}]}"##;

/// Torogao's `naga-invalid` malformed golden, verbatim: the
/// module declares the right uniforms, but its body reads
/// `param_Fluter`, which does not exist.
const TOROGAO_NAGA_INVALID: &str = r##"{"channels":[{"keys":[{"frame":0,"interp":"linear","key_type":"keyframe","value":0.25},{"frame":48,"interp":"step","key_type":"keyframe","value":0.25}],"target":{"kind":"parameter","name":"Flutter","property":"value"}},{"keys":[{"frame":0,"interp":"step","key_type":"keyframe","value":[0.0,1.0,0.0]},{"frame":48,"interp":"step","key_type":"keyframe","value":[0.0,1.0,0.0]}],"target":{"kind":"joint","name":"Hips","property":"translation"}}],"format":"torogao-motion-clip/2","loop":{"end":48,"start":0},"name":"golden-shader","op_log":[{"actor":"human","op":"author shader golden","seq":0,"session":"h0-golden-authoring"},{"actor":"converter","op":"declare uniform contract","seq":1,"session":"h0-golden-authoring"}],"range":{"end":48,"start":0},"rate":{"den":1,"num":24},"rig":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","shaders":[{"hook":"post_skin_displacement","name":"hair_flutter","source":"// Hair flutter: a tick-driven wave over the skinned vertex,\n// scaled by the clip's Flutter parameter. The tick is the\n// only time this module ever reads.\nvar<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nvar<uniform> joint_matrices: array<mat4x4<f32>, 64>;\nvar<uniform> morph_weights: array<f32, 32>;\nfn flutter_phase() -> f32 {\n  return f32(tick % 48u) / 48.0 * param_Fluter;\n}\n","uniforms":[{"name":"tick","type":"u32"},{"name":"param:Flutter","type":"f32"},{"name":"joint_matrices","type":"mat4[]"},{"name":"morph_weights","type":"f32[]"}]}]}"##;

/// The old validator's substring scan, replicated so the
/// miss fixtures can *prove* they passed it: the scan finds
/// `var<uniform>` declarations and returns their identifiers.
fn substring_scan_uniform_identifiers(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = source;
    while let Some(position) = rest.find("var<uniform>") {
        let after = &rest[position + "var<uniform>".len()..];
        let name: String = after
            .trim_start()
            .chars()
            .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
            .collect();
        if !name.is_empty() {
            found.push(name);
        }
        rest = after;
    }
    found
}

/// A working clip carrying one shader module whose contract
/// declares the tick and the clip's Flutter parameter; the
/// module's WGSL is the caller's source.
fn doc_with_source(source: &str) -> Value {
    json!({
        "format": "torogao-motion-clip/2",
        "name": "naga-gate-fixture",
        "rig": "a".repeat(64),
        "rate": {"num": 60, "den": 1},
        "range": {"start": 0, "end": 24},
        "loop": null,
        "channels": [
            {
                "target": {"kind": "joint", "name": "root", "property": "translation"},
                "keys": [
                    {"frame": 0, "value": [0.0, 1.0, 0.0], "interp": "step"},
                    {"frame": 24, "value": [0.0, 1.0, 0.0], "interp": "step"}
                ]
            },
            {
                "target": {"kind": "parameter", "name": "Flutter", "property": "value"},
                "keys": [
                    {"frame": 0, "value": 0.25, "interp": "linear"},
                    {"frame": 24, "value": 0.25, "interp": "step"}
                ]
            }
        ],
        "op_log": [{"seq": 0, "actor": "agent", "session": "test", "op": "author"}],
        "shaders": [{
            "name": "hair_flutter",
            "hook": "post_skin_displacement",
            "uniforms": [
                {"name": "tick", "type": "u32"},
                {"name": "param:Flutter", "type": "f32"}
            ],
            "source": source
        }]
    })
}

/// The contract-clean module: declares exactly the uniforms
/// its contract declares, parses, and type-checks.
const GOOD_SOURCE: &str = "var<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nfn flutter_phase() -> f32 {\n  return f32(tick % 48u) / 48.0 * param_Flutter;\n}\n";

/// The miss classes: each source declares exactly the
/// contract's uniforms (so the substring scan and every
/// contract check pass) and fails only inside Naga.
const MISSES: [(&str, &str); 5] = [
    (
        "undeclared identifier",
        "var<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nfn flutter_phase() -> f32 {\n  return f32(tick % 48u) / 48.0 * param_Fluter;\n}\n",
    ),
    (
        "syntax error (unbalanced brace)",
        "var<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nfn flutter_phase() -> f32 {\n  return f32(tick % 48u) / 48.0 * param_Flutter;\n",
    ),
    (
        "type mismatch (u32 read into an f32 binding)",
        "var<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nfn flutter_phase() -> f32 {\n  let scaled: f32 = tick;\n  return scaled * param_Flutter;\n}\n",
    ),
    (
        "duplicate definition",
        "var<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nfn flutter_phase() -> f32 {\n  return f32(tick % 48u) / 48.0 * param_Flutter;\n}\nfn flutter_phase() -> f32 {\n  return param_Flutter;\n}\n",
    ),
    (
        "assignment to a uniform (read-only address space)",
        "var<uniform> tick: u32;\nvar<uniform> param_Flutter: f32;\nfn flutter_phase() -> f32 {\n  tick = tick + 1u;\n  return f32(tick % 48u) / 48.0 * param_Flutter;\n}\n",
    ),
];

#[test]
fn the_contract_clean_module_validates() {
    validate_document(&doc_with_source(GOOD_SOURCE)).expect("the good module validates");
}

#[test]
fn substring_scan_misses_refuse_at_the_naga_gate() {
    for (class, source) in MISSES {
        // Proof the pre-gate validator passed this shape:
        // the substring scan finds only uniforms the
        // contract declares, so the scan's one source-side
        // check (every WGSL uniform is contract-declared)
        // holds, and the JSON-side contract is the fixed
        // clean one in `doc_with_source`.
        let found = substring_scan_uniform_identifiers(source);
        assert_eq!(
            found,
            ["tick", "param_Flutter"],
            "{class}: the fixture must declare exactly the contract uniforms"
        );
        let refused = validate_document(&doc_with_source(source));
        assert_eq!(
            refused.expect_err("the miss must refuse").code(),
            "TG-CLIP-SHADER-NAGA",
            "{class} must refuse at the Naga gate"
        );
    }
}

#[test]
fn torogao_frozen_shader_clip_validates_and_its_hashes_reproduce() {
    let doc: Value = serde_json::from_str(TOROGAO_FROZEN_SHADER).expect("the golden parses");
    let report = validate_document(&doc).expect("torogao's frozen shader clip validates here");
    assert_eq!(
        report.freeze_sha256.as_deref(),
        Some(TOROGAO_GOLDEN_FREEZE_SHA256),
        "the freeze hash reproduces"
    );
    let source = doc["shaders"][0]["source"]
        .as_str()
        .expect("the golden carries WGSL source");
    assert_eq!(
        shader_spirv_sha256(source).expect("the golden module emits SPIR-V"),
        TOROGAO_GOLDEN_SPIRV_SHA256,
        "this core's SPIR-V hash equals the one torogao-format recorded"
    );
}

#[test]
fn torogao_naga_invalid_fixture_refuses_with_the_same_code() {
    let doc: Value = serde_json::from_str(TOROGAO_NAGA_INVALID).expect("the fixture parses");
    let refused = validate_document(&doc);
    assert_eq!(
        refused
            .expect_err("the naga-invalid fixture must refuse")
            .code(),
        "TG-CLIP-SHADER-NAGA"
    );
}

//! Parameter binding: the runtime layer between the clip
//! grammar's expression parameters and a presented scene.
//!
//! The facestate seat (`faceseat`) drives a rig's `Fac_`
//! panel from recipes and baked lines; it does not consume
//! the clip grammar's *parameter* channels. Those parameters
//! are the 22 of `moondeep-rig-hierarchy/1`, the set the
//! MoonDeep clips author against, and the Solenne hand-off
//! (Solenne x Sable record, 2026-11-30, hand-off item 1;
//! FOLLOWON-RECORD 2026-12-01 section 7.1) named their state
//! exactly: five had a `Fac_` morph target, and seventeen
//! had no runtime target at all — "several need a
//! material/shader layer, not morphs". Torogao closed its
//! side of that gap in its G-3 lane (record of record,
//! 2026-12-11); this module is lumen's side, implemented
//! independently from the hand-off specification and the
//! binding contract that record states (Bloch law: no
//! torogao source is carried; the table below is grammar
//! data of record, not code).
//!
//! Every one of the 22 parameters is bound to a named
//! mechanism in [`PARAM_BINDINGS`]:
//!
//! - `Morph` — a panel morph target, driven at value/1000.
//!   The mechanism's evidence is the morph's measured
//!   displacement region (the G-3 lane's panel census),
//!   never the morph's name alone.
//! - `MorphInverse` — the same morph driven negatively
//!   (panel ranges here are host-side drive ranges; the
//!   presenter clamps to its own value range).
//! - `Material` — a named material uniform: the
//!   material/shader layer the hand-off predicted for the
//!   sheen/flush family.
//! - `BoneOffset` — a named joint's rotation offset, in
//!   radians at full per-mille deflection, applied
//!   additively over the clip's authored joint channel.
//! - `RootOffset` — the armature root translation offset,
//!   in metres at full per-mille deflection.
//! - `Derived` — a procedural oscillator input: the
//!   parameter parameterises a wave the evaluator
//!   synthesises on integer frames (breath / tremble
//!   families).
//! - `CanonHeld` — bound, but held at zero by a canon rule
//!   the binding names; a non-zero authored value is
//!   reported in [`FrameDrive::held`], never silently
//!   dropped and never silently applied.
//!
//! Parameter values are per-mille (0..=1000) as authored in
//! the clips, except `breath_wave` / `tremble_wave`, which
//! are signed per-mille (-1000..=1000), and `breath_rate`,
//! which is breaths/min x10. Evaluation is a pure function
//! of (parameters, integer frame, integer rate): the same
//! inputs produce byte-identical drive output (the D-1397
//! twin criterion).

use std::collections::BTreeMap;
use std::f64::consts::TAU;

use crate::eval::EvalError;

/// The mechanism class a parameter is bound to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingKind {
    /// A panel morph target, driven at value/1000.
    Morph,
    /// A panel morph target, driven at -(value/1000).
    MorphInverse,
    /// A named material uniform, driven at value/1000.
    Material,
    /// A joint rotation offset (euler XYZ radians at 1000).
    BoneOffset,
    /// The root translation offset (metres at 1000).
    RootOffset,
    /// A procedural-oscillator parameter (no direct target).
    Derived,
    /// Bound but held at zero by the named canon rule.
    CanonHeld,
}

/// One parameter's binding: the parameter name, its
/// mechanism class, the mechanism's target, and the
/// full-deflection scale (radians for `BoneOffset`, metres
/// for `RootOffset`, unitless otherwise).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamBinding {
    /// Clip parameter name (the grammar's parameter id).
    pub param: &'static str,
    /// Mechanism class.
    pub kind: BindingKind,
    /// Mechanism target: morph name, material uniform name,
    /// joint name(s) joined by `+`, or the canon rule for
    /// `CanonHeld`.
    pub target: &'static str,
    /// Full-deflection scale (see the struct docs).
    pub scale: f64,
}

/// The five parameters that already had a `Fac_` render
/// target in the Solenne staging (record of record,
/// 2026-11-30).
pub const LEGACY_FAC_PARAMS: [&str; 5] = [
    "eyelid_aperture",
    "brow_raise",
    "brow_angle",
    "mouth_open",
    "mouth_shape",
];

/// The full 22-parameter binding table, in the grammar's
/// own order (`moondeep-rig-hierarchy/1`). The 17 entries
/// after the five legacy `Fac_` parameters are the Solenne
/// hand-off's unbound set, bound here for lumen.
pub const PARAM_BINDINGS: &[ParamBinding] = &[
    // -- The legacy five (mechanisms as staged in
    //    2026-11-30, re-expressed in this table's
    //    vocabulary).
    ParamBinding {
        param: "eyelid_aperture",
        kind: BindingKind::Morph,
        target: "Fac_Eye_HalfClose",
        scale: 1.0,
    },
    ParamBinding {
        param: "brow_raise",
        kind: BindingKind::Morph,
        target: "Fac_Ebr_Up",
        scale: 1.0,
    },
    ParamBinding {
        param: "brow_angle",
        kind: BindingKind::Morph,
        target: "Fac_Ebr_Angry",
        scale: 1.0,
    },
    ParamBinding {
        param: "mouth_open",
        kind: BindingKind::Morph,
        target: "Fac_Mth_Open",
        scale: 1.0,
    },
    ParamBinding {
        param: "mouth_shape",
        kind: BindingKind::Morph,
        target: "Fac_Mth_Smile",
        scale: 1.0,
    },
    // -- The seventeen (Solenne hand-off item 1).
    // Pupil size: the panel's pupil morph measurably
    // displaces only pupil-plane vertices (G-3 census: 28
    // verts, centroid on the pupil plane); dilation is
    // that morph driven negatively.
    ParamBinding {
        param: "pupil_dilate",
        kind: BindingKind::MorphInverse,
        target: "Fac_Pupil_Shrink",
        scale: 1.0,
    },
    // Pupil shape: bound to the heart-pupil morph, but held
    // at zero for Solenne — heart pupils are Prima's and
    // Alma's signature (MoonDeep hierarchy note; Solenne's
    // clips author it at constant 0, "recorded, never
    // faked").
    ParamBinding {
        param: "pupil_shape",
        kind: BindingKind::CanonHeld,
        target: "Fac_Pupil_Heart held: signature of Prima/Alma, not Solenne",
        scale: 0.0,
    },
    // The sheen/flush family: material uniforms, as the
    // hand-off predicted ("a material/shader layer, not
    // morphs").
    ParamBinding {
        param: "eye_gloss",
        kind: BindingKind::Material,
        target: "eye_gloss",
        scale: 1.0,
    },
    ParamBinding {
        param: "tear_sheen",
        kind: BindingKind::Material,
        target: "tear_sheen",
        scale: 1.0,
    },
    ParamBinding {
        param: "blush_intensity",
        kind: BindingKind::Material,
        target: "blush",
        scale: 1.0,
    },
    ParamBinding {
        param: "blush_spread",
        kind: BindingKind::Material,
        target: "blush_spread",
        scale: 1.0,
    },
    ParamBinding {
        param: "skin_flush",
        kind: BindingKind::Material,
        target: "flush",
        scale: 1.0,
    },
    ParamBinding {
        param: "skin_sheen",
        kind: BindingKind::Material,
        target: "skin_sheen",
        scale: 1.0,
    },
    // Breath: rate and depth parameterise the breath wave;
    // breath_wave is the wave itself when authored.
    ParamBinding {
        param: "breath_rate",
        kind: BindingKind::Derived,
        target: "breath oscillator frequency",
        scale: 0.0,
    },
    ParamBinding {
        param: "breath_depth",
        kind: BindingKind::Derived,
        target: "breath oscillator amplitude",
        scale: 0.0,
    },
    ParamBinding {
        param: "tremble_amp",
        kind: BindingKind::Derived,
        target: "tremble oscillator amplitude",
        scale: 0.0,
    },
    // Body register: bone and root offsets over the
    // authored joint channels.
    ParamBinding {
        param: "arch",
        kind: BindingKind::BoneOffset,
        target: "mixamorig:Spine",
        scale: -0.30,
    },
    ParamBinding {
        param: "tense",
        kind: BindingKind::BoneOffset,
        target: "mixamorig:LeftShoulder+mixamorig:RightShoulder",
        scale: 0.20,
    },
    ParamBinding {
        param: "recoil",
        kind: BindingKind::RootOffset,
        target: "root:-z",
        scale: 0.05,
    },
    ParamBinding {
        param: "settle",
        kind: BindingKind::RootOffset,
        target: "root:-y",
        scale: 0.03,
    },
    ParamBinding {
        param: "breath_wave",
        kind: BindingKind::BoneOffset,
        target: "mixamorig:Spine2",
        scale: 0.06,
    },
    ParamBinding {
        param: "tremble_wave",
        kind: BindingKind::BoneOffset,
        target: "mixamorig:Head",
        scale: 0.02,
    },
];

/// One frame of bound drive output: everything a presenter
/// needs, grouped by mechanism class.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FrameDrive {
    /// Morph weights by target name (may be negative for
    /// `MorphInverse` bindings; the presenter clamps to its
    /// own shape-key range).
    pub morphs: BTreeMap<String, f64>,
    /// Material uniform values by uniform name, 0.0..=1.0.
    pub material: BTreeMap<String, f64>,
    /// Joint rotation offsets (euler XYZ, radians) by joint
    /// name, additive over the authored joint channels.
    pub bones: BTreeMap<String, [f64; 3]>,
    /// Root translation offset in metres, additive.
    pub root_offset: [f64; 3],
    /// Parameters held at zero by a canon rule this frame,
    /// with the authored value that was held.
    pub held: BTreeMap<String, f64>,
}

/// The binding declared for `param`, if one exists.
fn binding(param: &str) -> Option<&'static ParamBinding> {
    PARAM_BINDINGS.iter().find(|b| b.param == param)
}

/// Whether `param` names a bound grammar parameter.
pub fn is_bound(param: &str) -> bool {
    binding(param).is_some()
}

/// Refuses by name if any parameter in `params` has no
/// binding. An unbound parameter is never silently dropped
/// (the hand-off's named loss, cured by making the loss
/// impossible to pass unnoticed).
pub fn require_bound(params: &BTreeMap<String, f64>) -> Result<(), EvalError> {
    for name in params.keys() {
        if binding(name).is_none() {
            return Err(EvalError::new(
                "LMN-EVAL-PARAM-UNBOUND",
                format!("clip parameter {name} has no runtime binding"),
            ));
        }
    }
    Ok(())
}

/// The breath wave at an integer frame, in raw per-mille:
/// the authored `breath_wave` when present, else
/// synthesised from `breath_rate` x `breath_depth` (one
/// full cycle per breath). A zero session rate or zero
/// depth silences the synthesis rather than dividing by
/// zero.
fn breath_wave(params: &BTreeMap<String, f64>, frame: i64, rate_hz: i64) -> f64 {
    if let Some(authored) = params.get("breath_wave") {
        return *authored;
    }
    // breath_rate is breaths/min x10; the grammar's resting
    // default is 120 (12 breaths/min).
    let breaths_per_min = params.get("breath_rate").copied().unwrap_or(120.0) / 10.0;
    let depth = params.get("breath_depth").copied().unwrap_or(0.0);
    if depth == 0.0 || rate_hz <= 0 {
        return 0.0;
    }
    let cycles = frame as f64 * (breaths_per_min / 60.0) / rate_hz as f64;
    (cycles * TAU).sin() * depth
}

/// The tremble wave at an integer frame, in raw per-mille:
/// the authored `tremble_wave` when present, else
/// synthesised from `tremble_amp` at a fixed 9 Hz (a
/// physiological tremor band), deterministic on integer
/// frames.
fn tremble_wave(params: &BTreeMap<String, f64>, frame: i64, rate_hz: i64) -> f64 {
    if let Some(authored) = params.get("tremble_wave") {
        return *authored;
    }
    let amp = params.get("tremble_amp").copied().unwrap_or(0.0);
    if amp == 0.0 || rate_hz <= 0 {
        return 0.0;
    }
    let cycles = frame as f64 * 9.0 / rate_hz as f64;
    (cycles * TAU).sin() * amp
}

/// Evaluates one frame of clip parameters into bound drive
/// output. `frame` and `rate_hz` are integers (time is
/// integer frames at a declared rate; float time never
/// enters).
pub fn evaluate(
    params: &BTreeMap<String, f64>,
    frame: i64,
    rate_hz: i64,
) -> Result<FrameDrive, EvalError> {
    require_bound(params)?;
    for (name, value) in params {
        if !value.is_finite() {
            return Err(EvalError::new(
                "LMN-EVAL-NONFINITE",
                format!("parameter {name} is not finite"),
            ));
        }
    }
    // Derived waves first: the wave parameters' own
    // BoneOffset bindings consume these values below.
    let breath = breath_wave(params, frame, rate_hz);
    let tremble = tremble_wave(params, frame, rate_hz);
    let mut drive = FrameDrive::default();
    for entry in PARAM_BINDINGS {
        let value = match entry.param {
            "breath_wave" => breath,
            "tremble_wave" => tremble,
            _ => params.get(entry.param).copied().unwrap_or(0.0),
        };
        let unit = value / 1000.0;
        match entry.kind {
            BindingKind::Morph => {
                *drive.morphs.entry(entry.target.to_string()).or_insert(0.0) += unit;
            }
            BindingKind::MorphInverse => {
                *drive.morphs.entry(entry.target.to_string()).or_insert(0.0) -= unit;
            }
            BindingKind::Material => {
                drive
                    .material
                    .insert(entry.target.to_string(), unit.clamp(0.0, 1.0));
            }
            BindingKind::BoneOffset => {
                for joint in entry.target.split('+') {
                    let offset = drive.bones.entry(joint.to_string()).or_insert([0.0; 3]);
                    offset[0] += unit * entry.scale;
                }
            }
            BindingKind::RootOffset => match entry.target {
                "root:-y" => drive.root_offset[1] -= unit * entry.scale,
                "root:-z" => drive.root_offset[2] -= unit * entry.scale,
                _ => {}
            },
            BindingKind::Derived => {}
            BindingKind::CanonHeld => {
                if value != 0.0 {
                    drive.held.insert(entry.param.to_string(), value);
                }
            }
        }
    }
    Ok(drive)
}

/// A blink envelope over integer frames: 1.0 at the blink's
/// centre frame, 0.0 outside `duration_frames`, linear
/// ramps between (the facestate blink declaration's
/// duration, expressed in frames by the host).
pub fn blink_envelope(frame: i64, centre: i64, duration_frames: i64) -> f64 {
    if duration_frames <= 0 {
        return 0.0;
    }
    let distance = (frame - centre).abs() as f64;
    let half = duration_frames as f64 / 2.0;
    if distance >= half {
        0.0
    } else {
        1.0 - distance / half
    }
}

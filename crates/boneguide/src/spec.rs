//! Data types of the port: the guide specification a caller supplies
//! (`boneguide-guide/1`) and the bone-layout specification the builder
//! emits (`boneguide-rig/1`).
//!
//! Both formats are data, not Blender side effects: every bone the
//! original add-on creates or reorients is one line in the rig, in a
//! fixed field order, so two runs over the same guide produce
//! byte-identical text. All coordinates are armature-local (see
//! `vec.rs` for why that is the parity space).

use crate::vec::Vec3;

/// A signed local axis: `+Y`, `-X`, ...
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axis {
    /// Axis letter: `X`, `Y` or `Z`.
    pub name: char,
    /// `+1.0` or `-1.0`.
    pub sign: f64,
}

impl Axis {
    pub const PLUS_Y: Axis = Axis {
        name: 'Y',
        sign: 1.0,
    };

    /// Parse a two-character signed axis string.
    pub fn parse(text: &str) -> Option<Axis> {
        let mut chars = text.chars();
        let sign = match chars.next()? {
            '+' => 1.0,
            '-' => -1.0,
            _ => return None,
        };
        let name = chars.next()?;
        if !matches!(name, 'X'..='Z') || chars.next().is_some() {
            return None;
        }
        Some(Axis { name, sign })
    }

    /// The canonical two-character form.
    pub fn to_text(self) -> String {
        let sign = if self.sign < 0.0 { '-' } else { '+' };
        format!("{sign}{}", self.name)
    }

    /// Coordinate index: X=0, Y=1, Z=2.
    pub fn index(self) -> usize {
        match self.name {
            'X' => 0,
            'Y' => 1,
            _ => 2,
        }
    }

    /// The same axis with the opposite sign (mirror rule).
    pub fn flipped(self) -> Axis {
        Axis {
            name: self.name,
            sign: -self.sign,
        }
    }

    /// Segment style is exactly primary `+Y` (connected bones); every
    /// other primary uses the joint-style layout.
    pub fn is_segment_style(self) -> bool {
        self.name == 'Y' && self.sign > 0.0
    }
}

/// Where a side identifier sits in a bone name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidePosition {
    Prefix,
    Suffix,
}

impl SidePosition {
    pub fn to_text(self) -> &'static str {
        match self {
            SidePosition::Prefix => "PREFIX",
            SidePosition::Suffix => "SUFFIX",
        }
    }
}

/// One of the 18 side-identifier naming presets, in the original's
/// `SIDE_PRESETS` order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SidePreset {
    pub identifier: &'static str,
    pub position: SidePosition,
    pub left: &'static str,
    pub right: &'static str,
}

/// The 18 presets of `constants.py`, in source order.
pub const SIDE_PRESETS: &[SidePreset] = &[
    SidePreset {
        identifier: "SUFFIX_DOT_L_R",
        position: SidePosition::Suffix,
        left: ".L",
        right: ".R",
    },
    SidePreset {
        identifier: "SUFFIX_DOT_l_r",
        position: SidePosition::Suffix,
        left: ".l",
        right: ".r",
    },
    SidePreset {
        identifier: "SUFFIX_UNDERSCORE_L_R",
        position: SidePosition::Suffix,
        left: "_L",
        right: "_R",
    },
    SidePreset {
        identifier: "SUFFIX_UNDERSCORE_l_r",
        position: SidePosition::Suffix,
        left: "_l",
        right: "_r",
    },
    SidePreset {
        identifier: "SUFFIX_DOT_LEFT_RIGHT",
        position: SidePosition::Suffix,
        left: ".Left",
        right: ".Right",
    },
    SidePreset {
        identifier: "SUFFIX_DOT_left_right",
        position: SidePosition::Suffix,
        left: ".left",
        right: ".right",
    },
    SidePreset {
        identifier: "SUFFIX_UNDERSCORE_LEFT_RIGHT",
        position: SidePosition::Suffix,
        left: "_Left",
        right: "_Right",
    },
    SidePreset {
        identifier: "SUFFIX_UNDERSCORE_left_right",
        position: SidePosition::Suffix,
        left: "_left",
        right: "_right",
    },
    SidePreset {
        identifier: "SUFFIX_DOT_LT_RT",
        position: SidePosition::Suffix,
        left: ".LT",
        right: ".RT",
    },
    SidePreset {
        identifier: "SUFFIX_DOT_lt_rt",
        position: SidePosition::Suffix,
        left: ".lt",
        right: ".rt",
    },
    SidePreset {
        identifier: "SUFFIX_DOT_LF_RG",
        position: SidePosition::Suffix,
        left: ".LF",
        right: ".RG",
    },
    SidePreset {
        identifier: "SUFFIX_DOT_lf_rg",
        position: SidePosition::Suffix,
        left: ".lf",
        right: ".rg",
    },
    SidePreset {
        identifier: "SUFFIX_DOT_LFT_RGT",
        position: SidePosition::Suffix,
        left: ".LFT",
        right: ".RGT",
    },
    SidePreset {
        identifier: "SUFFIX_DOT_lft_rgt",
        position: SidePosition::Suffix,
        left: ".lft",
        right: ".rgt",
    },
    SidePreset {
        identifier: "PREFIX_L_R",
        position: SidePosition::Prefix,
        left: "L_",
        right: "R_",
    },
    SidePreset {
        identifier: "PREFIX_l_r",
        position: SidePosition::Prefix,
        left: "l_",
        right: "r_",
    },
    SidePreset {
        identifier: "PREFIX_LEFT_RIGHT",
        position: SidePosition::Prefix,
        left: "Left_",
        right: "Right_",
    },
    SidePreset {
        identifier: "PREFIX_left_right",
        position: SidePosition::Prefix,
        left: "left_",
        right: "right_",
    },
];

/// Look up a preset by its identifier.
pub fn side_preset(identifier: &str) -> Option<&'static SidePreset> {
    SIDE_PRESETS.iter().find(|p| p.identifier == identifier)
}

/// Which side a label belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// What a pose bone's custom shape currently is, for the Add Controls
/// preservation rule (user shapes are kept; the tool's own widget may
/// be reassigned).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomShape {
    None,
    Widget,
    User,
}

impl CustomShape {
    pub fn to_text(self) -> &'static str {
        match self {
            CustomShape::None => "none",
            CustomShape::Widget => "widget",
            CustomShape::User => "user",
        }
    }

    pub fn parse(text: &str) -> Option<CustomShape> {
        match text {
            "none" => Some(CustomShape::None),
            "widget" => Some(CustomShape::Widget),
            "user" => Some(CustomShape::User),
            _ => None,
        }
    }
}

/// One existing bone of the armature, as the guide snapshot records
/// it. `basis_x`/`basis_z` are the bone's current local axes (its Y
/// axis is always `tail - head`); detection reads them exactly like
/// the original's `boneLocalAxis`.
#[derive(Debug, Clone, PartialEq)]
pub struct ExistingBone {
    pub name: String,
    pub parent: Option<String>,
    pub connect: bool,
    pub head: Vec3,
    pub tail: Vec3,
    pub basis_x: Vec3,
    pub basis_y: Vec3,
    pub basis_z: Vec3,
    pub guide_id: Option<String>,
    pub sibling_id: Option<String>,
    pub custom_shape: CustomShape,
}

impl ExistingBone {
    pub fn length(&self) -> f64 {
        self.tail.sub(self.head).length()
    }
}

/// What a build does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Create,
    Orient,
    Detect,
}

/// The caller's full input: one guide plus a snapshot of the bones
/// already in the armature.
#[derive(Debug, Clone, PartialEq)]
pub struct GuideSpec {
    pub armature_name: String,
    pub mode: Mode,
    pub primary: Axis,
    pub secondary: Axis,
    /// Bend interpolation value; the build clamps it to `[0, 1]`
    /// exactly like the operator's `setBend`.
    pub bend: f64,
    /// Reference (full-shape) guide points; the effective points are
    /// the bend interpolation of these.
    pub points: Vec<Vec3>,
    /// The guide's orientation handle position, carried so a spec
    /// round-trips the full guide state. Not used by the build.
    pub orientation: Option<Vec3>,
    /// The plane normal / secondary direction handed to the chain
    /// rules (the operator's commit-time `upVector`).
    pub up: Vec3,
    /// Hidden endpoint for the final joint-style bone.
    pub joint_end: Option<Vec3>,
    /// Parent for the first created bone (create mode). Resolved
    /// against the snapshot; a missing name creates an unparented
    /// chain, as in the original.
    pub parent: Option<String>,
    /// Mirror axis for the symmetry system.
    pub symmetry: Option<char>,
    /// Naming preset used for fresh side labels under X symmetry.
    pub side_preset: &'static SidePreset,
    pub add_controls: bool,
    /// Orient mode: the target chain's bone names, in chain order.
    /// Detect mode: the selected bone names.
    pub targets: Vec<String>,
    /// Snapshot of every bone already in the armature.
    pub existing: Vec<ExistingBone>,
}

impl GuideSpec {
    /// Absorb a manual point edit the way the operator does: the
    /// edited shape becomes the new bend reference and Bend resets
    /// to 1.0.
    pub fn absorb_manual_edit(&mut self, points: Vec<Vec3>) {
        self.points = points;
        self.bend = 1.0;
    }

    /// Serialise to the `boneguide-guide/1` line format, in the
    /// parser's field order, so guide files round-trip byte-exactly.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str("boneguide-guide/1\n");
        out.push_str(&format!("armature={}\n", escape_name(&self.armature_name)));
        out.push_str(&format!(
            "mode={}\n",
            match self.mode {
                Mode::Create => "create",
                Mode::Orient => "orient",
                Mode::Detect => "detect",
            }
        ));
        out.push_str(&format!("primary={}\n", self.primary.to_text()));
        out.push_str(&format!("secondary={}\n", self.secondary.to_text()));
        out.push_str(&format!("bend={}\n", fmt_coord(self.bend)));
        out.push_str(&format!("up={}\n", fmt_vec3(self.up)));
        out.push_str(&format!("joint_end={}\n", fmt_opt_vec3(self.joint_end)));
        out.push_str(&format!("parent={}\n", fmt_opt_name(&self.parent)));
        out.push_str(&format!(
            "symmetry={}\n",
            match self.symmetry {
                Some(axis) => axis.to_string(),
                None => "none".to_string(),
            }
        ));
        out.push_str(&format!("side_preset={}\n", self.side_preset.identifier));
        out.push_str(&format!("add_controls={}\n", fmt_bool(self.add_controls)));
        out.push_str(&format!("points={}\n", self.points.len()));
        for point in &self.points {
            out.push_str(&format!("p={}\n", fmt_vec3(*point)));
        }
        out.push_str(&format!("orientation={}\n", fmt_opt_vec3(self.orientation)));
        for target in &self.targets {
            out.push_str(&format!("target={}\n", escape_name(target)));
        }
        for bone in &self.existing {
            out.push_str(&format!(
                "bone={} parent={} connect={} head={} tail={} basis_x={} basis_y={} basis_z={} guide_id={} sibling_id={} custom_shape={}\n",
                escape_name(&bone.name),
                fmt_opt_name(&bone.parent),
                fmt_bool(bone.connect),
                fmt_vec3(bone.head),
                fmt_vec3(bone.tail),
                fmt_vec3(bone.basis_x),
                fmt_vec3(bone.basis_y),
                fmt_vec3(bone.basis_z),
                fmt_opt_name(&bone.guide_id),
                fmt_opt_name(&bone.sibling_id),
                bone.custom_shape.to_text(),
            ));
        }
        out
    }
}

/// One bone of the emitted layout.
#[derive(Debug, Clone, PartialEq)]
pub struct BoneLayout {
    pub name: String,
    pub parent: Option<String>,
    pub connect: bool,
    pub head: Vec3,
    pub tail: Vec3,
    pub basis_x: Vec3,
    pub basis_y: Vec3,
    pub basis_z: Vec3,
    pub control: bool,
    pub control_scale: f64,
    pub guide_id: Option<String>,
    pub sibling_id: Option<String>,
}

/// The complete bone-layout specification (`boneguide-rig/1`).
#[derive(Debug, Clone, PartialEq)]
pub struct RigSpec {
    pub armature_name: String,
    /// Guide elements skipped by the create-mode length rule.
    pub skipped: usize,
    /// Orient mode: a zero-length element blocked the whole update.
    pub zero_length: bool,
    /// Whether the consumer must maintain the control widget object.
    pub widget: bool,
    pub bones: Vec<BoneLayout>,
}

/// Format one number the canonical way: six decimal places, with
/// negative zero normalised away, so serialisation is byte-stable.
pub fn fmt_coord(value: f64) -> String {
    // Canonical form: any value that rounds to zero at the format's
    // six-decimal resolution is written as positive zero, so dust
    // from projection arithmetic (1e-17 residues) cannot flip a
    // sign in the text form.
    let normalised = if value.abs() < 0.000_000_5 {
        0.0
    } else {
        value
    };
    format!("{normalised:.6}")
}

pub fn fmt_vec3(v: Vec3) -> String {
    format!("({},{},{})", fmt_coord(v.x), fmt_coord(v.y), fmt_coord(v.z))
}

pub fn fmt_opt_vec3(v: Option<Vec3>) -> String {
    match v {
        Some(v) => fmt_vec3(v),
        None => "none".to_string(),
    }
}

pub fn fmt_opt_name(v: &Option<String>) -> String {
    match v {
        Some(name) => escape_name(name),
        None => "none".to_string(),
    }
}

pub fn fmt_bool(v: bool) -> &'static str {
    if v { "true" } else { "false" }
}

/// Escape a name for the line format: backslash first, then the
/// characters that would break field parsing.
pub fn escape_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            ' ' => out.push_str("\\s"),
            '=' => out.push_str("\\e"),
            '\n' => out.push_str("\\n"),
            _ => out.push(ch),
        }
    }
    out
}

/// Reverse `escape_name`. `None` on a dangling or unknown escape.
pub fn unescape_name(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next()? {
            '\\' => out.push('\\'),
            's' => out.push(' '),
            'e' => out.push('='),
            'n' => out.push('\n'),
            _ => return None,
        }
    }
    Some(out)
}

impl RigSpec {
    /// Serialise to the `boneguide-rig/1` line format. Deterministic:
    /// fixed field order, canonical coordinates, no timestamps.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str("boneguide-rig/1\n");
        out.push_str(&format!("armature={}\n", escape_name(&self.armature_name)));
        out.push_str(&format!("skipped={}\n", self.skipped));
        out.push_str(&format!("zero_length={}\n", fmt_bool(self.zero_length)));
        out.push_str(&format!(
            "widget={}\n",
            if self.widget {
                crate::vec::WIDGET_OBJECT_NAME
            } else {
                "none"
            }
        ));
        for bone in &self.bones {
            out.push_str(&format!(
                "bone={} parent={} connect={} head={} tail={} basis_x={} basis_y={} basis_z={} rotation_mode=XYZ control={} control_scale={} guide_id={} sibling_id={}\n",
                escape_name(&bone.name),
                fmt_opt_name(&bone.parent),
                fmt_bool(bone.connect),
                fmt_vec3(bone.head),
                fmt_vec3(bone.tail),
                fmt_vec3(bone.basis_x),
                fmt_vec3(bone.basis_y),
                fmt_vec3(bone.basis_z),
                fmt_bool(bone.control),
                fmt_coord(bone.control_scale),
                fmt_opt_name(&bone.guide_id),
                fmt_opt_name(&bone.sibling_id),
            ));
        }
        out
    }
}

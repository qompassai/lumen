//! The `boneguide-guide/1` input format and the `boneguide-rig/1`
//! reader: the code route's way of handing the builder a guide chain
//! (and of reading a layout back) without Blender in the loop.
//!
//! ```text
//! boneguide-guide/1
//! armature=Armature
//! mode=create
//! primary=+Y
//! secondary=+Z
//! bend=1.000000
//! up=(0.000000,0.000000,1.000000)
//! joint_end=none
//! parent=none
//! symmetry=none
//! side_preset=SUFFIX_DOT_L_R
//! add_controls=false
//! points=2
//! p=(0.000000,0.000000,0.000000)
//! p=(0.000000,1.000000,0.000000)
//! orientation=none
//! bone=Parent parent=none connect=false head=(0.000000,-1.000000,0.000000) tail=(0.000000,0.000000,0.000000) basis_x=(1.000000,0.000000,0.000000) basis_y=(0.000000,1.000000,0.000000) basis_z=(0.000000,0.000000,1.000000) guide_id=none sibling_id=none custom_shape=none
//! ```
//!
//! `bone=` lines are the snapshot of bones already in the armature.
//! In orient mode, `target=` lines name the chain to re-orient, in
//! chain order; in detect mode, `target=` lines name the selection.
//! Names are escaped (`\s`, `\e`, `\n`, `\\`); coordinates are
//! `(x,y,z)` triples.

use crate::rules::require_preset;
use crate::spec::{
    Axis, BoneLayout, CustomShape, ExistingBone, GuideSpec, Mode, RigSpec, unescape_name,
};
use crate::vec::Vec3;
use std::fmt;

/// Largest accepted input, in bytes.
pub const INPUT_BYTES_MAX: usize = 1 << 20;

/// Largest accepted single line, in bytes.
pub const LINE_BYTES_MAX: usize = 4096;

/// Largest accepted guide point count.
pub const POINTS_MAX: usize = 4096;

/// Largest accepted snapshot / layout bone count.
pub const BONES_MAX: usize = 4096;

/// Why an input text was refused.
#[derive(Debug, Clone, PartialEq)]
pub enum ParseError {
    /// The text exceeds [`INPUT_BYTES_MAX`].
    InputTooLarge { bytes: usize, max: usize },
    /// A line exceeds [`LINE_BYTES_MAX`].
    LineTooLong { line: usize, max: usize },
    /// The first line is not the format header.
    BadHeader {
        expected: &'static str,
        line: String,
    },
    /// A line does not match any known record shape.
    BadLine { line_no: usize, line: String },
    /// A coordinate or count does not parse as a number.
    BadNumber { line_no: usize, field: String },
    /// A required record is missing or duplicated.
    MissingField { field: &'static str },
    /// A field carries a value outside its domain.
    BadValue {
        line_no: usize,
        field: &'static str,
        value: String,
    },
    /// The declared point count disagrees with the records.
    PointCount { declared: usize, found: usize },
    /// A record count exceeds its cap.
    TooMany { field: &'static str, max: usize },
    /// The build refused the parsed guide.
    Build(crate::rules::BuildError),
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseError::InputTooLarge { bytes, max } => {
                write!(f, "input too large: {bytes} bytes, limit is {max}")
            }
            ParseError::LineTooLong { line, max } => {
                write!(f, "line {line} too long, limit is {max} bytes")
            }
            ParseError::BadHeader { expected, line } => {
                write!(f, "bad header: expected {expected}, got {line:?}")
            }
            ParseError::BadLine { line_no, line } => {
                write!(f, "line {line_no}: unrecognised record: {line:?}")
            }
            ParseError::BadNumber { line_no, field } => {
                write!(f, "line {line_no}: not a number: {field:?}")
            }
            ParseError::MissingField { field } => {
                write!(f, "missing or duplicate field: {field}")
            }
            ParseError::BadValue {
                line_no,
                field,
                value,
            } => write!(f, "line {line_no}: bad {field}: {value:?}"),
            ParseError::PointCount { declared, found } => {
                write!(
                    f,
                    "point count mismatch: declared {declared}, found {found}"
                )
            }
            ParseError::TooMany { field, max } => {
                write!(f, "too many {field} records, limit is {max}")
            }
            ParseError::Build(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for ParseError {}

impl From<crate::rules::BuildError> for ParseError {
    fn from(err: crate::rules::BuildError) -> Self {
        ParseError::Build(err)
    }
}

fn checked_lines<'a>(
    text: &'a str,
    expected_header: &'static str,
) -> Result<Vec<(usize, &'a str)>, ParseError> {
    if text.len() > INPUT_BYTES_MAX {
        return Err(ParseError::InputTooLarge {
            bytes: text.len(),
            max: INPUT_BYTES_MAX,
        });
    }
    let mut lines = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.len() > LINE_BYTES_MAX {
            return Err(ParseError::LineTooLong {
                line: index + 1,
                max: LINE_BYTES_MAX,
            });
        }
        lines.push((index + 1, line));
    }
    match lines.first() {
        Some((_, header)) if *header == expected_header => {}
        Some((_, header)) => {
            return Err(ParseError::BadHeader {
                expected: expected_header,
                line: header.to_string(),
            });
        }
        None => {
            return Err(ParseError::BadHeader {
                expected: expected_header,
                line: String::new(),
            });
        }
    }
    Ok(lines)
}

/// Split a `key=value key=value ...` record body into fields. Values
/// never contain spaces (names are escaped, coordinates are compact).
fn fields(line: &str, line_no: usize) -> Result<Vec<(&str, &str)>, ParseError> {
    let mut out = Vec::new();
    for part in line.split(' ') {
        let Some((key, value)) = part.split_once('=') else {
            return Err(ParseError::BadLine {
                line_no,
                line: line.to_string(),
            });
        };
        out.push((key, value));
    }
    Ok(out)
}

fn get<'a>(
    fields: &[(&'a str, &'a str)],
    key: &'static str,
    line_no: usize,
    line: &str,
) -> Result<&'a str, ParseError> {
    let mut found: Option<&str> = None;
    for (k, v) in fields {
        if *k == key {
            if found.is_some() {
                return Err(ParseError::BadLine {
                    line_no,
                    line: line.to_string(),
                });
            }
            found = Some(v);
        }
    }
    found.ok_or(ParseError::MissingField { field: key })
}

fn parse_vec3(field: &str, line_no: usize) -> Result<Vec3, ParseError> {
    let inner = field
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .ok_or_else(|| ParseError::BadNumber {
            line_no,
            field: field.to_string(),
        })?;
    let mut parts = inner.split(',');
    let mut coords = [0.0f64; 3];
    for slot in coords.iter_mut() {
        let part = parts.next().ok_or_else(|| ParseError::BadNumber {
            line_no,
            field: field.to_string(),
        })?;
        *slot = part.parse::<f64>().map_err(|_| ParseError::BadNumber {
            line_no,
            field: field.to_string(),
        })?;
        if !slot.is_finite() {
            return Err(ParseError::BadNumber {
                line_no,
                field: field.to_string(),
            });
        }
    }
    if parts.next().is_some() {
        return Err(ParseError::BadNumber {
            line_no,
            field: field.to_string(),
        });
    }
    Ok(Vec3::new(coords[0], coords[1], coords[2]))
}

fn parse_opt_vec3(field: &str, line_no: usize) -> Result<Option<Vec3>, ParseError> {
    if field == "none" {
        return Ok(None);
    }
    parse_vec3(field, line_no).map(Some)
}

fn parse_opt_name(field: &str, line_no: usize, line: &str) -> Result<Option<String>, ParseError> {
    if field == "none" {
        return Ok(None);
    }
    unescape_name(field)
        .map(Some)
        .ok_or_else(|| ParseError::BadLine {
            line_no,
            line: line.to_string(),
        })
}

fn parse_name(field: &str, line_no: usize, line: &str) -> Result<String, ParseError> {
    unescape_name(field).ok_or_else(|| ParseError::BadLine {
        line_no,
        line: line.to_string(),
    })
}

fn parse_bool(field: &str, line_no: usize, name: &'static str) -> Result<bool, ParseError> {
    match field {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ParseError::BadValue {
            line_no,
            field: name,
            value: field.to_string(),
        }),
    }
}

fn parse_axis(field: &str, line_no: usize, name: &'static str) -> Result<Axis, ParseError> {
    Axis::parse(field).ok_or_else(|| ParseError::BadValue {
        line_no,
        field: name,
        value: field.to_string(),
    })
}

fn parse_existing_bone(line: &str, line_no: usize) -> Result<ExistingBone, ParseError> {
    let fs = fields(line, line_no)?;
    Ok(ExistingBone {
        name: parse_name(get(&fs, "bone", line_no, line)?, line_no, line)?,
        parent: parse_opt_name(get(&fs, "parent", line_no, line)?, line_no, line)?,
        connect: parse_bool(get(&fs, "connect", line_no, line)?, line_no, "connect")?,
        head: parse_vec3(get(&fs, "head", line_no, line)?, line_no)?,
        tail: parse_vec3(get(&fs, "tail", line_no, line)?, line_no)?,
        basis_x: parse_vec3(get(&fs, "basis_x", line_no, line)?, line_no)?,
        basis_y: parse_vec3(get(&fs, "basis_y", line_no, line)?, line_no)?,
        basis_z: parse_vec3(get(&fs, "basis_z", line_no, line)?, line_no)?,
        guide_id: parse_opt_name(get(&fs, "guide_id", line_no, line)?, line_no, line)?,
        sibling_id: parse_opt_name(get(&fs, "sibling_id", line_no, line)?, line_no, line)?,
        custom_shape: CustomShape::parse(get(&fs, "custom_shape", line_no, line)?).ok_or_else(
            || ParseError::BadValue {
                line_no,
                field: "custom_shape",
                value: get(&fs, "custom_shape", line_no, line)
                    .unwrap_or("")
                    .to_string(),
            },
        )?,
    })
}

/// Parse one `boneguide-guide/1` document.
pub fn parse_guide(text: &str) -> Result<GuideSpec, ParseError> {
    let lines = checked_lines(text, "boneguide-guide/1")?;
    let mut armature_name: Option<String> = None;
    let mut mode: Option<Mode> = None;
    let mut primary: Option<Axis> = None;
    let mut secondary: Option<Axis> = None;
    let mut bend: Option<f64> = None;
    let mut up: Option<Vec3> = None;
    let mut joint_end: Option<Option<Vec3>> = None;
    let mut parent: Option<Option<String>> = None;
    let mut symmetry: Option<Option<char>> = None;
    let mut side_preset_id: Option<String> = None;
    let mut add_controls: Option<bool> = None;
    let mut declared_points: Option<usize> = None;
    let mut points: Vec<Vec3> = Vec::new();
    let mut orientation: Option<Option<Vec3>> = None;
    let mut targets: Vec<String> = Vec::new();
    let mut existing: Vec<ExistingBone> = Vec::new();

    for (line_no, line) in &lines[1..] {
        let line_no = *line_no;
        if let Some(value) = line.strip_prefix("armature=") {
            if armature_name.is_some() {
                return Err(ParseError::MissingField { field: "armature" });
            }
            armature_name = Some(parse_name(value, line_no, line)?);
        } else if let Some(value) = line.strip_prefix("mode=") {
            if mode.is_some() {
                return Err(ParseError::MissingField { field: "mode" });
            }
            mode = Some(match value {
                "create" => Mode::Create,
                "orient" => Mode::Orient,
                "detect" => Mode::Detect,
                _ => {
                    return Err(ParseError::BadValue {
                        line_no,
                        field: "mode",
                        value: value.to_string(),
                    });
                }
            });
        } else if let Some(value) = line.strip_prefix("primary=") {
            if primary.is_some() {
                return Err(ParseError::MissingField { field: "primary" });
            }
            primary = Some(parse_axis(value, line_no, "primary")?);
        } else if let Some(value) = line.strip_prefix("secondary=") {
            if secondary.is_some() {
                return Err(ParseError::MissingField { field: "secondary" });
            }
            secondary = Some(parse_axis(value, line_no, "secondary")?);
        } else if let Some(value) = line.strip_prefix("bend=") {
            if bend.is_some() {
                return Err(ParseError::MissingField { field: "bend" });
            }
            let value = value.parse::<f64>().map_err(|_| ParseError::BadNumber {
                line_no,
                field: value.to_string(),
            })?;
            if !value.is_finite() {
                return Err(ParseError::BadNumber {
                    line_no,
                    field: value.to_string(),
                });
            }
            bend = Some(value);
        } else if let Some(value) = line.strip_prefix("up=") {
            if up.is_some() {
                return Err(ParseError::MissingField { field: "up" });
            }
            up = Some(parse_vec3(value, line_no)?);
        } else if let Some(value) = line.strip_prefix("joint_end=") {
            if joint_end.is_some() {
                return Err(ParseError::MissingField { field: "joint_end" });
            }
            joint_end = Some(parse_opt_vec3(value, line_no)?);
        } else if let Some(value) = line.strip_prefix("parent=") {
            if parent.is_some() {
                return Err(ParseError::MissingField { field: "parent" });
            }
            parent = Some(parse_opt_name(value, line_no, line)?);
        } else if let Some(value) = line.strip_prefix("symmetry=") {
            if symmetry.is_some() {
                return Err(ParseError::MissingField { field: "symmetry" });
            }
            symmetry = Some(match value {
                "none" => None,
                "X" => Some('X'),
                "Y" => Some('Y'),
                "Z" => Some('Z'),
                _ => {
                    return Err(ParseError::BadValue {
                        line_no,
                        field: "symmetry",
                        value: value.to_string(),
                    });
                }
            });
        } else if let Some(value) = line.strip_prefix("side_preset=") {
            if side_preset_id.is_some() {
                return Err(ParseError::MissingField {
                    field: "side_preset",
                });
            }
            side_preset_id = Some(value.to_string());
        } else if let Some(value) = line.strip_prefix("add_controls=") {
            if add_controls.is_some() {
                return Err(ParseError::MissingField {
                    field: "add_controls",
                });
            }
            add_controls = Some(parse_bool(value, line_no, "add_controls")?);
        } else if let Some(value) = line.strip_prefix("points=") {
            if declared_points.is_some() {
                return Err(ParseError::MissingField { field: "points" });
            }
            declared_points = Some(value.parse::<usize>().map_err(|_| ParseError::BadNumber {
                line_no,
                field: value.to_string(),
            })?);
        } else if let Some(value) = line.strip_prefix("p=") {
            points.push(parse_vec3(value, line_no)?);
            if points.len() > POINTS_MAX {
                return Err(ParseError::TooMany {
                    field: "points",
                    max: POINTS_MAX,
                });
            }
        } else if let Some(value) = line.strip_prefix("orientation=") {
            if orientation.is_some() {
                return Err(ParseError::MissingField {
                    field: "orientation",
                });
            }
            orientation = Some(parse_opt_vec3(value, line_no)?);
        } else if let Some(value) = line.strip_prefix("target=") {
            targets.push(parse_name(value, line_no, line)?);
            if targets.len() > BONES_MAX {
                return Err(ParseError::TooMany {
                    field: "target",
                    max: BONES_MAX,
                });
            }
        } else if line.starts_with("bone=") {
            existing.push(parse_existing_bone(line, line_no)?);
            if existing.len() > BONES_MAX {
                return Err(ParseError::TooMany {
                    field: "bone",
                    max: BONES_MAX,
                });
            }
        } else {
            return Err(ParseError::BadLine {
                line_no,
                line: line.to_string(),
            });
        }
    }

    let mode = mode.ok_or(ParseError::MissingField { field: "mode" })?;
    let declared = declared_points.ok_or(ParseError::MissingField { field: "points" })?;
    if declared != points.len() {
        return Err(ParseError::PointCount {
            declared,
            found: points.len(),
        });
    }
    let preset_id = side_preset_id.unwrap_or_else(|| "SUFFIX_DOT_L_R".to_string());
    let preset = require_preset(&preset_id)?;
    Ok(GuideSpec {
        armature_name: armature_name.unwrap_or_else(|| "Armature".to_string()),
        mode,
        primary: primary.unwrap_or(Axis::PLUS_Y),
        secondary: secondary.unwrap_or(Axis {
            name: 'Z',
            sign: 1.0,
        }),
        bend: bend.unwrap_or(1.0),
        points,
        orientation: orientation.unwrap_or(None),
        up: up.unwrap_or(Vec3::Z),
        joint_end: joint_end.unwrap_or(None),
        parent: parent.unwrap_or(None),
        symmetry: symmetry.unwrap_or(None),
        side_preset: preset,
        add_controls: add_controls.unwrap_or(false),
        targets,
        existing,
    })
}

/// Parse one `boneguide-rig/1` document (the consumer's and the
/// round-trip checker's reader).
pub fn parse_rig(text: &str) -> Result<RigSpec, ParseError> {
    let lines = checked_lines(text, "boneguide-rig/1")?;
    let mut armature_name: Option<String> = None;
    let mut skipped: Option<usize> = None;
    let mut zero_length: Option<bool> = None;
    let mut widget: Option<bool> = None;
    let mut bones: Vec<BoneLayout> = Vec::new();
    for (line_no, line) in &lines[1..] {
        let line_no = *line_no;
        if let Some(value) = line.strip_prefix("armature=") {
            if armature_name.is_some() {
                return Err(ParseError::MissingField { field: "armature" });
            }
            armature_name = Some(parse_name(value, line_no, line)?);
        } else if let Some(value) = line.strip_prefix("skipped=") {
            if skipped.is_some() {
                return Err(ParseError::MissingField { field: "skipped" });
            }
            skipped = Some(value.parse::<usize>().map_err(|_| ParseError::BadNumber {
                line_no,
                field: value.to_string(),
            })?);
        } else if let Some(value) = line.strip_prefix("zero_length=") {
            if zero_length.is_some() {
                return Err(ParseError::MissingField {
                    field: "zero_length",
                });
            }
            zero_length = Some(parse_bool(value, line_no, "zero_length")?);
        } else if let Some(value) = line.strip_prefix("widget=") {
            if widget.is_some() {
                return Err(ParseError::MissingField { field: "widget" });
            }
            widget = Some(match value {
                "none" => false,
                crate::vec::WIDGET_OBJECT_NAME => true,
                _ => {
                    return Err(ParseError::BadValue {
                        line_no,
                        field: "widget",
                        value: value.to_string(),
                    });
                }
            });
        } else if line.starts_with("bone=") {
            let fs = fields(line, line_no)?;
            let rotation = get(&fs, "rotation_mode", line_no, line)?;
            if rotation != "XYZ" {
                return Err(ParseError::BadValue {
                    line_no,
                    field: "rotation_mode",
                    value: rotation.to_string(),
                });
            }
            bones.push(BoneLayout {
                name: parse_name(get(&fs, "bone", line_no, line)?, line_no, line)?,
                parent: parse_opt_name(get(&fs, "parent", line_no, line)?, line_no, line)?,
                connect: parse_bool(get(&fs, "connect", line_no, line)?, line_no, "connect")?,
                head: parse_vec3(get(&fs, "head", line_no, line)?, line_no)?,
                tail: parse_vec3(get(&fs, "tail", line_no, line)?, line_no)?,
                basis_x: parse_vec3(get(&fs, "basis_x", line_no, line)?, line_no)?,
                basis_y: parse_vec3(get(&fs, "basis_y", line_no, line)?, line_no)?,
                basis_z: parse_vec3(get(&fs, "basis_z", line_no, line)?, line_no)?,
                control: parse_bool(get(&fs, "control", line_no, line)?, line_no, "control")?,
                control_scale: {
                    let field = get(&fs, "control_scale", line_no, line)?;
                    field.parse::<f64>().map_err(|_| ParseError::BadNumber {
                        line_no,
                        field: field.to_string(),
                    })?
                },
                guide_id: parse_opt_name(get(&fs, "guide_id", line_no, line)?, line_no, line)?,
                sibling_id: parse_opt_name(get(&fs, "sibling_id", line_no, line)?, line_no, line)?,
            });
            if bones.len() > BONES_MAX {
                return Err(ParseError::TooMany {
                    field: "bone",
                    max: BONES_MAX,
                });
            }
        } else {
            return Err(ParseError::BadLine {
                line_no,
                line: line.to_string(),
            });
        }
    }
    Ok(RigSpec {
        armature_name: armature_name.ok_or(ParseError::MissingField { field: "armature" })?,
        skipped: skipped.ok_or(ParseError::MissingField { field: "skipped" })?,
        zero_length: zero_length.ok_or(ParseError::MissingField {
            field: "zero_length",
        })?,
        widget: widget.ok_or(ParseError::MissingField { field: "widget" })?,
        bones,
    })
}

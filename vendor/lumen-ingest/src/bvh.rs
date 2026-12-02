//! BVH (Biovision Hierarchy) native reader — format-ingest
//! plan Phase 2 (§1.3). Clean-room from the de-facto BVH
//! format description: a `HIERARCHY` section declaring named
//! joints with `OFFSET` and `CHANNELS`, then a `MOTION`
//! section of dense per-frame channel values.
//!
//! The one convention that decides whether BVH ingest is
//! right or plausible garbage is the **per-joint Euler
//! order**: it varies per joint and per file and is read
//! from each joint's `CHANNELS` declaration, never assumed
//! (plan §1.3, §3.3). The reader carries the declared order
//! into every [`RotationKey::Euler`] it emits; the
//! non-default-order control in `tests/phase2.rs` passes
//! only because of that.
//!
//! Units: BVH carries no unit declaration; the CMU/BVH
//! ecosystem writes inches, which is what the registered
//! `cmu-bvh` profile declares (`unit_meters = 0.0254`).
//! Offsets and root translations are emitted in file units
//! (profile space); the retarget core applies the profile's
//! unit scale.
//!
//! Ingest-law record (Decision 7): [`ingest_bvh`] wraps the
//! core ingest and emits the adapter-level record pinning
//! the raw source bytes' SHA-256, this adapter's identity
//! and version, the mapping hash (from the core record),
//! and the named loss census.

use serde_json::{Value, json};

use lumen_engine::rig::Rig;

use crate::mapping::Mapping;
use crate::math::EulerOrder;
use crate::motion::{JointChannel, JointKey, RotationKey, SourceMotion};
use crate::profile::{JointClass, Profile};
use crate::retarget::{IngestOutput, IngestRequest, ingest};
use crate::{IngestError, IngestResult};

/// This adapter's identity + version, pinned into every
/// adapter-level ingest record (Decision 7).
pub const BVH_ADAPTER_ID: &str = "lumen-ingest-bvh/1";

/// Maximum joints in one BVH hierarchy.
pub const BVH_JOINTS_MAX: usize = 512;
/// Maximum channels across a BVH hierarchy.
pub const BVH_CHANNELS_MAX: usize = 4096;
/// Maximum motion frames in one BVH file.
pub const BVH_FRAMES_MAX: usize = 1_000_000;

/// One channel of a BVH joint, in declaration order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BvhChannel {
    /// `Xposition` (root only, in practice).
    XPosition,
    /// `Yposition`.
    YPosition,
    /// `Zposition`.
    ZPosition,
    /// `Xrotation` (degrees).
    XRotation,
    /// `Yrotation` (degrees).
    YRotation,
    /// `Zrotation` (degrees).
    ZRotation,
}

impl BvhChannel {
    fn parse(token: &str) -> Option<BvhChannel> {
        match token {
            "Xposition" => Some(BvhChannel::XPosition),
            "Yposition" => Some(BvhChannel::YPosition),
            "Zposition" => Some(BvhChannel::ZPosition),
            "Xrotation" => Some(BvhChannel::XRotation),
            "Yrotation" => Some(BvhChannel::YRotation),
            "Zrotation" => Some(BvhChannel::ZRotation),
            _ => None,
        }
    }

    /// The axis index (0 = X, 1 = Y, 2 = Z) this channel
    /// drives, for both position and rotation channels.
    fn axis(self) -> usize {
        match self {
            BvhChannel::XPosition | BvhChannel::XRotation => 0,
            BvhChannel::YPosition | BvhChannel::YRotation => 1,
            BvhChannel::ZPosition | BvhChannel::ZRotation => 2,
        }
    }

    fn is_rotation(self) -> bool {
        matches!(
            self,
            BvhChannel::XRotation | BvhChannel::YRotation | BvhChannel::ZRotation
        )
    }
}

/// One joint of a parsed BVH hierarchy.
#[derive(Debug, Clone, PartialEq)]
pub struct BvhJoint {
    /// Joint name (`End Site` joints are named
    /// `<parent> End Site` by the reader; they carry no
    /// channels and never become profile joints).
    pub name: String,
    /// Parent joint index, or `None` for the root.
    pub parent: Option<usize>,
    /// Rest offset from the parent joint, in file units.
    pub offset: [f64; 3],
    /// Channels in declaration order.
    pub channels: Vec<BvhChannel>,
    /// True for `End Site` pseudo-joints.
    pub end_site: bool,
}

/// A parsed BVH file: hierarchy plus dense motion.
#[derive(Debug, Clone, PartialEq)]
pub struct BvhFile {
    /// Joints in declaration order (parents precede
    /// children).
    pub joints: Vec<BvhJoint>,
    /// Number of motion frames.
    pub frames: usize,
    /// Seconds per frame (the file's `Frame Time`).
    pub frame_time: f64,
    /// Total channel count (the motion rows' width).
    pub channel_count: usize,
    /// Motion values, row-major: `frames * channel_count`.
    pub values: Vec<f64>,
}

impl BvhFile {
    /// The channel values of one joint at one frame, in the
    /// joint's declaration order.
    pub fn channel_values(&self, joint: usize, frame: usize) -> Vec<f64> {
        let start: usize = self.joints[..joint].iter().map(|j| j.channels.len()).sum();
        let n = self.joints[joint].channels.len();
        let base = frame * self.channel_count + start;
        self.values[base..base + n].to_vec()
    }
}

// ---------------------------------------------------------------------
// Tokenizer + parser
// ---------------------------------------------------------------------

fn bvh_err(message: impl Into<String>) -> IngestError {
    IngestError::new("LMN-ING-BVH", message)
}

struct Tokens<'a> {
    items: Vec<&'a str>,
    pos: usize,
}

impl<'a> Tokens<'a> {
    fn next(&mut self) -> IngestResult<&'a str> {
        let item = self
            .items
            .get(self.pos)
            .copied()
            .ok_or_else(|| bvh_err("unexpected end of BVH file (a section is truncated)"))?;
        self.pos += 1;
        Ok(item)
    }

    fn expect(&mut self, want: &str) -> IngestResult<()> {
        let got = self.next()?;
        if got != want {
            return Err(bvh_err(format!("expected {want:?}, found {got:?}")));
        }
        Ok(())
    }

    fn number(&mut self) -> IngestResult<f64> {
        let token = self.next()?;
        token
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| bvh_err(format!("expected a finite number, found {token:?}")))
    }

    fn count(&mut self) -> IngestResult<usize> {
        let token = self.next()?;
        token
            .parse::<usize>()
            .map_err(|_| bvh_err(format!("expected a non-negative count, found {token:?}")))
    }
}

/// Parses BVH bytes (UTF-8 text) into a [`BvhFile`].
/// Refusals are typed (`LMN-ING-BVH`) and name the offending
/// token or joint.
pub fn parse_bvh(bytes: &[u8]) -> IngestResult<BvhFile> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| bvh_err("BVH file is not valid UTF-8 text"))?;
    // `{` and `}` are structural; pad them so whitespace
    // tokenization keeps them separate.
    let padded = text.replace('{', " { ").replace('}', " } ");
    let mut tokens = Tokens {
        items: padded.split_whitespace().collect(),
        pos: 0,
    };
    tokens.expect("HIERARCHY")?;
    let mut joints: Vec<BvhJoint> = Vec::new();
    parse_joint(&mut tokens, &mut joints, None, true)?;
    tokens.expect("MOTION")?;
    tokens.expect("Frames:")?;
    let frames = tokens.count()?;
    if frames == 0 || frames > BVH_FRAMES_MAX {
        return Err(bvh_err(format!(
            "frame count {frames} is outside 1..={BVH_FRAMES_MAX}"
        )));
    }
    tokens.expect("Frame")?;
    tokens.expect("Time:")?;
    let frame_time = tokens.number()?;
    if frame_time <= 0.0 {
        return Err(bvh_err(format!("frame time {frame_time} is not positive")));
    }
    let channel_count: usize = joints.iter().map(|j| j.channels.len()).sum();
    if channel_count == 0 || channel_count > BVH_CHANNELS_MAX {
        return Err(bvh_err(format!(
            "channel count {channel_count} is outside 1..={BVH_CHANNELS_MAX}"
        )));
    }
    let mut values = Vec::with_capacity(frames * channel_count);
    for _ in 0..frames * channel_count {
        values.push(tokens.number()?);
    }
    Ok(BvhFile {
        joints,
        frames,
        frame_time,
        channel_count,
        values,
    })
}

fn parse_joint(
    tokens: &mut Tokens,
    joints: &mut Vec<BvhJoint>,
    parent: Option<usize>,
    root: bool,
) -> IngestResult<()> {
    // ROOT or JOINT keyword (End Site handled by the caller
    // of the child loop below, inline).
    let keyword = tokens.next()?;
    if keyword != if root { "ROOT" } else { "JOINT" } {
        return Err(bvh_err(format!(
            "expected {}, found {keyword:?}",
            if root { "ROOT" } else { "JOINT" }
        )));
    }
    let name = tokens.next()?.to_string();
    if joints.iter().any(|j: &BvhJoint| j.name == name) {
        return Err(bvh_err(format!("duplicate joint name {name:?}")));
    }
    if joints.len() >= BVH_JOINTS_MAX {
        return Err(bvh_err(format!(
            "hierarchy exceeds {BVH_JOINTS_MAX} joints"
        )));
    }
    let index = joints.len();
    joints.push(BvhJoint {
        name,
        parent,
        offset: [0.0; 3],
        channels: Vec::new(),
        end_site: false,
    });
    tokens.expect("{")?;
    loop {
        match tokens.next()? {
            "OFFSET" => {
                let offset = [tokens.number()?, tokens.number()?, tokens.number()?];
                joints[index].offset = offset;
            }
            "CHANNELS" => {
                let n = tokens.count()?;
                if n > 6 {
                    return Err(bvh_err(format!(
                        "joint {:?} declares {n} channels, over the 6-channel maximum",
                        joints[index].name
                    )));
                }
                let mut channels = Vec::with_capacity(n);
                for _ in 0..n {
                    let token = tokens.next()?;
                    let channel = BvhChannel::parse(token).ok_or_else(|| {
                        bvh_err(format!(
                            "joint {:?} declares unknown channel {token:?}",
                            joints[index].name
                        ))
                    })?;
                    channels.push(channel);
                }
                joints[index].channels = channels;
            }
            "JOINT" => {
                // Rewind one token: parse_joint expects to
                // consume the keyword itself.
                tokens.pos -= 1;
                parse_joint(tokens, joints, Some(index), false)?;
            }
            "End" => {
                tokens.expect("Site")?;
                tokens.expect("{")?;
                tokens.expect("OFFSET")?;
                let offset = [tokens.number()?, tokens.number()?, tokens.number()?];
                tokens.expect("}")?;
                if joints.len() >= BVH_JOINTS_MAX {
                    return Err(bvh_err(format!(
                        "hierarchy exceeds {BVH_JOINTS_MAX} joints"
                    )));
                }
                joints.push(BvhJoint {
                    name: format!("{} End Site", joints[index].name),
                    parent: Some(index),
                    offset,
                    channels: Vec::new(),
                    end_site: true,
                });
            }
            "}" => return Ok(()),
            other => {
                return Err(bvh_err(format!(
                    "unexpected token {other:?} in joint {:?}",
                    joints[index].name
                )));
            }
        }
    }
}

// ---------------------------------------------------------------------
// Profile generation + SourceMotion conversion
// ---------------------------------------------------------------------

/// Builds a `lumen-ingest-profile/1` document from a BVH
/// hierarchy: the file's own offsets are the rest pose,
/// rotations rest at identity, frame = the canonical frame
/// (BVH's de-facto frame matches the registered `cmu-bvh`
/// profile's declaration), units = inches (the CMU/BVH
/// ecosystem convention — BVH itself declares none, and
/// that absence is recorded in the document's notes).
///
/// `class_of` assigns each joint's class; joints it does
/// not name are `required` (fail-closed: an unmapped
/// required joint refuses at ingest rather than dropping
/// silently).
pub fn profile_document(
    file: &BvhFile,
    name: &str,
    class_of: &dyn Fn(&str) -> JointClass,
) -> Value {
    let joints: Vec<Value> = file
        .joints
        .iter()
        .filter(|j| !j.end_site)
        .map(|j| {
            json!({
                "name": j.name,
                "parent": j.parent.map(|p| file.joints[p].name.clone()),
                "class": match class_of(&j.name) {
                    JointClass::Required => "required",
                    JointClass::Optional => "optional",
                },
                "rest_offset": j.offset,
                "rest_rotation": [0, 0, 0, 1],
            })
        })
        .collect();
    json!({
        "format": "lumen-ingest-profile/1",
        "name": name,
        "version": 1,
        "ecosystem": "BVH hierarchy as declared by the source file itself",
        "frame": {"x": "left", "y": "up", "z": "forward", "handedness": "right"},
        "unit_meters": 0.0254,
        "segment_convention": "proximal",
        "sources": [
            "Biovision BVH format description (HIERARCHY/OFFSET/CHANNELS/MOTION)",
            "The source file's own HIERARCHY section (offsets, channel declarations)",
        ],
        "notes": "Generated by lumen-ingest-bvh/1 from the file's HIERARCHY. BVH declares no units; inches are the CMU/BVH ecosystem convention and are assumed here — the assumption is on the record, per the ingest law.",
        "joints": joints,
        "morphs": [],
    })
}

/// Converts a parsed BVH into profile space for the
/// retarget core. Every non-End-Site joint of the file must
/// exist in `profile` — a joint the profile does not
/// declare refuses by name (`LMN-ING-UNKNOWN-JOINT`, the
/// H5 discipline at the adapter seam). Profile joints the
/// file does not carry ride their rest pose (the core
/// records them as unkeyed).
///
/// Rotation keys are emitted as [`RotationKey::Euler`] with
/// the order **declared by the file's CHANNELS line** for
/// that joint — first-named channel outermost, the BVH
/// composition convention the core's `q_from_euler`
/// implements. Position channels land on the root joint's
/// translation (any joint's position channels are honoured,
/// though BVH writes them on the root in practice).
pub fn to_source_motion(file: &BvhFile, profile: &Profile) -> IngestResult<SourceMotion> {
    let mut joints: Vec<JointChannel> = Vec::new();
    for (index, joint) in file.joints.iter().enumerate() {
        if joint.end_site {
            continue;
        }
        if profile.joint_index(&joint.name).is_none() {
            return Err(IngestError::new(
                "LMN-ING-UNKNOWN-JOINT",
                format!(
                    "BVH joint {:?} is not declared by profile {:?}; refusing rather than dropping it silently",
                    joint.name, profile.name
                ),
            ));
        }
        if joint.channels.is_empty() {
            continue;
        }
        // The declared Euler order: the rotation channels'
        // sequence in the CHANNELS declaration.
        let order_token: String = joint
            .channels
            .iter()
            .filter(|c| c.is_rotation())
            .map(|c| ["X", "Y", "Z"][c.axis()])
            .collect();
        let order = if order_token.is_empty() {
            None
        } else {
            Some(EulerOrder::parse(&order_token).ok_or_else(|| {
                bvh_err(format!(
                    "joint {:?} declares an unparseable rotation order {order_token:?}",
                    joint.name
                ))
            })?)
        };
        let mut keys = Vec::with_capacity(file.frames);
        for frame in 0..file.frames {
            let values = file.channel_values(index, frame);
            let mut translation = [0.0; 3];
            let mut has_translation = false;
            let mut angles = [0.0; 3];
            let mut has_rotation = false;
            for (channel, value) in joint.channels.iter().zip(values.iter()) {
                if channel.is_rotation() {
                    angles[channel.axis()] = *value;
                    has_rotation = true;
                } else {
                    translation[channel.axis()] = *value;
                    has_translation = true;
                }
            }
            keys.push(JointKey {
                frame: frame as i64,
                translation: if has_translation {
                    Some(translation)
                } else {
                    None
                },
                rotation: if has_rotation {
                    Some(RotationKey::Euler {
                        angles,
                        order: order.expect("rotation channels imply an order"),
                        degrees: true,
                    })
                } else {
                    None
                },
            });
        }
        joints.push(JointChannel {
            joint: joint.name.clone(),
            keys,
        });
    }
    Ok(SourceMotion {
        profile: profile.name.clone(),
        frame_time: file.frame_time,
        joints,
        morphs: Vec::new(),
    })
}

/// The adapter-level ingest record (Decision 7): the core
/// record plus this adapter's pins — raw source hash,
/// adapter identity, and the format-specific loss census.
pub fn adapter_record(
    core_record: &Value,
    source_sha256: &str,
    frames: usize,
    frame_time: f64,
    extra_losses: &[String],
) -> Value {
    let mut record = core_record.clone();
    let object = record.as_object_mut().expect("core record is an object");
    object.insert("format_adapter".to_string(), json!(BVH_ADAPTER_ID));
    object.insert(
        "source_files".to_string(),
        json!([{"role": "bvh", "sha256": source_sha256}]),
    );
    object.insert(
        "source_frames".to_string(),
        json!({"frames": frames, "frame_time_s": frame_time}),
    );
    let losses = object
        .get_mut("losses")
        .and_then(Value::as_array_mut)
        .expect("core record carries a losses array");
    for loss in extra_losses {
        losses.push(json!(loss));
    }
    record
}

/// Full BVH ingest: parse, convert, retarget, and emit the
/// frozen clip plus the Decision-7 adapter record.
pub fn ingest_bvh(
    bytes: &[u8],
    profile: &Profile,
    mapping: &Mapping,
    rig: &Rig,
    rig_document: &Value,
    request: &IngestRequest,
) -> IngestResult<(IngestOutput, Value)> {
    let file = parse_bvh(bytes)?;
    let motion = to_source_motion(&file, profile)?;
    let output = ingest(profile, mapping, rig, rig_document, &motion, request)?;
    let source_sha256 = lumen_engine::canonical::sha256_hex(bytes);
    let record = adapter_record(
        &output.record.to_value(),
        &source_sha256,
        file.frames,
        file.frame_time,
        &["bvh: no morph channels exist in BVH; none carried".to_string()],
    );
    Ok((output, record))
}

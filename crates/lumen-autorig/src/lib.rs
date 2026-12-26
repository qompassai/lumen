//! lumen-autorig — clean-room auto-rig for foreign character
//! meshes (gap-commission item 2, technique class T3 of the
//! PolyWeaver verification, hatch
//! `~/workspace/polyweaver-verify-20261225/VERIFY.md` §T3).
//! Technique only: no PolyWeaver code was opened or used
//! (PolyForm Strict); this is an independent implementation in
//! lumen's own tree, with no dependency on any other engine's
//! crates.
//!
//! Pipeline: read an unrigged `.glb`/`.obj` humanoid mesh →
//! normalize scale to the estate height convention (1.68 m,
//! ledger L-159) and ground it → place the standard skeleton
//! (root + 21 deform bones, lumen-factory Mixamo-compatible
//! names) from the mesh's own geometry → construct skin weights
//! → synthesize idle/walk/run clips with a per-frame ground
//! guarantee → emit a skinned `.glb`.
//!
//! # How this design answers ledger L-157
//!
//! L-157 records two silent weight-transfer failure modes:
//! (1) **Silent zero-write** — a transfer operator reports
//! success while weighting nothing. Answer: there is no
//! transfer operator. Weights are *constructed* directly by
//! [`weights::build_weights`], and certification is a census
//! over the constructed numbers ([`census`]): every vertex
//! weighted, sums 1 ± 1e-3, influence count ≤ 4 — verified by
//! count, never by an operation's success return.
//! (2) **Nearest-surface correspondence across rest-pose
//! divergence** — hand vertices took thigh weights while
//! coverage read full; the tell is per-joint weight mass.
//! Answer: there is no source body and no surface
//! correspondence at all. Joints are placed from the target
//! mesh's own geometry, and weights come from region-scoped
//! deterministic segment-proximity (capsule distance to each
//! bone segment, inverse-square falloff, ≤ 4 influences,
//! normalized) — the L-157 cure pattern generalized. The
//! census gate includes the per-bone mass check that caught
//! L-157: every deform bone carries mass > 0, both hand bones
//! included, plus a pose battery in the test suite.
//!
//! Per L-160, skinning is never certified from exported-GLB
//! weight sums alone: the census runs on the in-memory weights
//! and on the exported joint set read back, and the two must
//! agree.
//!
//! Fail-closed throughout: unsegmentable meshes, oversized
//! inputs, already-rigged inputs and unsupported formats are
//! named errors, not degraded successes. FBX input is out of
//! scope (no estate FBX reader exists) and is refused by name.

#![forbid(unsafe_code)]

pub mod census;
pub mod clips;
pub mod glb;
pub mod math;
pub mod mesh;
pub mod skeleton;
pub mod skin;
pub mod weights;

use mesh::MeshData;
use skeleton::Skeleton;
use weights::SkinWeights;

/// Estate height convention (L-159): rigs are normalized so
/// height = 1.68 m (z_scale = height / 1.68 in the source
/// frame).
pub const TARGET_HEIGHT: f32 = 1.68;

#[derive(Debug)]
pub enum AutoRigError {
    /// The mesh's geometry cannot be segmented into the
    /// standard humanoid landmarks with confidence.
    Unsegmentable {
        reason: String,
    },
    AlreadyRigged,
    FbxUnsupported,
    UnsupportedFormat(String),
    BadGlb(String),
    BadObj(String),
    TooLarge {
        vertices: usize,
        indices: usize,
    },
    Io(std::io::Error),
}

impl std::fmt::Display for AutoRigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AutoRigError::Unsegmentable { reason } => {
                write!(f, "Unsegmentable: {reason}")
            }
            AutoRigError::AlreadyRigged => {
                write!(
                    f,
                    "input GLB already carries a skin; autorig takes unrigged meshes"
                )
            }
            AutoRigError::FbxUnsupported => {
                write!(f, "FBX input is out of scope: no estate FBX reader exists")
            }
            AutoRigError::UnsupportedFormat(e) => {
                write!(f, "unsupported input format: .{e} (want .glb or .obj)")
            }
            AutoRigError::BadGlb(m) => write!(f, "bad GLB: {m}"),
            AutoRigError::BadObj(m) => write!(f, "bad OBJ: {m}"),
            AutoRigError::TooLarge { vertices, indices } => write!(
                f,
                "mesh too large: {vertices} vertices / {indices} indices over bound"
            ),
            AutoRigError::Io(e) => write!(f, "io: {e}"),
        }
    }
}

impl std::error::Error for AutoRigError {}

impl From<std::io::Error> for AutoRigError {
    fn from(e: std::io::Error) -> Self {
        AutoRigError::Io(e)
    }
}

pub type Result<T> = std::result::Result<T, AutoRigError>;

/// The full rigging result, in memory.
pub struct Rigged {
    /// Normalized (1.68 m, grounded) mesh.
    pub mesh: MeshData,
    pub skeleton: Skeleton,
    pub weights: SkinWeights,
    pub clips: Vec<clips::Clip>,
    /// Scale factor applied to the source mesh.
    pub scale_applied: f32,
}

/// Rig an unrigged mesh end to end. Deterministic: the same
/// input bytes produce the same `Rigged` (and the same GLB
/// bytes out of [`glb::write_glb`]).
pub fn rig_mesh(source: &MeshData) -> Result<Rigged> {
    let (mesh, scale) = mesh::normalize_mesh(source)?;
    let skeleton = skeleton::place_skeleton(&mesh)?;
    let weights = weights::build_weights(&mesh, &skeleton)?;
    let clips = clips::synthesize_clips(&mesh, &skeleton, &weights);
    Ok(Rigged {
        mesh,
        skeleton,
        weights,
        clips,
        scale_applied: scale,
    })
}

/// Rig and serialize to GLB bytes.
pub fn rig_to_glb(source: &MeshData) -> Result<(Rigged, Vec<u8>)> {
    let rigged = rig_mesh(source)?;
    let normals = mesh::compute_normals(&rigged.mesh);
    let bytes = glb::write_glb(
        &rigged.mesh,
        &normals,
        &rigged.skeleton,
        &rigged.weights,
        &rigged.clips,
    )?;
    Ok((rigged, bytes))
}

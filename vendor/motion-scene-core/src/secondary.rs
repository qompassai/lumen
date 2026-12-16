//! `secondary` — the authored secondary-motion fragment
//! (`torogao-secondary-motion/1`): schema, validation, canonical
//! serialisation, and the conversion registry. **Rung R0: this
//! module contains no solver code.** The solvers live in
//! [`super::secondary_solve`] (rung R1) and consume only fragments
//! that pass this module's validation.
//!
//! ## Why this layer exists
//!
//! Production secondary motion (MagicaCloth 2, DynamicBone) is a
//! runtime particle/constraint layer over the keyframed skeleton;
//! extracted clips carry only the keyframed layer (L-08-1b: 0 of
//! 1,493 judgeable chains follow the game's authored springs in the
//! extracted clips). The fragment is therefore **authored spec
//! data**: it lives inside the frozen spec's evaluation (D-1397),
//! hashed with the spec, and the shipped artefact remains the
//! frozen hashed spec plus its deterministic evaluation.
//!
//! ## The mapping rule (load-bearing)
//!
//! Production parameters are *normalised authoring scales*, not
//! physical constants — MagicaCloth `springPower ∈ {0.01…0.06}` is
//! a force scale, not a frequency, and DynamicBone's damping is
//! not a damping ratio. A chain therefore stores **both** layers,
//! explicitly:
//!
//! - `authored`: the production-form values, in the read ranges,
//!   untouched — what a human edits and what an importer from read
//!   production data writes.
//! - `solver`: the derived physical parameters (ω in rad/s, ζ,
//!   constraint weights) produced by a **named, versioned
//!   conversion** ([`CONVERSION_DIRECT`], `magica-v1`,
//!   `dynamicbone-v1`), which is itself spec data.
//!
//! A fragment with authored values but no named conversion
//! **refuses to evaluate** ([`TG_SECM_CONVERSION_REQUIRED`]). The
//! conversion registry resolves [`CONVERSION_DIRECT`] (author
//! ω/ζ outright) and, since rung R2, `magica-v1` and
//! `dynamicbone-v1` — their mappings live in
//! [`super::secondary_convert`] and derive the solver block at
//! solve time. A future conversion id this spec revision names
//! but no build registers yet would validate and refuse at solve
//! time ([`TG_SECM_CONVERSION_UNAVAILABLE`]) rather than
//! silently inventing a mapping; no current id resolves there.
//!
//! ## Reserved forms
//!
//! MagicaWindZone fields and plane colliders were **not found** in
//! the readable production population (D7). The schema reserves
//! the plane collider tag and evaluation **refuses** it
//! ([`TG_SECM_RESERVED`]) until a read or an Owner ruling gives it
//! a form. There is no silent default.
//!
//! ## Determinism
//!
//! Canonical serialisation is byte-stable: object keys are sorted
//! (the crate's `serde_json` map), floats serialise in shortest
//! round-trip form, and field order in this module's `to_value`
//! builders is fixed. [`SecondaryFragment::sha256_hex`] is the
//! freeze-hash identity of the fragment, in the same shape as the
//! motion-state freeze hash.

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

/// Format identifier carried in every fragment document.
pub const SECONDARY_FORMAT: &str = "torogao-secondary-motion/1";

/// The always-available conversion: the author writes solver
/// parameters (ω/ζ/weights) outright; any authored block present
/// alongside is documentary and does not drive evaluation.
pub const CONVERSION_DIRECT: &str = "direct";
/// Registered conversion (rung R2): MagicaCloth authored
/// values → solver parameters. The mapping and its evidence
/// live in [`super::secondary_convert`].
pub const CONVERSION_MAGICA_V1: &str = "magica-v1";
/// Registered conversion (rung R2): DynamicBone authored
/// values → solver parameters. The mapping and its evidence
/// live in [`super::secondary_convert`].
pub const CONVERSION_DYNAMICBONE_V1: &str = "dynamicbone-v1";

/// Solver profile ids known to this spec revision.
pub const PROFILE_OSC1D: &str = "osc1d";
pub const PROFILE_STRAND2D: &str = "strand2d";
pub const PROFILE_CHAIN3D: &str = "chain3d";

/// Document is not a fragment (bad JSON shape, wrong format id,
/// unknown key, wrong field type).
pub const TG_SECM_MALFORMED: &str = "TG-SECM-001";
/// A structural rule of the schema was violated (counts, ordering,
/// uniqueness, per-profile node rules).
pub const TG_SECM_STRUCTURE: &str = "TG-SECM-002";
/// A numeric field is outside its structural range (blend weight,
/// weights, clamp, depths, tangents' domain).
pub const TG_SECM_RANGE: &str = "TG-SECM-003";
/// Authored values are present but the fragment names no
/// conversion. The mapping rule's refusal.
pub const TG_SECM_CONVERSION_REQUIRED: &str = "TG-SECM-010";
/// The named conversion is not a conversion this spec revision
/// knows at all.
pub const TG_SECM_CONVERSION_UNKNOWN: &str = "TG-SECM-011";
/// The named conversion is known but not registered in this
/// build. Reserved for future conversion ids: since rung R2
/// every id this spec revision names is registered, so no
/// current id resolves here.
pub const TG_SECM_CONVERSION_UNAVAILABLE: &str = "TG-SECM-012";
/// A chain carries no usable parameters: no solver block, and no
/// authored block a registered conversion could consume.
pub const TG_SECM_NO_PARAMS: &str = "TG-SECM-013";
/// A reserved form was used (plane collider; a solver-profile
/// version this build does not know is TG-SECM-015).
pub const TG_SECM_RESERVED: &str = "TG-SECM-014";
/// The solver profile id or version is not one this build knows.
pub const TG_SECM_PROFILE: &str = "TG-SECM-015";
/// The solver was asked to evaluate a fragment whose profile it
/// does not implement (wrong solver for the profile; since rung
/// R3 every named profile has an implementing entry point).
pub const TG_SECM_PROFILE_UNIMPLEMENTED: &str = "TG-SECM-016";

const MAX_CHAINS: usize = 256;
const MAX_NODES_OSC1D: usize = 1;
const MAX_NODES_STRAND2D: usize = 64;
const MAX_NODES_CHAIN3D: usize = 1024;
const MAX_NAME_BYTES: usize = 64;
const MAX_SUBSTEPS: u32 = 64;
const MAX_CONSTRAINT_ITERATIONS: u32 = 64;
const MAX_ANTICIPATION_EVENTS: usize = 1024;

/// Error type for every refusal in this module and in
/// `secondary_solve`. `code` is the stable machine-readable code
/// named in gate records.
#[derive(Debug, Clone, PartialEq)]
pub struct SecError {
    pub code: &'static str,
    pub message: String,
}

impl SecError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        SecError {
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for SecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for SecError {}

pub type SecResult<T> = Result<T, SecError>;

fn fail<T>(code: &'static str, message: impl Into<String>) -> SecResult<T> {
    Err(SecError::new(code, message))
}

/// Resolution of a conversion id against the registry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversionResolution {
    /// Registered in this build: the author writes solver
    /// parameters outright.
    Direct,
    /// Registered in this build (rung R2): the `magica-v1`
    /// conversion in [`super::secondary_convert`].
    MagicaV1,
    /// Registered in this build (rung R2): the `dynamicbone-v1`
    /// conversion in [`super::secondary_convert`].
    DynamicBoneV1,
    /// A conversion id the spec names but this build does not
    /// register. No current id resolves here; the arm exists so
    /// a future named conversion refuses honestly
    /// ([`TG_SECM_CONVERSION_UNAVAILABLE`]) instead of being
    /// invented at solve time.
    KnownUnavailable,
    /// Not a conversion id this spec revision knows.
    Unknown,
}

/// Resolve a conversion id. The registry is intentionally a
/// function, not data a fragment can extend: a conversion is a
/// versioned estate mechanism, never spec-supplied code.
pub fn resolve_conversion(id: &str) -> ConversionResolution {
    match id {
        CONVERSION_DIRECT => ConversionResolution::Direct,
        CONVERSION_MAGICA_V1 => ConversionResolution::MagicaV1,
        CONVERSION_DYNAMICBONE_V1 => ConversionResolution::DynamicBoneV1,
        _ => ConversionResolution::Unknown,
    }
}

/// The conversions registered in this build.
pub fn registered_conversions() -> [&'static str; 3] {
    [
        CONVERSION_DIRECT,
        CONVERSION_MAGICA_V1,
        CONVERSION_DYNAMICBONE_V1,
    ]
}

/// The solver profile version this build knows for `id`, if the
/// profile is known at all.
pub fn known_profile_version(id: &str) -> Option<u32> {
    match id {
        PROFILE_OSC1D | PROFILE_STRAND2D | PROFILE_CHAIN3D => Some(1),
        _ => None,
    }
}

/// A scalar authored as either one constant or a curve over chain
/// depth (0 at the root, 1 at the tip). Depth curves are the
/// production form (MagicaCloth damping curves, DynamicBone
/// per-depth curves); a constant is a curve with one value.
#[derive(Debug, Clone, PartialEq)]
pub enum DepthCurve {
    Constant(f64),
    Keys(Vec<(f64, f64)>),
}

impl DepthCurve {
    /// Sample at `depth` (clamped to the keyed range; linear
    /// between keys). Pure data semantics — not a solver.
    pub fn sample(&self, depth: f64) -> f64 {
        match self {
            DepthCurve::Constant(v) => *v,
            DepthCurve::Keys(keys) => {
                if depth <= keys[0].0 {
                    return keys[0].1;
                }
                for w in keys.windows(2) {
                    let (d0, v0) = w[0];
                    let (d1, v1) = w[1];
                    if depth <= d1 {
                        if d1 <= d0 {
                            return v1;
                        }
                        let u = (depth - d0) / (d1 - d0);
                        return v0 + (v1 - v0) * u;
                    }
                }
                keys[keys.len() - 1].1
            }
        }
    }

    /// Every value the curve can take at its keys (or its
    /// constant), for range validation.
    pub fn extrema(&self) -> (f64, f64) {
        match self {
            DepthCurve::Constant(v) => (*v, *v),
            DepthCurve::Keys(keys) => {
                let mut lo = f64::INFINITY;
                let mut hi = f64::NEG_INFINITY;
                for (_, v) in keys {
                    lo = lo.min(*v);
                    hi = hi.max(*v);
                }
                (lo, hi)
            }
        }
    }

    fn to_value(&self) -> Value {
        match self {
            DepthCurve::Constant(v) => {
                let mut m = Map::new();
                m.insert("constant".into(), num(*v));
                Value::Object(m)
            }
            DepthCurve::Keys(keys) => {
                let mut m = Map::new();
                m.insert(
                    "keys".into(),
                    Value::Array(
                        keys.iter()
                            .map(|(d, v)| Value::Array(vec![num(*d), num(*v)]))
                            .collect(),
                    ),
                );
                Value::Object(m)
            }
        }
    }

    fn from_value(v: &Value, what: &str) -> SecResult<DepthCurve> {
        let obj = as_obj(v, what)?;
        check_keys(obj, &["constant", "keys"], what)?;
        if let Some(c) = obj.get("constant") {
            if obj.contains_key("keys") {
                return fail(
                    TG_SECM_MALFORMED,
                    format!("{what}: curve carries both constant and keys"),
                );
            }
            return Ok(DepthCurve::Constant(as_f64(c, what)?));
        }
        let keys_v = obj.get("keys").ok_or_else(|| {
            SecError::new(TG_SECM_MALFORMED, format!("{what}: curve has no keys"))
        })?;
        let arr = as_arr(keys_v, what)?;
        if arr.len() < 2 {
            return fail(
                TG_SECM_STRUCTURE,
                format!("{what}: a keyed curve needs at least 2 keys"),
            );
        }
        let mut keys = Vec::with_capacity(arr.len());
        for (i, kv) in arr.iter().enumerate() {
            let pair = as_arr(kv, what)?;
            if pair.len() != 2 {
                return fail(TG_SECM_MALFORMED, format!("{what}: key {i} is not a pair"));
            }
            let d = as_f64(&pair[0], what)?;
            let val = as_f64(&pair[1], what)?;
            if !(0.0..=1.0).contains(&d) {
                return fail(
                    TG_SECM_RANGE,
                    format!("{what}: key {i} depth {d} outside [0, 1]"),
                );
            }
            if let Some((pd, _)) = keys.last()
                && d <= *pd
            {
                return fail(
                    TG_SECM_STRUCTURE,
                    format!("{what}: key depths must strictly increase"),
                );
            }
            keys.push((d, val));
        }
        Ok(DepthCurve::Keys(keys))
    }
}

/// Wind in production (authored) form. Zone-level wind
/// (MagicaWindZone) is schema-reserved and absent here — it was
/// not found in the readable population.
#[derive(Debug, Clone, PartialEq)]
pub struct WindAuthored {
    pub influence: f64,
    pub frequency: f64,
    pub turbulence: f64,
    pub direction: [f64; 3],
}

/// The MagicaCloth parameter family, in production form, seeded
/// field-by-field from the D7 reads (80 objects, exact).
#[derive(Debug, Clone, PartialEq)]
pub struct MagicaAuthored {
    pub damping: DepthCurve,
    pub spring_power: DepthCurve,
    pub radius: f64,
    pub gravity_scale: f64,
    pub gravity_direction: [f64; 3],
    pub wind: Option<WindAuthored>,
    /// (compression, stretch) of the tether/distance constraint.
    pub distance: Option<(f64, f64)>,
    pub bending_stiffness: Option<DepthCurve>,
    pub angle_restoration: Option<DepthCurve>,
    /// (min_rad, max_rad) per node.
    pub angle_limit: Option<(f64, f64)>,
    /// (limit_distance, normal_limit_ratio, noise).
    pub spring: Option<(f64, f64, f64)>,
    pub motion_max_distance: Option<f64>,
    pub update_mode: u32,
}

/// The DynamicBone parameter family, in production form, seeded
/// from the Phase 03 serialized census (91 rows) and Phase 08's
/// spring-fit state (74 configurations, 6 groups).
#[derive(Debug, Clone, PartialEq)]
pub struct DynamicBoneAuthored {
    pub damping: DepthCurve,
    pub elasticity: DepthCurve,
    pub stiffness: DepthCurve,
    pub inert: f64,
    pub radius: f64,
    pub update_rate_hz: f64,
}

/// A chain's authored (production-form) parameter block. Exactly
/// one family per chain.
#[derive(Debug, Clone, PartialEq)]
pub enum AuthoredBlock {
    Magica(MagicaAuthored),
    DynamicBone(DynamicBoneAuthored),
}

/// Wind in solver (physical) form: an acceleration field.
#[derive(Debug, Clone, PartialEq)]
pub struct WindSolver {
    /// Wind velocity vector (m/s in spec space).
    pub velocity: [f64; 3],
    /// Coupling of the wind to a node, in [0, 1].
    pub influence: f64,
}

/// A chain's solver (physical) parameter block — the output of a
/// named conversion, or authored outright under `direct`.
#[derive(Debug, Clone, PartialEq)]
pub struct SolverBlock {
    /// Natural frequency ω per depth, rad/s. Must be positive.
    pub omega: DepthCurve,
    /// Damping ratio ζ per depth. Must be non-negative.
    pub zeta: DepthCurve,
    /// Gravity acceleration vector (already scaled).
    pub gravity: [f64; 3],
    pub wind: Option<WindSolver>,
    /// Distance-constraint weight in [0, 1] (strand2d/chain3d).
    pub distance_weight: f64,
    /// Bending-constraint weight in [0, 1] (strand2d/chain3d).
    pub bending_weight: f64,
    /// Collider friction in [0, 1].
    pub friction: f64,
    /// Motion guard: maximum distance a node may sit from its
    /// animated (driver + rest) pose. `None` = no guard.
    pub motion_max_distance: Option<f64>,
    /// Angle-restoration weight per depth in [0, 1] (chain3d):
    /// the relaxation weight pulling each segment's direction
    /// toward its animated segment direction. `None` = no
    /// restoration constraint.
    pub angle_restoration: Option<DepthCurve>,
    /// Angle limit (min_rad, max_rad) on the bend angle at
    /// each interior node (chain3d): the angle between the
    /// node's incoming and outgoing segment directions,
    /// 0 = straight. `None` = no limit.
    pub angle_limit: Option<(f64, f64)>,
}

/// A collider shape. `Plane` is schema-reserved: it parses as a
/// tag so old documents name it, and validation refuses it —
/// plane colliders were not found in the readable population.
#[derive(Debug, Clone, PartialEq)]
pub enum Collider {
    Sphere {
        center: [f64; 3],
        radius: f64,
    },
    Capsule {
        center: [f64; 3],
        radius: f64,
        height: f64,
        /// Axis: 0 = x, 1 = y, 2 = z (D7 read modes: 1 ×45, 0 ×14).
        direction: u32,
    },
    Plane {
        point: [f64; 3],
        normal: [f64; 3],
    },
}

/// One node of a chain, in spec (canonical) order. Node 0 is the
/// root, pinned to the driver.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainNode {
    pub name: String,
    /// Normalised depth in [0, 1]; non-decreasing along the chain.
    pub depth: f64,
    /// Rest offset from the driver origin, in spec space. For
    /// `strand2d` only the x/y components are evaluated. The
    /// root's rest offset must be the origin.
    pub rest: [f64; 3],
    /// Particle radius (collision), metres in spec space.
    pub radius: f64,
}

/// Authored overshoot shaping (design §4): a settle curve applied
/// as a bounded offset after the spring, inside the clamp.
/// Schema + validation in R0/R1; evaluation is rung R4.
#[derive(Debug, Clone, PartialEq)]
pub struct OvershootShaping {
    /// (t_seconds, signed_offset) keys over the settle window,
    /// strictly increasing in t, starting at 0.
    pub keys: Vec<(f64, f64)>,
    /// Max |offset| as a fraction of the driver's last
    /// displacement, in (0, 1].
    pub clamp: f64,
}

/// Spec'd initial state. `Rest` = nodes at their animated pose
/// with zero velocity (osc1d: value = first target, velocity 0).
#[derive(Debug, Clone, PartialEq)]
pub enum InitialState {
    Rest,
    Explicit {
        positions: Vec<[f64; 3]>,
        velocities: Vec<[f64; 3]>,
    },
}

/// What happens at a loop boundary. Both modes are spec data;
/// neither is a solver default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopMode {
    /// Each cycle restarts from the spec'd initial state.
    Reset,
    /// State threads across the boundary.
    Carry,
}

/// One chain of secondary motion.
#[derive(Debug, Clone, PartialEq)]
pub struct Chain {
    pub name: String,
    /// The driver joint (chain3d/strand2d) or channel (osc1d)
    /// this chain hangs from.
    pub driver: String,
    /// Composition weight in [0, 1] (D7: 1 on all 80 read).
    pub blend_weight: f64,
    pub nodes: Vec<ChainNode>,
    pub authored: Option<AuthoredBlock>,
    pub solver: Option<SolverBlock>,
    pub colliders: Vec<Collider>,
    /// Self-collision surface thickness (D7 sample: 0.005).
    pub surface_thickness: f64,
    pub overshoot: Option<OvershootShaping>,
    pub initial_state: InitialState,
    pub loop_mode: LoopMode,
}

/// An authored anticipation event (design §4). Anticipation is
/// spec data, not a post-process: the event is hashed, diffable,
/// and measurable. Schema + validation in R0/R1; evaluation is
/// rung R4.
#[derive(Debug, Clone, PartialEq)]
pub struct AnticipationEvent {
    pub id: String,
    /// Joint/channel the counter-motion applies to.
    pub target: String,
    /// Spec time the event's window opens, seconds.
    pub onset_s: f64,
    /// Window length, seconds; the counter-curve spans it.
    pub lead_s: f64,
    /// Hermite key: (t, value, in_tangent, out_tangent).
    pub counter_keys: Vec<(f64, f64, f64, f64)>,
    /// Named ease profile for the counter-curve.
    pub ease_profile: String,
    pub scale: f64,
}

/// A versioned solver profile reference. The version is a field
/// of the fragment: changing it is a spec change with a new hash.
#[derive(Debug, Clone, PartialEq)]
pub struct SolverProfileRef {
    pub id: String,
    pub version: u32,
}

/// The secondary-motion fragment: one document of
/// `torogao-secondary-motion/1`.
#[derive(Debug, Clone, PartialEq)]
pub struct SecondaryFragment {
    pub solver_profile: SolverProfileRef,
    /// Evaluation frame rate (Hz) the solvers integrate at.
    pub frame_rate_hz: f64,
    /// Integration substeps per frame (bounded spec field).
    pub substeps: u32,
    /// Constraint relaxation iterations per substep (bounded
    /// spec field, never a convergence loop).
    pub constraint_iterations: u32,
    /// The named conversion that produced the chains' solver
    /// blocks from their authored blocks, if any chain carries
    /// authored values.
    pub conversion: Option<String>,
    pub chains: Vec<Chain>,
    pub anticipation: Vec<AnticipationEvent>,
}

/// The outcome of validating a fragment document: the parsed
/// fragment plus range warnings. Warnings name values outside
/// the read production distributions (design §3/§7) — they never
/// refuse; structural problems refuse in `validate_fragment`.
#[derive(Debug, Clone)]
pub struct FragmentReport {
    pub fragment: SecondaryFragment,
    pub warnings: Vec<String>,
    /// Freeze-hash identity of the canonical document.
    pub sha256: String,
}

impl SecondaryFragment {
    /// Canonical JSON value (sorted keys, fixed field set).
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("format".into(), Value::String(SECONDARY_FORMAT.into()));
        let mut prof = Map::new();
        prof.insert("id".into(), Value::String(self.solver_profile.id.clone()));
        prof.insert("version".into(), Value::from(self.solver_profile.version));
        m.insert("solver_profile".into(), Value::Object(prof));
        m.insert("frame_rate_hz".into(), num(self.frame_rate_hz));
        m.insert("substeps".into(), Value::from(self.substeps));
        m.insert(
            "constraint_iterations".into(),
            Value::from(self.constraint_iterations),
        );
        m.insert(
            "conversion".into(),
            match &self.conversion {
                Some(c) => Value::String(c.clone()),
                None => Value::Null,
            },
        );
        m.insert(
            "chains".into(),
            Value::Array(self.chains.iter().map(chain_to_value).collect()),
        );
        m.insert(
            "anticipation".into(),
            Value::Array(self.anticipation.iter().map(event_to_value).collect()),
        );
        Value::Object(m)
    }

    /// Canonical serialisation: the byte form that is hashed and
    /// that round-trips byte-identically.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_string(&self.to_value())
            .expect("fragment values are always serialisable")
            .into_bytes()
    }

    /// Freeze-hash identity (SHA-256 of the canonical bytes).
    pub fn sha256_hex(&self) -> String {
        let digest = Sha256::digest(self.canonical_bytes());
        let mut out = String::with_capacity(64);
        for b in digest {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }

    /// Parse a canonical document (field-strict) and validate it.
    pub fn from_bytes(bytes: &[u8]) -> SecResult<FragmentReport> {
        let doc: Value = serde_json::from_slice(bytes)
            .map_err(|e| SecError::new(TG_SECM_MALFORMED, format!("fragment is not JSON: {e}")))?;
        validate_fragment_document(&doc)
    }

    /// The frame step the solvers integrate at.
    pub fn frame_dt(&self) -> f64 {
        1.0 / self.frame_rate_hz
    }
}

/// Parse + validate a fragment document. Structural problems
/// refuse with a named code; distribution outliers return as
/// warnings on the report.
pub fn validate_fragment_document(doc: &Value) -> SecResult<FragmentReport> {
    let fragment = fragment_from_value(doc)?;
    let mut warnings = Vec::new();
    validate_fragment(&fragment, &mut warnings)?;
    Ok(FragmentReport {
        sha256: fragment.sha256_hex(),
        fragment,
        warnings,
    })
}

/// Validate a constructed fragment (the same rules the document
/// path enforces; the code surface and the editor surface share
/// this validation — a value it rejects, neither can produce).
pub fn validate_fragment(f: &SecondaryFragment, warnings: &mut Vec<String>) -> SecResult<()> {
    // Solver profile: known id, known version.
    let known = known_profile_version(&f.solver_profile.id);
    match known {
        None => {
            return fail(
                TG_SECM_PROFILE,
                format!("unknown solver profile id {:?}", f.solver_profile.id),
            );
        }
        Some(v) if v != f.solver_profile.version => {
            return fail(
                TG_SECM_PROFILE,
                format!(
                    "solver profile {} version {} is not the version this build knows ({})",
                    f.solver_profile.id, f.solver_profile.version, v
                ),
            );
        }
        _ => {}
    }
    if !f.frame_rate_hz.is_finite() || f.frame_rate_hz <= 0.0 || f.frame_rate_hz > 480.0 {
        return fail(
            TG_SECM_RANGE,
            format!("frame_rate_hz {} outside (0, 480]", f.frame_rate_hz),
        );
    }
    if f.substeps == 0 || f.substeps > MAX_SUBSTEPS {
        return fail(
            TG_SECM_RANGE,
            format!("substeps {} outside 1..={MAX_SUBSTEPS}", f.substeps),
        );
    }
    if f.constraint_iterations > MAX_CONSTRAINT_ITERATIONS {
        return fail(
            TG_SECM_RANGE,
            format!(
                "constraint_iterations {} above {MAX_CONSTRAINT_ITERATIONS}",
                f.constraint_iterations
            ),
        );
    }
    // Conversion: an unknown id refuses outright. A known id is
    // fine at validation time even before its rung lands.
    if let Some(c) = &f.conversion
        && resolve_conversion(c) == ConversionResolution::Unknown
    {
        return fail(
            TG_SECM_CONVERSION_UNKNOWN,
            format!("conversion {c:?} is not a conversion this spec revision knows"),
        );
    }
    if f.chains.is_empty() || f.chains.len() > MAX_CHAINS {
        return fail(
            TG_SECM_STRUCTURE,
            format!("chain count {} outside 1..={MAX_CHAINS}", f.chains.len()),
        );
    }
    let mut chain_names: Vec<&str> = Vec::new();
    for chain in &f.chains {
        validate_chain(f, chain, warnings)?;
        if chain_names.contains(&chain.name.as_str()) {
            return fail(
                TG_SECM_STRUCTURE,
                format!("duplicate chain name {:?}", chain.name),
            );
        }
        chain_names.push(chain.name.as_str());
    }
    if f.anticipation.len() > MAX_ANTICIPATION_EVENTS {
        return fail(
            TG_SECM_STRUCTURE,
            format!(
                "anticipation event count {} above {MAX_ANTICIPATION_EVENTS}",
                f.anticipation.len()
            ),
        );
    }
    let mut event_ids: Vec<&str> = Vec::new();
    for ev in &f.anticipation {
        validate_event(ev)?;
        if event_ids.contains(&ev.id.as_str()) {
            return fail(
                TG_SECM_STRUCTURE,
                format!("duplicate anticipation event id {:?}", ev.id),
            );
        }
        event_ids.push(ev.id.as_str());
    }
    Ok(())
}

fn validate_chain(
    f: &SecondaryFragment,
    chain: &Chain,
    warnings: &mut Vec<String>,
) -> SecResult<()> {
    check_name(&chain.name, "chain")?;
    check_name(&chain.driver, "driver")?;
    if !(0.0..=1.0).contains(&chain.blend_weight) || !chain.blend_weight.is_finite() {
        return fail(
            TG_SECM_RANGE,
            format!(
                "chain {:?}: blend_weight {} outside [0, 1]",
                chain.name, chain.blend_weight
            ),
        );
    }
    // Node-count rules per profile.
    let (min_nodes, max_nodes) = match f.solver_profile.id.as_str() {
        PROFILE_OSC1D => (MAX_NODES_OSC1D, MAX_NODES_OSC1D),
        PROFILE_STRAND2D => (2, MAX_NODES_STRAND2D),
        _ => (2, MAX_NODES_CHAIN3D),
    };
    if chain.nodes.len() < min_nodes || chain.nodes.len() > max_nodes {
        return fail(
            TG_SECM_STRUCTURE,
            format!(
                "chain {:?}: {} nodes outside {min_nodes}..={max_nodes} for profile {}",
                chain.name,
                chain.nodes.len(),
                f.solver_profile.id
            ),
        );
    }
    let mut prev_depth = f64::NEG_INFINITY;
    for (i, node) in chain.nodes.iter().enumerate() {
        check_name(&node.name, "node")?;
        if !node.depth.is_finite() || !(0.0..=1.0).contains(&node.depth) {
            return fail(
                TG_SECM_RANGE,
                format!(
                    "chain {:?} node {i}: depth {} outside [0, 1]",
                    chain.name, node.depth
                ),
            );
        }
        if node.depth < prev_depth {
            return fail(
                TG_SECM_STRUCTURE,
                format!(
                    "chain {:?} node {i}: depths must be non-decreasing",
                    chain.name
                ),
            );
        }
        prev_depth = node.depth;
        for c in node.rest {
            if !c.is_finite() {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {:?} node {i}: non-finite rest", chain.name),
                );
            }
        }
        if !node.radius.is_finite() || node.radius <= 0.0 || node.radius > 10.0 {
            return fail(
                TG_SECM_RANGE,
                format!(
                    "chain {:?} node {i}: radius {} outside (0, 10]",
                    chain.name, node.radius
                ),
            );
        }
    }
    if chain.nodes[0].rest != [0.0, 0.0, 0.0] {
        return fail(
            TG_SECM_STRUCTURE,
            format!(
                "chain {:?}: the root node's rest offset must be the origin",
                chain.name
            ),
        );
    }
    if !chain.surface_thickness.is_finite() || chain.surface_thickness < 0.0 {
        return fail(
            TG_SECM_RANGE,
            format!(
                "chain {:?}: surface_thickness {} below 0",
                chain.name, chain.surface_thickness
            ),
        );
    }
    // The mapping rule: authored values require a named conversion.
    if chain.authored.is_some() && f.conversion.is_none() {
        return fail(
            TG_SECM_CONVERSION_REQUIRED,
            format!(
                "chain {:?} carries authored values but the fragment names no conversion",
                chain.name
            ),
        );
    }
    if let Some(a) = &chain.authored {
        validate_authored(&chain.name, a, warnings)?;
    }
    if let Some(s) = &chain.solver {
        validate_solver(&chain.name, s, warnings)?;
    }
    if chain.authored.is_some()
        && chain.solver.is_some()
        && f.conversion.as_deref() == Some(CONVERSION_DIRECT)
    {
        warnings.push(format!(
            "chain {:?}: authored values are documentary under conversion `direct`; the solver block drives evaluation",
            chain.name
        ));
    }
    // Rung R2 conversion notices: what the named conversion does
    // not carry. Warnings, never refusals — the values still
    // convert (see `secondary_convert` for the dispositions and
    // their evidence).
    match (f.conversion.as_deref(), &chain.authored) {
        (Some(CONVERSION_MAGICA_V1), Some(AuthoredBlock::Magica(m))) => {
            if let Some(w) = &m.wind
                && w.influence > 0.0
            {
                warnings.push(format!(
                    "chain {:?}: magica-v1 does not convert the authored wind block (influence {}): no wind source exists in the read population (D7 — MagicaWindZone not found); author wind as a solver block under `direct` where a scene establishes one",
                    chain.name, w.influence
                ));
            }
            if m.angle_limit.is_some() {
                warnings.push(format!(
                    "chain {:?}: magica-v1 does not convert the authored angle_limit: the D7 read carries a single limitAngle value in degrees whose referent no estate read establishes, and one value does not determine the schema's (min, max) radian pair; author the pair as a solver block under `direct` (angle restoration, by contrast, converts by identity since rung R3)",
                    chain.name
                ));
            }
            if m.spring.is_some() {
                warnings.push(format!(
                    "chain {:?}: magica-v1 does not convert the spring constraint's limit/ratio/noise: no estate read establishes the limit's semantics, and the motion guard is the separate motion_max_distance field",
                    chain.name
                ));
            }
        }
        (Some(CONVERSION_DYNAMICBONE_V1), Some(AuthoredBlock::DynamicBone(d)))
            if d.inert != 0.0 =>
        {
            warnings.push(format!(
                "chain {:?}: dynamicbone-v1 does not convert inert ({}): Phase 08's admitted fits are reproduced by the inert-free equivalence (group g5 carries inert 0.339); root coupling in the estate solvers is structural",
                chain.name, d.inert
            ));
        }
        _ => {}
    }
    for col in &chain.colliders {
        validate_collider(&chain.name, col)?;
    }
    if let Some(o) = &chain.overshoot {
        if o.keys.len() < 2 {
            return fail(
                TG_SECM_STRUCTURE,
                format!(
                    "chain {:?}: overshoot shaping needs at least 2 keys",
                    chain.name
                ),
            );
        }
        if o.keys[0].0 != 0.0 {
            return fail(
                TG_SECM_STRUCTURE,
                format!("chain {:?}: overshoot keys must start at t=0", chain.name),
            );
        }
        let mut prev_t = f64::NEG_INFINITY;
        for (t, v) in &o.keys {
            if !t.is_finite() || !v.is_finite() || *t < 0.0 {
                return fail(
                    TG_SECM_RANGE,
                    format!(
                        "chain {:?}: overshoot key ({t}, {v}) out of domain",
                        chain.name
                    ),
                );
            }
            if *t <= prev_t {
                return fail(
                    TG_SECM_STRUCTURE,
                    format!(
                        "chain {:?}: overshoot key times must strictly increase",
                        chain.name
                    ),
                );
            }
            prev_t = *t;
        }
        if !(0.0..=1.0).contains(&o.clamp) || o.clamp == 0.0 {
            return fail(
                TG_SECM_RANGE,
                format!(
                    "chain {:?}: overshoot clamp {} outside (0, 1]",
                    chain.name, o.clamp
                ),
            );
        }
    }
    if let InitialState::Explicit {
        positions,
        velocities,
    } = &chain.initial_state
    {
        if positions.len() != chain.nodes.len() || velocities.len() != chain.nodes.len() {
            return fail(
                TG_SECM_STRUCTURE,
                format!(
                    "chain {:?}: explicit initial state carries {}/{} positions/velocities for {} nodes",
                    chain.name,
                    positions.len(),
                    velocities.len(),
                    chain.nodes.len()
                ),
            );
        }
        for v in positions.iter().chain(velocities.iter()) {
            for c in v {
                if !c.is_finite() {
                    return fail(
                        TG_SECM_RANGE,
                        format!("chain {:?}: non-finite explicit initial state", chain.name),
                    );
                }
            }
        }
    }
    Ok(())
}

fn validate_authored(name: &str, a: &AuthoredBlock, warnings: &mut Vec<String>) -> SecResult<()> {
    match a {
        AuthoredBlock::Magica(m) => {
            let (lo, hi) = m.damping.extrema();
            if lo < 0.0 {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {name:?}: magica damping below 0"),
                );
            }
            if lo < 0.01 || hi > 0.5 {
                warnings.push(format!(
                    "chain {name:?}: magica damping range [{lo}, {hi}] outside the D7 read modes (0.05/0.1/0.3)"
                ));
            }
            let (lo, hi) = m.spring_power.extrema();
            if lo <= 0.0 {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {name:?}: magica spring_power must be positive"),
                );
            }
            if lo < 0.005 || hi > 0.1 {
                warnings.push(format!(
                    "chain {name:?}: magica spring_power range [{lo}, {hi}] outside the D7 read modes (0.01..0.06)"
                ));
            }
            if !m.radius.is_finite() || m.radius <= 0.0 {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {name:?}: magica radius must be positive"),
                );
            }
            if !(0.001..=0.1).contains(&m.radius) {
                warnings.push(format!(
                    "chain {name:?}: magica radius {} outside the D7 read value (0.02 on all 80)",
                    m.radius
                ));
            }
            if !m.gravity_scale.is_finite() || m.gravity_scale < 0.0 {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {name:?}: magica gravity_scale below 0"),
                );
            }
            if m.gravity_scale > 5.0 {
                warnings.push(format!(
                    "chain {name:?}: magica gravity_scale {} above the D7 read modes (0..5)",
                    m.gravity_scale
                ));
            }
            for c in m.gravity_direction {
                if !c.is_finite() {
                    return fail(
                        TG_SECM_RANGE,
                        format!("chain {name:?}: non-finite gravity_direction"),
                    );
                }
            }
            if let Some(w) = &m.wind {
                for (label, v) in [
                    ("influence", w.influence),
                    ("frequency", w.frequency),
                    ("turbulence", w.turbulence),
                ] {
                    if !v.is_finite() || v < 0.0 {
                        return fail(
                            TG_SECM_RANGE,
                            format!("chain {name:?}: wind {label} {v} below 0"),
                        );
                    }
                }
            }
            if let Some((compression, stretch)) = m.distance {
                for (label, v) in [("compression", compression), ("stretch", stretch)] {
                    if !(0.0..=1.0).contains(&v) {
                        return fail(
                            TG_SECM_RANGE,
                            format!("chain {name:?}: distance {label} {v} outside [0, 1]"),
                        );
                    }
                }
            }
            if let Some((mn, mx)) = m.angle_limit
                && (!mn.is_finite() || !mx.is_finite() || mn > mx)
            {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {name:?}: angle_limit ({mn}, {mx}) inverted or non-finite"),
                );
            }
            if let Some(d) = m.motion_max_distance
                && (!d.is_finite() || d <= 0.0)
            {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {name:?}: motion_max_distance must be positive"),
                );
            }
        }
        AuthoredBlock::DynamicBone(d) => {
            for (label, curve, rlo, rhi) in [
                ("damping", &d.damping, 0.015, 0.99),
                ("elasticity", &d.elasticity, 0.01, 0.90),
                ("stiffness", &d.stiffness, 0.0, 0.90),
            ] {
                let (lo, hi) = curve.extrema();
                if lo < 0.0 {
                    return fail(
                        TG_SECM_RANGE,
                        format!("chain {name:?}: dynamicbone {label} below 0"),
                    );
                }
                if lo < rlo || hi > rhi {
                    warnings.push(format!(
                        "chain {name:?}: dynamicbone {label} range [{lo}, {hi}] outside the Phase 03 census range [{rlo}, {rhi}]"
                    ));
                }
            }
            if !(0.0..=1.0).contains(&d.inert) {
                return fail(
                    TG_SECM_RANGE,
                    format!(
                        "chain {name:?}: dynamicbone inert {} outside [0, 1]",
                        d.inert
                    ),
                );
            }
            if !d.radius.is_finite() || d.radius <= 0.0 {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {name:?}: dynamicbone radius must be positive"),
                );
            }
            if d.update_rate_hz != 60.0 {
                warnings.push(format!(
                    "chain {name:?}: dynamicbone update_rate_hz {} differs from the Phase 03 census (60 Hz on all 91)",
                    d.update_rate_hz
                ));
            }
        }
    }
    Ok(())
}

fn validate_solver(name: &str, s: &SolverBlock, warnings: &mut Vec<String>) -> SecResult<()> {
    let (lo, _) = s.omega.extrema();
    if lo <= 0.0 {
        return fail(
            TG_SECM_RANGE,
            format!("chain {name:?}: solver omega must be positive at every depth"),
        );
    }
    let (_, hi) = s.omega.extrema();
    let (wlo, whi) = (
        2.0 * std::f64::consts::PI * 0.25,
        2.0 * std::f64::consts::PI * 30.0,
    );
    if lo < wlo || hi > whi {
        warnings.push(format!(
            "chain {name:?}: solver omega range [{lo}, {hi}] outside the plausible band (0.25..30 Hz)"
        ));
    }
    let (zlo, zhi) = s.zeta.extrema();
    if zlo < 0.0 {
        return fail(
            TG_SECM_RANGE,
            format!("chain {name:?}: solver zeta below 0 (negative damping is energy creation)"),
        );
    }
    if zhi > 2.0 {
        warnings.push(format!(
            "chain {name:?}: solver zeta up to {zhi}; above 2 the response is a crawl, not a spring"
        ));
    }
    for c in s.gravity {
        if !c.is_finite() {
            return fail(TG_SECM_RANGE, format!("chain {name:?}: non-finite gravity"));
        }
    }
    if let Some(w) = &s.wind
        && !(0.0..=1.0).contains(&w.influence)
    {
        return fail(
            TG_SECM_RANGE,
            format!(
                "chain {name:?}: wind influence {} outside [0, 1]",
                w.influence
            ),
        );
    }
    for (label, v) in [
        ("distance_weight", s.distance_weight),
        ("bending_weight", s.bending_weight),
        ("friction", s.friction),
    ] {
        if !(0.0..=1.0).contains(&v) {
            return fail(
                TG_SECM_RANGE,
                format!("chain {name:?}: {label} {v} outside [0, 1]"),
            );
        }
    }
    if let Some(d) = s.motion_max_distance
        && (!d.is_finite() || d <= 0.0)
    {
        return fail(
            TG_SECM_RANGE,
            format!("chain {name:?}: solver motion_max_distance must be positive"),
        );
    }
    if let Some(c) = &s.angle_restoration {
        let (lo, hi) = c.extrema();
        if lo < 0.0 || hi > 1.0 {
            return fail(
                TG_SECM_RANGE,
                format!(
                    "chain {name:?}: solver angle_restoration range [{lo}, {hi}] outside [0, 1] (it is a relaxation weight)"
                ),
            );
        }
    }
    if let Some((mn, mx)) = s.angle_limit
        && (!mn.is_finite() || !mx.is_finite() || mn < 0.0 || mx > std::f64::consts::PI || mn > mx)
    {
        return fail(
            TG_SECM_RANGE,
            format!(
                "chain {name:?}: solver angle_limit ({mn}, {mx}) outside 0 <= min <= max <= pi"
            ),
        );
    }
    Ok(())
}

fn validate_collider(chain: &str, col: &Collider) -> SecResult<()> {
    match col {
        Collider::Sphere { center, radius } => {
            for c in center {
                if !c.is_finite() {
                    return fail(
                        TG_SECM_RANGE,
                        format!("chain {chain:?}: non-finite sphere center"),
                    );
                }
            }
            if !radius.is_finite() || *radius <= 0.0 {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {chain:?}: sphere radius must be positive"),
                );
            }
        }
        Collider::Capsule {
            center,
            radius,
            height,
            direction,
        } => {
            for c in center {
                if !c.is_finite() {
                    return fail(
                        TG_SECM_RANGE,
                        format!("chain {chain:?}: non-finite capsule center"),
                    );
                }
            }
            if !radius.is_finite() || *radius <= 0.0 {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {chain:?}: capsule radius must be positive"),
                );
            }
            if !height.is_finite() || *height < 0.0 {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {chain:?}: capsule height below 0"),
                );
            }
            if *direction > 2 {
                return fail(
                    TG_SECM_RANGE,
                    format!("chain {chain:?}: capsule direction {direction} outside 0..=2"),
                );
            }
        }
        Collider::Plane { .. } => {
            return fail(
                TG_SECM_RESERVED,
                format!(
                    "chain {chain:?}: plane colliders are reserved — not found in the readable production population (D7); refusing rather than defaulting"
                ),
            );
        }
    }
    Ok(())
}

fn validate_event(ev: &AnticipationEvent) -> SecResult<()> {
    check_name(&ev.id, "anticipation event")?;
    check_name(&ev.target, "anticipation target")?;
    if !ev.onset_s.is_finite() || ev.onset_s < 0.0 {
        return fail(
            TG_SECM_RANGE,
            format!("event {:?}: onset_s {} below 0", ev.id, ev.onset_s),
        );
    }
    if !ev.lead_s.is_finite() || ev.lead_s <= 0.0 || ev.lead_s > 2.0 {
        return fail(
            TG_SECM_RANGE,
            format!("event {:?}: lead_s {} outside (0, 2]", ev.id, ev.lead_s),
        );
    }
    if ev.counter_keys.len() < 2 {
        return fail(
            TG_SECM_STRUCTURE,
            format!("event {:?}: counter-curve needs at least 2 keys", ev.id),
        );
    }
    if ev.counter_keys[0].0 != 0.0 {
        return fail(
            TG_SECM_STRUCTURE,
            format!("event {:?}: counter-curve must start at t=0", ev.id),
        );
    }
    let mut prev_t = f64::NEG_INFINITY;
    for (t, v, tin, tout) in &ev.counter_keys {
        for x in [t, v, tin, tout] {
            if !x.is_finite() {
                return fail(
                    TG_SECM_RANGE,
                    format!("event {:?}: non-finite counter key", ev.id),
                );
            }
        }
        if *t <= prev_t {
            return fail(
                TG_SECM_STRUCTURE,
                format!(
                    "event {:?}: counter key times must strictly increase",
                    ev.id
                ),
            );
        }
        prev_t = *t;
    }
    let last_t = ev.counter_keys[ev.counter_keys.len() - 1].0;
    if (last_t - ev.lead_s).abs() > 1e-9 {
        return fail(
            TG_SECM_STRUCTURE,
            format!(
                "event {:?}: counter-curve ends at {last_t}, not at lead_s {}",
                ev.id, ev.lead_s
            ),
        );
    }
    match ev.ease_profile.as_str() {
        "hermite" | "smoothstep" | "linear" => {}
        other => {
            return fail(
                TG_SECM_RESERVED,
                format!(
                    "event {:?}: ease profile {other:?} is not a profile this spec revision names",
                    ev.id
                ),
            );
        }
    }
    if !ev.scale.is_finite() {
        return fail(
            TG_SECM_RANGE,
            format!("event {:?}: non-finite scale", ev.id),
        );
    }
    Ok(())
}

fn check_name(s: &str, what: &str) -> SecResult<()> {
    if s.is_empty() || s.len() > MAX_NAME_BYTES {
        return fail(
            TG_SECM_STRUCTURE,
            format!("{what} name {s:?} is empty or over {MAX_NAME_BYTES} bytes"),
        );
    }
    Ok(())
}

// ----------------------------------------------------------------
// Serialisation helpers (field-strict, following the crate's
// hand-rolled serde_json style).
// ----------------------------------------------------------------

fn num(v: f64) -> Value {
    serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
}

fn vec3(v: [f64; 3]) -> Value {
    Value::Array(vec![num(v[0]), num(v[1]), num(v[2])])
}

fn as_obj<'a>(v: &'a Value, what: &str) -> SecResult<&'a Map<String, Value>> {
    v.as_object()
        .ok_or_else(|| SecError::new(TG_SECM_MALFORMED, format!("{what}: expected an object")))
}

fn as_arr<'a>(v: &'a Value, what: &str) -> SecResult<&'a Vec<Value>> {
    v.as_array()
        .ok_or_else(|| SecError::new(TG_SECM_MALFORMED, format!("{what}: expected an array")))
}

fn as_f64(v: &Value, what: &str) -> SecResult<f64> {
    let x = v
        .as_f64()
        .ok_or_else(|| SecError::new(TG_SECM_MALFORMED, format!("{what}: expected a number")))?;
    if !x.is_finite() {
        return fail(TG_SECM_RANGE, format!("{what}: non-finite number"));
    }
    Ok(x)
}

fn as_u32(v: &Value, what: &str) -> SecResult<u32> {
    let x = v.as_u64().ok_or_else(|| {
        SecError::new(
            TG_SECM_MALFORMED,
            format!("{what}: expected an unsigned integer"),
        )
    })?;
    u32::try_from(x).map_err(|_| SecError::new(TG_SECM_RANGE, format!("{what}: integer too large")))
}

fn as_str<'a>(v: &'a Value, what: &str) -> SecResult<&'a str> {
    v.as_str()
        .ok_or_else(|| SecError::new(TG_SECM_MALFORMED, format!("{what}: expected a string")))
}

fn req<'a>(obj: &'a Map<String, Value>, key: &str, what: &str) -> SecResult<&'a Value> {
    obj.get(key)
        .ok_or_else(|| SecError::new(TG_SECM_MALFORMED, format!("{what}: missing field {key:?}")))
}

fn check_keys(obj: &Map<String, Value>, allowed: &[&str], what: &str) -> SecResult<()> {
    for k in obj.keys() {
        if !allowed.contains(&k.as_str()) {
            return fail(
                TG_SECM_MALFORMED,
                format!("{what}: unknown field {k:?} (field-strict document)"),
            );
        }
    }
    Ok(())
}

fn opt_f64(obj: &Map<String, Value>, key: &str, what: &str) -> SecResult<Option<f64>> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(as_f64(v, what)?)),
    }
}

fn vec3_from(v: &Value, what: &str) -> SecResult<[f64; 3]> {
    let arr = as_arr(v, what)?;
    if arr.len() != 3 {
        return fail(TG_SECM_MALFORMED, format!("{what}: expected a 3-vector"));
    }
    Ok([
        as_f64(&arr[0], what)?,
        as_f64(&arr[1], what)?,
        as_f64(&arr[2], what)?,
    ])
}

fn chain_to_value(c: &Chain) -> Value {
    let mut m = Map::new();
    m.insert("name".into(), Value::String(c.name.clone()));
    m.insert("driver".into(), Value::String(c.driver.clone()));
    m.insert("blend_weight".into(), num(c.blend_weight));
    m.insert(
        "nodes".into(),
        Value::Array(
            c.nodes
                .iter()
                .map(|n| {
                    let mut nm = Map::new();
                    nm.insert("name".into(), Value::String(n.name.clone()));
                    nm.insert("depth".into(), num(n.depth));
                    nm.insert("rest".into(), vec3(n.rest));
                    nm.insert("radius".into(), num(n.radius));
                    Value::Object(nm)
                })
                .collect(),
        ),
    );
    m.insert(
        "authored".into(),
        c.authored.as_ref().map_or(Value::Null, authored_to_value),
    );
    m.insert(
        "solver".into(),
        c.solver.as_ref().map_or(Value::Null, solver_to_value),
    );
    m.insert(
        "colliders".into(),
        Value::Array(c.colliders.iter().map(collider_to_value).collect()),
    );
    m.insert("surface_thickness".into(), num(c.surface_thickness));
    m.insert(
        "overshoot".into(),
        match &c.overshoot {
            None => Value::Null,
            Some(o) => {
                let mut om = Map::new();
                om.insert(
                    "keys".into(),
                    Value::Array(
                        o.keys
                            .iter()
                            .map(|(t, v)| Value::Array(vec![num(*t), num(*v)]))
                            .collect(),
                    ),
                );
                om.insert("clamp".into(), num(o.clamp));
                Value::Object(om)
            }
        },
    );
    m.insert(
        "initial_state".into(),
        match &c.initial_state {
            InitialState::Rest => {
                let mut im = Map::new();
                im.insert("kind".into(), Value::String("rest".into()));
                Value::Object(im)
            }
            InitialState::Explicit {
                positions,
                velocities,
            } => {
                let mut im = Map::new();
                im.insert("kind".into(), Value::String("explicit".into()));
                im.insert(
                    "positions".into(),
                    Value::Array(positions.iter().map(|p| vec3(*p)).collect()),
                );
                im.insert(
                    "velocities".into(),
                    Value::Array(velocities.iter().map(|p| vec3(*p)).collect()),
                );
                Value::Object(im)
            }
        },
    );
    m.insert(
        "loop".into(),
        Value::String(
            match c.loop_mode {
                LoopMode::Reset => "reset",
                LoopMode::Carry => "carry",
            }
            .into(),
        ),
    );
    Value::Object(m)
}

fn authored_to_value(a: &AuthoredBlock) -> Value {
    let mut m = Map::new();
    match a {
        AuthoredBlock::Magica(x) => {
            m.insert("family".into(), Value::String("magica".into()));
            m.insert("damping".into(), x.damping.to_value());
            m.insert("spring_power".into(), x.spring_power.to_value());
            m.insert("radius".into(), num(x.radius));
            m.insert("gravity_scale".into(), num(x.gravity_scale));
            m.insert("gravity_direction".into(), vec3(x.gravity_direction));
            m.insert(
                "wind".into(),
                match &x.wind {
                    None => Value::Null,
                    Some(w) => {
                        let mut wm = Map::new();
                        wm.insert("influence".into(), num(w.influence));
                        wm.insert("frequency".into(), num(w.frequency));
                        wm.insert("turbulence".into(), num(w.turbulence));
                        wm.insert("direction".into(), vec3(w.direction));
                        Value::Object(wm)
                    }
                },
            );
            m.insert(
                "distance".into(),
                match x.distance {
                    None => Value::Null,
                    Some((c, s)) => {
                        let mut dm = Map::new();
                        dm.insert("compression".into(), num(c));
                        dm.insert("stretch".into(), num(s));
                        Value::Object(dm)
                    }
                },
            );
            m.insert(
                "bending_stiffness".into(),
                x.bending_stiffness
                    .as_ref()
                    .map_or(Value::Null, DepthCurve::to_value),
            );
            m.insert(
                "angle_restoration".into(),
                x.angle_restoration
                    .as_ref()
                    .map_or(Value::Null, DepthCurve::to_value),
            );
            m.insert(
                "angle_limit".into(),
                match x.angle_limit {
                    None => Value::Null,
                    Some((mn, mx)) => Value::Array(vec![num(mn), num(mx)]),
                },
            );
            m.insert(
                "spring".into(),
                match x.spring {
                    None => Value::Null,
                    Some((ld, nr, n)) => {
                        let mut sm = Map::new();
                        sm.insert("limit_distance".into(), num(ld));
                        sm.insert("normal_limit_ratio".into(), num(nr));
                        sm.insert("noise".into(), num(n));
                        Value::Object(sm)
                    }
                },
            );
            m.insert(
                "motion_max_distance".into(),
                x.motion_max_distance.map_or(Value::Null, num),
            );
            m.insert("update_mode".into(), Value::from(x.update_mode));
        }
        AuthoredBlock::DynamicBone(x) => {
            m.insert("family".into(), Value::String("dynamicbone".into()));
            m.insert("damping".into(), x.damping.to_value());
            m.insert("elasticity".into(), x.elasticity.to_value());
            m.insert("stiffness".into(), x.stiffness.to_value());
            m.insert("inert".into(), num(x.inert));
            m.insert("radius".into(), num(x.radius));
            m.insert("update_rate_hz".into(), num(x.update_rate_hz));
        }
    }
    Value::Object(m)
}

fn solver_to_value(s: &SolverBlock) -> Value {
    let mut m = Map::new();
    m.insert("omega".into(), s.omega.to_value());
    m.insert("zeta".into(), s.zeta.to_value());
    m.insert("gravity".into(), vec3(s.gravity));
    m.insert(
        "wind".into(),
        match &s.wind {
            None => Value::Null,
            Some(w) => {
                let mut wm = Map::new();
                wm.insert("velocity".into(), vec3(w.velocity));
                wm.insert("influence".into(), num(w.influence));
                Value::Object(wm)
            }
        },
    );
    m.insert("distance_weight".into(), num(s.distance_weight));
    m.insert("bending_weight".into(), num(s.bending_weight));
    m.insert("friction".into(), num(s.friction));
    m.insert(
        "motion_max_distance".into(),
        s.motion_max_distance.map_or(Value::Null, num),
    );
    m.insert(
        "angle_restoration".into(),
        match &s.angle_restoration {
            None => Value::Null,
            Some(c) => c.to_value(),
        },
    );
    m.insert(
        "angle_limit".into(),
        match s.angle_limit {
            None => Value::Null,
            Some((mn, mx)) => Value::Array(vec![num(mn), num(mx)]),
        },
    );
    Value::Object(m)
}

fn collider_to_value(c: &Collider) -> Value {
    let mut m = Map::new();
    match c {
        Collider::Sphere { center, radius } => {
            m.insert("kind".into(), Value::String("sphere".into()));
            m.insert("center".into(), vec3(*center));
            m.insert("radius".into(), num(*radius));
        }
        Collider::Capsule {
            center,
            radius,
            height,
            direction,
        } => {
            m.insert("kind".into(), Value::String("capsule".into()));
            m.insert("center".into(), vec3(*center));
            m.insert("radius".into(), num(*radius));
            m.insert("height".into(), num(*height));
            m.insert("direction".into(), Value::from(*direction));
        }
        Collider::Plane { point, normal } => {
            m.insert("kind".into(), Value::String("plane".into()));
            m.insert("point".into(), vec3(*point));
            m.insert("normal".into(), vec3(*normal));
        }
    }
    Value::Object(m)
}

fn event_to_value(e: &AnticipationEvent) -> Value {
    let mut m = Map::new();
    m.insert("id".into(), Value::String(e.id.clone()));
    m.insert("target".into(), Value::String(e.target.clone()));
    m.insert("onset_s".into(), num(e.onset_s));
    m.insert("lead_s".into(), num(e.lead_s));
    m.insert(
        "counter_keys".into(),
        Value::Array(
            e.counter_keys
                .iter()
                .map(|(t, v, i, o)| {
                    let mut km = Map::new();
                    km.insert("t".into(), num(*t));
                    km.insert("value".into(), num(*v));
                    km.insert("in".into(), num(*i));
                    km.insert("out".into(), num(*o));
                    Value::Object(km)
                })
                .collect(),
        ),
    );
    m.insert("ease_profile".into(), Value::String(e.ease_profile.clone()));
    m.insert("scale".into(), num(e.scale));
    Value::Object(m)
}

fn fragment_from_value(doc: &Value) -> SecResult<SecondaryFragment> {
    let obj = as_obj(doc, "fragment")?;
    check_keys(
        obj,
        &[
            "format",
            "solver_profile",
            "frame_rate_hz",
            "substeps",
            "constraint_iterations",
            "conversion",
            "chains",
            "anticipation",
        ],
        "fragment",
    )?;
    let format = as_str(req(obj, "format", "fragment")?, "fragment.format")?;
    if format != SECONDARY_FORMAT {
        return fail(
            TG_SECM_MALFORMED,
            format!("format {format:?} is not {SECONDARY_FORMAT:?}"),
        );
    }
    let prof = as_obj(req(obj, "solver_profile", "fragment")?, "solver_profile")?;
    check_keys(prof, &["id", "version"], "solver_profile")?;
    let profile = SolverProfileRef {
        id: as_str(req(prof, "id", "solver_profile")?, "solver_profile.id")?.to_string(),
        version: as_u32(
            req(prof, "version", "solver_profile")?,
            "solver_profile.version",
        )?,
    };
    let conversion = match obj.get("conversion") {
        None | Some(Value::Null) => None,
        Some(v) => Some(as_str(v, "conversion")?.to_string()),
    };
    let chains_arr = as_arr(req(obj, "chains", "fragment")?, "chains")?;
    let mut chains = Vec::with_capacity(chains_arr.len());
    for (i, cv) in chains_arr.iter().enumerate() {
        chains.push(chain_from_value(cv, &format!("chains[{i}]"))?);
    }
    let ant_arr = as_arr(req(obj, "anticipation", "fragment")?, "anticipation")?;
    let mut anticipation = Vec::with_capacity(ant_arr.len());
    for (i, ev) in ant_arr.iter().enumerate() {
        anticipation.push(event_from_value(ev, &format!("anticipation[{i}]"))?);
    }
    Ok(SecondaryFragment {
        solver_profile: profile,
        frame_rate_hz: as_f64(req(obj, "frame_rate_hz", "fragment")?, "frame_rate_hz")?,
        substeps: as_u32(req(obj, "substeps", "fragment")?, "substeps")?,
        constraint_iterations: as_u32(
            req(obj, "constraint_iterations", "fragment")?,
            "constraint_iterations",
        )?,
        conversion,
        chains,
        anticipation,
    })
}

fn chain_from_value(v: &Value, what: &str) -> SecResult<Chain> {
    let obj = as_obj(v, what)?;
    check_keys(
        obj,
        &[
            "name",
            "driver",
            "blend_weight",
            "nodes",
            "authored",
            "solver",
            "colliders",
            "surface_thickness",
            "overshoot",
            "initial_state",
            "loop",
        ],
        what,
    )?;
    let nodes_arr = as_arr(req(obj, "nodes", what)?, what)?;
    let mut nodes = Vec::with_capacity(nodes_arr.len());
    for (i, nv) in nodes_arr.iter().enumerate() {
        let nw = format!("{what}.nodes[{i}]");
        let no = as_obj(nv, &nw)?;
        check_keys(no, &["name", "depth", "rest", "radius"], &nw)?;
        nodes.push(ChainNode {
            name: as_str(req(no, "name", &nw)?, &nw)?.to_string(),
            depth: as_f64(req(no, "depth", &nw)?, &nw)?,
            rest: vec3_from(req(no, "rest", &nw)?, &nw)?,
            radius: as_f64(req(no, "radius", &nw)?, &nw)?,
        });
    }
    let authored = match obj.get("authored") {
        None | Some(Value::Null) => None,
        Some(av) => Some(authored_from_value(av, what)?),
    };
    let solver = match obj.get("solver") {
        None | Some(Value::Null) => None,
        Some(sv) => Some(solver_from_value(sv, what)?),
    };
    let col_arr = as_arr(req(obj, "colliders", what)?, what)?;
    let mut colliders = Vec::with_capacity(col_arr.len());
    for (i, cv) in col_arr.iter().enumerate() {
        colliders.push(collider_from_value(cv, &format!("{what}.colliders[{i}]"))?);
    }
    let overshoot = match obj.get("overshoot") {
        None | Some(Value::Null) => None,
        Some(ov) => {
            let oo = as_obj(ov, what)?;
            check_keys(oo, &["keys", "clamp"], what)?;
            let keys_arr = as_arr(req(oo, "keys", what)?, what)?;
            let mut keys = Vec::with_capacity(keys_arr.len());
            for kv in keys_arr {
                let pair = as_arr(kv, what)?;
                if pair.len() != 2 {
                    return fail(
                        TG_SECM_MALFORMED,
                        format!("{what}: overshoot key is not a pair"),
                    );
                }
                keys.push((as_f64(&pair[0], what)?, as_f64(&pair[1], what)?));
            }
            Some(OvershootShaping {
                keys,
                clamp: as_f64(req(oo, "clamp", what)?, what)?,
            })
        }
    };
    let initial_state = {
        let io = as_obj(req(obj, "initial_state", what)?, what)?;
        check_keys(io, &["kind", "positions", "velocities"], what)?;
        match as_str(req(io, "kind", what)?, what)? {
            "rest" => InitialState::Rest,
            "explicit" => {
                let pos = as_arr(req(io, "positions", what)?, what)?;
                let vel = as_arr(req(io, "velocities", what)?, what)?;
                InitialState::Explicit {
                    positions: pos
                        .iter()
                        .map(|p| vec3_from(p, what))
                        .collect::<SecResult<_>>()?,
                    velocities: vel
                        .iter()
                        .map(|p| vec3_from(p, what))
                        .collect::<SecResult<_>>()?,
                }
            }
            other => {
                return fail(
                    TG_SECM_MALFORMED,
                    format!("{what}: initial_state kind {other:?} unknown"),
                );
            }
        }
    };
    let loop_mode = match as_str(req(obj, "loop", what)?, what)? {
        "reset" => LoopMode::Reset,
        "carry" => LoopMode::Carry,
        other => return fail(TG_SECM_MALFORMED, format!("{what}: loop {other:?} unknown")),
    };
    Ok(Chain {
        name: as_str(req(obj, "name", what)?, what)?.to_string(),
        driver: as_str(req(obj, "driver", what)?, what)?.to_string(),
        blend_weight: as_f64(req(obj, "blend_weight", what)?, what)?,
        nodes,
        authored,
        solver,
        colliders,
        surface_thickness: as_f64(req(obj, "surface_thickness", what)?, what)?,
        overshoot,
        initial_state,
        loop_mode,
    })
}

fn authored_from_value(v: &Value, what: &str) -> SecResult<AuthoredBlock> {
    let obj = as_obj(v, what)?;
    match as_str(req(obj, "family", what)?, what)? {
        "magica" => {
            check_keys(
                obj,
                &[
                    "family",
                    "damping",
                    "spring_power",
                    "radius",
                    "gravity_scale",
                    "gravity_direction",
                    "wind",
                    "distance",
                    "bending_stiffness",
                    "angle_restoration",
                    "angle_limit",
                    "spring",
                    "motion_max_distance",
                    "update_mode",
                ],
                what,
            )?;
            let wind = match obj.get("wind") {
                None | Some(Value::Null) => None,
                Some(wv) => {
                    let wo = as_obj(wv, what)?;
                    check_keys(
                        wo,
                        &["influence", "frequency", "turbulence", "direction"],
                        what,
                    )?;
                    Some(WindAuthored {
                        influence: as_f64(req(wo, "influence", what)?, what)?,
                        frequency: as_f64(req(wo, "frequency", what)?, what)?,
                        turbulence: as_f64(req(wo, "turbulence", what)?, what)?,
                        direction: vec3_from(req(wo, "direction", what)?, what)?,
                    })
                }
            };
            let distance = match obj.get("distance") {
                None | Some(Value::Null) => None,
                Some(dv) => {
                    let do_ = as_obj(dv, what)?;
                    check_keys(do_, &["compression", "stretch"], what)?;
                    Some((
                        as_f64(req(do_, "compression", what)?, what)?,
                        as_f64(req(do_, "stretch", what)?, what)?,
                    ))
                }
            };
            let angle_limit = match obj.get("angle_limit") {
                None | Some(Value::Null) => None,
                Some(av) => {
                    let arr = as_arr(av, what)?;
                    if arr.len() != 2 {
                        return fail(
                            TG_SECM_MALFORMED,
                            format!("{what}: angle_limit is not a pair"),
                        );
                    }
                    Some((as_f64(&arr[0], what)?, as_f64(&arr[1], what)?))
                }
            };
            let spring = match obj.get("spring") {
                None | Some(Value::Null) => None,
                Some(sv) => {
                    let so = as_obj(sv, what)?;
                    check_keys(so, &["limit_distance", "normal_limit_ratio", "noise"], what)?;
                    Some((
                        as_f64(req(so, "limit_distance", what)?, what)?,
                        as_f64(req(so, "normal_limit_ratio", what)?, what)?,
                        as_f64(req(so, "noise", what)?, what)?,
                    ))
                }
            };
            let curve_or_null = |key: &str| -> SecResult<Option<DepthCurve>> {
                match obj.get(key) {
                    None | Some(Value::Null) => Ok(None),
                    Some(cv) => Ok(Some(DepthCurve::from_value(cv, what)?)),
                }
            };
            Ok(AuthoredBlock::Magica(MagicaAuthored {
                damping: DepthCurve::from_value(req(obj, "damping", what)?, what)?,
                spring_power: DepthCurve::from_value(req(obj, "spring_power", what)?, what)?,
                radius: as_f64(req(obj, "radius", what)?, what)?,
                gravity_scale: as_f64(req(obj, "gravity_scale", what)?, what)?,
                gravity_direction: vec3_from(req(obj, "gravity_direction", what)?, what)?,
                wind,
                distance,
                bending_stiffness: curve_or_null("bending_stiffness")?,
                angle_restoration: curve_or_null("angle_restoration")?,
                angle_limit,
                spring,
                motion_max_distance: opt_f64(obj, "motion_max_distance", what)?,
                update_mode: as_u32(req(obj, "update_mode", what)?, what)?,
            }))
        }
        "dynamicbone" => {
            check_keys(
                obj,
                &[
                    "family",
                    "damping",
                    "elasticity",
                    "stiffness",
                    "inert",
                    "radius",
                    "update_rate_hz",
                ],
                what,
            )?;
            Ok(AuthoredBlock::DynamicBone(DynamicBoneAuthored {
                damping: DepthCurve::from_value(req(obj, "damping", what)?, what)?,
                elasticity: DepthCurve::from_value(req(obj, "elasticity", what)?, what)?,
                stiffness: DepthCurve::from_value(req(obj, "stiffness", what)?, what)?,
                inert: as_f64(req(obj, "inert", what)?, what)?,
                radius: as_f64(req(obj, "radius", what)?, what)?,
                update_rate_hz: as_f64(req(obj, "update_rate_hz", what)?, what)?,
            }))
        }
        other => fail(
            TG_SECM_MALFORMED,
            format!("{what}: authored family {other:?} unknown"),
        ),
    }
}

fn solver_from_value(v: &Value, what: &str) -> SecResult<SolverBlock> {
    let obj = as_obj(v, what)?;
    check_keys(
        obj,
        &[
            "omega",
            "zeta",
            "gravity",
            "wind",
            "distance_weight",
            "bending_weight",
            "friction",
            "motion_max_distance",
            "angle_restoration",
            "angle_limit",
        ],
        what,
    )?;
    let wind = match obj.get("wind") {
        None | Some(Value::Null) => None,
        Some(wv) => {
            let wo = as_obj(wv, what)?;
            check_keys(wo, &["velocity", "influence"], what)?;
            Some(WindSolver {
                velocity: vec3_from(req(wo, "velocity", what)?, what)?,
                influence: as_f64(req(wo, "influence", what)?, what)?,
            })
        }
    };
    Ok(SolverBlock {
        omega: DepthCurve::from_value(req(obj, "omega", what)?, what)?,
        zeta: DepthCurve::from_value(req(obj, "zeta", what)?, what)?,
        gravity: vec3_from(req(obj, "gravity", what)?, what)?,
        wind,
        distance_weight: as_f64(req(obj, "distance_weight", what)?, what)?,
        bending_weight: as_f64(req(obj, "bending_weight", what)?, what)?,
        friction: as_f64(req(obj, "friction", what)?, what)?,
        motion_max_distance: opt_f64(obj, "motion_max_distance", what)?,
        angle_restoration: match obj.get("angle_restoration") {
            None | Some(Value::Null) => None,
            Some(cv) => Some(DepthCurve::from_value(cv, what)?),
        },
        angle_limit: match obj.get("angle_limit") {
            None | Some(Value::Null) => None,
            Some(lv) => {
                let pair = as_arr(lv, what)?;
                if pair.len() != 2 {
                    return fail(
                        TG_SECM_MALFORMED,
                        format!("{what}: angle_limit is not a (min, max) pair"),
                    );
                }
                Some((as_f64(&pair[0], what)?, as_f64(&pair[1], what)?))
            }
        },
    })
}

fn collider_from_value(v: &Value, what: &str) -> SecResult<Collider> {
    let obj = as_obj(v, what)?;
    match as_str(req(obj, "kind", what)?, what)? {
        "sphere" => {
            check_keys(obj, &["kind", "center", "radius"], what)?;
            Ok(Collider::Sphere {
                center: vec3_from(req(obj, "center", what)?, what)?,
                radius: as_f64(req(obj, "radius", what)?, what)?,
            })
        }
        "capsule" => {
            check_keys(
                obj,
                &["kind", "center", "radius", "height", "direction"],
                what,
            )?;
            Ok(Collider::Capsule {
                center: vec3_from(req(obj, "center", what)?, what)?,
                radius: as_f64(req(obj, "radius", what)?, what)?,
                height: as_f64(req(obj, "height", what)?, what)?,
                direction: as_u32(req(obj, "direction", what)?, what)?,
            })
        }
        "plane" => {
            check_keys(obj, &["kind", "point", "normal"], what)?;
            Ok(Collider::Plane {
                point: vec3_from(req(obj, "point", what)?, what)?,
                normal: vec3_from(req(obj, "normal", what)?, what)?,
            })
        }
        other => fail(
            TG_SECM_MALFORMED,
            format!("{what}: collider kind {other:?} unknown"),
        ),
    }
}

fn event_from_value(v: &Value, what: &str) -> SecResult<AnticipationEvent> {
    let obj = as_obj(v, what)?;
    check_keys(
        obj,
        &[
            "id",
            "target",
            "onset_s",
            "lead_s",
            "counter_keys",
            "ease_profile",
            "scale",
        ],
        what,
    )?;
    let keys_arr = as_arr(req(obj, "counter_keys", what)?, what)?;
    let mut counter_keys = Vec::with_capacity(keys_arr.len());
    for kv in keys_arr {
        let ko = as_obj(kv, what)?;
        check_keys(ko, &["t", "value", "in", "out"], what)?;
        counter_keys.push((
            as_f64(req(ko, "t", what)?, what)?,
            as_f64(req(ko, "value", what)?, what)?,
            as_f64(req(ko, "in", what)?, what)?,
            as_f64(req(ko, "out", what)?, what)?,
        ));
    }
    Ok(AnticipationEvent {
        id: as_str(req(obj, "id", what)?, what)?.to_string(),
        target: as_str(req(obj, "target", what)?, what)?.to_string(),
        onset_s: as_f64(req(obj, "onset_s", what)?, what)?,
        lead_s: as_f64(req(obj, "lead_s", what)?, what)?,
        counter_keys,
        ease_profile: as_str(req(obj, "ease_profile", what)?, what)?.to_string(),
        scale: as_f64(req(obj, "scale", what)?, what)?,
    })
}

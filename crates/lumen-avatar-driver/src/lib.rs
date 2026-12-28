//! lumen-avatar-driver — one character core, swappable
//! avatar driver backends, in lumen's own tree.
//!
//! The mechanism (VTuber grill item 9, the AIRI shell
//! architecture, Owner ruling 2026-12-28): a character is
//! driven by *named parameter intent* — a map of parameter
//! id to value — and no consumer hard-wires to one model
//! format. [`CharacterCore`] holds the intent once; an
//! [`AvatarDriver`] backend carries it into one concrete
//! driven surface. Swapping the backend never changes the
//! core.
//!
//! Two backends exist because two real driven surfaces
//! exist in this tree:
//!
//! - [`Live2dDriver`] — a Live2D moc3 model set, posed
//!   through `lumen-live2d`'s parameter state and flat-rig
//!   evaluator (parameter ids are the model's own).
//! - [`PanelDriver`] — a `fac-panel-census/1` face panel,
//!   the lumen-factory character's still face surface,
//!   driven through `lumen-facestate`'s channel state
//!   (channel ids are the panel's `Fac_` morph names).
//!
//! No third backend is invented: a surface joins this seam
//! when lumen actually drives it by named parameters.
//!
//! # Scope, named
//!
//! This crate is the driver abstraction only. The AIRI
//! turn pipeline (hearing → thinking → speaking as a typed
//! event stream) is **not** built here: lumen's staged
//! interaction surface, the LVN player on `lumen-runtime`,
//! runs advance/choose → text/choices turns — it has no
//! hearing, reasoning, or speech stage to stage, and this
//! tree contains no ASR, LLM, or TTS turn loop (those are
//! other estate trees' surfaces, and lumen does not depend
//! on them). Building a pipeline with no real stages would
//! be a fake; the half-leg is recorded NOT APPLICABLE in
//! the item-9 account.
//!
//! # Failure shape
//!
//! Every refusal is a named [`DriverError`]: a bad intent
//! value is refused before any backend is touched, and a
//! backend refusal mid-apply stops the apply at that
//! parameter — parameters before it stand, parameters
//! after it are never sent, and the error names the
//! backend and the parameter. Nothing panics, nothing
//! hangs: the seam is synchronous and bounded by the
//! intent's size.

#![forbid(unsafe_code)]

pub mod modes;

use std::collections::BTreeMap;
use std::fmt;

use lumen_facestate::PanelCensus;
use lumen_live2d::ModelSet;
use lumen_live2d::eval::{ParamState, evaluate};

/// A typed refusal: a stable code plus a human message, in
/// the lumen-engine style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverError {
    code: &'static str,
    message: String,
}

impl DriverError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> DriverError {
        DriverError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for DriverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for DriverError {}

/// The result type every driver operation returns.
pub type DriverResult<T> = Result<T, DriverError>;

fn invalid_intent(message: impl Into<String>) -> DriverError {
    DriverError::new("LMN-AVD-001", message)
}

fn backend_refused(backend: &str, id: &str, cause: impl fmt::Display) -> DriverError {
    DriverError::new(
        "LMN-AVD-002",
        format!("backend '{backend}' refused parameter '{id}': {cause}"),
    )
}

/// A deterministic summary of one posed frame: which
/// backend posed it, how many driven elements it carries,
/// and a checksum over the posed values, so a consumer
/// can confirm two poses differ (or match) without
/// knowing the backend's frame type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoseSummary {
    /// The posing backend's name.
    pub backend: String,
    /// Driven elements posed (drawables, or panel channels).
    pub elements: usize,
    /// FNV-1a 64 checksum of the posed values, lowercase hex.
    pub checksum: String,
}

/// FNV-1a 64 over a byte stream — a pose checksum, not a
/// cryptographic hash; byte-stable across runs and builds.
fn fnv1a(bytes: impl IntoIterator<Item = u8>) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// One avatar driver backend: a concrete driven surface
/// behind the single interface the core drives. A backend
/// validates every value itself and refuses by name; the
/// core never reaches past this trait into a model format.
pub trait AvatarDriver {
    /// The backend's stable name, carried in refusals and
    /// pose summaries.
    fn backend(&self) -> &str;

    /// Sets one named parameter. Refuses an unknown id, a
    /// non-finite value, and (where the surface is ranged)
    /// an out-of-range value, each by name.
    fn set_parameter(&mut self, id: &str, value: f32) -> DriverResult<()>;

    /// Poses the surface under its current parameter state.
    fn pose(&self) -> DriverResult<PoseSummary>;
}

/// The character core: the named parameter intent for one
/// character, held once, in sorted id order. The core knows
/// no model format; it applies the same intent to any
/// [`AvatarDriver`] and reads back that backend's
/// [`PoseSummary`].
#[derive(Debug, Default)]
pub struct CharacterCore {
    intent: BTreeMap<String, f32>,
}

impl CharacterCore {
    /// An empty core: every backend stays at its rest pose.
    pub fn new() -> CharacterCore {
        CharacterCore::default()
    }

    /// Records one intent value. An empty id or a
    /// non-finite value is refused here, before any backend
    /// is touched.
    pub fn set(&mut self, id: &str, value: f32) -> DriverResult<()> {
        if id.is_empty() {
            return Err(invalid_intent("parameter id is empty"));
        }
        if !value.is_finite() {
            return Err(invalid_intent(format!(
                "parameter '{id}' value {value} is not finite"
            )));
        }
        self.intent.insert(id.to_string(), value);
        Ok(())
    }

    /// The recorded intent, in sorted id order.
    pub fn intent(&self) -> &BTreeMap<String, f32> {
        &self.intent
    }

    /// Applies the whole intent to one backend, in sorted
    /// id order. A backend refusal stops the apply at that
    /// parameter and is returned naming the backend and the
    /// parameter; later parameters are never sent.
    pub fn apply(&self, driver: &mut dyn AvatarDriver) -> DriverResult<()> {
        for (id, value) in &self.intent {
            if !value.is_finite() {
                return Err(invalid_intent(format!(
                    "parameter '{id}' value {value} is not finite"
                )));
            }
            driver.set_parameter(id, *value)?;
        }
        Ok(())
    }

    /// Poses one backend under the intent last applied to it.
    pub fn pose(&self, driver: &dyn AvatarDriver) -> DriverResult<PoseSummary> {
        driver.pose()
    }
}

/// The Live2D backend: one loaded moc3 model set, driven
/// through `lumen-live2d`'s parameter state. Values are
/// clamped into each parameter's authored range by the
/// evaluator's own contract; unknown ids are refused by
/// the evaluator and re-named here with the backend.
pub struct Live2dDriver {
    set: ModelSet,
    state: ParamState,
}

impl Live2dDriver {
    /// Drives one loaded model set, starting from its
    /// parameter defaults.
    pub fn new(set: ModelSet) -> Live2dDriver {
        let state = ParamState::defaults(&set.moc);
        Live2dDriver { set, state }
    }

    /// The underlying parameter state, for consumers that
    /// compose the evaluator's companion stages themselves.
    pub fn state(&self) -> &ParamState {
        &self.state
    }
}

impl AvatarDriver for Live2dDriver {
    fn backend(&self) -> &str {
        "live2d-moc3"
    }

    fn set_parameter(&mut self, id: &str, value: f32) -> DriverResult<()> {
        if !value.is_finite() {
            return Err(invalid_intent(format!(
                "parameter '{id}' value {value} is not finite"
            )));
        }
        self.state
            .set(&self.set.moc, id, value)
            .map_err(|error| backend_refused(self.backend(), id, error))
    }

    fn pose(&self) -> DriverResult<PoseSummary> {
        let posed = evaluate(&self.set.moc, &self.state);
        let mut bytes: Vec<u8> = Vec::new();
        for drawable in &posed {
            bytes.extend_from_slice(&drawable.drawable.to_le_bytes());
            for value in drawable
                .positions
                .iter()
                .chain([&drawable.opacity, &drawable.draw_order])
            {
                bytes.extend_from_slice(&value.to_bits().to_le_bytes());
            }
        }
        Ok(PoseSummary {
            backend: self.backend().to_string(),
            elements: posed.len(),
            checksum: fnv1a(bytes),
        })
    }
}

/// The facestate panel backend: one `fac-panel-census/1`
/// panel — the lumen-factory character's still face
/// surface — driven as named channel weights. Unlike the
/// Live2D evaluator, the panel refuses an out-of-range
/// weight instead of clamping: a still panel's channels
/// are authored `[min, max]` and a value outside them is
/// a caller error, named as such.
pub struct PanelDriver {
    panel: PanelCensus,
    state: BTreeMap<String, f64>,
}

impl PanelDriver {
    /// Drives one panel census, starting with every channel
    /// at zero.
    pub fn new(panel: PanelCensus) -> PanelDriver {
        let state = panel
            .channels
            .iter()
            .map(|channel| (channel.name.clone(), 0.0))
            .collect();
        PanelDriver { panel, state }
    }

    /// The current channel state, in channel-name order.
    pub fn state(&self) -> &BTreeMap<String, f64> {
        &self.state
    }
}

impl AvatarDriver for PanelDriver {
    fn backend(&self) -> &str {
        "facestate-panel"
    }

    fn set_parameter(&mut self, id: &str, value: f32) -> DriverResult<()> {
        if !value.is_finite() {
            return Err(invalid_intent(format!(
                "parameter '{id}' value {value} is not finite"
            )));
        }
        let channel = self
            .panel
            .channels
            .iter()
            .find(|channel| channel.name == id)
            .ok_or_else(|| {
                backend_refused(self.backend(), id, format!("unknown channel '{id}'"))
            })?;
        let value = f64::from(value);
        if value < channel.min || value > channel.max {
            return Err(DriverError::new(
                "LMN-AVD-003",
                format!(
                    "backend '{}' refused parameter '{}': weight {value} outside the channel's authored range [{}, {}]",
                    self.backend(),
                    id,
                    channel.min,
                    channel.max
                ),
            ));
        }
        self.state.insert(id.to_string(), value);
        Ok(())
    }

    fn pose(&self) -> DriverResult<PoseSummary> {
        let mut bytes: Vec<u8> = Vec::new();
        for (name, value) in &self.state {
            bytes.extend_from_slice(name.as_bytes());
            bytes.extend_from_slice(&value.to_bits().to_le_bytes());
        }
        Ok(PoseSummary {
            backend: self.backend().to_string(),
            elements: self.state.len(),
            checksum: fnv1a(bytes),
        })
    }
}

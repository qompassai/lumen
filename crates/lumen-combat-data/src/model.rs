//! Core data types for `attack/1`.
//!
//! FLOAT POLICY (estate discipline, stated explicitly): there are no
//! floating-point values anywhere in these formats or in any resolution
//! path. Frame counts and durations are `u32` frame counts at the
//! record's declared `fps`. Continuous quantities (forces, speeds,
//! shake intensities, distances) are [`Milli`] fixed-point — an `i32`
//! count of thousandths of the natural unit (1.0 == 1000). Evaluation
//! (`phase_at`, `windows_at`, combo lookup) is integer comparison only,
//! so two runs over the same record produce byte-identical output on
//! any platform.

/// Fixed-point value in thousandths (1.0 == 1000). The only
/// non-integer quantity type in the crate; arithmetic on it is integer
/// arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Milli(pub i32);

impl Milli {
    /// 1.0 in milli units.
    pub const ONE: Milli = Milli(1000);
    /// 0.0 in milli units.
    pub const ZERO: Milli = Milli(0);
}

/// Kotama's measured phase medians (PACK-kotama, MEC-4) at 30 fps —
/// the named defaults for `attack/1` telegraph fields. These are
/// defaults an author may override per record, never magic constants
/// buried in evaluation code.
pub mod defaults {
    /// Default clip rate, frames per second (Kotama's measured rate).
    pub const FPS: u32 = 30;
    /// Start (anticipation) phase median, frames at 30 fps.
    pub const ANTICIPATION_FRAMES: u32 = 30;
    /// Middle (strike / active) phase median, frames at 30 fps.
    pub const ACTIVE_FRAMES: u32 = 18;
    /// End (recovery) phase median, frames at 30 fps.
    pub const RECOVERY_FRAMES: u32 = 38;
    /// Hit-reaction clip median, frames at 30 fps.
    pub const HIT_REACTION_FRAMES: u32 = 54;
}

/// Hard cap on one attack's total phase length, in frames. Checked
/// arithmetic past this cap is the `PhaseOverflow` refusal.
pub const MAX_TOTAL_FRAMES: u32 = 1_000_000;
/// Maximum hit windows on one record.
pub const MAX_WINDOWS: usize = 32;
/// Maximum status-effect ids on one record.
pub const MAX_STATUS_EFFECTS: usize = 16;
/// Maximum length of an id string, in bytes.
pub const MAX_ID_BYTES: usize = 128;

/// Record kind. A projectile attack is a *kind* of the same record
/// (Pure Onyx's `DBProjectileAttackData` shape), not a subclass
/// hierarchy in code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordKind {
    Melee,
    Projectile,
}

impl RecordKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Melee => "melee",
            Self::Projectile => "projectile",
        }
    }
}

/// Classification: what sort of attack this is (Pure Onyx `attackType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttackType {
    Strike,
    Sweep,
    Projectile,
    Grab,
    Collision,
    Environment,
}

impl AttackType {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strike => "strike",
            Self::Sweep => "sweep",
            Self::Projectile => "projectile",
            Self::Grab => "grab",
            Self::Collision => "collision",
            Self::Environment => "environment",
        }
    }
}

/// Classification: what carries the hit (Pure Onyx `collisionType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionType {
    Weapon,
    Body,
    Projectile,
    Zone,
}

impl CollisionType {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Weapon => "weapon",
            Self::Body => "body",
            Self::Projectile => "projectile",
            Self::Zone => "zone",
        }
    }
}

/// Classification: damage flavour (Pure Onyx `damageType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageType {
    Blunt,
    Slash,
    Pierce,
    Energy,
    None,
}

impl DamageType {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blunt => "blunt",
            Self::Slash => "slash",
            Self::Pierce => "pierce",
            Self::Energy => "energy",
            Self::None => "none",
        }
    }
}

/// One damage flag (Pure Onyx `DamageFlags` members, as a closed set).
/// Canonical serialisation order is declaration order here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DamageFlag {
    ChipDamage,
    IgnoresGuard,
    Unblockable,
    GroundOnly,
    AirOnly,
}

impl DamageFlag {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ChipDamage => "chip_damage",
            Self::IgnoresGuard => "ignores_guard",
            Self::Unblockable => "unblockable",
            Self::GroundOnly => "ground_only",
            Self::AirOnly => "air_only",
        }
    }

    /// All flags, in canonical (declaration) order.
    pub const ALL: [DamageFlag; 5] = [
        Self::ChipDamage,
        Self::IgnoresGuard,
        Self::Unblockable,
        Self::GroundOnly,
        Self::AirOnly,
    ];
}

/// A body location named by a record (Pure Onyx `targetLocation` /
/// `receiverLookLocation`, one closed vocabulary for both).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyLocation {
    Any,
    Front,
    Back,
    Head,
    Torso,
    Legs,
}

impl BodyLocation {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Front => "front",
            Self::Back => "back",
            Self::Head => "head",
            Self::Torso => "torso",
            Self::Legs => "legs",
        }
    }
}

/// Direction half of a reaction-matrix cell (MEC-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionDirection {
    Any,
    Front,
    Back,
}

impl ReactionDirection {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Front => "front",
            Self::Back => "back",
        }
    }
}

/// Severity half of a reaction-matrix cell (MEC-8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReactionSeverity {
    Light,
    Heavy,
    Launch,
    Knockdown,
}

impl ReactionSeverity {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Heavy => "heavy",
            Self::Launch => "launch",
            Self::Knockdown => "knockdown",
        }
    }
}

/// The reaction-matrix cell an attack's hit lands in (MEC-8): the
/// record names the cell; the matrix itself is a motion-clip library
/// partition, outside this crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReactionCell {
    pub direction: ReactionDirection,
    pub severity: ReactionSeverity,
}

/// Knockdown policy (Pure Onyx `alwaysKnockdown` / `neverKnockdown`
/// collapsed into one required enum). Absence is a named refusal
/// (`MissingKnockdownPolicy`) — the policy is never defaulted silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnockdownPolicy {
    Never,
    Always,
    Conditional,
}

impl KnockdownPolicy {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Always => "always",
            Self::Conditional => "conditional",
        }
    }
}

/// Telegraph phases of one attack, in frame counts at the record's
/// `fps`: anticipation (Start), active (Middle), recovery (End), plus
/// the victim hit-reaction length. Defaults are Kotama's measured
/// medians ([`defaults`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Telegraph {
    pub anticipation_frames: u32,
    pub active_frames: u32,
    pub recovery_frames: u32,
    pub hit_reaction_frames: u32,
}

impl Telegraph {
    /// The Kotama measured medians (MEC-4): Start 30f / Middle 18f /
    /// End 38f, hit reaction 54f, at 30 fps.
    #[must_use]
    pub fn kotama_defaults() -> Telegraph {
        Telegraph {
            anticipation_frames: defaults::ANTICIPATION_FRAMES,
            active_frames: defaults::ACTIVE_FRAMES,
            recovery_frames: defaults::RECOVERY_FRAMES,
            hit_reaction_frames: defaults::HIT_REACTION_FRAMES,
        }
    }

    /// Total attack length in frames; `None` on overflow.
    #[must_use]
    pub fn total_frames(&self) -> Option<u32> {
        self.anticipation_frames
            .checked_add(self.active_frames)?
            .checked_add(self.recovery_frames)
    }

    /// Frame at which the active phase ends (exclusive bound for hit
    /// windows); `None` on overflow.
    #[must_use]
    pub fn active_end(&self) -> Option<u32> {
        self.anticipation_frames.checked_add(self.active_frames)
    }
}

/// One canonical hit window (MEC-3): a frame interval **on the
/// record**, half-open `[start_frame, end_frame)`, naming the
/// hitbox preset (in the record's collider set) that is live during it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HitWindow {
    pub start_frame: u32,
    pub end_frame: u32,
    pub hitbox_preset: String,
}

/// Hitstop: time-scale during the stop (milli; 0 = frozen, 1000 =
/// normal speed) and its duration in frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hitstop {
    pub speed: Milli,
    pub duration_frames: u32,
}

/// An (intensity, duration) pair — the shape of both the actor shake
/// and the camera shake on the source record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shake {
    pub intensity: Milli,
    pub duration_frames: u32,
}

/// Knockback displacement: force (milli), travel time in frames, and
/// whether travel is constrained to the X axis. Presence of this block
/// *is* Pure Onyx's `hasKnockback`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Knockback {
    pub force: Milli,
    pub travel_frames: u32,
    pub x_only: bool,
}

/// The projectile arm of a record (kind = projectile).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectileSpec {
    pub speed: Milli,
    pub lifetime_frames: u32,
    pub max_hits: u32,
}

/// Which telegraph phase a frame falls in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Anticipation,
    Active,
    Recovery,
    Finished,
}

impl Phase {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Anticipation => "anticipation",
            Self::Active => "active",
            Self::Recovery => "recovery",
            Self::Finished => "finished",
        }
    }
}

/// One `attack/1` record. Field groups mirror the measured Pure Onyx
/// `DBAttackData` layout (45 fields; see the build record's mapping
/// table). Optional fields are the ones the source record carries as
/// nullable refs/blocks.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // the bools ARE the measured source record's flag fields; a bitset would hide the format
pub struct AttackRecord {
    pub id: String,
    pub kind: RecordKind,
    // classification
    pub attack_type: AttackType,
    pub collision_type: CollisionType,
    pub damage_type: DamageType,
    pub damage_flags: Vec<DamageFlag>,
    pub target_location: BodyLocation,
    pub receiver_look_location: BodyLocation,
    pub reaction_cell: ReactionCell,
    // damage model
    pub hp_damage: i32,
    pub poise_damage: i32,
    pub status_effects: Vec<String>,
    pub hit_stun_frames: u32,
    pub stamina_cost: i32,
    pub cooldown_frames: u32,
    pub defence_break: bool,
    // hit feel
    pub hitstop: Hitstop,
    pub shake: Shake,
    pub camera_shake: Shake,
    pub impact_sound: Option<String>,
    pub impact_fx: Option<String>,
    pub impact_fx_location: Option<BodyLocation>,
    pub start_sound: Option<String>,
    // displacement
    pub knockback: Option<Knockback>,
    pub knockdown_policy: KnockdownPolicy,
    pub stops_movement: bool,
    /// Pause after the attack, in frames; 0 = no pause (Pure Onyx's
    /// `PauseAfterAttack` + `afterAttackPause` as one field).
    pub pause_after_frames: u32,
    pub allow_multiple_hits: bool,
    pub ground_attack: bool,
    pub friendly_fire: bool,
    pub hits_destructibles: bool,
    pub environment_splash: Option<String>,
    pub prefab_ref: Option<String>,
    // timing
    /// Frame rate of the bound clip; all frame counts are at this rate.
    pub fps: u32,
    /// Telegraph override; `None` = Kotama median defaults apply.
    pub telegraph: Option<Telegraph>,
    /// Canonical hit windows (MEC-3), sorted by start frame,
    /// non-overlapping.
    pub hit_windows: Vec<HitWindow>,
    // binding
    pub clip_ref: String,
    pub state_template_ref: String,
    pub collider_set_ref: String,
    // projectile arm (present iff kind == Projectile)
    pub projectile: Option<ProjectileSpec>,
}

impl AttackRecord {
    /// The telegraph in force: the record's override, or the Kotama
    /// median defaults.
    pub fn effective_telegraph(&self) -> Telegraph {
        self.telegraph.unwrap_or_else(Telegraph::kotama_defaults)
    }

    /// Total attack length in frames under the effective telegraph.
    /// A parsed record is shape-validated, so this never overflows;
    /// the `expect` documents that invariant.
    ///
    /// # Panics
    ///
    /// Panics if the record was constructed by hand with phase
    /// durations whose sum overflows the frame budget, bypassing
    /// parse-time shape validation.
    #[must_use]
    pub fn total_frames(&self) -> u32 {
        self.effective_telegraph()
            .total_frames()
            .expect("shape-validated record: phase sum within budget")
    }

    /// The phase containing `frame` (integer comparisons only).
    #[must_use]
    pub fn phase_at(&self, frame: u32) -> Phase {
        let t = self.effective_telegraph();
        let active_start = t.anticipation_frames;
        let recovery_start = active_start + t.active_frames;
        let total = recovery_start + t.recovery_frames;
        if frame < active_start {
            Phase::Anticipation
        } else if frame < recovery_start {
            Phase::Active
        } else if frame < total {
            Phase::Recovery
        } else {
            Phase::Finished
        }
    }

    /// Iterator over the hit windows live at `frame`. No allocation;
    /// windows are stored sorted, so this is a bounded scan of at most
    /// [`MAX_WINDOWS`] entries.
    #[must_use]
    pub fn windows_at(&self, frame: u32) -> WindowsAt<'_> {
        WindowsAt {
            windows: &self.hit_windows,
            frame,
            index: 0,
        }
    }
}

/// Iterator returned by [`AttackRecord::windows_at`].
pub struct WindowsAt<'a> {
    windows: &'a [HitWindow],
    frame: u32,
    index: usize,
}

impl<'a> Iterator for WindowsAt<'a> {
    type Item = &'a HitWindow;

    fn next(&mut self) -> Option<&'a HitWindow> {
        while let Some(window) = self.windows.get(self.index) {
            self.index += 1;
            if window.start_frame <= self.frame && self.frame < window.end_frame {
                return Some(window);
            }
            if window.start_frame > self.frame {
                // Sorted by start: nothing later can contain this frame.
                return None;
            }
        }
        None
    }
}

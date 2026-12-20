//! The PartRig surface: `sprite-part/1`, a sibling frozen format to
//! `sprite-motion/1` (Maji_Iki build programme, Lane S1; design in
//! hatch `~/workspace/maji-iki-adaptation-20261218/DESIGN.md` §§2–4,
//! ease/clock/additive semantics per the binding Q resolutions in
//! hatch `~/workspace/maji-iki-build-20261219/Q-RESOLUTIONS.md`).
//!
//! Q8 (format home), decided here: PartRig ships as a **sibling
//! format**, not a variant inside `sprite-motion/1`'s successor.
//! The two families share the freeze discipline — canonical sorted
//! keys, a freeze block whose SHA-256 covers the canonical form
//! without the block itself, refusal by name, the frozen form
//! re-validated on read — but not a body shape: a PartRig document
//! stores *sparse keys* (phase / ease / TRS / UV cell per part
//! track) and freezes a clock model, where `sprite-motion/1` stores
//! dense integer frame vectors. Folding keys into the pose format
//! would force every existing consumer to branch on two disjoint
//! bodies and would re-version the pose format for a change that
//! is not about poses. The codebase's own grain is named, versioned
//! format strings with per-format parsers (`sprite-motion/1`,
//! `OpenSprite/curves-1`); a sibling named format follows it.
//!
//! Compiler principle (DESIGN §3.1): **store keys, compile frames.**
//! The frozen form is the sparse key set; the dense per-frame
//! output is a deterministic compilation of the frozen keys
//! ([`compile_clip`]), never the stored form.
//!
//! Quanta: phase to milli-phase, position to milli-units, Euler
//! angles to milliradians (the source authors degrees; the frozen
//! form stores the estate's angle unit), scale to milli-percent
//! (1.0 = 100_000), volume to milli-units. UV cells are integers
//! and **stepped only**: a track that marks its cell channel
//! interpolable is refused at freeze, by name.
//!
//! There is no silent clamp anywhere in this module: every input
//! the frozen model cannot represent is refused by name.

use crate::geom::{clamp01, smoothstep, wrap};
use crate::json::{self, Value};
use crate::sha256;
use crate::{CoreError, CoreResult};
use std::f64::consts::PI;

/// The PartRig format tag carried by every frozen document here.
pub const PART_FORMAT: &str = "sprite-part/1";

/// The nominal rate stated in every freeze block: ticks are counted
/// at the source's shipping rate of 30 Hz (Q9). Tick *counts* are
/// the invariant; the rate is provenance.
pub const NOMINAL_RATE_HZ: u32 = 30;

/// Position bound at freeze, in source units. Source positions are
/// small (tens of units); the bound exists so a drifted or hostile
/// value is refused by name instead of freezing into nonsense.
pub const POS_BOUND: f64 = 100_000.0;

/// Scale bound at freeze (absolute value, source units).
pub const SCALE_BOUND: f64 = 10_000.0;

/// Largest milliradian magnitude on the wrapped circle (mirrors
/// `frozen::ANGLE_MILLI_MAX`).
pub const ANGLE_MILLI_MAX: i32 = 3142;

/// Build a named freeze refusal.
fn freeze_refusal(message: String) -> CoreError {
    CoreError::Freeze(message)
}

// ---------------------------------------------------------------------------
// Clocks (Q2 / Q9)
// ---------------------------------------------------------------------------

/// Which of the source's three clocks a clip freezes against (Q2).
/// There is no single loop period: female base tracks, boy tracks,
/// and reaction clips each run their own clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClockKind {
    /// Female base-pose loop: the counter advances 2 per tick over
    /// `tick_length` counter units (serialized `femaleLoopLength`,
    /// fallback 628 when the serialized value is ≤ 1 = unset).
    FemaleLoop,
    /// Boy loop: phase carries a built-in −0.25 offset
    /// (`phase_offset_milli = -250`); nominal advance 10 counter
    /// units per tick at base speed gives 100 ticks per loop at the
    /// fallback length 1000 (serialized `boyLoopLength` governs
    /// when > 1).
    BoyLoop,
    /// Reaction clip: one-shot over `tick_length` ticks
    /// (`durationFrames`); removed when u ≥ 1, never wraps.
    OneShot,
}

impl ClockKind {
    /// The `kind` tag in the frozen document.
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            ClockKind::FemaleLoop => "female-loop",
            ClockKind::BoyLoop => "boy-loop",
            ClockKind::OneShot => "one-shot",
        }
    }

    fn from_tag(tag: &str) -> CoreResult<Self> {
        match tag {
            "female-loop" => Ok(ClockKind::FemaleLoop),
            "boy-loop" => Ok(ClockKind::BoyLoop),
            "one-shot" => Ok(ClockKind::OneShot),
            other => Err(freeze_refusal(format!("unknown clock kind `{other}`"))),
        }
    }

    /// The nominal counter advance per tick for this clock kind.
    fn default_counter_step(self) -> u32 {
        match self {
            ClockKind::FemaleLoop => 2,
            ClockKind::BoyLoop => 10,
            ClockKind::OneShot => 1,
        }
    }

    /// The built-in phase offset, in milli-phase.
    fn default_phase_offset_milli(self) -> i32 {
        match self {
            ClockKind::BoyLoop => -250,
            _ => 0,
        }
    }
}

/// A clip's frozen clock: kind, tick length (counter units for the
/// loop clocks, ticks for a one-shot), counter advance per tick,
/// and phase offset. Stated in the freeze block of every clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clock {
    pub kind: ClockKind,
    pub tick_length: u32,
    pub counter_step: u32,
    pub phase_offset_milli: i32,
}

impl Clock {
    /// A clock of `kind` over `tick_length` ticks, with the kind's
    /// nominal counter step and phase offset.
    #[must_use]
    pub fn new(kind: ClockKind, tick_length: u32) -> Self {
        Clock {
            kind,
            tick_length,
            counter_step: kind.default_counter_step(),
            phase_offset_milli: kind.default_phase_offset_milli(),
        }
    }

    /// Dense frames in one compiled cycle. Loop clocks compile
    /// `tick_length / counter_step` frames; a one-shot compiles
    /// `tick_length` frames (u = frame / tick_length).
    fn frames_per_cycle(self) -> u32 {
        match self.kind {
            ClockKind::OneShot => self.tick_length,
            _ => self.tick_length / self.counter_step,
        }
    }

    /// The phase at dense frame `frame` of the compiled cycle.
    fn phase_at(self, frame: u32) -> f64 {
        let offset = f64::from(self.phase_offset_milli) / 1000.0;
        match self.kind {
            ClockKind::OneShot => f64::from(frame) / f64::from(self.tick_length),
            _ => {
                let raw =
                    f64::from(frame * self.counter_step) / f64::from(self.tick_length) + offset;
                raw - raw.floor()
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Ease (Q1: the closed vocabulary)
// ---------------------------------------------------------------------------

/// The source's one ease evaluator, in closed estate form (Q1):
///
/// - `ease_back > 0.001` (strict): easeInOutBack with
///   `s = 1.70158 · ease_back · 1.525`; `ease` is ignored.
/// - otherwise `Lerp(u, smoothstep(u), Clamp01(ease))`: 0 = linear,
///   1 = smooth, between = blend.
///
/// The output is **unclamped**: Back overshoot extrapolates the
/// interpolated TRS past its end key, as the source's unclamped
/// lerp does. `u` is the segment-local parameter in `[0, 1]`.
#[must_use]
pub fn evaluate_ease(u: f64, ease: f64, ease_back: f64) -> f64 {
    if ease_back > 0.001 {
        let s = 1.70158 * ease_back * 1.525;
        if u < 0.5 {
            let v = 2.0 * u;
            v * v * ((s + 1.0) * v - s) / 2.0
        } else {
            let v = 2.0 * u - 2.0;
            (v * v * ((s + 1.0) * v + s) + 2.0) / 2.0
        }
    } else {
        let smooth = smoothstep(u);
        u + (smooth - u) * clamp01(ease)
    }
}

// ---------------------------------------------------------------------------
// Candidate model (f64, editable, never shipped)
// ---------------------------------------------------------------------------

/// One authored key on a part track. `uv_cell` is `None` for
/// "unchanged" (the stepped cell carries over from the previous
/// key that set one).
#[derive(Debug, Clone, PartialEq)]
pub struct PartKey {
    /// Normalised phase in `[0, 1]`.
    pub phase: f64,
    /// Ease blend in `[0, 1]` (Q1 rows 2–4).
    pub ease: f64,
    /// Back parameter in `[0, 2]`; `> 0.001` selects Back (Q1 row 1).
    pub ease_back: f64,
    /// Local position, source units.
    pub pos: [f64; 3],
    /// Local Euler angles, **degrees** as authored in the source.
    pub euler_deg: [f64; 3],
    /// Local scale (absolute tracks) or scale offset (additive
    /// tracks, authored around 0 — Q5).
    pub scale: [f64; 3],
    /// UV cell coordinate, or `None` for unchanged.
    pub uv_cell: Option<(i32, i32)>,
}

/// What a track animates: a part's local TRS, or its UV cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackChannel {
    Trs,
    UvCell,
}

impl TrackChannel {
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            TrackChannel::Trs => "trs",
            TrackChannel::UvCell => "uv-cell",
        }
    }

    fn from_tag(tag: &str) -> CoreResult<Self> {
        match tag {
            "trs" => Ok(TrackChannel::Trs),
            "uv-cell" => Ok(TrackChannel::UvCell),
            other => Err(freeze_refusal(format!("unknown track channel `{other}`"))),
        }
    }
}

/// How a track composes (Q5): base-pose tracks are absolute;
/// reaction-clip tracks are additive — position, Euler, and scale
/// all ADD onto the current tick's base result (scale never
/// multiplies), and their UV cells are stepped overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    Absolute,
    Additive,
}

impl TrackKind {
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            TrackKind::Absolute => "absolute",
            TrackKind::Additive => "additive",
        }
    }

    fn from_tag(tag: &str) -> CoreResult<Self> {
        match tag {
            "absolute" => Ok(TrackKind::Absolute),
            "additive" => Ok(TrackKind::Additive),
            other => Err(freeze_refusal(format!("unknown track kind `{other}`"))),
        }
    }
}

/// Whether a track's cell channel steps or (illegally) interpolates.
/// The frozen form is stepped by construction; a candidate marked
/// [`CellMode::Interpolable`] is refused at freeze, by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellMode {
    Stepped,
    Interpolable,
}

/// One part's track within a clip.
#[derive(Debug, Clone, PartialEq)]
pub struct PartTrack {
    pub part_id: i32,
    pub label: String,
    pub channel: TrackChannel,
    pub kind: TrackKind,
    pub cell_mode: CellMode,
    /// Keys in strictly increasing phase order.
    pub keys: Vec<PartKey>,
}

/// One event key on a clip or event track: type / param / phase /
/// volume, on the clip's phase clock.
#[derive(Debug, Clone, PartialEq)]
pub struct EventKey {
    pub phase: f64,
    /// The source's event type code (`SexEventType` ordinal).
    pub kind: i32,
    pub param: String,
    pub volume: f64,
}

/// A sparse part-keyframe clip.
#[derive(Debug, Clone, PartialEq)]
pub struct PartClip {
    pub name: String,
    pub clock: Clock,
    pub tracks: Vec<PartTrack>,
    pub events: Vec<EventKey>,
}

/// The clock an event track runs on (the source's `SexEventClock`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventClock {
    BoyVaginal,
    Female,
    BoyOral,
}

impl EventClock {
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            EventClock::BoyVaginal => "boy-vaginal",
            EventClock::Female => "female",
            EventClock::BoyOral => "boy-oral",
        }
    }

    fn from_tag(tag: &str) -> CoreResult<Self> {
        match tag {
            "boy-vaginal" => Ok(EventClock::BoyVaginal),
            "female" => Ok(EventClock::Female),
            "boy-oral" => Ok(EventClock::BoyOral),
            other => Err(freeze_refusal(format!("unknown event clock `{other}`"))),
        }
    }

    /// From the source's `SexEventClock` ordinal.
    pub fn from_ordinal(ordinal: i32) -> CoreResult<Self> {
        match ordinal {
            0 => Ok(EventClock::BoyVaginal),
            1 => Ok(EventClock::Female),
            2 => Ok(EventClock::BoyOral),
            other => Err(freeze_refusal(format!(
                "unknown event clock ordinal {other}"
            ))),
        }
    }
}

/// A pose-level event track: labelled, clock-typed event keys.
#[derive(Debug, Clone, PartialEq)]
pub struct EventTrack {
    pub label: String,
    pub clock: EventClock,
    pub keys: Vec<EventKey>,
}

/// One part in a sheet's part table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartDef {
    pub part_id: i32,
    pub name: String,
    /// The part's home cell (its first authored key's cell), when
    /// the part carries one.
    pub home_cell: Option<(i32, i32)>,
    /// Pivot in milli-units of the cell (`[0, 1000]` per axis),
    /// measured from the cell's top-left. The source poses parts
    /// about their transform origin; importers record `[0, 0]`
    /// (the origin) unless the source carries a pivot.
    pub pivot_milli: [i32; 2],
    /// Draw order: the part's index in the sheet's part table.
    pub draw_order: i32,
    /// For an F-prefixed flip variant: the name of the part it
    /// flips (DESIGN §2.1 — flip variants are parts in their own
    /// right, recorded as a link, not a runtime flag).
    pub flip_of: Option<String>,
}

/// A part sheet: one texture, a uniform cell grid, and a part
/// table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartSheet {
    pub name: String,
    /// Texture reference (asset name, not a path).
    pub texture: String,
    /// Texture size in pixels.
    pub texture_size: [u32; 2],
    /// Cell size in pixels (a field, not a constant — DESIGN §2.1).
    pub cell_size: [u32; 2],
    /// Pixels per unit, in milli (100.0 = 100_000).
    pub ppu_milli: i32,
    pub parts: Vec<PartDef>,
}

impl PartSheet {
    /// The cell grid dimensions, when the texture divides evenly.
    fn grid_dims(&self) -> Option<(u32, u32)> {
        if self.cell_size[0] == 0 || self.cell_size[1] == 0 {
            return None;
        }
        if !self.texture_size[0].is_multiple_of(self.cell_size[0])
            || !self.texture_size[1].is_multiple_of(self.cell_size[1])
        {
            return None;
        }
        Some((
            self.texture_size[0] / self.cell_size[0],
            self.texture_size[1] / self.cell_size[1],
        ))
    }
}

/// One pose document: a sheet, its clips, its event tracks. The
/// source's whole-pose unit (`SexPoseData`); variants are separate
/// documents sharing the model (DESIGN §2.2).
#[derive(Debug, Clone, PartialEq)]
pub struct PoseDocument {
    pub name: String,
    /// The source's whole-pose mirror flag, carried as data. The
    /// mirrored *derivation* is [`mirror_y`]: a freeze-time act
    /// producing a new document, not a runtime flag.
    pub flip_y: bool,
    pub sheet: PartSheet,
    pub clips: Vec<PartClip>,
    pub event_tracks: Vec<EventTrack>,
}

/// One frame of a still track: an image id with a tick-count
/// duration (Q7 — timing is per-sequence CSV data).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StillFrame {
    pub image_id: String,
    pub duration_ticks: u32,
}

/// How a still sequence ends (Q7 tail directives).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StillTail {
    /// Loop back to frame `loop_from` (`|LOOP:#n`; default 0).
    LoopFrom(usize),
    /// Play once and stop on the last frame (`|ONCE`).
    Once,
}

/// A still track: an ordered sprite-index sequence on the tick
/// clock (the `EroSurv*` mechanism, generalised — DESIGN §2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StillTrack {
    pub name: String,
    pub frames: Vec<StillFrame>,
    pub tail: StillTail,
    /// False for a static single frame (bare id / empty / hidden).
    pub playing: bool,
}

/// Parse a still sequence in the source's FADV CSV format (Q7):
/// `imageId|duration|imageId|duration|…` with an optional trailing
/// `|ONCE` or `|LOOP:#n`. Durations are integer tick counts;
/// trailing letters on a duration token encode shake/breathe
/// effects, not time, and are not timing data. Frames whose parsed
/// duration is ≤ 0 are dropped. A trailing unpaired image id takes
/// the sibling parser's default of 20 ticks. A bare single id, an
/// empty string, or `非表示` yields a static single frame.
///
/// # Errors
///
/// Returns `CoreError::Freeze` when the sequence yields no frames.
pub fn parse_still_sequence(name: &str, text: &str) -> CoreResult<StillTrack> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed == "非表示" {
        return Ok(StillTrack {
            name: name.to_string(),
            frames: vec![StillFrame {
                image_id: trimmed.to_string(),
                duration_ticks: 1,
            }],
            tail: StillTail::LoopFrom(0),
            playing: false,
        });
    }
    let mut tokens: Vec<&str> = trimmed.split('|').collect();
    let mut tail = StillTail::LoopFrom(0);
    if let Some(last) = tokens.last() {
        if *last == "ONCE" {
            tail = StillTail::Once;
            tokens.pop();
        } else if let Some(rest) = last.strip_prefix("LOOP:") {
            let index: usize = rest
                .strip_prefix('#')
                .and_then(|n| n.parse().ok())
                .ok_or_else(|| {
                    freeze_refusal(format!("still sequence `{name}`: bad LOOP tail `{last}`"))
                })?;
            tail = StillTail::LoopFrom(index);
            tokens.pop();
        }
    }
    if tokens.len() == 1 {
        return Ok(StillTrack {
            name: name.to_string(),
            frames: vec![StillFrame {
                image_id: tokens[0].to_string(),
                duration_ticks: 1,
            }],
            tail,
            playing: false,
        });
    }
    let mut frames: Vec<StillFrame> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let image_id = tokens[i];
        let duration = if i + 1 < tokens.len() {
            parse_duration_token(tokens[i + 1])
        } else {
            20
        };
        if duration > 0 {
            frames.push(StillFrame {
                image_id: image_id.to_string(),
                duration_ticks: duration,
            });
        }
        i += 2;
    }
    if frames.is_empty() {
        return Err(freeze_refusal(format!(
            "still sequence `{name}` yields no frames"
        )));
    }
    if let StillTail::LoopFrom(index) = tail
        && index >= frames.len()
    {
        return Err(freeze_refusal(format!(
            "still sequence `{name}` loops from frame {index} of {}",
            frames.len()
        )));
    }
    Ok(StillTrack {
        name: name.to_string(),
        frames,
        tail,
        playing: true,
    })
}

/// The tick count of one duration token: its leading integer.
/// Trailing letters are effect codes, not time (Q7).
fn parse_duration_token(token: &str) -> u32 {
    let digits: String = token.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

/// A reaction binding table: trigger → clip name. A separate
/// runtime asset (DESIGN §2.1): bindings reference clips by name
/// and do **not** freeze into clips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionTable {
    pub pose: String,
    /// `(trigger, clip_name)` pairs, in source order.
    pub bindings: Vec<(String, String)>,
}

// ---------------------------------------------------------------------------
// Frozen model (integers only)
// ---------------------------------------------------------------------------

/// One frozen key: milli-phase, milli ease values, milli-unit
/// position, milliradian Euler angles, milli-percent scale, and a
/// stepped UV cell (`None` = unchanged).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrozenPartKey {
    pub phase_milli: i32,
    pub ease_milli: i32,
    pub ease_back_milli: i32,
    pub pos_milli: [i32; 3],
    pub euler_millirad: [i32; 3],
    pub scale_milli_pct: [i32; 3],
    pub uv_cell: Option<(i32, i32)>,
}

/// One frozen part track. The frozen form has no cell mode: cells
/// are stepped by construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenPartTrack {
    pub part_id: i32,
    pub label: String,
    pub channel: TrackChannel,
    pub kind: TrackKind,
    pub keys: Vec<FrozenPartKey>,
}

/// One frozen event key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenEventKey {
    pub phase_milli: i32,
    pub kind: i32,
    pub param: String,
    pub volume_milli: i32,
}

/// A frozen part clip: sparse keys plus its frozen clock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenPartClip {
    pub name: String,
    pub clock: Clock,
    pub tracks: Vec<FrozenPartTrack>,
    pub events: Vec<FrozenEventKey>,
}

/// A frozen pose-level event track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenEventTrack {
    pub label: String,
    pub clock: EventClock,
    pub keys: Vec<FrozenEventKey>,
}

/// A frozen pose document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenPose {
    pub name: String,
    pub flip_y: bool,
    pub sheet: PartSheet,
    pub clips: Vec<FrozenPartClip>,
    pub event_tracks: Vec<FrozenEventTrack>,
}

/// A frozen still track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenStillTrack {
    pub name: String,
    pub frames: Vec<StillFrame>,
    pub tail: StillTail,
    pub playing: bool,
}

// ---------------------------------------------------------------------------
// Quantisation
// ---------------------------------------------------------------------------

/// Convert an integral `f64` the caller has already range-checked
/// into `i32`. The value is integral and far inside the range by
/// the caller's checks, so the conversion is exact.
#[allow(clippy::cast_possible_truncation)]
fn i32_from_checked_f64(value: f64) -> i32 {
    value as i32
}

/// Quantise a finite, range-checked value by `per` (round to
/// nearest). Callers guarantee the result fits `i32`.
fn quantise(value: f64, per: f64) -> i32 {
    i32_from_checked_f64((value * per).round())
}

/// Refuse a non-finite or out-of-range scalar, by name, else
/// quantise it. `range` is the declared source range (the Q3
/// `[Range]` detectors).
fn quantise_ranged(value: f64, per: f64, range: (f64, f64), what: &str) -> CoreResult<i32> {
    if !value.is_finite() {
        return Err(freeze_refusal(format!("{what} is not finite ({value})")));
    }
    if value < range.0 || value > range.1 {
        return Err(freeze_refusal(format!(
            "{what} {value} lies outside its declared range [{}, {}]",
            range.0, range.1
        )));
    }
    Ok(quantise(value, per))
}

/// Quantise one Euler component: degrees (source) → milliradians
/// on the wrapped circle. Callers have refused non-finite input.
fn quantise_euler_deg(degrees: f64) -> i32 {
    let radians = wrap(degrees * PI / 180.0);
    quantise(radians, 1000.0)
}

// ---------------------------------------------------------------------------
// Freeze: validation + quantisation
// ---------------------------------------------------------------------------

/// Validate and freeze a part sheet.
///
/// # Errors
///
/// `CoreError::Freeze` naming the first violated rule: empty name
/// or texture, a zero cell, a texture the cell does not divide,
/// non-positive PPU, duplicate part entries or names, a `flip_of`
/// naming no part in the sheet, a home cell outside the grid, a
/// pivot outside `[0, 1000]` milli-units, or a draw order that is
/// not the part's table index.
pub fn freeze_sheet(sheet: &PartSheet) -> CoreResult<PartSheet> {
    if sheet.name.is_empty() {
        return Err(freeze_refusal("part sheet has no name".to_string()));
    }
    if sheet.texture.is_empty() {
        return Err(freeze_refusal(format!(
            "part sheet `{}` has no texture reference",
            sheet.name
        )));
    }
    let Some(grid) = sheet.grid_dims() else {
        return Err(freeze_refusal(format!(
            "part sheet `{}`: cell {:?} does not divide texture {:?}",
            sheet.name, sheet.cell_size, sheet.texture_size
        )));
    };
    if sheet.ppu_milli <= 0 {
        return Err(freeze_refusal(format!(
            "part sheet `{}`: ppu_milli {} is not positive",
            sheet.name, sheet.ppu_milli
        )));
    }
    if sheet.parts.is_empty() {
        return Err(freeze_refusal(format!(
            "part sheet `{}` has no parts",
            sheet.name
        )));
    }
    for (index, part) in sheet.parts.iter().enumerate() {
        if part.name.is_empty() {
            return Err(freeze_refusal(format!(
                "part sheet `{}`: part at index {index} has no name",
                sheet.name
            )));
        }
        // A part id may appear twice — once for the part's
        // Transform entry and once for its UV-cell entry (the
        // source's `Breasts` / `Breasts_UV` shape) — but the
        // (id, name) pair is the entry's identity and must be
        // unique, as must the name alone (checked just below).
        if sheet
            .parts
            .iter()
            .filter(|p| p.part_id == part.part_id && p.name == part.name)
            .count()
            > 1
        {
            return Err(freeze_refusal(format!(
                "part sheet `{}`: duplicate part entry (id {}, name `{}`)",
                sheet.name, part.part_id, part.name
            )));
        }
        if sheet.parts.iter().filter(|p| p.name == part.name).count() > 1 {
            return Err(freeze_refusal(format!(
                "part sheet `{}`: duplicate part name `{}`",
                sheet.name, part.name
            )));
        }
        if part.draw_order != i32_from_checked_f64(index as f64) {
            return Err(freeze_refusal(format!(
                "part sheet `{}`: part `{}` draw order {} is not its table index {index}",
                sheet.name, part.name, part.draw_order
            )));
        }
        if part.pivot_milli.iter().any(|&p| !(0..=1000).contains(&p)) {
            return Err(freeze_refusal(format!(
                "part sheet `{}`: part `{}` pivot {:?} lies outside [0, 1000] milli-units",
                sheet.name, part.name, part.pivot_milli
            )));
        }
        if let Some((x, y)) = part.home_cell
            && (x < 0
                || y < 0
                || x >= i32_from_checked_f64(f64::from(grid.0))
                || y >= i32_from_checked_f64(f64::from(grid.1)))
        {
            return Err(freeze_refusal(format!(
                "part sheet `{}`: part `{}` home cell ({x}, {y}) lies outside the {}x{} grid",
                sheet.name, part.name, grid.0, grid.1
            )));
        }
        if let Some(target) = &part.flip_of
            && !sheet.parts.iter().any(|p| &p.name == target)
        {
            return Err(freeze_refusal(format!(
                "part sheet `{}`: part `{}` flips unknown part `{target}`",
                sheet.name, part.name
            )));
        }
    }
    Ok(sheet.clone())
}

/// Freeze one candidate key, under its track's identity for
/// refusal messages.
fn freeze_key(key: &PartKey, track_desc: &str, index: usize) -> CoreResult<FrozenPartKey> {
    let what = |field: &str| format!("key {index} of {track_desc}: {field}");
    let phase_milli = quantise_ranged(key.phase, 1000.0, (0.0, 1.0), &what("phase"))?;
    let ease_milli = quantise_ranged(key.ease, 1000.0, (0.0, 1.0), &what("ease"))?;
    let ease_back_milli = quantise_ranged(key.ease_back, 1000.0, (0.0, 2.0), &what("easeBack"))?;
    let mut pos_milli = [0; 3];
    let mut euler_millirad = [0; 3];
    let mut scale_milli_pct = [0; 3];
    for axis in 0..3 {
        let pos = key.pos[axis];
        if !pos.is_finite() || pos.abs() > POS_BOUND {
            return Err(freeze_refusal(format!(
                "{} is not finite or lies outside ±{POS_BOUND}",
                what(&format!("localPosition axis {axis} ({pos})"))
            )));
        }
        pos_milli[axis] = quantise(pos, 1000.0);
        let euler = key.euler_deg[axis];
        if !euler.is_finite() {
            return Err(freeze_refusal(what(&format!(
                "localEulerAngles axis {axis} is not finite"
            ))));
        }
        euler_millirad[axis] = quantise_euler_deg(euler);
        let scale = key.scale[axis];
        if !scale.is_finite() || scale.abs() > SCALE_BOUND {
            return Err(freeze_refusal(format!(
                "{} is not finite or lies outside ±{SCALE_BOUND}",
                what(&format!("localScale axis {axis} ({scale})"))
            )));
        }
        scale_milli_pct[axis] = quantise(scale, 100_000.0);
    }
    if let Some((x, y)) = key.uv_cell
        && (x < 0 || y < 0)
    {
        return Err(freeze_refusal(format!(
            "{} has negative uv cell ({x}, {y})",
            what("key")
        )));
    }
    Ok(FrozenPartKey {
        phase_milli,
        ease_milli,
        ease_back_milli,
        pos_milli,
        euler_millirad,
        scale_milli_pct,
        uv_cell: key.uv_cell,
    })
}

/// Freeze one event key.
fn freeze_event_key(key: &EventKey, what: &str) -> CoreResult<FrozenEventKey> {
    let phase_milli = quantise_ranged(key.phase, 1000.0, (0.0, 1.0), &format!("{what}: phase"))?;
    if !key.volume.is_finite() || key.volume < 0.0 {
        return Err(freeze_refusal(format!(
            "{what}: volume {} is not finite and non-negative",
            key.volume
        )));
    }
    Ok(FrozenEventKey {
        phase_milli,
        kind: key.kind,
        param: key.param.clone(),
        volume_milli: quantise(key.volume, 1000.0),
    })
}

/// Validate and freeze a part clip.
///
/// Refuses by name on: an empty clip name; a zero tick length; a
/// loop clock whose tick length is not a whole number of counter
/// steps; no tracks; a track with no keys; a duplicate
/// (part, channel) track; **a track whose cell channel is marked
/// interpolable**; keys out of phase order or with a duplicate
/// phase; and any key field outside its declared range (the Q3
/// detectors: phase / ease ∈ [0, 1], easeBack ∈ [0, 2], finite
/// TRS, non-negative cells).
///
/// # Errors
///
/// `CoreError::Freeze` naming the first violated rule.
pub fn freeze_part_clip(clip: &PartClip) -> CoreResult<FrozenPartClip> {
    if clip.name.is_empty() {
        return Err(freeze_refusal("part clip has no name".to_string()));
    }
    if clip.clock.tick_length == 0 {
        return Err(freeze_refusal(format!(
            "clip `{}`: clock tick length is zero",
            clip.name
        )));
    }
    if clip.clock.counter_step == 0 {
        return Err(freeze_refusal(format!(
            "clip `{}`: clock counter step is zero",
            clip.name
        )));
    }
    if clip.clock.kind != ClockKind::OneShot
        && !clip
            .clock
            .tick_length
            .is_multiple_of(clip.clock.counter_step)
    {
        return Err(freeze_refusal(format!(
            "clip `{}`: tick length {} is not a whole number of {}-unit counter steps",
            clip.name, clip.clock.tick_length, clip.clock.counter_step
        )));
    }
    if clip.tracks.is_empty() {
        return Err(freeze_refusal(format!(
            "clip `{}` has no tracks",
            clip.name
        )));
    }
    let mut tracks = Vec::with_capacity(clip.tracks.len());
    for track in &clip.tracks {
        let desc = format!(
            "clip `{}` track part {} (`{}`)",
            clip.name, track.part_id, track.label
        );
        if clip
            .tracks
            .iter()
            .filter(|t| t.part_id == track.part_id && t.channel == track.channel)
            .count()
            > 1
        {
            return Err(freeze_refusal(format!(
                "{desc}: duplicate {} track for the part",
                track.channel.tag()
            )));
        }
        if track.cell_mode == CellMode::Interpolable {
            return Err(freeze_refusal(format!(
                "{desc}: cell channel is marked interpolable; UV cells step, they never interpolate"
            )));
        }
        if track.keys.is_empty() {
            return Err(freeze_refusal(format!("{desc}: track has no keys")));
        }
        let mut keys = Vec::with_capacity(track.keys.len());
        let mut previous_phase: Option<f64> = None;
        for (index, key) in track.keys.iter().enumerate() {
            if let Some(prev) = previous_phase
                && key.phase <= prev
            {
                return Err(freeze_refusal(format!(
                    "{desc}: key {index} phase {} does not strictly follow {prev}",
                    key.phase
                )));
            }
            previous_phase = Some(key.phase);
            keys.push(freeze_key(key, &desc, index)?);
        }
        tracks.push(FrozenPartTrack {
            part_id: track.part_id,
            label: track.label.clone(),
            channel: track.channel,
            kind: track.kind,
            keys,
        });
    }
    let mut events = Vec::with_capacity(clip.events.len());
    for (index, event) in clip.events.iter().enumerate() {
        events.push(freeze_event_key(
            event,
            &format!("clip `{}` event {index}", clip.name),
        )?);
    }
    Ok(FrozenPartClip {
        name: clip.name.clone(),
        clock: clip.clock,
        tracks,
        events,
    })
}

/// Validate and freeze a whole pose document: the sheet, every
/// clip, every event track, and every key's UV cell against the
/// sheet's grid.
///
/// # Errors
///
/// `CoreError::Freeze` naming the first violated rule.
pub fn freeze_pose(pose: &PoseDocument) -> CoreResult<FrozenPose> {
    if pose.name.is_empty() {
        return Err(freeze_refusal("pose document has no name".to_string()));
    }
    let sheet = freeze_sheet(&pose.sheet)?;
    let grid = sheet
        .grid_dims()
        .ok_or_else(|| freeze_refusal(format!("part sheet `{}` grid is undefined", sheet.name)))?;
    let mut clips = Vec::with_capacity(pose.clips.len());
    for clip in &pose.clips {
        let frozen = freeze_part_clip(clip)?;
        for track in &frozen.tracks {
            for key in &track.keys {
                if let Some((x, y)) = key.uv_cell
                    && (x >= i32_from_checked_f64(f64::from(grid.0))
                        || y >= i32_from_checked_f64(f64::from(grid.1)))
                {
                    return Err(freeze_refusal(format!(
                        "clip `{}` track part {}: uv cell ({x}, {y}) lies outside the {}x{} sheet grid",
                        frozen.name, track.part_id, grid.0, grid.1
                    )));
                }
            }
        }
        clips.push(frozen);
    }
    let mut event_tracks = Vec::with_capacity(pose.event_tracks.len());
    for track in &pose.event_tracks {
        let mut keys = Vec::with_capacity(track.keys.len());
        for (index, key) in track.keys.iter().enumerate() {
            keys.push(freeze_event_key(
                key,
                &format!("event track `{}` key {index}", track.label),
            )?);
        }
        event_tracks.push(FrozenEventTrack {
            label: track.label.clone(),
            clock: track.clock,
            keys,
        });
    }
    Ok(FrozenPose {
        name: pose.name.clone(),
        flip_y: pose.flip_y,
        sheet,
        clips,
        event_tracks,
    })
}

/// Validate and freeze a still track.
///
/// # Errors
///
/// `CoreError::Freeze` on an empty name, no frames, a zero
/// duration, or a loop-from index outside the frames.
pub fn freeze_still(track: &StillTrack) -> CoreResult<FrozenStillTrack> {
    if track.name.is_empty() {
        return Err(freeze_refusal("still track has no name".to_string()));
    }
    if track.frames.is_empty() {
        return Err(freeze_refusal(format!(
            "still track `{}` has no frames",
            track.name
        )));
    }
    for (index, frame) in track.frames.iter().enumerate() {
        if frame.duration_ticks == 0 {
            return Err(freeze_refusal(format!(
                "still track `{}` frame {index} has zero duration",
                track.name
            )));
        }
    }
    if let StillTail::LoopFrom(index) = track.tail
        && index >= track.frames.len()
    {
        return Err(freeze_refusal(format!(
            "still track `{}` loops from frame {index} of {}",
            track.name,
            track.frames.len()
        )));
    }
    Ok(FrozenStillTrack {
        name: track.name.clone(),
        frames: track.frames.clone(),
        tail: track.tail,
        playing: track.playing,
    })
}

/// The `flipY` freeze-time derivation (DESIGN §2.2): mirror a
/// frozen pose across the horizontal axis — position y negates,
/// Euler x and z negate (milliradian integers, exact) — producing
/// a new frozen document under `new_name` with the mirror flag
/// toggled. Cells, scales, phases, and event keys are unchanged.
/// The derivation is an involution: mirroring twice returns the
/// original document.
#[must_use]
pub fn mirror_y(pose: &FrozenPose, new_name: &str) -> FrozenPose {
    let mut mirrored = pose.clone();
    mirrored.name = new_name.to_string();
    mirrored.flip_y = !pose.flip_y;
    for clip in &mut mirrored.clips {
        for track in &mut clip.tracks {
            for key in &mut track.keys {
                key.pos_milli[1] = -key.pos_milli[1];
                key.euler_millirad[0] = -key.euler_millirad[0];
                key.euler_millirad[2] = -key.euler_millirad[2];
            }
        }
    }
    mirrored
}

// ---------------------------------------------------------------------------
// Canonical documents (freeze-block discipline, as `frozen`)
// ---------------------------------------------------------------------------

/// An integer as a JSON number. All frozen integers are far inside
/// `f64`'s exact-integer range, so the conversion is exact.
#[allow(clippy::cast_precision_loss)]
fn num(value: i32) -> Value {
    Value::Num(f64::from(value))
}

#[allow(clippy::cast_precision_loss)]
fn num_u32(value: u32) -> Value {
    Value::Num(f64::from(value))
}

#[allow(clippy::cast_precision_loss)]
fn num_usize(value: usize) -> Value {
    Value::Num(value as f64)
}

fn sorted(mut pairs: Vec<(String, Value)>) -> Value {
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    Value::Obj(pairs)
}

fn cell_value(cell: Option<(i32, i32)>) -> Value {
    match cell {
        Some((x, y)) => Value::Arr(vec![num(x), num(y)]),
        None => Value::Null,
    }
}

fn sheet_value(sheet: &PartSheet) -> Value {
    sorted(vec![
        (
            "cell_size".to_string(),
            Value::Arr(vec![
                num_u32(sheet.cell_size[0]),
                num_u32(sheet.cell_size[1]),
            ]),
        ),
        ("format".to_string(), Value::Str(PART_FORMAT.to_string())),
        ("kind".to_string(), Value::Str("part-sheet".to_string())),
        ("name".to_string(), Value::Str(sheet.name.clone())),
        (
            "parts".to_string(),
            Value::Arr(
                sheet
                    .parts
                    .iter()
                    .map(|part| {
                        sorted(vec![
                            ("draw_order".to_string(), num(part.draw_order)),
                            (
                                "flip_of".to_string(),
                                part.flip_of.clone().map_or(Value::Null, Value::Str),
                            ),
                            ("home_cell".to_string(), cell_value(part.home_cell)),
                            ("name".to_string(), Value::Str(part.name.clone())),
                            ("part_id".to_string(), num(part.part_id)),
                            (
                                "pivot_milli".to_string(),
                                Value::Arr(vec![
                                    num(part.pivot_milli[0]),
                                    num(part.pivot_milli[1]),
                                ]),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("ppu_milli".to_string(), num(sheet.ppu_milli)),
        ("texture".to_string(), Value::Str(sheet.texture.clone())),
        (
            "texture_size".to_string(),
            Value::Arr(vec![
                num_u32(sheet.texture_size[0]),
                num_u32(sheet.texture_size[1]),
            ]),
        ),
    ])
}

fn clock_value(clock: Clock) -> Value {
    sorted(vec![
        ("counter_step".to_string(), num_u32(clock.counter_step)),
        ("kind".to_string(), Value::Str(clock.kind.tag().to_string())),
        ("nominal_rate_hz".to_string(), num_u32(NOMINAL_RATE_HZ)),
        (
            "phase_offset_milli".to_string(),
            num(clock.phase_offset_milli),
        ),
        ("tick_length".to_string(), num_u32(clock.tick_length)),
    ])
}

fn key_value(key: &FrozenPartKey) -> Value {
    let (uv_x, uv_y) = match key.uv_cell {
        Some((x, y)) => (x, y),
        None => (-1, -1),
    };
    Value::Arr(vec![
        num(key.phase_milli),
        num(key.ease_milli),
        num(key.ease_back_milli),
        num(key.pos_milli[0]),
        num(key.pos_milli[1]),
        num(key.pos_milli[2]),
        num(key.euler_millirad[0]),
        num(key.euler_millirad[1]),
        num(key.euler_millirad[2]),
        num(key.scale_milli_pct[0]),
        num(key.scale_milli_pct[1]),
        num(key.scale_milli_pct[2]),
        num(uv_x),
        num(uv_y),
    ])
}

fn event_key_value(key: &FrozenEventKey) -> Value {
    sorted(vec![
        ("kind".to_string(), num(key.kind)),
        ("param".to_string(), Value::Str(key.param.clone())),
        ("phase_milli".to_string(), num(key.phase_milli)),
        ("volume_milli".to_string(), num(key.volume_milli)),
    ])
}

fn clip_value(clip: &FrozenPartClip) -> Value {
    sorted(vec![
        ("clock".to_string(), clock_value(clip.clock)),
        (
            "events".to_string(),
            Value::Arr(clip.events.iter().map(event_key_value).collect()),
        ),
        ("format".to_string(), Value::Str(PART_FORMAT.to_string())),
        ("kind".to_string(), Value::Str("part-clip".to_string())),
        ("name".to_string(), Value::Str(clip.name.clone())),
        (
            "tracks".to_string(),
            Value::Arr(
                clip.tracks
                    .iter()
                    .map(|track| {
                        sorted(vec![
                            (
                                "channel".to_string(),
                                Value::Str(track.channel.tag().to_string()),
                            ),
                            (
                                "keys".to_string(),
                                Value::Arr(track.keys.iter().map(key_value).collect()),
                            ),
                            ("kind".to_string(), Value::Str(track.kind.tag().to_string())),
                            ("label".to_string(), Value::Str(track.label.clone())),
                            ("part_id".to_string(), num(track.part_id)),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}

fn pose_value(pose: &FrozenPose) -> Value {
    sorted(vec![
        (
            "clips".to_string(),
            Value::Arr(pose.clips.iter().map(clip_value).collect()),
        ),
        (
            "event_tracks".to_string(),
            Value::Arr(
                pose.event_tracks
                    .iter()
                    .map(|track| {
                        sorted(vec![
                            (
                                "clock".to_string(),
                                Value::Str(track.clock.tag().to_string()),
                            ),
                            (
                                "keys".to_string(),
                                Value::Arr(track.keys.iter().map(event_key_value).collect()),
                            ),
                            ("label".to_string(), Value::Str(track.label.clone())),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("flip_y".to_string(), Value::Bool(pose.flip_y)),
        ("format".to_string(), Value::Str(PART_FORMAT.to_string())),
        ("kind".to_string(), Value::Str("pose".to_string())),
        ("name".to_string(), Value::Str(pose.name.clone())),
        ("sheet".to_string(), sheet_value(&pose.sheet)),
    ])
}

fn still_value(track: &FrozenStillTrack) -> Value {
    let (once, loop_from) = match track.tail {
        StillTail::Once => (true, Value::Null),
        StillTail::LoopFrom(index) => (false, num_usize(index)),
    };
    sorted(vec![
        (
            "frames".to_string(),
            Value::Arr(
                track
                    .frames
                    .iter()
                    .map(|frame| {
                        sorted(vec![
                            ("duration_ticks".to_string(), num_u32(frame.duration_ticks)),
                            ("image_id".to_string(), Value::Str(frame.image_id.clone())),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("format".to_string(), Value::Str(PART_FORMAT.to_string())),
        ("kind".to_string(), Value::Str("still-track".to_string())),
        ("loop_from".to_string(), loop_from),
        ("name".to_string(), Value::Str(track.name.clone())),
        ("once".to_string(), Value::Bool(once)),
        ("playing".to_string(), Value::Bool(track.playing)),
    ])
}

/// The spec hash of a canonical value: lowercase hex SHA-256 of
/// its compact bytes (the value *without* any freeze block).
fn spec_hash(value: &Value) -> String {
    sha256::hex(&sha256::sha256(json::write_compact(value).as_bytes()))
}

/// Wrap a canonical value in its frozen document: the value plus a
/// freeze block whose hash covers the value without the block.
fn document(value: Value) -> String {
    let hash = spec_hash(&value);
    let Value::Obj(mut pairs) = value else {
        unreachable!("canonical values are objects");
    };
    pairs.push((
        "freeze".to_string(),
        Value::Obj(vec![("sha256".to_string(), Value::Str(hash))]),
    ));
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    json::write_compact(&Value::Obj(pairs))
}

/// The frozen document bytes of a part sheet.
#[must_use]
pub fn sheet_document(sheet: &PartSheet) -> String {
    document(sheet_value(sheet))
}

/// The frozen document bytes of a part clip.
#[must_use]
pub fn clip_document(clip: &FrozenPartClip) -> String {
    document(clip_value(clip))
}

/// The frozen document bytes of a pose.
#[must_use]
pub fn pose_document(pose: &FrozenPose) -> String {
    document(pose_value(pose))
}

/// The frozen document bytes of a still track.
#[must_use]
pub fn still_document(track: &FrozenStillTrack) -> String {
    document(still_value(track))
}

/// The canonical document bytes of a reaction table. Bindings are
/// runtime data (DESIGN §2.1): the document is canonical and
/// hash-stamped like a frozen document so twin runs compare
/// byte-for-byte, but it is not a frozen clip and nothing freezes
/// into it.
#[must_use]
pub fn reaction_table_document(table: &ReactionTable) -> String {
    document(reaction_table_value(table))
}

// ---------------------------------------------------------------------------
// Parsing frozen documents (the frozen form re-validated on read)
// ---------------------------------------------------------------------------

/// Read an integer field of a frozen document value.
#[allow(clippy::float_cmp, clippy::cast_possible_truncation)]
fn int_field(value: &Value, field: &str) -> CoreResult<i32> {
    let number = value
        .as_f64()
        .ok_or_else(|| freeze_refusal(format!("{field} must be a number")))?;
    if number != number.trunc() || number.abs() > f64::from(i32::MAX) {
        return Err(freeze_refusal(format!(
            "{field} must be an integer inside the i32 range"
        )));
    }
    Ok(i32_from_checked_f64(number))
}

fn u32_field(value: &Value, field: &str) -> CoreResult<u32> {
    let raw = int_field(value, field)?;
    u32::try_from(raw).map_err(|_| freeze_refusal(format!("{field} must be non-negative")))
}

fn str_field<'a>(value: &'a Value, field: &str) -> CoreResult<&'a str> {
    value
        .get(field)
        .and_then(Value::as_str)
        .ok_or_else(|| freeze_refusal(format!("frozen document: {field} must be a string")))
}

fn check_format(value: &Value, kind: &str) -> CoreResult<()> {
    let format = str_field(value, "format")?;
    if format != PART_FORMAT {
        return Err(freeze_refusal(format!(
            "unsupported format `{format}`, expected {PART_FORMAT}"
        )));
    }
    let found = str_field(value, "kind")?;
    if found != kind {
        return Err(freeze_refusal(format!(
            "document kind `{found}`, expected `{kind}`"
        )));
    }
    Ok(())
}

fn check_freeze_block(value: &Value, canonical: &Value) -> CoreResult<()> {
    if let Some(freeze) = value.get("freeze") {
        let recorded = freeze
            .get("sha256")
            .and_then(Value::as_str)
            .ok_or_else(|| freeze_refusal("freeze.sha256 must be a string".to_string()))?;
        let computed = spec_hash(canonical);
        if recorded != computed {
            return Err(freeze_refusal(format!(
                "freeze hash mismatch: recorded {recorded}, computed {computed}"
            )));
        }
    }
    Ok(())
}

fn parse_cell(value: &Value) -> CoreResult<Option<(i32, i32)>> {
    match value {
        Value::Null => Ok(None),
        Value::Arr(items) if items.len() == 2 => Ok(Some((
            int_field(&items[0], "cell x")?,
            int_field(&items[1], "cell y")?,
        ))),
        _ => Err(freeze_refusal(
            "cell must be null or a [x, y] pair".to_string(),
        )),
    }
}

fn parse_sheet(value: &Value) -> CoreResult<PartSheet> {
    check_format(value, "part-sheet")?;
    let pair = |field: &str| -> CoreResult<(i32, i32)> {
        let items = value
            .get(field)
            .and_then(Value::as_arr)
            .ok_or_else(|| freeze_refusal(format!("sheet {field} must be a pair")))?;
        if items.len() != 2 {
            return Err(freeze_refusal(format!("sheet {field} must be a pair")));
        }
        Ok((int_field(&items[0], field)?, int_field(&items[1], field)?))
    };
    let (tex_w, tex_h) = pair("texture_size")?;
    let (cell_w, cell_h) = pair("cell_size")?;
    let parts_value = value
        .get("parts")
        .and_then(Value::as_arr)
        .ok_or_else(|| freeze_refusal("sheet parts must be an array".to_string()))?;
    let mut parts = Vec::with_capacity(parts_value.len());
    for part_value in parts_value {
        let pivot = {
            let items = part_value
                .get("pivot_milli")
                .and_then(Value::as_arr)
                .ok_or_else(|| freeze_refusal("part pivot_milli must be a pair".to_string()))?;
            if items.len() != 2 {
                return Err(freeze_refusal(
                    "part pivot_milli must be a pair".to_string(),
                ));
            }
            [
                int_field(&items[0], "pivot_milli")?,
                int_field(&items[1], "pivot_milli")?,
            ]
        };
        parts.push(PartDef {
            part_id: int_field(
                part_value
                    .get("part_id")
                    .ok_or_else(|| freeze_refusal("part_id missing".to_string()))?,
                "part_id",
            )?,
            name: str_field(part_value, "name")?.to_string(),
            home_cell: parse_cell(
                part_value
                    .get("home_cell")
                    .ok_or_else(|| freeze_refusal("home_cell missing".to_string()))?,
            )?,
            pivot_milli: pivot,
            draw_order: int_field(
                part_value
                    .get("draw_order")
                    .ok_or_else(|| freeze_refusal("draw_order missing".to_string()))?,
                "draw_order",
            )?,
            flip_of: match part_value.get("flip_of") {
                Some(Value::Null) | None => None,
                Some(Value::Str(s)) => Some(s.clone()),
                Some(_) => {
                    return Err(freeze_refusal(
                        "flip_of must be a string or null".to_string(),
                    ));
                }
            },
        });
    }
    let sheet = PartSheet {
        name: str_field(value, "name")?.to_string(),
        texture: str_field(value, "texture")?.to_string(),
        texture_size: [
            u32::try_from(tex_w)
                .map_err(|_| freeze_refusal("texture_size must be non-negative".to_string()))?,
            u32::try_from(tex_h)
                .map_err(|_| freeze_refusal("texture_size must be non-negative".to_string()))?,
        ],
        cell_size: [
            u32::try_from(cell_w)
                .map_err(|_| freeze_refusal("cell_size must be non-negative".to_string()))?,
            u32::try_from(cell_h)
                .map_err(|_| freeze_refusal("cell_size must be non-negative".to_string()))?,
        ],
        ppu_milli: int_field(
            value
                .get("ppu_milli")
                .ok_or_else(|| freeze_refusal("ppu_milli missing".to_string()))?,
            "ppu_milli",
        )?,
        parts,
    };
    let frozen = freeze_sheet(&sheet)?;
    check_freeze_block(value, &sheet_value(&frozen))?;
    Ok(frozen)
}

fn parse_clock(value: &Value) -> CoreResult<Clock> {
    let kind = ClockKind::from_tag(str_field(value, "kind")?)?;
    let rate = u32_field(
        value
            .get("nominal_rate_hz")
            .ok_or_else(|| freeze_refusal("nominal_rate_hz missing".to_string()))?,
        "nominal_rate_hz",
    )?;
    if rate != NOMINAL_RATE_HZ {
        return Err(freeze_refusal(format!(
            "nominal rate {rate} Hz, expected {NOMINAL_RATE_HZ}"
        )));
    }
    Ok(Clock {
        kind,
        tick_length: u32_field(
            value
                .get("tick_length")
                .ok_or_else(|| freeze_refusal("tick_length missing".to_string()))?,
            "tick_length",
        )?,
        counter_step: u32_field(
            value
                .get("counter_step")
                .ok_or_else(|| freeze_refusal("counter_step missing".to_string()))?,
            "counter_step",
        )?,
        phase_offset_milli: int_field(
            value
                .get("phase_offset_milli")
                .ok_or_else(|| freeze_refusal("phase_offset_milli missing".to_string()))?,
            "phase_offset_milli",
        )?,
    })
}

fn parse_event_key(value: &Value) -> CoreResult<FrozenEventKey> {
    Ok(FrozenEventKey {
        phase_milli: int_field(
            value
                .get("phase_milli")
                .ok_or_else(|| freeze_refusal("phase_milli missing".to_string()))?,
            "phase_milli",
        )?,
        kind: int_field(
            value
                .get("kind")
                .ok_or_else(|| freeze_refusal("event kind missing".to_string()))?,
            "event kind",
        )?,
        param: str_field(value, "param")?.to_string(),
        volume_milli: int_field(
            value
                .get("volume_milli")
                .ok_or_else(|| freeze_refusal("volume_milli missing".to_string()))?,
            "volume_milli",
        )?,
    })
}

fn parse_key(ints: &[Value]) -> CoreResult<FrozenPartKey> {
    if ints.len() != 14 {
        return Err(freeze_refusal(format!(
            "frozen key has {} fields, expected 14",
            ints.len()
        )));
    }
    let at = |i: usize| int_field(&ints[i], "key field");
    let (uv_x, uv_y) = (at(12)?, at(13)?);
    let uv_cell = if uv_x == -1 && uv_y == -1 {
        None
    } else {
        Some((uv_x, uv_y))
    };
    Ok(FrozenPartKey {
        phase_milli: at(0)?,
        ease_milli: at(1)?,
        ease_back_milli: at(2)?,
        pos_milli: [at(3)?, at(4)?, at(5)?],
        euler_millirad: [at(6)?, at(7)?, at(8)?],
        scale_milli_pct: [at(9)?, at(10)?, at(11)?],
        uv_cell,
    })
}

fn parse_clip(value: &Value) -> CoreResult<FrozenPartClip> {
    check_format(value, "part-clip")?;
    let clock = parse_clock(
        value
            .get("clock")
            .ok_or_else(|| freeze_refusal("clip clock missing".to_string()))?,
    )?;
    let tracks_value = value
        .get("tracks")
        .and_then(Value::as_arr)
        .ok_or_else(|| freeze_refusal("clip tracks must be an array".to_string()))?;
    let mut tracks = Vec::with_capacity(tracks_value.len());
    for track_value in tracks_value {
        let keys_value = track_value
            .get("keys")
            .and_then(Value::as_arr)
            .ok_or_else(|| freeze_refusal("track keys must be an array".to_string()))?;
        let mut keys = Vec::with_capacity(keys_value.len());
        for key_value in keys_value {
            let ints = key_value
                .as_arr()
                .ok_or_else(|| freeze_refusal("frozen key must be an array".to_string()))?;
            keys.push(parse_key(ints)?);
        }
        tracks.push(FrozenPartTrack {
            part_id: int_field(
                track_value
                    .get("part_id")
                    .ok_or_else(|| freeze_refusal("part_id missing".to_string()))?,
                "part_id",
            )?,
            label: str_field(track_value, "label")?.to_string(),
            channel: TrackChannel::from_tag(str_field(track_value, "channel")?)?,
            kind: TrackKind::from_tag(str_field(track_value, "kind")?)?,
            keys,
        });
    }
    let events_value = value
        .get("events")
        .and_then(Value::as_arr)
        .ok_or_else(|| freeze_refusal("clip events must be an array".to_string()))?;
    let mut events = Vec::with_capacity(events_value.len());
    for event_value in events_value {
        events.push(parse_event_key(event_value)?);
    }
    let clip = FrozenPartClip {
        name: str_field(value, "name")?.to_string(),
        clock,
        tracks,
        events,
    };
    validate_frozen_clip(&clip)?;
    check_freeze_block(value, &clip_value(&clip))?;
    Ok(clip)
}

/// Re-validate a parsed frozen clip against the frozen model's
/// own invariants (ranges, order, clock divisibility).
fn validate_frozen_clip(clip: &FrozenPartClip) -> CoreResult<()> {
    // Round-trip through the candidate domain at the frozen values
    // is lossy for Euler (milliradians vs degrees), so the frozen
    // invariants are checked directly here.
    if clip.clock.tick_length == 0 || clip.clock.counter_step == 0 {
        return Err(freeze_refusal(format!(
            "clip `{}`: frozen clock has a zero tick length or counter step",
            clip.name
        )));
    }
    if clip.clock.kind != ClockKind::OneShot
        && !clip
            .clock
            .tick_length
            .is_multiple_of(clip.clock.counter_step)
    {
        return Err(freeze_refusal(format!(
            "clip `{}`: frozen tick length is not a whole number of counter steps",
            clip.name
        )));
    }
    if clip.tracks.is_empty() {
        return Err(freeze_refusal(format!(
            "clip `{}` has no tracks",
            clip.name
        )));
    }
    for track in &clip.tracks {
        if track.keys.is_empty() {
            return Err(freeze_refusal(format!(
                "clip `{}` track part {} has no keys",
                clip.name, track.part_id
            )));
        }
        let mut previous: Option<i32> = None;
        for key in &track.keys {
            if !(0..=1000).contains(&key.phase_milli) {
                return Err(freeze_refusal(format!(
                    "clip `{}` track part {}: phase_milli {} outside [0, 1000]",
                    clip.name, track.part_id, key.phase_milli
                )));
            }
            if !(0..=1000).contains(&key.ease_milli) || !(0..=2000).contains(&key.ease_back_milli) {
                return Err(freeze_refusal(format!(
                    "clip `{}` track part {}: ease values outside their declared ranges",
                    clip.name, track.part_id
                )));
            }
            if key
                .euler_millirad
                .iter()
                .any(|&a| a.abs() > ANGLE_MILLI_MAX)
            {
                return Err(freeze_refusal(format!(
                    "clip `{}` track part {}: euler angle outside the milliradian circle",
                    clip.name, track.part_id
                )));
            }
            if let Some((x, y)) = key.uv_cell
                && (x < 0 || y < 0)
            {
                return Err(freeze_refusal(format!(
                    "clip `{}` track part {}: negative uv cell",
                    clip.name, track.part_id
                )));
            }
            if let Some(prev) = previous
                && key.phase_milli <= prev
            {
                return Err(freeze_refusal(format!(
                    "clip `{}` track part {}: keys out of phase order",
                    clip.name, track.part_id
                )));
            }
            previous = Some(key.phase_milli);
        }
    }
    for event in &clip.events {
        if !(0..=1000).contains(&event.phase_milli) || event.volume_milli < 0 {
            return Err(freeze_refusal(format!(
                "clip `{}`: event key outside its declared range",
                clip.name
            )));
        }
    }
    Ok(())
}

/// Parse a frozen pose document (JSON text), re-validating every
/// rule of the frozen form and the freeze hash when present.
///
/// # Errors
///
/// `CoreError::Json` for malformed JSON, `CoreError::Freeze` for a
/// document that fails validation.
pub fn parse_frozen_pose(text: &str) -> CoreResult<FrozenPose> {
    let value = json::parse(text)?;
    check_format(&value, "pose")?;
    let sheet_value = value
        .get("sheet")
        .ok_or_else(|| freeze_refusal("pose sheet missing".to_string()))?;
    let sheet = parse_sheet(sheet_value)?;
    let clips_value = value
        .get("clips")
        .and_then(Value::as_arr)
        .ok_or_else(|| freeze_refusal("pose clips must be an array".to_string()))?;
    let mut clips = Vec::with_capacity(clips_value.len());
    for clip in clips_value {
        clips.push(parse_clip(clip)?);
    }
    let tracks_value = value
        .get("event_tracks")
        .and_then(Value::as_arr)
        .ok_or_else(|| freeze_refusal("pose event_tracks must be an array".to_string()))?;
    let mut event_tracks = Vec::with_capacity(tracks_value.len());
    for track_value in tracks_value {
        let keys_value = track_value
            .get("keys")
            .and_then(Value::as_arr)
            .ok_or_else(|| freeze_refusal("event track keys must be an array".to_string()))?;
        let mut keys = Vec::with_capacity(keys_value.len());
        for key_value in keys_value {
            let key = parse_event_key(key_value)?;
            if !(0..=1000).contains(&key.phase_milli) || key.volume_milli < 0 {
                return Err(freeze_refusal(
                    "event track key outside its declared range".to_string(),
                ));
            }
            keys.push(key);
        }
        event_tracks.push(FrozenEventTrack {
            label: str_field(track_value, "label")?.to_string(),
            clock: EventClock::from_tag(str_field(track_value, "clock")?)?,
            keys,
        });
    }
    let pose = FrozenPose {
        name: str_field(&value, "name")?.to_string(),
        flip_y: value
            .get("flip_y")
            .and_then(Value::as_bool)
            .ok_or_else(|| freeze_refusal("pose flip_y must be a boolean".to_string()))?,
        sheet,
        clips,
        event_tracks,
    };
    check_freeze_block(&value, &pose_value(&pose))?;
    Ok(pose)
}

/// Parse a frozen part-clip document (JSON text).
///
/// # Errors
///
/// As [`parse_frozen_pose`].
pub fn parse_frozen_clip(text: &str) -> CoreResult<FrozenPartClip> {
    let value = json::parse(text)?;
    parse_clip(&value)
}

/// Parse a frozen part-sheet document (JSON text).
///
/// # Errors
///
/// As [`parse_frozen_pose`].
pub fn parse_frozen_sheet(text: &str) -> CoreResult<PartSheet> {
    let value = json::parse(text)?;
    parse_sheet(&value)
}

/// Parse a frozen still-track document (JSON text).
///
/// # Errors
///
/// As [`parse_frozen_pose`].
pub fn parse_frozen_still(text: &str) -> CoreResult<FrozenStillTrack> {
    let value = json::parse(text)?;
    check_format(&value, "still-track")?;
    let frames_value = value
        .get("frames")
        .and_then(Value::as_arr)
        .ok_or_else(|| freeze_refusal("still frames must be an array".to_string()))?;
    let mut frames = Vec::with_capacity(frames_value.len());
    for frame_value in frames_value {
        frames.push(StillFrame {
            image_id: str_field(frame_value, "image_id")?.to_string(),
            duration_ticks: u32_field(
                frame_value
                    .get("duration_ticks")
                    .ok_or_else(|| freeze_refusal("duration_ticks missing".to_string()))?,
                "duration_ticks",
            )?,
        });
    }
    let once = value
        .get("once")
        .and_then(Value::as_bool)
        .ok_or_else(|| freeze_refusal("still once must be a boolean".to_string()))?;
    let tail = if once {
        StillTail::Once
    } else {
        let raw = int_field(
            value
                .get("loop_from")
                .ok_or_else(|| freeze_refusal("loop_from missing".to_string()))?,
            "loop_from",
        )?;
        StillTail::LoopFrom(
            usize::try_from(raw)
                .map_err(|_| freeze_refusal("loop_from must be non-negative".to_string()))?,
        )
    };
    let track = FrozenStillTrack {
        name: str_field(&value, "name")?.to_string(),
        frames,
        tail,
        playing: value
            .get("playing")
            .and_then(Value::as_bool)
            .ok_or_else(|| freeze_refusal("still playing must be a boolean".to_string()))?,
    };
    // Re-run the candidate-side validation on the parsed values.
    freeze_still(&StillTrack {
        name: track.name.clone(),
        frames: track.frames.clone(),
        tail: track.tail,
        playing: track.playing,
    })?;
    check_freeze_block(&value, &still_value(&track))?;
    Ok(track)
}

/// Parse a reaction-table document (JSON text).
///
/// # Errors
///
/// `CoreError::Json` for malformed JSON, `CoreError::Freeze` for a
/// document of the wrong shape.
pub fn parse_reaction_table(text: &str) -> CoreResult<ReactionTable> {
    let value = json::parse(text)?;
    check_format(&value, "reaction-table")?;
    let bindings_value = value
        .get("bindings")
        .and_then(Value::as_arr)
        .ok_or_else(|| freeze_refusal("reaction bindings must be an array".to_string()))?;
    let mut bindings = Vec::with_capacity(bindings_value.len());
    for binding in bindings_value {
        bindings.push((
            str_field(binding, "trigger")?.to_string(),
            str_field(binding, "clip")?.to_string(),
        ));
    }
    let table = ReactionTable {
        pose: str_field(&value, "pose")?.to_string(),
        bindings,
    };
    check_freeze_block(&value, &reaction_table_value(&table))?;
    Ok(table)
}

/// The canonical value of a reaction table (see
/// [`reaction_table_document`]).
fn reaction_table_value(table: &ReactionTable) -> Value {
    sorted(vec![
        (
            "bindings".to_string(),
            Value::Arr(
                table
                    .bindings
                    .iter()
                    .map(|(trigger, clip)| {
                        sorted(vec![
                            ("clip".to_string(), Value::Str(clip.clone())),
                            ("trigger".to_string(), Value::Str(trigger.clone())),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("format".to_string(), Value::Str(PART_FORMAT.to_string())),
        ("kind".to_string(), Value::Str("reaction-table".to_string())),
        ("pose".to_string(), Value::Str(table.pose.clone())),
    ])
}

// ---------------------------------------------------------------------------
// Compilation: frozen keys -> dense frames (store keys, compile frames)
// ---------------------------------------------------------------------------

/// One part's evaluated state in one compiled frame, in frozen
/// integer units. For a UV-cell track the TRS is the stepped key's
/// own TRS (never interpolated); for a TRS track the cell is the
/// stepped cell of the same track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompiledEntry {
    pub part_id: i32,
    pub channel: TrackChannel,
    pub kind: TrackKind,
    pub pos_milli: [i32; 3],
    pub euler_millirad: [i32; 3],
    pub scale_milli_pct: [i32; 3],
    pub uv_cell: Option<(i32, i32)>,
}

/// One compiled dense frame: one entry per track, in track order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledFrame {
    pub entries: Vec<CompiledEntry>,
}

/// Dequantise a frozen key's TRS into source units (position,
/// radians, scale).
fn key_trs(key: &FrozenPartKey) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let mut pos = [0.0; 3];
    let mut euler = [0.0; 3];
    let mut scale = [0.0; 3];
    for axis in 0..3 {
        pos[axis] = f64::from(key.pos_milli[axis]) / 1000.0;
        euler[axis] = f64::from(key.euler_millirad[axis]) / 1000.0;
        scale[axis] = f64::from(key.scale_milli_pct[axis]) / 100_000.0;
    }
    (pos, euler, scale)
}

/// The segment bracketing phase `t` in a loop track, per the
/// source's `TryEvaluate`: (from key, from phase, to key, to phase)
/// with wrap shifts applied to the phases. Keys are in strictly
/// increasing phase order (a frozen invariant).
fn loop_segment(keys: &[FrozenPartKey], t: f64) -> (&FrozenPartKey, f64, &FrozenPartKey, f64) {
    let phase = |key: &FrozenPartKey| f64::from(key.phase_milli) / 1000.0;
    let mut from: Option<&FrozenPartKey> = None;
    let mut to: Option<&FrozenPartKey> = None;
    for key in keys {
        if phase(key) <= t {
            from = Some(key);
        } else {
            to = Some(key);
            break;
        }
    }
    match (from, to) {
        (Some(f), Some(g)) => (f, phase(f), g, phase(g)),
        (Some(f), None) => {
            let g = &keys[0];
            (f, phase(f), g, phase(g) + 1.0)
        }
        (None, Some(g)) => {
            let f = &keys[keys.len() - 1];
            (f, phase(f) - 1.0, g, phase(g))
        }
        (None, None) => unreachable!("a frozen track has at least one key"),
    }
}

/// Evaluate a TRS track's interpolated TRS at phase `t`.
fn eval_trs(track: &FrozenPartTrack, t: f64, one_shot: bool) -> ([f64; 3], [f64; 3], [f64; 3]) {
    let keys = &track.keys;
    let phase = |key: &FrozenPartKey| f64::from(key.phase_milli) / 1000.0;
    if one_shot {
        if t <= phase(&keys[0]) {
            return key_trs(&keys[0]);
        }
        if t >= phase(&keys[keys.len() - 1]) {
            return key_trs(&keys[keys.len() - 1]);
        }
    }
    let (from, from_phase, to, to_phase) = if one_shot {
        let mut f = &keys[0];
        let mut g = &keys[keys.len() - 1];
        for pair in keys.windows(2) {
            if phase(&pair[0]) <= t && t < phase(&pair[1]) {
                f = &pair[0];
                g = &pair[1];
                break;
            }
        }
        (f, phase(f), g, phase(g))
    } else {
        loop_segment(keys, t)
    };
    let span = to_phase - from_phase;
    let u = if span <= 1e-5 {
        0.0
    } else {
        clamp01((t - from_phase) / span)
    };
    let w = evaluate_ease(
        u,
        f64::from(from.ease_milli) / 1000.0,
        f64::from(from.ease_back_milli) / 1000.0,
    );
    let (fp, fe, fs) = key_trs(from);
    let (tp, te, ts) = key_trs(to);
    let mut pos = [0.0; 3];
    let mut euler = [0.0; 3];
    let mut scale = [0.0; 3];
    for axis in 0..3 {
        pos[axis] = fp[axis] + (tp[axis] - fp[axis]) * w;
        scale[axis] = fs[axis] + (ts[axis] - fs[axis]) * w;
        // Shortest-path angle lerp, unclamped (the source's
        // LerpAngleUnclamped): the Back overshoot extrapolates.
        euler[axis] = fe[axis] + wrap(te[axis] - fe[axis]) * w;
    }
    (pos, euler, scale)
}

/// The stepped key index at phase `t`: the last key with phase
/// ≤ t, wrapping to the last key before the first (loop) or
/// clamping to the first key (one-shot).
fn stepped_index(keys: &[FrozenPartKey], t: f64, one_shot: bool) -> usize {
    let mut index = if one_shot { 0 } else { keys.len() - 1 };
    for (i, key) in keys.iter().enumerate() {
        if f64::from(key.phase_milli) / 1000.0 <= t {
            index = i;
        } else {
            break;
        }
    }
    index
}

/// The stepped cell at phase `t`: the cell of the stepped key, or
/// — for an "unchanged" key — the most recent earlier key that set
/// one (cyclically for loops, to the track start for one-shots).
fn eval_cell(track: &FrozenPartTrack, t: f64, one_shot: bool) -> Option<(i32, i32)> {
    let keys = &track.keys;
    let start = stepped_index(keys, t, one_shot);
    for step in 0..keys.len() {
        let index = if one_shot {
            if step > start {
                break;
            }
            start - step
        } else {
            (start + keys.len() - step) % keys.len()
        };
        if let Some(cell) = keys[index].uv_cell {
            return Some(cell);
        }
    }
    None
}

/// Quantise an evaluated TRS (source units) back into frozen
/// integer units for the compiled frame.
fn quantise_trs(
    pos: [f64; 3],
    euler_rad: [f64; 3],
    scale: [f64; 3],
) -> ([i32; 3], [i32; 3], [i32; 3]) {
    let mut p = [0; 3];
    let mut e = [0; 3];
    let mut s = [0; 3];
    for axis in 0..3 {
        p[axis] = quantise(pos[axis], 1000.0);
        e[axis] = quantise(wrap(euler_rad[axis]), 1000.0);
        s[axis] = quantise(scale[axis], 100_000.0);
    }
    (p, e, s)
}

/// Compile a frozen clip into dense frames: one frame per tick of
/// the clip's clock cycle, each holding one evaluated entry per
/// track. Deterministic: identical frozen clips compile to
/// identical frames on every run (D-1397).
#[must_use]
pub fn compile_clip(clip: &FrozenPartClip) -> Vec<CompiledFrame> {
    let one_shot = clip.clock.kind == ClockKind::OneShot;
    let frames = clip.clock.frames_per_cycle();
    let mut out = Vec::with_capacity(frames as usize);
    for frame in 0..frames {
        let t = clip.clock.phase_at(frame);
        let mut entries = Vec::with_capacity(clip.tracks.len());
        for track in &clip.tracks {
            let (pos_milli, euler_millirad, scale_milli_pct) = match track.channel {
                TrackChannel::Trs => {
                    let (p, e, s) = eval_trs(track, t, one_shot);
                    quantise_trs(p, e, s)
                }
                TrackChannel::UvCell => {
                    let key = &track.keys[stepped_index(&track.keys, t, one_shot)];
                    (key.pos_milli, key.euler_millirad, key.scale_milli_pct)
                }
            };
            entries.push(CompiledEntry {
                part_id: track.part_id,
                channel: track.channel,
                kind: track.kind,
                pos_milli,
                euler_millirad,
                scale_milli_pct,
                uv_cell: eval_cell(track, t, one_shot),
            });
        }
        out.push(CompiledFrame { entries });
    }
    out
}

/// One part's composed state after the additive layers apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComposedPart {
    pub pos_milli: [i32; 3],
    pub euler_millirad: [i32; 3],
    pub scale_milli_pct: [i32; 3],
    pub uv_cell: Option<(i32, i32)>,
}

/// Wrap a milliradian integer back onto the wrapped circle.
fn wrap_millirad(value: i32) -> i32 {
    quantise(wrap(f64::from(value) / 1000.0), 1000.0)
}

/// Compose one compiled frame: the base pose first, then each
/// additive layer in start order (Q5). Position, Euler, and scale
/// of an additive TRS entry ADD onto the part's current state —
/// scale adds too, it never multiplies — and any cell an additive
/// entry carries is a stepped override. A part a layer names but
/// the base lacks takes the layer's entry as its state.
#[must_use]
pub fn compose_frame(
    base: &CompiledFrame,
    layers: &[&CompiledFrame],
) -> std::collections::BTreeMap<i32, ComposedPart> {
    let mut parts: std::collections::BTreeMap<i32, ComposedPart> =
        std::collections::BTreeMap::new();
    for entry in &base.entries {
        let part = parts.entry(entry.part_id).or_insert(ComposedPart {
            pos_milli: [0; 3],
            euler_millirad: [0; 3],
            scale_milli_pct: [0; 3],
            uv_cell: None,
        });
        match entry.channel {
            TrackChannel::Trs => {
                part.pos_milli = entry.pos_milli;
                part.euler_millirad = entry.euler_millirad;
                part.scale_milli_pct = entry.scale_milli_pct;
                if entry.uv_cell.is_some() {
                    part.uv_cell = entry.uv_cell;
                }
            }
            TrackChannel::UvCell => {
                if entry.uv_cell.is_some() {
                    part.uv_cell = entry.uv_cell;
                }
            }
        }
    }
    for layer in layers {
        for entry in &layer.entries {
            let Some(part) = parts.get_mut(&entry.part_id) else {
                parts.insert(
                    entry.part_id,
                    ComposedPart {
                        pos_milli: entry.pos_milli,
                        euler_millirad: entry.euler_millirad,
                        scale_milli_pct: entry.scale_milli_pct,
                        uv_cell: entry.uv_cell,
                    },
                );
                continue;
            };
            if entry.channel == TrackChannel::Trs {
                for axis in 0..3 {
                    part.pos_milli[axis] += entry.pos_milli[axis];
                    part.euler_millirad[axis] =
                        wrap_millirad(part.euler_millirad[axis] + entry.euler_millirad[axis]);
                    part.scale_milli_pct[axis] += entry.scale_milli_pct[axis];
                }
            }
            if entry.uv_cell.is_some() {
                part.uv_cell = entry.uv_cell;
            }
        }
    }
    parts
}

//! Typed errors for the combat-data formats.
//!
//! Every refusal carries a stable variant name ([`CombatError::name`])
//! so gates and authoring tools can refuse *by name*, per the tranche
//! spec: no invalid document is silently accepted, and no refusal is an
//! anonymous string.

use std::fmt;

/// One refusal from parsing, validation, binding or lane compilation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CombatError {
    // -- document lexer (json.rs) --
    DocumentTooLarge {
        bytes: usize,
    },
    TrailingContent {
        offset: usize,
    },
    UnexpectedByte {
        offset: usize,
    },
    UnterminatedString,
    ControlInString {
        offset: usize,
    },
    BadEscape {
        offset: usize,
    },
    BadUnicodeEscape {
        offset: usize,
    },
    StringTooLong {
        bytes: usize,
    },
    NestingTooDeep {
        depth: usize,
    },
    DuplicateKey {
        key: String,
    },
    NonIntegerNumber {
        offset: usize,
    },
    NumberOutOfRange {
        offset: usize,
    },

    // -- field-strict document shape --
    WrongFormat {
        expected: &'static str,
        found: String,
    },
    UnknownField {
        context: &'static str,
        field: String,
    },
    MissingField {
        context: &'static str,
        field: &'static str,
    },
    WrongType {
        context: &'static str,
        field: &'static str,
        expected: &'static str,
    },
    UnknownEnumValue {
        field: &'static str,
        value: String,
    },
    DuplicateListEntry {
        field: &'static str,
        value: String,
    },
    TooManyEntries {
        field: &'static str,
        count: usize,
        max: usize,
    },
    EmptyList {
        field: &'static str,
    },
    IdTooLong {
        field: &'static str,
        bytes: usize,
    },
    NegativeValue {
        field: &'static str,
        value: i64,
    },
    NegativeDuration {
        field: &'static str,
        value: i64,
    },
    ValueOutOfRange {
        field: &'static str,
        value: i64,
        min: i64,
        max: i64,
    },

    // -- attack/1 shape validation --
    MissingKnockdownPolicy,
    WindowEndBeforeStart {
        start: u32,
        end: u32,
    },
    EmptyWindow {
        start: u32,
    },
    WindowsOutOfOrder {
        index: usize,
    },
    WindowStartsInAnticipation {
        window_start: u32,
        anticipation_frames: u32,
    },
    WindowEndsAfterActive {
        window_end: u32,
        active_end: u32,
    },
    PhaseOverflow {
        anticipation: u32,
        active: u32,
        recovery: u32,
    },
    MissingProjectileSpec,
    UnexpectedProjectileSpec,
    KnockbackTravelZero,

    // -- binding validation (dangling references) --
    DanglingClipRef {
        clip_ref: String,
    },
    DanglingColliderSetRef {
        collider_set_ref: String,
    },
    DanglingHitboxPreset {
        preset: String,
        collider_set_ref: String,
    },
    DanglingStateTemplateRef {
        state_template_ref: String,
    },
    DanglingComboRef {
        from: String,
        to: String,
    },
    ComboCycleNoExit {
        nodes: Vec<String>,
    },

    // -- collider-set/1 --
    DuplicatePresetId {
        preset: String,
    },
    PresetHasNoShapes {
        preset: String,
    },
    NonPositiveExtent {
        preset: String,
        field: &'static str,
        value: i32,
    },

    // -- state-templates/1 --
    DuplicateTemplateId {
        template: String,
    },
    UnknownTemplateParam {
        template: String,
        param: String,
    },
    TemplateParamOutOfRange {
        template: String,
        param: &'static str,
        value: i64,
        min: i64,
        max: i64,
    },

    // -- clip-events/1 lane compilation --
    LaneEventOutOfOrder {
        index: usize,
        frame: u32,
        previous: u32,
    },
    LaneWindowAlreadyOpen {
        frame: u32,
    },
    LaneWindowWithoutOpen {
        frame: u32,
    },
    LaneUnclosedWindow {
        opened_at: u32,
    },
    LaneBindingMismatch {
        field: &'static str,
        lane: String,
        record: String,
    },
}

impl CombatError {
    /// The stable variant name, for by-name refusal in gates and tools.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::DocumentTooLarge { .. } => "DocumentTooLarge",
            Self::TrailingContent { .. } => "TrailingContent",
            Self::UnexpectedByte { .. } => "UnexpectedByte",
            Self::UnterminatedString => "UnterminatedString",
            Self::ControlInString { .. } => "ControlInString",
            Self::BadEscape { .. } => "BadEscape",
            Self::BadUnicodeEscape { .. } => "BadUnicodeEscape",
            Self::StringTooLong { .. } => "StringTooLong",
            Self::NestingTooDeep { .. } => "NestingTooDeep",
            Self::DuplicateKey { .. } => "DuplicateKey",
            Self::NonIntegerNumber { .. } => "NonIntegerNumber",
            Self::NumberOutOfRange { .. } => "NumberOutOfRange",
            Self::WrongFormat { .. } => "WrongFormat",
            Self::UnknownField { .. } => "UnknownField",
            Self::MissingField { .. } => "MissingField",
            Self::WrongType { .. } => "WrongType",
            Self::UnknownEnumValue { .. } => "UnknownEnumValue",
            Self::DuplicateListEntry { .. } => "DuplicateListEntry",
            Self::TooManyEntries { .. } => "TooManyEntries",
            Self::EmptyList { .. } => "EmptyList",
            Self::IdTooLong { .. } => "IdTooLong",
            Self::NegativeValue { .. } => "NegativeValue",
            Self::NegativeDuration { .. } => "NegativeDuration",
            Self::ValueOutOfRange { .. } => "ValueOutOfRange",
            Self::MissingKnockdownPolicy => "MissingKnockdownPolicy",
            Self::WindowEndBeforeStart { .. } => "WindowEndBeforeStart",
            Self::EmptyWindow { .. } => "EmptyWindow",
            Self::WindowsOutOfOrder { .. } => "WindowsOutOfOrder",
            Self::WindowStartsInAnticipation { .. } => "WindowStartsInAnticipation",
            Self::WindowEndsAfterActive { .. } => "WindowEndsAfterActive",
            Self::PhaseOverflow { .. } => "PhaseOverflow",
            Self::MissingProjectileSpec => "MissingProjectileSpec",
            Self::UnexpectedProjectileSpec => "UnexpectedProjectileSpec",
            Self::KnockbackTravelZero => "KnockbackTravelZero",
            Self::DanglingClipRef { .. } => "DanglingClipRef",
            Self::DanglingColliderSetRef { .. } => "DanglingColliderSetRef",
            Self::DanglingHitboxPreset { .. } => "DanglingHitboxPreset",
            Self::DanglingStateTemplateRef { .. } => "DanglingStateTemplateRef",
            Self::DanglingComboRef { .. } => "DanglingComboRef",
            Self::ComboCycleNoExit { .. } => "ComboCycleNoExit",
            Self::DuplicatePresetId { .. } => "DuplicatePresetId",
            Self::PresetHasNoShapes { .. } => "PresetHasNoShapes",
            Self::NonPositiveExtent { .. } => "NonPositiveExtent",
            Self::DuplicateTemplateId { .. } => "DuplicateTemplateId",
            Self::UnknownTemplateParam { .. } => "UnknownTemplateParam",
            Self::TemplateParamOutOfRange { .. } => "TemplateParamOutOfRange",
            Self::LaneEventOutOfOrder { .. } => "LaneEventOutOfOrder",
            Self::LaneWindowAlreadyOpen { .. } => "LaneWindowAlreadyOpen",
            Self::LaneWindowWithoutOpen { .. } => "LaneWindowWithoutOpen",
            Self::LaneUnclosedWindow { .. } => "LaneUnclosedWindow",
            Self::LaneBindingMismatch { .. } => "LaneBindingMismatch",
        }
    }
}

impl fmt::Display for CombatError {
    #[allow(clippy::too_many_lines)] // one flat match arm per variant; the catalogue is the function
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.name())?;
        match self {
            Self::DocumentTooLarge { bytes } => write!(f, "document is {bytes} bytes"),
            Self::TrailingContent { offset } => write!(f, "trailing content at byte {offset}"),
            Self::UnexpectedByte { offset } => write!(f, "unexpected byte at {offset}"),
            Self::UnterminatedString => write!(f, "unterminated string"),
            Self::ControlInString { offset } => {
                write!(f, "raw control character in string at {offset}")
            }
            Self::BadEscape { offset } => write!(f, "bad escape at {offset}"),
            Self::BadUnicodeEscape { offset } => write!(f, "bad unicode escape at {offset}"),
            Self::StringTooLong { bytes } => write!(f, "string is {bytes} bytes"),
            Self::NestingTooDeep { depth } => write!(f, "nesting depth {depth}"),
            Self::DuplicateKey { key } => write!(f, "duplicate key {key:?}"),
            Self::NonIntegerNumber { offset } => {
                write!(
                    f,
                    "non-integer number at {offset} (formats are integer-only)"
                )
            }
            Self::NumberOutOfRange { offset } => write!(f, "number out of i64 range at {offset}"),
            Self::WrongFormat { expected, found } => {
                write!(f, "expected format {expected:?}, found {found:?}")
            }
            Self::UnknownField { context, field } => {
                write!(f, "unknown field {field:?} in {context}")
            }
            Self::MissingField { context, field } => {
                write!(f, "missing field {field:?} in {context}")
            }
            Self::WrongType {
                context,
                field,
                expected,
            } => {
                write!(f, "field {field:?} in {context} must be {expected}")
            }
            Self::UnknownEnumValue { field, value } => {
                write!(f, "unknown value {value:?} for enum field {field:?}")
            }
            Self::DuplicateListEntry { field, value } => {
                write!(f, "duplicate entry {value:?} in list {field:?}")
            }
            Self::TooManyEntries { field, count, max } => {
                write!(f, "list {field:?} has {count} entries, max {max}")
            }
            Self::EmptyList { field } => write!(f, "list {field:?} must not be empty"),
            Self::IdTooLong { field, bytes } => {
                write!(f, "id in {field:?} is {bytes} bytes")
            }
            Self::NegativeValue { field, value } => {
                write!(f, "field {field:?} is negative ({value})")
            }
            Self::NegativeDuration { field, value } => {
                write!(f, "duration field {field:?} is negative ({value})")
            }
            Self::ValueOutOfRange {
                field,
                value,
                min,
                max,
            } => {
                write!(f, "field {field:?} = {value}, outside {min}..={max}")
            }
            Self::MissingKnockdownPolicy => {
                write!(
                    f,
                    "knockdown_policy is absent (never/always/conditional is required)"
                )
            }
            Self::WindowEndBeforeStart { start, end } => {
                write!(f, "hit window end {end} is before its start {start}")
            }
            Self::EmptyWindow { start } => write!(f, "hit window at {start} is empty"),
            Self::WindowsOutOfOrder { index } => {
                write!(
                    f,
                    "hit window {index} starts before the previous window ends"
                )
            }
            Self::WindowStartsInAnticipation {
                window_start,
                anticipation_frames,
            } => write!(
                f,
                "hit window starts at frame {window_start}, inside the anticipation phase \
                 (0..{anticipation_frames})"
            ),
            Self::WindowEndsAfterActive {
                window_end,
                active_end,
            } => write!(
                f,
                "hit window ends at frame {window_end}, after the active phase ends at \
                 {active_end}"
            ),
            Self::PhaseOverflow {
                anticipation,
                active,
                recovery,
            } => write!(
                f,
                "phase durations {anticipation}+{active}+{recovery} overflow the frame budget"
            ),
            Self::MissingProjectileSpec => {
                write!(
                    f,
                    "record kind is projectile but no projectile block is present"
                )
            }
            Self::UnexpectedProjectileSpec => {
                write!(f, "projectile block present on a non-projectile record")
            }
            Self::KnockbackTravelZero => write!(f, "knockback travel_frames is zero"),
            Self::DanglingClipRef { clip_ref } => {
                write!(f, "clip ref {clip_ref:?} is not in the clip registry")
            }
            Self::DanglingColliderSetRef { collider_set_ref } => {
                write!(f, "collider-set ref {collider_set_ref:?} is not registered")
            }
            Self::DanglingHitboxPreset {
                preset,
                collider_set_ref,
            } => write!(
                f,
                "hitbox preset {preset:?} is not in collider set {collider_set_ref:?}"
            ),
            Self::DanglingStateTemplateRef { state_template_ref } => {
                write!(
                    f,
                    "state-template ref {state_template_ref:?} is not in the library"
                )
            }
            Self::DanglingComboRef { from, to } => {
                write!(f, "combo edge {from:?} -> {to:?} names an unknown attack")
            }
            Self::ComboCycleNoExit { nodes } => {
                write!(f, "combo cycle with no exit: {}", nodes.join(", "))
            }
            Self::DuplicatePresetId { preset } => {
                write!(f, "duplicate hitbox preset id {preset:?}")
            }
            Self::PresetHasNoShapes { preset } => {
                write!(f, "hitbox preset {preset:?} has no shapes")
            }
            Self::NonPositiveExtent {
                preset,
                field,
                value,
            } => write!(
                f,
                "shape field {field} in preset {preset:?} is {value}, must be positive"
            ),
            Self::DuplicateTemplateId { template } => {
                write!(f, "duplicate state-template id {template:?}")
            }
            Self::UnknownTemplateParam { template, param } => {
                write!(
                    f,
                    "template {template:?} has unknown parameter {param:?} for its kind"
                )
            }
            Self::TemplateParamOutOfRange {
                template,
                param,
                value,
                min,
                max,
            } => write!(
                f,
                "template {template:?} parameter {param} = {value}, outside {min}..={max}"
            ),
            Self::LaneEventOutOfOrder {
                index,
                frame,
                previous,
            } => write!(
                f,
                "lane event {index} is at frame {frame}, before the previous event at {previous}"
            ),
            Self::LaneWindowAlreadyOpen { frame } => {
                write!(
                    f,
                    "hit-detect-on at frame {frame} while a window is already open"
                )
            }
            Self::LaneWindowWithoutOpen { frame } => {
                write!(
                    f,
                    "hit-detect-off/swap at frame {frame} with no window open"
                )
            }
            Self::LaneUnclosedWindow { opened_at } => {
                write!(f, "hit window opened at frame {opened_at} is never closed")
            }
            Self::LaneBindingMismatch {
                field,
                lane,
                record,
            } => write!(
                f,
                "lane {field} is {lane:?} but the record binds {record:?}"
            ),
        }
    }
}

impl std::error::Error for CombatError {}

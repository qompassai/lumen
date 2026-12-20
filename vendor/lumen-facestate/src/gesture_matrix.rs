//! Gesture-matrix generation — the DFEC mechanism of
//! SPEC.md Part A (Dayzuke Facial Expression Creator lane,
//! Owner ruling D14, 2026-12-19).
//!
//! The matrix is an 8×8 grid of clip cells addressed by
//! (left gesture, right gesture). This module carries the
//! grid, the symmetric autofix, the canonical single-index
//! reduction, the parameter contract, layer naming, and
//! generation of a controller layer description (estate IR;
//! a host materializes it into its own controller asset
//! format).
//!
//! This is lumen's own implementation of the shared spec,
//! written for this crate under the engine separation
//! doctrine (2026-12-19): the spec is the shared contract,
//! the implementations are separate, and nothing here
//! depends on any other engine's tree. The canonical text
//! freeze form is the spec's freeze form, byte for byte —
//! two engines generating from the same grid produce the
//! same canonical text, and the freeze hash is the
//! equivalence proof.

use crate::error::{FacestateError, FacestateResult};

/// Refusal code for a semantically refused generation.
const REFUSED: &str = "TG-FACESTATE-REFUSED";

/// Number of gestures per hand.
pub const GESTURE_COUNT: usize = 8;
/// Number of cells in the 8×8 grid.
pub const CELL_COUNT: usize = GESTURE_COUNT * GESTURE_COUNT;

/// Gesture names by index — the domain's standard vocabulary.
pub const GESTURE_NAMES: [&str; GESTURE_COUNT] = [
    "Default",
    "Fist",
    "Open Hand",
    "Point",
    "Victory",
    "Rock 'n Roll",
    "Gun",
    "Thumbs Up",
];

/// Base name of a generated gesture layer (SPEC §A.5).
pub const LAYER_BASE_NAME: &str = "Facial Gesture Matrix";
/// Name of the left-gesture integer parameter (SPEC §A.4).
pub const PARAM_LEFT: &str = "GestureLeft";
/// Name of the right-gesture integer parameter (SPEC §A.4).
pub const PARAM_RIGHT: &str = "GestureRight";

/// Editor layout steps for generated states (SPEC §A.6).
pub const STATE_STEP_X: f32 = 250.0;
/// Editor layout steps for generated states (SPEC §A.6).
pub const STATE_STEP_Y: f32 = 85.0;

/// Flat index of cell (left, right). Programmer contract:
/// both indices are gestures, i.e. < [`GESTURE_COUNT`].
pub fn cell_index(left: usize, right: usize) -> usize {
    assert!(left < GESTURE_COUNT, "left gesture index out of range");
    assert!(right < GESTURE_COUNT, "right gesture index out of range");
    left * GESTURE_COUNT + right
}

/// The 8×8 gesture grid. `C` is the host's clip reference type.
#[derive(Debug, Clone, PartialEq)]
pub struct GestureGrid<C> {
    cells: [Option<C>; CELL_COUNT],
}

impl<C> GestureGrid<C> {
    /// An empty grid.
    pub fn new() -> Self {
        Self {
            cells: std::array::from_fn(|_| None),
        }
    }

    /// The clip held by cell (left, right), if any.
    pub fn cell(&self, left: usize, right: usize) -> Option<&C> {
        self.cells[cell_index(left, right)].as_ref()
    }

    /// Set or clear cell (left, right).
    pub fn set(&mut self, left: usize, right: usize, clip: Option<C>) {
        let idx = cell_index(left, right);
        self.cells[idx] = clip;
    }

    /// The default clip: the clip held by cell (0, 0), if any.
    pub fn default_clip(&self) -> Option<&C> {
        self.cells[0].as_ref()
    }
}

impl<C: PartialEq> GestureGrid<C> {
    /// SPEC §A.1: a cell is filled iff it holds a clip that is
    /// not the default clip.
    pub fn is_filled(&self, left: usize, right: usize) -> bool {
        match self.cell(left, right) {
            None => false,
            Some(clip) => match self.default_clip() {
                None => true,
                Some(default) => clip != default,
            },
        }
    }

    /// SPEC §A.2: the symmetric autofix source cell for target
    /// (left, right) — the first filled cell in the ruled
    /// lookup order, or `None`.
    pub fn autofix_source(&self, left: usize, right: usize) -> Option<(usize, usize)> {
        let _ = cell_index(left, right); // contract check
        let candidates: [(usize, usize); 2] = if left == 0 && right > 0 {
            [(right, 0), (right, right)]
        } else if right == 0 && left > 0 {
            [(0, left), (left, left)]
        } else if left == right && left > 0 {
            [(left, 0), (0, right)]
        } else {
            return None;
        };
        for &(l, r) in candidates.iter() {
            if self.is_filled(l, r) {
                return Some((l, r));
            }
        }
        None
    }
}

impl<C> Default for GestureGrid<C> {
    fn default() -> Self {
        Self::new()
    }
}

/// SPEC §A.3: reduce a possibly partial gesture pair to a
/// single gesture index. Returns `None` when the pair is
/// invalid (neither hand present, an index out of range, or a
/// genuine two-hand pair that does not reduce).
pub fn canonical_index(
    has_left: bool,
    left: usize,
    has_right: bool,
    right: usize,
) -> Option<usize> {
    if !has_left && !has_right {
        return None;
    }
    if (has_left && left >= GESTURE_COUNT) || (has_right && right >= GESTURE_COUNT) {
        return None;
    }
    if !has_left {
        return Some(right);
    }
    if !has_right {
        return Some(left);
    }
    if left == 0 {
        return Some(right);
    }
    if right == 0 || left == right {
        return Some(left);
    }
    None
}

/// SPEC §A.5: the first free layer name — the base name, or
/// the base name with the smallest free numeric suffix ≥ 2.
pub fn unique_layer_name(existing: &[String]) -> String {
    if !existing.iter().any(|n| n == LAYER_BASE_NAME) {
        return LAYER_BASE_NAME.to_string();
    }
    let mut suffix = 2usize;
    loop {
        let candidate = format!("{LAYER_BASE_NAME} {suffix}");
        if !existing.iter().any(|n| n == &candidate) {
            return candidate;
        }
        suffix += 1;
        assert!(suffix <= 10_000, "layer name suffix space exhausted");
    }
}

/// The kind of a controller parameter, in host terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamKind {
    /// Integer parameter — the only kind a gesture parameter
    /// may have (SPEC §A.4).
    Int,
    /// Floating-point parameter.
    Float,
    /// Boolean parameter.
    Bool,
    /// Trigger parameter.
    Trigger,
}

/// A parameter already present on the target controller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExistingParam {
    /// Parameter name.
    pub name: String,
    /// Parameter kind.
    pub kind: ParamKind,
}

/// A transition condition in the generated layer.
#[derive(Debug, Clone, PartialEq)]
pub struct Condition {
    /// Parameter name (`GestureLeft` / `GestureRight`).
    pub parameter: &'static str,
    /// Threshold the parameter must equal.
    pub equals: usize,
}

/// One generated state (SPEC §A.6).
#[derive(Debug, Clone, PartialEq)]
pub struct StateSpec<C> {
    /// State name: `L{l} R{r} - {GestureName(l)} x {GestureName(r)}`.
    pub name: String,
    /// Left gesture index.
    pub left: usize,
    /// Right gesture index.
    pub right: usize,
    /// Editor position (x, y).
    pub position: (f32, f32),
    /// The state's motion: the cell's clip, or the default
    /// clip when the cell is empty; `None` when neither exists.
    pub motion: Option<C>,
    /// Always `false` in generated states.
    pub write_default_values: bool,
}

/// One generated any-state transition (SPEC §A.6).
#[derive(Debug, Clone, PartialEq)]
pub struct TransitionSpec {
    /// Flat index of the target state.
    pub target_cell: usize,
    /// No exit time.
    pub has_exit_time: bool,
    /// Fixed duration.
    pub has_fixed_duration: bool,
    /// Transition duration, seconds.
    pub duration: f32,
    /// Never transitions to self.
    pub can_transition_to_self: bool,
    /// Exactly two equality conditions: left, then right.
    pub conditions: [Condition; 2],
}

/// A generated gesture layer (estate IR).
#[derive(Debug, Clone, PartialEq)]
pub struct LayerSpec<C> {
    /// Layer name (SPEC §A.5).
    pub name: String,
    /// Layer weight; always 1 in generated layers.
    pub weight: f32,
    /// Flat index of the default state; always cell (0, 0) = 0.
    pub default_state: usize,
    /// Parameters the host must add (SPEC §A.4).
    pub parameters_to_add: Vec<String>,
    /// The 64 states, row-major.
    pub states: Vec<StateSpec<C>>,
    /// The 64 any-state transitions, one per state.
    pub transitions: Vec<TransitionSpec>,
}

impl<C: std::fmt::Display> LayerSpec<C> {
    /// Deterministic canonical text of the layer, one line per
    /// element — the freeze form a host hashes to prove two
    /// generations identical.
    pub fn canonical_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "layer {} weight {} default {}\n",
            self.name, self.weight, self.default_state
        ));
        for p in &self.parameters_to_add {
            out.push_str(&format!("param-add {p}\n"));
        }
        for s in &self.states {
            let motion = match &s.motion {
                Some(c) => c.to_string(),
                None => "-".to_string(),
            };
            out.push_str(&format!(
                "state {} {} pos {} {} motion {} wdv {}\n",
                s.left, s.right, s.position.0, s.position.1, motion, s.write_default_values
            ));
        }
        for t in &self.transitions {
            out.push_str(&format!(
                "trans {} dur {} exit {} fixed {} self {} cond {}={} {}={}\n",
                t.target_cell,
                t.duration,
                t.has_exit_time,
                t.has_fixed_duration,
                t.can_transition_to_self,
                t.conditions[0].parameter,
                t.conditions[0].equals,
                t.conditions[1].parameter,
                t.conditions[1].equals
            ));
        }
        out
    }
}

/// SPEC §A.6: generate the gesture layer for `grid`.
///
/// Refuses when the grid has no default clip, when a gesture
/// parameter already exists with a non-integer kind, or when
/// the transition duration is negative or non-finite.
pub fn generate_layer<C: Clone>(
    grid: &GestureGrid<C>,
    transition_duration: f32,
    existing_layer_names: &[String],
    existing_params: &[ExistingParam],
) -> FacestateResult<LayerSpec<C>> {
    if !transition_duration.is_finite() || transition_duration < 0.0 {
        return Err(FacestateError::new(
            REFUSED,
            "transition duration must be finite and non-negative",
        ));
    }
    let default_clip = grid.default_clip().cloned().ok_or_else(|| {
        FacestateError::new(REFUSED, "gesture matrix has no default clip in cell (0, 0)")
    })?;

    // SPEC §A.4 — parameter contract.
    let mut parameters_to_add: Vec<String> = Vec::new();
    for name in [PARAM_LEFT, PARAM_RIGHT] {
        match existing_params.iter().find(|p| p.name == name) {
            Some(p) if p.kind != ParamKind::Int => {
                return Err(FacestateError::new(
                    REFUSED,
                    format!("parameter {name} exists with a non-integer kind"),
                ));
            }
            Some(_) => {}
            None => parameters_to_add.push(name.to_string()),
        }
    }

    let name = unique_layer_name(existing_layer_names);

    let mut states: Vec<StateSpec<C>> = Vec::with_capacity(CELL_COUNT);
    let mut transitions: Vec<TransitionSpec> = Vec::with_capacity(CELL_COUNT);
    for (left, left_name) in GESTURE_NAMES.iter().enumerate() {
        for (right, right_name) in GESTURE_NAMES.iter().enumerate() {
            let idx = cell_index(left, right);
            let motion = match grid.cell(left, right) {
                Some(clip) => Some(clip.clone()),
                None => Some(default_clip.clone()),
            };
            states.push(StateSpec {
                name: format!("L{left} R{right} - {left_name} x {right_name}"),
                left,
                right,
                position: (right as f32 * STATE_STEP_X, left as f32 * STATE_STEP_Y),
                motion,
                write_default_values: false,
            });
            transitions.push(TransitionSpec {
                target_cell: idx,
                has_exit_time: false,
                has_fixed_duration: true,
                duration: transition_duration,
                can_transition_to_self: false,
                conditions: [
                    Condition {
                        parameter: PARAM_LEFT,
                        equals: left,
                    },
                    Condition {
                        parameter: PARAM_RIGHT,
                        equals: right,
                    },
                ],
            });
        }
    }

    Ok(LayerSpec {
        name,
        weight: 1.0,
        default_state: 0,
        parameters_to_add,
        states,
        transitions,
    })
}

/// The host-independent subset of the persisted matrix config
/// record (SPEC §A.6): what a host writes after generation,
/// minus its own asset references.
#[derive(Debug, Clone, PartialEq)]
pub struct MatrixConfig<C> {
    /// Name of the generated layer.
    pub layer_name: String,
    /// Transition duration used at generation.
    pub transition_duration: f32,
    /// Build mode; generation in this lane is always `Add`.
    pub build_mode: &'static str,
    /// True iff a source controller existed (its other layers
    /// were preserved).
    pub preserved_other_layers: bool,
    /// The 64-cell clip array, flat index `left * 8 + right`.
    pub clips: [Option<C>; CELL_COUNT],
}

impl<C: Clone> MatrixConfig<C> {
    /// Capture the config record for a generated layer.
    pub fn from_grid(
        grid: &GestureGrid<C>,
        layer_name: String,
        transition_duration: f32,
        preserved_other_layers: bool,
    ) -> Self {
        let mut clips: [Option<C>; CELL_COUNT] = std::array::from_fn(|_| None);
        for left in 0..GESTURE_COUNT {
            for right in 0..GESTURE_COUNT {
                clips[cell_index(left, right)] = grid.cell(left, right).cloned();
            }
        }
        Self {
            layer_name,
            transition_duration,
            build_mode: "Add",
            preserved_other_layers,
            clips,
        }
    }
}

//! Facestate seat: the thin adapter that drives a rig's
//! `Fac_` panel from the bundled facestate shared core
//! (`lumen_facestate`) inside the evaluator.
//!
//! The seat owns no facestate semantics. Recipe
//! application, blink suppression, baked-line verification,
//! and sampling are the shared core's player, called as-is;
//! this module only binds a validated panel census and
//! recipe table to an evaluation session at a stated
//! session rate, and hands the player's values to the
//! evaluator's face composition (see `eval`: seat values
//! sum into the working face set exactly as clip face
//! blocks do, and land through the same clamp).
//!
//! Time base (host policy, stated once here): the
//! evaluator speaks frames; the player speaks seconds. A
//! seat is built with the session's frame rate, and frame
//! `f` samples the line at `max(f, 0) / rate` seconds —
//! the clamp mirrors how a clip's effective frame clamps
//! into its range. The numeric boundary is f64 to f32: the
//! player's quantised values are cast once, here, to the
//! engine's face-value type.
//!
//! Composition policy: while a line is loaded it owns the
//! channels in its own channel set; every other channel
//! reads from the recipe state. A channel at exactly 0
//! contributes nothing to a summation composition, so the
//! seat hands over only the channels it actually drives
//! (the line's set, plus recipe-state channels off zero) —
//! the composed pose is identical either way, and the
//! pose's face list names driven channels only, as it does
//! for clips.

use std::collections::{BTreeMap, BTreeSet};

use lumen_facestate::FacestateError;
use lumen_facestate::facestate::{self, BakedLine, PanelCensus, RecipeTable};

use crate::eval::EvalError;

/// Maps a shared-core refusal into the evaluator's error
/// type, preserving the surface's code and message: a
/// facestate refusal reads identically at the evaluator
/// boundary as at the format surface.
fn eval_error(error: FacestateError) -> EvalError {
    let code = match error.code() {
        "TG-FACESTATE-REFUSED" => "TG-FACESTATE-REFUSED",
        "TG-FACESTATE-MALFORMED" => "TG-FACESTATE-MALFORMED",
        _ => "LMN-EVAL-FACESTATE",
    };
    EvalError::new(code, error.message().to_string())
}

/// One evaluation session's facestate drive: one rig's
/// panel census and recipe table, the live recipe state,
/// and at most one loaded baked line, sampled on the
/// session's frame rate.
#[derive(Debug, Clone)]
pub struct FacestateSeat {
    panel: PanelCensus,
    table: RecipeTable,
    state: BTreeMap<String, f64>,
    line: Option<BakedLine>,
    session_rate_hz: u32,
}

impl FacestateSeat {
    /// Binds a panel census and recipe table into a seat
    /// running at `session_rate_hz` frames per second. The
    /// pair is validated by the shared core
    /// (`require_valid`): a table bound to a different
    /// census, or one naming channels the panel does not
    /// carry, is refused before any frame is driven. The
    /// recipe state starts at zero on every channel.
    pub fn new(
        panel: PanelCensus,
        table: RecipeTable,
        session_rate_hz: u32,
    ) -> Result<FacestateSeat, EvalError> {
        if session_rate_hz == 0 {
            return Err(EvalError::new(
                "LMN-EVAL-FACESTATE",
                "session rate must be at least 1 Hz",
            ));
        }
        facestate::require_valid(&panel, &table).map_err(eval_error)?;
        let state = panel
            .channels
            .iter()
            .map(|channel| (channel.name.clone(), 0.0))
            .collect();
        Ok(FacestateSeat {
            panel,
            table,
            state,
            line: None,
            session_rate_hz,
        })
    }

    /// The bound panel census.
    pub fn panel(&self) -> &PanelCensus {
        &self.panel
    }

    /// The live recipe state: every panel channel, by name.
    pub fn state(&self) -> &BTreeMap<String, f64> {
        &self.state
    }

    /// The session rate the seat samples on, in hertz.
    pub fn session_rate_hz(&self) -> u32 {
        self.session_rate_hz
    }

    /// Loads a baked lip-sync line. Checks, in order: every
    /// channel the line drives must exist on the bound
    /// panel (refused by name); the line must carry at
    /// least one key — the player refuses a keyless asset
    /// at sample time, and `evaluate` is infallible, so
    /// that refusal is taken here, at load, with the
    /// player's own code and message; then the player's
    /// verification runs (`player_load` — the asset hash
    /// must match the manifest, so a tampered line is
    /// refused with the surface's refusal, unchanged). A
    /// refused load leaves the previously loaded line, if
    /// any, in place.
    pub fn load_line(&mut self, baked: BakedLine) -> Result<(), EvalError> {
        for channel in &baked.asset.channels {
            if self
                .panel
                .channels
                .iter()
                .all(|panel| &panel.name != channel)
            {
                return Err(eval_error(FacestateError::new(
                    "TG-FACESTATE-REFUSED",
                    format!("line channel {channel} is not on the bound panel"),
                )));
            }
        }
        if baked.asset.keys.is_empty() {
            return Err(eval_error(FacestateError::new(
                "TG-FACESTATE-REFUSED",
                "asset carries no keys",
            )));
        }
        facestate::player_load(&baked).map_err(eval_error)?;
        self.line = Some(baked);
        Ok(())
    }

    /// Unloads the current line, if any. The recipe state
    /// is untouched.
    pub fn clear_line(&mut self) {
        self.line = None;
    }

    /// Applies a recipe through the shared core's protocol
    /// path (reset, pause, apply — the order is the
    /// surface's declaration, checked by the surface; a
    /// table whose declared order differs is refused by the
    /// surface, unchanged). The new state replaces the old
    /// only when the surface accepts the application.
    pub fn apply_recipe(&mut self, name: &str) -> Result<(), EvalError> {
        let next = facestate::apply_recipe(&self.state, &self.panel, &self.table, name, true)
            .map_err(eval_error)?;
        // The surface reads missing channels as 0.0; the
        // seat keeps the state total over the panel so
        // hosts never have to repeat that rule.
        let mut state: BTreeMap<String, f64> = self
            .panel
            .channels
            .iter()
            .map(|channel| (channel.name.clone(), 0.0))
            .collect();
        for (channel, value) in next {
            state.insert(channel, value);
        }
        self.state = state;
        Ok(())
    }

    /// Whether the current recipe state suppresses
    /// blinking, per the table's declared blink rules (the
    /// shared core's `blink_suppressed`, unchanged).
    pub fn blink_suppressed(&self) -> bool {
        facestate::blink_suppressed(&self.state, &self.table)
    }

    /// The channels this seat can drive: every recipe's
    /// weight channels, the blink rules' channels, and the
    /// loaded line's channels, sorted. The evaluator checks
    /// these against the rig when a seat is installed and
    /// when a line is loaded, so a value the seat hands to
    /// the composition always names a rig morph.
    pub fn drivable_channels(&self) -> Vec<String> {
        let mut names: BTreeSet<String> = BTreeSet::new();
        for recipe in self.table.recipes.values() {
            names.extend(recipe.weights.keys().cloned());
        }
        for rule in &self.table.blink.suppress_when {
            names.insert(rule.channel.clone());
        }
        if let Some(line) = &self.line {
            names.extend(line.asset.channels.iter().cloned());
        }
        names.into_iter().collect()
    }

    /// The face values the seat drives at `frame`, as
    /// (channel, value) pairs sorted by channel: the recipe
    /// state's off-zero channels, with the loaded line's
    /// channels overwritten by the player's sample at the
    /// frame's time. This is the seat's whole contribution
    /// to the evaluator's face composition.
    pub fn face_values_at(&self, frame: i64) -> Vec<(String, f32)> {
        let mut values: BTreeMap<String, f64> = self
            .state
            .iter()
            .filter(|(_, value)| **value != 0.0)
            .map(|(name, value)| (name.clone(), *value))
            .collect();
        if let Some(line) = &self.line {
            let t = frame.max(0) as f64 / f64::from(self.session_rate_hz);
            // A loaded line samples at any non-negative
            // time: load refused the one unsampleable case
            // (a keyless asset), and `t` is finite and
            // non-negative by construction.
            let sample = facestate::player_sample(line, t)
                .expect("a loaded line samples at any non-negative time");
            for (name, value) in sample {
                values.insert(name, value);
            }
        }
        values
            .into_iter()
            .map(|(name, value)| (name, value as f32))
            .collect()
    }
}

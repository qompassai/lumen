//! The LVN player (gap G-L2): hosts an `lvn-script/1` build
//! on [`lumen_runtime`] and presents it.
//!
//! [`LvnGame`] is the adapter between the deterministic LVN
//! evaluator and the host's [`Game`] contract: each host input
//! steps the evaluator to its next event, and the event plus
//! the evaluator's staging state render as one canonical
//! [`Frame`] — a staging line, the say line or the numbered
//! choices, and the wait state. Save points surface on the
//! frame; saving and restoring delegate to the evaluator,
//! whose named refusals (`SaveNotAtAnchor`, `AnchorInert`,
//! `BuildMismatch`, …) pass through unchanged.
//!
//! [`play`] is the command loop shared by the interactive
//! binary and scripted play: the same commands, the same
//! transcript, byte-identical between twin runs.

#![forbid(unsafe_code)]

pub mod play;

use lumen_lvn::{Evaluator, Event, FrozenDoc, Input as LvnInput, Stage};
use lumen_runtime::{Frame, Game, HostError, Input, Waiting};

/// One backlog entry: a say line as displayed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacklogEntry {
    /// Statement id of the say line.
    pub stmt: String,
    /// Speaker actor id, or None for narration.
    pub speaker: Option<String>,
    /// The rendered text.
    pub text: String,
}

/// An LVN build hosted on lumen-runtime.
pub struct LvnGame {
    ev: Evaluator,
    /// Content lines of the last interacting frame (say or
    /// choices), re-presented while the evaluator rests at an
    /// anchor or after the story ends.
    content: Vec<String>,
    backlog: Vec<BacklogEntry>,
    ended: bool,
}

impl LvnGame {
    /// Host a compiled build.
    pub fn new(frozen: &FrozenDoc) -> Result<LvnGame, HostError> {
        let ev = Evaluator::new(frozen).map_err(game_err)?;
        Ok(LvnGame {
            ev,
            content: Vec::new(),
            backlog: Vec::new(),
            ended: false,
        })
    }

    /// Compile `.lvn` sources (file name, text) and host the
    /// resulting build.
    pub fn compile(files: &[(&str, &str)]) -> Result<LvnGame, HostError> {
        let frozen = lumen_lvn::compile_sources(files).map_err(game_err)?;
        LvnGame::new(&frozen)
    }

    /// The read history: every say line displayed, in order.
    pub fn backlog(&self) -> &[BacklogEntry] {
        &self.backlog
    }

    /// The frame as it currently stands (after a restore, or
    /// before the first input).
    pub fn current_frame(&self) -> Frame {
        let mut lines = self.stage_lines();
        lines.extend(self.content.iter().cloned());
        Frame {
            lines,
            waiting: if self.ended {
                Waiting::Ended
            } else {
                Waiting::Advance
            },
            save_point: self.ev.at_anchor(),
        }
    }

    fn stage_lines(&self) -> Vec<String> {
        let stage: &Stage = self.ev.stage();
        let mut parts: Vec<String> = Vec::new();
        if let Some(bg) = &stage.background {
            parts.push(format!("bg={bg}"));
        }
        for (actor, (slot, expression)) in &stage.actors {
            parts.push(format!("{actor}@{slot}={expression}"));
        }
        if let Some(music) = &stage.music {
            parts.push(format!("music={music}"));
        }
        for (channel, asset) in &stage.sounds {
            parts.push(format!("sfx{channel}={asset}"));
        }
        if parts.is_empty() {
            Vec::new()
        } else {
            vec![format!("[stage {}]", parts.join(" "))]
        }
    }

    fn frame(&self, waiting: Waiting, save_point: Option<String>) -> Frame {
        let mut lines = self.stage_lines();
        lines.extend(self.content.iter().cloned());
        Frame {
            lines,
            waiting,
            save_point,
        }
    }
}

fn game_err(err: lumen_lvn::LvnError) -> HostError {
    HostError::Game(format!("{}: {}", err.name, err.context))
}

impl Game for LvnGame {
    fn build_hash(&self) -> &str {
        self.ev.build_hash()
    }

    fn step(&mut self, input: Input) -> Result<Frame, HostError> {
        if self.ended {
            return Ok(self.frame(Waiting::Ended, None));
        }
        let lvn_input = match input {
            Input::Advance => LvnInput::Advance,
            Input::Choose(index) => LvnInput::Choose(index as usize),
        };
        match self.ev.next_event(lvn_input).map_err(game_err)? {
            Event::Text {
                stmt,
                speaker,
                text,
            } => {
                self.backlog.push(BacklogEntry {
                    stmt,
                    speaker: speaker.clone(),
                    text: text.clone(),
                });
                self.content = vec![match &speaker {
                    Some(name) => format!("{name}: {text}"),
                    None => text,
                }];
                Ok(self.frame(Waiting::Advance, None))
            }
            Event::Choices { options, .. } => {
                self.content = options
                    .iter()
                    .enumerate()
                    .map(|(i, text)| format!("{}. {text}", i + 1))
                    .collect();
                Ok(self.frame(Waiting::Choice, None))
            }
            Event::Anchor { .. } => {
                // The frame re-presents the current screen;
                // the save point comes from the evaluator
                // (None for an inert anchor).
                Ok(self.frame(Waiting::Advance, self.ev.at_anchor()))
            }
            Event::Ended => {
                self.ended = true;
                Ok(self.frame(Waiting::Ended, None))
            }
        }
    }

    fn save(&self) -> Result<String, HostError> {
        self.ev.save().map_err(game_err)
    }

    fn restore(&mut self, payload: &str) -> Result<(), HostError> {
        self.ev.restore(payload).map_err(game_err)?;
        // The screen is re-derived from the restored staging
        // state; pre-restore content no longer stands.
        self.content.clear();
        self.ended = false;
        Ok(())
    }
}

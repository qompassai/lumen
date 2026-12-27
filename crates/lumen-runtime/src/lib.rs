//! lumen-runtime — lumen's hosted game runtime (gap G-L1).
//!
//! A hosted game is a deterministic stepper behind the
//! [`Game`] trait. The host owns the session discipline around
//! it: a unified reader-input vocabulary ([`Input`]), an
//! op-log of every input, a SHA-256 hash chain over the frames
//! the game presents, a headless replay harness (re-running an
//! op-log on a fresh game must reproduce the chain head), and
//! the `lumen-save/1` envelope service that wraps a game's own
//! save document with its build identity and chain state.
//!
//! The host interprets nothing a game renders: a [`Frame`] is
//! the game's own canonical presentation lines plus what the
//! reader is being waited on for. No clock, no randomness, no
//! I/O — same game, same inputs, same chain head, on every
//! platform, forever.

#![forbid(unsafe_code)]

use sha2::{Digest, Sha256};
use std::fmt;

/// The save envelope format this host writes and reads.
pub const SAVE_FORMAT: &str = "lumen-save/1";
/// Maximum inputs recorded in one session's op-log.
pub const MAX_OPS: usize = 1_000_000;
/// Maximum presentation lines in one frame.
pub const MAX_FRAME_LINES: usize = 4_096;
/// Maximum canonical bytes in one frame.
pub const MAX_FRAME_BYTES: usize = 1 << 20;
/// Maximum bytes in one save envelope.
pub const MAX_ENVELOPE_BYTES: usize = 4 << 20;

/// The unified reader-input vocabulary of a hosted game.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// Advance past the current presentation.
    Advance,
    /// Take the choice at this index among the offered ones
    /// (0-based; presentation numbers from 1).
    Choose(u32),
}

/// What a frame is waiting for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Waiting {
    /// An `Advance` input.
    Advance,
    /// A `Choose` input.
    Choice,
    /// The game has ended; further inputs are refused.
    Ended,
}

/// One presentation snapshot: the game's own rendering of its
/// presentation state, as canonical text lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Presentation lines, in display order.
    pub lines: Vec<String>,
    /// What the reader is waited on for.
    pub waiting: Waiting,
    /// The save point's name, when the game rests at one and
    /// saving is valid now.
    pub save_point: Option<String>,
}

impl Frame {
    /// The canonical byte form the hash chain covers.
    pub fn canonical(&self) -> String {
        let mut out = String::new();
        for line in &self.lines {
            out.push_str(line);
            out.push('\n');
        }
        if let Some(point) = &self.save_point {
            out.push_str("save:");
            out.push_str(point);
            out.push('\n');
        }
        out.push_str(match self.waiting {
            Waiting::Advance => "wait:advance\n",
            Waiting::Choice => "wait:choice\n",
            Waiting::Ended => "wait:ended\n",
        });
        out
    }

    fn check_bounds(&self) -> Result<(), HostError> {
        if self.lines.len() > MAX_FRAME_LINES || self.canonical().len() > MAX_FRAME_BYTES {
            return Err(HostError::FrameTooLarge);
        }
        Ok(())
    }
}

/// A named host refusal. Games refuse through
/// [`HostError::Game`], carrying their own refusal text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    /// The game refused; the string is the game's own named
    /// refusal (`Name: context`).
    Game(String),
    /// The envelope's format string is not `lumen-save/1`.
    UnsupportedFormat(String),
    /// The envelope was written for a different build.
    BuildMismatch {
        /// Build hash recorded in the envelope.
        envelope: String,
        /// Build hash of the game being restored into.
        game: String,
    },
    /// The envelope is not a well-formed save envelope.
    MalformedEnvelope(String),
    /// The session op-log is at its bound.
    OpLogFull,
    /// A frame exceeded the frame bounds.
    FrameTooLarge,
    /// An envelope exceeded the envelope bound.
    EnvelopeTooLarge,
}

impl HostError {
    /// The refusal name, exactly as callers print it.
    pub fn name(&self) -> &'static str {
        match self {
            HostError::Game(_) => "Game",
            HostError::UnsupportedFormat(_) => "UnsupportedFormat",
            HostError::BuildMismatch { .. } => "BuildMismatch",
            HostError::MalformedEnvelope(_) => "MalformedEnvelope",
            HostError::OpLogFull => "OpLogFull",
            HostError::FrameTooLarge => "FrameTooLarge",
            HostError::EnvelopeTooLarge => "EnvelopeTooLarge",
        }
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HostError::Game(text) => write!(f, "{text}"),
            HostError::UnsupportedFormat(found) => {
                write!(f, "UnsupportedFormat: envelope format {found:?}")
            }
            HostError::BuildMismatch { envelope, game } => {
                write!(
                    f,
                    "BuildMismatch: envelope build {envelope}, game build {game}"
                )
            }
            HostError::MalformedEnvelope(why) => write!(f, "MalformedEnvelope: {why}"),
            HostError::OpLogFull => write!(f, "OpLogFull: session op-log at bound {MAX_OPS}"),
            HostError::FrameTooLarge => write!(f, "FrameTooLarge: frame exceeds bounds"),
            HostError::EnvelopeTooLarge => {
                write!(
                    f,
                    "EnvelopeTooLarge: envelope exceeds {MAX_ENVELOPE_BYTES} bytes"
                )
            }
        }
    }
}

impl std::error::Error for HostError {}

/// A hosted game: a deterministic stepper. Implementations
/// must be pure functions of (their build, their restored
/// state, the input sequence) — the host's replay guarantee
/// rests on it.
pub trait Game {
    /// The build identity saves bind to.
    fn build_hash(&self) -> &str;
    /// Step the game by one reader input, returning the new
    /// presentation frame.
    fn step(&mut self, input: Input) -> Result<Frame, HostError>;
    /// The game's own save document. Valid only when the game
    /// rests at a save point; refusals are the game's to name.
    fn save(&self) -> Result<String, HostError>;
    /// Restore from a document this game's `save` wrote.
    /// Refuses by name on a foreign or mismatched document;
    /// on refusal the game is untouched.
    fn restore(&mut self, payload: &str) -> Result<(), HostError>;
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// One hosted session: a game, its op-log, and the hash chain
/// over every frame it has presented.
pub struct Session<G: Game> {
    game: G,
    /// Inputs applied before this session began (carried in
    /// by a restored envelope); they count toward the op bound
    /// but are not themselves recorded here.
    base_ops: usize,
    ops: Vec<Input>,
    head: String,
}

impl<G: Game> Session<G> {
    /// Open a session on a fresh game. The genesis chain head
    /// is the hash of the game's build identity.
    pub fn new(game: G) -> Session<G> {
        let head = sha256_hex(game.build_hash().as_bytes());
        Session {
            game,
            base_ops: 0,
            ops: Vec::new(),
            head,
        }
    }

    /// The hosted game.
    pub fn game(&self) -> &G {
        &self.game
    }

    /// The current chain head: SHA-256 over the build hash and
    /// every frame presented, in order.
    pub fn head(&self) -> &str {
        &self.head
    }

    /// Inputs applied in this session, in order (not counting
    /// any carried in by a restored envelope).
    pub fn ops(&self) -> &[Input] {
        &self.ops
    }

    /// Total inputs the hosted run has consumed, including
    /// any carried in by a restored envelope.
    pub fn op_count(&self) -> usize {
        self.base_ops + self.ops.len()
    }

    /// Step the hosted game: record the input, step, chain
    /// the frame. On a game refusal nothing is recorded and
    /// the chain is untouched.
    pub fn step(&mut self, input: Input) -> Result<Frame, HostError> {
        if self.op_count() >= MAX_OPS {
            return Err(HostError::OpLogFull);
        }
        let frame = self.game.step(input)?;
        frame.check_bounds()?;
        self.ops.push(input);
        let mut material = self.head.clone();
        material.push_str(&frame.canonical());
        self.head = sha256_hex(material.as_bytes());
        Ok(frame)
    }

    /// Replay an op-log on a fresh game and return the
    /// resulting session. Its chain head must equal the head
    /// of the session the op-log was recorded in — that
    /// equality is the determinism gate.
    pub fn replay(game: G, inputs: &[Input]) -> Result<Session<G>, HostError> {
        let mut session = Session::new(game);
        for &input in inputs {
            session.step(input)?;
        }
        Ok(session)
    }

    /// Wrap the game's current save document in a
    /// `lumen-save/1` envelope carrying the build identity,
    /// the op count, and the chain head.
    pub fn save_envelope(&self) -> Result<String, HostError> {
        let payload = self.game.save()?;
        let doc = serde_json::json!({
            "format": SAVE_FORMAT,
            "build": self.game.build_hash(),
            "ops": self.op_count(),
            "head": self.head,
            "payload": payload,
        });
        let text = doc.to_string();
        if text.len() > MAX_ENVELOPE_BYTES {
            return Err(HostError::EnvelopeTooLarge);
        }
        Ok(text)
    }

    /// Restore from an envelope [`Session::save_envelope`]
    /// wrote. The envelope's build must match this session's
    /// game. On success the game is restored, the chain head
    /// continues from the envelope's head, and the op count
    /// continues from the envelope's count (the pre-restore
    /// op-log itself is not recoverable from an envelope and
    /// is dropped — replay is a from-genesis discipline).
    pub fn restore_envelope(&mut self, text: &str) -> Result<(), HostError> {
        if text.len() > MAX_ENVELOPE_BYTES {
            return Err(HostError::EnvelopeTooLarge);
        }
        let doc: serde_json::Value = serde_json::from_str(text)
            .map_err(|e| HostError::MalformedEnvelope(format!("not JSON: {e}")))?;
        match doc.get("format").and_then(serde_json::Value::as_str) {
            Some(SAVE_FORMAT) => {}
            other => {
                return Err(HostError::UnsupportedFormat(format!("{other:?}")));
            }
        }
        let envelope_build = doc
            .get("build")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| HostError::MalformedEnvelope("missing build".into()))?;
        if envelope_build != self.game.build_hash() {
            return Err(HostError::BuildMismatch {
                envelope: envelope_build.to_string(),
                game: self.game.build_hash().to_string(),
            });
        }
        let payload = doc
            .get("payload")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| HostError::MalformedEnvelope("missing payload".into()))?;
        let head = doc
            .get("head")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| HostError::MalformedEnvelope("missing head".into()))?;
        let ops = doc
            .get("ops")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| HostError::MalformedEnvelope("missing ops".into()))?;
        // All envelope checks pass before the game is touched.
        self.game.restore(payload)?;
        self.base_ops = ops as usize;
        self.ops.clear();
        self.head = head.to_string();
        Ok(())
    }
}

//! The frozen-spec op-log: ops serialise canonically, the document
//! carries a SHA-256 freeze hash, and replay is a re-render.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::render::{Canvas, render_stroke};
use crate::spec::{PaintError, StrokeSpec};

pub const FORMAT: &str = "lumen-paint/1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasSpec {
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Op {
    Stroke(StrokeSpec),
}

/// A `lumen-paint/1` document: a canvas plus an ordered op list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpLog {
    pub format: String,
    pub canvas: CanvasSpec,
    pub ops: Vec<Op>,
}

impl OpLog {
    pub fn new(width: u32, height: u32) -> Self {
        OpLog {
            format: FORMAT.to_string(),
            canvas: CanvasSpec { width, height },
            ops: Vec::new(),
        }
    }

    pub fn push_stroke(&mut self, stroke: StrokeSpec) {
        self.ops.push(Op::Stroke(stroke));
    }

    pub fn validate(&self) -> Result<(), PaintError> {
        if self.format != FORMAT {
            return Err(PaintError::BadFormat(self.format.clone()));
        }
        if !(1..=8192).contains(&self.canvas.width) || !(1..=8192).contains(&self.canvas.height) {
            return Err(PaintError::OutOfRange(
                "canvas dimensions must be in 1..=8192".into(),
            ));
        }
        for op in &self.ops {
            match op {
                Op::Stroke(s) => s.validate()?,
            }
        }
        Ok(())
    }

    /// Canonical bytes: JSON value form (keys sorted), no whitespace,
    /// shortest round-trip floats.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, PaintError> {
        let value = serde_json::to_value(self).map_err(|e| PaintError::Json(e.to_string()))?;
        serde_json::to_vec(&value).map_err(|e| PaintError::Json(e.to_string()))
    }

    /// SHA-256 freeze hash over the canonical bytes.
    pub fn freeze_hash(&self) -> Result<String, PaintError> {
        let bytes = self.canonical_bytes()?;
        let mut h = Sha256::new();
        h.update(&bytes);
        Ok(format!("{:x}", h.finalize()))
    }

    /// Parse and validate a document, fail-closed.
    pub fn parse(bytes: &[u8]) -> Result<Self, PaintError> {
        let log: OpLog =
            serde_json::from_slice(bytes).map_err(|e| PaintError::Json(e.to_string()))?;
        log.validate()?;
        Ok(log)
    }

    /// Replay the log: render every op in order onto a fresh canvas
    /// at the given density (1 = spec density).
    pub fn render(&self, density: u32) -> Result<Canvas, PaintError> {
        self.validate()?;
        if density == 0 {
            return Err(PaintError::OutOfRange("density must be >= 1".into()));
        }
        let k = density as f64;
        let mut canvas = Canvas::new(
            (self.canvas.width * density).min(8192 * 4),
            (self.canvas.height * density).min(8192 * 4),
        );
        for op in &self.ops {
            match op {
                Op::Stroke(s) => {
                    let scaled = if density == 1 { s.clone() } else { s.scaled(k) };
                    render_stroke(&mut canvas, &scaled)?;
                }
            }
        }
        Ok(canvas)
    }
}

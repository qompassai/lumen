//! Path pieces: straight runs and arcs with a turn rate. These are
//! the only two path shapes the stroke engine consumes (SPEC.md).

use serde::{Deserialize, Serialize};

use crate::spec::PaintError;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PathPiece {
    Line {
        from: [f64; 2],
        to: [f64; 2],
        #[serde(default = "default_pressure")]
        pressure: f64,
    },
    Arc {
        center: [f64; 2],
        radius: f64,
        start: f64,
        sweep: f64,
        #[serde(default = "default_pressure")]
        pressure: f64,
    },
}

fn default_pressure() -> f64 {
    1.0
}

impl PathPiece {
    pub fn line(from: [f64; 2], to: [f64; 2]) -> Self {
        PathPiece::Line {
            from,
            to,
            pressure: 1.0,
        }
    }

    pub fn piece_pressure(&self) -> f64 {
        match self {
            PathPiece::Line { pressure, .. } | PathPiece::Arc { pressure, .. } => *pressure,
        }
    }

    pub fn length(&self) -> f64 {
        match self {
            PathPiece::Line { from, to, .. } => {
                let dx = to[0] - from[0];
                let dy = to[1] - from[1];
                (dx * dx + dy * dy).sqrt()
            }
            PathPiece::Arc { radius, sweep, .. } => sweep.abs() * radius,
        }
    }

    /// Point and heading (radians) at arc-length distance `s` along
    /// this piece, `s` clamped to the piece length.
    pub fn point_at(&self, s: f64) -> ([f64; 2], f64) {
        match self {
            PathPiece::Line { from, to, .. } => {
                let len = self.length();
                let t = if len > 0.0 {
                    (s / len).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let p = [
                    from[0] + (to[0] - from[0]) * t,
                    from[1] + (to[1] - from[1]) * t,
                ];
                let heading = (to[1] - from[1]).atan2(to[0] - from[0]);
                (p, heading)
            }
            PathPiece::Arc {
                center,
                radius,
                start,
                sweep,
                ..
            } => {
                let len = self.length();
                let t = if len > 0.0 {
                    (s / len).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let ang = start + sweep * t;
                let p = [
                    center[0] + radius * ang.cos(),
                    center[1] + radius * ang.sin(),
                ];
                // Heading is tangent to travel: radial angle +/- 90deg
                // by the sign of the sweep.
                let heading = if *sweep >= 0.0 {
                    ang + std::f64::consts::FRAC_PI_2
                } else {
                    ang - std::f64::consts::FRAC_PI_2
                };
                (p, heading)
            }
        }
    }

    pub fn start_point(&self) -> [f64; 2] {
        self.point_at(0.0).0
    }

    pub fn end_point(&self) -> [f64; 2] {
        self.point_at(self.length()).0
    }

    pub fn validate(&self) -> Result<(), PaintError> {
        let p = self.piece_pressure();
        if !p.is_finite() {
            return Err(PaintError::NonFinite("piece pressure".into()));
        }
        if !(0.0..=2.0).contains(&p) {
            return Err(PaintError::OutOfRange(
                "piece pressure must be in [0, 2]".into(),
            ));
        }
        match self {
            PathPiece::Line { from, to, .. } => {
                for v in [from[0], from[1], to[0], to[1]] {
                    if !v.is_finite() {
                        return Err(PaintError::NonFinite("line coordinate".into()));
                    }
                }
            }
            PathPiece::Arc {
                center,
                radius,
                start,
                sweep,
                ..
            } => {
                for v in [center[0], center[1], *radius, *start, *sweep] {
                    if !v.is_finite() {
                        return Err(PaintError::NonFinite("arc field".into()));
                    }
                }
                if *radius <= 0.0 {
                    return Err(PaintError::OutOfRange("arc radius must be > 0".into()));
                }
            }
        }
        Ok(())
    }

    /// The piece scaled by a density factor (coordinates and radius).
    pub fn scaled(&self, k: f64) -> Self {
        match self {
            PathPiece::Line { from, to, pressure } => PathPiece::Line {
                from: [from[0] * k, from[1] * k],
                to: [to[0] * k, to[1] * k],
                pressure: *pressure,
            },
            PathPiece::Arc {
                center,
                radius,
                start,
                sweep,
                pressure,
            } => PathPiece::Arc {
                center: [center[0] * k, center[1] * k],
                radius: radius * k,
                start: *start,
                sweep: *sweep,
                pressure: *pressure,
            },
        }
    }
}

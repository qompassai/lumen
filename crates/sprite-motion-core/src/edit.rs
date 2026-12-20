//! Frame editing over a clip selection. (SPEC-RE §6.)
//!
//! Edits act on the keys as seen in the preview — including any end
//! blend — and bake only on apply: [`editable`] materialises the blend
//! into the visible range, and the operations then work on plain keys.
//! All operations are pure: the input selection is never mutated, and
//! a rejected operation returns the identical selection.

use crate::pose::{Clip, Pose, frame, mix};

/// A frame-editing operation over the selected range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Delete,
    Duplicate,
    Smooth,
}

/// The editor selection: a clip plus the cursor `index` and the
/// selection `anchor` (the range is `min..=max` of the two).
#[derive(Debug, Clone, PartialEq)]
pub struct Selection {
    pub clip: Clip,
    pub index: usize,
    pub anchor: usize,
}

/// The per-clip frame cap enforced by duplication.
pub const MAX_FRAMES: usize = 3600;

/// Bake the loop blend into the visible range: frames inside the trim
/// window are replaced by their blended [`frame`] values and the
/// blend is cleared. Frames outside the window keep their identity.
/// A clip without a blend is returned unchanged.
pub fn editable(clip: &Clip) -> Clip {
    if clip.blend == 0 {
        return clip.clone();
    }
    let mut out = clip.clone();
    out.blend = 0;
    out.frames = clip
        .frames
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i < clip.start || i > clip.end {
                p.clone()
            } else {
                frame(clip, i as i64)
            }
        })
        .collect();
    out
}

/// Replace the pose at the cursor and move the anchor to the cursor.
pub fn change_pose(state: &Selection, pose: Pose) -> Selection {
    let mut frames = state.clip.frames.clone();
    frames[state.index] = pose;
    Selection {
        clip: Clip {
            frames,
            ..state.clip.clone()
        },
        index: state.index,
        anchor: state.index,
    }
}

/// Apply an operation to the selected range. Guards (all returning
/// the identical selection): the range must lie inside the trim
/// window; delete may not remove the whole window; duplicate may not
/// push the clip past [`MAX_FRAMES`]; smooth needs at least one frame
/// on each side of the range within the window (counting the
/// wraparound neighbours).
pub fn change_range(state: &Selection, op: Operation) -> Selection {
    let clip = &state.clip;
    let (start, end) = (clip.start, clip.end);
    let a = state.index.min(state.anchor);
    let b = state.index.max(state.anchor);
    let n = b - a + 1;
    if a < start || b > end {
        return state.clone();
    }
    match op {
        Operation::Delete => {
            if n > end - start {
                return state.clone();
            }
            let mut frames = clip.frames.clone();
            frames.drain(a..a + n);
            let i = a.min(end - n);
            Selection {
                clip: Clip {
                    frames,
                    end: end - n,
                    ..clip.clone()
                },
                index: i,
                anchor: i,
            }
        }
        Operation::Duplicate => {
            if n + clip.frames.len() > MAX_FRAMES {
                return state.clone();
            }
            let mut frames = clip.frames.clone();
            let copies: Vec<Pose> = frames[a..=b].to_vec();
            for (offset, pose) in copies.into_iter().enumerate() {
                frames.insert(b + 1 + offset, pose);
            }
            Selection {
                clip: Clip {
                    frames,
                    end: end + n,
                    ..clip.clone()
                },
                index: b + n,
                anchor: b + 1,
            }
        }
        Operation::Smooth => {
            if n + 2 > end - start + 1 {
                return state.clone();
            }
            let previous = clip.frames[if a == start { end } else { a - 1 }].clone();
            let next = clip.frames[if b == end { start } else { b + 1 }].clone();
            let mut frames = clip.frames.clone();
            for i in 0..n {
                frames[a + i] = mix(&previous, &next, (i + 1) as f64 / (n + 1) as f64);
            }
            Selection {
                clip: Clip {
                    frames,
                    ..clip.clone()
                },
                index: state.index,
                anchor: state.anchor,
            }
        }
    }
}

//! The clip-editing command stack (design §5; SPEC-RE §6.3–6.5).
//!
//! Every mutation of a clip bank flows through a named [`Command`]
//! with a data payload. Commands validate before they mutate and
//! refuse **by name** — where the pure operations in [`crate::edit`]
//! silently return the input selection, the command layer names the
//! refusal and leaves the bank untouched. Executed commands are
//! recorded on an inspectable stack with before/after clip images,
//! so undo and redo restore byte-identical bank state (the bank's
//! canonical document bytes, via [`crate::freeze::clip_value`]).
//!
//! Frame-edit sessions follow the upstream discipline (SPEC-RE
//! §6.4): opening a session bakes the loop blend into a private
//! working copy via [`crate::edit::editable`]; session commands
//! accumulate against that copy only; `apply_session` commits the
//! session as ONE stack entry and `cancel_session` discards it,
//! leaving the original clip, keys and blend untouched. The history
//! is capped at [`HISTORY_CAP`] entries, the editor's cap of 80.

use crate::edit::{self, Operation, Selection};
use crate::freeze::clip_value;
use crate::json::{self, Value};
use crate::pose::{Clip, Pose};
use crate::{CoreError, CoreResult};

/// Maximum number of entries held on the undo stack (SPEC-RE §6.4:
/// the editor's undo/redo history is capped at 80 selections).
pub const HISTORY_CAP: usize = 80;

/// Onion-skin ghost alphas (SPEC-RE §6.5): previous frame 0.21,
/// next frame 0.15. Display-only; see [`onion_skin`].
pub const ONION_PREVIOUS_ALPHA: f64 = 0.21;
/// See [`ONION_PREVIOUS_ALPHA`].
pub const ONION_NEXT_ALPHA: f64 = 0.15;

/// Upstream's trim rejection, verbatim (SPEC-RE §6.3).
const TRIM_REFUSAL: &str = "Choose a valid range and blend at most half of it.";

/// A named clip-bank mutation with its data payload.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Rename a clip. Refuses an empty name.
    RenameClip { clip: usize, name: String },
    /// Insert a copy of the clip immediately after it.
    DuplicateClip { clip: usize },
    /// Set the trim window. Non-destructive: frames are never
    /// touched. Refuses a window outside the frames, and a window
    /// the clip's current blend no longer fits.
    SetTrim {
        clip: usize,
        start: usize,
        end: usize,
    },
    /// Set the clip frame rate. Refuses fps outside [1, 60]
    /// (SPEC-RE §6.3).
    SetClipFps { clip: usize, fps: f64 },
    /// Set the loop blend. Refuses a blend over half the frame
    /// count or over half the trim window (SPEC-RE §6.3).
    SetLoopBlend { clip: usize, blend: usize },
    /// Replace one frame's pose outright (the `changePose`
    /// primitive, SPEC-RE §6.4).
    SetFramePose {
        clip: usize,
        frame: usize,
        pose: Pose,
    },
    /// Write one channel of one frame (the editor's slider/drag
    /// primitive, expressed as data).
    PoseFrameJoint {
        clip: usize,
        frame: usize,
        channel: usize,
        value: f64,
    },
    /// Delete the frames in `min(index, anchor)..=max(index, anchor)`.
    DeleteFrames {
        clip: usize,
        index: usize,
        anchor: usize,
    },
    /// Duplicate the frames in the range, inserted after it.
    DuplicateFrames {
        clip: usize,
        index: usize,
        anchor: usize,
    },
    /// Replace the frames in the range by the evenly spaced ramp
    /// between their (wrap-around) neighbours.
    SmoothFrames {
        clip: usize,
        index: usize,
        anchor: usize,
    },
}

impl Command {
    /// The command's stack name (the editor command-stack
    /// standard's inspectable label).
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Command::RenameClip { .. } => "RenameClip",
            Command::DuplicateClip { .. } => "DuplicateClip",
            Command::SetTrim { .. } => "SetTrim",
            Command::SetClipFps { .. } => "SetClipFps",
            Command::SetLoopBlend { .. } => "SetLoopBlend",
            Command::SetFramePose { .. } => "SetFramePose",
            Command::PoseFrameJoint { .. } => "PoseFrameJoint",
            Command::DeleteFrames { .. } => "DeleteFrames",
            Command::DuplicateFrames { .. } => "DuplicateFrames",
            Command::SmoothFrames { .. } => "SmoothFrames",
        }
    }

    /// The bank index the command acts on.
    #[must_use]
    pub fn clip_index(&self) -> usize {
        match self {
            Command::RenameClip { clip, .. }
            | Command::DuplicateClip { clip }
            | Command::SetTrim { clip, .. }
            | Command::SetClipFps { clip, .. }
            | Command::SetLoopBlend { clip, .. }
            | Command::SetFramePose { clip, .. }
            | Command::PoseFrameJoint { clip, .. }
            | Command::DeleteFrames { clip, .. }
            | Command::DuplicateFrames { clip, .. }
            | Command::SmoothFrames { clip, .. } => *clip,
        }
    }
}

/// The planned effect of a validated command on its clip.
enum Plan {
    /// Replace the clip at its index with this image.
    Mutate(Clip),
    /// Insert this image immediately after the clip's index
    /// ([`Command::DuplicateClip`]).
    Insert(Clip),
}

/// One executed stack entry: the affected clip's before/after
/// images. For [`Command::DuplicateClip`] the before image is
/// `None` and the after image is the inserted copy at `clip + 1`.
#[derive(Debug, Clone)]
struct Entry {
    label: String,
    parts: Vec<String>,
    clip: usize,
    before: Option<Clip>,
    after: Clip,
}

/// A private frame-edit session over one clip (SPEC-RE §6.4).
#[derive(Debug, Clone)]
struct Session {
    clip: usize,
    working: Clip,
    parts: Vec<String>,
}

/// The clip-bank editor: clips plus the command stack and at most
/// one open session.
#[derive(Debug, Clone, Default)]
pub struct Editor {
    clips: Vec<Clip>,
    done: Vec<Entry>,
    undone: Vec<Entry>,
    session: Option<Session>,
}

fn refuse(message: impl Into<String>) -> CoreError {
    CoreError::Edit(message.into())
}

impl Editor {
    /// An editor over an existing clip bank.
    #[must_use]
    pub fn new(clips: Vec<Clip>) -> Self {
        Self {
            clips,
            done: Vec::new(),
            undone: Vec::new(),
            session: None,
        }
    }

    /// The bank, as currently committed (an open session's working
    /// copy is NOT visible here until applied).
    #[must_use]
    pub fn clips(&self) -> &[Clip] {
        &self.clips
    }

    /// The bank's canonical document bytes — the byte-identity
    /// yardstick for undo/redo round-trips.
    #[must_use]
    pub fn bank_bytes(&self) -> String {
        let values: Vec<Value> = self.clips.iter().map(clip_value).collect();
        json::write_compact(&Value::Arr(values))
    }

    /// Number of entries on the undo stack.
    #[must_use]
    pub fn stack_depth(&self) -> usize {
        self.done.len()
    }

    /// Number of entries on the redo stack.
    #[must_use]
    pub fn redo_depth(&self) -> usize {
        self.undone.len()
    }

    /// The undo stack's labels, oldest first — the inspectable
    /// history the command-stack standard requires.
    #[must_use]
    pub fn history(&self) -> Vec<String> {
        self.done.iter().map(|e| e.label.clone()).collect()
    }

    /// The undo stack in detail: each entry's label and the
    /// command names it is composed of (a session entry lists its
    /// session commands in order).
    #[must_use]
    pub fn history_detail(&self) -> Vec<(String, Vec<String>)> {
        self.done
            .iter()
            .map(|e| (e.label.clone(), e.parts.clone()))
            .collect()
    }

    /// Whether a frame-edit session is open, and on which clip.
    #[must_use]
    pub fn session_clip(&self) -> Option<usize> {
        self.session.as_ref().map(|s| s.clip)
    }

    fn clip_at(clips: &[Clip], index: usize) -> CoreResult<&Clip> {
        clips.get(index).ok_or_else(|| {
            refuse(format!(
                "no clip at index {index} (bank holds {})",
                clips.len()
            ))
        })
    }

    /// Validate and apply one command to a clip bank, returning
    /// the stack entry that records it. The bank is mutated only
    /// after every refusal has been checked.
    fn apply(clips: &mut Vec<Clip>, command: &Command) -> CoreResult<Entry> {
        let index = command.clip_index();
        let clip = Self::clip_at(clips, index)?.clone();
        let entry = match Self::plan(&clip, command)? {
            Plan::Mutate(after) => {
                clips[index] = after.clone();
                Entry {
                    label: command.name().to_string(),
                    parts: vec![command.name().to_string()],
                    clip: index,
                    before: Some(clip),
                    after,
                }
            }
            Plan::Insert(after) => {
                clips.insert(index + 1, after.clone());
                Entry {
                    label: command.name().to_string(),
                    parts: vec![command.name().to_string()],
                    clip: index,
                    before: None,
                    after,
                }
            }
        };
        Ok(entry)
    }

    /// Validate a command against its clip and compute the
    /// resulting clip image, without touching any bank.
    fn plan(clip: &Clip, command: &Command) -> CoreResult<Plan> {
        let mut after = clip.clone();
        match command {
            Command::RenameClip { name, .. } => {
                if name.trim().is_empty() {
                    return Err(refuse("clip name must not be empty"));
                }
                name.clone_into(&mut after.name);
            }
            Command::DuplicateClip { .. } => return Ok(Plan::Insert(after)),
            Command::SetTrim { start, end, .. } => {
                if *end >= clip.frames.len() {
                    return Err(refuse(format!(
                        "trim end {end} outside the clip's {} frames",
                        clip.frames.len()
                    )));
                }
                if start > end {
                    return Err(refuse(TRIM_REFUSAL));
                }
                let window = *end + 1 - *start;
                if clip.blend > window / 2 {
                    return Err(refuse(TRIM_REFUSAL));
                }
                after.start = *start;
                after.end = *end;
            }
            Command::SetClipFps { fps, .. } => {
                if !fps.is_finite() || !(1.0..=60.0).contains(fps) {
                    return Err(refuse(format!("fps {fps} outside [1, 60]")));
                }
                after.fps = *fps;
            }
            Command::SetLoopBlend { blend, .. } => {
                let window = clip.end + 1 - clip.start;
                if *blend > clip.frames.len() / 2 || *blend > window / 2 {
                    return Err(refuse(TRIM_REFUSAL));
                }
                after.blend = *blend;
            }
            Command::SetFramePose { frame, pose, .. } => {
                let current = Self::frame_at(clip, *frame)?;
                if pose.len() != current.len() {
                    return Err(refuse(format!(
                        "pose has {} channels, clip frames carry {}",
                        pose.len(),
                        current.len()
                    )));
                }
                pose.clone_into(&mut after.frames[*frame]);
            }
            Command::PoseFrameJoint {
                frame,
                channel,
                value,
                ..
            } => {
                let current = Self::frame_at(clip, *frame)?;
                if *channel >= current.len() {
                    return Err(refuse(format!(
                        "no channel {channel} in a {}-channel pose",
                        current.len()
                    )));
                }
                if !value.is_finite() {
                    return Err(refuse("channel value must be finite"));
                }
                after.frames[*frame][*channel] = *value;
            }
            Command::DeleteFrames {
                index: i, anchor, ..
            } => {
                after = Self::range_op(clip, *i, *anchor, Operation::Delete)?;
            }
            Command::DuplicateFrames {
                index: i, anchor, ..
            } => {
                after = Self::range_op(clip, *i, *anchor, Operation::Duplicate)?;
            }
            Command::SmoothFrames {
                index: i, anchor, ..
            } => {
                after = Self::range_op(clip, *i, *anchor, Operation::Smooth)?;
            }
        }
        Ok(Plan::Mutate(after))
    }

    fn frame_at(clip: &Clip, frame: usize) -> CoreResult<&Pose> {
        clip.frames.get(frame).ok_or_else(|| {
            refuse(format!(
                "no frame {frame} in clip of {} frames",
                clip.frames.len()
            ))
        })
    }

    /// The range operations, with the silent guards of
    /// [`edit::change_range`] promoted to named refusals
    /// (SPEC-RE §6.4).
    fn range_op(clip: &Clip, index: usize, anchor: usize, op: Operation) -> CoreResult<Clip> {
        let a = index.min(anchor);
        let b = index.max(anchor);
        let n = b - a + 1;
        let window = clip.end - clip.start + 1;
        if a < clip.start || b > clip.end {
            return Err(refuse(format!(
                "selection {a}..={b} outside the trim window {}..={}",
                clip.start, clip.end
            )));
        }
        match op {
            Operation::Delete if n >= window => {
                return Err(refuse("delete would empty the trim window"));
            }
            Operation::Duplicate if n + clip.frames.len() > edit::MAX_FRAMES => {
                return Err(refuse(format!(
                    "duplication would exceed the {}-frame cap",
                    edit::MAX_FRAMES
                )));
            }
            Operation::Smooth if n + 2 > window => {
                return Err(refuse(
                    "smooth needs at least two frames outside the selection",
                ));
            }
            _ => {}
        }
        let state = Selection {
            clip: clip.clone(),
            index,
            anchor,
        };
        Ok(edit::change_range(&state, op).clip)
    }

    fn push_entry(&mut self, entry: Entry) {
        self.done.push(entry);
        if self.done.len() > HISTORY_CAP {
            self.done.remove(0);
        }
        self.undone.clear();
    }

    /// Execute a bank command and record it on the stack.
    /// Refused while a session is open: sessions accumulate
    /// privately (SPEC-RE §6.4), so bank commands wait for apply
    /// or cancel.
    ///
    /// # Errors
    /// The command's named refusal, or the open-session refusal.
    pub fn execute(&mut self, command: &Command) -> CoreResult<()> {
        if let Some(session) = &self.session {
            return Err(refuse(format!(
                "an edit session is open on clip {}: apply or cancel it first",
                session.clip
            )));
        }
        let entry = Self::apply(&mut self.clips, command)?;
        self.push_entry(entry);
        Ok(())
    }

    /// Undo the newest stack entry, restoring its before image.
    ///
    /// # Errors
    /// `nothing to undo` on an empty stack.
    pub fn undo(&mut self) -> CoreResult<()> {
        let entry = self.done.pop().ok_or_else(|| refuse("nothing to undo"))?;
        match &entry.before {
            Some(before) => self.clips[entry.clip] = before.clone(),
            None => {
                self.clips.remove(entry.clip + 1);
            }
        }
        self.undone.push(entry);
        Ok(())
    }

    /// Redo the most recently undone entry, restoring its after
    /// image.
    ///
    /// # Errors
    /// `nothing to redo` on an empty redo stack.
    pub fn redo(&mut self) -> CoreResult<()> {
        let entry = self.undone.pop().ok_or_else(|| refuse("nothing to redo"))?;
        match &entry.before {
            Some(_) => self.clips[entry.clip] = entry.after.clone(),
            None => self.clips.insert(entry.clip + 1, entry.after.clone()),
        }
        self.done.push(entry);
        Ok(())
    }

    /// Open a frame-edit session on a clip. The session's working
    /// copy has the loop blend baked in ([`edit::editable`]); the
    /// bank's clip is not touched.
    ///
    /// # Errors
    /// A session is already open, or the clip does not exist.
    pub fn open_session(&mut self, clip: usize) -> CoreResult<()> {
        if let Some(session) = &self.session {
            return Err(refuse(format!(
                "an edit session is already open on clip {}",
                session.clip
            )));
        }
        let working = edit::editable(Self::clip_at(&self.clips, clip)?);
        self.session = Some(Session {
            clip,
            working,
            parts: Vec::new(),
        });
        Ok(())
    }

    /// Execute a command against the open session's working copy.
    /// Session commands must target the session's clip, and bank
    /// commands ([`Command::DuplicateClip`]) are refused: a
    /// session edits one clip's frames.
    ///
    /// # Errors
    /// No session is open, the command targets another clip, or
    /// the command's own named refusal.
    pub fn session_execute(&mut self, command: &Command) -> CoreResult<()> {
        let session = self
            .session
            .as_mut()
            .ok_or_else(|| refuse("no edit session is open"))?;
        if command.clip_index() != session.clip {
            return Err(refuse(format!(
                "session commands target the session clip {}",
                session.clip
            )));
        }
        if matches!(command, Command::DuplicateClip { .. }) {
            return Err(refuse(
                "DuplicateClip is a bank command, not a session edit",
            ));
        }
        let mut bank = vec![session.working.clone()];
        // The entry's clip index is the session clip's bank index;
        // rebase it onto the one-clip working bank.
        let rebased = rebase(command, 0);
        Self::apply(&mut bank, &rebased)?;
        // Session commands never insert (DuplicateClip is refused
        // above), so the working bank still holds exactly one clip.
        session.working = bank[0].clone();
        session.parts.push(command.name().to_string());
        Ok(())
    }

    /// Commit the open session as ONE stack entry (labelled
    /// `ApplyEdits`, its parts the session's command names in
    /// order). The bank's clip becomes the working copy, blend
    /// bake included.
    ///
    /// # Errors
    /// No session is open.
    pub fn apply_session(&mut self) -> CoreResult<()> {
        let session = self
            .session
            .take()
            .ok_or_else(|| refuse("no edit session is open"))?;
        let before = self.clips[session.clip].clone();
        self.clips[session.clip] = session.working.clone();
        self.push_entry(Entry {
            label: "ApplyEdits".to_string(),
            parts: session.parts,
            clip: session.clip,
            before: Some(before),
            after: session.working,
        });
        Ok(())
    }

    /// Discard the open session. The bank's clip, keys and blend
    /// are untouched (SPEC-RE §6.4).
    ///
    /// # Errors
    /// No session is open.
    pub fn cancel_session(&mut self) -> CoreResult<()> {
        if self.session.take().is_none() {
            return Err(refuse("no edit session is open"));
        }
        Ok(())
    }
}

/// Re-express a command against a different clip index (the
/// session working bank holds exactly one clip, at index 0).
fn rebase(command: &Command, clip: usize) -> Command {
    let mut out = command.clone();
    match &mut out {
        Command::RenameClip { clip: c, .. }
        | Command::DuplicateClip { clip: c }
        | Command::SetTrim { clip: c, .. }
        | Command::SetClipFps { clip: c, .. }
        | Command::SetLoopBlend { clip: c, .. }
        | Command::SetFramePose { clip: c, .. }
        | Command::PoseFrameJoint { clip: c, .. }
        | Command::DeleteFrames { clip: c, .. }
        | Command::DuplicateFrames { clip: c, .. }
        | Command::SmoothFrames { clip: c, .. } => *c = clip,
    }
    out
}

/// The onion-skin ghosts for one playhead position: frame index
/// and draw alpha for each ghost, `None` where the window yields
/// no ghost on that side.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OnionGhosts {
    /// The previous frame's ghost, if any.
    pub previous: Option<(usize, f64)>,
    /// The next frame's ghost, if any.
    pub next: Option<(usize, f64)>,
}

/// The onion-skin ghosts for a playhead position (SPEC-RE §6.5):
/// the previous frame (wrapping to `end` at `start`) at
/// [`ONION_PREVIOUS_ALPHA`], and — only when the window holds more
/// than two frames — the next frame (wrapping to `start` at
/// `end`) at [`ONION_NEXT_ALPHA`]. A window of one frame, or a
/// playhead outside the window, yields no ghosts. Display-only:
/// nothing here writes into the clip.
#[must_use]
pub fn onion_skin(clip: &Clip, index: usize) -> OnionGhosts {
    let none = OnionGhosts {
        previous: None,
        next: None,
    };
    if clip.start > clip.end || index < clip.start || index > clip.end {
        return none;
    }
    let window = clip.end - clip.start + 1;
    if window <= 1 {
        return none;
    }
    let previous = if index == clip.start {
        clip.end
    } else {
        index - 1
    };
    let next = if window > 2 {
        Some((
            if index == clip.end {
                clip.start
            } else {
                index + 1
            },
            ONION_NEXT_ALPHA,
        ))
    } else {
        None
    };
    OnionGhosts {
        previous: Some((previous, ONION_PREVIOUS_ALPHA)),
        next,
    }
}

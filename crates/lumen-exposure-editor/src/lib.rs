//! The exposure-sheet editor core: a motion-clip document
//! under edit, and the command stack every mutation flows
//! through.
//!
//! Built to the estate editor command-stack standard
//! (2026-11-30): all mutations flow through named commands;
//! no direct-mutation path exists. A command is data —
//! targets, before-values, after-values — never a closure, so
//! the stack is inspectable and serialisable. Widgets render
//! state and issue commands; they hold no write path of their
//! own. A command whose result would break the exposure
//! census is refused and the document is left untouched: the
//! census is the editor's invariant, checked on every
//! execute, undo, and redo.
//!
//! The document is a `torogao-motion-clip/2` document — the
//! same format `lumen-engine` validates and freezes. Editing
//! thaws: the first executed command drops the freeze block,
//! and an explicit freeze re-freezes through the engine's own
//! freeze path. There is no second format.

#![forbid(unsafe_code)]

use std::fmt;

use lumen_exposure::{ExposureCell, ExposureTrack};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A typed refusal from the editor layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorError {
    message: String,
}

impl EditorError {
    fn new(message: impl Into<String>) -> EditorError {
        EditorError {
            message: message.into(),
        }
    }

    /// The human-readable explanation.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for EditorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for EditorError {}

impl From<lumen_engine::clip::ClipError> for EditorError {
    fn from(error: lumen_engine::clip::ClipError) -> Self {
        EditorError::new(error.to_string())
    }
}

impl From<lumen_exposure::ExposureError> for EditorError {
    fn from(error: lumen_exposure::ExposureError) -> Self {
        EditorError::new(error.to_string())
    }
}

impl From<serde_json::Error> for EditorError {
    fn from(error: serde_json::Error) -> Self {
        EditorError::new(format!("document is not JSON: {error}"))
    }
}

/// The result type every editor operation returns.
pub type EditorResult<T> = Result<T, EditorError>;

/// A clip document under edit: the parsed document, its
/// exposure tracks as the working model, and the clip range
/// the census holds the tracks to. The document's other
/// sections ride along untouched.
#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    document: Value,
    tracks: Vec<ExposureTrack>,
    range_start: i64,
    range_end: i64,
}

impl Sheet {
    /// Opens a clip document (working or frozen) for editing.
    /// The document must pass the engine's full validation;
    /// its exposure section must pass the census.
    pub fn open(bytes: &[u8]) -> EditorResult<Sheet> {
        let report = lumen_engine::clip::validate_clip(bytes)?;
        let document: Value = serde_json::from_slice(bytes)?;
        let tracks =
            lumen_exposure::tracks_from_document(&document, report.range_start, report.range_end)?;
        Ok(Sheet {
            document,
            tracks,
            range_start: report.range_start,
            range_end: report.range_end,
        })
    }

    /// The clip's name.
    pub fn name(&self) -> &str {
        self.document
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
    }

    /// The clip range the tracks tile.
    pub fn range(&self) -> (i64, i64) {
        (self.range_start, self.range_end)
    }

    /// The exposure tracks under edit, in document order.
    pub fn tracks(&self) -> &[ExposureTrack] {
        &self.tracks
    }

    /// Whether the document still carries its freeze block
    /// (no command has executed since it was opened).
    pub fn is_frozen(&self) -> bool {
        self.document.get("freeze").is_some()
    }

    /// The working document's canonical bytes: the exposure
    /// tracks written back, the freeze block absent (an edited
    /// document is a working document until re-frozen).
    pub fn to_bytes(&self) -> String {
        lumen_engine::canonical::to_canonical_json(&self.working_document())
    }

    /// Freezes the edited document through the engine's freeze
    /// path and returns the frozen canonical bytes. The sheet
    /// itself stays a working document.
    pub fn freeze_bytes(&self, compiler: &str, band: &str) -> EditorResult<String> {
        let frozen = lumen_engine::clip::freeze_document(&self.working_document(), compiler, band)?;
        Ok(lumen_engine::canonical::to_canonical_json(&frozen))
    }

    fn working_document(&self) -> Value {
        let mut document = self.document.clone();
        let object = document
            .as_object_mut()
            .expect("a validated document is an object");
        object.remove("freeze");
        if self.tracks.is_empty() {
            object.remove("exposure");
        } else {
            object.insert(
                "exposure".to_string(),
                lumen_exposure::tracks_to_value(&self.tracks),
            );
        }
        document
    }

    /// Drops the freeze block: an edited document is a
    /// working document until it is re-frozen. Called by the
    /// command stack on every successful execute/undo/redo.
    fn thaw(&mut self) {
        if let Some(object) = self.document.as_object_mut() {
            object.remove("freeze");
        }
    }

    fn track_mut(&mut self, column: &str) -> EditorResult<&mut ExposureTrack> {
        self.tracks
            .iter_mut()
            .find(|track| track.column == column)
            .ok_or_else(|| EditorError::new(format!("no exposure column {column:?}")))
    }

    fn cell_mut(&mut self, column: &str, index: usize) -> EditorResult<&mut ExposureCell> {
        let track = self.track_mut(column)?;
        let count = track.cells.len();
        track.cells.get_mut(index).ok_or_else(|| {
            EditorError::new(format!(
                "column {column:?} has no cell {index} ({count} cells)"
            ))
        })
    }
}

/// One named edit, carried as data: the target, the
/// before-values undo restores, and the after-values execute
/// and redo apply. Composite groups several commands into one
/// stack entry — one user-level act, one undo step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Command {
    /// Replace one cell wholesale (asset and/or span and/or
    /// mark).
    AssignCell {
        /// Column the cell lives in.
        column: String,
        /// Cell index within the column.
        index: usize,
        /// The cell before the edit.
        before: ExposureCell,
        /// The cell after the edit.
        after: ExposureCell,
    },
    /// Move the boundary between a cell and its successor:
    /// this cell's end and the next cell's start move together,
    /// so the tiling is preserved by construction.
    ExtendHold {
        /// Column the boundary lives in.
        column: String,
        /// Index of the cell whose end moves (its successor's
        /// start moves with it).
        index: usize,
        /// The two cells before the edit.
        before: (ExposureCell, ExposureCell),
        /// The two cells after the edit.
        after: (ExposureCell, ExposureCell),
    },
    /// Set or clear one cell's mark.
    SetMark {
        /// Column the cell lives in.
        column: String,
        /// Cell index within the column.
        index: usize,
        /// The mark before the edit.
        before: Option<String>,
        /// The mark after the edit.
        after: Option<String>,
    },
    /// A group of commands executed as one stack entry.
    Composite {
        /// The group's display name.
        label: String,
        /// The grouped commands, in execution order.
        commands: Vec<Command>,
    },
}

impl Command {
    /// The command's stable display name — its identity in the
    /// stack viewer, briefs, and session logs.
    pub fn name(&self) -> String {
        match self {
            Command::AssignCell { .. } => "assign-cell".to_string(),
            Command::ExtendHold { .. } => "extend-hold".to_string(),
            Command::SetMark { .. } => "set-mark".to_string(),
            Command::Composite { label, .. } => label.clone(),
        }
    }

    fn apply(&self, sheet: &mut Sheet, forward: bool) -> EditorResult<()> {
        match self {
            Command::AssignCell {
                column,
                index,
                before,
                after,
            } => {
                let cell = sheet.cell_mut(column, *index)?;
                *cell = if forward {
                    after.clone()
                } else {
                    before.clone()
                };
                Ok(())
            }
            Command::ExtendHold {
                column,
                index,
                before,
                after,
            } => {
                let (first, second) = if forward { after } else { before };
                let track = sheet.track_mut(column)?;
                if *index + 1 >= track.cells.len() {
                    return Err(EditorError::new(format!(
                        "column {column:?} cell {index} has no successor to bound a hold"
                    )));
                }
                track.cells[*index] = first.clone();
                track.cells[*index + 1] = second.clone();
                Ok(())
            }
            Command::SetMark {
                column,
                index,
                before,
                after,
            } => {
                let cell = sheet.cell_mut(column, *index)?;
                cell.mark = if forward {
                    after.clone()
                } else {
                    before.clone()
                };
                Ok(())
            }
            Command::Composite { commands, .. } => {
                // Undo replays the group in reverse order; each
                // member restores its own before-values exactly.
                if forward {
                    for command in commands {
                        command.apply(sheet, true)?;
                    }
                } else {
                    for command in commands.iter().rev() {
                        command.apply(sheet, false)?;
                    }
                }
                Ok(())
            }
        }
    }
}

/// The command stack: the session's edit history as an
/// artefact. Entries below the cursor are in effect; entries
/// at or above it are undone and redoable. Executing a new
/// command truncates the redo tail.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommandStack {
    entries: Vec<Command>,
    cursor: usize,
}

impl CommandStack {
    /// An empty stack.
    pub fn new() -> CommandStack {
        CommandStack::default()
    }

    /// Executes a command against the sheet. The result must
    /// pass the exposure census; a command that would break
    /// the tiling is refused and the sheet is left exactly as
    /// it was.
    pub fn execute(&mut self, sheet: &mut Sheet, command: Command) -> EditorResult<()> {
        command.apply(sheet, true)?;
        if let Err(error) =
            lumen_exposure::census(sheet.tracks(), sheet.range_start, sheet.range_end)
        {
            // Refused: restore the exact pre-execute state.
            let _ = command.apply(sheet, false);
            return Err(error.into());
        }
        self.entries.truncate(self.cursor);
        self.entries.push(command);
        self.cursor += 1;
        sheet.thaw();
        Ok(())
    }

    /// Undoes the most recent in-effect command, restoring the
    /// exact document state that preceded it.
    pub fn undo(&mut self, sheet: &mut Sheet) -> EditorResult<()> {
        if self.cursor == 0 {
            return Err(EditorError::new("nothing to undo"));
        }
        let command = self.entries[self.cursor - 1].clone();
        command.apply(sheet, false)?;
        self.cursor -= 1;
        sheet.thaw();
        Ok(())
    }

    /// Re-applies the most recently undone command.
    pub fn redo(&mut self, sheet: &mut Sheet) -> EditorResult<()> {
        if self.cursor >= self.entries.len() {
            return Err(EditorError::new("nothing to redo"));
        }
        let command = self.entries[self.cursor].clone();
        command.apply(sheet, true)?;
        self.cursor += 1;
        sheet.thaw();
        Ok(())
    }

    /// The stack as the viewer shows it: every entry's name,
    /// in order, with whether it is currently in effect.
    pub fn view(&self) -> Vec<(String, bool)> {
        self.entries
            .iter()
            .enumerate()
            .map(|(index, command)| (command.name(), index < self.cursor))
            .collect()
    }

    /// How many commands are on the stack.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the stack is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// The editor: a sheet plus its command stack. Every edit the
/// surface offers is a method here that builds the command
/// (reading the before-values off the sheet) and executes it
/// through the stack — the one path edits take.
#[derive(Debug, Clone, PartialEq)]
pub struct Editor {
    sheet: Sheet,
    stack: CommandStack,
}

impl Editor {
    /// Opens a clip document in a fresh editor.
    pub fn open(bytes: &[u8]) -> EditorResult<Editor> {
        Ok(Editor {
            sheet: Sheet::open(bytes)?,
            stack: CommandStack::new(),
        })
    }

    /// The sheet under edit.
    pub fn sheet(&self) -> &Sheet {
        &self.sheet
    }

    /// The command stack (the history artefact).
    pub fn stack(&self) -> &CommandStack {
        &self.stack
    }

    /// Assigns a different asset to one cell (span and mark
    /// unchanged).
    pub fn assign_cell(&mut self, column: &str, index: usize, asset: &str) -> EditorResult<()> {
        let before = self.cell(column, index)?.clone();
        let mut after = before.clone();
        after.asset = asset.to_string();
        self.stack.execute(
            &mut self.sheet,
            Command::AssignCell {
                column: column.to_string(),
                index,
                before,
                after,
            },
        )
    }

    /// Moves the boundary between a cell and its successor to
    /// `new_end`: the cell's hold extends (or shrinks) and the
    /// successor's start follows. The last cell's hold is
    /// bounded by the clip range and cannot be extended here.
    pub fn extend_hold(&mut self, column: &str, index: usize, new_end: i64) -> EditorResult<()> {
        let track = self
            .sheet
            .tracks()
            .iter()
            .find(|track| track.column == column)
            .ok_or_else(|| EditorError::new(format!("no exposure column {column:?}")))?;
        if index + 1 >= track.cells.len() {
            return Err(EditorError::new(format!(
                "column {column:?} cell {index} is the last cell; its hold is \
                 bounded by the clip range"
            )));
        }
        let before = (track.cells[index].clone(), track.cells[index + 1].clone());
        let mut after = before.clone();
        after.0.end = new_end;
        after.1.start = new_end + 1;
        self.stack.execute(
            &mut self.sheet,
            Command::ExtendHold {
                column: column.to_string(),
                index,
                before,
                after,
            },
        )
    }

    /// Sets or clears one cell's mark.
    pub fn set_mark(
        &mut self,
        column: &str,
        index: usize,
        mark: Option<String>,
    ) -> EditorResult<()> {
        let before = self.cell(column, index)?.mark.clone();
        self.stack.execute(
            &mut self.sheet,
            Command::SetMark {
                column: column.to_string(),
                index,
                before,
                after: mark,
            },
        )
    }

    /// Executes a caller-built command (including composites)
    /// through the stack — the same public path the editor's
    /// own edits and any automation take.
    pub fn execute(&mut self, command: Command) -> EditorResult<()> {
        self.stack.execute(&mut self.sheet, command)
    }

    /// Undoes the last command.
    pub fn undo(&mut self) -> EditorResult<()> {
        self.stack.undo(&mut self.sheet)
    }

    /// Redoes the last undone command.
    pub fn redo(&mut self) -> EditorResult<()> {
        self.stack.redo(&mut self.sheet)
    }

    fn cell(&self, column: &str, index: usize) -> EditorResult<&ExposureCell> {
        let track = self
            .sheet
            .tracks()
            .iter()
            .find(|track| track.column == column)
            .ok_or_else(|| EditorError::new(format!("no exposure column {column:?}")))?;
        track.cells.get(index).ok_or_else(|| {
            EditorError::new(format!(
                "column {column:?} has no cell {index} ({} cells)",
                track.cells.len()
            ))
        })
    }
}

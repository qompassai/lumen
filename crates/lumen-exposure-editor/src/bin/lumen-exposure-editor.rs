//! The exposure-sheet editor binary: a Slint surface over
//! the editor core (`lumen_exposure_editor`). The surface
//! renders the sheet and the command stack, and turns
//! gestures into commands executed through the stack — it
//! mutates nothing itself.
//!
//! Usage: `lumen-exposure-editor <clip.json>` — opens the
//! clip document; Save writes the working document back to
//! the same path; Freeze writes the frozen document beside
//! it as `<clip>.frozen.json`.
//!
//! The binary's hand-written code contains no unsafe blocks;
//! the Slint-generated code carries its own allowances (see
//! the crate manifest for why this crate sets no crate-level
//! forbid).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use lumen_exposure_editor::Editor;
use slint::{ModelRc, SharedString, VecModel};

slint::include_modules!();

/// Frames-to-pixels scale for the grid: at least 2 px per
/// frame, at most the width the window offers.
fn px_per_frame(range: (i64, i64)) -> f32 {
    let frames = (range.1 - range.0 + 1).max(1) as f32;
    (880.0 / frames).max(2.0)
}

struct Surface {
    editor: Editor,
    path: PathBuf,
    selection: Option<(usize, usize)>,
    status: String,
}

impl Surface {
    fn refresh(&self, ui: &ExposureEditor) {
        let sheet = self.editor.sheet();
        let (start, end) = sheet.range();
        let scale = px_per_frame((start, end));
        let tracks: Vec<TrackView> = sheet
            .tracks()
            .iter()
            .enumerate()
            .map(|(track_index, track)| {
                let cells: Vec<CellView> = track
                    .cells
                    .iter()
                    .enumerate()
                    .map(|(cell_index, cell)| CellView {
                        asset: SharedString::from(cell.asset.as_str()),
                        mark: SharedString::from(cell.mark.as_deref().unwrap_or_default()),
                        span: SharedString::from(format!("{}..={}", cell.start, cell.end).as_str()),
                        x: (cell.start - start) as f32 * scale,
                        width: (((cell.end - cell.start + 1) as f32 * scale) - 1.0).max(6.0),
                        selected: self.selection == Some((track_index, cell_index)),
                    })
                    .collect();
                TrackView {
                    column: SharedString::from(track.column.as_str()),
                    cells: ModelRc::new(VecModel::from(cells)),
                }
            })
            .collect();
        ui.set_tracks(ModelRc::new(VecModel::from(tracks)));
        let names: Vec<SharedString> = self
            .editor
            .stack()
            .view()
            .iter()
            .map(|(name, in_effect)| {
                // Undone entries stay visible, marked as the
                // redoable tail they are.
                if *in_effect {
                    SharedString::from(name.as_str())
                } else {
                    SharedString::from(format!("{name} (undone)").as_str())
                }
            })
            .collect();
        ui.set_stack_names(ModelRc::new(VecModel::from(names)));
        ui.set_clip_label(SharedString::from(
            format!(
                "{} — frames {}..={}{}",
                sheet.name(),
                start,
                end,
                if sheet.is_frozen() { " (frozen)" } else { "" }
            )
            .as_str(),
        ));
        ui.set_status(SharedString::from(self.status.as_str()));
    }

    fn selected_cell(&self) -> Result<(String, usize, i64), String> {
        let (track_index, cell_index) = self
            .selection
            .ok_or_else(|| "select a cell first".to_string())?;
        let track = &self.editor.sheet().tracks()[track_index];
        let cell = &track.cells[cell_index];
        Ok((track.column.clone(), cell_index, cell.end))
    }

    fn act(&mut self, ui: &ExposureEditor, result: Result<(), lumen_exposure_editor::EditorError>) {
        self.status = match result {
            Ok(()) => String::new(),
            Err(error) => error.message().to_string(),
        };
        self.refresh(ui);
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: lumen-exposure-editor <clip.json>")?;
    let bytes = std::fs::read(&path)?;
    let surface = Rc::new(RefCell::new(Surface {
        editor: Editor::open(&bytes)?,
        path,
        selection: None,
        status: String::new(),
    }));

    let ui = ExposureEditor::new()?;
    surface.borrow().refresh(&ui);

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_select_cell(move |track, cell| {
        let mut surface = s.borrow_mut();
        surface.selection = Some((track as usize, cell as usize));
        if let Some(ui) = weak.upgrade() {
            surface.refresh(&ui);
        }
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_apply_assign(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let asset = ui.get_asset_input().to_string();
        let result = match surface.selected_cell() {
            Ok((column, index, _)) => surface.editor.assign_cell(&column, index, &asset),
            Err(message) => {
                surface.status = message;
                surface.refresh(&ui);
                return;
            }
        };
        surface.act(&ui, result);
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_apply_mark(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let mark = ui.get_mark_input().to_string();
        let mark = if mark.is_empty() { None } else { Some(mark) };
        let result = match surface.selected_cell() {
            Ok((column, index, _)) => surface.editor.set_mark(&column, index, mark),
            Err(message) => {
                surface.status = message;
                surface.refresh(&ui);
                return;
            }
        };
        surface.act(&ui, result);
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_hold_plus(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let result = match surface.selected_cell() {
            Ok((column, index, end)) => surface.editor.extend_hold(&column, index, end + 1),
            Err(message) => {
                surface.status = message;
                surface.refresh(&ui);
                return;
            }
        };
        surface.act(&ui, result);
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_hold_minus(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let result = match surface.selected_cell() {
            Ok((column, index, end)) => surface.editor.extend_hold(&column, index, end - 1),
            Err(message) => {
                surface.status = message;
                surface.refresh(&ui);
                return;
            }
        };
        surface.act(&ui, result);
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_undo(move || {
        let mut surface = s.borrow_mut();
        let result = surface.editor.undo();
        if let Some(ui) = weak.upgrade() {
            surface.act(&ui, result);
        }
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_redo(move || {
        let mut surface = s.borrow_mut();
        let result = surface.editor.redo();
        if let Some(ui) = weak.upgrade() {
            surface.act(&ui, result);
        }
    });

    let s = surface.clone();
    ui.on_save(move || {
        let mut surface = s.borrow_mut();
        let bytes = surface.editor.sheet().to_bytes();
        surface.status = match std::fs::write(&surface.path, format!("{bytes}\n")) {
            Ok(()) => "saved".to_string(),
            Err(error) => format!("save failed: {error}"),
        };
    });

    let s = surface.clone();
    ui.on_freeze(move || {
        let mut surface = s.borrow_mut();
        let frozen_path = surface.path.with_extension("frozen.json");
        surface.status = match surface
            .editor
            .sheet()
            .freeze_bytes("lumen-exposure-editor 0.1.0", "tier2-1e-6")
        {
            Ok(bytes) => match std::fs::write(&frozen_path, format!("{bytes}\n")) {
                Ok(()) => format!("frozen to {}", frozen_path.display()),
                Err(error) => format!("freeze write failed: {error}"),
            },
            Err(error) => format!("freeze refused: {}", error.message()),
        };
    });

    ui.run()?;
    Ok(())
}

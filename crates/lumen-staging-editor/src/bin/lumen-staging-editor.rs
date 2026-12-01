//! The multiplane staging editor binary: a Slint surface
//! over the editor core (`lumen_staging_editor`). The
//! surface renders the scene and the command stack, and
//! turns gestures into commands executed through the stack
//! — it mutates nothing itself.
//!
//! Usage: `lumen-staging-editor <scene.json>` — opens the
//! multiplane scene document; Save writes the working
//! document back to the same path; Freeze writes the
//! frozen document beside it as `<scene>.frozen.json`.
//!
//! The binary's hand-written code contains no unsafe
//! blocks; the Slint-generated code carries its own
//! allowances (see the crate manifest for why this crate
//! sets no crate-level forbid).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use lumen_engine::multiplane::{CameraKey, LayerKey};
use lumen_staging_editor::{Editor, EditorError};
use slint::{ModelRc, SharedString, VecModel};

slint::include_modules!();

struct Surface {
    editor: Editor,
    path: PathBuf,
    selection: Option<usize>,
    status: String,
}

fn fmt(value: f64) -> String {
    format!("{value}")
}

fn fmt2(point: [f64; 2]) -> String {
    format!("[{}, {}]", fmt(point[0]), fmt(point[1]))
}

impl Surface {
    fn refresh(&self, ui: &StagingEditor) {
        let scene = self.editor.stage().scene();
        let layers: Vec<LayerView> = scene
            .layers
            .iter()
            .enumerate()
            .map(|(index, layer)| LayerView {
                name: SharedString::from(layer.name.as_str()),
                detail: SharedString::from(
                    format!(
                        "{} · pegbar {} · parallax {} · {} keys",
                        layer.asset,
                        layer.pegbar,
                        fmt(layer.parallax),
                        layer.keys.len()
                    )
                    .as_str(),
                ),
                selected: self.selection == Some(index),
            })
            .collect();
        ui.set_layers(ModelRc::new(VecModel::from(layers)));

        let key_rows: Vec<SharedString> = self
            .selected_layer()
            .map(|layer| {
                layer
                    .keys
                    .iter()
                    .map(|key| {
                        SharedString::from(
                            format!(
                                "f{} pos {} rot {}° scale {} shear {} {}",
                                key.frame,
                                fmt2(key.position),
                                fmt(key.rotation_deg),
                                fmt2(key.scale),
                                fmt2(key.shear),
                                key.interp
                            )
                            .as_str(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        ui.set_key_rows(ModelRc::new(VecModel::from(key_rows)));

        let camera = &scene.camera;
        let mut camera_rows = vec![SharedString::from(
            format!(
                "field {}×{} mm · {} dpi · raster {}×{} px",
                fmt(camera.field_width_mm),
                fmt(camera.field_height_mm),
                fmt(camera.dpi),
                camera.width_px(),
                camera.height_px()
            )
            .as_str(),
        )];
        for key in &camera.keys {
            camera_rows.push(SharedString::from(
                format!(
                    "f{} centre {} zoom {} rot {}° {}",
                    key.frame,
                    fmt2(key.centre),
                    fmt(key.zoom),
                    fmt(key.rotation_deg),
                    key.interp
                )
                .as_str(),
            ));
        }
        ui.set_camera_rows(ModelRc::new(VecModel::from(camera_rows)));

        let pegbar_rows: Vec<SharedString> = scene
            .pegbars
            .iter()
            .map(|pegbar| {
                let anchors: Vec<String> = pegbar
                    .anchors
                    .iter()
                    .map(|anchor| format!("{} {}", anchor.name, fmt2(anchor.point)))
                    .collect();
                SharedString::from(
                    format!(
                        "{} origin {} · anchors: {}",
                        pegbar.name,
                        fmt2(pegbar.origin),
                        anchors.join(", ")
                    )
                    .as_str(),
                )
            })
            .collect();
        ui.set_pegbar_rows(ModelRc::new(VecModel::from(pegbar_rows)));

        ui.set_sheet_lines(ModelRc::new(VecModel::from(
            self.editor
                .stage()
                .staging_sheet()
                .lines()
                .map(SharedString::from)
                .collect::<Vec<_>>(),
        )));

        let names: Vec<SharedString> = self
            .editor
            .stack_view()
            .iter()
            .map(|entry| {
                // Undone entries stay visible, marked as the
                // redoable tail they are.
                if entry.applied {
                    SharedString::from(entry.name.as_str())
                } else {
                    SharedString::from(format!("{} (undone)", entry.name).as_str())
                }
            })
            .collect();
        ui.set_stack_names(ModelRc::new(VecModel::from(names)));
        ui.set_scene_label(SharedString::from(
            format!(
                "{} — frames {}..={} at {}/{} fps · {}×{} px{}",
                scene.name,
                scene.range_start,
                scene.range_end,
                scene.rate_num,
                scene.rate_den,
                camera.width_px(),
                camera.height_px(),
                if self.editor.stage().is_frozen() {
                    " (frozen)"
                } else {
                    ""
                }
            )
            .as_str(),
        ));
        ui.set_status(SharedString::from(self.status.as_str()));
    }

    fn selected_layer(&self) -> Option<&lumen_engine::multiplane::Layer> {
        let index = self.selection?;
        self.editor.stage().scene().layers.get(index)
    }

    fn selected_layer_name(&self) -> Result<String, String> {
        self.selected_layer()
            .map(|layer| layer.name.clone())
            .ok_or_else(|| "select a layer first".to_string())
    }

    fn act(&mut self, ui: &StagingEditor, result: Result<(), EditorError>) {
        self.status = match result {
            Ok(()) => String::new(),
            Err(error) => error.message().to_string(),
        };
        self.refresh(ui);
    }

    fn act_bool(&mut self, ui: &StagingEditor, result: Result<bool, EditorError>) {
        self.act(ui, result.map(|_| ()))
    }
}

fn parse_f64(text: &str, field: &str) -> Result<f64, String> {
    text.trim()
        .parse::<f64>()
        .map_err(|_| format!("{field} is not a number: {text:?}"))
}

fn parse_i64(text: &str, field: &str) -> Result<i64, String> {
    text.trim()
        .parse::<i64>()
        .map_err(|_| format!("{field} is not an integer: {text:?}"))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("usage: lumen-staging-editor <scene.json>")?;
    let bytes = std::fs::read(&path)?;
    let surface = Rc::new(RefCell::new(Surface {
        editor: Editor::open(&bytes)?,
        path,
        selection: None,
        status: String::new(),
    }));

    let ui = StagingEditor::new()?;
    surface.borrow().refresh(&ui);

    // The wiring is written out longhand, one closure per
    // callback, exactly as the sibling editors write it.
    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_select_layer(move |index| {
        let mut surface = s.borrow_mut();
        surface.selection = Some(index as usize);
        if let Some(ui) = weak.upgrade() {
            surface.refresh(&ui);
        }
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_apply_scene_name(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let name = ui.get_scene_name_input().to_string();
        let result = surface.editor.set_name(&name);
        surface.act(&ui, result);
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_apply_range(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let parsed = parse_i64(&ui.get_range_start_input(), "range start").and_then(|start| {
            parse_i64(&ui.get_range_end_input(), "range end").map(|end| (start, end))
        });
        let result = match parsed {
            Ok((start, end)) => surface.editor.set_range(start, end),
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
    ui.on_apply_camera_field(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let parsed = parse_f64(&ui.get_field_width_input(), "field width")
            .and_then(|w| parse_f64(&ui.get_field_height_input(), "field height").map(|h| (w, h)));
        let result = match parsed {
            Ok((width, height)) => surface.editor.set_camera_field(width, height),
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
    ui.on_apply_camera_dpi(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let result = match parse_f64(&ui.get_dpi_input(), "dpi") {
            Ok(dpi) => surface.editor.set_camera_dpi(dpi),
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
    ui.on_add_layer(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let name = ui.get_layer_name_input().to_string();
        let asset = ui.get_layer_asset_input().to_string();
        let pegbar = ui.get_layer_pegbar_input().to_string();
        let start = surface.editor.stage().scene().range_start;
        let result = match parse_f64(&ui.get_layer_parallax_input(), "parallax") {
            Ok(parallax) => surface.editor.add_layer(
                &name,
                &asset,
                &pegbar,
                [0.0, 0.0],
                parallax,
                &[LayerKey {
                    frame: start,
                    position: [0.0, 0.0],
                    rotation_deg: 0.0,
                    scale: [1.0, 1.0],
                    shear: [0.0, 0.0],
                    interp: "step".to_string(),
                }],
            ),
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
    ui.on_remove_layer(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let result = match surface.selected_layer_name() {
            Ok(name) => {
                let result = surface.editor.remove_layer(&name);
                surface.selection = None;
                result
            }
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
    ui.on_rename_layer(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let new_name = ui.get_layer_name_input().to_string();
        let result = match surface.selected_layer_name() {
            Ok(name) => surface.editor.rename_layer(&name, &new_name),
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
    ui.on_apply_layer_asset(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let asset = ui.get_layer_asset_input().to_string();
        let result = match surface.selected_layer_name() {
            Ok(name) => surface.editor.set_layer_asset(&name, &asset),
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
    ui.on_apply_layer_pegbar(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let pegbar = ui.get_layer_pegbar_input().to_string();
        let result = match surface.selected_layer_name() {
            Ok(name) => surface.editor.set_layer_pegbar(&name, &pegbar),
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
    ui.on_apply_layer_parallax(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let name = surface.selected_layer_name();
        let parsed = parse_f64(&ui.get_layer_parallax_input(), "parallax");
        let result = match (name, parsed) {
            (Ok(name), Ok(parallax)) => surface.editor.set_layer_parallax(&name, parallax),
            (Err(message), _) | (_, Err(message)) => {
                surface.status = message;
                surface.refresh(&ui);
                return;
            }
        };
        surface.act(&ui, result);
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_apply_layer_offset(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let name = surface.selected_layer_name();
        let parsed = parse_f64(&ui.get_offset_x_input(), "offset x")
            .and_then(|x| parse_f64(&ui.get_offset_y_input(), "offset y").map(|y| [x, y]));
        let result = match (name, parsed) {
            (Ok(name), Ok(offset)) => surface.editor.set_layer_peg_offset(&name, offset),
            (Err(message), _) | (_, Err(message)) => {
                surface.status = message;
                surface.refresh(&ui);
                return;
            }
        };
        surface.act(&ui, result);
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_move_layer_up(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let result = match surface.selected_layer_name() {
            Ok(name) => {
                let index = surface.selection.unwrap_or(0);
                let result = surface.editor.move_layer(&name, index + 1);
                if result.is_ok() {
                    surface.selection = Some(index + 1);
                }
                result
            }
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
    ui.on_move_layer_down(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let result = match surface.selected_layer_name() {
            Ok(name) => {
                let index = surface.selection.unwrap_or(0);
                if index == 0 {
                    surface.status = "the back layer cannot move further back".to_string();
                    surface.refresh(&ui);
                    return;
                }
                let result = surface.editor.move_layer(&name, index - 1);
                if result.is_ok() {
                    surface.selection = Some(index - 1);
                }
                result
            }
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
    ui.on_add_layer_key(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let name = surface.selected_layer_name();
        let parsed = key_inputs(&ui);
        let result = match (name, parsed) {
            (Ok(name), Ok(key)) => surface.editor.add_layer_key(&name, key),
            (Err(message), _) | (_, Err(message)) => {
                surface.status = message;
                surface.refresh(&ui);
                return;
            }
        };
        surface.act(&ui, result);
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_set_layer_key(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let name = surface.selected_layer_name();
        let parsed = key_inputs(&ui);
        let result = match (name, parsed) {
            (Ok(name), Ok(key)) => {
                let frame = key.frame;
                surface.editor.set_layer_key(&name, frame, key)
            }
            (Err(message), _) | (_, Err(message)) => {
                surface.status = message;
                surface.refresh(&ui);
                return;
            }
        };
        surface.act(&ui, result);
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_remove_layer_key(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let name = surface.selected_layer_name();
        let parsed = parse_i64(&ui.get_key_frame_input(), "key frame");
        let result = match (name, parsed) {
            (Ok(name), Ok(frame)) => surface.editor.remove_layer_key(&name, frame),
            (Err(message), _) | (_, Err(message)) => {
                surface.status = message;
                surface.refresh(&ui);
                return;
            }
        };
        surface.act(&ui, result);
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_add_camera_key(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let parsed = parse_i64(&ui.get_key_frame_input(), "key frame").and_then(|frame| {
            parse_f64(&ui.get_key_x_input(), "centre x").and_then(|x| {
                parse_f64(&ui.get_key_y_input(), "centre y").and_then(|y| {
                    parse_f64(&ui.get_key_rotation_input(), "rotation").map(|rotation| CameraKey {
                        frame,
                        centre: [x, y],
                        zoom: 1.0,
                        rotation_deg: rotation,
                        interp: "linear".to_string(),
                    })
                })
            })
        });
        let result = match parsed {
            Ok(key) => surface.editor.add_camera_key(key),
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
    ui.on_remove_camera_key(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let result = match parse_i64(&ui.get_key_frame_input(), "key frame") {
            Ok(frame) => surface.editor.remove_camera_key(frame),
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
    ui.on_add_pegbar(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let name = ui.get_pegbar_name_input().to_string();
        let parsed = parse_f64(&ui.get_pegbar_x_input(), "origin x")
            .and_then(|x| parse_f64(&ui.get_pegbar_y_input(), "origin y").map(|y| [x, y]));
        let result = match parsed {
            Ok(origin) => surface.editor.add_pegbar(&name, origin, &[]),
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
    ui.on_apply_pegbar_origin(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let name = ui.get_pegbar_name_input().to_string();
        let parsed = parse_f64(&ui.get_pegbar_x_input(), "origin x")
            .and_then(|x| parse_f64(&ui.get_pegbar_y_input(), "origin y").map(|y| [x, y]));
        let result = match parsed {
            Ok(origin) => surface.editor.set_pegbar_origin(&name, origin),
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
    ui.on_add_anchor(move || {
        let mut surface = s.borrow_mut();
        let Some(ui) = weak.upgrade() else { return };
        let pegbar = ui.get_pegbar_name_input().to_string();
        let anchor = ui.get_anchor_name_input().to_string();
        let parsed = parse_f64(&ui.get_anchor_x_input(), "anchor x")
            .and_then(|x| parse_f64(&ui.get_anchor_y_input(), "anchor y").map(|y| [x, y]));
        let result = match parsed {
            Ok(point) => surface.editor.add_anchor(&pegbar, &anchor, point),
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
            surface.act_bool(&ui, result);
        }
    });

    let weak = ui.as_weak();
    let s = surface.clone();
    ui.on_redo(move || {
        let mut surface = s.borrow_mut();
        let result = surface.editor.redo();
        if let Some(ui) = weak.upgrade() {
            surface.act_bool(&ui, result);
        }
    });

    let s = surface.clone();
    ui.on_save(move || {
        let mut surface = s.borrow_mut();
        let bytes = surface.editor.stage().to_bytes();
        surface.status = match std::fs::write(&surface.path, format!("{bytes}\n")) {
            Ok(()) => "saved".to_string(),
            Err(error) => format!("save failed: {error}"),
        };
    });

    let s = surface.clone();
    ui.on_freeze(move || {
        let mut surface = s.borrow_mut();
        let frozen_path = surface.path.with_extension("frozen.json");
        surface.status = match surface.editor.stage().freeze_bytes() {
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

/// Reads the key row's inputs as a layer key with the
/// surface's fixed scale/shear (identity) — the full key
/// vocabulary, including scale and shear, is on the code
/// surface and in the key list's read-back.
fn key_inputs(ui: &StagingEditor) -> Result<LayerKey, String> {
    let frame = parse_i64(&ui.get_key_frame_input(), "key frame")?;
    let x = parse_f64(&ui.get_key_x_input(), "position x")?;
    let y = parse_f64(&ui.get_key_y_input(), "position y")?;
    let rotation = parse_f64(&ui.get_key_rotation_input(), "rotation")?;
    Ok(LayerKey {
        frame,
        position: [x, y],
        rotation_deg: rotation,
        scale: [1.0, 1.0],
        shear: [0.0, 0.0],
        interp: "linear".to_string(),
    })
}

//! The lumen-plastic editor surface binary.
//!
//! A Slint window over the `lumen_plastic_editor` command-stack
//! core. Every gesture and button issues named commands through
//! `Editor::execute` — the surface holds no write path of its
//! own (estate editor command-stack standard). The viewport
//! renders the document's evaluated pose at the current frame;
//! dragging a vertex previews as display state and lands as one
//! `move-vertex` command on release, while every value a gesture
//! can set is also enterable exactly, as a number, in the panel.

use std::cell::RefCell;
use std::rc::Rc;

use lumen_plastic::{Bone, Puppet, SourceBinding};
use lumen_plastic_editor::{
    Command, Editor, cmd_generate_grid, cmd_paint_rigidity, cmd_paint_weight, cmd_set_angle_key,
    cmd_set_root_key,
};
use slint::{ModelRc, SharedString, VecModel};

slint::include_modules!();

const VIEWPORT_PX: f64 = 480.0;

struct State {
    editor: Editor,
    frame: i64,
    drag: Option<(u32, [f64; 2])>,
    status: String,
}

fn demo_source() -> SourceBinding {
    SourceBinding {
        asset_id: "untitled/paint-document".to_string(),
        sha256: "0".repeat(64),
        width: 240,
        height: 240,
    }
}

fn scale(doc: &Puppet) -> f64 {
    VIEWPORT_PX / f64::from(doc.source.width.max(1))
}

fn path_for_mesh(doc: &Puppet, frame: i64) -> String {
    let s = scale(doc);
    let eval = doc.evaluate(frame);
    let mut out = String::new();
    for tri in &doc.mesh.triangles {
        let (a, b, c) = (
            eval.vertices[tri[0] as usize],
            eval.vertices[tri[1] as usize],
            eval.vertices[tri[2] as usize],
        );
        out.push_str(&format!(
            "M {} {} L {} {} L {} {} Z ",
            a[0] * s,
            a[1] * s,
            b[0] * s,
            b[1] * s,
            c[0] * s,
            c[1] * s
        ));
    }
    out
}

fn path_for_bones(doc: &Puppet, frame: i64) -> String {
    let s = scale(doc);
    let eval = doc.evaluate(frame);
    let mut out = String::new();
    for (bone, world) in doc.bones.iter().zip(&eval.bones) {
        let tail = [
            world.head[0] + bone.length * world.angle.cos(),
            world.head[1] + bone.length * world.angle.sin(),
        ];
        out.push_str(&format!(
            "M {} {} L {} {} ",
            world.head[0] * s,
            world.head[1] * s,
            tail[0] * s,
            tail[1] * s
        ));
    }
    out
}

fn refresh(ui: &AppWindow, state: &State) {
    let doc = state.editor.document();
    ui.set_doc_name(SharedString::from(doc.name.as_str()));
    ui.set_mesh_path(SharedString::from(path_for_mesh(doc, state.frame).as_str()));
    ui.set_bone_path(SharedString::from(
        path_for_bones(doc, state.frame).as_str(),
    ));
    let s = scale(doc);
    let eval = doc.evaluate(state.frame);
    let handles: Vec<VertexHandle> = eval
        .vertices
        .iter()
        .enumerate()
        .map(|(i, v)| VertexHandle {
            index: i as i32,
            x: (v[0] * s) as f32,
            y: (v[1] * s) as f32,
        })
        .collect();
    ui.set_handles(ModelRc::new(VecModel::from(handles)));
    let rows: Vec<StackRow> = state
        .editor
        .stack_view()
        .iter()
        .map(|entry| StackRow {
            name: SharedString::from(entry.name.as_str()),
            applied: entry.applied,
        })
        .collect();
    ui.set_stack_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_status(SharedString::from(state.status.as_str()));
}

fn report<T>(state: &mut State, result: Result<T, lumen_plastic::PlasticError>, ok: &str) {
    match result {
        Ok(_) => state.status = ok.to_string(),
        Err(e) => state.status = format!("refused: {e}"),
    }
}

fn parse_f64(text: &str) -> Result<f64, String> {
    text.trim()
        .parse::<f64>()
        .map_err(|_| format!("not a number: {text:?}"))
}

fn parse_i64(text: &str) -> Result<i64, String> {
    text.trim()
        .parse::<i64>()
        .map_err(|_| format!("not an integer: {text:?}"))
}

fn parse_u32(text: &str) -> Result<u32, String> {
    text.trim()
        .parse::<u32>()
        .map_err(|_| format!("not a count: {text:?}"))
}

fn nearest_vertex(doc: &Puppet, at: [f64; 2]) -> Option<u32> {
    doc.mesh
        .vertices
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let d = (v[0] - at[0]).powi(2) + (v[1] - at[1]).powi(2);
            (i as u32, d)
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .filter(|(_, d)| *d < 15.0 * 15.0)
        .map(|(i, _)| i)
}

/// The trial puppet, authored through the command path — the
/// same sequence the crate's doctrine trial freezes.
fn load_trial(state: &mut State) {
    let mut ed = Editor::new(Puppet::blank(
        "breather",
        SourceBinding {
            asset_id: "trial/breather".to_string(),
            sha256: "a".repeat(64),
            width: 240,
            height: 240,
        },
    ));
    let up = -std::f64::consts::FRAC_PI_2;
    let bones = [
        ("hips", None, [120.0, 180.0], 40.0, -0.06, 0.06),
        ("chest", Some(0), [120.0, 140.0], 40.0, -0.08, 0.08),
        ("head", Some(1), [120.0, 100.0], 30.0, -0.05, 0.05),
    ];
    let _ = ed.execute(cmd_generate_grid(
        ed.document(),
        60.0,
        40.0,
        120.0,
        160.0,
        4,
        5,
    ));
    for (id, parent, head, length, min, max) in bones {
        let _ = ed.execute(Command::AddBone {
            bone: Bone {
                id: id.to_string(),
                parent,
                rest_head: head,
                rest_angle: up,
                length,
                angle_min: min,
                angle_max: max,
            },
        });
    }
    let mesh = ed.document().mesh.clone();
    for (v, vertex) in mesh.vertices.iter().enumerate() {
        let y = vertex[1];
        let (bone, weight) = if y <= 88.0 {
            (2, 1.0)
        } else if y <= 152.0 {
            (1, 1.0)
        } else {
            (0, 1.0)
        };
        let _ =
            cmd_paint_weight(ed.document(), v as u32, bone, weight).and_then(|cmd| ed.execute(cmd));
    }
    for (bone, frame, offset) in [
        (0u32, 0i64, -0.03f64),
        (0, 24, 0.03),
        (0, 48, -0.03),
        (1, 0, 0.0),
        (1, 16, 0.045),
        (1, 40, 0.0),
        (1, 48, 0.0),
    ] {
        let cmd = cmd_set_angle_key(ed.document(), bone, frame, Some(offset));
        let _ = ed.execute(cmd);
    }
    for (frame, offset) in [
        (0i64, [0.0, 0.0]),
        (16, [0.0, -1.5]),
        (40, [0.0, 0.0]),
        (48, [0.0, 0.0]),
    ] {
        let cmd = cmd_set_root_key(ed.document(), frame, Some(offset));
        let _ = ed.execute(cmd);
    }
    state.editor = ed;
    state.status = "trial puppet loaded through the command path".to_string();
}

fn main() -> Result<(), slint::PlatformError> {
    let ui = AppWindow::new()?;
    let state = Rc::new(RefCell::new(State {
        editor: Editor::new(Puppet::blank("untitled", demo_source())),
        frame: 0,
        drag: None,
        status: "ready — generate a grid, add bones, paint weights".to_string(),
    }));

    macro_rules! wire {
        ($name:ident, $body:expr) => {{
            let state = state.clone();
            let ui_weak = ui.as_weak();
            ui.$name(move || {
                let ui = ui_weak.unwrap();
                let mut state = state.borrow_mut();
                $body(&ui, &mut state);
                refresh(&ui, &state);
            });
        }};
    }

    wire!(on_undo, |_ui: &AppWindow, state: &mut State| {
        let r = state.editor.undo().map(|_| ());
        report(state, r, "undone");
    });
    wire!(on_redo, |_ui: &AppWindow, state: &mut State| {
        let r = state.editor.redo().map(|_| ());
        report(state, r, "redone");
    });
    wire!(on_freeze_doc, |_ui: &AppWindow, state: &mut State| {
        let r = state.editor.freeze();
        let msg = match &state.editor.document().freeze {
            Some(f) => format!("frozen: {}", f.sha256),
            None => "frozen".to_string(),
        };
        report(state, r, &msg);
    });
    wire!(on_load_trial, |_ui: &AppWindow, state: &mut State| {
        load_trial(state);
    });
    wire!(on_generate_grid, |ui: &AppWindow, state: &mut State| {
        let parsed = (|| {
            Ok::<Command, String>(cmd_generate_grid(
                state.editor.document(),
                parse_f64(&ui.get_grid_x())?,
                parse_f64(&ui.get_grid_y())?,
                parse_f64(&ui.get_grid_w())?,
                parse_f64(&ui.get_grid_h())?,
                parse_u32(&ui.get_grid_cols())?,
                parse_u32(&ui.get_grid_rows())?,
            ))
        })();
        match parsed {
            Ok(cmd) => {
                let r = state.editor.execute(cmd);
                report(state, r, "grid generated");
            }
            Err(e) => state.status = format!("refused: {e}"),
        }
    });
    wire!(on_add_bone, |ui: &AppWindow, state: &mut State| {
        let parsed = (|| {
            let parent_raw = parse_i64(&ui.get_bone_parent())?;
            Ok::<Command, String>(Command::AddBone {
                bone: Bone {
                    id: ui.get_bone_id().to_string(),
                    parent: if parent_raw < 0 {
                        None
                    } else {
                        Some(parent_raw as u32)
                    },
                    rest_head: [
                        parse_f64(&ui.get_bone_head_x())?,
                        parse_f64(&ui.get_bone_head_y())?,
                    ],
                    rest_angle: parse_f64(&ui.get_bone_angle())?,
                    length: parse_f64(&ui.get_bone_length())?,
                    angle_min: parse_f64(&ui.get_bone_min())?,
                    angle_max: parse_f64(&ui.get_bone_max())?,
                },
            })
        })();
        match parsed {
            Ok(cmd) => {
                let r = state.editor.execute(cmd);
                report(state, r, "bone added");
            }
            Err(e) => state.status = format!("refused: {e}"),
        }
    });
    wire!(on_set_limits, |ui: &AppWindow, state: &mut State| {
        let parsed = (|| {
            let index = parse_u32(&ui.get_paint_bone())?;
            let doc = state.editor.document();
            if (index as usize) >= doc.bones.len() {
                return Err(format!("no bone {index}"));
            }
            Ok::<Command, String>(Command::SetBoneLimits {
                index,
                before: [
                    doc.bones[index as usize].angle_min,
                    doc.bones[index as usize].angle_max,
                ],
                after: [
                    parse_f64(&ui.get_bone_min())?,
                    parse_f64(&ui.get_bone_max())?,
                ],
            })
        })();
        match parsed {
            Ok(cmd) => {
                let r = state.editor.execute(cmd);
                report(state, r, "limits set");
            }
            Err(e) => state.status = format!("refused: {e}"),
        }
    });
    wire!(on_set_angle_key, |ui: &AppWindow, state: &mut State| {
        let parsed = (|| {
            Ok::<Command, String>(cmd_set_angle_key(
                state.editor.document(),
                parse_u32(&ui.get_key_bone())?,
                parse_i64(&ui.get_key_frame())?,
                Some(parse_f64(&ui.get_key_offset())?),
            ))
        })();
        match parsed {
            Ok(cmd) => {
                let r = state.editor.execute(cmd);
                report(state, r, "angle key set");
            }
            Err(e) => state.status = format!("refused: {e}"),
        }
    });
    wire!(on_remove_angle_key, |ui: &AppWindow, state: &mut State| {
        let parsed = (|| {
            Ok::<Command, String>(cmd_set_angle_key(
                state.editor.document(),
                parse_u32(&ui.get_key_bone())?,
                parse_i64(&ui.get_key_frame())?,
                None,
            ))
        })();
        match parsed {
            Ok(cmd) => {
                let r = state.editor.execute(cmd);
                report(state, r, "angle key removed");
            }
            Err(e) => state.status = format!("refused: {e}"),
        }
    });
    wire!(on_set_root_key, |ui: &AppWindow, state: &mut State| {
        let parsed = (|| {
            Ok::<Command, String>(cmd_set_root_key(
                state.editor.document(),
                parse_i64(&ui.get_key_frame())?,
                Some([parse_f64(&ui.get_root_x())?, parse_f64(&ui.get_root_y())?]),
            ))
        })();
        match parsed {
            Ok(cmd) => {
                let r = state.editor.execute(cmd);
                report(state, r, "root key set");
            }
            Err(e) => state.status = format!("refused: {e}"),
        }
    });

    // Pointer + frame callbacks carry arguments, so they wire by
    // hand rather than through the macro.
    {
        let state = state.clone();
        let ui_weak = ui.as_weak();
        ui.on_pointer_down(move |x, y| {
            let ui = ui_weak.unwrap();
            let mut state = state.borrow_mut();
            let doc = state.editor.document();
            let s = scale(doc);
            let at = [f64::from(x) / s, f64::from(y) / s];
            match ui.get_tool().as_str() {
                "weights" => {
                    if let Some(vertex) = nearest_vertex(doc, at) {
                        let cmd = parse_u32(&ui.get_paint_bone()).and_then(|bone| {
                            parse_f64(&ui.get_paint_weight()).and_then(|value| {
                                cmd_paint_weight(doc, vertex, bone, value)
                                    .map_err(|e| e.to_string())
                            })
                        });
                        match cmd {
                            Ok(cmd) => {
                                let r = state.editor.execute(cmd);
                                report(&mut state, r, "weight painted");
                            }
                            Err(e) => state.status = format!("refused: {e}"),
                        }
                    }
                }
                "rigidity" => {
                    if let Some(vertex) = nearest_vertex(doc, at) {
                        match parse_f64(&ui.get_paint_rigidity()) {
                            Ok(value) => {
                                let cmd = cmd_paint_rigidity(doc, vertex, value);
                                let r = state.editor.execute(cmd);
                                report(&mut state, r, "rigidity painted");
                            }
                            Err(e) => state.status = format!("refused: {e}"),
                        }
                    }
                }
                _ => {
                    if let Some(vertex) = nearest_vertex(doc, at) {
                        state.drag = Some((vertex, doc.mesh.vertices[vertex as usize]));
                    }
                }
            }
            refresh(&ui, &state);
        });
    }
    {
        let state = state.clone();
        let ui_weak = ui.as_weak();
        ui.on_pointer_move(move |_x, _y| {
            // Drag preview is display-only; the edit lands as one
            // command on release, so nothing is written here.
            let ui = ui_weak.unwrap();
            let state = state.borrow();
            refresh(&ui, &state);
        });
    }
    {
        let state = state.clone();
        let ui_weak = ui.as_weak();
        ui.on_pointer_up(move |x, y| {
            let ui = ui_weak.unwrap();
            let mut state = state.borrow_mut();
            if let Some((vertex, start)) = state.drag.take() {
                let doc = state.editor.document();
                let s = scale(doc);
                let to = [f64::from(x) / s, f64::from(y) / s];
                if to != start {
                    let cmd = Command::MoveVertex {
                        index: vertex,
                        before: start,
                        after: to,
                    };
                    let r = state.editor.execute(cmd);
                    report(&mut state, r, "vertex moved");
                }
            }
            refresh(&ui, &state);
        });
    }
    {
        let state = state.clone();
        let ui_weak = ui.as_weak();
        ui.on_frame_edited(move |text| {
            let ui = ui_weak.unwrap();
            let mut state = state.borrow_mut();
            if let Ok(frame) = text.trim().parse::<i64>() {
                state.frame = frame;
                ui.set_frame(frame as i32);
            }
            refresh(&ui, &state);
        });
    }

    refresh(&ui, &state.borrow());
    ui.run()
}

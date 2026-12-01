//! The Slint schematic editor binary. Thin wiring only: every
//! callback translates a gesture into a named command and runs
//! it through the command stack — the same public path any
//! automation would use. The binary holds no document write
//! path of its own (editor command-stack standard, §1/§3).
//!
//! Usage: `lumen-composite-editor [graph.json]` — loads the
//! document leniently (work-in-progress opens fine), or starts
//! from an empty document. Save writes the document JSON back
//! to the same path (or `composite.json`).

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use lumen_composite::graph::{BlendMode, Edge, MatteMode, Op};
use lumen_composite_editor::{Command, Document, NodeData, Stack};
use slint::{ModelRc, SharedString, VecModel};

slint::include_modules!();

struct Session {
    doc: Document,
    stack: Stack,
    path: PathBuf,
    selected: Option<String>,
    counter: u32,
}

impl Session {
    fn refresh(&self, ui: &EditorWindow) {
        let rows: Vec<SharedString> = self
            .doc
            .nodes()
            .iter()
            .map(|n| {
                let marker = if n.id == self.doc.output() { " *" } else { "" };
                SharedString::from(format!("{} : {}{}", n.id, n.op.kind(), marker).as_str())
            })
            .collect();
        ui.set_node_rows(ModelRc::new(VecModel::from(rows)));
        let (names, cursor) = self.stack.view();
        let stack_rows: Vec<SharedString> = names
            .iter()
            .enumerate()
            .map(|(i, name)| {
                SharedString::from(
                    format!("{}{}", if i == cursor { "> " } else { "  " }, name).as_str(),
                )
            })
            .collect();
        ui.set_stack_rows(ModelRc::new(VecModel::from(stack_rows)));
    }

    fn run(&mut self, ui: &EditorWindow, command: Command) {
        match self.stack.execute(&mut self.doc, command) {
            Ok(()) => ui.set_status(SharedString::from("ok")),
            Err(e) => ui.set_status(SharedString::from(e.to_string().as_str())),
        }
        self.refresh(ui);
    }
}

/// The default op for each kind, used by the palette buttons.
/// Defaults are starting points only — the op JSON field edits
/// every parameter exactly, so the palette is not a subset.
fn default_op(kind: &str, counter: u32) -> Op {
    match kind {
        "blend" => Op::Blend {
            mode: BlendMode::Over,
            opacity: 1.0,
        },
        "grade" => Op::Grade {
            exposure: 1.0,
            gamma: 1.0,
            saturation: 1.0,
            offset: 0.0,
        },
        "blur" => Op::Blur { radius: 1 },
        "glow" => Op::Glow {
            threshold: 0.6,
            strength: 0.5,
            radius: 2,
        },
        "bokeh" => Op::Bokeh {
            focus_depth: 0.5,
            coefficient: 4.0,
            max_radius: 3.0,
        },
        "warp" => Op::Warp { strength: 8.0 },
        "matte" => Op::Matte {
            mode: MatteMode::Chroma,
            target: [0.0, 1.0, 0.0],
            tolerance: 0.1,
            softness: 0.1,
        },
        "key_mix" => Op::KeyMix,
        "grain" => Op::Grain {
            seed: 1,
            amount: 0.02,
        },
        _ => Op::Input {
            layer: format!("layer{counter}"),
        },
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let arg = std::env::args().nth(1);
    let path = PathBuf::from(arg.clone().unwrap_or_else(|| "composite.json".to_string()));
    let doc = match std::fs::read_to_string(&path) {
        Ok(text) => Document::from_json_lenient(&text).unwrap_or_else(|e| {
            eprintln!("refusing to open {}: {e}", path.display());
            std::process::exit(2);
        }),
        Err(_) => Document::empty(),
    };
    let session = Rc::new(RefCell::new(Session {
        doc,
        stack: Stack::new(),
        path,
        selected: None,
        counter: 0,
    }));

    let ui = EditorWindow::new()?;
    session.borrow().refresh(&ui);

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_node_selected(move |idx| {
        let mut session = s.borrow_mut();
        let picked = session
            .doc
            .nodes()
            .get(idx as usize)
            .map(|node| (node.id.clone(), serde_json::to_string(&node.op).ok()));
        if let Some((id, op_json)) = picked {
            session.selected = Some(id);
            let ui = weak.unwrap();
            if let Some(value) = op_json {
                ui.set_op_json(SharedString::from(value.as_str()));
            }
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_add_op(move |kind| {
        let mut session = s.borrow_mut();
        session.counter += 1;
        let counter = session.counter;
        let op = default_op(kind.as_str(), counter);
        let node = NodeData {
            id: format!("{kind}{counter}"),
            op,
        };
        session.run(&weak.unwrap(), Command::AddNode { node });
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_remove_selected(move || {
        let mut session = s.borrow_mut();
        let Some(id) = session.selected.clone() else {
            return;
        };
        match Command::remove_node(&session.doc, &id) {
            Ok(command) => {
                session.selected = None;
                session.run(&weak.unwrap(), command);
            }
            Err(e) => weak
                .unwrap()
                .set_status(SharedString::from(e.to_string().as_str())),
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_set_output_selected(move || {
        let mut session = s.borrow_mut();
        let Some(id) = session.selected.clone() else {
            return;
        };
        let before = session.doc.output().to_string();
        session.run(&weak.unwrap(), Command::SetOutput { before, after: id });
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_apply_op_json(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let Some(id) = session.selected.clone() else {
            return;
        };
        let text = ui.get_op_json();
        match serde_json::from_str::<Op>(text.as_str()) {
            Ok(op) => match Command::replace_op(&session.doc, &id, op) {
                Ok(command) => session.run(&ui, command),
                Err(e) => ui.set_status(SharedString::from(e.to_string().as_str())),
            },
            Err(e) => ui.set_status(SharedString::from(
                format!("op JSON does not parse: {e}").as_str(),
            )),
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_connect_edge(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let edge = Edge {
            from: ui.get_edge_from().to_string(),
            to: ui.get_edge_to().to_string(),
            input: ui.get_edge_slot().parse().unwrap_or(0),
        };
        session.run(&ui, Command::ConnectEdge { edge });
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_disconnect_edge(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let edge = Edge {
            from: ui.get_edge_from().to_string(),
            to: ui.get_edge_to().to_string(),
            input: ui.get_edge_slot().parse().unwrap_or(0),
        };
        session.run(&ui, Command::DisconnectEdge { edge });
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_undo(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let Session { stack, doc, .. } = &mut *session;
        match stack.undo(doc) {
            Ok(_) => ui.set_status(SharedString::from("ok")),
            Err(e) => ui.set_status(SharedString::from(e.to_string().as_str())),
        }
        session.refresh(&ui);
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_redo(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let Session { stack, doc, .. } = &mut *session;
        match stack.redo(doc) {
            Ok(_) => ui.set_status(SharedString::from("ok")),
            Err(e) => ui.set_status(SharedString::from(e.to_string().as_str())),
        }
        session.refresh(&ui);
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_freeze(move || {
        let ui = weak.unwrap();
        let session = s.borrow();
        match session.doc.freeze() {
            Ok(graph) => ui.set_status(SharedString::from(
                format!(
                    "freeze ok: {} nodes, output {:?}",
                    graph.nodes().len(),
                    graph.output()
                )
                .as_str(),
            )),
            Err(e) => ui.set_status(SharedString::from(e.to_string().as_str())),
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_save(move || {
        let ui = weak.unwrap();
        let session = s.borrow();
        match session.doc.to_json() {
            Ok(text) => match std::fs::write(&session.path, text) {
                Ok(()) => ui.set_status(SharedString::from("saved")),
                Err(e) => ui.set_status(SharedString::from(format!("save failed: {e}").as_str())),
            },
            Err(e) => ui.set_status(SharedString::from(e.to_string().as_str())),
        }
    });

    ui.run()
}

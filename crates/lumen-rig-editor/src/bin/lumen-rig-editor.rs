//! The Slint rig model editor binary. Thin wiring only:
//! every callback translates a gesture into a named command
//! and runs it through the command stack — the same public
//! path any automation would use. The binary holds no
//! document write path of its own (editor command-stack
//! standard, sections 1/3).
//!
//! Usage: `lumen-rig-editor [model.json]` — loads the model
//! leniently (work-in-progress opens fine; freeze names any
//! defect), or starts from an empty document. "Save
//! canonical" writes the frozen model's canonical text
//! (refusing while the document is invalid); "save WIP"
//! writes the document JSON as-is.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use lumen_rig_editor::{
    Command, Document, Stack, deformer_from_json, mesh_from_json, parameter_from_json,
    part_from_json, physics_group_from_json, texture_from_json,
};
use slint::{ModelRc, SharedString, VecModel};

slint::include_modules!();

struct Session {
    doc: Document,
    stack: Stack,
    path: PathBuf,
    kind: String,
    selected_id: Option<String>,
}

impl Session {
    /// The ids of the current collection, in document order.
    fn ids(&self) -> Vec<String> {
        match self.kind.as_str() {
            "parts" => self.doc.parts().iter().map(|p| p.id.clone()).collect(),
            "textures" => self.doc.textures().iter().map(|t| t.id.clone()).collect(),
            "deformers" => self
                .doc
                .deformers()
                .iter()
                .map(|d| d.id().to_string())
                .collect(),
            "meshes" => self.doc.meshes().iter().map(|m| m.id.clone()).collect(),
            "physics" => self.doc.physics().iter().map(|g| g.id.clone()).collect(),
            _ => self
                .doc
                .parameters()
                .iter()
                .map(|p| p.id().to_string())
                .collect(),
        }
    }

    /// The selected element serialized as JSON (the element
    /// IS its parameter set), for the edit box.
    fn selected_json(&self) -> Option<String> {
        let id = self.selected_id.as_ref()?;
        let value = match self.kind.as_str() {
            "parts" => serde_json::to_value(self.doc.parts().iter().find(|p| &p.id == id)?).ok()?,
            "textures" => {
                serde_json::to_value(self.doc.textures().iter().find(|t| &t.id == id)?).ok()?
            }
            "deformers" => serde_json::to_value(
                self.doc
                    .deformers()
                    .iter()
                    .find(|d| d.id() == id.as_str())?,
            )
            .ok()?,
            "meshes" => {
                serde_json::to_value(self.doc.meshes().iter().find(|m| &m.id == id)?).ok()?
            }
            "physics" => {
                serde_json::to_value(self.doc.physics().iter().find(|g| &g.id == id)?).ok()?
            }
            _ => serde_json::to_value(
                self.doc
                    .parameters()
                    .iter()
                    .find(|p| p.id() == id.as_str())?,
            )
            .ok()?,
        };
        serde_json::to_string_pretty(&value).ok()
    }

    fn refresh(&self, ui: &EditorWindow) {
        let rows: Vec<SharedString> = self
            .ids()
            .iter()
            .map(|id| SharedString::from(id.as_str()))
            .collect();
        ui.set_element_rows(ModelRc::new(VecModel::from(rows)));
        let entries = self.stack.view();
        let names: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
        let cursor = entries.iter().filter(|entry| entry.applied).count();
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
        ui.set_model_id(SharedString::from(self.doc.id()));
        ui.set_generator(SharedString::from(self.doc.generator().unwrap_or("")));
        ui.set_list_kind(SharedString::from(self.kind.as_str()));
    }

    fn run(&mut self, ui: &EditorWindow, command: Command) {
        match self.stack.execute(&mut self.doc, command) {
            Ok(()) => ui.set_status(SharedString::from("ok")),
            Err(e) => ui.set_status(SharedString::from(e.to_string().as_str())),
        }
        self.refresh(ui);
    }
}

/// Parses the edit box's JSON into the current collection's
/// element type, via the editor library's element-JSON path.
fn parse_element(kind: &str, text: &str) -> Result<Element, String> {
    match kind {
        "parts" => part_from_json(text).map(Element::Part),
        "textures" => texture_from_json(text).map(Element::Texture),
        "deformers" => deformer_from_json(text).map(Element::Deformer),
        "meshes" => mesh_from_json(text).map(Element::Mesh),
        "physics" => physics_group_from_json(text).map(Element::PhysicsGroup),
        _ => parameter_from_json(text).map(Element::Parameter),
    }
    .map_err(|e| e.to_string())
}

enum Element {
    Parameter(lumen_rig_core::Parameter),
    Part(lumen_rig_core::Part),
    Texture(lumen_rig_core::Texture),
    Deformer(lumen_rig_core::Deformer),
    Mesh(lumen_rig_core::Mesh),
    PhysicsGroup(lumen_rig_core::PhysicsGroup),
}

impl Element {
    fn add_command(self) -> Command {
        match self {
            Element::Parameter(parameter) => Command::AddParameter { parameter },
            Element::Part(part) => Command::AddPart { part },
            Element::Texture(texture) => Command::AddTexture { texture },
            Element::Deformer(deformer) => Command::AddDeformer { deformer },
            Element::Mesh(mesh) => Command::AddMesh { mesh },
            Element::PhysicsGroup(group) => Command::AddPhysicsGroup { group },
        }
    }

    fn replace_command(self, doc: &Document, id: &str) -> Result<Command, String> {
        let built = match self {
            Element::Parameter(parameter) => Command::replace_parameter(doc, id, parameter),
            Element::Part(part) => Command::replace_part(doc, id, part),
            Element::Texture(texture) => Command::replace_texture(doc, id, texture),
            Element::Deformer(deformer) => Command::replace_deformer(doc, id, deformer),
            Element::Mesh(mesh) => Command::replace_mesh(doc, id, mesh),
            Element::PhysicsGroup(group) => Command::replace_physics_group(doc, id, group),
        };
        built.map_err(|e| e.to_string())
    }
}

fn remove_command(doc: &Document, kind: &str, id: &str) -> Result<Command, String> {
    let built = match kind {
        "parts" => Command::remove_part(doc, id),
        "textures" => Command::remove_texture(doc, id),
        "deformers" => Command::remove_deformer(doc, id),
        "meshes" => Command::remove_mesh(doc, id),
        "physics" => Command::remove_physics_group(doc, id),
        _ => Command::remove_parameter(doc, id),
    };
    built.map_err(|e| e.to_string())
}

fn main() -> Result<(), slint::PlatformError> {
    let arg = std::env::args().nth(1);
    let path = PathBuf::from(arg.clone().unwrap_or_else(|| "model.json".to_string()));
    let doc = match std::fs::read_to_string(&path) {
        Ok(text) => Document::load_lenient(&text).unwrap_or_else(|e| {
            eprintln!("refusing to open {}: {e}", path.display());
            std::process::exit(2);
        }),
        Err(_) => Document::empty(),
    };
    let session = Rc::new(RefCell::new(Session {
        doc,
        stack: Stack::new(),
        path,
        kind: "parameters".to_string(),
        selected_id: None,
    }));

    let ui = EditorWindow::new()?;
    session.borrow().refresh(&ui);

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_kind_selected(move |kind| {
        let mut session = s.borrow_mut();
        session.kind = kind.to_string();
        session.selected_id = None;
        session.refresh(&weak.unwrap());
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_element_selected(move |idx| {
        let mut session = s.borrow_mut();
        let picked = session.ids().get(idx as usize).cloned();
        if picked.is_some() {
            session.selected_id = picked;
            let ui = weak.unwrap();
            if let Some(json) = session.selected_json() {
                ui.set_element_json(SharedString::from(json.as_str()));
            }
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_apply_element_json(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let Some(id) = session.selected_id.clone() else {
            ui.set_status(SharedString::from("nothing selected"));
            return;
        };
        let text = ui.get_element_json();
        match parse_element(&session.kind, text.as_str())
            .and_then(|element| element.replace_command(&session.doc, &id))
        {
            Ok(command) => session.run(&ui, command),
            Err(e) => ui.set_status(SharedString::from(e.as_str())),
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_add_element_json(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let text = ui.get_element_json();
        match parse_element(&session.kind, text.as_str()) {
            Ok(element) => session.run(&ui, element.add_command()),
            Err(e) => ui.set_status(SharedString::from(e.as_str())),
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_remove_selected(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let Some(id) = session.selected_id.clone() else {
            ui.set_status(SharedString::from("nothing selected"));
            return;
        };
        match remove_command(&session.doc, &session.kind, &id) {
            Ok(command) => {
                session.selected_id = None;
                session.run(&ui, command);
            }
            Err(e) => ui.set_status(SharedString::from(e.as_str())),
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_apply_model_id(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let before = session.doc.id().to_string();
        let after = ui.get_model_id().to_string();
        session.run(&ui, Command::SetModelId { before, after });
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_apply_generator(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let before = session.doc.generator().map(str::to_string);
        let text = ui.get_generator().to_string();
        let after = if text.is_empty() { None } else { Some(text) };
        session.run(&ui, Command::SetGenerator { before, after });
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
            Ok(model) => ui.set_status(SharedString::from(
                format!(
                    "freeze ok: {} parameters, {} meshes, {} physics groups",
                    model.parameters.len(),
                    model.meshes.len(),
                    model.physics.len()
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
        match session.doc.save_canonical() {
            Ok(text) => match std::fs::write(&session.path, text) {
                Ok(()) => ui.set_status(SharedString::from("saved (canonical)")),
                Err(e) => ui.set_status(SharedString::from(format!("save failed: {e}").as_str())),
            },
            Err(e) => ui.set_status(SharedString::from(e.to_string().as_str())),
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_save_wip(move || {
        let ui = weak.unwrap();
        let session = s.borrow();
        match std::fs::write(&session.path, session.doc.to_json()) {
            Ok(()) => ui.set_status(SharedString::from("saved (work-in-progress)")),
            Err(e) => ui.set_status(SharedString::from(format!("save failed: {e}").as_str())),
        }
    });

    ui.run()
}

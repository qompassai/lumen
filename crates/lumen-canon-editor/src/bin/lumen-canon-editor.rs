//! The Slint canon record editor binary. Thin wiring only:
//! every callback translates a gesture into a named command
//! and runs it through the command stack — the same public
//! path any automation would use. The binary holds no
//! document write path of its own (editor command-stack
//! standard, sections 1/3). The keeper chain is append-only
//! in this surface exactly as in the record's own
//! discipline: append is offered; remove/replace are not.
//!
//! Usage: `lumen-canon-editor [record.json]` — loads the
//! record (work-in-progress opens fine; validate lists any
//! issues), or starts from a blank record. Save writes only
//! records the validator accepts — the editor's save path
//! is the validator's path.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::str::FromStr;

use canon_record::GateVerdict;
use canon_record::gate::Measurements;
use canon_record::model::{
    Anchor, AuthorityRef, ChainEntry, ContentLabel, Invariant, Lane, PaletteColour, ProportionBand,
};
use lumen_canon_editor::{Command, Document, Stack};
use slint::{ModelRc, SharedString, VecModel};

slint::include_modules!();

struct Session {
    doc: Document,
    stack: Stack,
    path: PathBuf,
    kind: String,
    /// The selected element's index in its collection.
    selected: Option<usize>,
}

impl Session {
    /// Row labels for the current collection, in order.
    fn rows(&self) -> Vec<String> {
        let record = self.doc.record();
        match self.kind.as_str() {
            "anchors" => record
                .anchors
                .iter()
                .map(|a| format!("{} — {}", a.role, a.handle))
                .collect(),
            "proportion-bands" => record
                .style_fingerprint
                .proportion_bands
                .iter()
                .map(|b| format!("{} = {} ± {}", b.metric, b.target, b.tolerance))
                .collect(),
            "register-bands" => record
                .style_fingerprint
                .register_bands
                .iter()
                .map(|b| format!("{} = {} ± {}", b.metric, b.target, b.tolerance))
                .collect(),
            "palette" => record
                .style_fingerprint
                .palette
                .iter()
                .map(|c| format!("{} {}", c.role, c.hex))
                .collect(),
            "markers" => record.style_fingerprint.rendering_markers.clone(),
            "authority-refs" => record
                .authority_refs
                .iter()
                .map(|r| r.handle.clone())
                .collect(),
            "keeper-chain" => record
                .keeper_chain
                .iter()
                .map(|e| format!("v{} — {}", e.record_version, e.artifact))
                .collect(),
            _ => record
                .identity_invariants
                .iter()
                .map(|i| i.name.clone())
                .collect(),
        }
    }

    /// The selected element serialized as JSON, for the
    /// edit box.
    fn selected_json(&self) -> Option<String> {
        let record = self.doc.record();
        let index = self.selected?;
        let value = match self.kind.as_str() {
            "anchors" => serde_json::to_value(record.anchors.get(index)?).ok()?,
            "proportion-bands" => {
                serde_json::to_value(record.style_fingerprint.proportion_bands.get(index)?).ok()?
            }
            "register-bands" => {
                serde_json::to_value(record.style_fingerprint.register_bands.get(index)?).ok()?
            }
            "palette" => serde_json::to_value(record.style_fingerprint.palette.get(index)?).ok()?,
            "markers" => {
                serde_json::to_value(record.style_fingerprint.rendering_markers.get(index)?).ok()?
            }
            "authority-refs" => serde_json::to_value(record.authority_refs.get(index)?).ok()?,
            "keeper-chain" => serde_json::to_value(record.keeper_chain.get(index)?).ok()?,
            _ => serde_json::to_value(record.identity_invariants.get(index)?).ok()?,
        };
        serde_json::to_string_pretty(&value).ok()
    }

    fn refresh(&self, ui: &EditorWindow) {
        let rows: Vec<SharedString> = self
            .rows()
            .iter()
            .map(|row| SharedString::from(row.as_str()))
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
        ui.set_record_id(SharedString::from(self.doc.record().id.as_str()));
        ui.set_record_version(SharedString::from(
            self.doc.record().version.to_string().as_str(),
        ));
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

/// The "add as new" command for the edit box's JSON in the
/// current collection.
fn add_command(kind: &str, text: &str) -> Result<Command, String> {
    match kind {
        "anchors" => {
            let anchor: Anchor = parse(text, "anchor")?;
            Ok(Command::AddAnchor { anchor })
        }
        "proportion-bands" => {
            let band: ProportionBand = parse(text, "band")?;
            Ok(Command::AddProportionBand { band })
        }
        "register-bands" => {
            let band: ProportionBand = parse(text, "band")?;
            Ok(Command::AddRegisterBand { band })
        }
        "palette" => {
            let colour: PaletteColour = parse(text, "palette colour")?;
            Ok(Command::AddPaletteColour { colour })
        }
        "markers" => {
            let marker: String = parse(text, "marker")?;
            Ok(Command::AddRenderingMarker {
                marker,
                index: usize::MAX,
            })
        }
        "authority-refs" => {
            let refr: AuthorityRef = parse(text, "authority ref")?;
            Ok(Command::AddAuthorityRef { refr })
        }
        "keeper-chain" => Err("the keeper chain is append-only: use append".to_string()),
        _ => {
            let invariant: Invariant = parse(text, "invariant")?;
            Ok(Command::AddInvariant { invariant })
        }
    }
}

/// The "apply to selected" command: replace the selected
/// element with the edit box's JSON value.
fn replace_command(
    doc: &Document,
    kind: &str,
    index: usize,
    text: &str,
) -> Result<Command, String> {
    match kind {
        "anchors" => {
            let anchor: Anchor = parse(text, "anchor")?;
            Command::replace_anchor(doc, index, anchor).map_err(|e| e.to_string())
        }
        "proportion-bands" => {
            let band: ProportionBand = parse(text, "band")?;
            let metric = doc
                .record()
                .style_fingerprint
                .proportion_bands
                .get(index)
                .map(|b| b.metric.clone())
                .ok_or("nothing selected")?;
            Command::replace_proportion_band(doc, &metric, band).map_err(|e| e.to_string())
        }
        "register-bands" => {
            let band: ProportionBand = parse(text, "band")?;
            let metric = doc
                .record()
                .style_fingerprint
                .register_bands
                .get(index)
                .map(|b| b.metric.clone())
                .ok_or("nothing selected")?;
            Command::replace_register_band(doc, &metric, band).map_err(|e| e.to_string())
        }
        "palette" => {
            let colour: PaletteColour = parse(text, "palette colour")?;
            let role = doc
                .record()
                .style_fingerprint
                .palette
                .get(index)
                .map(|c| c.role.clone())
                .ok_or("nothing selected")?;
            Command::replace_palette_colour(doc, &role, colour).map_err(|e| e.to_string())
        }
        "markers" => {
            let marker: String = parse(text, "marker")?;
            let remove = Command::remove_rendering_marker(doc, index).map_err(|e| e.to_string())?;
            Ok(Command::Composite {
                label: "replace rendering marker".to_string(),
                commands: vec![remove, Command::AddRenderingMarker { marker, index }],
            })
        }
        "authority-refs" => {
            let refr: AuthorityRef = parse(text, "authority ref")?;
            Command::replace_authority_ref(doc, index, refr).map_err(|e| e.to_string())
        }
        "keeper-chain" => Err("keeper chain entries are immutable once appended".to_string()),
        _ => {
            let invariant: Invariant = parse(text, "invariant")?;
            let name = doc
                .record()
                .identity_invariants
                .get(index)
                .map(|i| i.name.clone())
                .ok_or("nothing selected")?;
            Command::replace_invariant(doc, &name, invariant).map_err(|e| e.to_string())
        }
    }
}

/// The "remove selected" command for the current collection.
fn remove_command(doc: &Document, kind: &str, index: usize) -> Result<Command, String> {
    let built = match kind {
        "anchors" => Command::remove_anchor(doc, index),
        "proportion-bands" => {
            let metric = doc
                .record()
                .style_fingerprint
                .proportion_bands
                .get(index)
                .map(|b| b.metric.clone())
                .ok_or("nothing selected")?;
            Command::remove_proportion_band(doc, &metric)
        }
        "register-bands" => {
            let metric = doc
                .record()
                .style_fingerprint
                .register_bands
                .get(index)
                .map(|b| b.metric.clone())
                .ok_or("nothing selected")?;
            Command::remove_register_band(doc, &metric)
        }
        "palette" => {
            let role = doc
                .record()
                .style_fingerprint
                .palette
                .get(index)
                .map(|c| c.role.clone())
                .ok_or("nothing selected")?;
            Command::remove_palette_colour(doc, &role)
        }
        "markers" => Command::remove_rendering_marker(doc, index),
        "authority-refs" => Command::remove_authority_ref(doc, index),
        "keeper-chain" => {
            return Err("the keeper chain is append-only: entries are never removed".to_string());
        }
        _ => {
            let name = doc
                .record()
                .identity_invariants
                .get(index)
                .map(|i| i.name.clone())
                .ok_or("nothing selected")?;
            Command::remove_invariant(doc, &name)
        }
    };
    built.map_err(|e| e.to_string())
}

fn parse<T: serde::de::DeserializeOwned>(text: &str, what: &str) -> Result<T, String> {
    serde_json::from_str(text).map_err(|e| format!("{what} JSON does not parse: {e}"))
}

fn main() -> Result<(), slint::PlatformError> {
    let arg = std::env::args().nth(1);
    let path = PathBuf::from(arg.clone().unwrap_or_else(|| "record.json".to_string()));
    let doc = match std::fs::read_to_string(&path) {
        Ok(text) => Document::from_json(&text).unwrap_or_else(|e| {
            eprintln!("refusing to open {}: {e}", path.display());
            std::process::exit(2);
        }),
        Err(_) => Document::empty(),
    };
    let session = Rc::new(RefCell::new(Session {
        doc,
        stack: Stack::new(),
        path,
        kind: "invariants".to_string(),
        selected: None,
    }));

    let ui = EditorWindow::new()?;
    session.borrow().refresh(&ui);

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_kind_selected(move |kind| {
        let mut session = s.borrow_mut();
        session.kind = kind.to_string();
        session.selected = None;
        session.refresh(&weak.unwrap());
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_element_selected(move |idx| {
        let mut session = s.borrow_mut();
        if idx >= 0 && (idx as usize) < session.rows().len() {
            session.selected = Some(idx as usize);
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
        let Some(index) = session.selected else {
            ui.set_status(SharedString::from("nothing selected"));
            return;
        };
        let text = ui.get_element_json();
        match replace_command(&session.doc, &session.kind, index, text.as_str()) {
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
        // Markers append at the end: translate the sentinel
        // index into the real end position against the
        // current document before executing.
        match add_command(&session.kind, text.as_str()) {
            Ok(Command::AddRenderingMarker { marker, .. }) => {
                let index = session
                    .doc
                    .record()
                    .style_fingerprint
                    .rendering_markers
                    .len();
                session.run(&ui, Command::AddRenderingMarker { marker, index });
            }
            Ok(command) => session.run(&ui, command),
            Err(e) => ui.set_status(SharedString::from(e.as_str())),
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_remove_selected(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let Some(index) = session.selected else {
            ui.set_status(SharedString::from("nothing selected"));
            return;
        };
        match remove_command(&session.doc, &session.kind, index) {
            Ok(command) => {
                session.selected = None;
                session.run(&ui, command);
            }
            Err(e) => ui.set_status(SharedString::from(e.as_str())),
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_append_chain_json(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let text = ui.get_element_json();
        match parse::<ChainEntry>(text.as_str(), "chain entry") {
            Ok(entry) => session.run(&ui, Command::AppendChainEntry { entry }),
            Err(e) => ui.set_status(SharedString::from(e.as_str())),
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_apply_record_id(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let before = session.doc.record().id.clone();
        let after = ui.get_record_id().to_string();
        session.run(&ui, Command::SetId { before, after });
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_apply_record_version(move || {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let Ok(after) = ui.get_record_version().parse::<u64>() else {
            ui.set_status(SharedString::from("version is not a number"));
            return;
        };
        let before = session.doc.record().version;
        session.run(&ui, Command::SetVersion { before, after });
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_apply_lane(move |lane| {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let Ok(after) = Lane::from_str(lane.as_str()) else {
            ui.set_status(SharedString::from("unknown lane"));
            return;
        };
        let before = session.doc.record().origin_lane;
        session.run(&ui, Command::SetOriginLane { before, after });
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_apply_label(move |label| {
        let ui = weak.unwrap();
        let mut session = s.borrow_mut();
        let after = match label.as_str() {
            "sfw" => Some(ContentLabel::Sfw),
            "nsfw" => Some(ContentLabel::Nsfw),
            _ => None,
        };
        let before = session.doc.record().content_label;
        session.run(&ui, Command::SetContentLabel { before, after });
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
    ui.on_validate(move || {
        let ui = weak.unwrap();
        let session = s.borrow();
        let issues = session.doc.validate();
        if issues.is_empty() {
            ui.set_status(SharedString::from("valid: no issues"));
        } else {
            let named: Vec<String> = issues.iter().map(ToString::to_string).collect();
            ui.set_status(SharedString::from(
                format!("{} issue(s): {}", named.len(), named.join("; ")).as_str(),
            ));
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_gate(move || {
        let ui = weak.unwrap();
        let session = s.borrow();
        let text = ui.get_measurements_json();
        match parse::<Measurements>(text.as_str(), "measurements") {
            Ok(measured) => match session.doc.gate(&measured) {
                GateVerdict::Pass => ui.set_status(SharedString::from("gate: PASS")),
                GateVerdict::Refused(refusal) => {
                    ui.set_status(SharedString::from(format!("gate: {refusal}").as_str()))
                }
            },
            Err(e) => ui.set_status(SharedString::from(e.as_str())),
        }
    });

    let s = session.clone();
    let weak = ui.as_weak();
    ui.on_save(move || {
        let ui = weak.unwrap();
        let session = s.borrow();
        match session.doc.save_json() {
            Ok(text) => match std::fs::write(&session.path, text) {
                Ok(()) => ui.set_status(SharedString::from("saved")),
                Err(e) => ui.set_status(SharedString::from(format!("save failed: {e}").as_str())),
            },
            Err(e) => ui.set_status(SharedString::from(e.to_string().as_str())),
        }
    });

    ui.run()
}

//! lumen-canon-editor — the command-stack core of the Slint
//! hand editor for `canon-record/1` documents.
//!
//! Built under the estate editor command-stack standard
//! (EDITOR-COMMAND-STACK-STANDARD.md) on the shared
//! scaffolding in [`lumen_editor_core`]:
//!
//! - **All mutations flow through named commands.** The
//!   [`Document`] has no public mutation path except
//!   [`Command::execute`] via [`Stack::execute`]; the Slint
//!   surface issues commands through the stack exactly as
//!   scripted automation would. There is no back door.
//! - **Commands carry data, not closures**, so the stack is
//!   inspectable and serialisable (the command enum derives
//!   Serialize + Deserialize: a session's stack round-trips
//!   as data, standard section 3).
//! - **Parity (dual-usability doctrine):** the vocabulary
//!   covers every field of the record — identity, invariants,
//!   anchors, both band classes, palette, rendering markers,
//!   authority refs, and the keeper chain (append-only, via
//!   the crate's own `append_chain_entry` discipline). Hand
//!   authoring is not a subset of code authoring.
//! - **The save path is the validator's path.** Saving runs
//!   [`canon_record::validate_record`] and refuses — naming
//!   every issue — when the record is invalid; the editor
//!   cannot write a record the broker would refuse. The
//!   proportion + register gate is one call away on the same
//!   document ([`Document::gate`]).

#![forbid(unsafe_code)]

use canon_record::gate::Measurements;
use canon_record::model::{
    Anchor, AuthorityRef, CanonRecord, ChainEntry, ContentLabel, FORMAT, Invariant, Lane,
    PaletteColour, ProportionBand, StyleFingerprint,
};
use canon_record::{GateVerdict, ValidationIssue};
use serde::{Deserialize, Serialize};

/// The shared command stack over this editor's
/// document and command vocabulary.
pub type Stack = lumen_editor_core::CommandStack<Document, Command>;

/// The document under edit: one canon record, mutated only
/// through [`Command::execute`]. A document may be
/// work-in-progress (invalid) while editing; [`Document::save_json`]
/// is the gate.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    record: CanonRecord,
}

impl Document {
    /// A blank work-in-progress record: qompass lane, version
    /// 1, unclassified (which the lane law reads as nsfw, fail
    /// closed — the editor never guesses a label), no anchors
    /// or bands yet. Saving refuses until commands build a
    /// valid record.
    pub fn empty() -> Document {
        Document {
            record: CanonRecord {
                format: FORMAT.to_string(),
                id: "qompass/unnamed".to_string(),
                version: 1,
                origin_lane: Lane::Qompass,
                content_label: None,
                identity_invariants: Vec::new(),
                anchors: Vec::new(),
                style_fingerprint: StyleFingerprint {
                    proportion_bands: Vec::new(),
                    register_bands: Vec::new(),
                    rendering_markers: Vec::new(),
                    palette: Vec::new(),
                },
                authority_refs: Vec::new(),
                keeper_chain: Vec::new(),
            },
        }
    }

    /// Loads a document from record JSON. Shape errors (bad
    /// JSON, unknown fields, wrong types) refuse; validation
    /// issues do NOT — an editor must be able to open a record
    /// that still needs work, and [`Document::validate`]
    /// reports what.
    ///
    /// # Errors
    /// Returns `record_format` when the text does not parse
    /// as a canon record.
    pub fn from_json(text: &str) -> Result<Document, EditorError> {
        let record: CanonRecord = serde_json::from_str(text).map_err(|e| {
            EditorError::new("record_format", format!("record JSON does not parse: {e}"))
        })?;
        Ok(Document { record })
    }

    /// Wraps an already-parsed record.
    pub fn from_record(record: CanonRecord) -> Document {
        Document { record }
    }

    /// The record under edit (read-only; mutation is the
    /// command stack's path, never this accessor's).
    pub fn record(&self) -> &CanonRecord {
        &self.record
    }

    /// Every validation issue the reference validator finds
    /// in the current record, in the validator's own sorted
    /// order. Empty means valid.
    pub fn validate(&self) -> Vec<ValidationIssue> {
        canon_record::validate_record(&self.record)
    }

    /// Runs the proportion + register band gate (the lumen
    /// broker's gate) over `measured` against this record.
    pub fn gate(&self, measured: &Measurements) -> GateVerdict {
        canon_record::gate_all(&self.record, measured)
    }

    /// The save path: validates, then serializes. A record
    /// the validator refuses is refused here too, with every
    /// issue named — the editor's save can never produce a
    /// record the broker would reject.
    ///
    /// # Errors
    /// Returns `canon_invalid` listing every validation
    /// issue, or `record_format` if serialization fails.
    pub fn save_json(&self) -> Result<String, EditorError> {
        let issues = self.validate();
        if !issues.is_empty() {
            let named: Vec<String> = issues.iter().map(ToString::to_string).collect();
            return Err(EditorError::new(
                "canon_invalid",
                format!(
                    "record refused by validation ({} issue(s)): {}",
                    named.len(),
                    named.join("; ")
                ),
            ));
        }
        let mut text = serde_json::to_string_pretty(&self.record).map_err(|e| {
            EditorError::new("record_format", format!("record does not serialize: {e}"))
        })?;
        text.push('\n');
        Ok(text)
    }

    /// The SHA-256 pin of the bytes [`Document::save_json`]
    /// would write — the digest the handle protocol pins.
    ///
    /// # Errors
    /// Propagates [`Document::save_json`]'s refusal.
    pub fn save_sha256(&self) -> Result<String, EditorError> {
        Ok(canon_record::sha256_hex(self.save_json()?.as_bytes()))
    }
}

/// One named edit. Every variant carries the data its
/// execute, undo, and redo need — before-values included —
/// as plain serialisable values.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum Command {
    /// Sets the record id (`<lane>/<character>`).
    SetId {
        /// The previous id.
        before: String,
        /// The new id.
        after: String,
    },
    /// Sets the record revision.
    SetVersion {
        /// The previous version.
        before: u64,
        /// The new version.
        after: u64,
    },
    /// Sets the origin lane.
    SetOriginLane {
        /// The previous lane.
        before: Lane,
        /// The new lane.
        after: Lane,
    },
    /// Sets (or clears, with `None`) the content label.
    SetContentLabel {
        /// The previous label.
        before: Option<ContentLabel>,
        /// The new label.
        after: Option<ContentLabel>,
    },
    /// Adds an identity invariant. Refuses a duplicate name.
    AddInvariant {
        /// The invariant to add.
        invariant: Invariant,
    },
    /// Removes an invariant, captured with its index so undo
    /// restores the exact record.
    RemoveInvariant {
        /// The removed invariant (before-value).
        invariant: Invariant,
        /// Its index in the list (before-value).
        index: usize,
    },
    /// Replaces the invariant named `name` wholesale.
    ReplaceInvariant {
        /// The invariant's name (lookup key).
        name: String,
        /// The previous invariant (before-value).
        before: Invariant,
        /// The new invariant.
        after: Invariant,
    },
    /// Adds a governing anchor.
    AddAnchor {
        /// The anchor to add.
        anchor: Anchor,
    },
    /// Removes the anchor at `index`.
    RemoveAnchor {
        /// The removed anchor (before-value).
        anchor: Anchor,
        /// Its index in the list (before-value).
        index: usize,
    },
    /// Replaces the anchor at `index` wholesale.
    ReplaceAnchor {
        /// The anchor's index (lookup key).
        index: usize,
        /// The previous anchor (before-value).
        before: Anchor,
        /// The new anchor.
        after: Anchor,
    },
    /// Adds a proportion band. Refuses a duplicate metric.
    AddProportionBand {
        /// The band to add.
        band: ProportionBand,
    },
    /// Removes a proportion band, captured with its index.
    RemoveProportionBand {
        /// The removed band (before-value).
        band: ProportionBand,
        /// Its index in the list (before-value).
        index: usize,
    },
    /// Replaces the proportion band for `metric` wholesale.
    ReplaceProportionBand {
        /// The band's metric (lookup key).
        metric: String,
        /// The previous band (before-value).
        before: ProportionBand,
        /// The new band.
        after: ProportionBand,
    },
    /// Adds a register band. Refuses a duplicate metric
    /// within the register class.
    AddRegisterBand {
        /// The band to add.
        band: ProportionBand,
    },
    /// Removes a register band, captured with its index.
    RemoveRegisterBand {
        /// The removed band (before-value).
        band: ProportionBand,
        /// Its index in the list (before-value).
        index: usize,
    },
    /// Replaces the register band for `metric` wholesale.
    ReplaceRegisterBand {
        /// The band's metric (lookup key).
        metric: String,
        /// The previous band (before-value).
        before: ProportionBand,
        /// The new band.
        after: ProportionBand,
    },
    /// Adds a palette colour. Refuses a duplicate role.
    AddPaletteColour {
        /// The colour to add.
        colour: PaletteColour,
    },
    /// Removes a palette colour, captured with its index.
    RemovePaletteColour {
        /// The removed colour (before-value).
        colour: PaletteColour,
        /// Its index in the list (before-value).
        index: usize,
    },
    /// Replaces the palette colour for `role` wholesale.
    ReplacePaletteColour {
        /// The colour's role (lookup key).
        role: String,
        /// The previous colour (before-value).
        before: PaletteColour,
        /// The new colour.
        after: PaletteColour,
    },
    /// Adds a rendering marker at `index`.
    AddRenderingMarker {
        /// The marker to add.
        marker: String,
        /// Where it lands in the list.
        index: usize,
    },
    /// Removes the rendering marker at `index`.
    RemoveRenderingMarker {
        /// The removed marker (before-value).
        marker: String,
        /// Its index in the list (before-value).
        index: usize,
    },
    /// Adds a style-authority reference.
    AddAuthorityRef {
        /// The reference to add.
        refr: AuthorityRef,
    },
    /// Removes the authority reference at `index`.
    RemoveAuthorityRef {
        /// The removed reference (before-value).
        refr: AuthorityRef,
        /// Its index in the list (before-value).
        index: usize,
    },
    /// Replaces the authority reference at `index` wholesale.
    ReplaceAuthorityRef {
        /// The reference's index (lookup key).
        index: usize,
        /// The previous reference (before-value).
        before: AuthorityRef,
        /// The new reference.
        after: AuthorityRef,
    },
    /// Appends a keeper-chain entry through the record's own
    /// append-only discipline: version skew and malformed
    /// hashes refuse at execute time, exactly as the
    /// reference implementation refuses them.
    AppendChainEntry {
        /// The entry to append.
        entry: ChainEntry,
    },
    /// A composite: several commands executed as one stack
    /// entry and undone as one step.
    Composite {
        /// The user-level name of the grouped act.
        label: String,
        /// The grouped commands, in execution order.
        commands: Vec<Command>,
    },
}

fn missing(code: &'static str, what: &str, key: &str) -> EditorError {
    EditorError::new(code, format!("{what} {key:?} does not exist"))
}

fn index_out_of_range(what: &str, index: usize, len: usize) -> EditorError {
    EditorError::new(
        "index_out_of_range",
        format!("{what} index {index} is out of range (len {len})"),
    )
}

/// Removes the element at `index` after checking it equals
/// the captured before-value — the stack-discipline check
/// that keeps undo/redo honest.
fn remove_captured<T: PartialEq>(
    items: &mut Vec<T>,
    index: usize,
    captured: &T,
    what: &str,
) -> Result<(), EditorError> {
    let Some(found) = items.get(index) else {
        return Err(index_out_of_range(what, index, items.len()));
    };
    if found != captured {
        return Err(EditorError::new(
            "stack_out_of_order",
            format!("{what} at index {index} is not the captured before-value"),
        ));
    }
    items.remove(index);
    Ok(())
}

/// Inserts `item` at `index`, clamped to the list length (a
/// stack driven in order always lands exactly; the clamp
/// keeps a hand-built command from panicking).
fn insert_at<T>(items: &mut Vec<T>, index: usize, item: T) {
    let at = index.min(items.len());
    items.insert(at, item);
}

/// The editor layer's typed refusal: a stable code plus a
/// message. Each editor surface carries its own error type
/// as its document's `lumen_editor_core::Document::Error`
/// — the pattern the staging editor set when the shared
/// core landed on main.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorError {
    code: &'static str,
    message: String,
}

impl EditorError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> EditorError {
        EditorError {
            code,
            message: message.into(),
        }
    }

    /// The stable machine-readable code.
    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl std::fmt::Display for EditorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for EditorError {}

impl lumen_editor_core::Document for Document {
    type Error = EditorError;

    /// The working-document invariant the stack checks on
    /// every committed state: the keyed lists stay keyed —
    /// no two invariants share a name, no two bands of a
    /// kind share a metric, no two palette colours share a
    /// role. The command vocabulary upserts by key, so a
    /// violation here means the data changed outside the
    /// stack. Full conformance — the record validator and
    /// the proportion / register gates — is the save gate,
    /// not a per-step invariant: a record under authoring
    /// is legitimately incomplete between commands.
    fn validate(&self) -> Result<(), EditorError> {
        let record = &self.record;
        let mut seen: Vec<&str> = Vec::new();
        for invariant in &record.identity_invariants {
            if seen.contains(&invariant.name.as_str()) {
                return Err(EditorError::new(
                    "duplicate_name",
                    format!("invariant name {:?} appears twice", invariant.name),
                ));
            }
            seen.push(invariant.name.as_str());
        }
        seen.clear();
        for band in &record.style_fingerprint.proportion_bands {
            if seen.contains(&band.metric.as_str()) {
                return Err(EditorError::new(
                    "duplicate_metric",
                    format!("proportion band metric {:?} appears twice", band.metric),
                ));
            }
            seen.push(band.metric.as_str());
        }
        seen.clear();
        for band in &record.style_fingerprint.register_bands {
            if seen.contains(&band.metric.as_str()) {
                return Err(EditorError::new(
                    "duplicate_metric",
                    format!("register band metric {:?} appears twice", band.metric),
                ));
            }
            seen.push(band.metric.as_str());
        }
        seen.clear();
        for colour in &record.style_fingerprint.palette {
            if seen.contains(&colour.role.as_str()) {
                return Err(EditorError::new(
                    "duplicate_role",
                    format!("palette role {:?} appears twice", colour.role),
                ));
            }
            seen.push(colour.role.as_str());
        }
        Ok(())
    }

    /// canon-record/1 carries no freeze block; the seal is
    /// the save, taken outside the stack.
    fn thaw(&mut self) {}
}

impl lumen_editor_core::Command<Document> for Command {
    fn name(&self) -> String {
        match self {
            Command::SetId { .. } => "set-id".to_string(),
            Command::SetVersion { .. } => "set-version".to_string(),
            Command::SetOriginLane { .. } => "set-origin-lane".to_string(),
            Command::SetContentLabel { .. } => "set-content-label".to_string(),
            Command::AddInvariant { .. } => "add-invariant".to_string(),
            Command::RemoveInvariant { .. } => "remove-invariant".to_string(),
            Command::ReplaceInvariant { .. } => "replace-invariant".to_string(),
            Command::AddAnchor { .. } => "add-anchor".to_string(),
            Command::RemoveAnchor { .. } => "remove-anchor".to_string(),
            Command::ReplaceAnchor { .. } => "replace-anchor".to_string(),
            Command::AddProportionBand { .. } => "add-proportion-band".to_string(),
            Command::RemoveProportionBand { .. } => "remove-proportion-band".to_string(),
            Command::ReplaceProportionBand { .. } => "replace-proportion-band".to_string(),
            Command::AddRegisterBand { .. } => "add-register-band".to_string(),
            Command::RemoveRegisterBand { .. } => "remove-register-band".to_string(),
            Command::ReplaceRegisterBand { .. } => "replace-register-band".to_string(),
            Command::AddPaletteColour { .. } => "add-palette-colour".to_string(),
            Command::RemovePaletteColour { .. } => "remove-palette-colour".to_string(),
            Command::ReplacePaletteColour { .. } => "replace-palette-colour".to_string(),
            Command::AddRenderingMarker { .. } => "add-rendering-marker".to_string(),
            Command::RemoveRenderingMarker { .. } => "remove-rendering-marker".to_string(),
            Command::AddAuthorityRef { .. } => "add-authority-ref".to_string(),
            Command::RemoveAuthorityRef { .. } => "remove-authority-ref".to_string(),
            Command::ReplaceAuthorityRef { .. } => "replace-authority-ref".to_string(),
            Command::AppendChainEntry { .. } => "append-chain-entry".to_string(),
            Command::Composite { label, .. } => format!("composite:{label}"),
        }
    }

    fn apply(&self, doc: &mut Document) -> Result<(), EditorError> {
        let record = &mut doc.record;
        match self {
            Command::SetId { after, .. } => record.id = after.clone(),
            Command::SetVersion { after, .. } => record.version = *after,
            Command::SetOriginLane { after, .. } => record.origin_lane = *after,
            Command::SetContentLabel { after, .. } => record.content_label = *after,
            Command::AddInvariant { invariant } => {
                if record
                    .identity_invariants
                    .iter()
                    .any(|i| i.name == invariant.name)
                {
                    return Err(EditorError::new(
                        "duplicate_name",
                        format!("invariant name {:?} already exists", invariant.name),
                    ));
                }
                record.identity_invariants.push(invariant.clone());
            }
            Command::RemoveInvariant { invariant, index } => {
                remove_captured(
                    &mut record.identity_invariants,
                    *index,
                    invariant,
                    "invariant",
                )?;
            }
            Command::ReplaceInvariant { name, after, .. } => {
                let Some(found) = record
                    .identity_invariants
                    .iter_mut()
                    .find(|i| i.name == *name)
                else {
                    return Err(missing("missing_invariant", "invariant", name));
                };
                *found = after.clone();
            }
            Command::AddAnchor { anchor } => record.anchors.push(anchor.clone()),
            Command::RemoveAnchor { anchor, index } => {
                remove_captured(&mut record.anchors, *index, anchor, "anchor")?;
            }
            Command::ReplaceAnchor { index, after, .. } => {
                let Some(found) = record.anchors.get_mut(*index) else {
                    return Err(index_out_of_range("anchor", *index, record.anchors.len()));
                };
                *found = after.clone();
            }
            Command::AddProportionBand { band } => {
                if record
                    .style_fingerprint
                    .proportion_bands
                    .iter()
                    .any(|b| b.metric == band.metric)
                {
                    return Err(EditorError::new(
                        "duplicate_metric",
                        format!("proportion band metric {:?} already exists", band.metric),
                    ));
                }
                record.style_fingerprint.proportion_bands.push(band.clone());
            }
            Command::RemoveProportionBand { band, index } => {
                remove_captured(
                    &mut record.style_fingerprint.proportion_bands,
                    *index,
                    band,
                    "proportion band",
                )?;
            }
            Command::ReplaceProportionBand { metric, after, .. } => {
                let Some(found) = record
                    .style_fingerprint
                    .proportion_bands
                    .iter_mut()
                    .find(|b| b.metric == *metric)
                else {
                    return Err(missing("missing_band", "proportion band", metric));
                };
                *found = after.clone();
            }
            Command::AddRegisterBand { band } => {
                if record
                    .style_fingerprint
                    .register_bands
                    .iter()
                    .any(|b| b.metric == band.metric)
                {
                    return Err(EditorError::new(
                        "duplicate_metric",
                        format!("register band metric {:?} already exists", band.metric),
                    ));
                }
                record.style_fingerprint.register_bands.push(band.clone());
            }
            Command::RemoveRegisterBand { band, index } => {
                remove_captured(
                    &mut record.style_fingerprint.register_bands,
                    *index,
                    band,
                    "register band",
                )?;
            }
            Command::ReplaceRegisterBand { metric, after, .. } => {
                let Some(found) = record
                    .style_fingerprint
                    .register_bands
                    .iter_mut()
                    .find(|b| b.metric == *metric)
                else {
                    return Err(missing("missing_band", "register band", metric));
                };
                *found = after.clone();
            }
            Command::AddPaletteColour { colour } => {
                if record
                    .style_fingerprint
                    .palette
                    .iter()
                    .any(|c| c.role == colour.role)
                {
                    return Err(EditorError::new(
                        "duplicate_role",
                        format!("palette role {:?} already exists", colour.role),
                    ));
                }
                record.style_fingerprint.palette.push(colour.clone());
            }
            Command::RemovePaletteColour { colour, index } => {
                remove_captured(
                    &mut record.style_fingerprint.palette,
                    *index,
                    colour,
                    "palette colour",
                )?;
            }
            Command::ReplacePaletteColour { role, after, .. } => {
                let Some(found) = record
                    .style_fingerprint
                    .palette
                    .iter_mut()
                    .find(|c| c.role == *role)
                else {
                    return Err(missing("missing_colour", "palette colour", role));
                };
                *found = after.clone();
            }
            Command::AddRenderingMarker { marker, index } => {
                let markers = &mut record.style_fingerprint.rendering_markers;
                if *index > markers.len() {
                    return Err(index_out_of_range(
                        "rendering marker",
                        *index,
                        markers.len(),
                    ));
                }
                markers.insert(*index, marker.clone());
            }
            Command::RemoveRenderingMarker { marker, index } => {
                remove_captured(
                    &mut record.style_fingerprint.rendering_markers,
                    *index,
                    marker,
                    "rendering marker",
                )?;
            }
            Command::AddAuthorityRef { refr } => record.authority_refs.push(refr.clone()),
            Command::RemoveAuthorityRef { refr, index } => {
                remove_captured(&mut record.authority_refs, *index, refr, "authority ref")?;
            }
            Command::ReplaceAuthorityRef { index, after, .. } => {
                let Some(found) = record.authority_refs.get_mut(*index) else {
                    return Err(index_out_of_range(
                        "authority ref",
                        *index,
                        record.authority_refs.len(),
                    ));
                };
                *found = after.clone();
            }
            Command::AppendChainEntry { entry } => {
                record.append_chain_entry(entry.clone()).map_err(|e| {
                    let code = match &e {
                        canon_record::ChainError::VersionSkew { .. } => "chain_version_skew",
                        canon_record::ChainError::BadHash(_) => "chain_bad_hash",
                    };
                    EditorError::new(code, e.to_string())
                })?;
            }
            Command::Composite { commands, .. } => {
                for command in commands {
                    command.apply(doc)?;
                }
            }
        }
        Ok(())
    }

    fn revert(&self, doc: &mut Document) -> Result<(), EditorError> {
        let record = &mut doc.record;
        match self {
            Command::SetId { before, .. } => record.id = before.clone(),
            Command::SetVersion { before, .. } => record.version = *before,
            Command::SetOriginLane { before, .. } => record.origin_lane = *before,
            Command::SetContentLabel { before, .. } => record.content_label = *before,
            Command::AddInvariant { invariant } => {
                record
                    .identity_invariants
                    .retain(|i| i.name != invariant.name);
            }
            Command::RemoveInvariant { invariant, index } => {
                insert_at(&mut record.identity_invariants, *index, invariant.clone());
            }
            Command::ReplaceInvariant {
                name,
                before,
                after,
            } => {
                let Some(found) = record
                    .identity_invariants
                    .iter_mut()
                    .find(|i| **i == *after)
                else {
                    return Err(missing("missing_invariant", "invariant", name));
                };
                *found = before.clone();
            }
            Command::AddAnchor { anchor } => {
                if let Some(pos) = record.anchors.iter().rposition(|a| a == anchor) {
                    record.anchors.remove(pos);
                }
            }
            Command::RemoveAnchor { anchor, index } => {
                insert_at(&mut record.anchors, *index, anchor.clone());
            }
            Command::ReplaceAnchor { index, before, .. } => {
                let Some(found) = record.anchors.get_mut(*index) else {
                    return Err(index_out_of_range("anchor", *index, record.anchors.len()));
                };
                *found = before.clone();
            }
            Command::AddProportionBand { band } => {
                record
                    .style_fingerprint
                    .proportion_bands
                    .retain(|b| b.metric != band.metric);
            }
            Command::RemoveProportionBand { band, index } => {
                insert_at(
                    &mut record.style_fingerprint.proportion_bands,
                    *index,
                    band.clone(),
                );
            }
            Command::ReplaceProportionBand {
                metric,
                before,
                after,
            } => {
                let Some(found) = record
                    .style_fingerprint
                    .proportion_bands
                    .iter_mut()
                    .find(|b| **b == *after)
                else {
                    return Err(missing("missing_band", "proportion band", metric));
                };
                *found = before.clone();
            }
            Command::AddRegisterBand { band } => {
                record
                    .style_fingerprint
                    .register_bands
                    .retain(|b| b.metric != band.metric);
            }
            Command::RemoveRegisterBand { band, index } => {
                insert_at(
                    &mut record.style_fingerprint.register_bands,
                    *index,
                    band.clone(),
                );
            }
            Command::ReplaceRegisterBand {
                metric,
                before,
                after,
            } => {
                let Some(found) = record
                    .style_fingerprint
                    .register_bands
                    .iter_mut()
                    .find(|b| **b == *after)
                else {
                    return Err(missing("missing_band", "register band", metric));
                };
                *found = before.clone();
            }
            Command::AddPaletteColour { colour } => {
                record
                    .style_fingerprint
                    .palette
                    .retain(|c| c.role != colour.role);
            }
            Command::RemovePaletteColour { colour, index } => {
                insert_at(
                    &mut record.style_fingerprint.palette,
                    *index,
                    colour.clone(),
                );
            }
            Command::ReplacePaletteColour {
                role,
                before,
                after,
            } => {
                let Some(found) = record
                    .style_fingerprint
                    .palette
                    .iter_mut()
                    .find(|c| **c == *after)
                else {
                    return Err(missing("missing_colour", "palette colour", role));
                };
                *found = before.clone();
            }
            Command::AddRenderingMarker { marker, index } => {
                let markers = &mut record.style_fingerprint.rendering_markers;
                if markers.get(*index) == Some(marker) {
                    markers.remove(*index);
                }
            }
            Command::RemoveRenderingMarker { marker, index } => {
                insert_at(
                    &mut record.style_fingerprint.rendering_markers,
                    *index,
                    marker.clone(),
                );
            }
            Command::AddAuthorityRef { refr } => {
                if let Some(pos) = record.authority_refs.iter().rposition(|r| r == refr) {
                    record.authority_refs.remove(pos);
                }
            }
            Command::RemoveAuthorityRef { refr, index } => {
                insert_at(&mut record.authority_refs, *index, refr.clone());
            }
            Command::ReplaceAuthorityRef { index, before, .. } => {
                let Some(found) = record.authority_refs.get_mut(*index) else {
                    return Err(index_out_of_range(
                        "authority ref",
                        *index,
                        record.authority_refs.len(),
                    ));
                };
                *found = before.clone();
            }
            Command::AppendChainEntry { entry } => {
                let Some(last) = record.keeper_chain.last() else {
                    return Err(EditorError::new(
                        "stack_out_of_order",
                        "keeper chain is empty; the appended entry is not on top",
                    ));
                };
                if last != entry {
                    return Err(EditorError::new(
                        "stack_out_of_order",
                        "keeper chain head is not the appended entry",
                    ));
                }
                record.keeper_chain.pop();
            }
            Command::Composite { commands, .. } => {
                for command in commands.iter().rev() {
                    command.revert(doc)?;
                }
            }
        }
        Ok(())
    }
}

impl Command {
    /// Builds the remove-invariant command for `name`,
    /// capturing the invariant and its index as before-values.
    ///
    /// # Errors
    /// Returns `missing_invariant` when `name` is absent.
    pub fn remove_invariant(doc: &Document, name: &str) -> Result<Command, EditorError> {
        let Some(index) = doc
            .record
            .identity_invariants
            .iter()
            .position(|i| i.name == name)
        else {
            return Err(missing("missing_invariant", "invariant", name));
        };
        Ok(Command::RemoveInvariant {
            invariant: doc.record.identity_invariants[index].clone(),
            index,
        })
    }

    /// Builds the replace-invariant command for `name`,
    /// capturing the current invariant as the before-value.
    ///
    /// # Errors
    /// Returns `missing_invariant` when `name` is absent.
    pub fn replace_invariant(
        doc: &Document,
        name: &str,
        after: Invariant,
    ) -> Result<Command, EditorError> {
        let Some(found) = doc
            .record
            .identity_invariants
            .iter()
            .find(|i| i.name == name)
        else {
            return Err(missing("missing_invariant", "invariant", name));
        };
        Ok(Command::ReplaceInvariant {
            name: name.to_string(),
            before: found.clone(),
            after,
        })
    }

    /// Builds the remove-anchor command for the anchor at
    /// `index`, capturing it as the before-value.
    ///
    /// # Errors
    /// Returns `index_out_of_range` when `index` is absent.
    pub fn remove_anchor(doc: &Document, index: usize) -> Result<Command, EditorError> {
        let Some(anchor) = doc.record.anchors.get(index) else {
            return Err(index_out_of_range(
                "anchor",
                index,
                doc.record.anchors.len(),
            ));
        };
        Ok(Command::RemoveAnchor {
            anchor: anchor.clone(),
            index,
        })
    }

    /// Builds the replace-anchor command for the anchor at
    /// `index`, capturing the current anchor as before-value.
    ///
    /// # Errors
    /// Returns `index_out_of_range` when `index` is absent.
    pub fn replace_anchor(
        doc: &Document,
        index: usize,
        after: Anchor,
    ) -> Result<Command, EditorError> {
        let Some(found) = doc.record.anchors.get(index) else {
            return Err(index_out_of_range(
                "anchor",
                index,
                doc.record.anchors.len(),
            ));
        };
        Ok(Command::ReplaceAnchor {
            index,
            before: found.clone(),
            after,
        })
    }

    /// Builds the remove-proportion-band command for
    /// `metric`, capturing the band and its index.
    ///
    /// # Errors
    /// Returns `missing_band` when `metric` is absent.
    pub fn remove_proportion_band(doc: &Document, metric: &str) -> Result<Command, EditorError> {
        let bands = &doc.record.style_fingerprint.proportion_bands;
        let Some(index) = bands.iter().position(|b| b.metric == metric) else {
            return Err(missing("missing_band", "proportion band", metric));
        };
        Ok(Command::RemoveProportionBand {
            band: bands[index].clone(),
            index,
        })
    }

    /// Builds the replace-proportion-band command for
    /// `metric`, capturing the current band as before-value.
    ///
    /// # Errors
    /// Returns `missing_band` when `metric` is absent.
    pub fn replace_proportion_band(
        doc: &Document,
        metric: &str,
        after: ProportionBand,
    ) -> Result<Command, EditorError> {
        let Some(found) = doc
            .record
            .style_fingerprint
            .proportion_bands
            .iter()
            .find(|b| b.metric == metric)
        else {
            return Err(missing("missing_band", "proportion band", metric));
        };
        Ok(Command::ReplaceProportionBand {
            metric: metric.to_string(),
            before: found.clone(),
            after,
        })
    }

    /// Builds the remove-register-band command for `metric`,
    /// capturing the band and its index.
    ///
    /// # Errors
    /// Returns `missing_band` when `metric` is absent.
    pub fn remove_register_band(doc: &Document, metric: &str) -> Result<Command, EditorError> {
        let bands = &doc.record.style_fingerprint.register_bands;
        let Some(index) = bands.iter().position(|b| b.metric == metric) else {
            return Err(missing("missing_band", "register band", metric));
        };
        Ok(Command::RemoveRegisterBand {
            band: bands[index].clone(),
            index,
        })
    }

    /// Builds the replace-register-band command for `metric`,
    /// capturing the current band as before-value.
    ///
    /// # Errors
    /// Returns `missing_band` when `metric` is absent.
    pub fn replace_register_band(
        doc: &Document,
        metric: &str,
        after: ProportionBand,
    ) -> Result<Command, EditorError> {
        let Some(found) = doc
            .record
            .style_fingerprint
            .register_bands
            .iter()
            .find(|b| b.metric == metric)
        else {
            return Err(missing("missing_band", "register band", metric));
        };
        Ok(Command::ReplaceRegisterBand {
            metric: metric.to_string(),
            before: found.clone(),
            after,
        })
    }

    /// Builds the remove-palette-colour command for `role`,
    /// capturing the colour and its index.
    ///
    /// # Errors
    /// Returns `missing_colour` when `role` is absent.
    pub fn remove_palette_colour(doc: &Document, role: &str) -> Result<Command, EditorError> {
        let palette = &doc.record.style_fingerprint.palette;
        let Some(index) = palette.iter().position(|c| c.role == role) else {
            return Err(missing("missing_colour", "palette colour", role));
        };
        Ok(Command::RemovePaletteColour {
            colour: palette[index].clone(),
            index,
        })
    }

    /// Builds the replace-palette-colour command for `role`,
    /// capturing the current colour as the before-value.
    ///
    /// # Errors
    /// Returns `missing_colour` when `role` is absent.
    pub fn replace_palette_colour(
        doc: &Document,
        role: &str,
        after: PaletteColour,
    ) -> Result<Command, EditorError> {
        let Some(found) = doc
            .record
            .style_fingerprint
            .palette
            .iter()
            .find(|c| c.role == role)
        else {
            return Err(missing("missing_colour", "palette colour", role));
        };
        Ok(Command::ReplacePaletteColour {
            role: role.to_string(),
            before: found.clone(),
            after,
        })
    }

    /// Builds the remove-rendering-marker command for the
    /// marker at `index`, capturing it as the before-value.
    ///
    /// # Errors
    /// Returns `index_out_of_range` when `index` is absent.
    pub fn remove_rendering_marker(doc: &Document, index: usize) -> Result<Command, EditorError> {
        let markers = &doc.record.style_fingerprint.rendering_markers;
        let Some(marker) = markers.get(index) else {
            return Err(index_out_of_range("rendering marker", index, markers.len()));
        };
        Ok(Command::RemoveRenderingMarker {
            marker: marker.clone(),
            index,
        })
    }

    /// Builds the remove-authority-ref command for the ref at
    /// `index`, capturing it as the before-value.
    ///
    /// # Errors
    /// Returns `index_out_of_range` when `index` is absent.
    pub fn remove_authority_ref(doc: &Document, index: usize) -> Result<Command, EditorError> {
        let Some(refr) = doc.record.authority_refs.get(index) else {
            return Err(index_out_of_range(
                "authority ref",
                index,
                doc.record.authority_refs.len(),
            ));
        };
        Ok(Command::RemoveAuthorityRef {
            refr: refr.clone(),
            index,
        })
    }

    /// Builds the replace-authority-ref command for the ref
    /// at `index`, capturing the current ref as before-value.
    ///
    /// # Errors
    /// Returns `index_out_of_range` when `index` is absent.
    pub fn replace_authority_ref(
        doc: &Document,
        index: usize,
        after: AuthorityRef,
    ) -> Result<Command, EditorError> {
        let Some(found) = doc.record.authority_refs.get(index) else {
            return Err(index_out_of_range(
                "authority ref",
                index,
                doc.record.authority_refs.len(),
            ));
        };
        Ok(Command::ReplaceAuthorityRef {
            index,
            before: found.clone(),
            after,
        })
    }
}

//! `generation-record/1` — the uniform generation provenance
//! block (dual-usability rewrite #8, Owner ruling 2026-12-01).
//!
//! Every generated artefact's record carries this block, in the
//! same shape at every seat (lumen here; torogao's gen-broker
//! sidecar carries the identical block): the model identities
//! and their pinned hashes, the workflow identity and hash, the
//! seed, the full effective parameter set, the artefacts with
//! their hashes, and the reproducibility statement — the class
//! the seat can honestly claim, with the non-deterministic
//! residue named on the artefact itself instead of implied by
//! the system. A generation is inspectable and re-runnable to
//! the limit its seat allows, from this block alone.
//!
//! [`verify_manifest`] is the verification half: it re-checks a
//! written manifest against the admitted checkpoint hash, the
//! workflow template's own hash, and the output bytes on disk,
//! and refuses by name — a tampered model hash is caught here,
//! not discovered downstream.

use serde_json::{Value, json};

use crate::generation::admission::sha256_bytes;

/// The uniform record format name, carried on every block.
pub const RECORD_FORMAT: &str = "generation-record/1";

/// The inputs to one provenance block. `models` and `artefacts`
/// are pre-shaped JSON arrays: models carry
/// `{id, role, version, sha256}` (sha256 is the pinned hash of
/// the model's bytes; `null` only where the seat cannot see the
/// bytes, which the residue then names), artefacts carry
/// `{name, kind, sha256, bytes}`.
pub struct Block {
    /// The seat that produced the artefact (`lumen` here).
    pub seat: &'static str,
    /// Every model the generation touched, primary first.
    pub models: Value,
    /// The workflow's name of record (the template identity).
    pub workflow_id: String,
    /// The workflow's pinned hash (the template's own SHA-256).
    pub workflow_sha256: String,
    /// The resolved seed the generation ran under.
    pub seed: u64,
    /// The full effective parameter set the generation ran with.
    pub parameters: Value,
    /// The reproducibility class (see [`reproducibility`]).
    pub reproducibility_class: &'static str,
    /// The named non-deterministic residue, if any.
    pub residue: Option<String>,
    /// The lane of origin, stamped from the active profile.
    pub origin_lane: String,
    /// The content class, stamped from the active profile.
    pub content_label: &'static str,
    /// The artefacts the generation produced, with hashes.
    pub artefacts: Value,
}

/// The reproducibility statement for a backend kind: the class
/// the seat can honestly claim and the residue that bounds it.
/// This is derived from the backend that actually ran, never
/// asserted per call site — an unclassified backend gets no
/// re-run claim at all.
pub fn reproducibility(backend_kind: &str) -> (&'static str, Option<String>) {
    match backend_kind {
        "comfyui" => (
            "external_engine",
            Some(
                "sampling runs in the external ComfyUI engine process; its GPU \
                 kernels are not bit-deterministic across devices or driver \
                 versions, so a re-run from this record reproduces the \
                 generation only on the same engine build and device — the \
                 record pins the model, the workflow, the seed and the full \
                 parameter set, and the manifest's backend block records the \
                 engine version and device that ran"
                    .to_string(),
            ),
        ),
        other => (
            "unclassified",
            Some(format!(
                "backend kind {other:?} carries no reproducibility \
                 classification; the seat makes no re-run claim for this \
                 artefact"
            )),
        ),
    }
}

/// Build the uniform provenance block as JSON — the exact value
/// the manifest carries under `provenance`.
pub fn block(input: &Block) -> Value {
    json!({
        "record": RECORD_FORMAT,
        "seat": input.seat,
        "models": input.models,
        "workflow": {
            "id": input.workflow_id,
            "sha256": input.workflow_sha256,
        },
        "seed": input.seed,
        "parameters": input.parameters,
        "reproducibility": {
            "class": input.reproducibility_class,
            "residue": input.residue,
        },
        "origin_lane": input.origin_lane,
        "content_label": input.content_label,
        "artefacts": input.artefacts,
    })
}

/// Re-check a written manifest's provenance against the
/// admitted checkpoint hash, the workflow template's own hash,
/// and the output bytes on disk. Every refusal names the field
/// that failed, so a tampered record is caught by name.
pub fn verify_manifest(
    manifest: &Value,
    admitted_model_sha256: &str,
    template_sha256: &str,
) -> Result<(), String> {
    let provenance = manifest
        .get("provenance")
        .ok_or("provenance: manifest carries no generation-record/1 block")?;
    if provenance["record"] != RECORD_FORMAT {
        return Err(format!(
            "provenance.record: expected {RECORD_FORMAT:?}, found {:?}",
            provenance["record"]
        ));
    }
    let recorded_model = provenance["models"][0]["sha256"]
        .as_str()
        .ok_or("provenance.models[0].sha256: no model hash recorded")?;
    if manifest["model"]["sha256"] != provenance["models"][0]["sha256"] {
        return Err(
            "provenance.models[0].sha256 does not match the manifest's model.sha256".to_string(),
        );
    }
    if recorded_model != admitted_model_sha256 {
        return Err(format!(
            "provenance.models[0].sha256 does not match the admitted \
             checkpoint sha256 ({recorded_model} != {admitted_model_sha256})"
        ));
    }
    if provenance["workflow"]["sha256"] != template_sha256
        || manifest["template"]["sha256"] != template_sha256
    {
        return Err(
            "provenance.workflow.sha256 does not match the workflow template's sha256".to_string(),
        );
    }
    if provenance["seed"] != manifest["parameters"]["seed"] {
        return Err("provenance.seed does not match the manifest's parameters.seed".to_string());
    }
    let output_path = manifest["output"]["path"]
        .as_str()
        .ok_or("output.path: no output path recorded")?;
    let bytes = std::fs::read(output_path)
        .map_err(|e| format!("output.path: cannot read the recorded output: {e}"))?;
    let actual = sha256_bytes(&bytes);
    if actual != manifest["output"]["sha256"]
        || provenance["artefacts"][0]["sha256"] != manifest["output"]["sha256"]
    {
        return Err(format!(
            "output.sha256 does not match the output bytes on disk ({actual})"
        ));
    }
    Ok(())
}

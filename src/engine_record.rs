//! `engine-session/1`: the session record format for the
//! `engine_*` tools (dual-usability rewrite #11, census L11).
//!
//! Engine sessions are stateful and, until this format, ephemeral:
//! the calls that directed a session left no artefact. A session
//! record freezes one session's direction as data — every logged
//! call with its arguments and its evaluated-state outcome, the
//! rig and clip documents the session ran on (pinned by canonical
//! SHA-256), and the final evaluated state — so the record is
//! inspectable without a live session and replayable against the
//! deterministic evaluator (`crate::engine::eval::EngineSession`).
//!
//! Replay contract: calls are re-applied in sequence order to a
//! fresh evaluator session built from the embedded documents.
//! Every mutation's resulting pose hash and every query's observed
//! pose hash must equal the recorded outcome, and the final state
//! must equal the record's `final_state` (frame, pose hash, and
//! canonical pose body). Any mismatch is a typed refusal, never a
//! partial success.
//!
//! The one non-replayable call is `engine_deliver_asset`: its
//! canon gate verdict and its append to the project delivery
//! ledger (`engine/deliveries.jsonl`) are external state, so the
//! call is provenance-logged with its full arguments and gate
//! outcome and skipped by replay. The skip is named per record in
//! the record's `residue` (and in the replay report), never
//! silently. A delivery does not alter the evaluated pose, so a
//! record carrying deliveries still reproduces its final
//! evaluated state exactly.
//!
//! Integrity: `record_sha256` is the SHA-256 of the canonical
//! form of the whole record with `record_sha256` itself blanked
//! (the estate canonical JSON writer, `crate::engine::canonical`).
//! Embedded documents carry their own canonical SHA-256, checked
//! against the session head and the call outcomes at replay. An
//! altered argument therefore refuses by hash before any call is
//! re-applied.
//!
//! The record-surface tools (`engine_session_freeze`,
//! `engine_session_replay`) are not themselves logged calls: a
//! freeze produces the record, so logging it would be
//! self-referential.

#![forbid(unsafe_code)]

use crate::engine::canonical::{sha256_hex, to_canonical_json};
use crate::engine::eval::EngineSession;
use crate::engine::rig::Rig;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The format tag every session record carries.
pub const FORMAT: &str = "engine-session/1";

/// Maximum calls one session log carries. A session's frames are
/// bounded by the clip format (0..=36000) and each step call
/// advances at least one frame, but seeks and queries are cheap
/// to repeat; this bound keeps a record a reviewable artefact,
/// not a stream. The server refuses further logged calls with
/// `LMN-RECORD-FULL` rather than growing past it.
pub const CALLS_MAX: usize = 100_000;

/// Maximum clip documents embedded in one record. The evaluator
/// itself caps live clips per session (`SESSION_CLIPS_MAX`), so
/// this bound is headroom, never the operative limit.
pub const CLIP_DOCUMENTS_MAX: usize = 128;

/// Largest record `replay` accepts, in bytes. A maximal record
/// (CALLS_MAX small entries plus CLIP_DOCUMENTS_MAX documents) is
/// far below this; the bound exists so a hostile or stray file is
/// refused before it is parsed.
pub const RECORD_BYTES_MAX: usize = 64 * 1024 * 1024;

/// A typed session-record refusal: a stable `LMN-RECORD-*` /
/// `LMN-REPLAY-*` code plus a bounded human-readable message,
/// mirroring `crate::engine::eval::EvalError`'s shape so the tool
/// layer can surface both the same way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordError {
    code: &'static str,
    message: String,
}

impl RecordError {
    /// Builds a refusal with a stable code.
    pub fn new(code: &'static str, message: impl Into<String>) -> RecordError {
        RecordError {
            code,
            message: message.into(),
        }
    }

    /// The stable refusal code (e.g. `LMN-RECORD-HASH`).
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// The human-readable refusal detail.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for RecordError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for RecordError {}

/// SHA-256 of a document's canonical form: the identity every
/// embedded document is pinned by.
pub fn document_sha256(document: &Value) -> String {
    sha256_hex(to_canonical_json(document).as_bytes())
}

/// The record hash: SHA-256 of the canonical form of the whole
/// record with `record_sha256` blanked.
fn record_sha256(record: &SessionRecord) -> Result<String, RecordError> {
    let mut value = serde_json::to_value(record).map_err(|e| {
        RecordError::new("LMN-RECORD-FORMAT", format!("record not serializable: {e}"))
    })?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| RecordError::new("LMN-RECORD-FORMAT", "record is not a JSON object"))?;
    object.insert("record_sha256".to_string(), Value::String(String::new()));
    Ok(sha256_hex(to_canonical_json(&value).as_bytes()))
}

/// Why one logged call cannot be replayed, worded for the record.
/// One wording, computed by both freeze and replay, so a stored
/// residue and a replayed residue can be compared exactly.
fn delivery_residue(seq: u64) -> String {
    format!(
        "call seq {seq} (engine_deliver_asset) is provenance-logged, not replayed: \
         the canon gate verdict and the engine/deliveries.jsonl ledger append are \
         external state; the delivery does not alter the evaluated pose"
    )
}

/// One frozen session record (`engine-session/1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionRecord {
    /// Format tag: always [`FORMAT`].
    pub format: String,
    /// Session identity: the registry id it ran under, the rig it
    /// opened, and that rig document's canonical SHA-256.
    pub session: SessionHead,
    /// The documents the session ran on, embedded so the record
    /// replays without the project tree.
    pub documents: Documents,
    /// Every logged call, in order, `seq` from 1.
    pub calls: Vec<CallEntry>,
    /// The evaluated state at freeze time.
    pub final_state: FinalState,
    /// Per-record determinism residue: what replay skips and why,
    /// named for this record's calls. Empty when the record
    /// replays exactly end to end.
    pub residue: Vec<String>,
    /// SHA-256 of the canonical record with this field blanked.
    pub record_sha256: String,
}

/// Session identity block of a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionHead {
    /// Registry session id the session ran under. Identity data
    /// only: replay runs under a fresh session and never reuses
    /// the id.
    pub session_id: u64,
    /// Project-relative rig path the session opened.
    pub rig_path: String,
    /// Canonical SHA-256 of the embedded rig document.
    pub rig_sha256: String,
    /// The rig's declared name.
    pub rig_name: String,
}

/// Documents embedded in a record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Documents {
    /// The rig document (`lumen-rig/1`), as parsed JSON.
    pub rig: Value,
    /// Clip documents loaded into the session, in load order.
    pub clips: Vec<ClipDocument>,
}

/// One embedded clip document with its identities.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClipDocument {
    /// Project-relative path the clip was loaded from.
    pub path: String,
    /// Canonical SHA-256 of `document`: how call arguments refer
    /// to this document.
    pub sha256: String,
    /// The freeze hash the document itself records, when frozen.
    pub freeze_sha256: Option<String>,
    /// The freeze hash computed over the document's canonical
    /// form (the identity `engine_clip_load` reports).
    pub computed_sha256: String,
    /// The clip document (`torogao-motion-clip/2`), as parsed JSON.
    pub document: Value,
}

/// One logged call against the session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CallEntry {
    /// Sequence number, from 1, gapless.
    pub seq: u64,
    /// The tool name (`engine_step`, `engine_pose`, ...).
    pub tool: String,
    /// The call's arguments, as received (including `session_id`).
    pub args: Value,
    /// The evaluated-state outcome: `frame` and `pose_hash` after
    /// the call, plus tool-specific evidence (a clip load's freeze
    /// hash, a delivery's provenance, a capture's snapshot hash).
    pub outcome: Value,
}

/// The evaluated state a record froze at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FinalState {
    /// The session's frame at freeze time.
    pub frame: i64,
    /// SHA-256 of the canonical pose at `frame`.
    pub pose_hash: String,
    /// The canonical pose serialization itself (the
    /// `engine_capture` artefact), so the final state is
    /// inspectable without replaying.
    pub canonical: String,
}

/// The in-memory log the server accumulates against one live
/// session. The tool layer pushes one entry per engine call as
/// the call is served; `freeze` seals the log into a
/// [`SessionRecord`].
#[derive(Debug, Clone)]
pub struct SessionLog {
    session_id: u64,
    rig_path: String,
    rig_name: String,
    rig_document: Value,
    clips: Vec<ClipDocument>,
    calls: Vec<CallEntry>,
}

impl SessionLog {
    /// Opens a log for a session that has just opened on the rig
    /// document (as parsed JSON). The rig's canonical SHA-256 is
    /// computed here and is the identity the head pins.
    pub fn new(session_id: u64, rig_path: &str, rig_name: &str, rig_document: Value) -> SessionLog {
        SessionLog {
            session_id,
            rig_path: rig_path.to_string(),
            rig_name: rig_name.to_string(),
            rig_document,
            clips: Vec::new(),
            calls: Vec::new(),
        }
    }

    /// Registers a clip document a successful `engine_clip_load`
    /// brought into the session, so later calls can refer to it
    /// and replay can rebuild it. Documents are deduplicated by
    /// canonical SHA-256: reloading the same document registers
    /// it once.
    pub fn add_clip_document(
        &mut self,
        path: &str,
        document: Value,
        freeze_sha256: Option<String>,
        computed_sha256: String,
    ) -> Result<(), RecordError> {
        let sha256 = document_sha256(&document);
        if self.clips.iter().any(|c| c.sha256 == sha256) {
            return Ok(());
        }
        if self.clips.len() >= CLIP_DOCUMENTS_MAX {
            return Err(RecordError::new(
                "LMN-RECORD-FULL",
                format!("session record already embeds {CLIP_DOCUMENTS_MAX} clip documents"),
            ));
        }
        self.clips.push(ClipDocument {
            path: path.to_string(),
            sha256,
            freeze_sha256,
            computed_sha256,
            document,
        });
        Ok(())
    }

    /// Appends one served call. `seq` is assigned here, gapless
    /// from 1. Refuses with `LMN-RECORD-FULL` past [`CALLS_MAX`]:
    /// the log is a bounded artefact, and the refusal surfaces
    /// before the caller is told the call succeeded.
    pub fn push(&mut self, tool: &str, args: Value, outcome: Value) -> Result<(), RecordError> {
        if tool.is_empty() {
            return Err(RecordError::new(
                "LMN-RECORD-FORMAT",
                "logged tool name is empty",
            ));
        }
        if self.calls.len() >= CALLS_MAX {
            return Err(RecordError::new(
                "LMN-RECORD-FULL",
                format!("session log already carries {CALLS_MAX} calls"),
            ));
        }
        let seq = self.calls.len() as u64 + 1;
        self.calls.push(CallEntry {
            seq,
            tool: tool.to_string(),
            args,
            outcome,
        });
        Ok(())
    }

    /// The calls logged so far, in order.
    pub fn calls(&self) -> &[CallEntry] {
        &self.calls
    }

    /// Seals the log into a record frozen at `final_state`:
    /// computes the per-record residue and the record hash. The
    /// log itself is unchanged and can keep serving (a session
    /// may be frozen more than once; each freeze is its own
    /// artefact).
    pub fn freeze(&self, final_state: FinalState) -> Result<SessionRecord, RecordError> {
        let residue: Vec<String> = self
            .calls
            .iter()
            .filter(|c| c.tool == "engine_deliver_asset")
            .map(|c| delivery_residue(c.seq))
            .collect();
        let mut record = SessionRecord {
            format: FORMAT.to_string(),
            session: SessionHead {
                session_id: self.session_id,
                rig_path: self.rig_path.clone(),
                rig_sha256: document_sha256(&self.rig_document),
                rig_name: self.rig_name.clone(),
            },
            documents: Documents {
                rig: self.rig_document.clone(),
                clips: self.clips.clone(),
            },
            calls: self.calls.clone(),
            final_state,
            residue,
            record_sha256: String::new(),
        };
        record.record_sha256 = record_sha256(&record)?;
        Ok(record)
    }
}

/// The outcome of a successful replay: what was re-applied, what
/// was verified, what was skipped, and the reproduced final
/// state. Divergence is an `Err`, so a report's
/// `matches_record` is always true — the field exists so the
/// artefact states the verdict in data, not by implication.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplayReport {
    /// The recorded session id (identity data from the head).
    pub session_id: u64,
    /// Total logged calls in the record.
    pub calls_total: usize,
    /// Mutating calls re-applied to the evaluator (clip loads,
    /// seeks, steps).
    pub calls_replayed: usize,
    /// Calls whose recorded outcome was checked against the
    /// replayed state (opens, queries, status, close).
    pub calls_verified: usize,
    /// Calls skipped as non-replayable (deliveries).
    pub calls_skipped: usize,
    /// The residue, recomputed during replay; verified equal to
    /// the record's stored residue.
    pub residue: Vec<String>,
    /// The reproduced final frame.
    pub final_frame: i64,
    /// The reproduced final pose hash.
    pub final_pose_hash: String,
    /// Always true on a returned report (divergence is an `Err`).
    pub matches_record: bool,
}

/// Reads a call outcome's evaluated-state evidence
/// (`frame`, `pose_hash`).
fn outcome_state(entry: &CallEntry) -> Result<(i64, &str), RecordError> {
    let frame = entry.outcome.get("frame").and_then(Value::as_i64);
    let pose_hash = entry.outcome.get("pose_hash").and_then(Value::as_str);
    match (frame, pose_hash) {
        (Some(frame), Some(pose_hash)) => Ok((frame, pose_hash)),
        _ => Err(RecordError::new(
            "LMN-RECORD-FORMAT",
            format!(
                "call seq {} ({}) outcome carries no frame/pose_hash evidence",
                entry.seq, entry.tool
            ),
        )),
    }
}

/// Checks the replayed session's current state against one
/// call's recorded outcome.
fn verify_state(session: &EngineSession, entry: &CallEntry) -> Result<(), RecordError> {
    let (frame, pose_hash) = outcome_state(entry)?;
    let pose = session.pose();
    if pose.frame != frame || pose.hash() != pose_hash {
        return Err(RecordError::new(
            "LMN-REPLAY-DIVERGED",
            format!(
                "call seq {} ({}): recorded frame {frame} pose {pose_hash}, \
                 replayed frame {} pose {}",
                entry.seq,
                entry.tool,
                pose.frame,
                pose.hash()
            ),
        ));
    }
    Ok(())
}

/// Replays a record (its serialized bytes) against a fresh
/// deterministic evaluator session and verifies every recorded
/// outcome plus the final state. See the module docs for the
/// contract and the delivery residue.
pub fn replay(bytes: &[u8]) -> Result<ReplayReport, RecordError> {
    if bytes.len() > RECORD_BYTES_MAX {
        return Err(RecordError::new(
            "LMN-RECORD-FORMAT",
            format!(
                "record is {} bytes; limit is {RECORD_BYTES_MAX}",
                bytes.len()
            ),
        ));
    }
    let value: Value = serde_json::from_slice(bytes).map_err(|e| {
        RecordError::new(
            "LMN-RECORD-FORMAT",
            format!("record is not valid JSON: {e}"),
        )
    })?;
    if value.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(RecordError::new(
            "LMN-RECORD-FORMAT",
            format!("record format is not {FORMAT}"),
        ));
    }
    let record: SessionRecord = serde_json::from_value(value).map_err(|e| {
        RecordError::new("LMN-RECORD-FORMAT", format!("record does not parse: {e}"))
    })?;
    if record_sha256(&record)? != record.record_sha256 {
        return Err(RecordError::new(
            "LMN-RECORD-HASH",
            "record_sha256 does not match the record's canonical form",
        ));
    }
    if document_sha256(&record.documents.rig) != record.session.rig_sha256 {
        return Err(RecordError::new(
            "LMN-RECORD-DOCUMENT",
            "embedded rig document does not match the session head's rig_sha256",
        ));
    }
    for clip in &record.documents.clips {
        if document_sha256(&clip.document) != clip.sha256 {
            return Err(RecordError::new(
                "LMN-RECORD-DOCUMENT",
                format!(
                    "embedded clip document {} does not match its recorded sha256",
                    clip.path
                ),
            ));
        }
    }
    let rig_bytes = serde_json::to_vec(&record.documents.rig).map_err(|e| {
        RecordError::new(
            "LMN-RECORD-FORMAT",
            format!("rig document not serializable: {e}"),
        )
    })?;
    let rig = Rig::parse(&rig_bytes).map_err(|e| {
        RecordError::new(
            "LMN-REPLAY-REFUSED",
            format!(
                "recorded rig refuses to parse: {}: {}",
                e.code(),
                e.message()
            ),
        )
    })?;
    let mut session = EngineSession::new(rig);
    let mut replayed = 0usize;
    let mut verified = 0usize;
    let mut skipped = 0usize;
    let mut residue: Vec<String> = Vec::new();
    let mut closed = false;
    for (index, entry) in record.calls.iter().enumerate() {
        if closed {
            return Err(RecordError::new(
                "LMN-RECORD-FORMAT",
                format!("call seq {} follows the session close", entry.seq),
            ));
        }
        let expected_seq = index as u64 + 1;
        if entry.seq != expected_seq {
            return Err(RecordError::new(
                "LMN-RECORD-FORMAT",
                format!(
                    "call seq {} out of order; expected {expected_seq}",
                    entry.seq
                ),
            ));
        }
        match entry.tool.as_str() {
            "engine_session_open" => {
                if index != 0 {
                    return Err(RecordError::new(
                        "LMN-RECORD-FORMAT",
                        format!(
                            "engine_session_open at seq {} is not the first call",
                            entry.seq
                        ),
                    ));
                }
                let rig_path = entry.args.get("rig_path").and_then(Value::as_str);
                if rig_path != Some(record.session.rig_path.as_str()) {
                    return Err(RecordError::new(
                        "LMN-REPLAY-DIVERGED",
                        format!(
                            "call seq {}: recorded rig_path {rig_path:?} does not match \
                             the session head {:?}",
                            entry.seq, record.session.rig_path
                        ),
                    ));
                }
                verify_state(&session, entry)?;
                verified += 1;
            }
            "engine_clip_load" => {
                let sha = entry
                    .args
                    .get("sha256")
                    .and_then(Value::as_str)
                    .ok_or_else(|| {
                        RecordError::new(
                            "LMN-RECORD-FORMAT",
                            format!(
                                "call seq {} clip load carries no document sha256",
                                entry.seq
                            ),
                        )
                    })?;
                let document = record
                    .documents
                    .clips
                    .iter()
                    .find(|c| c.sha256 == sha)
                    .ok_or_else(|| {
                        RecordError::new(
                            "LMN-RECORD-DOCUMENT",
                            format!(
                                "call seq {} refers to unembedded clip document {sha}",
                                entry.seq
                            ),
                        )
                    })?;
                let clip_bytes = serde_json::to_vec(&document.document).map_err(|e| {
                    RecordError::new(
                        "LMN-RECORD-FORMAT",
                        format!("clip document not serializable: {e}"),
                    )
                })?;
                let clip = session.load_clip(&clip_bytes).map_err(|e| {
                    RecordError::new(
                        "LMN-REPLAY-REFUSED",
                        format!(
                            "call seq {} clip load refuses on replay: {}: {}",
                            entry.seq,
                            e.code(),
                            e.message()
                        ),
                    )
                })?;
                let recorded_freeze = entry.outcome.get("freeze_sha256").and_then(Value::as_str);
                if recorded_freeze != Some(clip.computed_sha256.as_str()) {
                    return Err(RecordError::new(
                        "LMN-REPLAY-DIVERGED",
                        format!(
                            "call seq {}: recorded freeze hash {recorded_freeze:?}, \
                             replayed {}",
                            entry.seq, clip.computed_sha256
                        ),
                    ));
                }
                verify_state(&session, entry)?;
                replayed += 1;
            }
            "engine_seek" => {
                let frame = entry
                    .args
                    .get("frame")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| {
                        RecordError::new(
                            "LMN-RECORD-FORMAT",
                            format!("call seq {} seek carries no frame", entry.seq),
                        )
                    })?;
                session.seek(frame).map_err(|e| {
                    RecordError::new(
                        "LMN-REPLAY-REFUSED",
                        format!(
                            "call seq {} seek refuses on replay: {}: {}",
                            entry.seq,
                            e.code(),
                            e.message()
                        ),
                    )
                })?;
                verify_state(&session, entry)?;
                replayed += 1;
            }
            "engine_step" => {
                let frames = entry
                    .args
                    .get("frames")
                    .and_then(Value::as_i64)
                    .unwrap_or(1);
                session.step(frames).map_err(|e| {
                    RecordError::new(
                        "LMN-REPLAY-REFUSED",
                        format!(
                            "call seq {} step refuses on replay: {}: {}",
                            entry.seq,
                            e.code(),
                            e.message()
                        ),
                    )
                })?;
                verify_state(&session, entry)?;
                replayed += 1;
            }
            "engine_pose" | "engine_capture" | "engine_face_state" | "engine_session_status" => {
                verify_state(&session, entry)?;
                verified += 1;
            }
            "engine_deliver_asset" => {
                residue.push(delivery_residue(entry.seq));
                skipped += 1;
            }
            "engine_session_close" => {
                verify_state(&session, entry)?;
                verified += 1;
                closed = true;
            }
            other => {
                return Err(RecordError::new(
                    "LMN-RECORD-FORMAT",
                    format!("call seq {} names unknown logged tool {other:?}", entry.seq),
                ));
            }
        }
    }
    if residue != record.residue {
        return Err(RecordError::new(
            "LMN-REPLAY-DIVERGED",
            "replayed residue does not match the record's stored residue",
        ));
    }
    let pose = session.pose();
    if pose.frame != record.final_state.frame
        || pose.hash() != record.final_state.pose_hash
        || pose.canonical() != record.final_state.canonical
    {
        return Err(RecordError::new(
            "LMN-REPLAY-DIVERGED",
            format!(
                "final state: recorded frame {} pose {}, replayed frame {} pose {}",
                record.final_state.frame,
                record.final_state.pose_hash,
                pose.frame,
                pose.hash()
            ),
        ));
    }
    Ok(ReplayReport {
        session_id: record.session.session_id,
        calls_total: record.calls.len(),
        calls_replayed: replayed,
        calls_verified: verified,
        calls_skipped: skipped,
        residue,
        final_frame: pose.frame,
        final_pose_hash: pose.hash(),
        matches_record: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_RIG: &str = r#"{
      "format": "lumen-rig/1",
      "name": "record-test-mannequin",
      "nodes": [
        {"id": "root", "parent": null, "translation": [0.0, 0.0, 0.0]},
        {"id": "spine", "parent": "root", "translation": [0.0, 1.0, 0.0]}
      ],
      "parameters": [{"id": "bob", "default": [0.0, 0.0]}],
      "morphs": [],
      "sprites": []
    }"#;

    fn rig_value() -> Value {
        serde_json::from_str(TEST_RIG).expect("test rig is JSON")
    }

    fn state_outcome(session: &EngineSession) -> Value {
        let pose = session.pose();
        serde_json::json!({"frame": pose.frame, "pose_hash": pose.hash()})
    }

    /// Drives a real evaluator session and logs it the way the
    /// tool layer does: open, step, seek, pose query.
    fn driven_log() -> (SessionLog, EngineSession) {
        let rig = Rig::parse(TEST_RIG.as_bytes()).expect("test rig parses");
        let mut session = EngineSession::new(rig);
        let mut log = SessionLog::new(7, "rig.json", "record-test-mannequin", rig_value());
        log.push(
            "engine_session_open",
            serde_json::json!({"rig_path": "rig.json"}),
            state_outcome(&session),
        )
        .expect("log open");
        session.step(120).expect("step");
        log.push(
            "engine_step",
            serde_json::json!({"session_id": 7, "frames": 120}),
            state_outcome(&session),
        )
        .expect("log step");
        session.seek(31).expect("seek");
        log.push(
            "engine_seek",
            serde_json::json!({"session_id": 7, "frame": 31}),
            state_outcome(&session),
        )
        .expect("log seek");
        log.push(
            "engine_pose",
            serde_json::json!({"session_id": 7}),
            state_outcome(&session),
        )
        .expect("log pose");
        (log, session)
    }

    fn freeze_bytes(log: &SessionLog, session: &EngineSession) -> Vec<u8> {
        let pose = session.pose();
        let record = log
            .freeze(FinalState {
                frame: pose.frame,
                pose_hash: pose.hash(),
                canonical: pose.canonical(),
            })
            .expect("freeze");
        serde_json::to_vec(&record).expect("record serializes")
    }

    #[test]
    fn freeze_replay_roundtrip_reproduces_final_state() {
        let (log, session) = driven_log();
        let bytes = freeze_bytes(&log, &session);
        let report = replay(&bytes).expect("record replays");
        assert_eq!(report.session_id, 7);
        assert_eq!(report.calls_total, 4);
        assert_eq!(report.calls_replayed, 2, "step + seek re-applied");
        assert_eq!(report.calls_verified, 2, "open + pose verified");
        assert_eq!(report.calls_skipped, 0);
        assert!(
            report.residue.is_empty(),
            "no residue: {:?}",
            report.residue
        );
        assert_eq!(report.final_frame, 31);
        assert_eq!(report.final_pose_hash, session.pose().hash());
        assert!(report.matches_record);
    }

    #[test]
    fn tampered_argument_refuses_by_hash() {
        let (log, session) = driven_log();
        let bytes = freeze_bytes(&log, &session);
        let mut value: Value = serde_json::from_slice(&bytes).expect("record parses");
        // One altered argument: the step's frame count.
        value["calls"][1]["args"]["frames"] = serde_json::json!(121);
        let tampered = serde_json::to_vec(&value).expect("tampered serializes");
        let error = replay(&tampered).expect_err("tampered record refuses");
        assert_eq!(error.code(), "LMN-RECORD-HASH", "{error}");
    }

    #[test]
    fn wrong_format_refuses_by_name() {
        let error = replay(br#"{"format":"engine-session/0"}"#).expect_err("wrong format refuses");
        assert_eq!(error.code(), "LMN-RECORD-FORMAT", "{error}");
    }

    #[test]
    fn delivery_is_residue_named_and_final_state_still_reproduces() {
        let (mut log, session) = driven_log();
        log.push(
            "engine_deliver_asset",
            serde_json::json!({"session_id": 7, "source_path": "assets/atlas.png"}),
            serde_json::json!({"gate": "pass", "ledger_seq": 1}),
        )
        .expect("log delivery");
        let bytes = freeze_bytes(&log, &session);
        let value: Value = serde_json::from_slice(&bytes).expect("record parses");
        assert_eq!(value["residue"].as_array().expect("residue array").len(), 1);
        let report = replay(&bytes).expect("record with a delivery replays");
        assert_eq!(report.calls_skipped, 1);
        assert_eq!(report.residue.len(), 1);
        assert!(
            report.residue[0].contains("seq 5"),
            "residue names the call: {:?}",
            report.residue
        );
        assert_eq!(report.final_pose_hash, session.pose().hash());
    }

    #[test]
    fn removed_call_with_repaired_hash_diverges_by_name() {
        let (log, session) = driven_log();
        let bytes = freeze_bytes(&log, &session);
        let mut record: SessionRecord =
            serde_json::from_slice(&bytes).expect("record parses as the format");
        // Remove the seek (seq 3) and renumber, then repair the
        // record hash the documented way: the census mismatch
        // must still surface, as a state divergence (the pose
        // query that follows recorded the frame-31 state; the
        // replay now sits at frame 120).
        record.calls.remove(2);
        for (index, call) in record.calls.iter_mut().enumerate() {
            call.seq = index as u64 + 1;
        }
        record.record_sha256 = String::new();
        record.record_sha256 = record_sha256(&record).expect("repair hash");
        let repaired = serde_json::to_vec(&record).expect("repaired serializes");
        let error = replay(&repaired).expect_err("incomplete record refuses");
        assert_eq!(error.code(), "LMN-REPLAY-DIVERGED", "{error}");
    }
}

//! Typed, pre-mutation refusals for the graduated pipe tools.
//!
//! Codes are spelled once in PIPES.md §1 and reused by every
//! pipe; this enum carries those codes plus the ledger's
//! provenance codes. Payloads are byte-stable: variants carry
//! only sorted, owned data and serialize deterministically, so
//! the same refusal always renders identically (the lumen-canon
//! refusal discipline). Two codes are client-error additions of
//! this crate, named as such where they are defined (the
//! lumen-canon README A4 precedent): `chain_already_registered`
//! and `registry_unreadable` — PIPES.md names no refusal for a
//! duplicate registration or an unreadable registry file, and
//! silently succeeding is not an option.

use serde::Serialize;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "refusal", rename_all = "snake_case")]
pub enum PipeRefusal {
    /// Lane law: an nsfw record was offered to a Qompass pipe.
    LaneMismatch { detail: String },
    /// Lane law: unlabelled material defaults to the NSFW side.
    LaneUnclassified { detail: String },
    /// Genesis: a default was asked for before its state was
    /// confirmed or re-ruled (PIPES.md §3).
    DefaultsUnconfirmed { key: String },
    /// Genesis: the ledger has no entry under this key.
    UnknownDefault { key: String },
    /// Genesis: a ledger entry's recorded provenance does not
    /// resolve against the tree's own sources.
    ProvenanceUnverified { key: String, detail: String },
    /// Genesis: the ledger does not carry every profile item.
    LedgerIncomplete { missing: Vec<String> },
    /// Genesis: an append was attempted that would rewrite or
    /// reorder recorded history (the ledger is append-only).
    HistoryRewrite { key: String, detail: String },
    /// A document does not parse or does not validate.
    Malformed { detail: String },
    /// Canon: orphans in either direction, unresolved
    /// references, or id mismatches (PIPES.md §4).
    CanonOrphan,
    /// Canon: a declared pair shares a display name.
    DifferentiationCollision,
    /// Canon: a denylist term appears in a shippable field.
    SanitizationHit,
    /// Canon: the census on file ran against other state.
    CensusStale,
    /// Keeper chain: a mandatory §1.1 field is missing or
    /// malformed.
    ChainIncomplete { detail: String },
    /// Keeper chain: the asset's bytes do not hash to the
    /// chain's recorded sha256.
    ChainHashMismatch { detail: String },
    /// Client-error addition: the asset id is already in the
    /// registry; chains are evidence and are never overwritten.
    ChainAlreadyRegistered { asset_id: String },
    /// Client-error addition: the registry file cannot be read
    /// or parsed.
    RegistryUnreadable { detail: String },
}

impl PipeRefusal {
    /// The refusal code as spelled in PIPES.md §1 (or the
    /// client-error additions named in the module docs).
    pub fn code(&self) -> &'static str {
        match self {
            PipeRefusal::LaneMismatch { .. } => "lane_mismatch",
            PipeRefusal::LaneUnclassified { .. } => "lane_unclassified",
            PipeRefusal::DefaultsUnconfirmed { .. } => "defaults_unconfirmed",
            PipeRefusal::UnknownDefault { .. } => "unknown_default",
            PipeRefusal::ProvenanceUnverified { .. } => "provenance_unverified",
            PipeRefusal::LedgerIncomplete { .. } => "ledger_incomplete",
            PipeRefusal::HistoryRewrite { .. } => "history_rewrite",
            PipeRefusal::Malformed { .. } => "malformed",
            PipeRefusal::CanonOrphan => "canon_orphan",
            PipeRefusal::DifferentiationCollision => "differentiation_collision",
            PipeRefusal::SanitizationHit => "sanitization_hit",
            PipeRefusal::CensusStale => "census_stale",
            PipeRefusal::ChainIncomplete { .. } => "chain_incomplete",
            PipeRefusal::ChainHashMismatch { .. } => "chain_hash_mismatch",
            PipeRefusal::ChainAlreadyRegistered { .. } => "chain_already_registered",
            PipeRefusal::RegistryUnreadable { .. } => "registry_unreadable",
        }
    }
}

impl fmt::Display for PipeRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PipeRefusal::LaneMismatch { detail } => write!(f, "lane_mismatch: {detail}"),
            PipeRefusal::LaneUnclassified { detail } => {
                write!(f, "lane_unclassified: {detail}")
            }
            PipeRefusal::DefaultsUnconfirmed { key } => {
                write!(f, "defaults_unconfirmed: {key}")
            }
            PipeRefusal::UnknownDefault { key } => write!(f, "unknown_default: {key}"),
            PipeRefusal::ProvenanceUnverified { key, detail } => {
                write!(f, "provenance_unverified: {key}: {detail}")
            }
            PipeRefusal::LedgerIncomplete { missing } => {
                write!(f, "ledger_incomplete: missing {}", missing.join(", "))
            }
            PipeRefusal::HistoryRewrite { key, detail } => {
                write!(f, "history_rewrite: {key}: {detail}")
            }
            PipeRefusal::Malformed { detail } => write!(f, "malformed: {detail}"),
            PipeRefusal::CanonOrphan => write!(f, "canon_orphan"),
            PipeRefusal::DifferentiationCollision => write!(f, "differentiation_collision"),
            PipeRefusal::SanitizationHit => write!(f, "sanitization_hit"),
            PipeRefusal::CensusStale => write!(f, "census_stale"),
            PipeRefusal::ChainIncomplete { detail } => {
                write!(f, "chain_incomplete: {detail}")
            }
            PipeRefusal::ChainHashMismatch { detail } => {
                write!(f, "chain_hash_mismatch: {detail}")
            }
            PipeRefusal::ChainAlreadyRegistered { asset_id } => {
                write!(f, "chain_already_registered: {asset_id}")
            }
            PipeRefusal::RegistryUnreadable { detail } => {
                write!(f, "registry_unreadable: {detail}")
            }
        }
    }
}

impl std::error::Error for PipeRefusal {}

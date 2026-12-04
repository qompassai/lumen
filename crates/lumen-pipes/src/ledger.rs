//! The genesis defaults ledger (`genesis-ledger/1`) —
//! graduation candidate (a) of PIPES.md §0, built first under
//! the Owner's ruling of 2026-12-04.
//!
//! The Qompass defaults profile (PIPES.md §3) is the SFW lane's
//! starting law: seven items, presented as defaults-to-confirm,
//! confirmed as a block in D-832. Until this module, the profile
//! existed only as prose — no queryable record of what each
//! default IS, where it came from, or what changed it. The
//! ledger is that record, and its provenance companion to
//! canon-core's registry of what canon is: canon-core pins the
//! canon; the ledger pins the defaults and their derivation.
//!
//! Shape of the law:
//! - **Append-only.** An entry's history only grows, one `seq`
//!   at a time, in order. An append that would rewrite, remove,
//!   or reorder recorded history is refused `history_rewrite`.
//! - **decide() reads.** [`Ledger::decide`] is the reader
//!   downstream pipes call: a default whose state is still
//!   `inherited` (instantiated, not yet confirmed or re-ruled)
//!   refuses `defaults_unconfirmed` — pipes refuse against
//!   unruled state, per PIPES.md §3.
//! - **Provenance is checkable.** Every entry names its origin
//!   as a tree source file plus a verbatim anchor phrase in that
//!   file plus a ruling reference. [`Ledger::cross_check`]
//!   re-derives the whole ledger against the tree, census-style:
//!   a source that is missing, an anchor that does not occur, or
//!   a profile item with no entry is a named finding, never a
//!   silent pass.

use crate::canonical::check_lane;
use crate::refusal::PipeRefusal;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// The seven Qompass defaults profile items, in PIPES.md §3
/// order. The cross-check treats this as the completeness set:
/// a ledger missing any of them is `ledger_incomplete`.
pub const PROFILE_KEYS: [&str; 7] = [
    "platforms",
    "release_model",
    "outward_reference_posture",
    "language",
    "art_audio_pipeline",
    "accessibility_gate",
    "packaging",
];

/// Where an entry's ruling stands. `inherited` is the genesis
/// sheet's starting state for every item (PIPES.md §3 steps);
/// `confirmed` and `re_ruled` are ruled states decide() serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DefaultState {
    Inherited,
    Confirmed,
    ReRuled,
}

impl DefaultState {
    pub fn as_str(&self) -> &'static str {
        match self {
            DefaultState::Inherited => "inherited",
            DefaultState::Confirmed => "confirmed",
            DefaultState::ReRuled => "re_ruled",
        }
    }
    /// A ruled state is one decide() may serve.
    pub fn is_ruled(&self) -> bool {
        !matches!(self, DefaultState::Inherited)
    }
}

/// One recorded step in an entry's life. `date` is present only
/// where the tree's own sources state one — the ledger never
/// invents a date for a ruling it cannot date from its source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HistoryEntry {
    pub seq: u64,
    pub action: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_value: Option<String>,
    pub new_value: String,
    pub ruling_ref: String,
}

/// Where a default came from: a file in the tree, a verbatim
/// anchor phrase in that file, and the ruling that stands
/// behind the entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origin {
    pub source: String,
    pub anchor: String,
    pub ruling_ref: String,
}

/// One default: its current value, its ruling state, its
/// origin, and its full append-only history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LedgerEntry {
    pub key: String,
    pub value: String,
    pub state: DefaultState,
    pub origin: Origin,
    pub history: Vec<HistoryEntry>,
}

impl LedgerEntry {
    /// The most recent history entry — the last change.
    pub fn last_change(&self) -> Option<&HistoryEntry> {
        self.history.iter().max_by_key(|h| h.seq)
    }
}

/// The answer every ledger query returns: the value, where it
/// came from, and what changed it last.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DefaultAnswer {
    pub key: String,
    pub value: String,
    pub state: DefaultState,
    pub origin: Origin,
    pub last_change: Option<HistoryEntry>,
}

/// The ledger document (`genesis-ledger/1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    pub record: String,
    pub lane: String,
    pub origin_lane: String,
    pub content_label: String,
    pub profile: String,
    pub entries: Vec<LedgerEntry>,
}

impl Ledger {
    /// Parse a ledger from JSON text. Lane law runs first: a
    /// ledger that is not SFW Qompass material is refused
    /// before any field is read.
    pub fn parse(text: &str) -> Result<Ledger, PipeRefusal> {
        let value: Value = serde_json::from_str(text).map_err(|e| PipeRefusal::Malformed {
            detail: format!("ledger does not parse: {e}"),
        })?;
        if let Some((code, detail)) = check_lane(&value) {
            return Err(match code {
                "lane_mismatch" => PipeRefusal::LaneMismatch { detail },
                _ => PipeRefusal::LaneUnclassified { detail },
            });
        }
        let ledger: Ledger = serde_json::from_value(value).map_err(|e| PipeRefusal::Malformed {
            detail: format!("ledger does not validate: {e}"),
        })?;
        if ledger.record != "genesis-ledger/1" {
            return Err(PipeRefusal::Malformed {
                detail: format!("record is {:?}, want genesis-ledger/1", ledger.record),
            });
        }
        if ledger.lane != "qompass" || ledger.origin_lane != "qompass" {
            return Err(PipeRefusal::LaneMismatch {
                detail: "ledger lane stamp is not qompass".to_string(),
            });
        }
        Ok(ledger)
    }

    /// Load and parse a ledger file.
    pub fn load(path: &Path) -> Result<Ledger, PipeRefusal> {
        let text = std::fs::read_to_string(path).map_err(|e| PipeRefusal::Malformed {
            detail: format!("{}: {e}", path.display()),
        })?;
        Self::parse(&text)
    }

    pub fn entry(&self, key: &str) -> Option<&LedgerEntry> {
        self.entries.iter().find(|e| e.key == key)
    }

    /// The plain query: value, origin, last change. Answers for
    /// any recorded state — this is the record-keeping face.
    pub fn get(&self, key: &str) -> Result<DefaultAnswer, PipeRefusal> {
        let entry = self.entry(key).ok_or_else(|| PipeRefusal::UnknownDefault {
            key: key.to_string(),
        })?;
        Ok(DefaultAnswer {
            key: entry.key.clone(),
            value: entry.value.clone(),
            state: entry.state,
            origin: entry.origin.clone(),
            last_change: entry.last_change().cloned(),
        })
    }

    /// The decide()-class reader downstream pipes call. A
    /// default still in `inherited` state is unruled state:
    /// refused `defaults_unconfirmed`, pre-mutation, by name.
    pub fn decide(&self, key: &str) -> Result<DefaultAnswer, PipeRefusal> {
        let answer = self.get(key)?;
        if !answer.state.is_ruled() {
            return Err(PipeRefusal::DefaultsUnconfirmed {
                key: key.to_string(),
            });
        }
        Ok(answer)
    }

    /// Append one history step to an entry and move its value
    /// and state. Append-only is enforced structurally: the new
    /// entry's `seq` must be exactly the current maximum + 1,
    /// and its `old_value`, when stated, must equal the value
    /// being replaced. Anything else is a rewrite attempt.
    pub fn append(
        &mut self,
        key: &str,
        step: HistoryEntry,
        new_state: DefaultState,
    ) -> Result<(), PipeRefusal> {
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.key == key)
            .ok_or_else(|| PipeRefusal::UnknownDefault {
                key: key.to_string(),
            })?;
        let want_seq = entry.history.iter().map(|h| h.seq).max().unwrap_or(0) + 1;
        if step.seq != want_seq {
            return Err(PipeRefusal::HistoryRewrite {
                key: key.to_string(),
                detail: format!(
                    "append carries seq {}, the next seq is {} — history is append-only",
                    step.seq, want_seq
                ),
            });
        }
        if let Some(old) = &step.old_value {
            if *old != entry.value {
                return Err(PipeRefusal::HistoryRewrite {
                    key: key.to_string(),
                    detail: format!(
                        "append claims old_value {old:?} but the ledger holds {:?}",
                        entry.value
                    ),
                });
            }
        }
        entry.value = step.new_value.clone();
        entry.state = new_state;
        entry.history.push(step);
        Ok(())
    }

    /// The census-style cross-check: re-derive the ledger
    /// against the tree's own sources. For every profile item
    /// there must be an entry; for every entry, its origin
    /// source must exist under `tree_root` and must contain the
    /// recorded anchor phrase verbatim; every ruling reference
    /// must be a D-number. Findings name the entry and the
    /// failure; an empty result is the only pass.
    pub fn cross_check(&self, tree_root: &Path) -> Vec<PipeRefusal> {
        let mut findings = Vec::new();
        let missing: Vec<String> = PROFILE_KEYS
            .iter()
            .filter(|k| self.entry(k).is_none())
            .map(|k| k.to_string())
            .collect();
        if !missing.is_empty() {
            findings.push(PipeRefusal::LedgerIncomplete { missing });
        }
        for entry in &self.entries {
            if !is_ruling_ref(&entry.origin.ruling_ref) {
                findings.push(PipeRefusal::ProvenanceUnverified {
                    key: entry.key.clone(),
                    detail: format!(
                        "origin ruling_ref {:?} is not a D-number ruling reference",
                        entry.origin.ruling_ref
                    ),
                });
            }
            let source_path = tree_root.join(&entry.origin.source);
            match std::fs::read_to_string(&source_path) {
                Ok(text) => {
                    if !text.contains(&entry.origin.anchor) {
                        findings.push(PipeRefusal::ProvenanceUnverified {
                            key: entry.key.clone(),
                            detail: format!(
                                "anchor {:?} does not occur in {}",
                                entry.origin.anchor, entry.origin.source
                            ),
                        });
                    }
                }
                Err(e) => findings.push(PipeRefusal::ProvenanceUnverified {
                    key: entry.key.clone(),
                    detail: format!("origin source {} unreadable: {e}", entry.origin.source),
                }),
            }
            for step in &entry.history {
                if !is_ruling_ref(step.ruling_ref.as_str()) {
                    findings.push(PipeRefusal::ProvenanceUnverified {
                        key: entry.key.clone(),
                        detail: format!(
                            "history seq {} ruling_ref {:?} is not a D-number ruling reference",
                            step.seq, step.ruling_ref
                        ),
                    });
                }
            }
            // History must be a strict 1..=n sequence: a gap or a
            // repeat is a rewrite that already happened.
            let mut seqs: Vec<u64> = entry.history.iter().map(|h| h.seq).collect();
            seqs.sort_unstable();
            let expected: Vec<u64> = (1..=entry.history.len() as u64).collect();
            if seqs != expected {
                findings.push(PipeRefusal::HistoryRewrite {
                    key: entry.key.clone(),
                    detail: format!(
                        "history seqs are {seqs:?}, want a strict 1..={} sequence",
                        entry.history.len()
                    ),
                });
            }
            if let Some(last) = entry.last_change() {
                if last.new_value != entry.value {
                    findings.push(PipeRefusal::HistoryRewrite {
                        key: entry.key.clone(),
                        detail: format!(
                            "entry value {:?} disagrees with its last history step {:?}",
                            entry.value, last.new_value
                        ),
                    });
                }
            }
        }
        findings
    }

    /// Canonical bytes of the ledger document — the form the
    /// ledger is written in, so a load/append/write cycle is
    /// byte-stable.
    pub fn to_canonical_bytes(&self) -> Vec<u8> {
        let value = serde_json::to_value(self).expect("ledger serializes");
        let mut bytes = crate::canonical::canonical_bytes(&value);
        bytes.push(b'\n');
        bytes
    }
}

fn is_ruling_ref(s: &str) -> bool {
    let rest = s.strip_prefix("D-");
    matches!(rest, Some(r) if !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
}

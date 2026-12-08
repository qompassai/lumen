//! The parts / loss ledger types (DESIGN section 10.4).
//!
//! One entry per top-level part the validator's census resolves: preserved
//! parts, and the parts semantic fusion consumed — recorded by name and
//! cause, never silently dropped. Parts mode (BUILD-PLAN tranche 4)
//! produces these records; the types live here from the start so the
//! freeze asset (section 9) can carry the ledger unchanged.

use serde::{Deserialize, Serialize};

/// How a part's ledger name was resolved (DESIGN section 10.3, in order).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NameSource {
    /// A construct call carrying `tag='name'`.
    AuthoredTag,
    /// The assembly member's local variable name.
    Variable,
    /// The name of the top-level helper the member calls.
    Helper,
    /// `part_01`, `part_02`, ... in assembly order.
    Positional,
}

/// A part's disposition in the ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum PartStatus {
    /// The part survives as its own node in the parts export.
    Preserved,
    /// Consumed as an operand of a boolean (`gf.union` / `gf.cut` /
    /// `gf.intersect`); `op` names the consuming operation.
    ConsumedByBoolean { op: String },
    /// Merged into another part by a weld-class join; `survivor` names it.
    MergedInto { survivor: String },
    /// The programme's single raw mesh (no assembly structure to preserve).
    SingleMesh,
}

/// One ledger entry: one census-resolved top-level part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub name: String,
    pub source: NameSource,
    /// The part's face count in the parts export, when preserved.
    pub faces: Option<u64>,
    #[serde(flatten)]
    pub status: PartStatus,
    /// Notes the census attaches to the part (escape use, collisions
    /// resolved by suffix, sanitisation), in census order.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// The parts / loss ledger of one programme build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    pub entries: Vec<LedgerEntry>,
}

impl Ledger {
    /// Every census-resolved part is accounted for: preserved, or named
    /// with the cause that consumed it. (The accuracy property is checked
    /// against the census by the tranche-4 gate; this is the record.)
    pub fn accounted(&self) -> usize {
        self.entries.len()
    }
}

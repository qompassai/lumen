//! The loss report: the interchange contract's core.
//!
//! Every export emits one. A construct of the source that
//! the target format cannot express appears here by name,
//! with a detail naming the concrete instance and a count
//! of occurrences — never silently dropped. The report is
//! data (canonical JSON, format `lumen-interchange-loss/1`)
//! and also renders as plain text a human can read without
//! tooling: the dual-surface rule applied to the report
//! itself.

use serde_json::{Map, Value};

use lumen_vector::canonical::to_canonical_json;

/// What became of an unmapped construct. The report's
/// vocabulary has two dispositions: a construct is either
/// lost outright, or it is carried by a companion artefact
/// the export writes beside the target file (today: the
/// XDTS frame rate, carried by the rate sidecar —
/// `lumen-interchange-xdts-sidecar/1`). A carried entry
/// stays in the report — the target file itself still
/// cannot express the construct — but it is not a loss,
/// and the renderings say so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LossDisposition {
    /// No target equivalent and no carrier: the construct
    /// does not survive the export.
    Lost,
    /// No target equivalent, but a companion artefact
    /// written beside the export carries it.
    CarriedBySidecar,
}

impl LossDisposition {
    /// The disposition's token in the report's JSON form.
    /// A lost entry omits the key entirely (the original
    /// `lumen-interchange-loss/1` shape); only a carried
    /// entry spells its disposition out.
    fn token(self) -> Option<&'static str> {
        match self {
            LossDisposition::Lost => None,
            LossDisposition::CarriedBySidecar => Some("carried-by-sidecar"),
        }
    }
}

/// One kind of unmapped construct: what it was, in which
/// target format it failed to map, the concrete instance,
/// and how many times it occurred.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LossEntry {
    /// The target format that could not express it:
    /// `"xdts"` or `"oca"`.
    pub format: String,
    /// The construct's name (for example `cell-mark`).
    pub construct: String,
    /// The concrete instance (for example the mark's text,
    /// or the level and stroke it happened in).
    pub detail: String,
    /// How many times this exact construct occurred.
    pub count: u64,
    /// What became of the construct: lost, or carried by
    /// a companion artefact.
    pub disposition: LossDisposition,
}

/// An export's loss report: the aggregated loss entries,
/// plus the mapped summary — what did map, counted, so a
/// reader can see the projection's coverage at a glance.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LossReport {
    entries: Vec<LossEntry>,
    mapped: Vec<(String, u64)>,
}

impl LossReport {
    /// An empty report (nothing lost, nothing yet mapped).
    pub fn new() -> LossReport {
        LossReport::default()
    }

    /// Records `count` occurrences of an unmapped construct
    /// that the export loses outright.
    /// Entries with the same (format, construct, detail)
    /// aggregate; first-seen order is kept.
    pub fn add(&mut self, format: &str, construct: &str, detail: impl Into<String>, count: u64) {
        self.add_with_disposition(format, construct, detail, count, LossDisposition::Lost);
    }

    /// Records `count` occurrences of an unmapped construct
    /// that a companion artefact written beside the export
    /// carries (today: the XDTS frame rate in the rate
    /// sidecar). The entry stays in the report — the target
    /// file still cannot express the construct — with the
    /// carried disposition, so a reader can tell a loss
    /// from a carriage at a glance.
    pub fn add_carried(
        &mut self,
        format: &str,
        construct: &str,
        detail: impl Into<String>,
        count: u64,
    ) {
        self.add_with_disposition(
            format,
            construct,
            detail,
            count,
            LossDisposition::CarriedBySidecar,
        );
    }

    fn add_with_disposition(
        &mut self,
        format: &str,
        construct: &str,
        detail: impl Into<String>,
        count: u64,
        disposition: LossDisposition,
    ) {
        let detail = detail.into();
        if let Some(entry) = self.entries.iter_mut().find(|e| {
            e.format == format
                && e.construct == construct
                && e.detail == detail
                && e.disposition == disposition
        }) {
            entry.count += count;
            return;
        }
        self.entries.push(LossEntry {
            format: format.to_string(),
            construct: construct.to_string(),
            detail,
            count,
            disposition,
        });
    }

    /// Records `count` mapped units under a summary name
    /// (for example `xdts.cell` for exported cells).
    pub fn record_mapped(&mut self, name: &str, count: u64) {
        if let Some(slot) = self.mapped.iter_mut().find(|(n, _)| n == name) {
            slot.1 += count;
            return;
        }
        self.mapped.push((name.to_string(), count));
    }

    /// The loss entries, in first-seen order.
    pub fn entries(&self) -> &[LossEntry] {
        &self.entries
    }

    /// True when nothing was lost.
    pub fn is_lossless(&self) -> bool {
        self.entries.is_empty()
    }

    /// The report as a canonical JSON document (format
    /// `lumen-interchange-loss/1`). Byte-identical for
    /// identical exports.
    pub fn to_json(&self) -> String {
        let entries: Vec<Value> = self
            .entries
            .iter()
            .map(|e| {
                let mut object = Map::new();
                object.insert("construct".to_string(), Value::String(e.construct.clone()));
                object.insert("count".to_string(), Value::from(e.count));
                object.insert("detail".to_string(), Value::String(e.detail.clone()));
                if let Some(token) = e.disposition.token() {
                    object.insert("disposition".to_string(), Value::String(token.to_string()));
                }
                object.insert("format".to_string(), Value::String(e.format.clone()));
                Value::Object(object)
            })
            .collect();
        let mapped: Vec<Value> = self
            .mapped
            .iter()
            .map(|(name, count)| {
                let mut object = Map::new();
                object.insert("count".to_string(), Value::from(*count));
                object.insert("name".to_string(), Value::String(name.clone()));
                Value::Object(object)
            })
            .collect();
        let mut root = Map::new();
        root.insert("entries".to_string(), Value::Array(entries));
        root.insert(
            "format".to_string(),
            Value::String("lumen-interchange-loss/1".to_string()),
        );
        root.insert("mapped".to_string(), Value::Array(mapped));
        to_canonical_json(&Value::Object(root))
    }

    /// The report as plain text: one line per mapped summary
    /// and per loss entry, readable without tooling.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str("interchange loss report (lumen-interchange-loss/1)\n");
        if self.mapped.is_empty() {
            out.push_str("mapped: (nothing recorded)\n");
        } else {
            for (name, count) in &self.mapped {
                out.push_str(&format!("mapped: {name} x{count}\n"));
            }
        }
        if self.entries.is_empty() {
            out.push_str("loss: none — every construct mapped\n");
        } else {
            for entry in &self.entries {
                let kind = match entry.disposition {
                    LossDisposition::Lost => "loss",
                    LossDisposition::CarriedBySidecar => "carried",
                };
                out.push_str(&format!(
                    "{kind}: [{}] {} x{} — {}\n",
                    entry.format, entry.construct, entry.count, entry.detail
                ));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_aggregate_by_construct_and_detail() {
        let mut report = LossReport::new();
        report.add("xdts", "cell-mark", "mark \"hold\"", 1);
        report.add("xdts", "cell-mark", "mark \"hold\"", 2);
        report.add("xdts", "cell-mark", "mark \"reverse\"", 1);
        assert_eq!(report.entries().len(), 2);
        assert_eq!(report.entries()[0].count, 3);
        assert!(!report.is_lossless());
    }

    #[test]
    fn json_and_text_are_deterministic() {
        let mut report = LossReport::new();
        report.record_mapped("xdts.cell", 3);
        report.add("oca", "lock-alpha", "layer \"ink\"", 1);
        assert_eq!(report.to_json(), report.to_json());
        let text = report.to_text();
        assert!(text.contains("lock-alpha"), "{text}");
        assert!(text.contains("xdts.cell x3"), "{text}");
    }

    #[test]
    fn an_empty_report_reads_as_lossless() {
        let report = LossReport::new();
        assert!(report.is_lossless());
        assert!(report.to_text().contains("loss: none"));
    }
}

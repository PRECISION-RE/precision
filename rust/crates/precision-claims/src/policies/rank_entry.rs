use serde::{Deserialize, Serialize};

use crate::provenance::{EvidenceClass, SourceClass};

/// One line of a ranking: a source class, optionally restricted to one evidence class.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
    precision_wire_model_derive::WireModel,
)]
#[serde(deny_unknown_fields)]
#[wire(view = RankEntryView)]
pub struct RankEntry {
    source: SourceClass,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    evidence: Option<EvidenceClass>,
}

#[bon::bon]
impl RankEntry {
    /// Entry for every claim of `source`, whatever its evidence class.
    #[must_use]
    pub const fn any(source: SourceClass) -> Self {
        Self {
            source,
            evidence: None,
        }
    }

    /// Entry for the claims of `source` with exactly the evidence class `evidence`.
    #[must_use]
    #[builder(const, finish_fn = build)]
    pub const fn only(source: SourceClass, evidence: EvidenceClass) -> Self {
        Self {
            source,
            evidence: Some(evidence),
        }
    }

    /// Source class the entry names.
    #[must_use]
    pub const fn source(&self) -> SourceClass {
        self.source
    }

    /// Evidence class the entry is restricted to, `None` when it takes every class.
    #[must_use]
    pub const fn evidence(&self) -> Option<EvidenceClass> {
        self.evidence
    }

    /// Whether a claim of `source` with `evidence` falls under the entry.
    #[must_use]
    pub fn covers(&self, source: SourceClass, evidence: EvidenceClass) -> bool {
        self.source == source && self.evidence.is_none_or(|only| only == evidence)
    }
}

#[cfg(test)]
mod tests {
    use super::RankEntry;
    use crate::provenance::{EvidenceClass, SourceClass};

    #[test]
    fn an_unrestricted_entry_covers_every_evidence_class_of_its_source() {
        let entry = RankEntry::any(SourceClass::DebugInformation);
        assert!(entry.covers(SourceClass::DebugInformation, EvidenceClass::Exact));
        assert!(entry.covers(SourceClass::DebugInformation, EvidenceClass::Unanchored));
        assert!(!entry.covers(SourceClass::TypeLibrary, EvidenceClass::Exact));
    }

    #[test]
    fn a_restricted_entry_covers_its_evidence_class_only() {
        let entry = RankEntry::only()
            .source(SourceClass::DebugInformation)
            .evidence(EvidenceClass::Exact)
            .build();
        assert!(entry.covers(SourceClass::DebugInformation, EvidenceClass::Exact));
        assert!(!entry.covers(SourceClass::DebugInformation, EvidenceClass::Reanchored));
    }
}

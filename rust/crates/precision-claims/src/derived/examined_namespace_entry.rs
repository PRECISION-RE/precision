use precision_journal_model::AnalysisRevision;
use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

use super::evidence::ExaminedNamespaceReference;
use super::examined_namespace::ExaminedNamespace;
use crate::NamespaceId;

/// One examined namespace of an analysis: its full content inline, or a reference to its stored evidence.
///
/// Every 0.0.4 record holds the inline form. A new write holds the reference.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, WireModel)]
#[serde(untagged)]
#[wire(view = ExaminedNamespaceEntryView)]
pub enum ExaminedNamespaceEntry {
    /// Complete content of the namespace as examined.
    Inline(ExaminedNamespace),
    /// Stored evidence of the namespace, named by its address.
    Referenced(ExaminedNamespaceReference),
}

impl ExaminedNamespaceEntry {
    /// Semantic namespace the entry was examined under.
    #[must_use]
    pub fn namespace(&self) -> NamespaceId {
        match self {
            Self::Inline(examined) => examined.namespace,
            Self::Referenced(reference) => reference.namespace,
        }
    }

    /// View the namespace was read at; history, outside the identity of the evidence.
    #[must_use]
    pub fn read_revision(&self) -> AnalysisRevision {
        match self {
            Self::Inline(examined) => examined.read_revision,
            Self::Referenced(reference) => reference.read_revision,
        }
    }

    /// The inline content of this entry, `None` for a reference.
    #[must_use]
    pub const fn inline(&self) -> Option<&ExaminedNamespace> {
        match self {
            Self::Inline(examined) => Some(examined),
            Self::Referenced(_) => None,
        }
    }

    /// Whether both entries name the same examined evidence.
    ///
    /// Two references compare by address, never by the realisation or the view that produced them. Inline
    /// entries compare by content; an inline entry and a reference never compare equal here, because only
    /// the evidence owner that encodes inline content can address it.
    #[must_use]
    pub fn same_evidence(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Inline(first), Self::Inline(second)) => first == second,
            (Self::Referenced(first), Self::Referenced(second)) => {
                first.namespace == second.namespace && first.address == second.address
            }
            (Self::Inline(_), Self::Referenced(_)) | (Self::Referenced(_), Self::Inline(_)) => {
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::examined_analysis;
    use crate::{EvidenceAddress, EvidenceDigest, RealisationDigest};
    use precision_binary_model::InputIdentity;
    use precision_journal_model::Sequence;

    fn reference(content: &[u8], derived: u64) -> ExaminedNamespaceEntry {
        let revision = AnalysisRevision::builder()
            .canonical(Sequence::NONE)
            .incarnation(InputIdentity::of_content(b"examined-test-store"))
            .derived(Sequence::new(derived))
            .view(InputIdentity::of_content(b"examined-test-view"))
            .build();
        ExaminedNamespaceEntry::Referenced(
            ExaminedNamespaceReference::builder()
                .namespace(NamespaceId::new(InputIdentity::of_content(b"first")))
                .digest(EvidenceDigest::new(InputIdentity::of_content(content)))
                .realisation(RealisationDigest::new(InputIdentity::of_content(content)))
                .read_revision(revision)
                .address(EvidenceAddress::new(InputIdentity::of_content(b"evidence")))
                .build(),
        )
    }

    #[test]
    fn inline_entries_keep_the_legacy_record_shape() {
        let examined = examined_analysis();
        let ExaminedNamespaceEntry::Inline(first) = &examined.namespaces[0] else {
            panic!("the fixture holds inline entries");
        };
        let legacy = serde_json::to_value(first).unwrap();
        let entry = serde_json::to_value(&examined.namespaces[0]).unwrap();
        assert_eq!(entry, legacy);
        let decoded: ExaminedNamespaceEntry = serde_json::from_value(legacy).unwrap();
        assert_eq!(decoded, examined.namespaces[0]);
    }

    #[test]
    fn referenced_entries_round_trip_and_name_their_namespace() {
        let entry = reference(b"realisation", 1);
        let decoded: ExaminedNamespaceEntry =
            serde_json::from_slice(&serde_json::to_vec(&entry).unwrap()).unwrap();
        assert_eq!(decoded, entry);
        assert_eq!(
            entry.namespace(),
            NamespaceId::new(InputIdentity::of_content(b"first"))
        );
    }

    #[test]
    fn references_compare_by_address_not_by_realisation_or_view() {
        let first = reference(b"realisation", 1);
        let rebuilt = reference(b"other-realisation", 2);
        assert_ne!(first, rebuilt);
        assert!(first.same_evidence(&rebuilt));
        let ExaminedNamespaceEntry::Referenced(mut moved) = rebuilt else {
            panic!("reference built above");
        };
        moved.address = EvidenceAddress::new(InputIdentity::of_content(b"other-evidence"));
        assert!(!first.same_evidence(&ExaminedNamespaceEntry::Referenced(moved)));
    }

    #[test]
    fn an_inline_entry_never_compares_equal_to_a_reference() {
        let examined = examined_analysis();
        assert!(examined.namespaces[0].same_evidence(&examined.namespaces[0]));
        assert!(!examined.namespaces[0].same_evidence(&reference(b"realisation", 1)));
    }
}

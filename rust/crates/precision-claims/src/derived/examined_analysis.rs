use precision_journal_model::AnalysisRevision;
use precision_wire_model_derive::WireModel;
use serde::{Deserialize, Serialize};

use super::examined_namespace_checks::ExaminedNamespaceChecks;
use super::examined_namespace_entry::ExaminedNamespaceEntry;
use crate::{ExaminedAnalysisError, ExaminedNamespace};

/// Coherent original analysis view and every examined qualified namespace owner.
#[derive(Debug, Clone, PartialEq, Eq, Hash, bon::Builder, Serialize, Deserialize, WireModel)]
#[serde(try_from = "ExaminedAnalysisWire", deny_unknown_fields)]
#[wire(view = ExaminedAnalysisView, source = ExaminedAnalysisWire)]
pub struct ExaminedAnalysis {
    /// Actual canonical, derived, selected and incarnation view.
    pub revision: AnalysisRevision,
    /// Every selected qualified owner of an examined participant, in namespace order.
    pub namespaces: Vec<ExaminedNamespaceEntry>,
}

impl ExaminedAnalysis {
    /// Nonempty, strictly ordered namespace evidence from the examined store incarnation.
    ///
    /// # Errors
    /// [`ExaminedAnalysisError`] preserves the actual inconsistent owner or incarnation.
    pub fn validate(&self) -> Result<(), ExaminedAnalysisError> {
        let mut checks = ExaminedNamespaceChecks::new(self.revision.incarnation);
        for namespace in &self.namespaces {
            checks.admit(namespace.namespace(), namespace.read_revision());
        }
        checks.finish()
    }

    /// Whether two optional analyses name the same examined evidence; absent matches only absent.
    #[must_use]
    pub fn same_optional_evidence(first: Option<&Self>, second: Option<&Self>) -> bool {
        match (first, second) {
            (Some(first), Some(second)) => first.same_evidence(second),
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        }
    }

    /// Whether both analyses name the same examined evidence: one view, and the same namespaces, each entry
    /// comparing by [`ExaminedNamespaceEntry::same_evidence`].
    #[must_use]
    pub fn same_evidence(&self, other: &Self) -> bool {
        self.revision == other.revision
            && self.namespaces.len() == other.namespaces.len()
            && self
                .namespaces
                .iter()
                .zip(&other.namespaces)
                .all(|(first, second)| first.same_evidence(second))
    }

    /// The inline content of the entry at `index`, `None` for a reference or an absent entry.
    #[must_use]
    pub fn inline(&self, index: usize) -> Option<&ExaminedNamespace> {
        self.namespaces.get(index)?.inline()
    }
}
impl TryFrom<ExaminedAnalysisWire> for ExaminedAnalysis {
    type Error = ExaminedAnalysisError;

    fn try_from(wire: ExaminedAnalysisWire) -> Result<Self, Self::Error> {
        let examined = Self::builder()
            .revision(wire.revision)
            .namespaces(wire.namespaces)
            .build();
        examined.validate()?;
        Ok(examined)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::examined_analysis;

    #[test]
    fn original_examined_evidence_round_trips_and_refuses_noncanonical_owners() {
        let original = examined_analysis();
        assert_eq!(original.validate(), Ok(()));
        assert_eq!(
            serde_json::from_slice::<ExaminedAnalysis>(&serde_json::to_vec(&original).unwrap())
                .unwrap(),
            original
        );
        let mut empty = original.clone();
        empty.namespaces.clear();
        assert_eq!(
            empty.validate(),
            Err(ExaminedAnalysisError::EmptyNamespaces)
        );
        let mut repeated = original.clone();
        repeated.namespaces[1] = repeated.namespaces[0].clone();
        let mut reversed = original.clone();
        reversed.namespaces.reverse();
        for damaged in [repeated, reversed] {
            assert!(matches!(
                damaged.validate(),
                Err(ExaminedAnalysisError::NamespaceOrder { .. })
            ));
            assert!(
                serde_json::from_slice::<ExaminedAnalysis>(&serde_json::to_vec(&damaged).unwrap())
                    .is_err()
            );
        }
    }

    #[test]
    fn a_foreign_execution_keeps_both_actual_incarnation_identities() {
        let mut examined = examined_analysis();
        let foreign = precision_binary_model::InputIdentity::of_content(b"foreign-store");
        let namespace = examined.namespaces[0].namespace();
        let ExaminedNamespaceEntry::Inline(first) = &mut examined.namespaces[0] else {
            panic!("the test fixture holds inline entries");
        };
        first.read_revision.incarnation = foreign;
        assert_eq!(
            examined.validate(),
            Err(ExaminedAnalysisError::IncarnationMismatch {
                namespace,
                expected: examined.revision.incarnation,
                actual: foreign,
            })
        );
        assert!(
            serde_json::from_slice::<ExaminedAnalysis>(&serde_json::to_vec(&examined).unwrap())
                .is_err()
        );
    }
}

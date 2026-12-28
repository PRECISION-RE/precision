use precision_binary_model::InputIdentity;
use precision_journal_model::AnalysisRevision;

use crate::{ExaminedAnalysisError, NamespaceId};

/// Deferred empty, namespace-order and incarnation verdicts for one examined analysis.
#[derive(Debug)]
pub(super) struct ExaminedNamespaceChecks {
    incarnation: InputIdentity,
    count: usize,
    previous: Option<NamespaceId>,
    order: Option<ExaminedAnalysisError>,
    mismatch: Option<ExaminedAnalysisError>,
}

impl ExaminedNamespaceChecks {
    /// Starts one coherent incarnation's deferred namespace checks.
    pub(super) fn new(incarnation: InputIdentity) -> Self {
        Self {
            incarnation,
            count: 0,
            previous: None,
            order: None,
            mismatch: None,
        }
    }

    /// Keeps each rule's first failure while admitting the complete sequence.
    pub(super) fn admit(&mut self, namespace: NamespaceId, revision: AnalysisRevision) {
        self.count += 1;
        if let Some(previous) = self.previous
            && previous >= namespace
            && self.order.is_none()
        {
            self.order = Some(ExaminedAnalysisError::NamespaceOrder {
                previous,
                actual: namespace,
            });
        }
        self.previous = Some(namespace);
        let actual = revision.incarnation;
        if actual != self.incarnation && self.mismatch.is_none() {
            self.mismatch = Some(ExaminedAnalysisError::IncarnationMismatch {
                namespace,
                expected: self.incarnation,
                actual,
            });
        }
    }

    /// Reports empty input, then strict order, then incarnation mismatch.
    pub(super) fn finish(self) -> Result<(), ExaminedAnalysisError> {
        if self.count == 0 {
            return Err(ExaminedAnalysisError::EmptyNamespaces);
        }
        match self.order.or(self.mismatch) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_journal_model::Sequence;

    fn revision(incarnation: InputIdentity) -> AnalysisRevision {
        AnalysisRevision {
            canonical: Sequence::NONE,
            incarnation,
            derived: Sequence::NONE,
            view: incarnation,
        }
    }

    #[test]
    fn an_empty_analysis_has_no_examined_owner() {
        let incarnation = InputIdentity::of_content(b"store");
        assert_eq!(
            ExaminedNamespaceChecks::new(incarnation).finish(),
            Err(ExaminedAnalysisError::EmptyNamespaces)
        );
    }

    #[test]
    fn namespace_order_precedes_an_earlier_incarnation_mismatch() {
        let incarnation = InputIdentity::of_content(b"store");
        let namespace = NamespaceId::new(InputIdentity::of_content(b"namespace"));
        let mut checks = ExaminedNamespaceChecks::new(incarnation);
        checks.admit(namespace, revision(InputIdentity::of_content(b"foreign")));
        checks.admit(namespace, revision(incarnation));
        assert_eq!(
            checks.finish(),
            Err(ExaminedAnalysisError::NamespaceOrder {
                previous: namespace,
                actual: namespace,
            })
        );
    }

    #[test]
    fn the_first_inconsistent_execution_keeps_its_actual_owner_and_incarnation() {
        let incarnation = InputIdentity::of_content(b"store");
        let foreign = InputIdentity::of_content(b"foreign");
        let namespace = NamespaceId::new(InputIdentity::of_content(b"namespace"));
        let mut checks = ExaminedNamespaceChecks::new(incarnation);
        checks.admit(namespace, revision(foreign));
        assert_eq!(
            checks.finish(),
            Err(ExaminedAnalysisError::IncarnationMismatch {
                namespace,
                expected: incarnation,
                actual: foreign,
            })
        );
    }
}

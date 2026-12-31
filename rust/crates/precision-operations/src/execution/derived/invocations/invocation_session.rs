use std::collections::BTreeMap;
use std::ops::Bound;

use super::constants::SESSION_IDENTITY_BYTES;
use super::{InvocationBinding, InvocationSessionError};
use crate::{InvocationObservation, NativeProducerError, OperationError};
use precision_binary_model::InputIdentity;
use precision_claims::NamespaceId;
use precision_journal::ListingPage;
use precision_pass_host::PassBudget;

/// Observation map and mutation stamp protected by their Operations mutex.
#[derive(Debug)]
pub(crate) struct InvocationSession {
    binding: InvocationBinding,
    observations: BTreeMap<NamespaceId, InvocationObservation>,
}

impl InvocationSession {
    pub(crate) fn new() -> Result<Self, InvocationSessionError> {
        let mut nonce = [0; SESSION_IDENTITY_BYTES];
        getrandom::fill(&mut nonce).map_err(InvocationSessionError::Entropy)?;
        Ok(Self {
            binding: InvocationBinding::builder()
                .session(InputIdentity::from_digest(nonce))
                .revision(0)
                .build(),
            observations: BTreeMap::new(),
        })
    }

    pub(crate) fn len(&self) -> usize {
        self.observations.len()
    }

    pub(crate) fn lookup(&self, namespace: &NamespaceId) -> Option<&InvocationObservation> {
        self.observations.get(namespace)
    }

    /// Actual preparation view for preflight refusals, or the active execution's original view.
    pub(crate) fn refusal_revision(
        &self,
        namespace: &NamespaceId,
        current: precision_journal::AnalysisRevision,
        preparation_refused: bool,
    ) -> precision_journal::AnalysisRevision {
        if preparation_refused {
            return current;
        }
        self.lookup(namespace)
            .filter(|observation| {
                matches!(
                    observation.state,
                    crate::InvocationState::Invoking | crate::InvocationState::Reconstructing
                )
            })
            .map_or(current, |observation| observation.revision)
    }

    pub(crate) fn record(
        &mut self,
        observation: InvocationObservation,
        admit: impl FnOnce(
            &BTreeMap<NamespaceId, InvocationObservation>,
            &InvocationObservation,
        ) -> Result<(), OperationError>,
    ) -> Result<(), OperationError> {
        let revision = self.binding.revision.checked_add(1).ok_or(
            InvocationSessionError::RevisionOverflow {
                revision: self.binding.revision,
            },
        )?;
        admit(&self.observations, &observation)?;
        self.observations.insert(observation.namespace, observation);
        self.binding.revision = revision;
        Ok(())
    }

    /// Puts back what `namespace` showed before an item that changed nothing: `previous`, or no observation.
    ///
    /// A continuation issued since then is refused, as after every change of the observations.
    pub(crate) fn withdraw(
        &mut self,
        namespace: NamespaceId,
        previous: Option<InvocationObservation>,
    ) {
        match previous {
            Some(previous) => {
                self.observations.insert(namespace, previous);
            }
            None => {
                self.observations.remove(&namespace);
            }
        }
        // A saturated stamp refuses every further record, so no page can be taken for a later one.
        self.binding.revision = self.binding.revision.saturating_add(1);
    }

    pub(crate) fn page(
        &self,
        expected: Option<InvocationBinding>,
        after: Option<NamespaceId>,
        limit: usize,
        budget: &mut PassBudget<'_>,
    ) -> Result<ListingPage<InvocationBinding, InvocationObservation>, OperationError> {
        if let Some(expected) = expected.filter(|expected| *expected != self.binding) {
            return Err(InvocationSessionError::Stale {
                expected,
                actual: self.binding,
            }
            .into());
        }
        let lower = after.map_or(Bound::Unbounded, Bound::Excluded);
        let selected = self
            .observations
            .range((lower, Bound::Unbounded))
            .take(limit);
        let count = selected.clone().count();
        budget
            .charge_storage::<Vec<InvocationObservation>>(
                count.saturating_mul(size_of::<InvocationObservation>()),
            )
            .map_err(NativeProducerError::from)?;
        let mut items = Vec::with_capacity(count);
        for (_, observation) in selected {
            crate::native::charge_observation(observation, budget)?;
            items.push(observation.clone());
        }
        Ok(ListingPage {
            binding: self.binding,
            items,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::InvocationState;
    use precision_journal::{AnalysisRevision, Sequence};
    use precision_resource_bounds::ResourceBounds;

    fn observation() -> InvocationObservation {
        InvocationObservation::builder()
            .namespace(NamespaceId::new(InputIdentity::of_content(b"namespace")))
            .revision(
                AnalysisRevision::builder()
                    .canonical(Sequence::NONE)
                    .derived(Sequence::NONE)
                    .incarnation(InputIdentity::of_content(b"store"))
                    .view(InputIdentity::of_content(b"view"))
                    .build(),
            )
            .state(InvocationState::Invoking)
            .build()
    }

    #[test]
    fn preflight_refusal_uses_its_current_view_despite_an_older_active_observation() {
        let mut session = InvocationSession::new().unwrap();
        let mut previous = observation();
        let old = previous.revision;
        let current = AnalysisRevision::builder()
            .canonical(Sequence::new(1))
            .derived(old.derived)
            .incarnation(old.incarnation)
            .view(InputIdentity::of_content(b"current-view"))
            .build();
        for state in [
            crate::InvocationState::Invoking,
            crate::InvocationState::Reconstructing,
        ] {
            previous.state = state;
            session.record(previous.clone(), |_, _| Ok(())).unwrap();
            assert_eq!(
                session.refusal_revision(&previous.namespace, current, true),
                current
            );
            assert_eq!(
                session.refusal_revision(&previous.namespace, current, false),
                old
            );
        }
    }

    fn page(
        session: &InvocationSession,
        binding: Option<InvocationBinding>,
    ) -> Result<ListingPage<InvocationBinding, InvocationObservation>, OperationError> {
        let context = precision_fixtures::checked_pass_context(
            &ResourceBounds::default(),
            PassBudget::resource_declarations(),
        );
        session.page(binding, None, 1, &mut PassBudget::new(&context))
    }

    #[test]
    fn every_observation_commit_invalidates_continuation_without_a_journal_change() {
        let mut session = InvocationSession::new().unwrap();
        let observed = observation();
        session.record(observed.clone(), |_, _| Ok(())).unwrap();
        let before = page(&session, None).unwrap();
        assert_eq!(
            page(&session, Some(before.binding)).unwrap().binding,
            before.binding
        );
        session.record(observed.clone(), |_, _| Ok(())).unwrap();
        assert_eq!(
            session.lookup(&observed.namespace).unwrap().revision,
            observed.revision
        );
        let OperationError::InvocationSession(InvocationSessionError::Stale { expected, actual }) =
            page(&session, Some(before.binding)).unwrap_err()
        else {
            panic!("changed observations require a typed stale refusal")
        };
        assert_eq!(expected, before.binding);
        assert_eq!(actual.session, expected.session);
        assert_eq!(actual.revision, expected.revision + 1);
    }

    #[test]
    fn a_fresh_session_refuses_a_prior_session_at_the_same_mutation_counter() {
        let mut previous = InvocationSession::new().unwrap();
        let mut current = InvocationSession::new().unwrap();
        previous.record(observation(), |_, _| Ok(())).unwrap();
        current.record(observation(), |_, _| Ok(())).unwrap();
        assert_eq!(previous.binding.revision, current.binding.revision);
        assert_ne!(previous.binding.session, current.binding.session);
        assert!(matches!(
            page(&current, Some(previous.binding)),
            Err(OperationError::InvocationSession(
                InvocationSessionError::Stale { .. }
            ))
        ));
    }

    #[test]
    fn a_withdrawn_observation_leaves_what_stood_before_it_and_a_new_stamp() {
        let mut session = InvocationSession::new().unwrap();
        let mut earlier = observation();
        earlier.state = InvocationState::Reconstructing;
        for previous in [None, Some(earlier)] {
            session.record(observation(), |_, _| Ok(())).unwrap();
            let stamp = session.binding;

            session.withdraw(observation().namespace, previous.clone());

            assert_eq!(
                session.lookup(&observation().namespace).is_some(),
                previous.is_some()
            );
            assert_eq!(session.binding.revision, stamp.revision + 1);
        }
    }

    #[test]
    fn revision_overflow_preserves_map_and_stamp_without_calling_admission() {
        let mut session = InvocationSession::new().unwrap();
        session.record(observation(), |_, _| Ok(())).unwrap();
        session.binding.revision = u64::MAX;
        let binding = session.binding;
        let mut replacement = observation();
        replacement.state = InvocationState::Reconstructing;
        let called = std::cell::Cell::new(false);
        let failure = session
            .record(replacement, |_, _| {
                called.set(true);
                Ok(())
            })
            .unwrap_err();
        assert!(matches!(
            failure,
            OperationError::InvocationSession(InvocationSessionError::RevisionOverflow {
                revision: u64::MAX
            })
        ));
        assert!(!called.get());
        assert_eq!(session.binding, binding);
        assert_eq!(session.len(), 1);
        assert!(matches!(
            session.lookup(&observation().namespace).unwrap().state,
            InvocationState::Invoking
        ));
    }

    #[test]
    fn refused_record_and_page_admission_preserve_the_observation_view() {
        let mut session = InvocationSession::new().unwrap();
        session.record(observation(), |_, _| Ok(())).unwrap();
        let binding = session.binding;
        let mut replacement = observation();
        replacement.state = InvocationState::Reconstructing;
        assert!(
            session
                .record(replacement, |_, _| Err(
                    NativeProducerError::HumanSelectionRequired.into()
                ))
                .is_err()
        );
        let context = precision_fixtures::checked_pass_context(
            &ResourceBounds::builder().pass_memory_bytes(0).build(),
            PassBudget::resource_declarations(),
        );
        assert!(
            session
                .page(Some(binding), None, 1, &mut PassBudget::new(&context))
                .is_err()
        );
        assert_eq!(session.binding, binding);
        assert_eq!(session.len(), 1);
        assert!(matches!(
            session.lookup(&observation().namespace).unwrap().state,
            InvocationState::Invoking
        ));
    }
}

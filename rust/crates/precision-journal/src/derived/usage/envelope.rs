use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_claims::{EvidenceAddress, NamespaceId};
use precision_project_format::{EmissionMode, encode_record};
use precision_resource_bounds::{ResourceAdmission, ScopedMemory};

use super::super::accounting::add;
use super::super::storage::{CatalogRoot, NamespaceHeader, canonical_length};
use super::super::{DerivedError, NamespaceState, PendingCause, RetentionLimit};
use super::controls::root_row_bytes;
use super::header_lifecycle::HeaderLifecycle;
use crate::{JournalError, Sequence};

/// The largest number the canonical encoding stores: the largest integer a double holds exactly.
const LARGEST_STORED_NUMBER: u64 = (1 << 53) - 1;

/// The largest state slot each kind of cause can take, measured by encoding a sample of it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Envelope {
    /// The largest of the causes whose encoding does not depend on the catalogue.
    fixed: u64,
    /// The encoding of a cycle that names one namespace, less what each member adds.
    cycle_base: u64,
    /// What each namespace a cycle names adds.
    cycle_member: u64,
    /// The largest the variable numbers of the root row take.
    root: u64,
}

impl Envelope {
    /// The envelope of the state slots, measured on samples of the states the catalogue can hold.
    pub(crate) fn new() -> Result<Self, DerivedError> {
        let digest = InputIdentity::of_content(b"sample");
        let pending = |cause: PendingCause| slot(&NamespaceState::Pending { cause });
        let mut fixed = slot(&NamespaceState::Current)?;
        for cause in [
            PendingCause::ChangedReads,
            PendingCause::MissingOutput,
            PendingCause::ReconstructionRequired,
            PendingCause::Invoking,
            PendingCause::RecipeChanged,
            PendingCause::Drift {
                confirmed: digest,
                observed: digest,
            },
            PendingCause::BaselineUnavailable {
                candidate: digest,
                evidence: EvidenceAddress::new(digest),
            },
            PendingCause::RetentionBound {
                limit: RetentionLimit::EntryCount,
            },
            PendingCause::RetentionBound {
                limit: RetentionLimit::PassMemory,
            },
        ] {
            debug_assert_eq!(Self::dependence(&cause), Dependence::None);
            fixed = fixed.max(pending(cause)?);
        }
        let cycle = |members: u64| {
            let namespaces = (0..members)
                .map(|index| NamespaceId::new(InputIdentity::of_content(&index.to_be_bytes())))
                .collect();
            pending(PendingCause::Cycle { namespaces })
        };
        let one = cycle(1)?;
        let two = cycle(2)?;
        let cycle_member = two.checked_sub(one).ok_or(DerivedError::NonCanonical)?;
        let cycle_base = one
            .checked_sub(cycle_member)
            .ok_or(DerivedError::NonCanonical)?;
        let widest = CatalogRoot {
            incarnation: InputIdentity::of_content(b"sample"),
            revision: Sequence::new(LARGEST_STORED_NUMBER),
            namespace_count: LARGEST_STORED_NUMBER,
            cumulative_bytes: LARGEST_STORED_NUMBER,
        };
        Ok(Self {
            fixed,
            cycle_base,
            cycle_member,
            root: root_variable_bytes(&widest)?,
        })
    }

    /// What the encoding of each cause depends on, the one place every cause is named so that a new cause has to be
    /// weighed here.
    const fn dependence(cause: &PendingCause) -> Dependence {
        match cause {
            PendingCause::ChangedReads
            | PendingCause::MissingOutput
            | PendingCause::ReconstructionRequired
            | PendingCause::Invoking
            | PendingCause::RecipeChanged
            | PendingCause::Drift { .. }
            | PendingCause::BaselineUnavailable { .. }
            | PendingCause::RetentionBound { .. } => Dependence::None,
            PendingCause::UnavailableProducer { .. } => Dependence::Recipe,
            PendingCause::Cycle { .. } => Dependence::Catalogue,
        }
    }

    /// Gives the consumer the canonical slot and effective reserve while the writer's original account holds them.
    ///
    /// # Errors
    ///
    /// The original checkpoint, emission, admission or accounting refusal.
    pub(crate) fn with_figure(
        &self,
        header: &NamespaceHeader,
        namespaces: u64,
        memory: &ScopedMemory<'_, impl ResourceAdmission<Error: Into<DerivedError>> + ?Sized>,
        checkpoint: &mut impl FnMut() -> Result<(), JournalError>,
        visit: impl FnOnce(HeaderFigure) -> Result<(), JournalError>,
    ) -> Result<ControlFlow<()>, JournalError> {
        if crate::derived::checked_checkpoint(checkpoint)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let workspace = memory.reserve(
            (size_of::<HeaderLifecycle>()
                + size_of::<HeaderFigure>()
                + size_of::<(u64, u64)>()
                + size_of_val(&visit)) as u64,
        );
        if crate::derived::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _workspace = workspace.map_err(Into::<DerivedError>::into)?;
        let ControlFlow::Continue(slot) =
            canonical_length(&header.state, EmissionMode::Record, memory, checkpoint)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(producer) = canonical_length(
            header.recipe.identity.producer(),
            EmissionMode::Record,
            memory,
            checkpoint,
        )?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let ControlFlow::Continue(lifecycle) = HeaderLifecycle::from_lengths(slot, producer)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let figure =
            self.figure_from_slots(lifecycle.slot, lifecycle.unavailable_producer, namespaces)?;
        visit(figure)?;
        Ok(ControlFlow::Continue(()))
    }

    /// Reference figure from the independently encoded values.
    #[cfg(test)]
    pub(crate) fn figure(
        &self,
        header: &NamespaceHeader,
        namespaces: u64,
    ) -> Result<HeaderFigure, DerivedError> {
        Ok(HeaderFigure {
            slot: slot(&header.state)?,
            reserve: self.reserve(header, namespaces)?,
        })
    }

    /// Lifecycle figures from canonical state and unavailable-producer slot lengths.
    ///
    /// # Errors
    /// Original checked accounting failure.
    pub(crate) fn figure_from_slots(
        &self,
        slot: u64,
        unavailable_producer: u64,
        namespaces: u64,
    ) -> Result<HeaderFigure, DerivedError> {
        Ok(HeaderFigure {
            slot,
            reserve: self.reserve_for_producer(unavailable_producer, namespaces)?,
        })
    }

    /// The largest state slot `header` can take when the catalogue holds `namespaces` headers: its recipe's
    /// unavailable-producer cause, any cause that does not depend on the catalogue, or a cycle that names every header.
    #[cfg(test)]
    fn reserve(&self, header: &NamespaceHeader, namespaces: u64) -> Result<u64, DerivedError> {
        let producer = slot(&NamespaceState::Pending {
            cause: PendingCause::UnavailableProducer {
                producer: header.recipe.identity.producer().clone(),
            },
        })?;
        self.reserve_for_producer(producer, namespaces)
    }

    fn reserve_for_producer(&self, producer: u64, namespaces: u64) -> Result<u64, DerivedError> {
        let cycle = add(
            self.cycle_base,
            self.cycle_member.saturating_mul(namespaces.max(1)),
        )?;
        Ok([self.fixed, producer, cycle].into_iter().max().unwrap_or(0))
    }

    /// The reserve of a cycle that names `namespaces` headers.
    #[cfg(test)]
    pub(crate) fn cycle_reserve(&self, namespaces: u64) -> Result<u64, DerivedError> {
        add(
            self.cycle_base,
            self.cycle_member.saturating_mul(namespaces.max(1)),
        )
    }

    /// The largest the variable numbers of the root row take.
    pub(crate) const fn root(&self) -> u64 {
        self.root
    }
}

/// The state slot of one header and the reserve set aside for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HeaderFigure {
    /// The bytes of the slot the header holds.
    pub(crate) slot: u64,
    /// The largest slot its recipe and the catalogue let it take.
    pub(crate) reserve: u64,
}

impl HeaderFigure {
    /// A required transition must fit the existing lifecycle reserve.
    pub(crate) fn require_within_reserve(self, namespace: NamespaceId) -> Result<(), DerivedError> {
        if self.excess() > 0 {
            return Err(DerivedError::RequiredSlotBeyondReserve {
                namespace,
                slot: self.slot,
                reserve: self.reserve,
            });
        }
        Ok(())
    }

    /// What the reserved bytes count for the header: the reserve, or the slot when the header holds more, which is
    /// protected old usage and never room for new output.
    pub(crate) fn effective(self) -> u64 {
        self.slot.max(self.reserve)
    }

    /// The bytes of the slot beyond the reserve.
    pub(crate) fn excess(self) -> u64 {
        self.slot.saturating_sub(self.reserve)
    }
}

/// What the encoding of a cause depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dependence {
    /// Nothing: its size is fixed.
    None,
    /// The producer of the recipe of the header.
    Recipe,
    /// The number of headers the catalogue holds.
    Catalogue,
}

/// The bytes of the encoded state slot of `state`.
fn slot(state: &NamespaceState) -> Result<u64, DerivedError> {
    let bytes = encode_record(state)?;
    Ok(u64::try_from(bytes.len()).unwrap_or(u64::MAX))
}

/// The bytes the revision, the namespace count and the cumulative bytes take in the root row beyond what the row takes
/// when all three are zero: the only part of the root row a transition changes.
pub(crate) fn root_variable_bytes(root: &CatalogRoot) -> Result<u64, DerivedError> {
    root_row_bytes(root)?
        .checked_sub(root_row_bytes(&root.without_counters())?)
        .ok_or(DerivedError::NonCanonical)
}

#[cfg(test)]
mod tests {
    use precision_binary_model::InputIdentity;
    use precision_claims::NamespaceId;

    use super::{Envelope, HeaderFigure, NamespaceHeader, slot};
    use crate::derived::tests::support::stored_header;
    use crate::derived::{NamespaceState, PendingCause};
    use crate::{DerivedError, JournalError};

    #[test]
    fn a_required_write_stores_a_slot_within_its_reserve_and_never_beyond_it() {
        use precision_resource_bounds::{ResourceBounds, ScopedMemory};

        let envelope = Envelope::new().unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let namespace = NamespaceId::new(InputIdentity::of_content(b"held"));
        let mut header = stored_header();
        header.state = NamespaceState::Pending {
            cause: PendingCause::ChangedReads,
        };
        let check = |header: &NamespaceHeader| {
            envelope.with_figure(header, 2, &memory, &mut || Ok(()), |figure| {
                figure.require_within_reserve(namespace).map_err(Into::into)
            })
        };
        assert!(check(&header).unwrap().is_continue());

        header.state = NamespaceState::Pending {
            cause: PendingCause::Cycle {
                namespaces: (0..40)
                    .map(|index| NamespaceId::new(InputIdentity::of_content(&[index])))
                    .collect(),
            },
        };
        let refused = check(&header);

        assert!(
            matches!(
                refused,
                Err(JournalError::Derived(DerivedError::RequiredSlotBeyondReserve { namespace: named, .. })) if named == namespace
            ),
            "{refused:?}"
        );
    }

    #[test]
    fn a_planned_figure_keeps_the_original_stop_at_each_memory_admission() {
        use std::cell::Cell;

        use precision_resource_bounds::{
            ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory,
        };

        let bounds = ResourceBounds::default();
        let envelope = Envelope::new().unwrap();
        let header = stored_header();
        let run = |interrupt: &dyn Fn(usize, u64) -> Result<(), ResourceBoundError>,
                   accepted: bool| {
            const SIBLING_BYTES: u64 = 32;
            let admission = InterruptingAdmission {
                bounds: &bounds,
                attempts: Cell::new(None),
                interrupt,
            };
            let memory = ScopedMemory::new(&admission);
            let sibling = memory.reserve(SIBLING_BYTES).unwrap();
            admission.attempts.set(Some(0));
            let result = envelope.with_figure(&header, 1, &memory, &mut || Ok(()), |_| {
                assert!(accepted, "consumer reached after an admission stop");
                Ok(())
            });
            assert_eq!(memory.retained_bytes(), SIBLING_BYTES);
            drop(sibling);
            assert_eq!(memory.retained_bytes(), 0);
            (result, admission.attempts.get().unwrap())
        };

        let (success, attempts) = run(&|_, _| Ok(()), true);
        assert!(success.unwrap().is_continue());
        assert!(attempts > 1);
        for stopped_at in 1..=attempts {
            let stopped = precision_wire_model::with_typed_failure_scope(|capture| {
                let (result, observed) = run(
                    &|attempt, total| {
                        if attempt != stopped_at {
                            return Ok(());
                        }
                        assert_eq!(capture.capture(), Ok(true));
                        Err(ResourceBoundError::LimitReached {
                            bound: ResourceBound::PassMemory,
                            limit: total - 1,
                            attempted: total,
                        })
                    },
                    false,
                );
                assert!(result.unwrap().is_break());
                assert_eq!(observed, stopped_at);
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(matches!(
                stopped,
                Err(precision_wire_model::TypedFailureBoundaryError::Operation(source))
                    if source.kind() == std::io::ErrorKind::Interrupted
            ));
        }
    }

    struct InterruptingAdmission<'a> {
        bounds: &'a precision_resource_bounds::ResourceBounds,
        attempts: std::cell::Cell<Option<usize>>,
        interrupt:
            &'a dyn Fn(usize, u64) -> Result<(), precision_resource_bounds::ResourceBoundError>,
    }

    impl precision_resource_bounds::ResourceAdmission for InterruptingAdmission<'_> {
        type Error = precision_resource_bounds::ResourceBoundError;

        type Registration = Option<precision_resource_bounds::LiveMemoryReservation>;
        fn resource_refusal(&self, cause: Self::Error) -> Self::Error {
            cause
        }

        fn check(
            &self,
            bound: precision_resource_bounds::ResourceBound,
            attempted: u64,
        ) -> Result<(), Self::Error> {
            self.bounds.check(bound, attempted)
        }

        fn checked_total(
            &self,
            bound: precision_resource_bounds::ResourceBound,
            current: u64,
            additional: u64,
        ) -> Result<u64, Self::Error> {
            let total = self.bounds.checked_total(bound, current, additional)?;
            if let Some(previous) = self.attempts.get() {
                let attempt = previous + 1;
                self.attempts.set(Some(attempt));
                (self.interrupt)(attempt, total)?;
            }
            Ok(total)
        }

        fn admit_source_scratch(
            &self,
            current: u64,
            additional: u64,
            registration: &mut Option<precision_resource_bounds::LiveMemoryReservation>,
        ) -> Result<(), Self::Error> {
            self.admit_live_memory(current, additional, registration)
        }

        fn prepare_diagnostic_retention(
            &self,
            reservations: precision_resource_bounds::DiagnosticReservations<'_, '_>,
            resume: &mut precision_resource_bounds::DiagnosticContinuation<'_>,
        ) -> Result<(), Self::Error> {
            self.bounds
                .prepare_diagnostic_retention(reservations, resume)
        }
    }

    #[test]
    fn a_slot_beyond_its_reserve_counts_for_what_it_holds_and_is_reported_as_excess() {
        let envelope = Envelope::new().unwrap();
        let members = (0..40)
            .map(|index| NamespaceId::new(InputIdentity::of_content(&[index])))
            .collect();
        let held = slot(&NamespaceState::Pending {
            cause: PendingCause::Cycle {
                namespaces: members,
            },
        })
        .unwrap();
        // The reserve of one header in a catalogue of two: the cycle that names both headers.
        let reserve = envelope.cycle_reserve(2).unwrap();
        let figure = HeaderFigure {
            slot: held,
            reserve,
        };

        assert!(held > reserve, "the fixture slot is beyond the reserve");
        assert_eq!(figure.effective(), held);
        assert_eq!(figure.excess(), held - reserve);
        let inside = HeaderFigure {
            slot: reserve - 1,
            reserve,
        };
        assert_eq!((inside.effective(), inside.excess()), (reserve, 0));
    }
}

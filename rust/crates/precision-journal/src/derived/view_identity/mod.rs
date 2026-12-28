use std::collections::BTreeSet;
use std::ops::ControlFlow;

use precision_binary_model::InputIdentity;
use precision_claims::{NamespaceId, SelectedAnalysisSet};
use precision_project_format::{EmissionMode, HashSink, emit_scoped};
#[cfg(test)]
use precision_resource_bounds::ResourceBounds;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};
use precision_wire_model::{NodeVisitor, WireNode, WireSequence, WireValue, visit_child};

use crate::{
    DerivedError, JournalError, NamespaceUnverified, UnverifiedFigure, UnverifiedOperation,
};

mod outcome;
mod selection;

pub(crate) use outcome::emit_retained as emit_retained_scope;

// Hash state and the borrowed selection/outcome tuple remain live through emission.
const VIEW_HASH_BYTES: u64 = (size_of::<HashSink>() + size_of::<SelectionOutcomes<'_>>()) as u64;

/// Live hash and outcome cursor during a streaming census.
pub(crate) const CENSUS_HASH_BYTES: u64 = (size_of::<HashSink>() + size_of::<bool>()) as u64;

type EmitOutcome<'view> = dyn FnMut(
        &NamespaceId,
        UnverifiedOperation,
        u64,
        UnverifiedFigure,
    ) -> Result<ControlFlow<()>, JournalError>
    + 'view;

/// Checks the selection at the original point before the first route.
pub(crate) fn check_retained_selection<'resources, A>(
    selected: &SelectedAnalysisSet,
    memory: &ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    frame: &mut MemoryReservation<'_, 'resources, A>,
) -> Result<ControlFlow<()>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    if super::checked_checkpoint(&mut || checkpoint())?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    selection::verify(selected, memory, checkpoint, frame)
}

/// Checks each retained scope at the point at which streaming would emit it.
pub(crate) fn retain_checked_scope(
    limit: u64,
    figure: crate::UnverifiedFigure,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    retain: impl FnOnce() -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<()>, JournalError> {
    if super::checked_checkpoint(&mut || checkpoint())?.is_break()
        || outcome::verify_numbers(limit, figure, checkpoint)?.is_break()
        || retain()?.is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    super::checked_checkpoint(&mut || checkpoint())
}

/// Finishes the canonical identity after the verified source frames have ended.
pub(crate) fn finish_retained_census<'memory, 'resources, A>(
    selected: &SelectedAnalysisSet,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    has_outcomes: bool,
    emit: impl FnOnce(
        &mut HashSink,
        &mut MemoryReservation<'memory, 'resources, A>,
    ) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), (InputIdentity, MemoryReservation<'memory, 'resources, A>)>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let bytes = memory
        .checked_bytes(CENSUS_HASH_BYTES, size_of_val(&emit) as u64)
        .map_err(Into::<DerivedError>::into)?;
    let admission = memory.reserve(bytes);
    if super::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let mut frame = admission.map_err(Into::<DerivedError>::into)?;
    let mut hash = HashSink::new();
    if has_outcomes {
        hash.update(b"[");
        if selection::emit_prepared(selected, &mut hash, memory, &mut frame)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        hash.update(b",[");
        if emit(&mut hash, &mut frame)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        hash.update(b"]]");
        if super::checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
    } else if selection::emit(selected, &mut hash, memory, checkpoint, &mut frame)?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let identity = memory.reserve(size_of::<InputIdentity>() as u64);
    if super::projection_entry()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let identity = identity.map_err(Into::<DerivedError>::into)?;
    Ok(ControlFlow::Continue((hash.finish(), identity)))
}

/// Hashes the canonical selection and complete ordered verification outcomes.
///
/// # Errors
/// Original pass-memory admission or canonical emission refusal.
pub(crate) fn view_identity(
    selected: &SelectedAnalysisSet,
    outcomes: &BTreeSet<NamespaceUnverified>,
    memory: &ScopedMemory<
        '_,
        impl precision_resource_bounds::ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
    >,
) -> Result<InputIdentity, DerivedError> {
    let _reservation = memory
        .reserve(VIEW_HASH_BYTES)
        .map_err(Into::<DerivedError>::into)?;
    let mut hash = HashSink::new();
    if outcomes.is_empty() {
        emit_scoped(selected, EmissionMode::Identity, &mut hash)?;
    } else {
        emit_scoped(
            &SelectionOutcomes { selected, outcomes },
            EmissionMode::Identity,
            &mut hash,
        )?;
    }
    Ok(hash.finish())
}

/// Canonical selection prelude on the original census account.
pub(crate) struct CensusIdentityHash<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    hash: HashSink,
    frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A> CensusIdentityHash<'memory, 'resources, A>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    pub(crate) fn begin(
        selected: &SelectedAnalysisSet,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        callback_bytes: u64,
        selection_checked: bool,
    ) -> Result<ControlFlow<(), Self>, JournalError> {
        if !selection_checked && super::checked_checkpoint(&mut || checkpoint())?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let frame_bytes = memory
            .checked_bytes(CENSUS_HASH_BYTES, callback_bytes)
            .map_err(Into::<DerivedError>::into)?;
        let admitted = memory.reserve(frame_bytes);
        if super::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let mut frame = admitted.map_err(Into::<DerivedError>::into)?;
        let mut hash = HashSink::new();
        hash.update(b"[");
        let emitted = if selection_checked {
            selection::emit_prepared(selected, &mut hash, memory, &mut frame)
        } else {
            selection::emit(selected, &mut hash, memory, checkpoint, &mut frame)
        };
        if emitted?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        hash.update(b",[");
        Ok(ControlFlow::Continue(Self { hash, frame }))
    }

    #[expect(
        clippy::expect_used,
        reason = "the continuation captures the values whose size it is given"
    )]
    pub(crate) fn finish(
        self,
        selected: &SelectedAnalysisSet,
        memory: &ScopedMemory<'resources, A>,
        checkpoint: &dyn Fn() -> Result<(), JournalError>,
        admitted_captures: u64,
        census: impl FnOnce(
            &mut MemoryReservation<'memory, 'resources, A>,
            &mut EmitOutcome<'_>,
        ) -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<(), InputIdentity>, JournalError> {
        let Self {
            mut hash,
            mut frame,
        } = self;
        let continuation = size_of_val(&census) as u64;
        // The same admitted capture values move into this continuation.
        let added = continuation
            .checked_sub(admitted_captures)
            .expect("the census continuation retains its prepared captures");
        if added != 0 {
            let admitted = frame.grow(added);
            if super::projection_entry()?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            admitted.map_err(Into::<DerivedError>::into)?;
        }
        let mut any = false;
        if census(&mut frame, &mut |namespace, operation, limit, figure| {
            if any {
                hash.update(b",");
            }
            if outcome::emit(
                namespace, operation, limit, figure, &mut hash, memory, checkpoint,
            )?
            .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            any = true;
            Ok(ControlFlow::Continue(()))
        })?
        .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let retired = frame.shrink(continuation);
        debug_assert!(retired, "the completed continuation owns this debit");
        if any {
            hash.update(b"]]");
            if super::checked_checkpoint(&mut || checkpoint())?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        } else {
            // Retire the old state before creating the selection-only digest.
            {
                let _discarded = hash;
            }
            hash = HashSink::new();
            if selection::emit(selected, &mut hash, memory, checkpoint, &mut frame)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        let finished = memory.reserve(size_of::<InputIdentity>() as u64);
        if super::projection_entry()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        let _finished = finished.map_err(Into::<DerivedError>::into)?;
        Ok(ControlFlow::Continue(hash.finish()))
    }
}

#[cfg(test)]
pub(crate) fn census_identity_with_checkpoint<A>(
    selected: &SelectedAnalysisSet,
    memory: &ScopedMemory<'_, A>,
    checkpoint: &dyn Fn() -> Result<(), JournalError>,
    census: impl FnOnce(
        &mut dyn FnMut(NamespaceUnverified) -> Result<ControlFlow<()>, JournalError>,
    ) -> Result<ControlFlow<()>, JournalError>,
) -> Result<ControlFlow<(), InputIdentity>, JournalError>
where
    A: ResourceAdmission<Error: Into<DerivedError>> + ?Sized,
{
    let bytes = size_of_val(&census) as u64;
    let ControlFlow::Continue(hash) =
        CensusIdentityHash::begin(selected, memory, checkpoint, bytes, false)?
    else {
        return Ok(ControlFlow::Break(()));
    };
    hash.finish(selected, memory, checkpoint, bytes, move |_, emit| {
        census(&mut |value| emit(&value.namespace, value.operation, value.limit, value.figure))
    })
}

#[derive(Debug)]
struct SelectionOutcomes<'view> {
    selected: &'view SelectedAnalysisSet,
    outcomes: &'view dyn WireValue,
}

impl WireValue for SelectionOutcomes<'_> {
    fn visit_root(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visitor(WireNode::Sequence(self))
    }
}

impl WireSequence for SelectionOutcomes<'_> {
    fn visit_elements(&self, visitor: &mut NodeVisitor<'_>) -> ControlFlow<()> {
        visit_child(self.selected, visitor)?;
        visit_child(self.outcomes, visitor)
    }
}

#[cfg(test)]
pub(crate) fn encoded_selection_outcomes(
    selected: &SelectedAnalysisSet,
    outcomes: &BTreeSet<NamespaceUnverified>,
) -> Vec<u8> {
    precision_project_format::encode_scoped(
        &SelectionOutcomes { selected, outcomes },
        EmissionMode::Identity,
    )
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{ResourceBound, ResourceBoundError};

    #[test]
    fn census_checks_the_original_cause_before_returning_a_digest() {
        use std::cell::Cell;

        let selected = SelectedAnalysisSet::default();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(32).unwrap();
        let expected = ResourceBoundError::LimitReached {
            bound: ResourceBound::PassTimeBudget,
            limit: 7,
            attempted: 8,
        };
        for emit_outcome in [false, true] {
            let finished = Cell::new(false);
            let checkpoint = || {
                if finished.get() {
                    Err(JournalError::Derived(DerivedError::Bound(expected)))
                } else {
                    Ok(())
                }
            };
            let result = census_identity_with_checkpoint(&selected, &memory, &checkpoint, |emit| {
                if emit_outcome {
                    assert!(
                        emit(NamespaceUnverified {
                            namespace: precision_claims::NamespaceId::new(
                                InputIdentity::of_content(b"held")
                            ),
                            operation: crate::UnverifiedOperation::AttestationRow,
                            limit: 32,
                            figure: crate::UnverifiedFigure::Exact(64),
                        })?
                        .is_continue()
                    );
                }
                finished.set(true);
                Ok(ControlFlow::Continue(()))
            });
            assert!(matches!(
                result,
                Err(JournalError::Derived(DerivedError::Bound(actual))) if actual == expected
            ));
            assert_eq!(memory.retained_bytes(), 32);
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn hash_state_is_admitted_before_use_and_kept_with_siblings() {
        let selected = SelectedAnalysisSet::default();
        let outcomes = BTreeSet::new();
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(VIEW_HASH_BYTES - 1)
            .build();
        let memory = ScopedMemory::new(&bounds);
        assert!(matches!(
            view_identity(&selected, &outcomes, &memory),
            Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit,
                attempted,
            })) if limit == VIEW_HASH_BYTES - 1 && attempted == VIEW_HASH_BYTES
        ));
        assert_eq!(memory.retained_bytes(), 0);
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(VIEW_HASH_BYTES)
            .build();
        let memory = ScopedMemory::new(&bounds);
        view_identity(&selected, &outcomes, &memory).unwrap();
        assert_eq!(memory.retained_bytes(), 0);
        let sibling = memory.reserve(1).unwrap();
        assert!(matches!(
            view_identity(&selected, &outcomes, &memory),
            Err(DerivedError::Bound(ResourceBoundError::LimitReached {
                bound: ResourceBound::PassMemory,
                limit,
                attempted,
            })) if limit == VIEW_HASH_BYTES && attempted == VIEW_HASH_BYTES + 1
        ));
        assert_eq!(memory.retained_bytes(), 1);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn unsafe_outcome_figures_preserve_the_typed_numeric_cause() {
        let selected = SelectedAnalysisSet::default();
        let outcomes = BTreeSet::from([NamespaceUnverified {
            namespace: precision_claims::NamespaceId::new(InputIdentity::of_content(b"held")),
            operation: crate::UnverifiedOperation::AttestationRow,
            limit: 100,
            figure: crate::UnverifiedFigure::Exact(u64::MAX),
        }]);
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let refused = view_identity(&selected, &outcomes, &memory).unwrap_err();
        assert!(matches!(
            refused,
            DerivedError::IdentityEmission(
                precision_project_format::EmissionError::UnsafeInteger {
                    negative: false,
                    magnitude: u64::MAX,
                }
            )
        ));
        assert!(std::error::Error::source(&refused).is_some());
        assert_eq!(memory.retained_bytes(), 0);
    }
}

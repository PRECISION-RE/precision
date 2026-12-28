use precision_abi::{
    CallingConventionNameKind, CheckedStorageError, ScopedValueStorage, ValueStorage,
};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::resolution_admission_error::ResolutionAdmissionError;
use super::scoped_convention_value::ScopedConventionValue;
use super::scoped_text::ScopedText;
use crate::value::ConventionAssertionBorrowed;

/// A convention assertion retained with its original admission guards.
pub(super) struct ScopedConventionAssertion<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    value: ScopedConventionValue<'memory, 'resources, A>,
    _frame: MemoryReservation<'memory, 'resources, A>,
}

impl<A: ResourceAdmission + ?Sized> std::fmt::Debug for ScopedConventionAssertion<'_, '_, A> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ScopedConventionAssertion")
            .finish_non_exhaustive()
    }
}

impl<A: ResourceAdmission + ?Sized> precision_wire_model::WireValue
    for ScopedConventionAssertion<'_, '_, A>
{
    fn visit_root(
        &self,
        visitor: &mut precision_wire_model::NodeVisitor<'_>,
    ) -> std::ops::ControlFlow<()> {
        precision_wire_model::WireValue::visit_root(&self.borrowed(), visitor)
    }
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedConventionAssertion<'memory, 'resources, A>
{
    /// Copies an assertion while retaining its name or storage owner.
    pub(super) fn copy<E>(
        source: ConventionAssertionBorrowed<'_>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let child_frame = match source {
            ConventionAssertionBorrowed::Label { .. } => {
                size_of::<ScopedText<'memory, 'resources, A, CallingConventionNameKind>>()
            }
            ConventionAssertionBorrowed::ParameterLocation { .. }
            | ConventionAssertionBorrowed::ReturnLocation { .. } => {
                size_of::<ScopedValueStorage<MemoryReservation<'memory, 'resources, A>>>()
            }
            ConventionAssertionBorrowed::StackCleanup { .. } => 0,
        };
        let frame = memory
            .reserve((size_of::<Self>() - child_frame) as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let value = match source {
            ConventionAssertionBorrowed::Label { name } => {
                ScopedConventionValue::Label(ScopedText::copy(name, memory, checkpoint)?)
            }
            ConventionAssertionBorrowed::ParameterLocation { index, storage } => {
                let storage = copy_storage(storage, memory, checkpoint)?;
                ScopedConventionValue::ParameterLocation { index, storage }
            }
            ConventionAssertionBorrowed::ReturnLocation { index, storage } => {
                let storage = copy_storage(storage, memory, checkpoint)?;
                ScopedConventionValue::ReturnLocation { index, storage }
            }
            ConventionAssertionBorrowed::StackCleanup { bytes } => {
                ScopedConventionValue::StackCleanup(bytes)
            }
        };
        Ok(Self {
            value,
            _frame: frame,
        })
    }

    /// Borrows semantic fields while the original grants remain live.
    pub(super) fn borrowed(&self) -> ConventionAssertionBorrowed<'_> {
        match &self.value {
            ScopedConventionValue::Label(name) => {
                ConventionAssertionBorrowed::Label { name: name.text() }
            }
            ScopedConventionValue::ParameterLocation { index, storage } => {
                ConventionAssertionBorrowed::ParameterLocation {
                    index: *index,
                    storage: storage.value(),
                }
            }
            ScopedConventionValue::ReturnLocation { index, storage } => {
                ConventionAssertionBorrowed::ReturnLocation {
                    index: *index,
                    storage: storage.value(),
                }
            }
            ScopedConventionValue::StackCleanup(bytes) => {
                ConventionAssertionBorrowed::StackCleanup { bytes: *bytes }
            }
        }
    }
}

pub(super) fn copy_storage<'memory, 'resources, A, E>(
    storage: &ValueStorage,
    memory: &'memory ScopedMemory<'resources, A>,
    checkpoint: &mut impl FnMut() -> Result<(), E>,
) -> Result<
    ScopedValueStorage<MemoryReservation<'memory, 'resources, A>>,
    ResolutionAdmissionError<E>,
>
where
    A: ResourceAdmission + ?Sized,
    E: std::error::Error + From<A::Error> + 'static,
{
    storage
        .copy_checked(
            &mut |count, size| {
                let bytes = memory
                    .checked_product(count as u64, size as u64)
                    .map_err(E::from)?;
                memory.reserve(bytes).map_err(E::from)
            },
            checkpoint,
        )
        .map_err(storage_error)
}

pub(super) fn storage_error<E: std::error::Error + 'static>(
    error: CheckedStorageError<E>,
) -> ResolutionAdmissionError<E> {
    match error {
        CheckedStorageError::Stopped(source) => ResolutionAdmissionError::Stopped(source),
        CheckedStorageError::Allocation(source) => ResolutionAdmissionError::Allocation(source),
        other => ResolutionAdmissionError::ConventionStorage(other),
    }
}

#[cfg(test)]
mod tests {
    use precision_abi::{
        CallingConventionName, ParameterIndex, ReturnIndex, StackLocation, StorageLocation,
        StoragePiece, ValueStorage,
    };
    use precision_binary_model::{BitCount, ByteCount, ByteDisplacement};
    use precision_resource_bounds::{ResourceBoundError, ResourceBounds, ScopedMemory};

    use super::{ConventionAssertionBorrowed, ResolutionAdmissionError, ScopedConventionAssertion};
    use crate::ConventionAssertion;

    #[derive(Debug, thiserror::Error)]
    enum Stop {
        #[error("resource refusal")]
        Resource(#[from] ResourceBoundError),
        #[error("checkpoint stopped")]
        Checkpoint,
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one scenario walked step by step under one account"
    )]
    fn all_assertions_keep_backing_and_first_stop() {
        let storage = || {
            ValueStorage::builder()
                .size(BitCount::new(64))
                .pieces(vec![
                    StoragePiece::builder()
                        .value_offset(BitCount::new(0))
                        .location(StorageLocation::Stack {
                            location: StackLocation::builder()
                                .offset(ByteDisplacement::new(0))
                                .size(BitCount::new(16))
                                .build()
                                .unwrap(),
                        })
                        .build(),
                    StoragePiece::builder()
                        .value_offset(BitCount::new(32))
                        .location(StorageLocation::Stack {
                            location: StackLocation::builder()
                                .offset(ByteDisplacement::new(8))
                                .size(BitCount::new(16))
                                .build()
                                .unwrap(),
                        })
                        .build(),
                ])
                .build()
                .unwrap()
        };
        let values = [
            ConventionAssertion::Label {
                name: CallingConventionName::new("cdecl").unwrap(),
            },
            ConventionAssertion::ParameterLocation {
                index: ParameterIndex::new(1),
                storage: storage(),
            },
            ConventionAssertion::ReturnLocation {
                index: ReturnIndex::new(2),
                storage: storage(),
            },
            ConventionAssertion::StackCleanup {
                bytes: ByteCount::new(8),
            },
        ];
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(1).unwrap();
        for value in &values {
            let mut checks = 0;
            let copy = ScopedConventionAssertion::copy(
                ConventionAssertionBorrowed::from(value),
                &memory,
                &mut || {
                    checks += 1;
                    Ok::<_, Stop>(())
                },
            )
            .unwrap();
            assert_eq!(
                serde_json::to_value(copy.borrowed()).unwrap(),
                serde_json::to_value(value).unwrap()
            );
            assert_eq!(
                copy.borrowed()
                    .compare_checked(ConventionAssertionBorrowed::from(value), &mut || Ok::<
                        _,
                        Stop,
                    >(
                        ()
                    ))
                    .unwrap(),
                std::cmp::Ordering::Equal
            );
            for other in &values {
                assert_eq!(
                    copy.borrowed()
                        .compare_checked(ConventionAssertionBorrowed::from(other), &mut || Ok::<
                            _,
                            Stop,
                        >(
                            ()
                        ))
                        .unwrap(),
                    value.cmp(other)
                );
                assert_eq!(
                    copy.borrowed()
                        .contradicts_checked(
                            ConventionAssertionBorrowed::from(other),
                            &mut || Ok::<_, Stop>(())
                        )
                        .unwrap(),
                    value.contradicts(other)
                );
            }
            drop(copy);
            assert_eq!(memory.retained_bytes(), 1);
            for stop in 1..=checks {
                let mut reached = 0;
                let outcome = ScopedConventionAssertion::copy(
                    ConventionAssertionBorrowed::from(value),
                    &memory,
                    &mut || {
                        reached += 1;
                        if reached == stop {
                            Err(Stop::Checkpoint)
                        } else {
                            Ok(())
                        }
                    },
                );
                assert!(matches!(
                    outcome,
                    Err(ResolutionAdmissionError::Stopped(Stop::Checkpoint))
                ));
                assert_eq!(memory.retained_bytes(), 1);
            }
        }
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

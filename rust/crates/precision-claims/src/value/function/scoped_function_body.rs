use nonempty::NonEmpty;
use precision_binary_model::StageRange;
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::function_body::FunctionBody;
use super::function_body_fields::FunctionBodyFields;
use super::scoped_function_body_error::ScopedFunctionBodyError;

/// Canonical function-body copy retained under its original admission.
pub(crate) struct ScopedFunctionBody<'memory, 'resources, A: ResourceAdmission + ?Sized> {
    body: FunctionBody,
    reservation: MemoryReservation<'memory, 'resources, A>,
    frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized>
    ScopedFunctionBody<'memory, 'resources, A>
{
    /// Copies an already canonical source one fixed-size range at a time.
    ///
    /// # Errors
    /// Original checkpoint, admission or allocation refusal.
    pub(crate) fn copy<E>(
        source: &FunctionBody,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ScopedFunctionBodyError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ScopedFunctionBodyError::Stopped)?;
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ScopedFunctionBodyError::Stopped)?;
        let count = source.fields.ranges.tail.len();
        let bytes = memory
            .checked_product(count as u64, size_of::<StageRange>() as u64)
            .map_err(E::from)
            .map_err(ScopedFunctionBodyError::Stopped)?;
        let reservation = memory
            .reserve(bytes)
            .map_err(E::from)
            .map_err(ScopedFunctionBodyError::Stopped)?;
        let mut tail = Vec::new();
        tail.try_reserve_exact(count)
            .map_err(ScopedFunctionBodyError::Allocation)?;
        for range in &source.fields.ranges.tail {
            checkpoint().map_err(ScopedFunctionBodyError::Stopped)?;
            tail.push(*range);
        }
        let body = FunctionBody {
            fields: FunctionBodyFields {
                ranges: NonEmpty {
                    head: source.fields.ranges.head,
                    tail,
                },
            },
        };
        Ok(Self {
            body,
            reservation,
            frame,
        })
    }

    /// The canonical body while its backing storage remains admitted.
    #[cfg(test)]
    pub(crate) fn body(&self) -> &FunctionBody {
        &self.body
    }

    /// Moves the body and both live guards together into another scoped owner.
    pub(crate) fn into_parts(
        self,
    ) -> (
        FunctionBody,
        MemoryReservation<'memory, 'resources, A>,
        MemoryReservation<'memory, 'resources, A>,
    ) {
        (self.body, self.reservation, self.frame)
    }
}

#[cfg(test)]
mod tests {
    use precision_binary_model::{StageAddress, StageRange, VirtualAddress};
    use precision_resource_bounds::{
        ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory,
    };

    use super::{FunctionBody, ScopedFunctionBody, ScopedFunctionBodyError};

    #[derive(Debug, thiserror::Error)]
    enum Stop {
        #[error("resource refusal")]
        Resource(#[from] ResourceBoundError),
        #[error("checkpoint stopped")]
        Checkpoint,
    }

    fn body() -> FunctionBody {
        FunctionBody::new(
            [0x1000, 0x2000, 0x3000]
                .into_iter()
                .map(|start| {
                    StageRange::new(StageAddress::RuntimeImage(VirtualAddress::new(start)), 16)
                        .unwrap()
                })
                .collect(),
        )
        .unwrap()
    }

    #[test]
    fn copied_ranges_preserve_value_and_live_sibling() {
        let source = body();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling_bytes = size_of::<u64>() as u64;
        let sibling = memory.reserve(sibling_bytes).unwrap();
        let copy = ScopedFunctionBody::copy(&source, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        assert_eq!(copy.body(), &source);
        assert_eq!(
            serde_json::to_value(copy.body()).unwrap(),
            serde_json::to_value(&source).unwrap()
        );
        assert!(memory.retained_bytes() > sibling_bytes);
        drop(copy);
        assert_eq!(memory.retained_bytes(), sibling_bytes);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn range_copy_stop_and_memory_refusal_keep_the_original_cause() {
        let source = body();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling_bytes = size_of::<u64>() as u64;
        let sibling = memory.reserve(sibling_bytes).unwrap();
        let mut checks = 0;
        let stopped = ScopedFunctionBody::copy(&source, &memory, &mut || {
            checks += 1;
            if checks == 2 {
                Err(Stop::Checkpoint)
            } else {
                Ok(())
            }
        });
        assert!(matches!(
            stopped,
            Err(ScopedFunctionBodyError::Stopped(Stop::Checkpoint))
        ));
        assert_eq!(memory.retained_bytes(), sibling_bytes);
        drop(sibling);
        let frame = size_of::<ScopedFunctionBody<'_, '_, ResourceBounds>>() as u64;
        let backing = ((source.ranges().len() - 1) * size_of::<StageRange>()) as u64;
        let attempted = sibling_bytes + frame + backing;
        let bounds = ResourceBounds::builder()
            .pass_memory_bytes(attempted - 1)
            .build();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(sibling_bytes).unwrap();
        let refused = ScopedFunctionBody::copy(&source, &memory, &mut || Ok::<_, Stop>(()));
        assert!(
            matches!(refused, Err(ScopedFunctionBodyError::Stopped(Stop::Resource(
            ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, attempted: value, .. }
        ))) if value == attempted)
        );
        assert_eq!(memory.retained_bytes(), sibling_bytes);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }
}

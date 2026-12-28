use precision_bounded_text::{BoundedText, BoundedTextCopyError, TextKind};
use precision_resource_bounds::{MemoryReservation, ResourceAdmission, ScopedMemory};

use super::resolution_admission_error::ResolutionAdmissionError;

/// A validated text copy and its original live backing admission.
pub(super) struct ScopedText<'memory, 'resources, A: ResourceAdmission + ?Sized, K: TextKind> {
    text: BoundedText<K>,
    backing: MemoryReservation<'memory, 'resources, A>,
    frame: MemoryReservation<'memory, 'resources, A>,
}

impl<'memory, 'resources, A: ResourceAdmission + ?Sized, K: TextKind>
    ScopedText<'memory, 'resources, A, K>
{
    /// Validated text while its original backing remains admitted.
    pub(super) const fn text(&self) -> &BoundedText<K> {
        &self.text
    }

    /// Copies scalar by scalar after admitting the exact requested backing.
    pub(super) fn copy<E>(
        source: &BoundedText<K>,
        memory: &'memory ScopedMemory<'resources, A>,
        checkpoint: &mut impl FnMut() -> Result<(), E>,
    ) -> Result<Self, ResolutionAdmissionError<E>>
    where
        E: std::error::Error + From<A::Error> + 'static,
    {
        checkpoint().map_err(ResolutionAdmissionError::Stopped)?;
        let frame = memory
            .reserve(size_of::<Self>() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let backing = memory
            .reserve(source.as_str().len() as u64)
            .map_err(E::from)
            .map_err(ResolutionAdmissionError::Stopped)?;
        let text = source
            .copy_checked(checkpoint)
            .map_err(|error| match error {
                BoundedTextCopyError::Stopped(source) => ResolutionAdmissionError::Stopped(source),
                BoundedTextCopyError::Allocation(source) => {
                    ResolutionAdmissionError::Allocation(source)
                }
            })?;
        Ok(Self {
            text,
            backing,
            frame,
        })
    }

    /// Moves text and both reservations together to an admitted destination.
    pub(super) fn into_parts(
        self,
    ) -> (
        BoundedText<K>,
        MemoryReservation<'memory, 'resources, A>,
        MemoryReservation<'memory, 'resources, A>,
    ) {
        (self.text, self.backing, self.frame)
    }
}

#[cfg(test)]
mod tests {
    use super::ScopedText;
    use precision_resource_bounds::{
        ResourceBound, ResourceBoundError, ResourceBounds, ScopedMemory,
    };

    #[derive(Debug, thiserror::Error)]
    enum Stop {
        #[error("resource refusal")]
        Resource(#[from] ResourceBoundError),
        #[error("checkpoint stopped")]
        Checkpoint,
    }

    #[test]
    fn text_copy_keeps_value_sibling_and_original_stop() {
        let source = crate::SymbolName::new("résultat").unwrap();
        let bounds = ResourceBounds::default();
        let memory = ScopedMemory::new(&bounds);
        let sibling = memory.reserve(size_of::<u64>() as u64).unwrap();
        let copy = ScopedText::copy(&source, &memory, &mut || Ok::<_, Stop>(())).unwrap();
        let (text, backing, frame) = copy.into_parts();
        assert_eq!(text, source);
        drop(text);
        drop(backing);
        drop(frame);
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        let mut checks = 0;
        let stopped = ScopedText::copy(&source, &memory, &mut || {
            checks += 1;
            if checks == 4 {
                Err(Stop::Checkpoint)
            } else {
                Ok(())
            }
        });
        assert!(matches!(
            stopped,
            Err(super::ResolutionAdmissionError::Stopped(Stop::Checkpoint))
        ));
        assert_eq!(memory.retained_bytes(), size_of::<u64>() as u64);
        drop(sibling);
        assert_eq!(memory.retained_bytes(), 0);
    }

    #[test]
    fn text_copy_refuses_one_below_and_progresses_at_the_admitted_peak() {
        let source = crate::CommentText::new("résultat\nvalidé").unwrap();
        let sibling_bytes = size_of::<u64>() as u64;
        let frame_bytes =
            size_of::<ScopedText<'_, '_, ResourceBounds, crate::CommentKind>>() as u64;
        let exact = sibling_bytes + frame_bytes + source.as_str().len() as u64;
        for limit in [exact - 1, exact] {
            let bounds = ResourceBounds::builder().pass_memory_bytes(limit).build();
            let memory = ScopedMemory::new(&bounds);
            let sibling = memory.reserve(sibling_bytes).unwrap();
            let copied = ScopedText::copy(&source, &memory, &mut || Ok::<_, Stop>(()));
            if limit < exact {
                assert!(
                    matches!(copied, Err(super::ResolutionAdmissionError::Stopped(Stop::Resource(
                    ResourceBoundError::LimitReached { bound: ResourceBound::PassMemory, limit: actual, attempted }
                ))) if actual == limit && attempted == exact)
                );
            } else {
                let copied = copied.unwrap();
                let (text, backing, frame) = copied.into_parts();
                assert_eq!(text, source);
                drop(text);
                drop(backing);
                drop(frame);
            }
            assert_eq!(memory.retained_bytes(), sibling_bytes);
            drop(sibling);
        }
    }
}

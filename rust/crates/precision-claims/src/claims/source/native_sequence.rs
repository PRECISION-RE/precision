use std::{fmt, ops::ControlFlow};

use precision_wire_model::{
    ProjectionError, SourceContext, SourcePosition, checked_workspace_size,
};

use crate::claims::{IdHasher, identity_elements::IdentityElements};

use super::error::ContentProjectionError;

/// Decoder of one member, returning the bytes that follow it.
type ReadMember<T> = fn(&[u8]) -> Option<(T, &[u8])>;

/// A sequence proved by the stored format, with its exact immutable member bytes.
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct StoredNativeSequence<'source, T> {
    source: &'source [u8],
    position: SourcePosition,
    count: u64,
    read: ReadMember<T>,
}

impl<T> fmt::Debug for StoredNativeSequence<'_, T> {
    fn fmt(&self, debug: &mut fmt::Formatter<'_>) -> fmt::Result {
        debug
            .debug_struct("StoredNativeSequence")
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}

impl<'source, T> StoredNativeSequence<'source, T> {
    /// Supplies the same members and decoder that proved the checked field.
    #[must_use]
    pub const fn new(
        source: &'source [u8],
        position: SourcePosition,
        count: u64,
        read: ReadMember<T>,
    ) -> Self {
        Self {
            source,
            position,
            count,
            read,
        }
    }

    pub(super) fn under(
        &self,
        context: &SourceContext<'_>,
    ) -> impl IdentityElements<Element = T, Error = ContentProjectionError, Stop = ()> {
        CheckedNativeMembers {
            sequence: self,
            context: *context,
        }
    }

    /// Appends a proved sequence within the caller's existing identity frame.
    pub(super) fn append_admitted(
        &self,
        hasher: &mut IdHasher,
        append: fn(&mut IdHasher, T),
        check: &impl Fn(Option<SourcePosition>) -> Result<ControlFlow<()>, ProjectionError>,
    ) -> Result<ControlFlow<()>, ProjectionError> {
        if check(None)?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        hasher.number(self.count);
        super::identity::in_admitted_identity_scratch(|| {
            self.walk(&mut |at| check(at), &mut |value| append(hasher, value))
        })
    }

    /// Traverses the proved members under a caller-admitted cursor frame.
    pub(super) fn walk(
        &self,
        checkpoint: &mut impl FnMut(Option<SourcePosition>) -> Result<ControlFlow<()>, ProjectionError>,
        visitor: &mut impl FnMut(T),
    ) -> Result<ControlFlow<()>, ProjectionError> {
        let mut source = self.source;
        let mut remaining = self.count;
        while remaining != 0 {
            let consumed = self.source.len() - source.len();
            let offset = self
                .position
                .value()
                .checked_add(consumed)
                .ok_or(ProjectionError::UnreportedTypedFailure)?;
            if checkpoint(Some(SourcePosition::new(offset)))?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
            let Some((member, tail)) = (self.read)(source) else {
                return Err(ProjectionError::UnreportedTypedFailure);
            };
            if tail.len() >= source.len() {
                return Err(ProjectionError::UnreportedTypedFailure);
            }
            visitor(member);
            source = tail;
            remaining -= 1;
        }
        if !source.is_empty() {
            return Err(ProjectionError::UnreportedTypedFailure);
        }
        checkpoint(None)
    }

    pub(super) fn cursor_bytes() -> usize {
        size_of::<(&Self, &SourceContext<'_>, &mut (), &[u8], u64)>()
            + size_of::<(usize, SourcePosition)>()
                .max(size_of::<Option<(T, &[u8])>>())
                .max(size_of::<Result<ControlFlow<()>, ProjectionError>>())
    }

    pub(super) fn identity_cursor_bytes() -> usize {
        let frame = size_of::<(
            &Self,
            &SourceContext<'_>,
            &mut IdHasher,
            fn(&mut IdHasher, T),
        )>();
        let boundary = size_of::<(Result<ControlFlow<()>, ProjectionError>, ControlFlow<()>)>();
        frame + Self::cursor_bytes().max(boundary)
    }
}

struct CheckedNativeMembers<'proof, 'source, 'account, T> {
    sequence: &'proof StoredNativeSequence<'source, T>,
    context: SourceContext<'account>,
}

impl<T> IdentityElements for CheckedNativeMembers<'_, '_, '_, T> {
    type Element = T;
    type Error = ContentProjectionError;
    type Stop = ();

    fn element_count(&self) -> Result<ControlFlow<(), u64>, Self::Error> {
        Ok(self
            .context
            .checkpoint()?
            .map_continue(|()| self.sequence.count))
    }

    #[expect(clippy::mut_mut, reason = "the charged frame holds this reborrow")]
    fn visit_elements(self, visitor: &mut dyn FnMut(T)) -> Result<ControlFlow<()>, Self::Error> {
        type Replay = Result<ControlFlow<()>, ProjectionError>;
        let mut visit = visitor;
        let replay = || {
            self.sequence
                .walk(&mut |at| native_checkpoint(&self.context, at), &mut visit)
                .map_err(ContentProjectionError::from)
        };
        let bytes = checked_workspace_size(
            0,
            &[
                size_of::<Self>(),
                size_of::<&mut dyn FnMut(T)>(),
                size_of::<&mut &mut dyn FnMut(T)>(),
                size_of_val(&replay),
                StoredNativeSequence::<T>::cursor_bytes(),
                size_of::<Replay>(),
                size_of::<Option<Result<ControlFlow<()>, ContentProjectionError>>>(),
            ],
        )?;
        let outcome =
            self.context
                .with_local_scratch(bytes, replay, ContentProjectionError::from)?;
        Ok(outcome.continue_value().unwrap_or(ControlFlow::Break(())))
    }
}

pub(super) fn native_checkpoint(
    context: &SourceContext<'_>,
    position: Option<SourcePosition>,
) -> Result<ControlFlow<()>, ProjectionError> {
    match position {
        Some(position) => context.checkpoint_at(position),
        None => context.checkpoint(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admitted_sequence_hashes_the_same_count_and_members() {
        fn read_member(source: &[u8]) -> Option<(u8, &[u8])> {
            source.split_first().map(|(&member, tail)| (member, tail))
        }

        let members = [3_u8, 8, 13];
        let mut expected = IdHasher::new("native sequence proof");
        assert!(
            expected
                .elements_from(members.into_iter(), |hash, member| {
                    hash.number(u64::from(member));
                })
                .unwrap()
                .is_continue()
        );

        let context = SourceContext::refusing();
        let mut actual = IdHasher::new("native sequence proof");
        let proof = StoredNativeSequence::new(&members, SourcePosition::new(29), 3, read_member);
        let append = |hash: &mut IdHasher, member| hash.number(u64::from(member));
        let check = |position| native_checkpoint(&context, position);
        assert!(
            proof
                .append_admitted(&mut actual, append, &check)
                .unwrap()
                .is_continue()
        );
        assert_eq!(actual.finish(), expected.finish());

        let incomplete =
            StoredNativeSequence::new(&members, SourcePosition::new(29), 2, read_member);
        assert_eq!(
            incomplete.append_admitted(&mut IdHasher::new("native sequence proof"), append, &check),
            Err(ProjectionError::UnreportedTypedFailure),
        );
    }
}

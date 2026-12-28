use super::tag_decoder::TagDecoder;
use std::error::Error;
use std::ops::ControlFlow;

use crate::source::buffered::acquire_owned_source_with_context;
use crate::{ScratchGrant, ScratchRefusal, SourceContext, SourceValue, TaggedSourceError};

pub(super) struct TagAcquisition<'account, Tag> {
    selection: TagSelection<Tag>,
    _residency: ScratchGrant<'account>,
}

pub(super) struct TagSelection<Tag> {
    name: &'static str,
    tag: Option<Tag>,
}

impl<Tag> TagSelection<Tag> {
    pub(super) const fn new(name: &'static str) -> Self {
        Self { name, tag: None }
    }
}

impl<'account, Tag> TagAcquisition<'account, Tag> {
    pub(super) fn new(
        context: &SourceContext<'account>,
        name: &'static str,
    ) -> Result<Self, ScratchRefusal> {
        let residency = context.reserve(1, u64::try_from(size_of::<Self>()).unwrap_or(u64::MAX))?;
        Ok(Self {
            selection: TagSelection::new(name),
            _residency: residency,
        })
    }

    pub(super) fn selection_mut(&mut self) -> &mut TagSelection<Tag> {
        &mut self.selection
    }

    pub(super) fn finish<E: Error + 'static>(&self) -> Result<&Tag, TaggedSourceError<E>> {
        self.selection.finish()
    }
}

impl<Tag> TagSelection<Tag> {
    pub(super) fn visit<E: Error + 'static>(
        &mut self,
        context: Option<&SourceContext<'_>>,
        is_tag: bool,
        value: &dyn SourceValue,
        decode: TagDecoder<'_, Tag, E>,
    ) -> Result<ControlFlow<()>, TaggedSourceError<E>> {
        if is_tag {
            if self.tag.is_some() {
                return Err(TaggedSourceError::Duplicate { name: self.name });
            }
            decode(value)
                .map(|tag| match tag {
                    ControlFlow::Continue(tag) => {
                        self.tag = Some(tag);
                        ControlFlow::Continue(())
                    }
                    ControlFlow::Break(()) => ControlFlow::Break(()),
                })
                .map_err(|source| TaggedSourceError::Tag { source })
        } else {
            match context {
                Some(context) => acquire_non_tag(context, value),
                None => acquire_owned_source_with_context(None, value, &mut |_| {
                    ControlFlow::Continue(())
                })
                .map(ControlFlow::from)
                .map_err(|source| TaggedSourceError::Acquisition { source }),
            }
        }
    }

    pub(super) fn finish<E: Error + 'static>(&self) -> Result<&Tag, TaggedSourceError<E>> {
        self.tag
            .as_ref()
            .ok_or(TaggedSourceError::Missing { name: self.name })
    }
}

fn acquire_non_tag<E: Error + 'static>(
    context: &SourceContext<'_>,
    value: &dyn SourceValue,
) -> Result<ControlFlow<()>, TaggedSourceError<E>> {
    match context
        .local_source_checkpoint()
        .map_err(|source| TaggedSourceError::Projection { source })?
    {
        Some(ControlFlow::Continue(())) => {
            return crate::source::buffered::check_owned_source_locally(
                context,
                value,
                |source| TaggedSourceError::Projection { source },
                |source| TaggedSourceError::Acquisition { source },
            )
            .map(ControlFlow::from);
        }
        Some(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
        None => {}
    }
    if crate::projection_checkpoint()
        .map_err(|source| TaggedSourceError::Projection { source })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let _scope = crate::traversal::root_scope::RootScope::enter();
    let bytes =
        size_of::<Result<ControlFlow<(), crate::OwnedSource<'_, '_>>, crate::ProjectionError>>()
            .saturating_add(size_of::<crate::OwnedAcquisitionResult<'_>>())
            .saturating_add(size_of::<
                Result<crate::Projection, crate::BufferedSourceError>,
            >())
            .saturating_add(size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>())
            .saturating_add(size_of::<ScratchGrant<'_>>())
            .saturating_add(size_of::<Result<ControlFlow<()>, TaggedSourceError<E>>>());
    let frame = context.reserve(1, u64::try_from(bytes).unwrap_or(u64::MAX));
    if crate::projection_checkpoint()
        .map_err(|source| TaggedSourceError::Projection { source })?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let frame = frame.map_err(|source| TaggedSourceError::Projection {
        source: source.into(),
    })?;
    let outcome = match crate::OwnedSource::new(context, value) {
        Ok(ControlFlow::Continue(owned)) => {
            let acquired = owned.check_acquisition();
            match acquired.outcome() {
                Ok(outcome) => Ok(ControlFlow::from(*outcome)),
                Err(source) => Err(TaggedSourceError::Acquisition { source: *source }),
            }
        }
        Ok(ControlFlow::Break(())) => Ok(ControlFlow::Break(())),
        Err(source) => Err(TaggedSourceError::Projection {
            source: crate::traversal::root_scope::record_fault(source),
        }),
    };
    drop(frame);
    if outcome.is_ok()
        && crate::projection_checkpoint()
            .map_err(|source| TaggedSourceError::Projection { source })?
            .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::test_support::LimitedScratchAccount;
    use std::convert::Infallible;

    #[test]
    fn selected_tag_remains_admitted_until_its_owner_is_dropped() {
        let bytes = size_of::<TagAcquisition<'_, [u8; 128]>>() as u64;
        for limit in [32 + bytes - 1, 32 + bytes] {
            let account = LimitedScratchAccount::new(limit);
            let context = SourceContext::charged(&account);
            let sibling = context.reserve(1, 32).unwrap();
            let state = TagAcquisition::new(&context, "kind");
            if limit == 32 + bytes {
                let mut state: TagAcquisition<'_, [u8; 128]> = state.unwrap();
                state.selection.tag = Some([7; 128]);
                assert_eq!(state.finish::<Infallible>().unwrap(), &[7; 128]);
                assert_eq!(account.retained(), limit);
                drop(state);
            } else {
                assert!(matches!(state, Err(ScratchRefusal)));
            }
            assert_eq!(account.retained(), 32);
            drop(sibling);
            assert_eq!(account.retained(), 0);
        }
    }

    #[test]
    fn non_tag_acquisition_remains_required_after_the_tag() {
        use crate::{BufferedAcquisitionError, BufferedSourceError, SourceVisitor};
        use std::cell::Cell;

        #[derive(Debug)]
        struct Unavailable<'a>(&'a Cell<usize>);
        impl SourceValue for Unavailable<'_> {
            fn visit_source_root(&self, _: &mut SourceVisitor<'_>) -> ControlFlow<()> {
                panic!()
            }
            fn visit_buffered_source_root(
                &self,
                _: &mut SourceVisitor<'_>,
            ) -> Result<ControlFlow<()>, BufferedSourceError> {
                self.0.set(self.0.get() + 1);
                Err(BufferedSourceError::Acquisition(
                    BufferedAcquisitionError::UnavailableRoot,
                ))
            }
        }
        let account = LimitedScratchAccount::new(u64::MAX);
        let context = SourceContext::charged(&account);
        let sibling = context.reserve(1, 32).unwrap();
        let mut state: TagAcquisition<'_, usize> = TagAcquisition::new(&context, "kind").unwrap();
        state.selection.tag = Some(7);
        let calls = Cell::new(0);
        let outcome = state.selection_mut().visit(
            Some(&context),
            false,
            &Unavailable(&calls),
            &mut |_| -> Result<ControlFlow<(), usize>, Infallible> { panic!("non-tag decoded") },
        );
        assert!(matches!(
            outcome,
            Err(TaggedSourceError::Acquisition {
                source: BufferedSourceError::Acquisition(BufferedAcquisitionError::UnavailableRoot)
            })
        ));
        assert_eq!(calls.get(), 1);
        assert_eq!(*state.finish::<Infallible>().unwrap(), 7);
        drop(state);
        assert_eq!(account.retained(), 32);
        drop(sibling);
        assert_eq!(account.retained(), 0);
    }
}

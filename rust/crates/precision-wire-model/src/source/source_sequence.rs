use std::ops::ControlFlow;

use super::replay_sealed::Sealed;
use super::scoped_replay::scoped_replay;
use super::{
    SourceChildResume, SourceOccurrence, SourcePosition, SourceReplay, SourceReplayToken,
    SourceSequenceProvider, SourceValue, SourceVisitor,
};

/// Opaque element view whose replay authority belongs to this live scope.
#[derive(Debug)]
pub struct SourceSequence<'provider> {
    provider: &'provider dyn SourceSequenceProvider,
}

/// Resume authority issued by a live, verified sequence step.
#[derive(Debug)]
pub struct SourceSequenceResume<'source> {
    source: &'source SourceSequence<'source>,
    header: SourceChildResume,
}

impl SourceSequenceResume<'_> {
    /// Original provider-owned element position.
    #[must_use]
    pub const fn position(&self) -> SourcePosition {
        SourcePosition::new(self.header.start)
    }
}

/// One selection request issued only to the provider of the original scope.
#[derive(Debug)]
pub struct SourceSequenceAdvance<'source> {
    previous: Option<SourceSequenceResume<'source>>,
}

impl SourceSequenceAdvance<'_> {
    /// Consumes the request and returns its admitted previous coordinates.
    #[must_use]
    pub fn previous(self) -> Option<SourceChildResume> {
        self.previous.map(|resume| resume.header)
    }
}

impl<'provider> SourceSequence<'provider> {
    pub(super) fn provider(&self) -> &dyn SourceSequenceProvider {
        self.provider
    }

    pub(super) fn new(provider: &'provider dyn SourceSequenceProvider) -> Self {
        Self { provider }
    }

    /// Whether complete observations under this view use one validated immutable sequence.
    ///
    /// This does not suppress original provider or checkpoint refusals during replay.
    #[must_use]
    pub fn has_stable_elements(&self) -> bool {
        self.provider.has_stable_elements()
    }

    /// Whether this verified sequence can select separate element positions.
    #[must_use]
    pub fn can_step_elements(&self) -> bool {
        self.provider.has_stable_elements() && self.provider.can_step_elements()
    }

    /// Finishes the preceding element and issues this sequence's next resume.
    ///
    /// Stops before any provider effect if the resume belongs to another scope.
    /// A successful empty selection means this sequence ended.
    pub fn next_element<'source>(
        &'source self,
        previous: Option<SourceSequenceResume<'source>>,
    ) -> ControlFlow<(), Option<SourceSequenceResume<'source>>> {
        if let Some(previous) = &previous
            && !std::ptr::eq(previous.source, self)
        {
            crate::traversal::root_scope::record_fault(
                super::SourceReplayError::ForeignOwner {
                    position: previous.position(),
                }
                .into(),
            );
            return ControlFlow::Break(());
        }
        if !matches!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        ) || !self.can_step_elements()
            || !matches!(
                crate::projection_checkpoint(),
                Ok(ControlFlow::Continue(()))
            )
        {
            return ControlFlow::Break(());
        }
        let selected = self
            .provider
            .next_element(SourceSequenceAdvance { previous })?;
        if !matches!(
            crate::projection_checkpoint(),
            Ok(ControlFlow::Continue(()))
        ) {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(selected.map(|header| SourceSequenceResume {
            source: self,
            header,
        }))
    }

    /// Projects the sequence after its first element.
    /// Replay authority belongs to the derived live scope.
    pub fn visit_source_tail(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()> {
        super::container_projection::source_sequence_tail_root(self.provider, visitor)
    }

    /// Stops before the next element when the callback breaks.
    pub fn visit_source_elements(
        &self,
        visitor: &mut dyn FnMut(&dyn SourceValue) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.visit_element_occurrences(&mut |occurrence| visitor(&occurrence))
    }

    /// Supplies replay authority scoped to this same enclosing container view.
    pub fn visit_element_occurrences<'source>(
        &'source self,
        visitor: &mut dyn FnMut(SourceOccurrence<'source>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        self.provider
            .visit_element_positions(&mut |position| visitor(SourceOccurrence::at(self, position)))
    }
}

impl Sealed for SourceSequence<'_> {}
impl SourceReplay for SourceSequence<'_> {
    fn buffered_consumption(&self) -> crate::BufferedConsumption {
        self.provider.buffered_consumption()
    }

    fn inherited_normalization(&self) -> Option<crate::BufferedNormalization<'_>> {
        self.provider
            .buffered_normalization()?
            .forward(self.provider, self)
    }

    fn visit_staged_source_position(
        &self,
        replay: SourceReplayToken<'_>,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::ProjectionError> {
        super::scoped_fallible_replay::scoped_fallible_replay(self, &replay, |position| {
            self.provider
                .visit_staged_source_position(position, visitor)
        })
    }

    fn visit_buffered_source_position(
        &self,
        replay: SourceReplayToken<'_>,
        visitor: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, super::BufferedSourceError> {
        super::scoped_fallible_replay::scoped_fallible_replay(self, &replay, |position| {
            self.provider
                .visit_buffered_source_position(position, visitor)
        })
    }

    fn visit_source_position(
        &self,
        replay: SourceReplayToken<'_>,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()> {
        scoped_replay(self, self.provider, &replay, visitor)
    }
}

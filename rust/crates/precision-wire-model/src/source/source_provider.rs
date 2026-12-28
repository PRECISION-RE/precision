use std::fmt::Debug;
use std::ops::ControlFlow;

use super::{SourcePosition, SourceVisitor};

/// Raw immutable source provider used only behind a scoped source view.
///
/// Implementations retain their original transport failures and validate provider-owned positions.
pub trait SourceProvider: Debug {
    /// Scoped operation inherited by acquired descendants; this grants no acquisition capability.
    fn buffered_consumption(&self) -> crate::BufferedConsumption {
        crate::BufferedConsumption::Owned
    }

    /// Reports an existing normalization only when every delivered descendant retains it.
    ///
    /// The proof is accepted only for the provider that owns the admitted normalization.
    fn buffered_normalization(&self) -> Option<crate::BufferedNormalization<'_>> {
        None
    }

    /// Prepares one authorized value without acquiring the complete subtree.
    ///
    /// # Errors
    /// Unavailable representation capability or original scoped source refusal.
    fn visit_staged_source_position(
        &self,
        position: SourcePosition,
        _: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::ProjectionError> {
        Err(crate::SourceStagingError::Unavailable { position }.into())
    }

    /// Checks the physical container before staged acquisition.
    /// A stopped source returns `ControlFlow::Break` before acquisition.
    ///
    /// # Errors
    /// Unavailable capability or original provider admission failure.
    fn check_buffered_container(&self) -> Result<ControlFlow<()>, super::BufferedSourceError> {
        Err(super::BufferedSourceError::Acquisition(
            crate::BufferedAcquisitionError::UnavailableContainer,
        ))
    }

    /// Acquires the complete subtree before delivering its buffered representation.
    ///
    /// Raw providers have no buffered capability by default.
    /// Transport and admission causes remain with the provider's checked entrance.
    ///
    /// # Errors
    /// Missing audited acquisition capability.
    fn visit_buffered_source_position(
        &self,
        position: SourcePosition,
        _: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, super::BufferedSourceError> {
        Err(super::BufferedSourceError::Acquisition(
            crate::BufferedAcquisitionError::Unavailable { position },
        ))
    }

    /// Delivers a previously acquired occurrence from this exact immutable provider.
    ///
    /// A provider that cannot guarantee that acquisition and delivery use the same immutable source
    /// and consumed depth returns `None` before any effects. A provider that supports reuse still
    /// observes the current checkpoint and supplies the ordinary buffered representation.
    ///
    /// # Errors
    /// Original scoped source refusal while delivering the buffered representation.
    fn visit_acquired_source_position(
        &self,
        _: super::AcquiredSourcePosition<'_>,
        _: &mut SourceVisitor<'_>,
    ) -> Option<Result<ControlFlow<()>, super::BufferedSourceError>> {
        None
    }

    /// Delivers one provider-owned value without scanning its predecessors.
    fn visit_source_position(
        &self,
        position: SourcePosition,
        visitor: &mut SourceVisitor<'_>,
    ) -> ControlFlow<()>;
}

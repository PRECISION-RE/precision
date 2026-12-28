use std::fmt::Debug;
use std::ops::ControlFlow;

use super::SourceVisitor;

/// Immutable source structure delivered inside one checked callback.
///
/// This capability alone certifies no model validity or resource admission.
pub trait SourceValue: Debug {
    /// Scoped operation inherited by acquired descendants; this grants no acquisition capability.
    fn buffered_consumption(&self) -> crate::BufferedConsumption {
        crate::BufferedConsumption::Owned
    }

    /// Returns the provider-bound normalization of a replay from an acquired scope.
    fn inherited_normalization(&self) -> Option<crate::BufferedNormalization<'_>> {
        None
    }

    /// Prepares format representation without acquiring the complete subtree.
    ///
    /// # Errors
    /// Unavailable preparation or an original scoped source refusal.
    fn visit_staged_source_root(
        &self,
        _: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, crate::ProjectionError> {
        Err(crate::SourceStagingError::UnavailableRoot.into())
    }

    /// Acquires the complete root before buffered representation delivery.
    ///
    /// # Errors
    /// Unavailable acquisition or an original provider refusal.
    fn visit_buffered_source_root(
        &self,
        _: &mut SourceVisitor<'_>,
    ) -> Result<ControlFlow<()>, super::BufferedSourceError> {
        Err(super::BufferedSourceError::Acquisition(
            crate::BufferedAcquisitionError::UnavailableRoot,
        ))
    }

    /// Delivers one root; borrowed nodes cannot escape the callback.
    fn visit_source_root(&self, visitor: &mut SourceVisitor<'_>) -> ControlFlow<()>;
}

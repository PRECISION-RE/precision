use std::ops::ControlFlow;

use super::TableMetadataSource;

/// Scoped metadata observation with immediate stop and no escaping guard borrow.
pub type TableMetadataVisitor<'visitor> =
    dyn for<'metadata> FnMut(&'metadata dyn TableMetadataSource) -> ControlFlow<()> + 'visitor;

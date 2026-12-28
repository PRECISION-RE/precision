use std::{error::Error, ops::ControlFlow};

use crate::{CollectionSourceError, ScratchGrant, SourceContext, projection_checkpoint};

/// Admits the concrete borrowed consumer before collection producer preparation.
pub(in crate::source) fn admit<'account, E: Error + 'static, Consumer: ?Sized>(
    context: &SourceContext<'account>,
    consumer: &Consumer,
) -> Result<ControlFlow<(), ScratchGrant<'account>>, CollectionSourceError<E>> {
    admit_bytes(context, size_of_val(consumer))
}

/// Admits a known concrete consumer before its value is formed.
pub(in crate::source) fn admit_bytes<'account, E: Error + 'static>(
    context: &SourceContext<'account>,
    consumer_bytes: usize,
) -> Result<ControlFlow<(), ScratchGrant<'account>>, CollectionSourceError<E>> {
    if projection_checkpoint()
        .map_err(CollectionSourceError::Producer)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    let bytes = consumer_bytes.saturating_add(size_of::<ScratchGrant<'account>>());
    let grant = context
        .reserve(1, u64::try_from(bytes).unwrap_or(u64::MAX))
        .map_err(|source| crate::traversal::root_scope::record_fault(source.into()));
    if projection_checkpoint()
        .map_err(CollectionSourceError::Producer)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    Ok(ControlFlow::Continue(
        grant.map_err(CollectionSourceError::Producer)?,
    ))
}

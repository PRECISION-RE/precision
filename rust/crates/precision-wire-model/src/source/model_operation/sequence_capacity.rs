use std::{collections::TryReserveError, ops::ControlFlow};

use super::ModelOperation;
use crate::{ProjectionError, ScratchGrant, ScratchRefusal};

const FIRST_CAPACITY: usize = 4;
const GROWTH_FACTOR: usize = 2;

impl<'account, E> ModelOperation<'_, 'account, '_, E>
where
    E: From<ProjectionError> + From<ScratchRefusal>,
{
    /// Append one constructed element under the same grants as [`Self::reserve_sequence`].
    ///
    /// # Errors
    /// The original refusal to admit, allocate or transfer sequence storage.
    pub fn push_sequence<T>(
        &self,
        values: &mut Vec<T>,
        charged: &mut Option<ScratchGrant<'account>>,
        value: T,
        allocation: fn(TryReserveError) -> E,
    ) -> Result<ControlFlow<()>, E> {
        if self
            .reserve_sequence(values, charged, 1, allocation)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        values.push(value);
        Ok(ControlFlow::Continue(()))
    }

    /// Makes room for the next elements of a constructed sequence under its original account.
    ///
    /// Start with an empty vector and no grant. Keep both together across calls and drop the
    /// vector before its grant, or transfer the final grant with [`Self::retain_capacity`].
    /// Both allocations remain charged until the previous storage is destroyed.
    ///
    /// # Errors
    /// Original admission, size, allocation or projection refusal without a checked reporter.
    pub fn reserve_sequence<T>(
        &self,
        values: &mut Vec<T>,
        charged: &mut Option<ScratchGrant<'account>>,
        additional: usize,
        allocation: fn(TryReserveError) -> E,
    ) -> Result<ControlFlow<()>, E> {
        match crate::projection_checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => return self.fail(source.into()),
        }
        if additional <= values.capacity() - values.len() {
            return Ok(ControlFlow::Continue(()));
        }
        let Some(needed) = values.len().checked_add(additional) else {
            return self.fail(ProjectionError::WorkspaceSizeOverflow.into());
        };
        let next = if values.capacity() == 0 {
            FIRST_CAPACITY.max(needed)
        } else {
            let Some(grown) = values.capacity().checked_mul(GROWTH_FACTOR) else {
                return self.fail(ProjectionError::WorkspaceSizeOverflow.into());
            };
            grown.max(needed)
        };
        let (Ok(count), Ok(size)) = (u64::try_from(next), u64::try_from(size_of::<T>())) else {
            return self.fail(ProjectionError::WorkspaceSizeOverflow.into());
        };
        let context = self.context();
        let next_grant = match context.reserve(count, size) {
            Ok(grant) => grant,
            Err(source) => return self.fail(source.into()),
        };
        match context.checkpoint() {
            Ok(ControlFlow::Continue(())) => {}
            Ok(ControlFlow::Break(())) => return Ok(ControlFlow::Break(())),
            Err(source) => return self.fail(source.into()),
        }
        let mut replacement = Vec::new();
        // A fresh non-ZST Vec with the global allocator has the requested exact capacity.
        if let Err(source) = replacement.try_reserve_exact(next) {
            return self.fail(allocation(source));
        }
        replacement.append(values);
        let previous = std::mem::replace(values, replacement);
        let previous_grant = charged.replace(next_grant);
        drop(previous);
        drop(previous_grant);
        match context.checkpoint() {
            Ok(flow) => Ok(flow),
            Err(source) => self.fail(source.into()),
        }
    }
}

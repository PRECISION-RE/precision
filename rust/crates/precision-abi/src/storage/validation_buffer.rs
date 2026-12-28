use std::ops::ControlFlow;

use precision_wire_model::{
    ProjectionError, ScratchGrant, ScratchRefusal, SourceContext, projection_checkpoint,
};

use super::value_storage::ValueStorageSourceError;

/// Contiguous storage-validation workspace with its current original-account grant.
#[derive(Debug)]
pub(super) struct ValidationBuffer<'account, Entry> {
    pub(super) entries: Vec<Entry>,
    grant: Option<ScratchGrant<'account>>,
}

const INITIAL_CAPACITY: usize = 4;

impl<'account, Entry: Copy> ValidationBuffer<'account, Entry> {
    pub(super) const fn new() -> Self {
        Self {
            entries: Vec::new(),
            grant: None,
        }
    }

    pub(super) fn sort_workspace_bytes() -> Result<u64, ValueStorageSourceError> {
        const {
            precision_wire_model::checked_workspace_size(
                0,
                &[
                    size_of::<(&SourceContext<'_>, &mut [Entry], usize)>(),
                    size_of::<std::ops::Range<usize>>(),
                    size_of::<usize>(),
                    size_of::<usize>(),
                    size_of::<usize>(),
                    size_of::<Entry>(),
                    size_of::<Result<ControlFlow<()>, ProjectionError>>(),
                    size_of::<Result<ControlFlow<()>, ValueStorageSourceError>>(),
                    size_of::<Result<ScratchGrant<'_>, ScratchRefusal>>(),
                    size_of::<ScratchGrant<'_>>(),
                ],
            )
        }
        .map_err(ValueStorageSourceError::Projection)
    }

    pub(super) fn admit_sort(
        context: &SourceContext<'account>,
    ) -> Result<ControlFlow<(), ScratchGrant<'account>>, ValueStorageSourceError> {
        if context
            .checkpoint()
            .map_err(ValueStorageSourceError::Projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        let workspace = context.reserve(1, Self::sort_workspace_bytes()?);
        if projection_checkpoint()
            .map_err(ValueStorageSourceError::Projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(workspace?))
    }

    /// Selects growth failure before either capacity grant can retire.
    pub(super) fn push_charged(
        &mut self,
        context: &SourceContext<'account>,
        entry: Entry,
        report: impl FnOnce(ValueStorageSourceError) -> Result<ControlFlow<()>, ValueStorageSourceError>,
    ) -> Result<ControlFlow<()>, ValueStorageSourceError> {
        if projection_checkpoint()
            .map_err(ValueStorageSourceError::Projection)?
            .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        if self.entries.len() == self.entries.capacity() {
            let Some(capacity) = self.entries.capacity().checked_mul(2) else {
                return report(ValueStorageSourceError::Projection(
                    ProjectionError::WorkspaceSizeOverflow,
                ));
            };
            let capacity = capacity.max(INITIAL_CAPACITY);
            let (Ok(count), Ok(element_size)) =
                (u64::try_from(capacity), u64::try_from(size_of::<Entry>()))
            else {
                return report(ValueStorageSourceError::Projection(
                    ProjectionError::WorkspaceSizeOverflow,
                ));
            };
            let grant = context.reserve(count, element_size);
            if projection_checkpoint()
                .map_err(ValueStorageSourceError::Projection)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let grant = match grant {
                Ok(grant) => grant,
                Err(source) => return report(ValueStorageSourceError::Scratch(source)),
            };
            let mut replacement = Vec::new();
            // An empty standard-library Vec allocates the requested layout in the pinned toolchain.
            if let Err(source) = replacement.try_reserve_exact(capacity) {
                return report(ValueStorageSourceError::Allocation(source));
            }
            for item in &self.entries {
                if context
                    .checkpoint()
                    .map_err(ValueStorageSourceError::Projection)?
                    .is_break()
                {
                    return Ok(ControlFlow::Break(()));
                }
                replacement.push(*item);
            }
            let prior_entries = std::mem::replace(&mut self.entries, replacement);
            let prior_grant = self.grant.replace(grant);
            drop(prior_entries);
            drop(prior_grant);
            if projection_checkpoint()
                .map_err(ValueStorageSourceError::Projection)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
        }
        self.entries.push(entry);
        Ok(ControlFlow::Continue(()))
    }

    /// Sorts admitted entries in place without allocating or crossing a pending source stop.
    pub(super) fn sort_charged(
        context: &SourceContext<'_>,
        entries: &mut [Entry],
    ) -> Result<ControlFlow<()>, ValueStorageSourceError>
    where
        Entry: Ord,
    {
        for parent in (0..entries.len() / 2).rev() {
            if Self::sift_down(context, entries, parent)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        for end in (1..entries.len()).rev() {
            if context
                .checkpoint()
                .map_err(ValueStorageSourceError::Projection)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            entries.swap(0, end);
            let (heap, _sorted) = entries.split_at_mut(end);
            if Self::sift_down(context, heap, 0)?.is_break() {
                return Ok(ControlFlow::Break(()));
            }
        }
        Ok(ControlFlow::Continue(()))
    }

    /// Removes adjacent duplicates from the sorted admitted entries.
    #[expect(
        clippy::indexing_slicing,
        reason = "the kept prefix never passes the entry being read"
    )]
    pub(super) fn deduplicate_charged(
        context: &SourceContext<'_>,
        entries: &mut Vec<Entry>,
    ) -> Result<ControlFlow<()>, ValueStorageSourceError>
    where
        Entry: Eq,
    {
        let mut distinct = 0;
        for index in 0..entries.len() {
            if context
                .checkpoint()
                .map_err(ValueStorageSourceError::Projection)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let entry = entries[index];
            if distinct == 0 || entry != entries[distinct - 1] {
                entries[distinct] = entry;
                distinct += 1;
            }
        }
        entries.truncate(distinct);
        Ok(ControlFlow::Continue(()))
    }

    fn sift_down(
        context: &SourceContext<'_>,
        entries: &mut [Entry],
        mut parent: usize,
    ) -> Result<ControlFlow<()>, ValueStorageSourceError>
    where
        Entry: Ord,
    {
        while parent < entries.len() / 2 {
            if context
                .checkpoint()
                .map_err(ValueStorageSourceError::Projection)?
                .is_break()
            {
                return Ok(ControlFlow::Break(()));
            }
            let left = parent * 2 + 1;
            let right = left + 1;
            // An absent right child orders below the left one.
            let child = if entries.get(right) > entries.get(left) {
                right
            } else {
                left
            };
            if entries.get(parent) >= entries.get(child) {
                break;
            }
            entries.swap(parent, child);
            parent = child;
        }
        Ok(ControlFlow::Continue(()))
    }
}

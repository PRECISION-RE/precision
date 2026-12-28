use std::sync::Mutex;

use precision_binary_model::InputIdentity;
use precision_store::{CommittedSnapshot, StoreRead};

use super::{NamespaceSource, PagePosition, PayloadPageRequest};

/// One verified item partition per journal. The identity keeps neither a reader nor rows alive.
/// A cold, busy or poisoned slot always falls back to checking the full partition.
#[derive(Default)]
pub(crate) struct PartitionWitness(Mutex<Option<VerifiedPartition>>);

struct VerifiedPartition {
    snapshot: CommittedSnapshot,
    position: PagePosition,
    source: NamespaceSource,
    binding: InputIdentity,
}

impl PartitionWitness {
    /// Only a continuation on the very same committed bytes can reuse the item and index checks.
    /// The caller still resolves the role and attestation and recomputes the binding on this reader.
    pub(super) fn covers<C>(
        &self,
        reader: &impl StoreRead,
        position: PagePosition,
        request: &PayloadPageRequest<C>,
    ) -> bool {
        if request.after.is_none() || !reader.has_stable_read_view() {
            return false;
        }
        let (Some(snapshot), Some(binding)) = (reader.committed_snapshot(), request.binding) else {
            return false;
        };
        let Ok(slot) = self.0.try_lock() else {
            return false;
        };
        slot.as_ref().is_some_and(|verified| {
            &verified.snapshot == snapshot
                && verified.position == position
                && verified.source == request.source
                && verified.binding == binding
        })
    }

    pub(super) fn record(
        &self,
        reader: &impl StoreRead,
        position: PagePosition,
        source: NamespaceSource,
        binding: InputIdentity,
    ) {
        if reader.has_stable_read_view()
            && let Some(snapshot) = reader.committed_snapshot()
            && let Ok(mut slot) = self.0.try_lock()
        {
            *slot = Some(VerifiedPartition {
                snapshot: snapshot.clone(),
                position,
                source,
                binding,
            });
        }
    }
}

use std::ops::ControlFlow;

use precision_pass_host::{PassBudget, PassStop};
use precision_project_format::decode_record;
use precision_static_analysis::{StaticAnalysis, charge_retained_report};
use precision_store::Store;

use super::StaticCacheError;
use crate::service::derived_cache::CachedRow;
use crate::{CacheKey, Journal};

impl<S: Store> Journal<S> {
    /// Both native consumers account for the complete encoded report even while borrowing it.
    pub(super) fn read_cached_analysis<T>(
        &self,
        key: &CacheKey,
        budget: &mut PassBudget<'_>,
        mut read: impl FnMut(CachedRow<'_>) -> Result<T, PassStop>,
    ) -> Result<ControlFlow<(), Option<T>>, PassStop> {
        let ControlFlow::Continue(cached) = self
            .inspect_cached_row(key, |row| {
                budget.charge_payload(row.payload.len())?;
                read(row)
            })
            .map_err(StaticCacheError::from)
            .map_err(PassStop::failed)?
        else {
            return Ok(ControlFlow::Break(()));
        };
        let result = cached.transpose()?;
        budget.checkpoint()?;
        Ok(ControlFlow::Continue(result))
    }
}

impl CachedRow<'_> {
    /// Canonical verification and decoding share the store's slice.
    pub(super) fn decode_report(&self) -> Result<StaticAnalysis, PassStop> {
        decode_record(self.payload)
            .map_err(|source| StaticCacheError::StoredPayload {
                publication: self.publication,
                content: self.content,
                source,
            })
            .map_err(PassStop::failed)
    }
}

/// Charges the retained report to `budget` and returns the bytes it was charged.
pub(super) fn charge_retained(
    report: &StaticAnalysis,
    budget: &mut PassBudget<'_>,
) -> Result<u64, PassStop> {
    let before = budget.charged_bytes();
    charge_retained_report(report, &[], budget)?;
    Ok(budget.charged_bytes().saturating_sub(before))
}

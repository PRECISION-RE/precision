//! Shared effective response capacity for unary and paged services.

use precision_resource_bounds::ResourceBound;
use precision_store::Store;
use precision_version_control::VersionControl;

use super::api_state::ApiState;

/// Client offer clamped to the configured server response capacity.
pub(crate) fn response_cap<S, V>(state: &ApiState<S, V>, requested: Option<u64>) -> u64
where
    S: Store + Send + Sync + 'static,
    V: VersionControl + 'static,
{
    let configured = state
        .operations()
        .bounds()
        .limit(ResourceBound::ApiResponseSize);
    crate::response::effective_response_capacity(configured, requested)
}

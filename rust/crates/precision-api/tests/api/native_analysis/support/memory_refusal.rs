use precision_contract::precision::analysis::v1 as wire;
use precision_operations::OperationError;
use precision_resource_bounds::{ResourceBound, ResourceBoundError};

/// Checks the original typed memory cause and its complete public diagnostic.
///
/// The cause is a pass-memory refusal at `limit`.
/// The bytes it attempted follow the size of the accounted types, so no figure is written down here.
pub(crate) fn assert_original_memory_refusal(
    cause: &OperationError,
    refusal: &wire::NativeOperationRefusal,
    limit_bytes: u64,
) {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(cause);
    let mut exact_bound = false;
    let mut full_chain = Vec::new();
    while let Some(current) = source {
        full_chain.push(current.to_string());
        if let Some(ResourceBoundError::LimitReached {
            bound,
            attempted,
            limit,
        }) = current.downcast_ref::<ResourceBoundError>()
        {
            exact_bound |=
                *bound == ResourceBound::PassMemory && *limit == limit_bytes && *attempted > *limit;
        }
        source = current.source();
    }
    assert!(
        exact_bound,
        "the original hosted B bound must remain walkable"
    );
    assert_eq!(
        precision_api::ErrorCodes::code(cause).as_str(),
        refusal.code
    );
    assert_eq!(
        full_chain.join(": "),
        refusal.message,
        "the complete actual original B diagnostic must survive"
    );
}

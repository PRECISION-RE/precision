use precision_resource_bounds::{ResourceBound, ResourceBoundError, ResourceBounds};

pub(crate) fn admit_record_size(
    bytes: &[u8],
    bounds: &ResourceBounds,
) -> Result<(), ResourceBoundError> {
    bounds.check(
        ResourceBound::ProjectRecordSize,
        u64::try_from(bytes.len()).unwrap_or(u64::MAX),
    )
}

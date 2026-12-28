use precision_binary_model::VirtualAddress;
use precision_msvc::MsvcMetadataError;
use precision_pass_host::{PassBudget, PassStop};
use precision_resource_bounds::{ItemBoundError, ResourceBound, ResourceBoundError};

/// Checks the bytes a structure at `address` declares against the declared-structure-size bound.
///
/// Returns the typed cause when this structure alone exceeds the bound.
/// The pass continues over the other structures.
/// Other bounds and the deadline still stop the pass.
///
/// # Errors
/// A pass stop other than the declared-structure-size bound.
pub(crate) fn declared_structure_refusal(
    budget: &PassBudget<'_>,
    address: VirtualAddress,
    declared_bytes: u64,
) -> Result<Option<MsvcMetadataError>, PassStop> {
    match budget
        .context()
        .resources()
        .check_item(ResourceBound::DeclaredStructureSize, declared_bytes)
    {
        Ok(()) => Ok(None),
        Err(ItemBoundError::Refused(refusal)) => match *refusal.cause() {
            ResourceBoundError::LimitReached {
                bound: ResourceBound::DeclaredStructureSize,
                limit,
                attempted,
            } => Ok(Some(MsvcMetadataError::DeclaredStructureSize {
                address,
                limit_bytes: limit,
                attempted_bytes: attempted,
            })),
            cause => Err(PassStop::from(cause)),
        },
        Err(ItemBoundError::Run(cause)) => Err(PassStop::from(cause)),
    }
}

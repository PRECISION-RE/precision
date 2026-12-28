//! Pass memory of one publication or read: its namespace and the resolution view it consults.

use super::{DerivedError, DerivedNamespace};
use crate::derived::accounting::add;
use precision_claims::Resolution;
use precision_claims::{Claim, NativeQualification, ReadCertificate};
use precision_project_format::encode_record;
use precision_resource_bounds::{ResourceAdmission, ResourceBound};

/// Stored record length of the claims, reads and qualification one namespace holds: the retained memory of its header.
pub(crate) fn namespace_memory(held: &DerivedNamespace) -> Result<u64, DerivedError> {
    parts_memory(&held.claims, Some(&held.reads), held.qualification.as_ref())
}

/// Stored record length of the given claims, reads and qualification, the sum of the length of the record each of them
/// is stored as: the unit of every pass memory charge of a serialized value, which the verifier of the stored rows sums
/// again from the lengths of the values it walks.
pub(crate) fn parts_memory(
    claims: &[Claim],
    reads: Option<&ReadCertificate>,
    qualification: Option<&NativeQualification>,
) -> Result<u64, DerivedError> {
    let mut memory = 0;
    for claim in claims {
        memory = add(memory, encode_record(claim)?.len() as u64)?;
    }
    if let Some(reads) = reads {
        for observation in reads.observations() {
            memory = add(memory, encode_record(observation)?.len() as u64)?;
        }
    }
    if let Some(qualification) = qualification {
        memory = add(memory, elements_memory(&qualification.references)?)?;
        memory = add(memory, elements_memory(&qualification.return_reads)?)?;
        memory = add(memory, elements_memory(&qualification.return_queries)?)?;
        memory = add(memory, elements_memory(&qualification.refusals)?)?;
    }
    Ok(memory)
}

/// Stored record length of each of `elements`, summed.
fn elements_memory<T: serde::Serialize>(elements: &[T]) -> Result<u64, DerivedError> {
    let mut memory = 0;
    for element in elements {
        memory = add(memory, encode_record(element)?.len() as u64)?;
    }
    Ok(memory)
}

/// Charges the record length of every resolved fact on top of `held` pass memory.
///
/// Publication and read certificates charge the resolution view through this one function.
pub(crate) fn charge_resolution<A>(
    bounds: &A,
    resolution: &Resolution,
    held: u64,
) -> Result<u64, DerivedError>
where
    A: ResourceAdmission + ?Sized,
    DerivedError: From<A::Error>,
{
    let mut memory = held;
    for fact in resolution.facts() {
        let encoded = encode_record(&(fact.fact(), fact.value()))?;
        memory = bounds.checked_total(ResourceBound::PassMemory, memory, encoded.len() as u64)?;
    }
    Ok(memory)
}

/// Charges one publication: its namespace, then the resolution view it consults.
pub(crate) fn charge_publication<A>(
    bounds: &A,
    held: &DerivedNamespace,
    resolution: &Resolution,
) -> Result<(), DerivedError>
where
    A: ResourceAdmission + ?Sized,
    DerivedError: From<A::Error>,
{
    let namespace = namespace_memory(held)?;
    charge_resolution(bounds, resolution, namespace)?;
    Ok(())
}

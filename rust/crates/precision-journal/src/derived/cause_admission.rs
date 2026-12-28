use std::collections::BTreeSet;

use precision_claims::{NamespaceId, Producer};

use super::{DerivedCatalog, DerivedError, PendingCause};

/// Admits the cause a producer asks the journal to record for `namespace`.
///
/// A producer may record the causes that describe its own run, the unavailability of the producer of the header (`producer`
/// is the producer of the stored header, or of the capability when the header is new), or a cycle among
/// namespaces the catalogue holds. The causes that carry a digest or a bound are recorded by the writers that observe
/// them, and a cause no writer would produce is refused, so that the reserve set aside for state slots covers every
/// slot a required write can store.
///
/// # Errors
///
/// [`DerivedError::PendingCauseRefused`] naming why the cause is not admitted.
pub(crate) fn admit_cause(
    cause: &PendingCause,
    namespace: NamespaceId,
    producer: &Producer,
    catalog: &DerivedCatalog,
) -> Result<(), DerivedError> {
    let refuse = |reason| Err(DerivedError::PendingCauseRefused { namespace, reason });
    match cause {
        PendingCause::ChangedReads
        | PendingCause::MissingOutput
        | PendingCause::ReconstructionRequired
        | PendingCause::Invoking
        | PendingCause::RecipeChanged => Ok(()),
        PendingCause::UnavailableProducer { producer: named } if named == producer => Ok(()),
        PendingCause::UnavailableProducer { .. } => {
            refuse("the unavailable producer is not the producer of the recipe")
        }
        PendingCause::Cycle { namespaces } => {
            let distinct: BTreeSet<&NamespaceId> = namespaces.iter().collect();
            if namespaces.is_empty() {
                refuse("a cycle names no namespace")
            } else if !namespaces.is_sorted_by(|first, second| first < second)
                || distinct.len() != namespaces.len()
            {
                refuse("the namespaces of a cycle are not distinct and in order")
            } else if namespaces
                .iter()
                .any(|member| *member != namespace && !catalog.namespaces.contains_key(member))
            {
                refuse("a cycle names a namespace the catalogue does not hold")
            } else {
                Ok(())
            }
        }
        PendingCause::Drift { .. }
        | PendingCause::BaselineUnavailable { .. }
        | PendingCause::RetentionBound { .. } => refuse("a producer does not record this cause"),
    }
}

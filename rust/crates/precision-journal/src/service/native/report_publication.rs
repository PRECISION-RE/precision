use super::{PreparedDisposition, StaticCacheOutcome};
use crate::{Journal, JournalError};
use precision_store::Store;
use std::ops::ControlFlow;

pub(crate) fn publish_report<S: Store>(
    journal: &Journal<S>,
    disposition: PreparedDisposition,
    resources: &crate::PublicationResources<'_>,
) -> Result<ControlFlow<(), StaticCacheOutcome>, JournalError> {
    if precision_wire_model::projection_checkpoint()
        .map_err(crate::DerivedError::from)?
        .is_break()
    {
        return Ok(ControlFlow::Break(()));
    }
    resources.validate_execution()?;
    let outcome = match disposition {
        PreparedDisposition::Publish { key, payload } => {
            tracing::debug!(
                witness = %key.witness(),
                payload_bytes = payload.len(),
                "native analysis accepted before cache publication"
            );
            let ControlFlow::Continue(outcome) =
                journal.cache_result_with_resources(&key, &payload, resources)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            StaticCacheOutcome::Published {
                witness: key.witness(),
                outcome,
            }
        }
        PreparedDisposition::Complete(outcome) => outcome,
    };
    match &outcome {
        StaticCacheOutcome::Uncached { provider, cause } => {
            tracing::debug!(?provider, %cause, "native analysis completed uncached");
        }
        StaticCacheOutcome::Hit { witness } => {
            tracing::debug!(%witness, "native analysis cache hit accepted");
        }
        StaticCacheOutcome::Published { witness, outcome } => tracing::debug!(
            %witness,
            ?outcome,
            "native analysis cache publication completed"
        ),
    }
    Ok(ControlFlow::Continue(outcome))
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_resource_bounds::{
        BoundDeclarations, BoundRole, ResourceBound, ResourceBounds, ResourceRunOwner,
    };

    #[test]
    fn prior_typed_stop_precedes_producer_validation() {
        let directory = tempfile::tempdir().unwrap();
        let bounds = ResourceBounds::builder().pass_memory_bytes(0).build();
        let store =
            precision_store_redb::RedbStore::open(&directory.path().join("cache.redb")).unwrap();
        let opening = ResourceBounds::default();
        let memory = precision_resource_bounds::ScopedMemory::new(&opening);
        let ControlFlow::Continue(journal) = Journal::open(
            store,
            directory.path(),
            ResourceBounds::default(),
            &memory,
            &|| Ok(()),
        )
        .unwrap() else {
            panic!("journal open stopped");
        };
        let mut declarations = BoundDeclarations::default();
        declarations.declare(ResourceBound::PassMemory, BoundRole::Attestation);
        let owner = ResourceRunOwner::builder()
            .bounds(&bounds)
            .declarations(&declarations)
            .build();
        assert!(matches!(
            owner.resources().check(ResourceBound::PassMemory, 1),
            Err(precision_resource_bounds::ResourceRunError::Resource(
                precision_resource_bounds::ResourceBoundError::LimitReached {
                    bound: ResourceBound::PassMemory,
                    limit: 0,
                    attempted: 1,
                }
            ))
        ));
        assert!(owner.validate_publication().is_err());
        let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
            assert_eq!(capture.capture(), Ok(true));
            let disposition = PreparedDisposition::Complete(StaticCacheOutcome::Hit {
                witness: precision_binary_model::InputIdentity::of_content(b"witness"),
            });
            let resources = crate::PublicationResources::builder()
                .producer(&owner)
                .build();
            assert!(
                publish_report(&journal, disposition, &resources)
                    .unwrap()
                    .is_break()
            );
            Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
        });
        assert!(
            matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
        );
    }
}

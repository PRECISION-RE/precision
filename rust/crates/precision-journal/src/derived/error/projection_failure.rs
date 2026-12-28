use precision_wire_model::ProjectionVisitError;

use super::DerivedError;

pub(crate) fn projection_failure(failure: ProjectionVisitError<DerivedError>) -> DerivedError {
    match failure {
        ProjectionVisitError::Projection { source } => source.into(),
        ProjectionVisitError::Visitor { source } => source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_wire_model::ProjectionError;

    #[test]
    fn preserves_the_protocol_or_consumer_cause() {
        assert!(matches!(
            projection_failure(ProjectionVisitError::Projection {
                source: ProjectionError::ProducerStopped,
            }),
            DerivedError::Projection(ProjectionError::ProducerStopped)
        ));
        assert!(matches!(
            projection_failure(ProjectionVisitError::Visitor {
                source: DerivedError::NonCanonical,
            }),
            DerivedError::NonCanonical
        ));
    }
}

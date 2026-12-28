//! Certificates validate strict observation order before projecting their source sequence.

use std::ops::ControlFlow;

use precision_wire_model::{
    BufferedSource, BufferedSourceConstruction, BufferedSourceModel, CanonicalSequence,
    CanonicalSequenceError, CollectionSourceError, ModelVisitor, Projection, ScratchRefusal,
    SequenceModelError, SourceConstruction, SourceModel, SourceNode, SourceShape, SourceShapeError,
    visit_source_sequence_in,
};
use thiserror::Error;

use crate::ReadObservation;

use super::ReadCertificate;

/// Canonical observation state and its live release authority.
const CANONICAL_STATE_BYTES: u64 = (std::mem::size_of::<CanonicalSequence<ReadObservation>>()
    + std::mem::size_of::<precision_wire_model::ScratchGrant<'_>>())
    as u64;

/// One observation refused by the certificate: its own model refused it.
#[derive(Debug, Error)]
pub enum ReadCertificateItemError {
    /// The observation is not a valid read observation.
    #[error("read observation is invalid")]
    Observation(#[source] <ReadObservation as SourceModel>::Error),
}

/// Source failure of a read certificate.
#[derive(Debug, Error)]
pub enum ReadCertificateSourceError {
    /// The source is not a sequence.
    #[error("invalid read certificate source representation")]
    Shape(#[from] SourceShapeError),
    /// An observation is invalid or the sequence protocol failed.
    #[error("invalid read certificate source sequence")]
    Sequence(#[from] CollectionSourceError<ReadCertificateItemError>),
    /// The observations are not in strictly increasing selector and witness order.
    #[error("read certificate is out of canonical order")]
    Order(#[from] CanonicalSequenceError),
    /// The allocator refused the admitted source backing.
    #[error("the read observation allocation failed")]
    Allocation(#[source] std::collections::TryReserveError),
    /// The construction destination could not receive the original backing.
    #[error("the read observation capacity transfer failed")]
    ConstructionCapacity(#[from] precision_wire_model::ConstructionCapacityError),
    /// The pass refused the scratch that retaining the observations needs.
    #[error("read certificate source scratch refused")]
    Scratch(#[from] ScratchRefusal),
    /// Original projection protocol failure.
    #[error("read certificate projection failed")]
    Projection(#[from] precision_wire_model::ProjectionError),
    /// A validated observation failed during source replay.
    #[error("read certificate source replay failed")]
    Projected(#[source] SequenceModelError<<ReadObservation as SourceModel>::Error>),
    /// A claimed typed stop had no original error at the operation boundary.
    #[error("read certificate typed stop has no returned cause")]
    UnreportedTypedFailure,
}

/// Validates every observation before reporting the deferred strict-order verdict.
fn validate(
    context: &::precision_wire_model::SourceContext<'_>,
    source: SourceNode<'_>,
    mut retain: impl FnMut(ReadObservation) -> Result<ControlFlow<()>, ReadCertificateSourceError>,
) -> Result<ControlFlow<()>, ReadCertificateSourceError> {
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let SourceNode::Sequence(sequence) = source else {
        return Err(SourceShapeError::Mismatch {
            expected: SourceShape::Sequence,
            found: source.shape(),
        }
        .into());
    };
    let operation = |capture: &precision_wire_model::TypedFailureCapture| {
        let refused = std::cell::RefCell::new(None);
        let mut order = CanonicalSequence::new();
        let visited = visit_source_sequence_in(context, sequence, &mut |element| {
            let ControlFlow::Continue(observation) =
                <ReadObservation as SourceConstruction>::construct_direct(
                    &precision_wire_model::ModelOperation::raw(context),
                    element,
                )
                .map_err(ReadCertificateItemError::Observation)?
            else {
                return Ok(ControlFlow::Break(()));
            };
            order.admit(observation.clone());
            match retain(observation) {
                Ok(flow) => Ok(flow),
                Err(refusal) => {
                    capture.retain_failure(
                        &refused,
                        || refusal,
                        ReadCertificateSourceError::Projection,
                    );
                    Ok(ControlFlow::Break(()))
                }
            }
        });
        if let Some(refusal) = refused.into_inner() {
            return Err(refusal);
        }
        let visited = visited?;
        if precision_wire_model::projection_checkpoint()?.is_break() {
            return Ok(ControlFlow::Break(()));
        }
        if visited == Projection::Stopped {
            return Ok(ControlFlow::Break(()));
        }
        order.finish()?;
        Ok(ControlFlow::Continue(()))
    };
    let reservation = context.reserve(
        1,
        CANONICAL_STATE_BYTES
            + size_of_val(&operation) as u64
            + size_of::<std::cell::RefCell<Option<ReadCertificateSourceError>>>() as u64
            + size_of::<precision_wire_model::TypedFailureCapture>() as u64
            + size_of::<Result<ControlFlow<()>, ReadCertificateSourceError>>() as u64
            + size_of::<
                Result<
                    ControlFlow<()>,
                    precision_wire_model::TypedFailureBoundaryError<ReadCertificateSourceError>,
                >,
            >() as u64
            + size_of::<Result<precision_wire_model::ScratchGrant<'_>, ScratchRefusal>>() as u64,
    );
    if precision_wire_model::projection_checkpoint()?.is_break() {
        return Ok(ControlFlow::Break(()));
    }
    let _state_memory = reservation?;
    precision_wire_model::with_typed_failure_scope(operation).map_err(|error| match error {
        precision_wire_model::TypedFailureBoundaryError::Operation(source) => source,
        precision_wire_model::TypedFailureBoundaryError::Unreported => {
            ReadCertificateSourceError::UnreportedTypedFailure
        }
    })
}

/// Constructs the explicitly requested observation list in canonical order.
impl SourceConstruction for ReadCertificate {
    type Value = Self;

    fn construct_direct(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
    ) -> Result<ControlFlow<(), Self>, ReadCertificateSourceError> {
        let context = model_operation.context();
        let mut charged = None;
        let mut observations = Vec::new();
        let outcome = validate(context, source, |observation| {
            model_operation.push_sequence(
                &mut observations,
                &mut charged,
                observation,
                ReadCertificateSourceError::Allocation,
            )
        })?;
        if outcome.is_break()
            || model_operation
                .retain_capacity(
                    &mut charged,
                    ReadCertificateSourceError::ConstructionCapacity,
                )?
                .is_break()
        {
            return Ok(ControlFlow::Break(()));
        }
        Ok(ControlFlow::Continue(ReadCertificate::from_canonical(
            observations,
        )))
    }
}

impl SourceModel for ReadCertificate {
    type Error = ReadCertificateSourceError;

    fn classify_source_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        use precision_wire_model::SourceFailureClass;

        match source {
            ReadCertificateSourceError::Shape(_) | ReadCertificateSourceError::Order(_) => {
                SourceFailureClass::SemanticRejection
            }
            ReadCertificateSourceError::Sequence(source) => source.classify(|item| match item {
                ReadCertificateItemError::Observation(source) => {
                    ReadObservation::classify_source_failure(source)
                }
            }),
            ReadCertificateSourceError::Allocation(_)
            | ReadCertificateSourceError::ConstructionCapacity(_)
            | ReadCertificateSourceError::Scratch(_)
            | ReadCertificateSourceError::Projection(_)
            | ReadCertificateSourceError::UnreportedTypedFailure => SourceFailureClass::Operational,
            ReadCertificateSourceError::Projected(_) => SourceFailureClass::Unknown,
        }
    }

    fn visit_source_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        match source {
            ReadCertificateSourceError::Sequence(source) => source.visit_diagnostics(
                |item, visitor| match item {
                    ReadCertificateItemError::Observation(source) => {
                        ReadObservation::visit_source_failure_diagnostics(source, visitor)
                    }
                },
                visitor,
            ),
            ReadCertificateSourceError::Projected(source) => {
                <Vec<ReadObservation> as SourceModel>::visit_source_failure_diagnostics(
                    source, visitor,
                )
            }
            ReadCertificateSourceError::Shape(_)
            | ReadCertificateSourceError::Order(_)
            | ReadCertificateSourceError::Allocation(_)
            | ReadCertificateSourceError::ConstructionCapacity(_)
            | ReadCertificateSourceError::Scratch(_)
            | ReadCertificateSourceError::Projection(_)
            | ReadCertificateSourceError::UnreportedTypedFailure => Ok(ControlFlow::Continue(())),
        }
    }

    fn with_source(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: SourceNode<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        let context = model_operation.context();
        if validate(context, source, |_| Ok(ControlFlow::Continue(())))?.is_break() {
            return Ok(Projection::Stopped);
        }
        match model_operation.with_child(ReadCertificateSourceError::Projected, |child| {
            <Vec<ReadObservation> as SourceModel>::with_source(child, source, visitor)
                .map(ControlFlow::Continue)
        })? {
            ControlFlow::Continue(projection) => Ok(projection),
            ControlFlow::Break(()) => Ok(Projection::Stopped),
        }
    }
}

impl BufferedSourceConstruction for ReadCertificate {
    type Value = Self;

    fn construct_buffered(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
    ) -> Result<ControlFlow<(), Self>, ReadCertificateSourceError> {
        <Self as SourceConstruction>::construct_direct(model_operation, source.node())
    }
}

impl BufferedSourceModel for ReadCertificate {
    type Error = ReadCertificateSourceError;

    fn classify_buffered_failure(source: &Self::Error) -> precision_wire_model::SourceFailureClass {
        <Self as SourceModel>::classify_source_failure(source)
    }

    fn visit_buffered_failure_diagnostics(
        source: &mut Self::Error,
        visitor: &mut precision_wire_model::SourceDiagnosticVisitor<'_>,
    ) -> Result<ControlFlow<()>, precision_wire_model::SourceDiagnosticFinalizationError> {
        <Self as SourceModel>::visit_source_failure_diagnostics(source, visitor)
    }

    fn with_buffered_source(
        model_operation: &precision_wire_model::ModelOperation<'_, '_, '_, Self::Error>,
        source: BufferedSource<'_>,
        visitor: &mut ModelVisitor<'_>,
    ) -> Result<Projection, Self::Error> {
        <Self as SourceModel>::with_source(model_operation, source.node(), visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use precision_wire_model::{
        SourcePosition, SourceProvider, SourceSequenceProvider, SourceVisitor,
    };

    #[test]
    fn observation_failure_keeps_its_sequence_index_during_diagnostic_traversal() {
        use precision_wire_model::ObjectModelError;

        let mut source = ReadCertificateSourceError::Sequence(CollectionSourceError::Element {
            index: 3,
            source: ReadCertificateItemError::Observation(ObjectModelError::Shape(
                SourceShapeError::Mismatch {
                    expected: SourceShape::Object,
                    found: SourceShape::Null,
                },
            )),
        });
        let mut visitor = |_| panic!("shape failure owns no diagnostic custody");
        assert!(
            ReadCertificate::visit_source_failure_diagnostics(&mut source, &mut visitor)
                .unwrap()
                .is_continue()
        );
        assert!(matches!(
            source,
            ReadCertificateSourceError::Sequence(CollectionSourceError::Element {
                index: 3,
                source: ReadCertificateItemError::Observation(ObjectModelError::Shape(_))
            })
        ));
    }

    #[test]
    fn certificate_inspection_distinguishes_order_and_producer_failures() {
        use precision_wire_model::{ProjectionError, SourceFailureClass};

        let order =
            ReadCertificateSourceError::Order(CanonicalSequenceError::NotCanonical { position: 3 });
        let producer = ReadCertificateSourceError::Sequence(CollectionSourceError::Producer(
            ProjectionError::ZeroRoot,
        ));
        assert_eq!(
            ReadCertificate::classify_source_failure(&order),
            SourceFailureClass::SemanticRejection
        );
        assert_eq!(
            ReadCertificate::classify_source_failure(&producer),
            SourceFailureClass::Operational
        );
        assert!(matches!(
            order,
            ReadCertificateSourceError::Order(CanonicalSequenceError::NotCanonical { position: 3 })
        ));
    }

    #[derive(Debug)]
    struct EmptySequence;
    impl SourceProvider for EmptySequence {
        fn visit_source_position(
            &self,
            _: SourcePosition,
            _: &mut SourceVisitor<'_>,
        ) -> ControlFlow<()> {
            panic!("empty sequence has no position")
        }
    }
    impl SourceSequenceProvider for EmptySequence {
        fn visit_element_positions(
            &self,
            _: &mut dyn FnMut(SourcePosition) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            ControlFlow::Continue(())
        }
    }
    #[derive(Debug)]
    struct StoppingAccount<'a> {
        capture: &'a precision_wire_model::TypedFailureCapture,
        refuse: bool,
    }
    impl precision_wire_model::ScratchAccount for StoppingAccount<'_> {
        fn reserve(
            &self,
            _: u64,
            _: u64,
        ) -> Result<precision_wire_model::SourceScratchReceipt, ScratchRefusal> {
            assert_eq!(self.capture.capture(), Ok(true));
            if self.refuse {
                Err(ScratchRefusal)
            } else {
                Ok(precision_wire_model::SourceScratchReceipt::raw())
            }
        }
        fn release(&self, _: precision_wire_model::ReleaseToken, _: u64, _: u64) {}
        fn admit_entries(&self, _: u64) -> Result<(), ScratchRefusal> {
            Ok(())
        }
    }
    #[test]
    fn certificate_admission_stop_precedes_refusal_and_source_visitation() {
        for refuse in [false, true] {
            let outcome = precision_wire_model::with_typed_failure_scope(|capture| {
                let account = StoppingAccount { capture, refuse };
                let context = precision_wire_model::SourceContext::charged(&account);
                let _ = precision_wire_model::source_sequence_root(&EmptySequence, &mut |source| {
                    assert!(matches!(
                        validate(&context, source, |_| panic!("retention after stop")),
                        Ok(ControlFlow::Break(()))
                    ));
                    ControlFlow::Break(())
                });
                Err::<(), _>(std::io::Error::from(std::io::ErrorKind::Interrupted))
            });
            assert!(
                matches!(outcome, Err(precision_wire_model::TypedFailureBoundaryError::Operation(source)) if source.kind() == std::io::ErrorKind::Interrupted)
            );
        }
    }
}
